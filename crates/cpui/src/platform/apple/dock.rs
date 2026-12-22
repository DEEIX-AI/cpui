//! The Dock (macOS): bringing the application forward, asking for attention, and the badge on
//! its icon.

use std::cell::Cell;

use cidre::objc::Obj;
use cidre::{ns, objc};

use super::sel;
use crate::window::Attention;

/// `NSRequestUserAttentionType`.
const CRITICAL_REQUEST: ns::UInteger = 0;
const INFORMATIONAL_REQUEST: ns::UInteger = 10;

thread_local! {
    /// The pending attention request, to cancel it.
    static REQUEST: Cell<Option<ns::Integer>> = const { Cell::new(None) };
}

/// How `NSApplication` comes forward and asks for attention.
trait Forward: Obj {
    #[objc::msg_send(activate)]
    fn activate(&mut self);

    #[objc::msg_send(requestUserAttention:)]
    fn request_user_attention(&mut self, kind: ns::UInteger) -> ns::Integer;

    #[objc::msg_send(cancelUserAttentionRequest:)]
    fn cancel_user_attention_request(&mut self, request: ns::Integer);
}

impl Forward for ns::App {}

/// Makes the application active, so that its window can come to the front.
pub(crate) fn activate() {
    // On the main thread. `activate` replaces `activateIgnoringOtherApps:` from macOS 14; earlier
    // systems have only the latter.
    let mut app = ns::App::shared();
    if app.responds_to_sel(sel(c"activate")) {
        app.activate();
    } else {
        app.activate_ignoring_other_apps(true);
    }
}

/// Bounces the Dock icon, or stops: a new request replaces the pending one.
pub(crate) fn request_attention(attention: Option<Attention>) {
    // On the main thread; the cancelled request is one this application made, and AppKit ignores
    // one already ended.
    let mut app = ns::App::shared();
    if let Some(request) = REQUEST.take() {
        app.cancel_user_attention_request(request);
    }
    let Some(attention) = attention else {
        return;
    };
    let kind = match attention {
        Attention::Informational => INFORMATIONAL_REQUEST,
        Attention::Critical => CRITICAL_REQUEST,
    };
    let request = app.request_user_attention(kind);
    // Zero while the application is active: nothing to cancel.
    REQUEST.set((request != 0).then_some(request));
}

/// Shows `text` on the Dock icon, or removes the badge.
pub(crate) fn set_badge(text: Option<&str>) {
    let label = text.map(ns::String::with_str);
    // On the main thread; the Dock tile copies the label.
    ns::App::shared().dock_tile().set_badge_label(label.as_deref());
}
