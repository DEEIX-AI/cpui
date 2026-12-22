//! What other programs drag over a window: files, text and links, through the drag destination of
//! the window's view, which also reports where the pointer is.
//!
//! winit registers the window for files alone and tells where nothing. The view is registered
//! too, and takes a drag first.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CString;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use cidre::ns::DraggingInfo;
use cidre::objc::Obj;
use cidre::{arc, ns, objc};
use winit::window::Window;

use super::{BOOL, Imp, class_of, ns_view, sel};
use crate::platform::drops::{DropState, Drops, Hover, Kinds};

/// What the window answers, as it takes a copy of what is dragged and never moves it away from
/// its source.
const NONE: ns::DragOp = ns::DragOp::NONE;
const COPY: ns::DragOp = ns::DragOp::COPY;
const GENERIC: ns::DragOp = ns::DragOp::GENERIC;

/// What a pasteboard tells before it is read.
trait CanRead: Obj {
    #[objc::msg_send(canReadObjectForClasses:options:)]
    fn can_read_obj_for_classes(
        &self,
        classes: &ns::Array<ns::Id>,
        options: Option<&ns::Dictionary<ns::PasteboardReadingOptionKey, ns::Id>>,
    ) -> bool;
}

impl CanRead for ns::Pasteboard {}

struct Shared {
    state: DropState,
    /// Asks the window for a frame.
    redraw: Box<dyn Fn()>,
}

thread_local! {
    /// The drop target of each view that has one, by the view's address.
    static TARGETS: RefCell<HashMap<usize, Rc<Shared>>> = RefCell::default();
}

/// A window's drop target.
pub(crate) struct DropTarget {
    view: usize,
    shared: Rc<Shared>,
}

impl DropTarget {
    /// `None` where the window has no view.
    pub(crate) fn attach(window: &Arc<Window>) -> Option<DropTarget> {
        let view = ns_view(window)?;
        let drawn = Arc::clone(window);
        let shared = Rc::new(Shared {
            state: DropState::default(),
            redraw: Box::new(move || drawn.request_redraw()),
        });
        if let Some(class) = class_of(view) {
            add_methods(class);
        }
        register(view, &shared);
        Some(DropTarget {
            view: std::ptr::from_ref(view) as usize,
            shared,
        })
    }

    /// What was dragged over the window or dropped on it since the last call.
    pub(crate) fn take(&self) -> Option<Drops> {
        self.shared.state.take()
    }
}

impl Drop for DropTarget {
    fn drop(&mut self) {
        TARGETS.with_borrow_mut(|targets| targets.remove(&self.view));
        // SAFETY: the target is dropped with the window's platform features, so the view is
        // alive, and nothing else refers to it during the call; unregistering a view that is not
        // registered does nothing.
        unsafe { &mut *(self.view as *mut ns::View) }.unregister_dragged_types();
    }
}

/// Makes `view` take what it is sent: files, text and links.
fn register(view: &ns::View, shared: &Rc<Shared>) {
    TARGETS.with_borrow_mut(|targets| {
        targets.insert(std::ptr::from_ref(view) as usize, Rc::clone(shared));
    });
    // The older name of files too, which some programs still write.
    let files = ns::String::with_str("NSFilenamesPboardType");
    let types = ns::Array::from_slice(&[
        ns::pasteboard_types::file_url(),
        &*files,
        ns::pasteboard_types::string(),
        ns::pasteboard_types::url(),
    ]);
    // On the main thread.
    view.retained().register_for_dragged_types(&types);
}

/// Adds the drag destination methods to `class`, the view's: winit's, or one made from it for
/// the accessibility tree. `class_addMethod` adds only where the class has no such method itself,
/// so a class gets them once, nothing winit does is replaced and `NSView` is unchanged.
fn add_methods(class: &objc::Class<ns::Id>) {
    type Dragging = extern "C-unwind" fn(&ns::View, &objc::Sel, &ns::AnyDraggingInfo) -> ns::DragOp;
    type Exited = extern "C-unwind" fn(&ns::View, &objc::Sel, Option<&ns::AnyDraggingInfo>);
    type Perform = extern "C-unwind" fn(&ns::View, &objc::Sel, &ns::AnyDraggingInfo) -> bool;
    let signature = |returns: &str| CString::new(format!("{returns}@:@")).ok();
    let (Some(operation), Some(none), Some(performed)) =
        (signature("Q"), signature("v"), signature(BOOL))
    else {
        return;
    };
    // SAFETY: `class` is a view class, valid for the process. Each function matches the types
    // given with its selector.
    unsafe {
        let entered = std::mem::transmute::<Dragging, Imp>(dragging);
        let exited = std::mem::transmute::<Exited, Imp>(dragging_exited);
        let perform = std::mem::transmute::<Perform, Imp>(perform_drag);
        let add = |name, imp, types: &CString| {
            objc::class_addMethod(class, sel(name), imp, types.as_ptr().cast())
        };
        add(c"draggingEntered:", entered, &operation);
        add(c"draggingUpdated:", entered, &operation);
        add(c"draggingExited:", exited, &none);
        add(c"performDragOperation:", perform, &performed);
    }
}

/// The drop target of `view`.
fn target(view: &ns::View) -> Option<Rc<Shared>> {
    let view = std::ptr::from_ref(view) as usize;
    TARGETS.with_borrow(|targets| targets.get(&view).cloned())
}

/// The classes a pasteboard is read as to get files, and how.
type FileQuery = (
    arc::R<ns::Array<ns::Id>>,
    arc::R<ns::Dictionary<ns::PasteboardReadingOptionKey, ns::Id>>,
);

/// The classes a pasteboard is read as to get files: `NSURL`, of file URLs only. It reads what
/// is written as file URLs and as the older list of paths alike.
fn file_query() -> FileQuery {
    let classes = ns::Array::from_slice(&[ns::Url::cls().as_id_ref()]);
    let yes = ns::Number::with_bool(true);
    let options = ns::Dictionary::with_keys_values(
        &[ns::pasteboard_reading_option_key::url_reading_file_urls_only()],
        &[yes.as_id_ref()],
    );
    (classes, options)
}

/// What a drag carries that the window takes. A drag of files may carry their names as text too,
/// which is not text to insert: files are not also text.
fn kinds(board: &ns::Pasteboard) -> Kinds {
    let (classes, options) = file_query();
    let files = board.can_read_obj_for_classes(&classes, Some(&options));
    let has = |name: &ns::PasteboardType| {
        board.available_type_from_array(&ns::Array::from_slice(&[name])).is_some()
    };
    let text = has(ns::pasteboard_types::string()) || has(ns::pasteboard_types::url());
    Kinds {
        files,
        text: text && !files,
    }
}

/// The files of a drag, by their paths.
fn files(board: &ns::Pasteboard) -> Vec<PathBuf> {
    let (classes, options) = file_query();
    let Some(list) = board.read_objs_for_classes_opts(&classes, Some(&options)) else {
        return Vec::new();
    };
    list.iter()
        .map(|url| {
            let path = url.try_cast(ns::Url::cls()).and_then(ns::Url::path);
            PathBuf::from(path.map(|path| path.to_string()).unwrap_or_default())
        })
        .collect()
}

/// The text of a drag, or the address of a link, with `\n` for line breaks.
fn text(board: &ns::Pasteboard) -> Option<String> {
    let string = board
        .string_for_type(ns::pasteboard_types::string())
        .or_else(|| board.string_for_type(ns::pasteboard_types::url()))?;
    let text = string.to_string().replace("\r\n", "\n");
    (!text.is_empty()).then_some(text)
}

/// Where the drag is in `view`, in logical pixels from its top left.
fn place(view: &ns::View, info: &ns::AnyDraggingInfo) -> (f32, f32) {
    // The view is flipped or not, and its height is read for the one that is not.
    let at = view.convert_point_from_view(info.dragging_location(), None);
    let y = if view.is_flipped() {
        at.y
    } else {
        view.bounds().size.height - at.y
    };
    (at.x as f32, y as f32)
}

/// What the window answers a drag whose source allows `mask`: a copy, or what the source leaves
/// to the destination. Moving or linking is left to the source's other destinations.
fn operation(info: &ns::AnyDraggingInfo) -> ns::DragOp {
    let mask = info.dragging_src_op_mask();
    if mask.contains(COPY) {
        COPY
    } else if mask.contains(GENERIC) {
        GENERIC
    } else {
        NONE
    }
}

/// The drag in `info` has entered the view or moved in it.
extern "C-unwind" fn dragging(
    view: &ns::View,
    _: &objc::Sel,
    info: &ns::AnyDraggingInfo,
) -> ns::DragOp {
    let Some(shared) = target(view) else {
        return NONE;
    };
    let board = info.dragging_pasteboard();
    let (kinds, operation) = (kinds(&board), operation(info));
    if !kinds.any() || operation == NONE {
        shared.state.left();
        (shared.redraw)();
        return NONE;
    }
    shared.state.over(Hover {
        kinds,
        at: place(view, info),
    });
    (shared.redraw)();
    operation
}

extern "C-unwind" fn dragging_exited(
    view: &ns::View,
    _: &objc::Sel,
    _: Option<&ns::AnyDraggingInfo>,
) {
    if let Some(shared) = target(view) {
        shared.state.left();
        (shared.redraw)();
    }
}

extern "C-unwind" fn perform_drag(
    view: &ns::View,
    _: &objc::Sel,
    info: &ns::AnyDraggingInfo,
) -> bool {
    let Some(shared) = target(view) else {
        return false;
    };
    let board = info.dragging_pasteboard();
    let kinds = kinds(&board);
    let files = if kinds.files {
        files(&board)
    } else {
        Vec::new()
    };
    let text = if kinds.text { text(&board) } else { None };
    let taken = !files.is_empty() || text.is_some();
    if taken {
        shared.state.dropped(files, text, place(view, info));
    } else {
        shared.state.left();
    }
    (shared.redraw)();
    taken
}

#[cfg(test)]
mod tests;
