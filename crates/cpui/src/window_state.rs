//! The main window's focus and minimized state, readable from any thread.
//!
//! [`Ui::window_focused`](crate::Ui::window_focused) and [`Ui::is_minimized`](crate::Ui::is_minimized)
//! only exist while a frame is built, and no frame is built while the window is minimized. A
//! background task that has to know whether the window is in the foreground (for system
//! notifications, say) can read [`window_state`] instead: the window layer keeps it current on
//! focus, resize and occlusion events, with no frame involved.

use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the main window has the keyboard focus and whether it is minimized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowState {
    /// The window has the keyboard focus, as the platform reports it.
    pub focused: bool,
    /// The window is minimized (iconified).
    pub minimized: bool,
}

impl WindowState {
    /// Whether the window is the visible foreground window: focused and not minimized.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::window_state;
    ///
    /// let state = window_state();
    /// assert_eq!(state.is_foreground(), state.focused && !state.minimized);
    /// ```
    pub fn is_foreground(self) -> bool {
        self.focused && !self.minimized
    }
}

// Before the first event the window is assumed to be in the foreground: a stray notification
// must not pop up over a window the user is looking at.
static FOCUSED: AtomicBool = AtomicBool::new(true);
static MINIMIZED: AtomicBool = AtomicBool::new(false);

/// Returns the focus and minimized state of the main window, readable from any thread.
///
/// The window layer updates it on every focus, resize and occlusion event, so it also changes
/// while the window is minimized, when no frame is drawn. Other windows of the app do not
/// change it.
///
/// # Examples
///
/// ```
/// let state = cpui::window_state();
/// if state.is_foreground() {
///     // The user can see the window: no system notification needed.
/// }
/// ```
pub fn window_state() -> WindowState {
    WindowState {
        focused: FOCUSED.load(Ordering::Relaxed),
        minimized: MINIMIZED.load(Ordering::Relaxed),
    }
}

/// Records the main window's state; the window layer calls it from its event and frame paths.
pub(crate) fn set_state(focused: bool, minimized: bool) {
    FOCUSED.store(focused, Ordering::Relaxed);
    MINIMIZED.store(minimized, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_foreground_needs_focus_and_no_minimization() {
        set_state(true, false);
        assert!(window_state().is_foreground());
        set_state(true, true);
        assert!(!window_state().is_foreground());
        set_state(false, false);
        assert!(!window_state().is_foreground());
        // Leave the shared state as the interface starts with it.
        set_state(true, false);
    }
}
