//! Windows and the event loop: turns system events into [`Input`](crate::Input) and draws on
//! demand. Each window has its own interface state; the app and glyph cache are shared.

use std::path::PathBuf;
use std::sync::Arc;

use cpui_render::{FontSet, FontSystem, Renderer};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, TouchPhase, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy};
use winit::window::WindowId;

use super::view::{Shared, Style, Surface, View};
use super::{App, AppControl, Error, Options, Requests, Waker};
use crate::action::Keymap;
use crate::id::Id;
use crate::input::CursorIcon;
use crate::platform::{self, Instant, MOBILE, Native};
use crate::window::{Window, WindowKind};

#[derive(Debug)]
pub(super) enum Event {
    Access(accesskit_winit::Event),
    /// Request a redraw for one window, or update and redraw every open window when `None`.
    Wake(Option<Window>),
    /// The desktop's appearance or text settings changed (from the desktop portal or XSETTINGS on
    /// Linux and other Unix desktops, and the registry on Windows).
    Settings,
    /// A file dialog closed: window, the request that opened it, and the selected paths.
    FileDialog(Window, Arc<Id>, Option<Vec<PathBuf>>),
    /// The user quit the application (macOS).
    Quit,
    /// The user opened the application again while it runs (macOS).
    Reopen,
}

impl From<accesskit_winit::Event> for Event {
    fn from(event: accesskit_winit::Event) -> Event {
        Event::Access(event)
    }
}

pub(super) struct Runner<A: App> {
    app: A,
    /// The main window stays first until closed.
    views: Vec<View>,
    /// The keys of `views`, for `App::update`.
    windows: Vec<Window>,
    /// Wakes the event loop, which runs `App::update` and draws the windows.
    waker: Waker,
    /// `App::update` ran at startup.
    started: bool,
    shared: Shared,
    /// The main window's fonts. Later renderers share the first one's.
    fonts: FontSet,
    /// Shared across all windows and kept warm when macOS stays alive with no open windows.
    font_system: Option<FontSystem>,
    /// Shared by all windows; a change in one is synced to the others.
    style: Style,
    /// Synced like `style`.
    keymap: Arc<Keymap>,
    /// The application badge, shown for all windows.
    badge: Option<String>,
    /// Unread in a browser, where `run` returns before the loop starts.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(super) error: Option<Error>,
}

impl<A: App> Runner<A> {
    /// Windows and renderers are created once the event loop runs. Without `main`, `options`
    /// only give the settings all windows share.
    pub(super) fn new(
        mut options: Options,
        app: A,
        proxy: EventLoopProxy<Event>,
        main: bool,
    ) -> Self {
        let wake = proxy.clone();
        let waker = Waker::new(move || {
            let _ = wake.send_event(Event::Wake(None));
        });
        let shared = Shared {
            proxy,
            trace: std::env::var_os("CPUI_TRACE").is_some(),
            started: Instant::now(),
        };
        let style = (
            options.themes.0,
            options.themes.1,
            options.appearance,
            options.locale,
            options.text_scale,
            options.zoom,
        );
        let fonts = std::mem::take(&mut options.fonts);
        let keymap = Arc::new(std::mem::take(&mut options.keymap));
        let mut views = Vec::new();
        if main {
            let mut main = View::new(Window::MAIN, options, style, &shared);
            main.ctx.share_keymap(Arc::clone(&keymap));
            views.push(main);
        }
        Runner {
            app,
            windows: views.iter().map(|v| v.key).collect(),
            views,
            waker,
            started: false,
            shared,
            fonts,
            font_system: None,
            style,
            keymap,
            badge: None,
            error: None,
        }
    }

    fn find(&self, id: WindowId) -> Option<usize> {
        (self.views.iter()).position(|v| v.window().is_some_and(|w| w.id() == id))
    }

    fn find_key(&self, key: Window) -> Option<usize> {
        self.views.iter().position(|v| v.key == key)
    }

    fn redraw_all(&self) {
        self.views.iter().for_each(View::redraw);
    }

    /// Gives the fonts, which all windows share, the desktop's text settings, and redraws every
    /// window if they changed.
    fn desktop_text_changed(&mut self) {
        let Some(surface) = self.views.iter().find_map(|v| v.surface.as_ref()) else {
            return;
        };
        let settings = platform::desktop_text(&surface.window);
        if !surface.renderer.font_system().set_desktop_settings(settings) {
            return;
        }
        for view in &mut self.views {
            if let Some(surface) = &mut view.surface {
                surface.renderer.invalidate();
            }
            view.redraw();
        }
    }

    /// Topmost open modal window blocking `window` (transitively, if a modal opens another modal).
    fn modal_blocker(&self, window: Window) -> Option<usize> {
        let kinds = self.views.iter().map(|v| (v.key, v.options.kind));
        resolve_modal_blocker(kinds, window)
    }

    fn attach_child_if_needed(&mut self, index: usize) {
        let Some(view) = self.views.get(index) else {
            return;
        };
        if !view.shown || view.attached_parent.is_some() {
            return;
        }
        let Some(parent_key) = view.options.kind.parent() else {
            return;
        };
        let Some(child_win) = view.window().cloned() else {
            return;
        };
        let Some(parent_win) =
            self.find_key(parent_key).and_then(|p| self.views[p].window().cloned())
        else {
            return;
        };
        platform::attach_child_window(&parent_win, &child_win);
        self.views[index].attached_parent = Some(parent_key);
    }

    fn detach_child(&mut self, index: usize) {
        let Some(parent_key) = self.views[index].attached_parent.take() else {
            return;
        };
        let Some(child_win) = self.views[index].window().cloned() else {
            return;
        };
        if let Some(parent_win) =
            self.find_key(parent_key).and_then(|p| self.views[p].window().cloned())
        {
            platform::detach_child_window(&parent_win, &child_win);
        }
    }

    fn raise(&self, key: Window) {
        let target = self.modal_blocker(key).or_else(|| self.find_key(key));
        if let Some(window) = target.and_then(|i| self.views[i].window()) {
            platform::focus_window(window);
        }
    }

    fn sync_windows(&mut self) {
        self.windows.clear();
        self.windows.extend(self.views.iter().map(|v| v.key));
        for view in &mut self.views {
            view.ctx.set_windows(view.key, &self.windows);
        }
    }

    /// Runs `App::update`, then carries out what it asked for.
    fn update(&mut self, event_loop: &ActiveEventLoop, reopened: bool) {
        let mut requests = Requests::default();
        let mut app = AppControl::new(&self.windows, &self.waker, reopened, &mut requests);
        self.app.update(&mut app);
        self.apply(event_loop, requests);
    }

    /// Carries out what a frame or `App::update` asked for. Returns whether a window closed.
    fn apply(&mut self, event_loop: &ActiveEventLoop, requests: Requests) -> bool {
        if requests.quit {
            event_loop.exit();
            return false;
        }
        for (window, options) in requests.open {
            self.open(event_loop, window, options);
        }
        let mut closed = false;
        for window in requests.close {
            if let Some(index) = self.views.iter().position(|v| v.key == window) {
                self.remove(index);
                closed = true;
            }
        }
        closed
    }

    /// Creates the window and renderer of a view and draws the first frame.
    fn create(&mut self, event_loop: &ActiveEventLoop, index: usize) -> Result<(), Error> {
        let main = self.views[index].key == Window::MAIN;
        let options = &self.views[index].options;
        let transparent = options.transparent && platform::shows_alpha(event_loop);
        let attributes = self.views[index].attributes(transparent);
        let window = event_loop.create_window(attributes);
        let window = Arc::new(window.map_err(|e| Error(e.to_string()))?);
        if main {
            self.shared.mark("window created");
        }
        let view = &mut self.views[index];
        view.ctx.set_system_dark(platform::system_dark(&window));
        view.ctx.set_system_text_scale(platform::text_scale(&window));
        let background = view.ctx.theme().background;
        let renderer = match &self.font_system {
            Some(fonts) => {
                Renderer::with_font_system(Arc::clone(&window), background, fonts.clone())
            }
            None => Renderer::new(Arc::clone(&window), background, &self.fonts),
        };
        let mut renderer = renderer.map_err(|e| Error(e.to_string()))?;
        renderer.set_transparent(transparent);
        if self.font_system.is_none() {
            self.font_system = Some(renderer.font_system().clone());
        }
        if main {
            self.shared.mark("renderer created");
        }
        let proxy = self.shared.proxy.clone();
        platform::watch_desktop_text(&window, move || {
            let _ = proxy.send_event(Event::Settings);
        });
        // Windows share the fonts, which the first window gives the settings before drawing.
        (renderer.font_system()).set_desktop_settings(platform::desktop_text(&window));
        platform::attach_badge(&window);
        if !self.views[index].options.focused {
            platform::set_non_activating(&window, true);
        }
        let native = Native::attach(&window);
        // Must attach before the window is first shown.
        let access = accesskit_winit::Adapter::with_event_loop_proxy(
            event_loop,
            &window,
            self.shared.proxy.clone(),
        );
        if main {
            self.shared.mark("accessibility attached");
        }
        let view = &mut self.views[index];
        view.transparent = renderer.is_transparent();
        view.surface = Some(Surface {
            window,
            renderer,
            native,
            access,
        });
        view.set_click_through(Some(view.options.click_through));
        view.sync_insets();
        view.sync_position();
        view.sync_maximized();
        let focused = view.window().is_some_and(|window| window.has_focus());
        view.ctx.set_window_focused(focused);
        if platform::DRAW_ON_CREATE {
            self.frame(event_loop, index);
        } else {
            self.views[index].redraw();
        }
        Ok(())
    }

    /// Draws a frame, then handles its requests that affect other windows or the app.
    fn frame(&mut self, event_loop: &ActiveEventLoop, index: usize) {
        let view = &mut self.views[index];
        let Some(output) = view.frame(&mut self.app, &self.shared) else {
            return;
        };
        let style = (
            view.ctx.themes().0,
            view.ctx.themes().1,
            view.ctx.appearance(),
            view.ctx.locale(),
            view.ctx.text_scale(),
            view.ctx.zoom(),
        );
        let touched = std::mem::take(&mut view.touched);
        let keymap = Arc::clone(view.ctx.shared_keymap());
        self.attach_child_if_needed(index);
        if !Arc::ptr_eq(&keymap, &self.keymap) {
            self.keymap = keymap;
            for other in &mut self.views {
                other.ctx.share_keymap(Arc::clone(&self.keymap));
            }
            self.redraw_all();
        }
        if style != self.style {
            self.style = style;
            for other in &mut self.views {
                let prev_zoom = other.ctx.zoom();
                other.ctx.set_themes(style.0, style.1);
                other.ctx.set_appearance(style.2);
                other.ctx.set_locale(style.3);
                other.ctx.set_text_scale(style.4);
                other.ctx.set_zoom(style.5);
                if other.ctx.zoom() != prev_zoom {
                    other.rescale_pointer(prev_zoom, other.ctx.zoom());
                    other.sync_insets();
                }
            }
            self.redraw_all();
        }
        // Input may have changed app state that other windows show.
        if touched {
            for (i, other) in self.views.iter().enumerate() {
                if i != index {
                    other.redraw();
                }
            }
        }
        if let Some(badge) = output.badge
            && badge != self.badge
        {
            self.badge = badge;
            let theme = self.views[index].ctx.theme();
            let (fill, ink) = (theme.danger, theme.danger_foreground);
            let windows = self.views.iter().filter_map(|v| v.window().map(|w| &**w));
            platform::set_badge(windows, self.badge.as_deref(), fill, ink);
        }
        let key = self.views[index].key;
        for target in output.focus_windows {
            self.raise(target);
        }
        let mut close = output.close_windows;
        if output.close_window && !close.contains(&key) {
            close.push(key);
        }
        let requests = Requests {
            open: output.open_windows,
            close,
            quit: output.quit,
        };
        if self.apply(event_loop, requests) {
            self.update(event_loop, false);
        }
    }

    /// Opens a window, or raises it if already open.
    fn open(&mut self, event_loop: &ActiveEventLoop, key: Window, options: Options) {
        if let Some(index) = self.find_key(key) {
            let mut moved_or_resized = false;
            if let Some(window) = self.views[index].window().cloned() {
                if matches!(options.kind, WindowKind::Popup { .. }) {
                    if let Some((x, y)) = options.position {
                        window.set_outer_position(LogicalPosition::new(x, y));
                        self.views[index].ctx.set_window_position(Some((x, y)));
                        moved_or_resized = true;
                    }
                    let (w, h) = options.size;
                    if self.views[index].options.size != (w, h) {
                        let _ = window.request_inner_size(LogicalSize::new(w, h));
                        self.views[index].options.size = (w, h);
                        moved_or_resized = true;
                    }
                }
                if options.focused {
                    platform::focus_window(&window);
                } else {
                    platform::order_front_no_activate(&window);
                }
            }
            if moved_or_resized {
                self.views[index].redraw();
            }
            return;
        }
        if MOBILE {
            return;
        }
        if self.shared.trace {
            eprintln!("cpui: window opened, {} open", self.views.len() + 1);
        }
        let mut view = View::new(key, options, self.style, &self.shared);
        view.ctx.share_keymap(Arc::clone(&self.keymap));
        self.views.push(view);
        self.sync_windows();
        let index = self.views.len() - 1;
        if let Err(error) = self.create(event_loop, index) {
            eprintln!("cpui: cannot open the window: {}", error.0);
            self.views.remove(index);
            self.sync_windows();
        }
        self.redraw_all();
    }

    /// Asks each window in turn, as closing it would, and exits if all agree. One that refuses
    /// keeps the application, and the windows asked before it, open.
    fn quit_requested(&mut self, event_loop: &ActiveEventLoop) {
        for view in &self.views {
            if !self.app.close_requested(view.key) {
                view.redraw();
                return;
            }
        }
        event_loop.exit();
    }

    /// Closes a window (and any child windows attached to it), then runs `App::update`, which by
    /// default exits if none is left.
    fn close(&mut self, event_loop: &ActiveEventLoop, index: usize) {
        self.remove(index);
        self.update(event_loop, false);
    }

    /// Closes a window and its attached child windows, restoring focus to a modal parent.
    fn remove(&mut self, index: usize) {
        let closed_key = self.views[index].key;
        let restore_parent = match self.views[index].options.kind {
            WindowKind::Modal { parent } => Some(parent),
            _ => None,
        };
        // Detach this window from its parent and clear any non-activating registration first.
        if !self.views[index].options.focused
            && let Some(window) = self.views[index].window()
        {
            platform::set_non_activating(window, false);
        }
        self.detach_child(index);
        let children: Vec<Window> = self
            .views
            .iter()
            .filter(|v| v.key != closed_key && v.options.kind.parent() == Some(closed_key))
            .map(|v| v.key)
            .collect();
        for &child in &children {
            if let Some(child_index) = self.find_key(child) {
                self.detach_child(child_index);
            }
        }
        if let Some(idx) = self.find_key(closed_key) {
            self.views.remove(idx);
        }
        if self.shared.trace {
            eprintln!("cpui: window closed, {} open", self.views.len());
        }
        self.sync_windows();
        self.app.window_closed(closed_key);
        for child in children {
            if let Some(child_index) = self.find_key(child) {
                self.remove(child_index);
            }
        }
        self.sync_windows();
        if let Some(parent) = restore_parent {
            self.raise(parent);
        }
        self.redraw_all();
    }
}

impl<A: App> ApplicationHandler<Event> for Runner<A> {
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Event) {
        let trace = self.shared.trace;
        match event {
            Event::Wake(Some(key)) => {
                if let Some(index) = self.find_key(key) {
                    self.views[index].redraw();
                }
            }
            Event::Wake(None) => {
                self.update(event_loop, false);
                self.redraw_all();
            }
            Event::Reopen => self.update(event_loop, true),
            Event::Settings => {
                self.views.iter_mut().for_each(View::system_appearance_changed);
                self.desktop_text_changed();
            }
            Event::FileDialog(key, request, paths) => {
                if let Some(view) = self.views.iter_mut().find(|v| v.key == key) {
                    view.file_dialog_closed(&request, paths, trace);
                }
            }
            Event::Access(event) => {
                if let Some(index) = self.find(event.window_id) {
                    self.views[index].access_event(event.window_event, trace);
                }
            }
            Event::Quit => self.quit_requested(event_loop),
        }
    }

    fn suspended(&mut self, _: &ActiveEventLoop) {
        if !platform::SURFACE_LOST_ON_SUSPEND {
            return;
        }
        // The surface is going away: drop windows and renderers, keep interface state.
        for view in &mut self.views {
            view.surface = None;
            (view.shown, view.ime, view.ime_area, view.ime_target) = (false, None, None, None);
            view.cursor = CursorIcon::Default;
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.shared.mark("event loop running");
        // Read the appearance before creating windows, for the right first theme.
        let proxy = self.shared.proxy.clone();
        platform::watch_appearance(move || {
            let _ = proxy.send_event(Event::Settings);
        });
        let (quit, reopen) = (self.shared.proxy.clone(), self.shared.proxy.clone());
        platform::handle_app_events(
            move || {
                let _ = quit.send_event(Event::Quit);
            },
            move || {
                let _ = reopen.send_event(Event::Reopen);
            },
        );
        for index in 0..self.views.len() {
            if self.views[index].surface.is_some() {
                continue;
            }
            if let Err(error) = self.create(event_loop, index) {
                // `run` has already returned in a browser.
                #[cfg(target_arch = "wasm32")]
                platform::web::error(&error.0);
                self.error = Some(error);
                event_loop.exit();
                return;
            }
        }
        // Resumed again after a suspension on mobile: not a start.
        if !std::mem::replace(&mut self.started, true) {
            self.update(event_loop, false);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(index) = self.find(id) else {
            return;
        };
        let key = self.views[index].key;
        if let Some(modal_index) = self.modal_blocker(key) {
            match &event {
                WindowEvent::CloseRequested
                | WindowEvent::MouseInput {
                    state: ElementState::Pressed,
                    ..
                }
                | WindowEvent::Touch(winit::event::Touch {
                    phase: TouchPhase::Started,
                    ..
                })
                | WindowEvent::Focused(true) => {
                    if let Some(modal_window) = self.views[modal_index].window() {
                        platform::focus_window(modal_window);
                    }
                    return;
                }
                WindowEvent::MouseInput { .. }
                | WindowEvent::CursorMoved { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::KeyboardInput { .. }
                | WindowEvent::Ime(_)
                | WindowEvent::Touch(_)
                | WindowEvent::DroppedFile(_)
                | WindowEvent::HoveredFile(_) => {
                    return;
                }
                _ => {}
            }
        }
        let trace = self.shared.trace;
        let view = &mut self.views[index];
        if let Some(surface) = &mut view.surface {
            surface.access.process_event(&surface.window, &event);
        }
        if trace && !matches!(event, WindowEvent::RedrawRequested) {
            match &event {
                WindowEvent::Touch(t) => {
                    eprintln!("cpui: event Touch {:?} {:?}", t.phase, t.location)
                }
                WindowEvent::Focused(focused) => eprintln!("cpui: event Focused {focused}"),
                WindowEvent::Occluded(occluded) => eprintln!("cpui: event Occluded {occluded}"),
                _ => {
                    let name = format!("{event:?}");
                    eprintln!(
                        "cpui: event {}",
                        name.split([' ', '(', '{']).next().unwrap_or("")
                    );
                }
            }
        }
        match event {
            WindowEvent::CloseRequested => {
                if self.app.close_requested(view.key) {
                    self.close(event_loop, index);
                } else {
                    view.redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                platform::take_text(&mut view.ctx.input, trace);
                self.frame(event_loop, index);
            }
            event => view.input(event, trace),
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let wake = (self.views.iter_mut()).filter_map(|view| view.poll(now)).min();
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

/// Returns the index of the topmost open modal window blocking `window`, following nested modal
/// chains with cycle protection.
fn resolve_modal_blocker(
    windows: impl Iterator<Item = (Window, WindowKind)> + Clone,
    window: Window,
) -> Option<usize> {
    let entries: Vec<(Window, WindowKind)> = windows.collect();
    let mut current = window;
    let mut blocker = None;
    for _ in 0..entries.len() {
        let next = entries.iter().enumerate().rev().find(|&(_, &(key, kind))| {
            key != current && matches!(kind, WindowKind::Modal { parent } if parent == current)
        });
        match next {
            Some((idx, &(key, _))) => {
                blocker = Some(idx);
                current = key;
            }
            None => break,
        }
    }
    blocker
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_direct_and_nested_modal_blockers() {
        let main = Window::MAIN;
        let dialog = Window::named("dialog");
        let confirm = Window::named("confirm");
        let popup = Window::named("popup");

        let list = [
            (main, WindowKind::Normal),
            (
                popup,
                WindowKind::Popup {
                    parent: main,
                    activate: false,
                },
            ),
            (dialog, WindowKind::Modal { parent: main }),
            (confirm, WindowKind::Modal { parent: dialog }),
        ];

        assert_eq!(resolve_modal_blocker(list.into_iter(), main), Some(3));
        assert_eq!(resolve_modal_blocker(list.into_iter(), dialog), Some(3));
        assert_eq!(resolve_modal_blocker(list.into_iter(), confirm), None);
        assert_eq!(resolve_modal_blocker(list.into_iter(), popup), None);
    }

    #[test]
    fn modal_blocker_terminates_on_cycle() {
        let a = Window::named("a");
        let b = Window::named("b");
        let list = [
            (a, WindowKind::Modal { parent: b }),
            (b, WindowKind::Modal { parent: a }),
        ];
        assert!(resolve_modal_blocker(list.into_iter(), a).is_some());
    }
}
