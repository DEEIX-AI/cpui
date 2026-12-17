//! Runs a CPUI app inside a loaded module, one or more windows at a time.

use std::collections::HashMap;

use cpui::{App, Context, Id, Offscreen, Options, TitleBarInsets, Waker, Window, update_app};
use serde::{Deserialize, Serialize};

use crate::backend::Backend;
use crate::bridge::Bridge;
use crate::protocol::{
    DragImageState, HostState, TickInput, TickOutput, UpdateInput, UpdateOutput, WindowCommand,
    WindowOpened, WindowStyle,
};
use crate::snapshot::encode_envelope;

struct WindowGuest {
    options: Options,
    ctx: Context,
    target: Offscreen,
    size: (f32, f32, f32),
    scale: f32,
    frame: Vec<u8>,
    frame_size: (u32, u32),
    last_ime_target: Option<Id>,
    drag_cache: Option<DragCache>,
}

struct DragCache {
    label: String,
    scale: f32,
    zoom: f32,
    theme: cpui::Theme,
    image: DragImageState,
}

/// The part of a window snapshot kept beside its [`Context`] snapshot.
#[derive(Serialize, Deserialize)]
struct WindowRestore {
    style: WindowStyle,
    context: Option<Vec<u8>>,
    settings: Option<WindowSettings>,
}

/// Shared interface settings that live in a [`Context`], saved beside its UI state.
#[derive(Serialize, Deserialize)]
struct WindowSettings {
    light: Vec<f32>,
    dark: Vec<f32>,
    appearance: u8,
    text_scale: Option<f32>,
    locale: crate::protocol::LocaleState,
    zoom: f32,
}

fn theme_to_floats(theme: &cpui::Theme) -> Vec<f32> {
    let mut out = Vec::with_capacity(127);
    macro_rules! color {
        ($field:ident) => {{
            let color = theme.$field;
            out.extend_from_slice(&[color.r, color.g, color.b, color.a]);
        }};
    }
    color!(background);
    color!(foreground);
    color!(surface);
    color!(muted);
    color!(muted_foreground);
    color!(border);
    color!(border_strong);
    color!(accent);
    color!(accent_hover);
    color!(accent_active);
    color!(accent_foreground);
    color!(switch_thumb_off);
    color!(secondary);
    color!(secondary_foreground);
    color!(danger);
    color!(danger_hover);
    color!(danger_active);
    color!(danger_foreground);
    color!(success);
    color!(success_foreground);
    color!(warning);
    color!(warning_foreground);
    color!(ring);
    color!(shadow);
    color!(scrim);
    color!(tooltip);
    color!(tooltip_foreground);
    color!(selection);
    out.extend_from_slice(&[
        theme.font_size,
        theme.font_size_sm,
        theme.font_size_heading,
        theme.font_size_title,
        theme.text_scale,
        theme.radius_sm,
        theme.radius,
        theme.radius_lg,
        theme.control_height_sm,
        theme.control_height,
        theme.control_height_lg,
        theme.row_height,
        theme.spacing,
        theme.motion,
        theme.disabled_opacity,
    ]);
    out
}

fn theme_from_floats(values: &[f32]) -> Option<cpui::Theme> {
    if values.len() != 127 || values.iter().any(|value| !value.is_finite()) {
        return None;
    }
    let mut theme = cpui::Theme::light();
    let mut next = values.iter().copied();
    macro_rules! color {
        ($field:ident) => {{
            let r = next.next()?;
            let g = next.next()?;
            let b = next.next()?;
            let a = next.next()?;
            theme.$field = cpui::Color { r, g, b, a };
        }};
    }
    color!(background);
    color!(foreground);
    color!(surface);
    color!(muted);
    color!(muted_foreground);
    color!(border);
    color!(border_strong);
    color!(accent);
    color!(accent_hover);
    color!(accent_active);
    color!(accent_foreground);
    color!(switch_thumb_off);
    color!(secondary);
    color!(secondary_foreground);
    color!(danger);
    color!(danger_hover);
    color!(danger_active);
    color!(danger_foreground);
    color!(success);
    color!(success_foreground);
    color!(warning);
    color!(warning_foreground);
    color!(ring);
    color!(shadow);
    color!(scrim);
    color!(tooltip);
    color!(tooltip_foreground);
    color!(selection);
    theme.font_size = next.next()?;
    theme.font_size_sm = next.next()?;
    theme.font_size_heading = next.next()?;
    theme.font_size_title = next.next()?;
    theme.text_scale = next.next()?;
    theme.radius_sm = next.next()?;
    theme.radius = next.next()?;
    theme.radius_lg = next.next()?;
    theme.control_height_sm = next.next()?;
    theme.control_height = next.next()?;
    theme.control_height_lg = next.next()?;
    theme.row_height = next.next()?;
    theme.spacing = next.next()?;
    theme.motion = next.next()?;
    theme.disabled_opacity = next.next()?;
    next.next().is_none().then_some(theme)
}

impl WindowSettings {
    fn from_context(ctx: &Context) -> WindowSettings {
        let (light, dark) = ctx.themes();
        WindowSettings {
            light: theme_to_floats(&light),
            dark: theme_to_floats(&dark),
            appearance: crate::protocol::appearance_to_u8(ctx.appearance()),
            text_scale: match ctx.text_scale() {
                cpui::TextScale::Fixed(scale) => Some(scale),
                cpui::TextScale::System => None,
            },
            locale: crate::protocol::LocaleState::from_locale(&ctx.locale()),
            zoom: ctx.zoom(),
        }
    }

    fn apply(&self, ctx: &mut Context) -> bool {
        let Some(light) = theme_from_floats(&self.light) else {
            return false;
        };
        let Some(dark) = theme_from_floats(&self.dark) else {
            return false;
        };
        let text_scale = match self.text_scale {
            Some(scale) if scale.is_finite() => cpui::TextScale::Fixed(scale),
            Some(_) => return false,
            None => cpui::TextScale::System,
        };
        if !self.zoom.is_finite() {
            return false;
        }
        ctx.set_themes(light, dark);
        ctx.set_appearance(crate::protocol::appearance_from_u8(self.appearance));
        ctx.set_locale(self.locale.to_locale());
        ctx.set_text_scale(text_scale);
        ctx.set_zoom(self.zoom);
        true
    }
}

fn options_from_style(base: &Options, style: &WindowStyle) -> Options {
    let mut options = base.clone();
    options.title = style.title.clone();
    options.size = style.size;
    options.position = style.position;
    options.centered = style.centered;
    options.min_size = style.min_size;
    options.max_size = style.max_size;
    options.resizable = style.resizable;
    options.fullscreen = style.fullscreen;
    options.maximized = style.maximized;
    options.always_on_top = style.always_on_top;
    options.decorations = style.decorations;
    options.transparent = style.transparent;
    options.click_through = style.click_through;
    options.focused = style.focused;
    options.visible = style.visible;
    options.skip_taskbar = style.skip_taskbar;
    options.parent = style.parent.map(Window::from_bits);
    options.integrated_title_bar = style.integrated_title_bar;
    options.icon = style
        .icon
        .as_ref()
        .and_then(|icon| cpui::Bitmap::from_rgba(icon.width, icon.height, icon.rgba.clone()));
    options
}

impl WindowGuest {
    fn resize_target(&mut self, width: f32, height: f32, scale: f32) -> Result<(), String> {
        let target = make_target(&self.options, width, height, scale)?;
        self.target = target;
        self.size = (width, height, scale);
        self.scale = scale;
        self.frame_size = (0, 0);
        self.frame.clear();
        Ok(())
    }
}

/// The guest harness for an app type.
pub struct Guest<A: App> {
    options: Options,
    app: A,
    save_app: fn(&A) -> Vec<u8>,
    snapshot_enabled: bool,
    bridge: Bridge,
    waker: Waker,
    windows: HashMap<u64, WindowGuest>,
    pending_options: HashMap<u64, Options>,
    restored: HashMap<u64, Vec<u8>>,
    initial_style: WindowStyle,
}

fn make_target(
    options: &Options,
    width: f32,
    height: f32,
    scale: f32,
) -> Result<Offscreen, String> {
    let width = if width.is_finite() {
        width.max(1.0)
    } else {
        1.0
    };
    let height = if height.is_finite() {
        height.max(1.0)
    } else {
        1.0
    };
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let target = Offscreen::with_fonts(width, height, scale, &options.fonts)
        .map_err(|error| error.to_string())?;
    Ok(if options.transparent {
        target.transparent(true)
    } else {
        target
    })
}

fn make_context(options: &Options, waker: &Waker) -> Context {
    let mut ctx = Context::new(options.themes.0);
    ctx.set_themes(options.themes.0, options.themes.1);
    ctx.set_appearance(options.appearance);
    ctx.set_locale(options.locale);
    ctx.set_text_scale(options.text_scale);
    ctx.set_zoom(options.zoom);
    ctx.set_keymap(options.keymap.clone());
    ctx.set_waker(waker.clone());
    ctx
}

fn apply_state(ctx: &mut Context, window: Window, state: &HostState) {
    let open: Vec<Window> = state.windows.iter().map(|&bits| Window::from_bits(bits)).collect();
    ctx.set_windows(window, &open);
    ctx.set_system_dark(state.dark);
    ctx.set_window_position(state.position);
    ctx.set_window_maximized(state.maximized);
    ctx.set_window_focused(state.focused);
    if state.system_text_scale.is_finite() && state.system_text_scale > 0.0 {
        ctx.set_system_text_scale(state.system_text_scale);
    }
    ctx.set_monitors(
        state.monitors.iter().map(crate::protocol::MonitorState::to_monitor).collect(),
    );
    let insets = state.title_bar_insets;
    ctx.set_title_bar_insets(TitleBarInsets::new(insets.0, insets.1, insets.2));
}

fn fill_rgba(out: &mut Vec<u8>, pixels: &[u32], premultiplied: bool) {
    out.resize(pixels.len() * 4, 0);
    if !premultiplied {
        for (&pixel, dst) in pixels.iter().zip(out.as_chunks_mut::<4>().0.iter_mut()) {
            let [alpha, red, green, blue] = pixel.to_be_bytes();
            dst[0] = red;
            dst[1] = green;
            dst[2] = blue;
            dst[3] = alpha;
        }
        return;
    }
    static TABLE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut table = vec![0u8; 256 * 256];
        for alpha in 1..=255usize {
            for channel in 0..=255usize {
                table[(alpha << 8) | channel] =
                    ((channel * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
        table
    });
    for (&pixel, dst) in pixels.iter().zip(out.as_chunks_mut::<4>().0.iter_mut()) {
        let [alpha, red, green, blue] = pixel.to_be_bytes();
        dst[3] = alpha;
        if alpha == 0 || alpha == 255 {
            dst[0] = red;
            dst[1] = green;
            dst[2] = blue;
        } else {
            let base = (alpha as usize) << 8;
            dst[0] = table[base | red as usize];
            dst[1] = table[base | green as usize];
            dst[2] = table[base | blue as usize];
        }
    }
}

impl<A: App> Guest<A> {
    /// Creates a guest for `app` with the app's options.
    pub fn new(
        options: Options,
        app: A,
        save_app: fn(&A) -> Vec<u8>,
        snapshot_enabled: bool,
        bridge: Bridge,
        restored: Vec<(u64, Vec<u8>)>,
    ) -> Guest<A> {
        let waker = bridge.waker();
        let initial_style = WindowStyle::from_options(&options);
        Guest {
            options,
            app,
            save_app,
            snapshot_enabled,
            bridge,
            waker,
            windows: HashMap::new(),
            pending_options: HashMap::new(),
            restored: restored.into_iter().collect(),
            initial_style,
        }
    }

    fn configure_window(&mut self, window: u64, state: &HostState) -> Result<(), String> {
        let Some(guest) = self.windows.get_mut(&window) else {
            return Err(format!("window {window:#x} is not open"));
        };
        let width = if state.width.is_finite() {
            state.width.max(1.0)
        } else {
            1.0
        };
        let height = if state.height.is_finite() {
            state.height.max(1.0)
        } else {
            1.0
        };
        let scale = if state.scale.is_finite() && state.scale > 0.0 {
            state.scale
        } else {
            1.0
        };
        if (width, height, scale) != guest.size {
            guest.resize_target(width, height, scale)?;
        }
        apply_state(&mut guest.ctx, Window::from_bits(window), state);
        Ok(())
    }
}

impl<A: App> Backend for Guest<A> {
    fn initial_style(&self) -> WindowStyle {
        self.initial_style.clone()
    }

    fn window_opened(&mut self, input: WindowOpened) -> Result<(), String> {
        if self.windows.contains_key(&input.window) {
            return Ok(());
        }
        let is_main = input.window == Window::MAIN.to_bits();
        let restored_bytes = self.restored.remove(&input.window);
        let restored = restored_bytes
            .as_deref()
            .and_then(|bytes| crate::protocol::decode::<WindowRestore>(bytes).ok());
        let pending = if is_main {
            None
        } else {
            self.pending_options.remove(&input.window)
        };
        let mut options = if is_main {
            self.options.clone()
        } else if let Some(options) = pending {
            options
        } else if let Some(style) = restored.as_ref().map(|restored| &restored.style) {
            options_from_style(&self.options, style)
        } else {
            self.options.clone()
        };
        // CPUI shares these across all windows; only the main window's options set them.
        options.themes = self.options.themes;
        options.appearance = self.options.appearance;
        options.fonts = self.options.fonts.clone();
        options.keymap = self.options.keymap.clone();
        options.locale = self.options.locale;
        options.text_scale = self.options.text_scale;
        options.zoom = self.options.zoom;
        options.app_id = self.options.app_id.clone();
        let mut ctx = make_context(&options, &self.waker);
        if !is_main && let Some(source) = self.windows.values().next() {
            ctx.copy_shared_settings_from(&source.ctx);
        }
        if let Some(context) = restored.as_ref().and_then(|restored| restored.context.as_deref()) {
            if !ctx.restore(context) {
                eprintln!("cpui-view: could not restore window state");
            }
        } else if restored.is_none()
            && let Some(bytes) = restored_bytes.as_deref()
            && !ctx.restore(bytes)
        {
            eprintln!("cpui-view: could not restore window state");
        }
        if let Some(settings) = restored.as_ref().and_then(|restored| restored.settings.as_ref())
            && !settings.apply(&mut ctx)
        {
            eprintln!("cpui-view: ignoring an invalid window settings snapshot");
        }
        let state = &input.state;
        let width = if state.width.is_finite() {
            state.width.max(1.0)
        } else {
            600.0
        };
        let height = if state.height.is_finite() {
            state.height.max(1.0)
        } else {
            400.0
        };
        let scale = if state.scale.is_finite() && state.scale > 0.0 {
            state.scale
        } else {
            1.0
        };
        let target = make_target(&options, width, height, scale)?;
        apply_state(&mut ctx, Window::from_bits(input.window), state);
        self.windows.insert(
            input.window,
            WindowGuest {
                options,
                ctx,
                target,
                size: (width, height, scale),
                scale,
                frame: Vec::new(),
                frame_size: (0, 0),
                last_ime_target: None,
                drag_cache: None,
            },
        );
        Ok(())
    }

    fn window_closed(&mut self, window: u64) {
        self.windows.remove(&window);
        self.pending_options.remove(&window);
        self.restored.remove(&window);
    }

    fn close_requested(&mut self, window: u64) -> bool {
        self.app.close_requested(Window::from_bits(window))
    }

    fn update(&mut self, input: UpdateInput) -> Result<UpdateOutput, String> {
        let windows: Vec<Window> =
            input.windows.iter().map(|window| Window::from_bits(window.window)).collect();
        let hidden: Vec<Window> = input
            .windows
            .iter()
            .filter(|window| !window.visible)
            .map(|window| Window::from_bits(window.window))
            .collect();
        let minimized: HashMap<u64, bool> =
            input.windows.iter().map(|window| (window.window, window.minimized)).collect();
        let minimized =
            move |window: Window| minimized.get(&window.to_bits()).copied().unwrap_or(false);
        let requests = update_app(
            &mut self.app,
            &windows,
            &hidden,
            &minimized,
            &self.waker,
            input.reopened,
        );
        let mut output = UpdateOutput {
            close: requests.close.iter().map(|w| w.to_bits()).collect(),
            request_close: requests.request_close.iter().map(|w| w.to_bits()).collect(),
            focus: requests.focus.iter().map(|(w, token)| (w.to_bits(), token.clone())).collect(),
            minimize: requests.minimize.iter().map(|w| w.to_bits()).collect(),
            show: requests.show.iter().map(|(w, show)| (w.to_bits(), *show)).collect(),
            quit: requests.quit,
            open: Vec::new(),
        };
        for (window, options) in requests.open {
            let bits = window.to_bits();
            let style = WindowStyle::from_options(&options);
            if !self.windows.contains_key(&bits) {
                self.pending_options.insert(bits, options);
            }
            output.open.push((bits, style));
        }
        Ok(output)
    }

    fn tick(&mut self, input: TickInput) -> Result<TickOutput, String> {
        self.configure_window(input.window, &input.state)?;
        let Guest {
            windows,
            app,
            pending_options,
            ..
        } = self;
        let mut guest = windows
            .remove(&input.window)
            .ok_or_else(|| format!("window {:#x} is not open", input.window))?;
        input.input.apply(&mut guest.ctx.input);
        let mut output = guest.ctx.frame(&mut guest.target, app);
        let mut open_windows = Vec::new();
        for (window, options) in &output.open_windows {
            let bits = window.to_bits();
            if bits != input.window && !windows.contains_key(&bits) {
                pending_options.insert(bits, options.clone());
            }
            open_windows.push((bits, WindowStyle::from_options(options)));
        }
        let target = guest.ctx.ime_target();
        let mut ime_reset = false;
        if target != guest.last_ime_target {
            guest.last_ime_target = target;
            if !guest.ctx.input.preedit.is_empty() || guest.ctx.input.preedit_cursor.is_some() {
                guest.ctx.input.preedit.clear();
                guest.ctx.input.preedit_cursor = None;
                ime_reset = true;
            }
        }
        if !output.ime
            && (!guest.ctx.input.preedit.is_empty() || guest.ctx.input.preedit_cursor.is_some())
        {
            guest.ctx.input.preedit.clear();
            guest.ctx.input.preedit_cursor = None;
            ime_reset = true;
        }
        if ime_reset {
            output.repaint = true;
        }
        let snapshot = guest.target.snapshot();
        let (width, height) = (snapshot.width, snapshot.height);
        let resized = guest.frame_size != (width, height);
        let updated = guest.frame.is_empty() || resized || output.damaged > 0.0 || output.repaint;
        if updated {
            fill_rgba(
                &mut guest.frame,
                &snapshot.pixels,
                guest.options.transparent,
            );
            guest.frame_size = (width, height);
        }
        let scale = guest.scale;
        let theme = crate::protocol::ThemeStyle::from_theme(guest.ctx.theme());
        let appearance = crate::protocol::appearance_to_u8(guest.ctx.appearance());
        let zoom = guest.ctx.zoom();
        let drag_image = output.drag_out.as_ref().and_then(|drag| {
            let label = drag.label();
            let scale = guest.scale;
            let zoom = guest.ctx.zoom();
            let theme = *guest.ctx.theme();
            if let Some(cache) = &guest.drag_cache
                && cache.label == label
                && cache.scale == scale
                && cache.zoom == zoom
                && cache.theme == theme
            {
                return Some(cache.image.clone());
            }
            let image =
                cpui::DragImage::from_label(&label, &theme, &guest.options.fonts, scale, zoom)
                    .map(|image| DragImageState::from_image(&image))?;
            guest.drag_cache = Some(DragCache {
                label,
                scale,
                zoom,
                theme,
                image: image.clone(),
            });
            Some(image)
        });
        let command = WindowCommand::from_output(
            &output,
            open_windows,
            drag_image,
            target.map(|id| id.to_bits()),
        );
        for other in windows.values_mut() {
            other.ctx.copy_shared_settings_from(&guest.ctx);
        }
        windows.insert(input.window, guest);
        Ok(TickOutput {
            window: input.window,
            command,
            has_frame: updated,
            width,
            height,
            scale,
            theme,
            appearance,
            zoom,
        })
    }

    fn frame(&self, window: u64) -> Option<(&[u8], u32, u32, f32)> {
        let guest = self.windows.get(&window)?;
        Some((
            &guest.frame,
            guest.frame_size.0,
            guest.frame_size.1,
            guest.scale,
        ))
    }

    fn accessibility(&mut self, window: u64) -> Result<Vec<u8>, String> {
        let guest = self
            .windows
            .get(&window)
            .ok_or_else(|| format!("window {window:#x} is not open"))?;
        let tree = guest.ctx.accessibility();
        bincode::serde::encode_to_vec(&tree, bincode::config::standard())
            .map_err(|error| error.to_string())
    }

    fn accessibility_action(&mut self, window: u64, request: &[u8]) -> Result<bool, String> {
        let guest = self
            .windows
            .get_mut(&window)
            .ok_or_else(|| format!("window {window:#x} is not open"))?;
        let request: cpui::accesskit::ActionRequest =
            crate::protocol::decode(request).map_err(|error| error.to_string())?;
        Ok(guest.ctx.accessibility_action(request))
    }

    fn save_state(&mut self) -> Result<Vec<u8>, String> {
        let app = if self.snapshot_enabled {
            Some((self.save_app)(&self.app))
        } else {
            None
        };
        let mut windows: Vec<(u64, Vec<u8>)> = self
            .windows
            .iter()
            .map(|(&window, guest)| {
                let restore = WindowRestore {
                    style: WindowStyle::from_options(&guest.options),
                    context: Some(guest.ctx.snapshot()),
                    settings: Some(WindowSettings::from_context(&guest.ctx)),
                };
                (window, crate::protocol::encode(&restore))
            })
            .collect();
        for (&window, options) in &self.pending_options {
            if !self.windows.contains_key(&window) {
                let restore = WindowRestore {
                    style: WindowStyle::from_options(options),
                    context: None,
                    settings: None,
                };
                windows.push((window, crate::protocol::encode(&restore)));
            }
        }
        windows.sort_by_key(|(window, _)| *window);
        let _ = &self.bridge;
        Ok(encode_envelope(app, windows))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Snapshot;
    use crate::bridge::{self, HostBuf, HostVtable};
    use crate::protocol::InputState;
    use cpui::Ui;

    struct Counter {
        count: u32,
    }

    impl App for Counter {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().p(8).gap(4).children(|ui| {
                ui.text(format_args!("Count: {}", self.count));
                if ui.button("Add").clicked() {
                    self.count += 1;
                }
            });
        }
    }

    impl Snapshot for Counter {
        fn save(&self) -> Vec<u8> {
            self.count.to_le_bytes().to_vec()
        }

        fn load(bytes: &[u8]) -> Result<Self, String> {
            let count: [u8; 4] = bytes.try_into().map_err(|_| "bad counter".to_owned())?;
            Ok(Counter {
                count: u32::from_le_bytes(count),
            })
        }
    }

    fn save_counter(app: &Counter) -> Vec<u8> {
        Snapshot::save(app)
    }

    extern "C" fn mock_wake(_: usize) {}

    extern "C" fn mock_call(
        _: *mut std::ffi::c_void,
        _: u32,
        _: *const u8,
        _: usize,
        out: *mut HostBuf,
    ) -> i32 {
        if !out.is_null() {
            // SAFETY: out is valid for the call.
            unsafe { *out = HostBuf::null() };
        }
        -1
    }

    extern "C" fn mock_free(_: *mut std::ffi::c_void, buf: HostBuf) {
        // SAFETY: the bridge only frees buffers from this host.
        unsafe { buf.free() };
    }

    extern "C" fn mock_register_waker(
        _: *mut std::ffi::c_void,
        _: extern "C" fn(*mut std::ffi::c_void),
        _: extern "C" fn(*mut std::ffi::c_void),
        _: *mut std::ffi::c_void,
    ) -> u64 {
        0
    }

    extern "C" fn mock_unregister_waker(_: *mut std::ffi::c_void, _: u64) {}

    extern "C" fn mock_waker_wake(_: usize) {}

    fn bridge() -> Bridge {
        let vtable = HostVtable {
            ctx: std::ptr::null_mut(),
            wake: mock_wake,
            call: mock_call,
            free: mock_free,
            register_waker: mock_register_waker,
            unregister_waker: mock_unregister_waker,
            waker_wake: mock_waker_wake,
        };
        bridge::Bridge::new(vtable, std::ptr::null_mut())
    }

    fn state() -> HostState {
        HostState {
            width: 220.0,
            height: 120.0,
            scale: 1.0,
            dark: false,
            focused: true,
            maximized: false,
            position: None,
            title_bar_insets: (0.0, 0.0, 0.0),
            system_text_scale: 1.0,
            monitors: Vec::new(),
            windows: vec![Window::MAIN.to_bits()],
        }
    }

    #[test]
    fn guest_ticks_serializes_accessibility_and_restores_state() {
        let options = Options::new("Test").size(220, 120);
        let mut guest = Guest::new(
            options.clone(),
            Counter { count: 7 },
            save_counter,
            true,
            bridge(),
            Vec::new(),
        );
        let state = state();
        guest
            .window_opened(WindowOpened {
                window: Window::MAIN.to_bits(),
                state: state.clone(),
            })
            .expect("window opens");
        let output = guest
            .tick(TickInput {
                window: Window::MAIN.to_bits(),
                state: state.clone(),
                input: InputState::default(),
            })
            .expect("tick succeeds");
        assert!(output.has_frame);
        assert_eq!((output.width, output.height), (220, 120));
        let (frame, width, height, _) = guest.frame(Window::MAIN.to_bits()).expect("frame");
        assert_eq!(frame.len(), (width * height * 4) as usize);

        let tree_bytes = guest.accessibility(Window::MAIN.to_bits()).expect("tree");
        let (tree, _): (cpui::accesskit::TreeUpdate, usize) =
            bincode::serde::decode_from_slice(&tree_bytes, bincode::config::standard())
                .expect("tree decodes");
        assert!(tree.nodes.iter().any(|(_, node)| node.label() == Some("Add")));

        let saved = guest.save_state().expect("save");
        let decoded = crate::snapshot::decode_envelope(&saved).expect("envelope");
        let app_bytes = decoded.app.as_deref().expect("app snapshot");
        assert!(!app_bytes.is_empty());
        assert_eq!(decoded.windows.len(), 1);
        assert_eq!(decoded.windows[0].0, Window::MAIN.to_bits());

        let restored = Counter::load(app_bytes).expect("load app");
        assert_eq!(restored.count, 7);
        let mut next = Guest::new(
            options,
            restored,
            save_counter,
            true,
            bridge(),
            decoded.windows,
        );
        next.window_opened(WindowOpened {
            window: Window::MAIN.to_bits(),
            state: state.clone(),
        })
        .expect("window reopens");
        next.tick(TickInput {
            window: Window::MAIN.to_bits(),
            state,
            input: InputState::default(),
        })
        .expect("new module ticks");
        let tree_bytes = next.accessibility(Window::MAIN.to_bits()).expect("new tree");
        let (tree, _): (cpui::accesskit::TreeUpdate, usize) =
            bincode::serde::decode_from_slice(&tree_bytes, bincode::config::standard())
                .expect("new tree decodes");
        assert!(tree.nodes.iter().any(|(_, node)| node.label() == Some("Add")));
    }

    struct MultiWindow {
        opened: bool,
    }

    impl App for MultiWindow {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.text("Multi");
        }

        fn update(&mut self, app: &mut cpui::AppControl<'_>) {
            if !self.opened {
                self.opened = true;
                app.open_window(
                    Window::named("second"),
                    Options::new("Second").size(180.0, 100.0).transparent(true),
                );
            }
        }
    }

    #[test]
    fn update_opens_windows_and_saves_their_contexts() {
        let main = Window::MAIN.to_bits();
        let second = Window::named("second").to_bits();
        let mut guest = Guest::new(
            Options::new("Multi").size(220, 120),
            MultiWindow { opened: false },
            |_| Vec::new(),
            false,
            bridge(),
            Vec::new(),
        );
        let mut both = state();
        both.windows = vec![main];
        guest
            .window_opened(WindowOpened {
                window: main,
                state: both.clone(),
            })
            .expect("main opens");

        let update = guest
            .update(UpdateInput {
                windows: vec![crate::protocol::WindowState {
                    window: main,
                    visible: true,
                    minimized: false,
                }],
                reopened: false,
            })
            .expect("update");
        assert!(update.open.iter().any(|(bits, _)| *bits == second));
        assert!(!update.quit);

        both.windows = vec![main, second];
        guest
            .window_opened(WindowOpened {
                window: second,
                state: both.clone(),
            })
            .expect("second opens");
        guest
            .tick(TickInput {
                window: second,
                state: both.clone(),
                input: InputState::default(),
            })
            .expect("second ticks");

        let saved = guest.save_state().expect("save");
        let decoded = crate::snapshot::decode_envelope(&saved).expect("envelope");
        let keys: Vec<_> = decoded.windows.iter().map(|(window, _)| *window).collect();
        assert_eq!(keys.len(), 2);
        assert!(keys.contains(&main) && keys.contains(&second));

        let mut restored = Guest::new(
            Options::new("Multi").size(220, 120),
            MultiWindow { opened: true },
            |_| Vec::new(),
            false,
            bridge(),
            decoded.windows.clone(),
        );
        restored
            .window_opened(WindowOpened {
                window: main,
                state: both.clone(),
            })
            .expect("main restores");
        restored
            .window_opened(WindowOpened {
                window: second,
                state: both,
            })
            .expect("second restores");
        let restored_second = restored.windows.get(&second).expect("second window");
        assert!(restored_second.options.transparent);
        assert_eq!(restored_second.options.title, "Second");

        guest.window_closed(second);
        let saved = guest.save_state().expect("save again");
        let decoded = crate::snapshot::decode_envelope(&saved).expect("envelope");
        assert_eq!(decoded.windows.len(), 1);
        assert_eq!(decoded.windows[0].0, main);
    }

    #[test]
    fn closing_the_last_window_makes_default_update_quit() {
        let mut guest = Guest::new(
            Options::new("Test").size(220, 120),
            Counter { count: 0 },
            save_counter,
            false,
            bridge(),
            Vec::new(),
        );
        let output = guest.update(UpdateInput::default()).expect("update");
        assert!(output.quit);
    }

    #[test]
    fn close_requested_and_unknown_windows_are_safe() {
        let options = Options::new("Test").size(220, 120);
        let mut guest = Guest::new(
            options,
            Counter { count: 0 },
            save_counter,
            false,
            bridge(),
            Vec::new(),
        );
        assert!(guest.close_requested(Window::MAIN.to_bits()));
        assert!(guest.frame(Window::MAIN.to_bits()).is_none());
        assert!(
            guest
                .tick(TickInput {
                    window: Window::MAIN.to_bits(),
                    state: state(),
                    input: InputState::default(),
                })
                .is_err()
        );
        guest.window_closed(Window::MAIN.to_bits());
    }

    struct Dragger;

    impl App for Dragger {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().p(20).children(|ui| {
                let drag = ui.button("Drag").response();
                let _ = ui.drag_out(&drag, || cpui::DragOut::text("dragged"));
            });
        }
    }

    #[test]
    fn drag_out_carries_a_rendered_rgba_picture() {
        let window = Window::MAIN.to_bits();
        let mut guest = Guest::new(
            Options::new("Drag").size(220, 120),
            Dragger,
            |_| Vec::new(),
            false,
            bridge(),
            Vec::new(),
        );
        let state = state();
        guest
            .window_opened(WindowOpened {
                window,
                state: state.clone(),
            })
            .expect("window opens");
        let mut tick = |input: InputState| {
            guest.tick(TickInput {
                window,
                state: state.clone(),
                input,
            })
        };
        tick(InputState::default()).expect("layout");
        let press = InputState {
            pointer: Some((30.0, 30.0)),
            pressed: true,
            down: true,
            ..InputState::default()
        };
        let output = tick(press).expect("press");
        assert!(output.command.drag_out.is_none());
        let moving = InputState {
            pointer: Some((90.0, 90.0)),
            down: true,
            ..InputState::default()
        };
        let output = tick(moving).expect("drag");
        let drag = output.command.drag_out.expect("drag out requested");
        assert_eq!(drag.text.as_deref(), Some("dragged"));
        let image = drag.image.expect("drag picture");
        assert!(image.width > 0 && image.height > 0);
        assert_eq!(image.rgba.len(), (image.width * image.height * 4) as usize);
        assert!(image.rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0));
        assert!(image.to_image().is_some());
    }

    #[test]
    fn host_scale_changes_rebuild_the_offscreen_target() {
        let window = Window::MAIN.to_bits();
        let mut guest = Guest::new(
            Options::new("Scale").size(220, 120),
            Counter { count: 0 },
            save_counter,
            false,
            bridge(),
            Vec::new(),
        );
        let mut state = state();
        guest
            .window_opened(WindowOpened {
                window,
                state: state.clone(),
            })
            .expect("window opens");
        fn tick(guest: &mut Guest<Counter>, state: &HostState) -> TickOutput {
            guest
                .tick(TickInput {
                    window: Window::MAIN.to_bits(),
                    state: state.clone(),
                    input: InputState::default(),
                })
                .expect("tick")
        }
        let first = tick(&mut guest, &state);
        assert_eq!((first.width, first.height, first.scale), (220, 120, 1.0));
        state.scale = 2.0;
        let scaled = tick(&mut guest, &state);
        assert_eq!((scaled.width, scaled.height, scaled.scale), (440, 240, 2.0));
        assert_eq!(
            guest.frame(window).map(|(frame, w, h, scale)| (frame.len(), w, h, scale)),
            Some(((440 * 240 * 4) as usize, 440, 240, 2.0))
        );
        state.width = 300.0;
        state.height = 150.0;
        let resized = tick(&mut guest, &state);
        assert_eq!(
            (resized.width, resized.height, resized.scale),
            (600, 300, 2.0)
        );
    }

    struct SharedZoom {
        opened: bool,
        zooming: bool,
    }

    impl App for SharedZoom {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if self.zooming && ui.window() == Window::MAIN {
                ui.set_zoom(1.5);
            }
            ui.text("Zoom");
        }

        fn update(&mut self, app: &mut cpui::AppControl<'_>) {
            if !self.opened {
                self.opened = true;
                app.open_window(Window::named("second"), Options::new("Second"));
            }
        }
    }

    #[test]
    fn shared_settings_copy_between_windows() {
        let main = Window::MAIN.to_bits();
        let second = Window::named("second").to_bits();
        let mut guest = Guest::new(
            Options::new("Main").size(220, 120),
            SharedZoom {
                opened: false,
                zooming: false,
            },
            |_| Vec::new(),
            false,
            bridge(),
            Vec::new(),
        );
        let mut both = state();
        both.windows = vec![main];
        guest
            .window_opened(WindowOpened {
                window: main,
                state: both.clone(),
            })
            .expect("main opens");
        guest
            .update(UpdateInput {
                windows: vec![crate::protocol::WindowState {
                    window: main,
                    visible: true,
                    minimized: false,
                }],
                reopened: false,
            })
            .expect("update opens second");
        both.windows = vec![main, second];
        guest
            .window_opened(WindowOpened {
                window: second,
                state: both.clone(),
            })
            .expect("second opens");
        guest.app.zooming = true;
        guest
            .tick(TickInput {
                window: main,
                state: both,
                input: InputState::default(),
            })
            .expect("main ticks");
        assert_eq!(guest.windows.get(&second).map(|g| g.ctx.zoom()), Some(1.5));
    }

    #[test]
    fn window_settings_survive_snapshot() {
        let main = Window::MAIN.to_bits();
        let options = Options::new("Settings").size(220, 120);
        let mut guest = Guest::new(
            options.clone(),
            Counter { count: 0 },
            save_counter,
            true,
            bridge(),
            Vec::new(),
        );
        let state = state();
        guest
            .window_opened(WindowOpened {
                window: main,
                state: state.clone(),
            })
            .expect("window opens");
        let light = cpui::Theme::light().with_accent(cpui::Color::hex(0x16a34a));
        let dark = cpui::Theme::dark().with_accent(cpui::Color::hex(0x22c55e));
        {
            let window = guest.windows.get_mut(&main).expect("window");
            window.ctx.set_themes(light, dark);
            window.ctx.set_appearance(cpui::Appearance::Dark);
            window.ctx.set_locale(cpui::Locale::zh_cn());
            window.ctx.set_text_scale(cpui::TextScale::Fixed(1.25));
            window.ctx.set_zoom(1.5);
        }
        let saved = guest.save_state().expect("save");
        let decoded = crate::snapshot::decode_envelope(&saved).expect("envelope");
        let mut next = Guest::new(
            options,
            Counter { count: 0 },
            save_counter,
            true,
            bridge(),
            decoded.windows,
        );
        next.window_opened(WindowOpened {
            window: main,
            state,
        })
        .expect("window restores");
        let ctx = &next.windows.get(&main).expect("window").ctx;
        let (restored_light, restored_dark) = ctx.themes();
        assert_eq!(restored_light.accent, light.accent);
        assert_eq!(restored_dark.accent, dark.accent);
        assert_eq!(ctx.appearance(), cpui::Appearance::Dark);
        assert_eq!(ctx.locale(), cpui::Locale::zh_cn());
        assert_eq!(ctx.text_scale(), cpui::TextScale::Fixed(1.25));
        assert_eq!(ctx.zoom(), 1.5);
        assert_eq!(ctx.theme().accent, dark.accent);
    }
}
