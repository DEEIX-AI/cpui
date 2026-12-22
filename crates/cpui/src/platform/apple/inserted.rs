//! Text the macOS input method commits directly on key press.

use std::cell::RefCell;
use std::sync::OnceLock;

use cidre::objc::Obj;
use cidre::{ns, objc};
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::Key;
use winit::window::Window;

use super::{Imp, class_of, ns_view, sel};

type InsertText = extern "C-unwind" fn(&ns::View, &objc::Sel, Option<&ns::Id>, ns::Range);

/// The original `insertText:replacementRange:`.
static ORIGINAL: OnceLock<InsertText> = OnceLock::new();

thread_local! {
    /// Inserted text of the current key press, not yet attached to its event.
    static INSERTED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// `NSEventTypeKeyDown`.
const KEY_DOWN: ns::UInteger = 10;

/// What a view that takes text tells of its composition.
trait MarkedText: Obj {
    #[objc::msg_send(hasMarkedText)]
    fn has_marked_text(&self) -> bool;
}

impl MarkedText for ns::View {}

/// The type of an event as a number, which may be one `AppKit` does not name.
trait EventKind: Obj {
    #[objc::msg_send(type)]
    fn kind(&self) -> ns::UInteger;
}

impl EventKind for ns::Event {}

/// Swizzles the content view's `insertText:replacementRange:` to capture text committed without
/// preedit, which winit does not dispatch (such as Chinese punctuation and full-width letters).
/// Call before the window receives keys.
pub(crate) fn capture_inserted_text(window: &Window) {
    let Some(class) = ns_view(window).and_then(|view| class_of(view)) else {
        return;
    };
    // SAFETY: `class` is valid; a missing method is checked. `InsertText` matches the method,
    // whose implementation is called as one.
    ORIGINAL.get_or_init(|| unsafe {
        let method = class.instance_method(sel(c"insertText:replacementRange:"));
        let imp = std::mem::transmute::<InsertText, Imp>(insert_text);
        match method {
            Some(method) => std::mem::transmute::<Imp, InsertText>(method.set_imp(imp)),
            None => skip_insert_text,
        }
    });
}

extern "C-unwind" fn skip_insert_text(
    _: &ns::View,
    _: &objc::Sel,
    _: Option<&ns::Id>,
    _: ns::Range,
) {
}

extern "C-unwind" fn insert_text(
    this: &ns::View,
    cmd: &objc::Sel,
    text: Option<&ns::Id>,
    range: ns::Range,
) {
    // AppKit calls on the main thread; `this` is a valid content view and `text` an NSString or
    // NSAttributedString, copied at once.
    let key_down = ns::App::shared().current_event().is_some_and(|event| event.kind() == KEY_DOWN);
    if !this.has_marked_text()
        && key_down
        && let Some(text) = text
    {
        let inserted = match text.try_cast(ns::AttrString::cls()) {
            Some(attributed) => attributed.string().to_string(),
            // SAFETY: what is not an NSAttributedString is an NSString.
            None => unsafe { &*std::ptr::from_ref(text).cast::<ns::String>() }.to_string(),
        };
        INSERTED.with_borrow_mut(|slot| *slot = Some(inserted));
    }
    if let Some(original) = ORIGINAL.get() {
        original(this, cmd, text, range);
    }
}

/// Replaces the event's text with the inserted text.
pub(crate) fn with_inserted_text(mut event: KeyEvent) -> KeyEvent {
    if event.state != ElementState::Pressed {
        return event;
    }
    let inserted = INSERTED.with_borrow_mut(Option::take);
    if let Some(inserted) = inserted
        && let Some(text) = &event.text
        && text.as_str() != inserted
        && !inserted.chars().any(char::is_control)
    {
        let text = winit::keyboard::SmolStr::new(inserted);
        event.logical_key = Key::Character(text.clone());
        event.text = Some(text);
    }
    event
}
