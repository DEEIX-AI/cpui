//! Multi-window IDE showcase & macOS verification demo:
//! - Workspace windows with integrated title bars and native macOS window tab groups (`tabbing_id`)
//! - Cross-window control (`ui.windows`, `ui.raise_window`, `ui.close`, `App::window_closed`)
//! - Targeted per-window `Waker` vs app-wide `app_waker` with per-window frame counters
//! - Modal child windows (`Options::modal_for`) blocking parent input and restoring focus on close
//! - Non-activating borderless floating popups (`Options::popup_for`) keeping typing focus in parent
//! - macOS keep-alive with zero windows and Dock reopen (`App::update` + `AppControl::reopened`)
//!
//! Run interactively:
//! `cargo run -p cpui --example multi_window`
//!
//! Run automated macOS live smoke verification (opens real native windows, exercises modal,
//! non-activating popup, targeted waker isolation, window close callbacks, and exits 0):
//! `CPUI_MW_SMOKE=1 cargo run -p cpui --example multi_window`

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use cpui::{App, AppControl, Appearance, IconName, Options, Tone, Ui, Window};

struct WorkspaceState {
    name: String,
    draft: String,
    frames: u32,
    tick: Arc<AtomicU32>,
    ticker_running: Arc<AtomicBool>,
}

impl WorkspaceState {
    fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            draft: String::new(),
            frames: 0,
            tick: Arc::new(AtomicU32::new(0)),
            ticker_running: Arc::new(AtomicBool::new(false)),
        }
    }

    fn stop_ticker(&self) {
        self.ticker_running.store(false, Ordering::Relaxed);
    }
}

struct SmokeState {
    step: u8,
    next_at: Instant,
    second_frames_before_wake: u32,
    main_frames_before_wake: u32,
    popup_frames: u32,
    popup_ever_focused: bool,
    modal_closed_seen: bool,
    popup_cascade_closed_seen: bool,
}

struct MultiWindowApp {
    workspaces: HashMap<Window, WorkspaceState>,
    order: Vec<Window>,
    next_id: u32,
    closed_log: Vec<String>,
    modal_parent: Option<Window>,
    popup_parent: Option<Window>,
    appearance: Appearance,
    smoke: Option<SmokeState>,
}

impl MultiWindowApp {
    fn new(smoke: bool) -> Self {
        let mut workspaces = HashMap::new();
        workspaces.insert(Window::MAIN, WorkspaceState::new("Workspace 1 (Main)"));
        Self {
            workspaces,
            order: vec![Window::MAIN],
            next_id: 2,
            closed_log: Vec::new(),
            modal_parent: None,
            popup_parent: None,
            appearance: Appearance::System,
            smoke: smoke.then(|| SmokeState {
                step: 0,
                next_at: Instant::now(),
                second_frames_before_wake: 0,
                main_frames_before_wake: 0,
                popup_frames: 0,
                popup_ever_focused: false,
                modal_closed_seen: false,
                popup_cascade_closed_seen: false,
            }),
        }
    }

    fn workspace_options(title: &str, pos: Option<(f32, f32)>) -> Options {
        let mut opts = Options::new(title)
            .size(640, 480)
            .min_size(420, 320)
            .integrated_title_bar(true)
            .tabbing_id("cpui-multi-window-workspace");
        if let Some((x, y)) = pos {
            opts = opts.position(x, y);
        }
        opts
    }

    fn modal_window() -> Window {
        Window::named("modal-confirm")
    }

    fn popup_window() -> Window {
        Window::named("floating-popup")
    }

    fn label_for(&self, window: Window) -> String {
        if let Some(ws) = self.workspaces.get(&window) {
            return ws.name.clone();
        }
        if window == Self::modal_window() {
            return "Modal Dialog".into();
        }
        if window == Self::popup_window() {
            return "Floating Popup".into();
        }
        format!("{window:?}")
    }

    fn spawn_ticker(waker: cpui::Waker, running: Arc<AtomicBool>, counter: Arc<AtomicU32>) {
        if running.swap(true, Ordering::Relaxed) {
            return;
        }
        std::thread::spawn(move || {
            while running.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
                if !running.load(Ordering::Relaxed) {
                    break;
                }
                counter.fetch_add(1, Ordering::Relaxed);
                waker.wake();
            }
        });
    }

    fn step_smoke(&mut self, ui: &mut Ui<'_>) {
        let Some(smoke) = &mut self.smoke else {
            return;
        };
        if ui.window() != Window::MAIN || Instant::now() < smoke.next_at {
            return;
        }
        let schedule = |next_at: &mut Instant, waker: cpui::Waker, ms: u64| {
            *next_at = Instant::now() + Duration::from_millis(ms);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms + 20));
                waker.wake();
            });
        };
        match smoke.step {
            0 => {
                // Step 0: Open Workspace 2 + a non-activating floating popup attached to Workspace 2.
                let w2 = Window::named(("ws", 2_u32));
                self.workspaces.insert(w2, WorkspaceState::new("Workspace 2"));
                self.order.push(w2);
                self.next_id = 3;
                let (px, py) = ui.window_position().unwrap_or((120.0, 100.0));
                ui.open_window(
                    w2,
                    Self::workspace_options("Workspace 2", Some((px + 80.0, py + 60.0))),
                );
                self.popup_parent = Some(w2);
                ui.open_window(
                    Self::popup_window(),
                    Options::new("Completions")
                        .size(280, 140)
                        .position(px + 340.0, py + 120.0)
                        .popup_for(w2),
                );
                smoke.step = 1;
                // Wait for initial window creation / Resize / ScaleFactorChanged events to settle.
                schedule(&mut smoke.next_at, ui.waker(), 600);
            }
            1 => {
                // Step 1: Capture settled frame counts, then fire targeted Waker ONLY for MAIN.
                assert!(ui.is_window_open(Window::named(("ws", 2_u32))));
                assert!(ui.is_window_open(Self::popup_window()));
                assert_eq!(ui.windows().len(), 3);
                let w2 = Window::named(("ws", 2_u32));
                smoke.main_frames_before_wake =
                    self.workspaces.get(&Window::MAIN).map_or(0, |w| w.frames);
                smoke.second_frames_before_wake = self.workspaces.get(&w2).map_or(0, |w| w.frames);
                smoke.step = 2;
                smoke.next_at = Instant::now() + Duration::from_millis(280);
                let targeted_main = ui.waker();
                std::thread::spawn(move || {
                    for _ in 0..3 {
                        std::thread::sleep(Duration::from_millis(80));
                        targeted_main.wake();
                    }
                    std::thread::sleep(Duration::from_millis(80));
                    targeted_main.wake();
                });
            }
            2 => {
                // Step 2: Assert targeted waker woke ONLY MAIN (ws2 had 0 extra frames) and popup
                // stayed non-activating. Then open Modal child of MAIN.
                let main_now = self.workspaces.get(&Window::MAIN).map_or(0, |w| w.frames);
                let w2 = Window::named(("ws", 2_u32));
                let w2_after = self.workspaces.get(&w2).map_or(0, |w| w.frames);
                eprintln!(
                    "[SMOKE] targeted wake: main_frames {} -> {}, ws2_frames {} -> {}, popup_frames={}, popup_ever_focused={}",
                    smoke.main_frames_before_wake,
                    main_now,
                    smoke.second_frames_before_wake,
                    w2_after,
                    smoke.popup_frames,
                    smoke.popup_ever_focused,
                );
                assert!(main_now >= smoke.main_frames_before_wake + 2);
                assert_eq!(
                    w2_after, smoke.second_frames_before_wake,
                    "Workspace 2 must not redraw when only MAIN waker fired"
                );
                assert!(
                    !smoke.popup_ever_focused,
                    "Non-activating popup must not steal keyboard focus on open"
                );

                let (px, py) = ui.window_position().unwrap_or((120.0, 100.0));
                self.modal_parent = Some(Window::MAIN);
                ui.open_window(
                    Self::modal_window(),
                    Options::new("Modal Confirm")
                        .size(340, 180)
                        .position(px + 120.0, py + 120.0)
                        .resizable(false)
                        .modal_for(Window::MAIN),
                );
                smoke.step = 3;
                schedule(&mut smoke.next_at, ui.waker(), 300);
            }
            3 => {
                // Step 3: Verify 4 windows open, then close Modal + Workspace 2 (closing Workspace 2
                // must automatically cascade-close its attached Popup!).
                assert!(ui.is_window_open(Self::modal_window()));
                assert_eq!(ui.windows().len(), 4);
                eprintln!("[SMOKE] 4 windows open (MAIN, ws2, popup->ws2, modal->MAIN)");
                ui.close(Self::modal_window());
                ui.close(Window::named(("ws", 2_u32)));
                smoke.step = 4;
                schedule(&mut smoke.next_at, ui.waker(), 300);
            }
            4 => {
                // Step 4: Verify cascade close + `App::window_closed` callbacks fired for all 3.
                eprintln!(
                    "[SMOKE] remaining windows={}, closed_log={:?}",
                    ui.windows().len(),
                    self.closed_log
                );
                assert_eq!(ui.windows().len(), 1);
                assert!(
                    !ui.is_window_open(Self::popup_window()),
                    "Popup attached to Workspace 2 must cascade-close when parent closes"
                );
                assert!(
                    smoke.modal_closed_seen,
                    "App::window_closed must fire for modal"
                );
                assert!(
                    smoke.popup_cascade_closed_seen,
                    "App::window_closed must fire for cascade-closed popup"
                );
                assert_eq!(self.closed_log.len(), 3);
                eprintln!("[SMOKE] PASS");
                ui.quit();
            }
            _ => {}
        }
    }

    fn ui_workspace(&mut self, ui: &mut Ui<'_>, window: Window) {
        let focused = ui.window_focused();
        let maximized = ui.window_maximized();
        let pos = ui.window_position();
        let (w, h) = ui.window_size();
        let bar = ui.title_bar_insets();

        let (title, frames, tick_val, ticking) = {
            let ws = self.workspaces.get_mut(&window).expect("workspace exists");
            ws.frames += 1;
            (
                ws.name.clone(),
                ws.frames,
                ws.tick.load(Ordering::Relaxed),
                ws.ticker_running.load(Ordering::Relaxed),
            )
        };
        ui.set_title(&title);

        let open_windows: Vec<(Window, String, bool)> = ui
            .windows()
            .iter()
            .copied()
            .map(|win| (win, self.label_for(win), win == window))
            .collect();

        ui.column().fill().children(|ui| {
            // Integrated title bar (macOS traffic lights safe area + drag region)
            let bar_bg = if focused {
                ui.theme().surface
            } else {
                ui.theme().background
            };
            ui.row()
                .w_fill()
                .min_h(bar.height.max(36.0))
                .pl(bar.left.max(12.0))
                .pr(bar.right.max(12.0))
                .gap(8)
                .bg(bar_bg)
                .drag_window()
                .children(|ui| {
                    ui.heading(&title);
                    ui.badge(if focused { "Focused" } else { "Inactive" })
                        .tone(if focused { Tone::Accent } else { Tone::Neutral });
                    ui.spacer();
                    if ui.button("New Window").icon(IconName::Plus).small().primary().clicked() {
                        let id = self.next_id;
                        self.next_id += 1;
                        let new_win = Window::named(("ws", id));
                        let name = format!("Workspace {id}");
                        let offset = pos.map(|(x, y)| (x + 36.0, y + 36.0));
                        self.workspaces.insert(new_win, WorkspaceState::new(&name));
                        self.order.push(new_win);
                        ui.open_window(new_win, Self::workspace_options(&name, offset));
                    }
                    if ui.button("Min").small().ghost().clicked() {
                        ui.minimize_window();
                    }
                    let max_label = if maximized { "Restore" } else { "Max" };
                    if ui.button(max_label).small().ghost().clicked() {
                        ui.set_window_maximized(!maximized);
                    }
                });

            ui.separator();

            // Main content
            ui.scroll().fill().p(16).gap(12).children(|ui| {
                // Live telemetry
                let pos_text = match pos {
                    Some((x, y)) => format!("({x:.0}, {y:.0})"),
                    None => "(platform managed)".into(),
                };
                ui.text(format_args!(
                    "Frames: {frames} | Ticker: {tick_val} | Size: {w:.0}×{h:.0} | Pos: {pos_text} | Open: {}",
                    open_windows.len()
                ))
                .muted();

                // Draft input (test typing while floating popup is open!)
                if let Some(ws) = self.workspaces.get_mut(&window) {
                    ui.text_input(&mut ws.draft)
                        .placeholder("Type here (stays focused even when floating popup opens)…");
                }

                // Multi-window action buttons
                ui.row().w_fill().gap(8).children(|ui| {
                    if ui.button("Open Modal Child").outline().clicked() {
                        self.modal_parent = Some(window);
                        let p = pos.map(|(x, y)| (x + 120.0, y + 120.0));
                        let mut opts = Options::new("Modal Confirmation")
                            .size(360, 190)
                            .resizable(false)
                            .modal_for(window);
                        if let Some((x, y)) = p {
                            opts = opts.position(x, y);
                        }
                        ui.open_window(Self::modal_window(), opts);
                    }

                    let popup_open = ui.is_window_open(Self::popup_window());
                    let popup_label = if popup_open {
                        "Close Floating Popup"
                    } else {
                        "Open Non-Activating Popup"
                    };
                    if ui.button(popup_label).outline().clicked() {
                        if popup_open {
                            ui.close(Self::popup_window());
                        } else {
                            self.popup_parent = Some(window);
                            let p = pos.map(|(x, y)| (x + w + 12.0, y + 80.0));
                            let mut opts = Options::new("Floating Completions")
                                .size(280, 160)
                                .popup_for(window);
                            if let Some((x, y)) = p {
                                opts = opts.position(x, y);
                            }
                            ui.open_window(Self::popup_window(), opts);
                        }
                    }
                });

                // Targeted Waker & Geometry controls
                ui.row().w_fill().gap(8).children(|ui| {
                    let ticker_label = if ticking {
                        "Stop Local 2Hz Waker"
                    } else {
                        "Start Local 2Hz Waker"
                    };
                    if ui.button(ticker_label).outline().clicked()
                        && let Some(ws) = self.workspaces.get(&window)
                    {
                        if ticking {
                            ws.stop_ticker();
                        } else {
                            Self::spawn_ticker(
                                ui.waker(),
                                Arc::clone(&ws.ticker_running),
                                Arc::clone(&ws.tick),
                            );
                        }
                    }
                    if ui.button("Wake All Windows").ghost().clicked() {
                        ui.app_waker().wake();
                    }
                    if ui.button("Resize 560×420").ghost().clicked() {
                        ui.set_window_size(560, 420);
                    }
                    let next_app = match self.appearance {
                        Appearance::System => Appearance::Dark,
                        Appearance::Dark => Appearance::Light,
                        Appearance::Light => Appearance::System,
                    };
                    if ui.button("Cycle Theme").ghost().clicked() {
                        self.appearance = next_app;
                        ui.set_appearance(next_app);
                    }
                });

                // Open windows manager (cross-window raise / close)
                ui.card().children(|ui| {
                    ui.heading("Open Windows (Cross-Window Control)");
                    for (win, label, is_self) in &open_windows {
                        ui.key(*win, |ui| {
                            ui.row().w_fill().gap(8).children(|ui| {
                                ui.text(label);
                                if *is_self {
                                    ui.badge("This").tone(Tone::Accent);
                                }
                                ui.spacer();
                                if !*is_self && ui.button("Raise").small().outline().clicked() {
                                    ui.raise_window(*win);
                                }
                                if ui.button("Close").small().ghost().clicked() {
                                    ui.close(*win);
                                }
                            });
                        });
                    }
                });

                if !self.closed_log.is_empty() {
                    ui.card().children(|ui| {
                        ui.heading("Closed History (App::window_closed)");
                        for entry in self.closed_log.iter().rev().take(5) {
                            ui.text(entry).muted();
                        }
                    });
                }
            });
        });

        self.step_smoke(ui);
    }

    fn ui_modal(&mut self, ui: &mut Ui<'_>) {
        let parent_name =
            self.modal_parent.map(|p| self.label_for(p)).unwrap_or_else(|| "Parent".into());
        ui.column().fill().p(20).gap(12).children(|ui| {
            ui.heading("Modal Window");
            ui.text(format_args!(
                "Input to '{parent_name}' is blocked while this window is open. Try clicking it!"
            ))
            .muted();
            ui.spacer();
            ui.row().w_fill().justify_end().gap(8).children(|ui| {
                if ui.button("Close & Restore Focus").primary().clicked() {
                    ui.close_window();
                }
            });
        });
    }

    fn ui_popup(&mut self, ui: &mut Ui<'_>) {
        if let Some(smoke) = &mut self.smoke {
            smoke.popup_frames += 1;
            smoke.popup_ever_focused |= ui.window_focused();
        }
        let draft = self
            .popup_parent
            .and_then(|p| self.workspaces.get(&p))
            .map(|ws| ws.draft.clone())
            .unwrap_or_default();
        let (surface, border) = (ui.theme().surface, ui.theme().border);
        ui.column()
            .fill()
            .p(12)
            .gap(8)
            .bg(surface)
            .border(1.0, border)
            .rounded(8)
            .children(|ui| {
                ui.row().w_fill().gap(8).children(|ui| {
                    ui.heading("Floating Popup");
                    ui.spacer();
                    if ui.button("×").small().ghost().clicked() {
                        ui.close_window();
                    }
                });
                ui.text("Borderless + Non-activating child window").muted();
                let preview = if draft.is_empty() {
                    "(type in parent window to stream here)"
                } else {
                    draft.as_str()
                };
                ui.text(format_args!("Live input: {preview}"));
            });
    }
}

impl App for MultiWindowApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let window = ui.window();
        if window == Self::modal_window() {
            return self.ui_modal(ui);
        }
        if window == Self::popup_window() {
            return self.ui_popup(ui);
        }
        if !self.workspaces.contains_key(&window) {
            let id = self.next_id;
            self.next_id += 1;
            self.workspaces.insert(window, WorkspaceState::new(format!("Workspace {id}")));
            self.order.push(window);
        }
        self.ui_workspace(ui, window);
    }

    fn window_closed(&mut self, window: Window) {
        let label = self.label_for(window);
        if let Some(ws) = self.workspaces.remove(&window) {
            ws.stop_ticker();
        }
        self.order.retain(|&w| w != window);
        if self.modal_parent.is_some() && window == Self::modal_window() {
            self.modal_parent = None;
            if let Some(smoke) = &mut self.smoke {
                smoke.modal_closed_seen = true;
            }
        }
        if self.popup_parent.is_some() && window == Self::popup_window() {
            self.popup_parent = None;
            if let Some(smoke) = &mut self.smoke {
                smoke.popup_cascade_closed_seen = true;
            }
        }
        self.closed_log.push(format!("Closed: {label}"));
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        if app.reopened() && app.windows().is_empty() {
            let id = self.next_id;
            self.next_id += 1;
            let name = format!("Workspace {id} (Reopened)");
            self.workspaces.insert(Window::MAIN, WorkspaceState::new(&name));
            self.order.push(Window::MAIN);
            app.open_window(Window::MAIN, Self::workspace_options(&name, None));
            return;
        }
        if app.windows().is_empty() && (self.smoke.is_some() || !cfg!(target_os = "macos")) {
            app.quit();
        }
    }
}

fn main() -> Result<(), cpui::Error> {
    let smoke = std::env::var_os("CPUI_MW_SMOKE").is_some();
    let app = MultiWindowApp::new(smoke);
    cpui::run(
        MultiWindowApp::workspace_options("Workspace 1 (Main)", Some((120.0, 100.0))),
        app,
    )
}
