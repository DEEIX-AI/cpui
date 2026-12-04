//! macOS multi-window operations winit lacks: non-activating show, preventing non-activating
//! popups from becoming the key window, and parent-child window ordering.

use std::cell::RefCell;
use std::collections::HashSet;
use std::ptr;
use std::sync::OnceLock;

use objc2::ffi;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{msg_send, sel};
use winit::window::Window;

use super::ns_view;

/// `NSWindowOrderingMode::NSWindowAbove`.
const NS_WINDOW_ABOVE: isize = 1;

type CanBecomeKey = extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool;

/// Original `canBecomeKeyWindow` implementation of winit's `NSWindow` subclass, saved when
/// swizzled once on the first non-activating window.
static ORIG_CAN_BECOME_KEY: OnceLock<CanBecomeKey> = OnceLock::new();

thread_local! {
    /// Raw `NSWindow` addresses that must not become the key window while open.
    static NON_ACTIVATING: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
}

fn ns_window(window: &Window) -> Option<&AnyObject> {
    let view = ns_view(window)?;
    // SAFETY: `view` is a live `NSView` on the main thread; `window` returns null or the owning
    // `NSWindow`, which stays alive while `window` is borrowed.
    unsafe {
        let win: *mut AnyObject = msg_send![view, window];
        win.as_ref()
    }
}

/// Ensures winit's `NSWindow` class consults [`NON_ACTIVATING`] before becoming the key window.
fn install_non_activating_hook(ns_win: &AnyObject) {
    if ORIG_CAN_BECOME_KEY.get().is_some() {
        return;
    }
    let class: *const AnyClass = ns_win.class();
    // SAFETY: `class` is winit's live `NSWindow` subclass on the main thread. Replacing
    // `canBecomeKeyWindow` (which winit implements with `() -> BOOL`) with `can_become_key_window`
    // preserves the exact ObjC signature and forwards all non-marked windows to the original `Imp`.
    unsafe {
        let method = ffi::class_getInstanceMethod(class, sel!(canBecomeKeyWindow));
        if method.is_null() {
            return;
        }
        let replacement = std::mem::transmute::<CanBecomeKey, Imp>(can_become_key_window);
        if let Some(original) = ffi::method_setImplementation(method.cast_mut(), replacement) {
            let orig = std::mem::transmute::<Imp, CanBecomeKey>(original);
            let _ = ORIG_CAN_BECOME_KEY.set(orig);
        }
    }
}

extern "C-unwind" fn can_become_key_window(this: *mut AnyObject, cmd: Sel) -> Bool {
    if NON_ACTIVATING.with(|set| set.borrow().contains(&(this as usize))) {
        return Bool::NO;
    }
    match ORIG_CAN_BECOME_KEY.get() {
        Some(orig) => orig(this, cmd),
        None => Bool::YES,
    }
}

/// Marks `window` as non-activating so `AppKit` will never make it the key window.
pub(crate) fn set_non_activating(window: &Window, non_activating: bool) {
    let Some(ns_win) = ns_window(window) else {
        return;
    };
    let addr = ptr::from_ref(ns_win) as usize;
    if non_activating {
        install_non_activating_hook(ns_win);
        NON_ACTIVATING.with(|set| {
            set.borrow_mut().insert(addr);
        });
    } else {
        NON_ACTIVATING.with(|set| {
            set.borrow_mut().remove(&addr);
        });
    }
}

/// Shows `window`, taking keyboard focus only when `activate` is `true`.
pub(crate) fn show_window(window: &Window, activate: bool) {
    if activate {
        window.set_visible(true);
        return;
    }
    order_front_no_activate(window);
}

/// Orders `window` to the front without making it the key window or stealing keyboard focus.
pub(crate) fn order_front_no_activate(window: &Window) {
    let Some(ns_win) = ns_window(window) else {
        window.set_visible(true);
        return;
    };
    // SAFETY: `ns_win` is a live `NSWindow` on the main thread; `orderFront:` accepts a null sender.
    unsafe {
        let _: () = msg_send![ns_win, orderFront: ptr::null::<AnyObject>()];
    }
}

/// Attaches `child` above `parent` so it stays ordered over `parent` across Spaces and moves with it.
pub(crate) fn attach_child_window(parent: &Window, child: &Window) {
    let (Some(parent_win), Some(child_win)) = (ns_window(parent), ns_window(child)) else {
        return;
    };
    // SAFETY: both are live `NSWindow` instances on the main thread; AppKit retains child ordering
    // until `removeChildWindow:` is called before either window closes.
    unsafe {
        let _: () = msg_send![parent_win, addChildWindow: child_win, ordered: NS_WINDOW_ABOVE];
    }
}

/// Detaches `child` from `parent` before closing either window.
pub(crate) fn detach_child_window(parent: &Window, child: &Window) {
    let (Some(parent_win), Some(child_win)) = (ns_window(parent), ns_window(child)) else {
        return;
    };
    // SAFETY: both are live `NSWindow` instances on the main thread; removing an unattached child
    // is a safe no-op in AppKit.
    unsafe {
        let _: () = msg_send![parent_win, removeChildWindow: child_win];
    }
}
