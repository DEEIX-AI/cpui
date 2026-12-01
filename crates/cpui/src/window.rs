//! Multiple windows: window identity, opening and closing.

use std::hash::Hash;

use crate::app::Options;
use crate::id::Id;
use crate::ui::Ui;

/// Safe-area insets of an [integrated title bar](Options::integrated_title_bar), in logical
/// pixels.
///
/// Use [`left`](Self::left) and [`right`](Self::right) to keep title-bar controls clear of the
/// system window buttons, and [`height`](Self::height) as the minimum bar height. All fields are
/// zero when the window uses a standard title bar or is full screen.
///
/// # Examples
///
/// ```
/// use cpui::TitleBarInsets;
///
/// let insets = TitleBarInsets::new(78.0, 0.0, 28.0);
/// assert_eq!((insets.left, insets.right, insets.height), (78.0, 0.0, 28.0));
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[non_exhaustive]
pub struct TitleBarInsets {
    /// Width reserved on the left for window controls (such as macOS traffic lights).
    pub left: f32,
    /// Width reserved on the right for window controls.
    pub right: f32,
    /// Height of the integrated title bar.
    pub height: f32,
}

impl TitleBarInsets {
    /// Returns title-bar insets with the given left, right and height in logical pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::TitleBarInsets;
    ///
    /// let insets = TitleBarInsets::new(72.0, 0.0, 28.0);
    /// assert_eq!(insets.height, 28.0);
    /// ```
    pub const fn new(left: f32, right: f32, height: f32) -> TitleBarInsets {
        TitleBarInsets {
            left,
            right,
            height,
        }
    }
}

/// A window of the application.
///
/// The main window opened by [`run`](crate::run) is [`Window::MAIN`]. Other windows are opened by
/// name with [`Ui::open_window`].
///
/// All windows share one [`App`](crate::App): every window calls [`App::ui`](crate::App::ui) when
/// it draws a frame, and [`Ui::window`] tells which window is being built.
///
/// # Examples
///
/// ```
/// use cpui::{App, Options, Ui, Window};
///
/// #[derive(Default)]
/// struct Notes {
///     autosave: bool,
/// }
///
/// impl App for Notes {
///     fn ui(&mut self, ui: &mut Ui<'_>) {
///         if ui.window() == Window::named("settings") {
///             ui.switch(&mut self.autosave, "Autosave");
///             return;
///         }
///         if ui.button("Settings…").clicked() {
///             ui.open_window(Window::named("settings"), Options::new("Settings").size(360, 240));
///         }
///     }
/// }
/// # cpui::doctest::run(Notes::default());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Window(Id);

impl Window {
    /// The main window: the one opened by [`run`](crate::run).
    pub const MAIN: Window = Window(Id::ROOT);

    /// Returns the window named `key`. The same name is always the same window.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Window;
    ///
    /// assert_eq!(Window::named("settings"), Window::named("settings"));
    /// assert_ne!(Window::named("settings"), Window::MAIN);
    /// // Several windows of the same kind can be told apart by number.
    /// assert_ne!(Window::named(("document", 1)), Window::named(("document", 2)));
    /// ```
    pub fn named(key: impl Hash) -> Window {
        Window(Id::ROOT.with(("window", key)))
    }
}

impl Ui<'_> {
    /// Returns the window being built.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Window;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.window() == Window::MAIN {
    ///     ui.title("Main window");
    /// } else {
    ///     ui.title("Settings");
    /// }
    /// # });
    /// ```
    pub fn window(&self) -> Window {
        self.ctx.window
    }

    /// Opens `window` after this frame, or raises it if open.
    ///
    /// The title, size, position, minimum size, resizability, full screen and icon in `options`
    /// apply to the new window. All windows share the theme, appearance, fonts, keymap and
    /// locale, and these settings in `options` are ignored. iOS and Android have a single window, and the request is
    /// ignored there.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::{Options, Window};
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("About").clicked() {
    ///     let options = Options::new("About").size(320, 200).resizable(false);
    ///     ui.open_window(Window::named("about"), options);
    /// }
    /// # });
    /// ```
    pub fn open_window(&mut self, window: Window, options: Options) {
        self.ctx.open_windows.push((window, options));
    }

    /// Closes this window after the frame without asking
    /// [`App::close_requested`](crate::App::close_requested). The last one exits the program.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Done").clicked() {
    ///     ui.close_window();
    /// }
    /// # });
    /// ```
    pub fn close_window(&mut self) {
        self.ctx.close_window = true;
    }

    /// Returns whether the window `window` is open.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::{Button, Options, Window};
    /// # cpui::doctest::show(move |ui| {
    /// let settings = Window::named("settings");
    /// let open = ui.is_window_open(settings);
    /// if ui.button("Settings…").disabled(open).clicked() {
    ///     ui.open_window(settings, Options::new("Settings"));
    /// }
    /// # });
    /// ```
    pub fn is_window_open(&self, window: Window) -> bool {
        self.ctx.windows.contains(&window)
    }

    /// Returns the safe-area insets of an [integrated title bar](Options::integrated_title_bar),
    /// in logical pixels. All fields are zero with a standard title bar or in full screen.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let inset = ui.title_bar_insets();
    /// ui.row()
    ///     .h(inset.height.max(36.0))
    ///     .pl(inset.left)
    ///     .pr(inset.right)
    ///     .drag_window()
    ///     .children(|ui| {
    ///         ui.text("Notes");
    ///     });
    /// # });
    /// ```
    pub fn title_bar_insets(&self) -> TitleBarInsets {
        self.ctx.title_bar_insets
    }

    /// Starts dragging this window with the pointer. Call it in response to a primary button drag
    /// on empty title-bar space, or use [`Container::drag_window`](crate::Container::drag_window).
    ///
    /// Ignored on mobile and the web.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let bar = ui.canvas(200, 32).paint(|_| {});
    /// if bar.pressed() {
    ///     ui.drag_window();
    /// }
    /// # });
    /// ```
    pub fn drag_window(&mut self) {
        self.ctx.drag_window = true;
    }

    /// Toggles the window's maximized (or macOS zoomed) state.
    ///
    /// Ignored on mobile and the web.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let bar = ui.canvas(200, 32).paint(|_| {});
    /// if bar.double_clicked() {
    ///     ui.toggle_maximize();
    /// }
    /// # });
    /// ```
    pub fn toggle_maximize(&mut self) {
        self.ctx.toggle_maximize = true;
    }
}
