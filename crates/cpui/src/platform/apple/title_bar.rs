//! Integrated title-bar safe-area insets from `NSWindow` (macOS).

use objc2::encode::{Encode, Encoding};
use objc2::msg_send;
use objc2::runtime::AnyObject;
use winit::window::Window;

use super::ns_view;
use crate::window::TitleBarInsets;

/// `NSWindowStyleMaskFullScreen`.
const FULL_SCREEN: usize = 1 << 14;
/// `NSWindowStyleMaskFullSizeContentView`.
const FULL_SIZE_CONTENT_VIEW: usize = 1 << 15;

/// `NSWindowButton`: close (0), miniaturize (1), zoom (2).
const TRAFFIC_LIGHTS: [usize; 3] = [0, 1, 2];

/// In logical pixels; matches `NSRect` on 64-bit macOS.
#[repr(C)]
#[derive(Clone, Copy)]
struct NsRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[cfg(target_arch = "aarch64")]
const RECT_ENCODING: (&str, &str, &str) = ("CGRect", "CGPoint", "CGSize");
#[cfg(not(target_arch = "aarch64"))]
const RECT_ENCODING: (&str, &str, &str) = ("_NSRect", "_NSPoint", "_NSSize");

// SAFETY: matches AppKit's 64-bit `NSRect`: origin (`NSPoint`) and size (`NSSize`) of two
// `double`s each, `#[repr(C)]`, same order, with the architecture's Objective-C struct names.
unsafe impl Encode for NsRect {
    const ENCODING: Encoding = Encoding::Struct(
        RECT_ENCODING.0,
        &[
            Encoding::Struct(RECT_ENCODING.1, &[Encoding::Double, Encoding::Double]),
            Encoding::Struct(RECT_ENCODING.2, &[Encoding::Double, Encoding::Double]),
        ],
    );
}

/// Returns the integrated title-bar insets for `window`, or zero when not using a full-size
/// content view or while full screen.
pub(crate) fn title_bar_insets(window: &Window) -> TitleBarInsets {
    let Some(view) = ns_view(window) else {
        return TitleBarInsets::default();
    };
    // SAFETY: `view` is a live `NSView` on the main thread; every returned Objective-C object
    // pointer is null-checked before messaging.
    unsafe {
        let ns_window: *mut AnyObject = msg_send![view, window];
        let Some(ns_window) = ns_window.as_ref() else {
            return TitleBarInsets::default();
        };
        let mask: usize = msg_send![ns_window, styleMask];
        if mask & FULL_SIZE_CONTENT_VIEW == 0 || mask & FULL_SCREEN != 0 {
            return TitleBarInsets::default();
        }
        let frame: NsRect = msg_send![ns_window, frame];
        let layout: NsRect = msg_send![ns_window, contentLayoutRect];
        let height = (frame.h - layout.h).max(0.0) as f32;
        let mut min_x = f64::INFINITY;
        let mut max_right = 0.0_f64;
        for kind in TRAFFIC_LIGHTS {
            let button: *mut AnyObject = msg_send![ns_window, standardWindowButton: kind];
            let Some(button) = button.as_ref() else {
                continue;
            };
            let hidden: bool = msg_send![button, isHidden];
            if hidden {
                continue;
            }
            let rect: NsRect = msg_send![button, frame];
            min_x = min_x.min(rect.x);
            max_right = max_right.max(rect.x + rect.w);
        }
        let left = if max_right > 0.0 && min_x.is_finite() {
            (max_right + min_x.max(0.0)).max(0.0) as f32
        } else {
            0.0
        };
        TitleBarInsets::new(left, 0.0, height)
    }
}
