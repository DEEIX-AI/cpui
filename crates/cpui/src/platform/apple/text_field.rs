//! iOS text input through an invisible system `UITextField`.
//!
//! winit's iOS view implements only `UIKeyInput`, not `UITextInput`, so composing input methods
//! such as Pinyin do not work there. Marked text becomes preedit; finished text is committed and
//! the field cleared. `deleteBackward` reports Backspace on an empty field, and
//! `textFieldShouldReturn:` reports Return.

use std::cell::RefCell;
use std::sync::{Arc, OnceLock};

use cidre::objc::Obj;
use cidre::{arc, cg, ns, objc, ui};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use super::{Imp, Registered, new_class, sel};
use crate::input::Key;
use crate::platform::TextEvent;

/// What a text field has of `UITextInput` and its traits.
trait TextInput: Obj {
    #[objc::msg_send(markedTextRange)]
    fn marked_text_range(&self) -> Option<arc::R<ns::Id>>;

    #[objc::msg_send(textInRange:)]
    fn text_in_range(&self, range: &ns::Id) -> Option<arc::R<ns::String>>;

    #[objc::msg_send(setSpellCheckingType:)]
    fn set_spell_checking_type(&mut self, kind: ns::Integer);

    /// The delegate as any object: the target's class is made at run time.
    #[objc::msg_send(setDelegate:)]
    fn set_any_delegate(&mut self, delegate: Option<&ns::Id>);
}

impl TextInput for ui::TextField {}

/// What a view has of `UIResponder`.
trait FirstResponder: Obj {
    #[objc::msg_send(becomeFirstResponder)]
    fn become_first_responder(&mut self) -> bool;

    #[objc::msg_send(resignFirstResponder)]
    fn resign_first_responder(&mut self) -> bool;
}

impl FirstResponder for ui::View {}

/// The field and its event target.
struct Bridge {
    field: arc::R<ui::TextField>,
    _target: arc::R<ns::Id>,
    window: Arc<Window>,
    focused: bool,
}

thread_local! {
    static BRIDGE: RefCell<Option<Bridge>> = const { RefCell::new(None) };
    static EVENTS: RefCell<Vec<TextEvent>> = const { RefCell::new(Vec::new()) };
}

/// Queues an event and requests a redraw; dropped when unfocused (keyboard closing).
fn push(event: TextEvent) {
    let window = BRIDGE.with_borrow(|bridge| {
        let bridge = bridge.as_ref().filter(|b| b.focused)?;
        Some(Arc::clone(&bridge.window))
    });
    if let Some(window) = window {
        EVENTS.with_borrow_mut(|events| events.push(event));
        window.request_redraw();
    }
}

pub(crate) fn take_events() -> Vec<TextEvent> {
    EVENTS.with_borrow_mut(std::mem::take)
}

/// The text of `field`, empty where it has none.
fn text(field: &ui::TextField) -> String {
    field.text().map(|text| text.to_string()).unwrap_or_default()
}

/// Implements `- (void)cpuiChanged:(UITextField *)field`, separating preedit from commits.
extern "C-unwind" fn changed(_this: &ns::Id, _cmd: &objc::Sel, field: &mut ui::TextField) {
    // UIKit calls on the main thread with a valid UITextField.
    match field.marked_text_range() {
        None => {
            let text = text(field);
            if !text.is_empty() {
                push(TextEvent::Commit(text));
            }
            push(TextEvent::Preedit(String::new(), None));
            field.set_text(None);
        }
        Some(marked) => {
            let preedit = field.text_in_range(&marked);
            let preedit = preedit.map(|text| text.to_string()).unwrap_or_default();
            push(TextEvent::Preedit(preedit, None));
        }
    }
}

/// Implements `- (BOOL)textFieldShouldReturn:`, sending Enter instead.
extern "C-unwind" fn should_return(
    _this: &ns::Id,
    _cmd: &objc::Sel,
    _field: &ui::TextField,
) -> bool {
    push(TextEvent::Key(Key::Enter));
    false
}

/// Implements the subclass's `- (void)deleteBackward`, forwarding Backspace when empty.
extern "C-unwind" fn delete_backward(this: &mut ui::TextField, cmd: &objc::Sel) {
    // The text is read before the superclass handles the delete.
    if text(this).is_empty() {
        push(TextEvent::Key(Key::Backspace));
    }
    let superclass: *const objc::Class<ui::TextField> = ui::TextField::cls();
    let this = objc::Super {
        receiver: std::ptr::from_mut(this).cast(),
        super_class: superclass.cast(),
    };
    // SAFETY: UIKit calls on the main thread with an instance of our `UITextField` subclass,
    // whose superclass has the method, of no arguments and no result.
    unsafe { objc::msg_send_super_void(&this, cmd) };
}

/// The event target class and the field subclass.
fn classes() -> Option<(&'static objc::Class<ns::Id>, &'static objc::Class<ns::Id>)> {
    static CLASSES: OnceLock<Option<(Registered, Registered)>> = OnceLock::new();
    let classes = CLASSES.get_or_init(|| {
        type Changed = extern "C-unwind" fn(&ns::Id, &objc::Sel, &mut ui::TextField);
        type Return = extern "C-unwind" fn(&ns::Id, &objc::Sel, &ui::TextField) -> bool;
        type Delete = extern "C-unwind" fn(&mut ui::TextField, &objc::Sel);
        let superclass: *const objc::Class<ui::TextField> = ui::TextField::cls();
        // SAFETY: the type encodings match `Changed`, `Return` and `Delete`, and a class is laid
        // out the same whatever its instances are typed as.
        unsafe {
            let target = new_class(
                c"CpuiTextTarget",
                ns::Id::cls(),
                None,
                &[
                    (
                        c"cpuiChanged:",
                        std::mem::transmute::<Changed, Imp>(changed),
                        c"v@:@",
                    ),
                    (
                        c"textFieldShouldReturn:",
                        std::mem::transmute::<Return, Imp>(should_return),
                        c"B@:@",
                    ),
                ],
            )?;
            let field = new_class(
                c"CpuiTextField",
                &*superclass.cast::<objc::Class<ns::Id>>(),
                None,
                &[(
                    c"deleteBackward",
                    std::mem::transmute::<Delete, Imp>(delete_backward),
                    c"v@:",
                )],
            )?;
            Some((Registered(target), Registered(field)))
        }
    });
    classes.map(|(target, field)| (target.0, field.0))
}

/// Creates the field in the window's view once. `None` if not a `UIKit` window.
fn ensure(window: &Arc<Window>) -> Option<()> {
    if BRIDGE.with_borrow(Option::is_some) {
        return Some(());
    }
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::UiKit(handle) = handle.as_raw() else {
        return None;
    };
    let (target_class, field_class) = classes()?;
    // SAFETY: on the main thread; `ui_view` is a live UIView, the target a plain object and the
    // field an instance of a `UITextField` subclass.
    let (view, target, mut field) = unsafe {
        let view: &ui::View = handle.ui_view.cast().as_ref();
        let field = std::mem::transmute::<arc::R<ns::Id>, arc::R<ui::TextField>>(field_class.new());
        (view, target_class.new(), field)
    };
    // Values are UIKit enums turning off autocorrection, capitalization and spell checking
    // (`No` = 1, `None` = 0). The field is nearly transparent: a hidden view cannot become first
    // responder.
    field.set_autocorrection_type(1);
    field.set_autocapitalization_type(0);
    field.set_spell_checking_type(1);
    field.set_alpha(0.02);
    field.set_frame(cg::Rect {
        origin: cg::Point { x: 0.0, y: 0.0 },
        size: cg::Size {
            width: 1.0,
            height: 1.0,
        },
    });
    field.set_any_delegate(Some(&target));
    field.add_target_action_for_events(
        Some(&target),
        sel(c"cpuiChanged:"),
        ui::ControlEvents::EDITING_CHANGED,
    );
    view.add_subview(&field);
    BRIDGE.with_borrow_mut(|bridge| {
        *bridge = Some(Bridge {
            field,
            _target: target,
            window: Arc::clone(window),
            focused: false,
        });
    });
    Some(())
}

/// Syncs the field with focus and the caret.
///
/// Focused, it becomes first responder (showing the keyboard) at the caret `area` in logical
/// pixels, placing the candidate window. Unfocused, the keyboard hides and the text is cleared, as
/// it is when focus switches inputs.
pub(crate) fn focus(
    window: &Arc<Window>,
    focused: bool,
    area: Option<cpui_render::Rect>,
    switched: bool,
) {
    if focused && ensure(window).is_none() {
        return;
    }
    // UIKit calls `changed` synchronously below, so do not hold the `BRIDGE` borrow.
    let state = BRIDGE.with_borrow_mut(|bridge| {
        let bridge = bridge.as_mut()?;
        let toggled = focused != bridge.focused;
        bridge.focused = focused;
        Some((bridge.field.clone(), toggled))
    });
    let Some((mut field, toggled)) = state else {
        return;
    };
    // On the main thread; the superview is the live `ui_view`.
    if let Some(a) = area {
        field.set_frame(cg::Rect {
            origin: cg::Point {
                x: a.x.into(),
                y: a.y.into(),
            },
            size: cg::Size {
                width: a.w.max(1.0).into(),
                height: a.h.into(),
            },
        });
    }
    if toggled && focused {
        field.become_first_responder();
    } else if switched && focused {
        field.set_text(None);
    } else if toggled {
        field.set_text(None);
        field.resign_first_responder();
        // winit's view regains first responder and shows the keyboard: resign it too.
        if let Some(mut view) = field.superview() {
            view.resign_first_responder();
        }
        field.set_text(None);
    }
}
