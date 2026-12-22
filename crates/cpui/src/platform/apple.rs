//! Apple features winit lacks: frame pacing, clipboard, text inserted by the IME on key press, file
//! dialogs, asking before quitting and the Dock (macOS), and system text field input (iOS).

// Scope: this module and its children. Every `unsafe` block has a `// SAFETY:` comment.
#![allow(unsafe_code)] // Objective-C messaging and runtime

#[cfg(target_os = "macos")]
mod appkit;
mod clipboard;
#[cfg(target_os = "macos")]
mod delegate;
mod display_link;
#[cfg(target_os = "macos")]
pub(crate) mod dock;
#[cfg(target_os = "macos")]
mod drag;
#[cfg(target_os = "macos")]
mod drop;
#[cfg(target_os = "macos")]
mod file_dialog;
#[cfg(target_os = "macos")]
mod inserted;
#[cfg(target_os = "ios")]
mod text_field;
#[cfg(target_os = "macos")]
mod title_bar;

pub(crate) use clipboard::{
    image as clipboard_image, set_image as set_clipboard_image, set_text as set_clipboard_text,
    text as clipboard_text,
};
#[cfg(target_os = "macos")]
pub(crate) use delegate::{handle_app_events, watch_screens};
pub(crate) use display_link::DisplayLink;
#[cfg(target_os = "macos")]
pub(crate) use drag::drag_out;
#[cfg(target_os = "macos")]
pub(crate) use drop::DropTarget;
#[cfg(target_os = "macos")]
pub(crate) use file_dialog::show as show_file_dialog;
#[cfg(target_os = "macos")]
pub(crate) use inserted::{capture_inserted_text, with_inserted_text};
#[cfg(target_os = "ios")]
pub(crate) use text_field::{focus as focus_text_field, take_events as take_text_events};
#[cfg(target_os = "macos")]
pub(crate) use title_bar::{
    DoubleClick, double_click as title_bar_double_click, is_fullscreen, is_zoomed,
    keep_window_drags, title_bar_insets,
};

use std::ffi::CStr;

#[cfg(target_os = "macos")]
use cidre::objc::Obj;
use cidre::{arc, ns, objc};
#[cfg(target_os = "macos")]
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
#[cfg(target_os = "macos")]
use winit::window::Window;

/// The implementation of a method, as the runtime takes it.
type Imp = extern "C" fn();

/// The type encoding of `BOOL`: a `signed char` on Intel Macs, a `bool` elsewhere.
#[cfg(target_os = "macos")]
const BOOL: &str = if cfg!(target_arch = "x86_64") {
    "c"
} else {
    "B"
};

/// A class registered here, to keep in a static.
#[derive(Clone, Copy)]
struct Registered(&'static objc::Class<ns::Id>);

// SAFETY: a registered class lives as long as the process, and the runtime shares it between
// threads.
unsafe impl Send for Registered {}
// SAFETY: as above.
unsafe impl Sync for Registered {}

/// The selector `name`.
fn sel(name: &CStr) -> &'static objc::Sel {
    // SAFETY: `name` is NUL-terminated, and the runtime keeps a selector for the whole process.
    unsafe { objc::sel_reg_name(name.as_ptr()) }
}

/// The class `object` is an instance of, as the runtime has it.
#[cfg(target_os = "macos")]
fn class_of(object: &ns::Id) -> Option<&objc::Class<ns::Id>> {
    // SAFETY: `object` is a live object.
    unsafe { objc::object_getClass(Some(object)) }
}

/// Registers the class `name` under `superclass`, which adopts `protocol` and has `methods`: of
/// each its selector, implementation and type encoding. `None` if the name is taken.
///
/// # Safety
///
/// Each implementation matches its selector and type encoding.
unsafe fn new_class(
    name: &CStr,
    superclass: &objc::Class<ns::Id>,
    protocol: Option<&CStr>,
    methods: &[(&CStr, Imp, &CStr)],
) -> Option<&'static objc::Class<ns::Id>> {
    // SAFETY: the names and type encodings are NUL-terminated, the class is changed only before
    // it is registered, and the implementations are as the caller ensures.
    unsafe {
        let class = objc::objc_allocateClassPair(superclass, name.as_ptr().cast(), 0)?;
        if let Some(protocol) = protocol.and_then(|name| objc::objc_getProtocol(name.as_ptr())) {
            class.add_protocol(protocol);
        }
        for &(name, imp, types) in methods {
            objc::class_addMethod(class, sel(name), imp, types.as_ptr().cast());
        }
        objc::objc_registerClassPair(class);
        Some(class)
    }
}

/// The points a wheel line scrolls, as the system's scroll views do: what the system gives a line
/// of a wheel event, 10 by default. Read once.
#[cfg(target_os = "macos")]
pub(crate) fn wheel_line() -> f32 {
    use std::sync::OnceLock;

    use cidre::cg;
    static LINE: OnceLock<f32> = OnceLock::new();
    *LINE.get_or_init(|| {
        let line = cg::EventSrc::with_state(cg::EventSrcState::HidSys)
            .map_or(0.0, |source| source.pixels_per_line());
        if line > 0.0 { line as f32 } else { 10.0 }
    })
}

/// The part of `monitor` windows go in, without the menu bar and the Dock, in physical pixels.
#[cfg(target_os = "macos")]
pub(crate) fn work_area(monitor: &winit::monitor::MonitorHandle) -> Option<cpui_render::Rect> {
    use winit::platform::macos::MonitorHandleExtMacOS;

    /// What `NSScreen` tells of its display.
    trait DeviceDescription: Obj {
        #[objc::msg_send(deviceDescription)]
        fn device_description(&self) -> Option<arc::R<ns::Dictionary<ns::String, ns::Id>>>;
    }

    impl DeviceDescription for ns::Screen {}

    let key = ns::String::with_str("NSScreenNumber");
    // AppKit's screens, on the main thread, where the event loop calls.
    let screens = ns::Screen::screens();
    let screen = screens.iter().find(|screen| {
        let number = screen.device_description().and_then(|device| device.get(&key));
        let number = number.as_deref().and_then(|number| number.try_cast(ns::Number::cls()));
        number.is_some_and(|number| number.as_u32() == monitor.native_id())
    })?;
    let (frame, visible) = (screen.frame(), screen.visible_frame());
    // The bars' sizes in points; y runs up in AppKit.
    let left = visible.origin.x - frame.origin.x;
    let right = frame.origin.x + frame.size.width - (visible.origin.x + visible.size.width);
    let bottom = visible.origin.y - frame.origin.y;
    let top = frame.origin.y + frame.size.height - (visible.origin.y + visible.size.height);
    let (position, size, scale) = (monitor.position(), monitor.size(), monitor.scale_factor());
    Some(cpui_render::Rect::new(
        (f64::from(position.x) + left * scale) as f32,
        (f64::from(position.y) + top * scale) as f32,
        (f64::from(size.width) - (left + right) * scale) as f32,
        (f64::from(size.height) - (top + bottom) * scale) as f32,
    ))
}

#[cfg(target_os = "macos")]
fn ns_view(window: &Window) -> Option<&ns::View> {
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: the handle is from a live winit window, so `ns_view` is a valid NSView, and callers
    // are on the main thread. The reference lives no longer than `window`.
    Some(unsafe { handle.ns_view.cast().as_ref() })
}

/// The `NSWindow` of `window`, on the main thread.
#[cfg(target_os = "macos")]
fn ns_window(window: &Window) -> Option<arc::R<ns::Window>> {
    ns_view(window)?.window()
}

/// Shows `window` in front of the others without making it the key window, for one opened without
/// taking the keyboard: winit shows a window by making it key.
#[cfg(target_os = "macos")]
pub(crate) fn order_front(window: &Window) {
    if let Some(mut window) = ns_window(window) {
        window.order_front(None);
    }
}

/// Makes `child` a child window of `parent`: above it, hidden while it is minimized, moving with
/// it. A child window leaves its parent when it closes.
#[cfg(target_os = "macos")]
pub(crate) fn add_child(parent: &Window, child: &Window) {
    if let (Some(mut parent), Some(child)) = (ns_window(parent), ns_window(child)) {
        parent.add_child_window(&child, ns::WindowOrderingMode::Above);
    }
}

/// Takes `window` out of its parent window, if it is a child window, so that it stays hidden when
/// the parent is ordered in.
#[cfg(target_os = "macos")]
pub(crate) fn remove_from_parent(window: &Window) {
    let Some(child) = ns_window(window) else {
        return;
    };
    if let Some(mut parent) = child.parent_window() {
        parent.remove_child_window(&child);
    }
}

/// The text size of iOS as a scale: the body text size of the preferred content size category
/// over that of the default, Large.
#[cfg(target_os = "ios")]
pub(crate) fn text_scale() -> f32 {
    use cidre::objc::Obj;
    use cidre::ui;

    /// The shared application, which there may be none of yet.
    struct Shared;

    impl Shared {
        fn cls_ptr() -> *const std::ffi::c_void {
            ui::App::cls_ptr()
        }

        #[objc::msg_send(sharedApplication)]
        fn app() -> Option<arc::R<ui::App>>;
    }

    trait ContentSize: Obj {
        #[objc::msg_send(preferredContentSizeCategory)]
        fn preferred_content_size_category(&self) -> Option<arc::R<ns::String>>;
    }

    impl ContentSize for ui::App {}

    // Called on the main thread, as UIKit requires.
    let Some(app) = Shared::app() else {
        return 1.0;
    };
    let category = app.preferred_content_size_category();
    let category = category.map(|category| category.to_string()).unwrap_or_default();
    // Body text in points, as UIKit sets it for each category.
    let body = match category.strip_prefix("UICTContentSizeCategory") {
        Some("XS") => 14.0,
        Some("S") => 15.0,
        Some("M") => 16.0,
        Some("XL") => 19.0,
        Some("XXL") => 21.0,
        Some("XXXL") => 23.0,
        Some("AccessibilityM") => 28.0,
        Some("AccessibilityL") => 33.0,
        Some("AccessibilityXL") => 40.0,
        Some("AccessibilityXXL") => 47.0,
        Some("AccessibilityXXXL") => 53.0,
        _ => 17.0,
    };
    body / 17.0
}
