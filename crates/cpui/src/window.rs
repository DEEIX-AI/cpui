//! Windows: identity, opening and closing, focus, asking for attention, and the application
//! badge.

use std::fmt::Display;
use std::hash::Hash;

use crate::app::Options;
use crate::id::Id;
use crate::ui::Ui;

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
    /// locale, and these settings in `options` are ignored. iOS and Android have a single window,
    /// and the request is ignored there.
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

    /// Brings this window to the front and gives it the keyboard after the frame, restoring it if
    /// it is minimized: for example when the user picks a notification about it.
    ///
    /// Wayland lets a window take focus only from the user's own action, so there the window
    /// asks for attention instead, as with [`Attention::Informational`]. Ignored on the web and
    /// mobile.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut picked_notification = true;
    /// # cpui::doctest::show(move |ui| {
    /// if std::mem::take(&mut picked_notification) {
    ///     ui.focus_window();
    /// }
    /// # });
    /// ```
    pub fn focus_window(&mut self) {
        self.ctx.focus_window = true;
    }

    /// Asks for the user's attention without taking focus, for example while waiting for their
    /// approval. The request ends when the window is focused or with [`Self::cancel_attention`];
    /// it has no effect while the window is focused. See [`Attention`] for what each system shows.
    /// Ignored on the web and mobile.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Attention;
    /// # let mut waiting = true;
    /// # cpui::doctest::show(move |ui| {
    /// if waiting {
    ///     ui.request_attention(Attention::Critical);
    /// }
    /// # });
    /// ```
    pub fn request_attention(&mut self, attention: Attention) {
        self.ctx.attention = Some(Some(attention));
    }

    /// Stops asking for attention, as requested with [`Self::request_attention`]. Wayland ends a
    /// request only when the window is focused.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Approve").clicked() {
    ///     ui.cancel_attention();
    /// }
    /// # });
    /// ```
    pub fn cancel_attention(&mut self) {
        self.ctx.attention = Some(None);
    }

    /// Shows `text`, such as a count of unread items, on the application's icon after the frame:
    /// in the Dock on macOS, and over each window's taskbar button on Windows, where it fits
    /// about two characters. The badge stays until changed or [`Self::clear_badge`]. Ignored on
    /// Linux, which has no common badge, on the web and on mobile.
    ///
    /// # Examples
    ///
    /// ```
    /// # let unread = 3;
    /// # cpui::doctest::show(move |ui| {
    /// if unread > 0 {
    ///     ui.set_badge(unread);
    /// } else {
    ///     ui.clear_badge();
    /// }
    /// # });
    /// ```
    pub fn set_badge(&mut self, text: impl Display) {
        self.ctx.badge = Some(Some(text.to_string()));
    }

    /// Removes the badge shown with [`Self::set_badge`].
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Mark all as read").clicked() {
    ///     ui.clear_badge();
    /// }
    /// # });
    /// ```
    pub fn clear_badge(&mut self) {
        self.ctx.badge = Some(None);
    }
}

/// How a window asks for attention with [`Ui::request_attention`].
///
/// # Examples
///
/// ```
/// use cpui::Attention;
///
/// assert_ne!(Attention::Informational, Attention::Critical);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Attention {
    /// A passing signal: the Dock icon bounces once on macOS, and the taskbar button flashes on
    /// Windows. Linux marks the window as urgent.
    Informational,
    /// Until the user responds: the Dock icon bounces until the application is active on macOS,
    /// and the window and its taskbar button flash on Windows. Linux marks the window as urgent.
    Critical,
}
