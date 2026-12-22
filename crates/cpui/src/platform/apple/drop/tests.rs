use std::cell::Cell;

use cidre::cg;

use super::super::new_class;
use super::*;

thread_local! {
    /// The pasteboard and place the fake dragging info reports.
    static BOARD: Cell<usize> = const { Cell::new(0) };
    static PLACE: Cell<(f64, f64)> = const { Cell::new((0.0, 0.0)) };
    static MASK: Cell<ns::DragOp> = const { Cell::new(COPY) };
}

/// What `NSPasteboard` takes whole objects with.
trait WriteObjects: Obj {
    #[objc::msg_send(writeObjects:)]
    fn write_objs(&self, objects: &ns::Array<ns::Url>) -> bool;
}

impl WriteObjects for ns::Pasteboard {}

extern "C-unwind" fn board(_: &ns::Id, _: &objc::Sel) -> *const ns::Pasteboard {
    BOARD.get() as *const ns::Pasteboard
}

extern "C-unwind" fn mask(_: &ns::Id, _: &objc::Sel) -> ns::DragOp {
    MASK.get()
}

extern "C-unwind" fn location(_: &ns::Id, _: &objc::Sel) -> cg::Point {
    let (x, y) = PLACE.get();
    cg::Point { x, y }
}

/// An object that answers as the system's dragging info does.
fn info() -> arc::R<ns::AnyDraggingInfo> {
    type Board = extern "C-unwind" fn(&ns::Id, &objc::Sel) -> *const ns::Pasteboard;
    type Mask = extern "C-unwind" fn(&ns::Id, &objc::Sel) -> ns::DragOp;
    type Location = extern "C-unwind" fn(&ns::Id, &objc::Sel) -> cg::Point;
    // SAFETY: the functions match the selectors' types, and the object is a plain one that
    // answers what a dragging info is asked here.
    unsafe {
        let class = new_class(
            c"CpuiTestDraggingInfo",
            ns::Id::cls(),
            None,
            &[
                (
                    c"draggingPasteboard",
                    std::mem::transmute::<Board, Imp>(board),
                    c"@@:",
                ),
                (
                    c"draggingSourceOperationMask",
                    std::mem::transmute::<Mask, Imp>(mask),
                    c"Q@:",
                ),
                (
                    c"draggingLocation",
                    std::mem::transmute::<Location, Imp>(location),
                    c"{CGPoint=dd}@:",
                ),
            ],
        )
        .expect("class name is free");
        std::mem::transmute::<arc::R<ns::Id>, arc::R<ns::AnyDraggingInfo>>(class.new())
    }
}

#[test]
fn what_is_dragged_over_a_view_is_reported_where_it_is_and_taken_on_a_drop() {
    let view = ns::View::with_frame(cg::Rect {
        origin: cg::Point { x: 0.0, y: 0.0 },
        size: cg::Size {
            width: 200.0,
            height: 100.0,
        },
    });
    let shared = Rc::new(Shared {
        state: DropState::default(),
        redraw: Box::new(|| {}),
    });
    register(&view, &shared);

    let mut board_ = ns::Pasteboard::with_unique_name();
    BOARD.set(std::ptr::from_ref(&*board_) as usize);
    board_.clear_contents();
    let text = ns::String::with_str("a\r\nb");
    board_.set_string_for_type(&text, ns::pasteboard_types::string());

    let info = info();
    let (entered, perform) = (sel(c"draggingEntered:"), sel(c"performDragOperation:"));
    // The view is not flipped, so y counts from the bottom: 30 from it is 70 from the top.
    PLACE.set((10.0, 30.0));
    assert_eq!(dragging(&view, entered, &info), COPY);
    let hover = shared.state.take().and_then(|d| d.hover).expect("hovering");
    assert_eq!(
        hover.kinds,
        Kinds {
            text: true,
            files: false
        }
    );
    assert_eq!(hover.at, (10.0, 70.0));

    assert!(perform_drag(&view, perform, &info));
    let dropped = shared.state.take().expect("a drop");
    assert_eq!(dropped.hover, None);
    assert_eq!(dropped.text.as_deref(), Some("a\nb"));
    assert_eq!(dropped.at, Some((10.0, 70.0)));

    // Files are not also text, and a drag of neither is refused.
    board_.clear_contents();
    let url = ns::Url::with_fs_path_str("/tmp/a.txt", false);
    board_.write_objs(&ns::Array::from_slice(&[&*url]));
    board_.set_string_for_type(&text, ns::pasteboard_types::string());
    assert_eq!(dragging(&view, entered, &info), COPY);
    let hover = shared.state.take().and_then(|d| d.hover).expect("hovering");
    assert_eq!(
        hover.kinds,
        Kinds {
            files: true,
            text: false
        }
    );
    assert!(perform_drag(&view, perform, &info));
    assert_eq!(
        shared.state.take().expect("a drop").files,
        [PathBuf::from("/tmp/a.txt")]
    );

    // A source that allows only a move gets no answer, and an empty drag none either.
    MASK.set(ns::DragOp::MOVE);
    assert_eq!(dragging(&view, entered, &info), NONE);
    MASK.set(GENERIC);
    assert_eq!(dragging(&view, entered, &info), GENERIC);
    board_.clear_contents();
    assert_eq!(dragging(&view, entered, &info), NONE);
    assert!(!perform_drag(&view, perform, &info));

    TARGETS.with_borrow_mut(|targets| targets.remove(&(std::ptr::from_ref(&*view) as usize)));
}
