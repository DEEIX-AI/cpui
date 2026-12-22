//! Application delegate methods winit does not implement (macOS): quitting asks the application
//! first, as closing a window does, and opening the running application again tells it.

use std::ffi::{CStr, CString};
use std::sync::OnceLock;

use cidre::{arc, define_obj_type, ns, objc};

use super::appkit::class;
use super::{BOOL, Imp, class_of, sel};

type Callback = OnceLock<Box<dyn Fn() + Send + Sync>>;

/// Called instead of terminating.
static QUIT: Callback = OnceLock::new();
/// Called when the application is opened again, such as from the Dock.
static REOPEN: Callback = OnceLock::new();
/// Called when the screens or their work areas change.
static SCREENS: Callback = OnceLock::new();

/// `NSApplicationTerminateReply`.
const TERMINATE_CANCEL: ns::UInteger = 0;
const TERMINATE_NOW: ns::UInteger = 1;

/// Four-character codes of the quit Apple event and its reason (`kAEQuitReason`).
const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
const QUIT_APPLICATION: u32 = u32::from_be_bytes(*b"quit");
const QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");

/// Reasons the system quits applications as a session ends: log out, restart or shut down, with
/// or without its confirmation dialog, and quit all.
const SESSION_END: [u32; 7] = [
    u32::from_be_bytes(*b"logo"),
    u32::from_be_bytes(*b"rlgo"),
    u32::from_be_bytes(*b"rrst"),
    u32::from_be_bytes(*b"rest"),
    u32::from_be_bytes(*b"rsdn"),
    u32::from_be_bytes(*b"shut"),
    u32::from_be_bytes(*b"quia"),
];

type ShouldTerminate = extern "C-unwind" fn(&ns::Id, &objc::Sel, &ns::App) -> ns::UInteger;
/// The last argument is a `BOOL`, which is not read.
type ShouldReopen = extern "C-unwind" fn(&ns::Id, &objc::Sel, &ns::App, u8) -> bool;
type Notified = extern "C-unwind" fn(&ns::Id, &objc::Sel, &ns::Notification);

define_obj_type!(
    /// `NSAppleEventManager`.
    AppleEventManager(ns::Id)
);

class!(AppleEventManager, NSAppleEventManager);

impl AppleEventManager {
    #[objc::msg_send(sharedAppleEventManager)]
    fn shared() -> Option<arc::R<Self>>;

    #[objc::msg_send(currentAppleEvent)]
    fn current_event(&self) -> Option<arc::R<AppleEventDescriptor>>;
}

define_obj_type!(
    /// `NSAppleEventDescriptor`.
    AppleEventDescriptor(ns::Id)
);

impl AppleEventDescriptor {
    #[objc::msg_send(eventClass)]
    fn event_class(&self) -> u32;

    #[objc::msg_send(eventID)]
    fn event_id(&self) -> u32;

    #[objc::msg_send(attributeDescriptorForKeyword:)]
    fn attribute(&self, keyword: u32) -> Option<arc::R<Self>>;

    #[objc::msg_send(paramDescriptorForKeyword:)]
    fn param(&self, keyword: u32) -> Option<arc::R<Self>>;

    #[objc::msg_send(typeCodeValue)]
    fn type_code(&self) -> u32;

    #[objc::msg_send(enumCodeValue)]
    fn enum_code(&self) -> u32;
}

/// Adds `applicationShouldTerminate:` and `applicationShouldHandleReopen:hasVisibleWindows:` to
/// the application delegate, so that the Quit menu item, Command + Q and the Dock call `quit`
/// instead of terminating, and opening the running application again, such as from the Dock,
/// calls `reopen`.
///
/// The reply to a quit cannot wait for the application: while it waits, the system runs a run
/// loop mode in which winit dispatches no events. So the quit is cancelled and `quit` decides
/// whether to exit. A logout, restart or shutdown terminates at once, since cancelling it would
/// stop the system's quit, with a message that the application interrupted it, even when the
/// application agrees. Call on the main thread after the event loop is built.
pub(crate) fn handle_app_events(
    quit: impl Fn() + Send + Sync + 'static,
    reopen: impl Fn() + Send + Sync + 'static,
) {
    if QUIT.set(Box::new(quit)).is_err() || REOPEN.set(Box::new(reopen)).is_err() {
        return;
    }
    let reopen_types = CString::new(format!("{BOOL}@:@{BOOL}"));
    // SAFETY: on the main thread. The signatures and their encodings (the return type, self,
    // _cmd, then the arguments) match the delegate methods.
    unsafe {
        let terminate = std::mem::transmute::<ShouldTerminate, Imp>(should_terminate);
        add_to_delegate(sel(c"applicationShouldTerminate:"), terminate, c"Q@:@");
        let reopen = std::mem::transmute::<ShouldReopen, Imp>(should_reopen);
        let selector = sel(c"applicationShouldHandleReopen:hasVisibleWindows:");
        add_to_delegate(selector, reopen, &reopen_types.expect("no interior nul"));
    }
}

/// Calls `changed` when screens are connected, removed or rearranged, or the menu bar or the Dock
/// changes their work areas, as the system tells the application delegate through
/// `applicationDidChangeScreenParameters:`. Call on the main thread after the event loop is built.
pub(crate) fn watch_screens(changed: impl Fn() + Send + Sync + 'static) {
    if SCREENS.set(Box::new(changed)).is_err() {
        return;
    }
    // SAFETY: on the main thread; `Notified` matches the method's encoding: no return value,
    // self, _cmd and the notification.
    unsafe {
        let screens = std::mem::transmute::<Notified, Imp>(screens_changed);
        add_to_delegate(
            sel(c"applicationDidChangeScreenParameters:"),
            screens,
            c"v@:@",
        );
    }
}

/// Adds the method `imp` with the type encoding `types` to the class of the application
/// delegate. Adding fails and changes nothing if the class already implements the method.
///
/// # Safety
///
/// On the main thread, with `imp` matching `types`.
unsafe fn add_to_delegate(selector: &objc::Sel, imp: Imp, types: &CStr) {
    let app = ns::App::shared();
    let Some(class) = app.delegate().and_then(|delegate| class_of(delegate)) else {
        return;
    };
    // SAFETY: on the main thread, with `imp` matching `types`, as the caller ensures; the class
    // of the live delegate is valid.
    unsafe {
        objc::class_addMethod(class, selector, imp, types.as_ptr().cast());
    }
}

extern "C-unwind" fn screens_changed(_: &ns::Id, _: &objc::Sel, _: &ns::Notification) {
    if let Some(changed) = SCREENS.get() {
        changed();
    }
}

/// Lets the system go on as usual: it shows the windows that are open.
extern "C-unwind" fn should_reopen(_: &ns::Id, _: &objc::Sel, _: &ns::App, _: u8) -> bool {
    if let Some(reopen) = REOPEN.get() {
        reopen();
    }
    true
}

extern "C-unwind" fn should_terminate(_: &ns::Id, _: &objc::Sel, _: &ns::App) -> ns::UInteger {
    match QUIT.get() {
        Some(request) if !quit_reason().is_some_and(|reason| SESSION_END.contains(&reason)) => {
            request();
            TERMINATE_CANCEL
        }
        _ => TERMINATE_NOW,
    }
}

/// The reason of the quit Apple event being handled. `None` for Command + Q and the Quit menu item,
/// which send no event, and for the Dock, whose event gives no reason.
///
/// Applications read the reason as an attribute of type `typeType`, though the headers call it a
/// parameter: both are read, and an enumerated value is accepted too.
fn quit_reason() -> Option<u32> {
    // AppKit calls the delegate on the main thread; the event is only read during this call.
    let event = AppleEventManager::shared()?.current_event()?;
    if event.event_class() != CORE_EVENT_CLASS || event.event_id() != QUIT_APPLICATION {
        return None;
    }
    let reason = event.attribute(QUIT_REASON).or_else(|| event.param(QUIT_REASON))?;
    let code = match reason.type_code() {
        0 => reason.enum_code(),
        code => code,
    };
    (code != 0).then_some(code)
}
