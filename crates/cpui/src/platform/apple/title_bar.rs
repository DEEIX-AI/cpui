//! The integrated title bar of a macOS window: where its buttons are, and what a double click on
//! it does; and whether a window is zoomed.

use std::ffi::CString;

use cidre::objc::Obj;
use cidre::{cg, ns, objc};
use winit::window::Window;

use super::{BOOL, Imp, class_of, ns_view, ns_window, sel};
use crate::window::TitleBarInsets;

/// `NSWindowButton`: close, minimize and zoom.
const BUTTONS: [ns::WindowButton; 3] = [
    ns::WindowButton::Close,
    ns::WindowButton::Miniaturize,
    ns::WindowButton::Zoom,
];

/// What `NSWindow` tells of zooming.
trait Zoom: Obj {
    #[objc::msg_send(isZoomed)]
    fn is_zoomed(&self) -> bool;

    #[objc::msg_send(maxSize)]
    fn max_size(&self) -> cg::Size;
}

impl Zoom for ns::Window {}

/// Leaves moving the window to CPUI. macOS moves a window by a press anywhere under its title
/// bar whose view allows it, as winit's view does, so a button in an integrated title bar would
/// move the window too. The method is added to winit's view class, not to `NSView`.
pub(crate) fn keep_window_drags(window: &Window) {
    let Some(class) = ns_view(window).and_then(|view| class_of(view)) else {
        return;
    };
    let Ok(types) = CString::new(format!("{BOOL}@:")) else {
        return;
    };
    // SAFETY: `class` is winit's view class, valid for the process. `class_addMethod` adds only
    // where the class itself has no such method, so it is added once and `NSView` is unchanged.
    // `cannot_move_window` matches the types given.
    unsafe {
        let imp = std::mem::transmute::<extern "C-unwind" fn(&ns::View, &objc::Sel) -> bool, Imp>(
            cannot_move_window,
        );
        let _ = objc::class_addMethod(
            class,
            sel(c"mouseDownCanMoveWindow"),
            imp,
            types.as_ptr().cast(),
        );
    }
}

extern "C-unwind" fn cannot_move_window(_: &ns::View, _: &objc::Sel) -> bool {
    false
}

/// The insets of `window`'s title bar; zero unless the content extends under it, or in full
/// screen.
pub(crate) fn title_bar_insets(window: &Window) -> TitleBarInsets {
    // AppKit's window of a live view, on the main thread.
    let Some(view) = ns_view(window) else {
        return TitleBarInsets::default();
    };
    let Some(mut ns_window) = view.window() else {
        return TitleBarInsets::default();
    };
    let mask = ns_window.style_mask();
    if !mask.contains(ns::WindowStyleMask::TITLED)
        || mask.contains(ns::WindowStyleMask::FULL_SCREEN)
    {
        return TitleBarInsets::default();
    }
    // winit replaces the style mask when restoring decorations. Reapply the integrated
    // bar once the window is titled again, including after leaving full screen.
    if !mask.contains(ns::WindowStyleMask::FULL_SIZE_CONTENT_VIEW) {
        // SAFETY: the mask of a titled window with one more bit, which AppKit accepts without
        // raising an exception.
        unsafe {
            ns_window.set_style_mask_throws(mask | ns::WindowStyleMask::FULL_SIZE_CONTENT_VIEW);
        }
        ns_window.set_titlebar_appears_transparent(true);
        ns_window.set_title_visibility(ns::WindowTitleVisibility::Hidden);
        ns_window.make_first_responder(Some(view));
    }
    let (frame, content) = (ns_window.frame(), ns_window.content_layout_rect());
    let height = (frame.size.height - content.size.height).max(0.0) as f32;
    // From the window's edge to past the last button, by as much again as before the first.
    let (mut first, mut last) = (f64::INFINITY, 0.0_f64);
    for kind in BUTTONS {
        let Some(button) = ns_window.standard_window_button(kind) else {
            continue;
        };
        if !button.is_hidden() {
            let rect = button.frame();
            (first, last) = (
                first.min(rect.origin.x),
                last.max(rect.origin.x + rect.size.width),
            );
        }
    }
    let left = if first.is_finite() {
        (last + first.max(0.0)) as f32
    } else {
        0.0
    };
    TitleBarInsets::new(left, 0.0, height)
}

/// What a double click on the title bar does, as set in System Settings.
pub(crate) enum DoubleClick {
    Zoom,
    Minimize,
    Nothing,
}

pub(crate) fn double_click() -> DoubleClick {
    let key = ns::String::with_str("AppleActionOnDoubleClick");
    let action = ns::UserDefaults::standard().get_string(&key);
    match action.map(|action| action.to_string()).as_deref() {
        Some("Minimize") => DoubleClick::Minimize,
        Some("None") => DoubleClick::Nothing,
        // Zoom, the default, also stands in for settings that cannot be performed here.
        _ => DoubleClick::Zoom,
    }
}

/// Whether `window` is full screen, including while its transition is still running.
pub(crate) fn is_fullscreen(window: &Window) -> bool {
    // AppKit's window of a live view, on the main thread.
    ns_window(window)
        .is_some_and(|window| window.style_mask().contains(ns::WindowStyleMask::FULL_SCREEN))
}

/// Whether `window` is zoomed. The system tells only for a window with a title bar that may be
/// resized; winit gives any other window those for a moment, which replaces its views and can end
/// a text composition. Such a window is compared with the size zooming gives it instead: the
/// screen's visible frame, within the window's largest size.
pub(crate) fn is_zoomed(window: &Window) -> bool {
    // AppKit's window of a live view, on the main thread.
    let Some(ns_window) = ns_window(window) else {
        return false;
    };
    let resizable = ns::WindowStyleMask::TITLED | ns::WindowStyleMask::RESIZABLE;
    if ns_window.style_mask().contains(resizable) {
        return ns_window.is_zoomed();
    }
    let Some(screen) = ns_window.screen() else {
        return false;
    };
    let (frame, visible, max) = (
        ns_window.frame().size,
        screen.visible_frame().size,
        ns_window.max_size(),
    );
    let same = |a: f64, b: f64| (a - b).abs() < 0.5;
    same(frame.width, visible.width.min(max.width))
        && same(frame.height, visible.height.min(max.height))
}
