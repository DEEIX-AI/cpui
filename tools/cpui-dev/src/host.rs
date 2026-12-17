//! The stable host app: owns the real window and swaps the loaded app module.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cpui::accesskit::{ActionRequest, TreeUpdate};
use cpui::{App, AppControl, Bitmap, ClipboardImage, CursorIcon, Rect, Ui, Window};
use cpui_view::protocol::{
    HostState, InputState, MonitorState, ThemeStyle, TickInput, UpdateInput, UpdateOutput,
    WindowCommand, WindowOpened, WindowState, WindowStyle, appearance_from_u8, attention_from_u8,
    cursor_from_u8,
};

use crate::module::{BuiltModule, HostBridge, HostShared, LoadedModule};

/// The dev host application passed to [`cpui::run`].
pub struct HostApp {
    shared: Arc<HostShared>,
    bridge: Arc<HostBridge>,
    active: Option<LoadedModule>,
    host_windows: Vec<u64>,
    module_windows: std::collections::HashSet<u64>,
    frame_ids: std::collections::HashMap<u64, u64>,
    bitmaps: std::collections::HashMap<u64, Bitmap>,
    commands: std::collections::HashMap<u64, Arc<WindowCommand>>,
    accessibility_trees: std::collections::HashMap<u64, TreeUpdate>,
    accessibility_dirty: std::collections::HashSet<u64>,
    pending_dialogs: std::collections::HashMap<u64, u64>,
    unavailable_dialogs: std::collections::HashMap<u64, std::collections::VecDeque<u64>>,
    last_themes: std::collections::HashMap<u64, (ThemeStyle, u8)>,
    /// Last host state sent for each window, used to preflight a reloaded module.
    host_states: std::collections::HashMap<u64, HostState>,
    titles: std::collections::HashMap<u64, String>,
    error_titles: std::collections::HashSet<u64>,
    /// A build or load error; cleared only when a new module is swapped in.
    host_error: Option<String>,
    shared_error_generation: u64,
    /// A module tick or window-open error for the active module.
    error: Option<String>,
    failed_windows: std::collections::HashSet<u64>,
}

impl HostApp {
    /// Creates a host around an initial module.
    pub fn new(
        shared: Arc<HostShared>,
        bridge: Arc<HostBridge>,
        active: LoadedModule,
        initial_title: String,
    ) -> HostApp {
        let mut titles = std::collections::HashMap::new();
        titles.insert(Window::MAIN.to_bits(), initial_title);
        HostApp {
            shared,
            bridge,
            active: Some(active),
            host_windows: Vec::new(),
            module_windows: std::collections::HashSet::new(),
            frame_ids: std::collections::HashMap::new(),
            bitmaps: std::collections::HashMap::new(),
            commands: std::collections::HashMap::new(),
            accessibility_trees: std::collections::HashMap::new(),
            accessibility_dirty: std::collections::HashSet::new(),
            pending_dialogs: std::collections::HashMap::new(),
            unavailable_dialogs: std::collections::HashMap::new(),
            last_themes: std::collections::HashMap::new(),
            host_states: std::collections::HashMap::new(),
            titles,
            error_titles: std::collections::HashSet::new(),
            host_error: None,
            shared_error_generation: 0,
            error: None,
            failed_windows: std::collections::HashSet::new(),
        }
    }

    fn set_error(&mut self, message: String) {
        crate::log::error(&message);
        self.error = Some(message);
    }

    fn set_host_error(&mut self, message: String) {
        crate::log::error(&message);
        self.host_error = Some(message.clone());
        self.shared.set_error(Some(message));
    }

    fn display_error(&self) -> Option<String> {
        self.host_error
            .clone()
            .or_else(|| self.error.clone())
            .or_else(|| self.shared.error())
    }

    fn preflight(
        module: &LoadedModule,
        input: &UpdateInput,
        states: &std::collections::HashMap<u64, HostState>,
    ) -> Result<UpdateOutput, String> {
        let output = module.update(input)?;
        let fallback = HostState {
            width: 800.0,
            height: 600.0,
            scale: 1.0,
            focused: true,
            system_text_scale: 1.0,
            ..HostState::default()
        };
        for window in &input.windows {
            let state = states.get(&window.window).cloned().unwrap_or_else(|| fallback.clone());
            module.window_opened(&WindowOpened {
                window: window.window,
                state: state.clone(),
            })?;
            module.tick(&TickInput {
                window: window.window,
                state,
                input: InputState::default(),
            })?;
        }
        Ok(output)
    }

    fn swap(&mut self, built: BuiltModule, input: &UpdateInput) -> Option<UpdateOutput> {
        let BuiltModule {
            path,
            changed,
            build,
        } = built;
        let started = Instant::now();
        let snapshot = match self.active.as_ref().map(|active| active.save_state()) {
            Some(Ok(bytes)) => bytes,
            Some(Err(error)) => {
                crate::log::warning(&format!("could not save module state: {error}"));
                Vec::new()
            }
            None => Vec::new(),
        };
        self.bridge.begin_swap();
        match LoadedModule::load(&path, &self.bridge, &snapshot) {
            Ok(module) => match Self::preflight(&module, input, &self.host_states) {
                Ok(output) => {
                    self.bridge.route_old();
                    self.active = None;
                    self.bridge.commit_swap();
                    self.active = Some(module);
                    self.module_windows.clear();
                    self.frame_ids.clear();
                    self.commands.clear();
                    self.accessibility_trees.clear();
                    self.accessibility_dirty.clear();
                    self.pending_dialogs.clear();
                    self.unavailable_dialogs.clear();
                    self.last_themes.clear();
                    self.failed_windows.clear();
                    self.error = None;
                    self.host_error = None;
                    self.shared.set_error(None);
                    crate::log::hmr(&changed, build + started.elapsed());
                    Some(output)
                }
                Err(error) => {
                    // Release the rejected module's services while the staging hub is active, so
                    // adopted single instances return to the old hub before it is dropped.
                    drop(module);
                    self.bridge.abort_swap();
                    let _ = std::fs::remove_file(&path);
                    self.set_host_error(format!("new module failed: {error}"));
                    None
                }
            },
            Err(error) => {
                self.bridge.abort_swap();
                let _ = std::fs::remove_file(&path);
                self.set_host_error(format!("module load failed: {error}"));
                None
            }
        }
    }

    fn apply_requests(&mut self, app: &mut AppControl<'_>, output: UpdateOutput) {
        if output.quit {
            app.quit();
        }
        for (bits, style) in output.open {
            self.titles.entry(bits).or_insert_with(|| style.title.clone());
            app.open_window(Window::from_bits(bits), options_from_style(&style));
        }
        for bits in output.close {
            app.close_window(Window::from_bits(bits));
        }
        for bits in output.request_close {
            app.request_close(Window::from_bits(bits));
        }
        for (bits, token) in output.focus {
            app.focus_window_with_token(Window::from_bits(bits), token.as_deref());
        }
        for bits in output.minimize {
            app.minimize_window(Window::from_bits(bits));
        }
        for (bits, show) in output.show {
            let window = Window::from_bits(bits);
            if show {
                app.show_window(window);
            } else {
                app.hide_window(window);
            }
        }
    }

    fn host_state(ui: &Ui<'_>, windows: Vec<u64>) -> HostState {
        let zoom = ui.zoom();
        let zoom = if zoom.is_finite() && zoom > 0.0 {
            zoom
        } else {
            1.0
        };
        // The guest applies the interface zoom itself, so send the unzoomed logical size and the
        // display scale without zoom; otherwise zoom is applied twice in the Offscreen target.
        let (width, height) = ui.window_size();
        let insets = ui.title_bar_insets();
        HostState {
            width: width * zoom,
            height: height * zoom,
            scale: ui.scale_factor() / zoom,
            dark: ui.theme().is_dark(),
            focused: ui.window_focused(),
            maximized: ui.window_maximized(),
            position: ui.window_position(),
            title_bar_insets: (insets.left, insets.right, insets.height),
            system_text_scale: ui.system_text_scale(),
            monitors: ui.monitors().iter().copied().map(MonitorState::from_monitor).collect(),
            windows,
        }
    }

    fn apply_command(
        &mut self,
        ui: &mut Ui<'_>,
        window: u64,
        command: &WindowCommand,
        oneshot: bool,
    ) {
        if let Some(title) = &command.title {
            self.titles.insert(window, title.clone());
            ui.set_title(title);
        }
        if let Some(fullscreen) = command.fullscreen {
            ui.set_fullscreen(fullscreen);
        }
        if let Some(always_on_top) = command.always_on_top {
            ui.set_always_on_top(always_on_top);
        }
        if let Some(click_through) = command.click_through {
            ui.set_click_through(click_through);
        }
        if let Some((x, y)) = command.position {
            ui.set_window_position(x, y);
        }
        if let Some((w, h)) = command.size {
            ui.set_window_size(w, h);
        }
        if command.minimize {
            ui.minimize_window();
        }
        if let Some(maximized) = command.maximized {
            ui.set_window_maximized(maximized);
        }
        if command.focus {
            ui.focus_window();
        }
        if let Some(menu) = command.window_menu {
            ui.show_window_menu(menu.0, menu.1);
        }
        if command.drag_window {
            ui.drag_window();
        }
        if command.close_window {
            ui.close_window();
        }
        if command.request_close {
            ui.request_close();
        }
        if command.hide_window {
            ui.hide_window();
        }
        if command.quit {
            ui.quit();
        }
        match command.attention {
            Some(Some(code)) => ui.request_attention(attention_from_u8(code)),
            Some(None) => ui.cancel_attention(),
            None => {}
        }
        if let Some(badge) = &command.badge {
            match badge {
                Some(text) => ui.set_badge(text),
                None => ui.clear_badge(),
            }
        }
        ui.set_cursor(cursor_from_u8(command.cursor).unwrap_or(CursorIcon::Default));
        let area = command.ime_area.map(|(x, y, w, h)| Rect::new(x, y, w, h));
        ui.set_host_ime(command.ime, area);
        ui.set_host_ime_target(command.ime_target.map(cpui::Id::from_bits));
        if command.repaint {
            ui.request_repaint();
        }
        if let Some(ms) = command.wake_ms {
            if ms.is_finite() && ms >= 0.0 {
                ui.request_repaint_after(Duration::from_secs_f32(ms / 1000.0));
            }
        }
        if command.title_bar_double_click {
            ui.host_title_bar_double_click();
        }
        if !oneshot {
            return;
        }
        if let Some(text) = &command.clipboard_text {
            ui.copy_text(text);
        }
        if let Some(png) = &command.clipboard_image {
            if let Some(image) = ClipboardImage::from_png(png.clone()) {
                ui.copy_image(image);
            }
        }
        if let Some(drag) = &command.drag_out {
            let image = drag.image.as_ref().and_then(|image| image.to_image());
            ui.host_drag_out(drag.to_drag_out(), image);
        }
        if let Some((guest_id, dialog)) = &command.file_dialog {
            if let std::collections::hash_map::Entry::Vacant(entry) =
                self.pending_dialogs.entry(window)
            {
                ui.show_file_dialog(*guest_id, dialog.to_dialog());
                entry.insert(*guest_id);
            } else {
                self.unavailable_dialogs.entry(window).or_default().push_back(*guest_id);
            }
        }
        for (bits, style) in &command.open_windows {
            self.titles.entry(*bits).or_insert_with(|| style.title.clone());
            ui.open_window(Window::from_bits(*bits), options_from_style(style));
        }
    }

    fn tick_window(&mut self, ui: &mut Ui<'_>, window: u64) {
        let frame_id = ui.frame_id();
        let first = self.frame_ids.get(&window).copied() != Some(frame_id);
        let mut restore_title = false;
        let mut wake_others = false;
        if first && !self.failed_windows.contains(&window) {
            let mut windows = self.host_windows.clone();
            if !windows.contains(&window) {
                windows.push(window);
            }
            let state = Self::host_state(ui, windows);
            self.host_states.insert(window, state.clone());
            let mut window_ready = true;
            if !self.module_windows.contains(&window) {
                let opened = WindowOpened {
                    window,
                    state: state.clone(),
                };
                match self.active.as_ref().map(|active| active.window_opened(&opened)) {
                    Some(Ok(())) => {
                        self.module_windows.insert(window);
                    }
                    Some(Err(error)) => {
                        self.set_error(format!("window open failed: {error}"));
                        self.failed_windows.insert(window);
                        window_ready = false;
                    }
                    None => {}
                }
            }
            if window_ready {
                let mut input = InputState::from_input(ui.input());
                let host_file_dialog = ui.input().file_dialog.clone();
                let host_unavailable = ui.input().file_dialog_unavailable;
                if host_file_dialog.is_some() || host_unavailable.is_some() {
                    if let Some(guest_id) = self.pending_dialogs.remove(&window) {
                        if let Some((_, paths)) = host_file_dialog {
                            input.file_dialog = Some((guest_id, paths));
                            input.file_dialog_unavailable = None;
                        } else {
                            input.file_dialog = None;
                            input.file_dialog_unavailable = Some(guest_id);
                        }
                    } else {
                        input.file_dialog = None;
                        input.file_dialog_unavailable = None;
                    }
                }
                if input.file_dialog_unavailable.is_none()
                    && let Some(queue) = self.unavailable_dialogs.get_mut(&window)
                    && let Some(id) = queue.pop_front()
                {
                    input.file_dialog_unavailable = Some(id);
                }
                let tick = TickInput {
                    window,
                    state,
                    input,
                };
                let result = self.active.as_ref().map(|active| active.tick(&tick));
                match result {
                    Some(Ok(output)) => {
                        if output.has_frame {
                            if let Some(active) = &self.active {
                                if let Some((rgba, width, height, _scale)) = active.frame(window) {
                                    if let Some(bitmap) = Bitmap::from_rgba(width, height, rgba) {
                                        self.bitmaps.insert(window, bitmap);
                                    }
                                }
                            }
                        }
                        let theme_style = (output.theme.clone(), output.appearance);
                        let theme_changed =
                            self.last_themes.get(&window).is_none_or(|last| last != &theme_style);
                        if theme_changed {
                            ui.set_appearance(appearance_from_u8(output.appearance));
                            ui.set_theme(output.theme.to_theme());
                            self.last_themes.insert(window, theme_style);
                        }
                        if output.zoom.is_finite() && output.zoom > 0.0 {
                            ui.set_zoom(output.zoom);
                        }
                        wake_others = self.host_windows.len() > 1
                            && (output.command.damaged > 0.0 || output.command.repaint);
                        if output.has_frame {
                            self.accessibility_dirty.insert(window);
                        }
                        self.commands.insert(window, Arc::new(output.command));
                        self.failed_windows.remove(&window);
                        if self.failed_windows.is_empty() {
                            self.error = None;
                        }
                        let still_error = self.host_error.is_some() || self.error.is_some();
                        restore_title = !still_error && self.error_titles.remove(&window);
                    }
                    Some(Err(error)) => {
                        self.set_error(format!("tick failed: {error}"));
                        self.failed_windows.insert(window);
                    }
                    None => {}
                }
                if let Some(command) = self.commands.get(&window).cloned() {
                    if !self.failed_windows.contains(&window) {
                        self.apply_command(ui, window, &command, true);
                    }
                }
                if restore_title {
                    let title = self.titles.get(&window).cloned().unwrap_or_default();
                    ui.set_title(title);
                    ui.close_toast("cpui-dev-error");
                }
                if wake_others {
                    // A shared app state change may change what other windows show.
                    self.shared.wake();
                }
            }
            self.frame_ids.insert(window, frame_id);
        } else if let Some(command) = self.commands.get(&window).cloned() {
            if !self.failed_windows.contains(&window) {
                self.apply_command(ui, window, &command, false);
            }
        }
        let display_error = self.display_error();
        if let Some(bitmap) = self.bitmaps.get(&window) {
            let (width, height) = bitmap.size();
            let scale = ui.scale_factor().max(0.1);
            ui.image(bitmap).size(width as f32 / scale, height as f32 / scale);
        } else if let Some(error) = display_error.clone() {
            ui.column().w_fill().p(16).gap(8).children(|ui| {
                ui.heading("CPUI dev");
                ui.text(error).muted();
            });
        } else {
            ui.text("Starting…").muted();
        }
        if let Some(error) = display_error {
            if self.bitmaps.contains_key(&window) {
                // Keep the last frame visible; report the failure in the window title and a toast.
                self.error_titles.insert(window);
                ui.set_title(format!(
                    "CPUI dev — error: {}",
                    error.lines().next().unwrap_or("")
                ));
                ui.toast("CPUI dev module error")
                    .description(error)
                    .danger()
                    .key("cpui-dev-error")
                    .persistent();
            }
        }
    }
}

impl App for HostApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let window = ui.window().to_bits();
        let generation = self.shared.error_generation();
        if generation != self.shared_error_generation {
            self.shared_error_generation = generation;
            if let Some(error) = self.shared.error() {
                self.host_error = Some(error);
            }
        }
        self.tick_window(ui, window);
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        let artifact = self.shared.take_artifact();
        self.shared.set_waker(app.waker());
        let current: Vec<u64> = app.windows().iter().map(|w| w.to_bits()).collect();
        let removed: Vec<u64> = self
            .module_windows
            .iter()
            .copied()
            .filter(|window| !current.contains(window))
            .collect();
        if let Some(active) = &self.active {
            for &window in &removed {
                active.window_closed(window);
            }
        }
        for window in removed {
            self.module_windows.remove(&window);
            self.frame_ids.remove(&window);
            self.bitmaps.remove(&window);
            self.commands.remove(&window);
            self.accessibility_trees.remove(&window);
            self.accessibility_dirty.remove(&window);
            self.pending_dialogs.remove(&window);
            self.unavailable_dialogs.remove(&window);
            self.failed_windows.remove(&window);
            self.titles.remove(&window);
            self.error_titles.remove(&window);
            self.last_themes.remove(&window);
            self.host_states.remove(&window);
        }
        self.host_windows = current.clone();
        self.module_windows.retain(|bits| current.contains(bits));
        self.frame_ids.retain(|bits, _| current.contains(bits));
        self.bitmaps.retain(|bits, _| current.contains(bits));
        self.commands.retain(|bits, _| current.contains(bits));
        self.accessibility_trees.retain(|bits, _| current.contains(bits));
        self.accessibility_dirty.retain(|bits| current.contains(bits));
        self.pending_dialogs.retain(|bits, _| current.contains(bits));
        self.unavailable_dialogs.retain(|bits, _| current.contains(bits));
        self.last_themes.retain(|bits, _| current.contains(bits));
        self.titles.retain(|bits, _| current.contains(bits));
        self.error_titles.retain(|bits| current.contains(bits));
        self.failed_windows.retain(|bits| current.contains(bits));
        self.host_states.retain(|bits, _| current.contains(bits));
        let mut states = Vec::new();
        for &bits in &current {
            let window = Window::from_bits(bits);
            states.push(WindowState {
                window: bits,
                visible: app.is_window_visible(window),
                minimized: app.is_window_minimized(window),
            });
        }
        let input = UpdateInput {
            windows: states,
            reopened: app.reopened(),
        };
        let preflighted = artifact.and_then(|module| self.swap(module, &input));
        if let Some(output) = preflighted {
            self.apply_requests(app, output);
        } else {
            let result = self.active.as_ref().map(|active| active.update(&input));
            match result {
                Some(Ok(output)) => self.apply_requests(app, output),
                Some(Err(error)) => self.set_error(format!("update failed: {error}")),
                None => {}
            }
        }
        if self.host_windows.is_empty() && self.active.is_none() {
            app.quit();
        }
    }

    fn close_requested(&mut self, window: Window) -> bool {
        self.active
            .as_ref()
            .is_none_or(|active| active.close_requested(window.to_bits()))
    }

    fn host_accessibility(&mut self, window: Window) -> Option<TreeUpdate> {
        let bits = window.to_bits();
        if !self.accessibility_dirty.contains(&bits)
            && let Some(tree) = self.accessibility_trees.get(&bits)
        {
            return Some(tree.clone());
        }
        let active = self.active.as_ref()?;
        let bytes = active.accessibility(bits).ok()?;
        let tree = cpui_view::protocol::decode::<TreeUpdate>(&bytes).ok()?;
        self.accessibility_trees.insert(bits, tree.clone());
        self.accessibility_dirty.remove(&bits);
        Some(tree)
    }

    fn host_accessibility_action(&mut self, window: Window, request: ActionRequest) -> bool {
        let handled = {
            let Some(active) = self.active.as_ref() else {
                return false;
            };
            let Ok(bytes) = bincode::serde::encode_to_vec(&request, bincode::config::standard())
            else {
                return false;
            };
            active.accessibility_action(window.to_bits(), &bytes)
        };
        if handled {
            self.accessibility_dirty.insert(window.to_bits());
        }
        handled
    }
}

impl Drop for HostApp {
    fn drop(&mut self) {
        // Destroy the module before the shared bridge state is dropped.
        self.active.take();
    }
}

fn options_from_style(style: &WindowStyle) -> cpui::Options {
    style.to_options()
}

/// Loads the initial module copy and runs the host window.
pub fn run_initial(
    artifact: &Path,
    snapshot: &[u8],
    shared: Arc<HostShared>,
    sequence: u64,
) -> Result<(), String> {
    let copy = crate::module::copy_library(artifact, sequence)?;
    let bridge = Arc::new(HostBridge::new(shared.clone()));
    let module = LoadedModule::load(&copy, &bridge, snapshot)?;
    let style = module.initial_style()?;
    let options = style.to_options();
    let app = HostApp::new(shared, bridge, module, style.title);
    cpui::run(options, app).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn fixture_extension() -> &'static str {
        if cfg!(windows) {
            "dll"
        } else if cfg!(target_os = "macos") {
            "dylib"
        } else {
            "so"
        }
    }

    fn fixture_outputs() -> (String, String) {
        let update = cpui_view::protocol::encode(&UpdateOutput::default());
        let tick = cpui_view::protocol::TickOutput {
            window: 0,
            command: WindowCommand::default(),
            has_frame: false,
            width: 0,
            height: 0,
            scale: 1.0,
            theme: ThemeStyle::from_theme(&cpui::Theme::light()),
            appearance: 0,
            zoom: 1.0,
        };
        let tick = cpui_view::protocol::encode(&tick);
        assert!(!update.is_empty() && !tick.is_empty());
        (format!("{update:?}"), format!("{tick:?}"))
    }

    /// Builds a tiny cdylib exporting the module ABI, with stub entry points.
    #[allow(clippy::too_many_arguments)]
    fn compile_fixture(
        label: &str,
        abi: u32,
        fingerprint: u64,
        marker: &Path,
        fail_init: bool,
        fail_update: bool,
        fail_tick: bool,
    ) -> std::path::PathBuf {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let dir =
            std::env::temp_dir().join(format!("cpui-dev-test-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create fixture dir");
        let source = dir.join(format!("{label}.rs"));
        let output = dir.join(format!("{label}.{}", fixture_extension()));
        let (update_bytes, tick_bytes) = fixture_outputs();
        let text = format!(
            r#"
use std::ffi::c_void;
#[repr(C)]
pub struct HostBuf {{ ptr: *mut u8, len: usize, cap: usize }}
const ABI: u32 = {abi};
const FINGERPRINT: u64 = {fingerprint};
const MARKER: &str = {marker:?};
const FAIL_INIT: bool = {fail_init};
const FAIL_UPDATE: bool = {fail_update};
const FAIL_TICK: bool = {fail_tick};
const UPDATE_BYTES: &[u8] = &{update_bytes};
const TICK_BYTES: &[u8] = &{tick_bytes};
fn set_bytes(out: *mut HostBuf, bytes: &[u8]) {{
    if !out.is_null() {{
        let mut bytes = bytes.to_vec();
        let buf = HostBuf {{ ptr: bytes.as_mut_ptr(), len: bytes.len(), cap: bytes.capacity() }};
        std::mem::forget(bytes);
        unsafe {{ *out = buf; }}
    }}
}}
fn set_error(out: *mut HostBuf, message: &str) {{
    set_bytes(out, message.as_bytes());
}}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_abi_version() -> u32 {{ ABI }}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_abi_fingerprint() -> u64 {{ FINGERPRINT }}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_create(_: *const c_void, _: *const u8, _: usize, error: *mut HostBuf) -> *mut c_void {{
    if FAIL_INIT {{
        set_error(error, "fixture init failed");
        return std::ptr::null_mut();
    }}
    1 as *mut c_void
}}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_destroy(_: *mut c_void) {{ let _ = std::fs::write(MARKER, b"destroyed"); }}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_initial_style(_: *mut c_void, _: *mut HostBuf) -> i32 {{ 0 }}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_window_opened(_: *mut c_void, _: *const u8, _: usize, _: *mut HostBuf) -> i32 {{ 0 }}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_window_closed(_: *mut c_void, _: u64) {{}}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_close_requested(_: *mut c_void, _: u64) -> i32 {{ 1 }}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_update(_: *mut c_void, _: *const u8, _: usize, out: *mut HostBuf) -> i32 {{
    if FAIL_UPDATE {{
        set_error(out, "fixture update failed");
        return 1;
    }}
    set_bytes(out, UPDATE_BYTES);
    0
}}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_tick(_: *mut c_void, _: *const u8, _: usize, out: *mut HostBuf) -> i32 {{
    if FAIL_TICK {{
        set_error(out, "fixture tick failed");
        return 1;
    }}
    set_bytes(out, TICK_BYTES);
    0
}}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_frame(_: *mut c_void, _: u64, _: *mut u32, _: *mut u32, _: *mut f32) -> *const u8 {{ std::ptr::null() }}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_accessibility(_: *mut c_void, _: u64, _: *mut HostBuf) -> i32 {{ 0 }}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_accessibility_action(_: *mut c_void, _: u64, _: *const u8, _: usize) -> i32 {{ 0 }}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_save_state(_: *mut c_void, _: *mut HostBuf) -> i32 {{ 0 }}
#[unsafe(no_mangle)] pub extern "C" fn cpui_view_free(_: *mut c_void, buf: HostBuf) {{
    if !buf.ptr.is_null() {{
        drop(unsafe {{ Vec::from_raw_parts(buf.ptr, buf.len, buf.cap) }});
    }}
}}
"#
        );
        std::fs::write(&source, text).expect("write fixture");
        let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
        let result = Command::new(rustc)
            .arg("--crate-type=cdylib")
            .arg("--edition=2021")
            .arg("-o")
            .arg(&output)
            .arg(&source)
            .output()
            .expect("run rustc");
        assert!(
            result.status.success(),
            "fixture build failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        output
    }

    #[test]
    fn loading_a_module_with_another_abi_version_is_rejected() {
        let shared = HostShared::new();
        let bridge = Arc::new(HostBridge::new(shared));
        let dll = compile_fixture(
            "wrong_abi",
            cpui_view::ABI_VERSION + 1,
            cpui_view::ABI_FINGERPRINT,
            &std::env::temp_dir().join("unused-marker"),
            false,
            false,
            false,
        );
        let error = LoadedModule::load(&dll, &bridge, &[]).err().expect("ABI mismatch fails");
        assert!(error.contains("ABI version"), "{error}");
        assert!(error.contains("does not match"), "{error}");
        let _ = std::fs::remove_file(dll);
    }

    #[test]
    fn loading_a_module_with_another_abi_fingerprint_is_rejected() {
        let shared = HostShared::new();
        let bridge = Arc::new(HostBridge::new(shared));
        let dll = compile_fixture(
            "wrong_fingerprint",
            cpui_view::ABI_VERSION,
            cpui_view::ABI_FINGERPRINT ^ 1,
            &std::env::temp_dir().join("unused-marker"),
            false,
            false,
            false,
        );
        let error = LoadedModule::load(&dll, &bridge, &[])
            .err()
            .expect("ABI fingerprint mismatch fails");
        assert!(error.contains("fingerprint"), "{error}");
        assert!(error.contains("does not match"), "{error}");
        let _ = std::fs::remove_file(dll);
    }

    fn test_input() -> UpdateInput {
        UpdateInput {
            windows: vec![WindowState {
                window: Window::MAIN.to_bits(),
                visible: true,
                minimized: false,
            }],
            reopened: false,
        }
    }

    #[test]
    fn swap_failure_keeps_the_old_module_and_success_destroys_it() {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos();
        let old_marker = std::env::temp_dir().join(format!("cpui-dev-old-{stamp}.txt"));
        let new_marker = std::env::temp_dir().join(format!("cpui-dev-new-{stamp}.txt"));
        let bad_marker = std::env::temp_dir().join(format!("cpui-dev-bad-{stamp}.txt"));
        let init_marker = std::env::temp_dir().join(format!("cpui-dev-init-{stamp}.txt"));
        let fail_update_marker = std::env::temp_dir().join(format!("cpui-dev-upd-{stamp}.txt"));
        let fail_tick_marker = std::env::temp_dir().join(format!("cpui-dev-tick-{stamp}.txt"));
        let old_dll = compile_fixture(
            "old",
            cpui_view::ABI_VERSION,
            cpui_view::ABI_FINGERPRINT,
            &old_marker,
            false,
            false,
            false,
        );
        let bad_dll = compile_fixture(
            "bad",
            cpui_view::ABI_VERSION + 1,
            cpui_view::ABI_FINGERPRINT,
            &bad_marker,
            false,
            false,
            false,
        );
        let init_dll = compile_fixture(
            "init",
            cpui_view::ABI_VERSION,
            cpui_view::ABI_FINGERPRINT,
            &init_marker,
            true,
            false,
            false,
        );
        let fail_update_dll = compile_fixture(
            "fail_update",
            cpui_view::ABI_VERSION,
            cpui_view::ABI_FINGERPRINT,
            &fail_update_marker,
            false,
            true,
            false,
        );
        let fail_tick_dll = compile_fixture(
            "fail_tick",
            cpui_view::ABI_VERSION,
            cpui_view::ABI_FINGERPRINT,
            &fail_tick_marker,
            false,
            false,
            true,
        );
        let new_dll = compile_fixture(
            "new",
            cpui_view::ABI_VERSION,
            cpui_view::ABI_FINGERPRINT,
            &new_marker,
            false,
            false,
            false,
        );
        let input = test_input();

        let old_copy = crate::module::copy_library(&old_dll, 7_000_000 + (stamp % 100_000) as u64)
            .expect("copy old module");
        let shared = HostShared::new();
        let bridge = Arc::new(HostBridge::new(shared.clone()));
        let module = LoadedModule::load(&old_copy, &bridge, &[]).expect("load old module");
        let mut app = HostApp::new(shared.clone(), bridge.clone(), module, "Test".into());
        assert!(app.active.is_some());

        assert!(app.swap(BuiltModule::new(bad_dll.clone()), &input).is_none());
        assert!(
            app.active.is_some(),
            "old module stays after a load failure"
        );
        assert!(
            app.host_error
                .as_deref()
                .is_some_and(|error| error.contains("module load failed")),
            "{:?}",
            app.host_error
        );
        assert!(shared.error().is_some());
        assert!(
            !old_marker.exists(),
            "old module was not destroyed on failure"
        );

        assert!(app.swap(BuiltModule::new(init_dll.clone()), &input).is_none());
        assert!(
            app.active.is_some(),
            "old module stays after a failed module initialization"
        );
        assert!(
            app.host_error
                .as_deref()
                .is_some_and(|error| error.contains("fixture init failed")),
            "{:?}",
            app.host_error
        );
        assert!(shared.error().is_some());
        assert!(!old_marker.exists());

        assert!(app.swap(BuiltModule::new(fail_update_dll.clone()), &input).is_none());
        assert!(
            app.active.is_some(),
            "old module stays after a failed update"
        );
        assert!(
            app.host_error
                .as_deref()
                .is_some_and(|error| error.contains("new module failed")),
            "{:?}",
            app.host_error
        );
        assert!(
            !old_marker.exists(),
            "old module was destroyed after a failed update"
        );
        assert!(
            fail_update_marker.exists(),
            "rejected module was not destroyed after update"
        );

        assert!(app.swap(BuiltModule::new(fail_tick_dll.clone()), &input).is_none());
        assert!(app.active.is_some(), "old module stays after a failed tick");
        assert!(
            app.host_error
                .as_deref()
                .is_some_and(|error| error.contains("new module failed")),
            "{:?}",
            app.host_error
        );
        assert!(
            !old_marker.exists(),
            "old module was destroyed after a failed tick"
        );
        assert!(
            fail_tick_marker.exists(),
            "rejected module was not destroyed after tick"
        );

        assert!(app.swap(BuiltModule::new(new_dll.clone()), &input).is_some());
        assert!(app.active.is_some());
        assert!(app.host_error.is_none());
        assert!(shared.error().is_none());
        assert!(old_marker.exists(), "the replaced module was not destroyed");
        drop(app);
        assert!(new_marker.exists(), "the active module was not destroyed");
        let _ = std::fs::remove_file(old_copy);
        let _ = std::fs::remove_file(old_dll);
        let _ = std::fs::remove_file(bad_dll);
        let _ = std::fs::remove_file(init_dll);
        let _ = std::fs::remove_file(fail_update_dll);
        let _ = std::fs::remove_file(fail_tick_dll);
        let _ = std::fs::remove_file(new_dll);
        let _ = std::fs::remove_file(old_marker);
        let _ = std::fs::remove_file(new_marker);
        let _ = std::fs::remove_file(bad_marker);
        let _ = std::fs::remove_file(init_marker);
        let _ = std::fs::remove_file(fail_update_marker);
        let _ = std::fs::remove_file(fail_tick_marker);
    }
}
