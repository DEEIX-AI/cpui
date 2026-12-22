//! macOS and iOS: `UNUserNotificationCenter`, with a delegate that reports clicks and decides
//! whether a notification shows while the application is in front.
//!
//! The center needs an app bundle: without one, `currentNotificationCenter` raises an exception,
//! so the bundle is checked first. Its completion handlers run on a queue of the system, where
//! waiting for them from the caller's thread is safe.

// Scope: this module. Every `unsafe` block has a `// SAFETY:` comment.
#![allow(unsafe_code)] // Objective-C messaging and runtime

use std::collections::HashSet;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cidre::objc::Obj;
use cidre::un::{CenterDelegate, CenterDelegateImpl};
use cidre::{arc, blocks, define_obj_type, ns, objc, un};

use crate::shared::Shared;
use crate::{Error, Notification, Permission};

/// What the application asks to do: play sounds and show alerts.
const AUTHORIZE: un::AuthorizationOpts =
    un::AuthorizationOpts(un::AuthorizationOpts::SOUND.0 | un::AuthorizationOpts::ALERT.0);
/// How a notification shows while the application is in front: sound, list and banner.
const PRESENT: un::NotificationPresentationOpts = un::NotificationPresentationOpts(
    un::NotificationPresentationOpts::SOUND.0
        | un::NotificationPresentationOpts::LIST.0
        | un::NotificationPresentationOpts::BANNER.0,
);
/// `UNAuthorizationStatus` values.
const NOT_DETERMINED: ns::Integer = un::AuthorizationStatus::NotDetermined as ns::Integer;
const DENIED: ns::Integer = un::AuthorizationStatus::Denied as ns::Integer;
/// The system refuses the request: the user turned notifications off.
const NOT_ALLOWED: ns::Integer = un::ErrorCode::NotificationsNotAllowed as ns::Integer;
/// `UNNotificationDefaultActionIdentifier`: the user clicked the notification itself.
const DEFAULT_ACTION: &str = "com.apple.UNNotificationDefaultActionIdentifier";
/// Longest wait for the center to answer a query or accept a request.
const ANSWER: Duration = Duration::from_secs(2);
/// How long sending waits for a permission request: a refusal without asking comes in
/// milliseconds, while asking the user takes far longer.
const REFUSAL: Duration = Duration::from_millis(500);

/// Completion handlers of the center, which run on a queue of the system.
type SettingsHandler = blocks::SendBlock<fn(Option<&un::NotificationSettings>)>;
type AuthorizationHandler = blocks::SendBlock<fn(bool, Option<&ns::Error>)>;
type AddHandler = blocks::SendBlock<fn(Option<&ns::Error>)>;

/// What the application uses of `UNUserNotificationCenter`, all of which may be called from any
/// thread. The center copies the handlers it is given.
trait Center: Obj {
    /// The delegate, which the center does not keep alive: compared, never used.
    #[objc::msg_send(delegate)]
    fn current_delegate(&self) -> *const Delegate;

    #[objc::msg_send(setDelegate:)]
    fn set_delegate(&self, delegate: Option<&Delegate>);

    #[objc::msg_send(getNotificationSettingsWithCompletionHandler:)]
    fn settings(&self, handler: &mut SettingsHandler);

    #[objc::msg_send(requestAuthorizationWithOptions:completionHandler:)]
    fn request_authorization(
        &self,
        options: un::AuthorizationOpts,
        handler: &mut AuthorizationHandler,
    );

    #[objc::msg_send(addNotificationRequest:withCompletionHandler:)]
    fn add_request(&self, request: &un::NotificationRequest, handler: &mut AddHandler);

    #[objc::msg_send(removeDeliveredNotificationsWithIdentifiers:)]
    fn remove_delivered(&self, keys: &ns::Array<ns::String>);

    #[objc::msg_send(removePendingNotificationRequestsWithIdentifiers:)]
    fn remove_pending(&self, keys: &ns::Array<ns::String>);

    #[objc::msg_send(removeAllDeliveredNotifications)]
    fn remove_all_delivered(&self);

    #[objc::msg_send(removeAllPendingNotificationRequests)]
    fn remove_all_pending(&self);
}

impl Center for un::Center {}

/// The status as the integer it is: a system newer than the bindings may have more values.
trait Status: Obj {
    #[objc::msg_send(authorizationStatus)]
    fn status(&self) -> ns::Integer;
}

impl Status for un::NotificationSettings {}

/// The delegate's state.
struct State {
    shared: Arc<Shared>,
    /// Keys of notifications to show while the application is in front.
    in_front: Mutex<HashSet<String>>,
}

impl State {
    fn in_front(&self) -> MutexGuard<'_, HashSet<String>> {
        self.in_front.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

// The center's delegate, which only reads its state.
define_obj_type!(Delegate + CenterDelegateImpl, State, CpuiNotifyDelegate);

impl CenterDelegate for Delegate {}

#[objc::add_methods]
impl CenterDelegateImpl for Delegate {
    extern "C" fn impl_center_will_present_notification_ch_block(
        &mut self,
        _cmd: Option<&objc::Sel>,
        _center: &mut un::Center,
        notification: &un::Notification,
        ch: &mut blocks::EscBlock<fn(options: un::NotificationPresentationOpts)>,
    ) {
        let key = identifier(notification);
        let show = self.inner().in_front().contains(&key);
        ch.call(if show {
            PRESENT
        } else {
            un::NotificationPresentationOpts::NONE
        });
    }

    extern "C" fn impl_center_did_receive_notification_response(
        &mut self,
        _cmd: Option<&objc::Sel>,
        _center: &mut un::Center,
        response: &un::NotificationResponse,
        ch: &mut blocks::CompletionBlock,
    ) {
        if rust_string(&response.action_id()) == DEFAULT_ACTION {
            let key = identifier(&response.notification());
            self.inner().in_front().remove(&key);
            self.inner().shared.click(key);
        }
        ch.call();
    }
}

pub(crate) struct Backend {
    delegate: arc::R<Delegate>,
}

// SAFETY: the delegate's state is `Send + Sync` Rust data, NSObject's reference counting is
// thread-safe, and the center, which may be used from any thread, is looked up for each call.
unsafe impl Send for Backend {}
// SAFETY: as above; the delegate is only read through `&self` and its locked state.
unsafe impl Sync for Backend {}

impl Backend {
    pub(crate) fn new(_app_name: &str, shared: Arc<Shared>) -> Result<Backend, Error> {
        let _pool = objc::AutoreleasePoolPage::push();
        if !bundled() {
            return Err(Error::NotBundled);
        }
        let center = un::Center::current();
        let delegate = Delegate::with(State {
            shared: shared.clone(),
            in_front: Mutex::new(HashSet::new()),
        });
        // The center keeps a weak reference, and `Backend` keeps the delegate alive until it
        // removes it in `drop`.
        center.set_delegate(Some(&delegate));
        if let Some(permission) = permission(&center) {
            shared.set_permission(permission);
        }
        Ok(Backend { delegate })
    }

    fn shared(&self) -> &Arc<Shared> {
        &self.delegate.inner().shared
    }

    pub(crate) fn send(&self, key: String, notification: Notification) -> Result<(), Error> {
        let _pool = objc::AutoreleasePoolPage::push();
        let center = un::Center::current();
        let permission = permission(&center).unwrap_or_else(|| self.shared().permission());
        self.shared().set_permission(permission);
        if permission == Permission::Denied {
            return Err(Error::Denied);
        }
        let request = request(&key, &notification);
        let mut in_front = self.delegate.inner().in_front();
        if notification.show_in_front {
            in_front.insert(key);
        } else {
            in_front.remove(&key);
        }
        drop(in_front);
        if permission == Permission::Undetermined {
            return authorize(&center, self.shared().clone(), Some(request), REFUSAL);
        }
        add(&center, &request, self.shared(), ANSWER)
    }

    pub(crate) fn remove(&self, key: &str) {
        self.delegate.inner().in_front().remove(key);
        let _pool = objc::AutoreleasePoolPage::push();
        let center = un::Center::current();
        let keys = ns::Array::from_slice(&[&*ns::String::with_str(key)]);
        center.remove_delivered(&keys);
        center.remove_pending(&keys);
    }

    pub(crate) fn clear(&self) {
        self.delegate.inner().in_front().clear();
        let _pool = objc::AutoreleasePoolPage::push();
        let center = un::Center::current();
        center.remove_all_delivered();
        center.remove_all_pending();
    }

    pub(crate) fn request_permission(&self) {
        let _pool = objc::AutoreleasePoolPage::push();
        let center = un::Center::current();
        let _ = authorize(&center, self.shared().clone(), None, Duration::ZERO);
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        let _pool = objc::AutoreleasePoolPage::push();
        let center = un::Center::current();
        // The delegate is removed only if it is still this one.
        if std::ptr::eq(center.current_delegate(), &*self.delegate) {
            center.set_delegate(None);
        }
    }
}

/// Whether the program runs from an app bundle with an identifier. The center raises an
/// exception without one, so it is looked up only by a `Backend`, which exists only in a bundle.
fn bundled() -> bool {
    let bundle = ns::Bundle::main();
    bundle.bundle_id().is_some() && rust_string(&bundle.bundle_path()).ends_with(".app")
}

/// Reads the authorization status; `None` if the center does not answer in time.
fn permission(center: &un::Center) -> Option<Permission> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let mut handler = SettingsHandler::new1(move |settings: Option<&un::NotificationSettings>| {
        let _ = sender.try_send(settings.map(Status::status));
    });
    center.settings(&mut handler);
    let status = receiver.recv_timeout(ANSWER).ok().flatten()?;
    Some(match status {
        NOT_DETERMINED => Permission::Undetermined,
        DENIED => Permission::Denied,
        // Authorized, provisional or ephemeral.
        _ => Permission::Granted,
    })
}

/// Asks the user if they have not been asked, then posts `request` if allowed. Returns the
/// answer if it comes within `wait`: the system refuses at once, without asking, for example an
/// application that Launch Services does not know.
fn authorize(
    center: &un::Center,
    shared: Arc<Shared>,
    request: Option<arc::R<un::NotificationRequest>>,
    wait: Duration,
) -> Result<(), Error> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let mut handler =
        AuthorizationHandler::new2(move |granted: bool, error: Option<&ns::Error>| {
            let failure = error.map(describe);
            // A failure is no answer from the user, so the status stays as it was.
            if failure.is_none() {
                let permission = if granted {
                    Permission::Granted
                } else {
                    Permission::Denied
                };
                shared.set_permission(permission);
            }
            if let (true, Some(request)) = (granted, &request) {
                // Not waiting: completion handlers may share one queue.
                let _ = add(&un::Center::current(), request, &shared, Duration::ZERO);
            }
            let _ = sender.try_send((granted, failure));
        });
    center.request_authorization(AUTHORIZE, &mut handler);
    match receiver.recv_timeout(wait) {
        Ok((_, Some((_, message)))) => Err(Error::System(message)),
        Ok((false, None)) => Err(Error::Denied),
        // Allowed, or the user is being asked.
        Ok((true, None)) | Err(_) => Ok(()),
    }
}

/// Posts `request`, waiting up to `wait` for the center to accept it.
fn add(
    center: &un::Center,
    request: &un::NotificationRequest,
    shared: &Arc<Shared>,
    wait: Duration,
) -> Result<(), Error> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let shared = shared.clone();
    let mut handler = AddHandler::new1(move |error: Option<&ns::Error>| {
        let failure = error.map(describe);
        if matches!(failure, Some((NOT_ALLOWED, _))) {
            shared.set_permission(Permission::Denied);
        }
        let _ = sender.try_send(failure);
    });
    center.add_request(request, &mut handler);
    match receiver.recv_timeout(wait) {
        Ok(Some((NOT_ALLOWED, _))) => Err(Error::Denied),
        Ok(Some((_, message))) => Err(Error::System(message)),
        // Accepted, or not answered yet: a late failure is not reported.
        Ok(None) | Err(_) => Ok(()),
    }
}

/// The code and message of an error.
fn describe(error: &ns::Error) -> (ns::Integer, String) {
    (error.code(), rust_string(&error.localized_desc()))
}

/// Builds the request: an immediate notification with `key` as its identifier.
fn request(key: &str, notification: &Notification) -> arc::R<un::NotificationRequest> {
    let mut content = un::NotificationContentMut::new();
    content.set_title(&ns::String::with_str(&notification.title));
    if let Some(body) = &notification.body {
        content.set_body(&ns::String::with_str(body));
    }
    if !notification.silent {
        content.set_sound(Some(&un::NotificationSound::default()));
    }
    // No trigger delivers at once.
    un::NotificationRequest::with_trigger(&ns::String::with_str(key), &content, None)
}

/// The identifier of a notification's request: the key.
fn identifier(notification: &un::Notification) -> String {
    rust_string(&notification.request().id())
}

/// Copies a string by its length, not up to the first NUL, so that keys come back exactly as
/// sent.
fn rust_string(string: &ns::String) -> String {
    string.as_cf().to_string()
}

#[cfg(test)]
mod tests;
