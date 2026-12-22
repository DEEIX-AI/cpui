//! Dragging text or files out of a window to another program, with a dragging session of the
//! window's view: the system runs the drag and reports how it ended.

use std::cell::{OnceCell, RefCell};
use std::ffi::c_void;
use std::sync::{Arc, OnceLock};

use cidre::arc::Retain;
use cidre::objc::Obj;
use cidre::{arc, cg, define_obj_type, ns, objc};
use winit::window::Window;

use super::appkit::{BitmapImageRep, BitmapImageRepInit, class};
use super::{Imp, Registered, new_class, ns_view};
use crate::drag_out::{DragEnd, DragImage, DragOut, Later};

#[link(name = "AppKit", kind = "framework")]
// SAFETY: matches AppKit's symbol, a global NSString valid for the whole process.
unsafe extern "C" {
    static NSDeviceRGBColorSpace: &'static ns::String;
}

/// `NSEventTypeLeftMouseDown`.
const LEFT_MOUSE_DOWN: ns::UInteger = 1;

/// What runs when a session ends.
type Done = Box<dyn FnOnce(DragEnd)>;

thread_local! {
    /// What runs when the session in progress ends.
    static SESSION: RefCell<Option<Done>> = const { RefCell::new(None) };
    /// The source of every session: it holds nothing of its own, and lives as long as the thread,
    /// as the session does not keep it alive.
    static SOURCE: OnceCell<arc::R<ns::Id>> = const { OnceCell::new() };
    /// The files made as the drop asks for them, and the providers of their items, one each in
    /// the order of the files. An item does not keep its provider alive, so they stay until the
    /// next drag, in case the program takes its data after this one ended.
    static LATER: RefCell<Option<(Later, Vec<arc::R<ns::Id>>)>> = const { RefCell::new(None) };
}

define_obj_type!(
    /// `NSPasteboardItem`.
    PasteboardItem(ns::Id)
);

class!(PasteboardItem, NSPasteboardItem);

impl PasteboardItem {
    #[objc::msg_send(setDataProvider:forTypes:)]
    fn set_data_provider(&self, provider: &ns::Id, types: &ns::Array<ns::PasteboardType>) -> bool;

    #[objc::msg_send(setString:forType:)]
    fn set_string(&self, string: &ns::String, kind: &ns::PasteboardType) -> bool;
}

define_obj_type!(
    /// `NSDraggingItem`.
    DraggingItem(ns::Id)
);

class!(DraggingItem, NSDraggingItem);

impl DraggingItem {
    #[objc::msg_send(setDraggingFrame:contents:)]
    fn set_dragging_frame(&self, frame: cg::Rect, contents: &ns::Image);
}

/// The initializer of an allocated `NSDraggingItem`.
trait DraggingItemInit: Sized {
    #[objc::msg_send(initWithPasteboardWriter:)]
    fn init_with_writer(self, writer: &ns::Id) -> arc::R<DraggingItem>;
}

impl DraggingItemInit for arc::A<DraggingItem> {}

/// The initializer of an allocated `NSImage` with no representation yet.
trait ImageInit: Sized {
    #[objc::msg_send(initWithSize:)]
    fn init_with_size(self, size: cg::Size) -> Option<arc::R<ns::Image>>;
}

impl ImageInit for arc::A<ns::Image> {}

/// What an `NSImage` is given to draw.
trait Representations: Obj {
    #[objc::msg_send(addRepresentation:)]
    fn add_representation(&mut self, rep: &BitmapImageRep);
}

impl Representations for ns::Image {}

/// How a view starts a drag.
trait DraggingSession: Obj {
    #[objc::msg_send(beginDraggingSessionWithItems:event:source:)]
    fn begin_dragging_session(
        &self,
        items: &ns::Array<DraggingItem>,
        event: &ns::Event,
        source: &ns::Id,
    ) -> Option<arc::R<ns::Id>>;
}

impl DraggingSession for ns::View {}

/// `NSURL`, for the URL of a path that is a directory if the file system says so.
struct FileUrl;

impl FileUrl {
    fn cls_ptr() -> *const c_void {
        ns::Url::cls_ptr()
    }

    #[objc::msg_send(fileURLWithPath:)]
    fn with_path(path: &ns::String) -> Option<arc::R<ns::Url>>;
}

/// `NSEvent`, for an event of the mouse made here.
struct MouseEvent;

impl MouseEvent {
    fn cls_ptr() -> *const c_void {
        ns::Event::cls_ptr()
    }

    #[objc::msg_send(
        mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:
        clickCount:pressure:
    )]
    #[allow(clippy::too_many_arguments)]
    fn with(
        kind: ns::UInteger,
        location: cg::Point,
        modifier_flags: ns::UInteger,
        timestamp: ns::TimeInterval,
        window_number: ns::Integer,
        context: Option<&ns::Id>,
        event_number: ns::Integer,
        click_count: ns::Integer,
        pressure: f32,
    ) -> Option<arc::R<ns::Event>>;
}

/// The class of the objects that make the file of a dragged item as a program takes it.
fn provider_class() -> Option<&'static objc::Class<ns::Id>> {
    static CLASS: OnceLock<Option<Registered>> = OnceLock::new();
    let class = CLASS.get_or_init(|| {
        type Provide = extern "C-unwind" fn(
            &ns::Id,
            &objc::Sel,
            Option<&ns::Pasteboard>,
            &PasteboardItem,
            &ns::PasteboardType,
        );
        // SAFETY: the type encoding matches `Provide`, that of the method of
        // `NSPasteboardItemDataProvider`.
        unsafe {
            let provide = std::mem::transmute::<Provide, Imp>(provide);
            new_class(
                c"CpuiFileProvider",
                ns::Id::cls(),
                Some(c"NSPasteboardItemDataProvider"),
                &[(c"pasteboard:item:provideDataForType:", provide, c"v@:@@@")],
            )
        }
        .map(Registered)
    });
    class.map(|class| class.0)
}

/// Gives the item the file URL of its path, which the first item to be asked makes.
extern "C-unwind" fn provide(
    this: &ns::Id,
    _: &objc::Sel,
    _: Option<&ns::Pasteboard>,
    item: &PasteboardItem,
    kind: &ns::PasteboardType,
) {
    let path = LATER.with_borrow(|later| {
        let (later, providers) = later.as_ref()?;
        let index = providers.iter().position(|p| std::ptr::eq(p.as_ptr(), this))?;
        later.paths().into_iter().nth(index)
    });
    let Some(path) = path else { return };
    // On the main thread; `item` and `kind` are live objects the system passes for the call.
    let url = FileUrl::with_path(&ns::String::with_str(&path.to_string_lossy()));
    if let Some(text) = url.and_then(|url| url.abs_string()) {
        item.set_string(&text, kind);
    }
}

/// The items of `later`'s files, which make their paths as a program takes them.
fn lazy_items(later: &Later) -> Option<Vec<arc::R<ns::Id>>> {
    let class = provider_class()?;
    let mut providers = Vec::new();
    let mut items = Vec::new();
    let kind = ns::String::with_str("public.file-url");
    let kinds = ns::Array::from_slice(&[&*kind]);
    for _ in 0..later.count() {
        // SAFETY: the class is `NSObject` with one more method, and `NSPasteboardItem` has a
        // plain `init`. The provider is kept in `LATER`, as the item does not keep it.
        let (provider, item) = unsafe { (class.new(), PasteboardItem::alloc().init_unchecked()) };
        if !item.set_data_provider(&provider, &kinds) {
            return None;
        }
        providers.push(provider);
        items.push(item.as_id_ref().retained());
    }
    LATER.set(Some((later.clone(), providers)));
    Some(items)
}

/// The class of the object that tells the system what a drag allows and hears how it ended.
fn source_class() -> Option<&'static objc::Class<ns::Id>> {
    static CLASS: OnceLock<Option<Registered>> = OnceLock::new();
    let class = CLASS.get_or_init(|| {
        type Mask = extern "C-unwind" fn(&ns::Id, &objc::Sel, &ns::Id, ns::Integer) -> ns::DragOp;
        type Ended = extern "C-unwind" fn(&ns::Id, &objc::Sel, &ns::Id, cg::Point, ns::DragOp);
        // SAFETY: the type encodings match `Mask` and `Ended`, those of the methods of
        // `NSDraggingSource`.
        unsafe {
            let mask = std::mem::transmute::<Mask, Imp>(mask);
            let ended = std::mem::transmute::<Ended, Imp>(ended);
            new_class(
                c"CpuiDragSource",
                ns::Id::cls(),
                None,
                &[
                    (
                        c"draggingSession:sourceOperationMaskForDraggingContext:",
                        mask,
                        c"Q@:@q",
                    ),
                    (
                        c"draggingSession:endedAtPoint:operation:",
                        ended,
                        c"v@:@{CGPoint=dd}Q",
                    ),
                ],
            )
        }
        .map(Registered)
    });
    class.map(|class| class.0)
}

/// A copy, to other programs and to this window: what is dragged is never moved away.
extern "C-unwind" fn mask(_: &ns::Id, _: &objc::Sel, _: &ns::Id, _: ns::Integer) -> ns::DragOp {
    ns::DragOp::COPY
}

extern "C-unwind" fn ended(
    _: &ns::Id,
    _: &objc::Sel,
    _: &ns::Id,
    _: cg::Point,
    operation: ns::DragOp,
) {
    if let Some(session) = SESSION.with_borrow_mut(Option::take) {
        let end = if operation == ns::DragOp::NONE {
            DragEnd::Cancelled
        } else {
            DragEnd::Dropped
        };
        session(end);
    }
}

/// The picture as an `NSImage` of the size it has in logical pixels.
fn ns_image(image: &DragImage) -> Option<arc::R<ns::Image>> {
    let (width, height) = (image.width as usize, image.height as usize);
    // SAFETY: reading an immutable static of AppKit.
    let space = unsafe { NSDeviceRGBColorSpace };
    // 8 bits for each of 4 channels, premultiplied, in rows that follow each other.
    let rep = BitmapImageRep::alloc().init_with_planes(
        std::ptr::null_mut(),
        width as ns::Integer,
        height as ns::Integer,
        8,
        4,
        true,
        false,
        space,
        0,
        0,
    )?;
    let data = rep.bitmap_data();
    if data.is_null() {
        return None;
    }
    let bytes_per_row = rep.bytes_per_row();
    // SAFETY: the representation's buffer is `height` rows of `bytes_per_row` bytes, each at
    // least `width * 4`, which the pixels fill.
    unsafe {
        for (y, row) in image.pixels.chunks_exact(width).enumerate().take(height) {
            let out = data.offset(y as isize * bytes_per_row);
            for (x, &pixel) in row.iter().enumerate() {
                let [a, r, g, b] = pixel.to_be_bytes();
                out.add(x * 4).copy_from_nonoverlapping([r, g, b, a].as_ptr(), 4);
            }
        }
    }
    let (width, height) = image.logical_size();
    let mut picture = ns::Image::alloc().init_with_size(cg::Size { width, height })?;
    // The image keeps the representation.
    picture.add_representation(&rep);
    Some(picture)
}

/// An image that shows nothing.
fn blank_image() -> Option<arc::R<ns::Image>> {
    ns::Image::alloc().init_with_size(cg::Size {
        width: 1.0,
        height: 1.0,
    })
}

/// Starts dragging `out` from the window's view, from `at` in logical pixels, and calls `done`
/// when the system ends the drag. Returns `false`, without calling it, where there is nothing to
/// start.
pub(crate) fn drag_out(
    window: &Arc<Window>,
    out: &DragOut,
    image: Option<&DragImage>,
    at: (f32, f32),
    done: Done,
) -> bool {
    let Some(view) = ns_view(window) else {
        return false;
    };
    let Some(class) = source_class() else {
        return false;
    };
    if SESSION.with_borrow(Option::is_some) {
        return false;
    }
    // On the main thread. The view is not flipped, so its height turns a position from the top
    // into one from the bottom.
    let in_view = cg::Point {
        x: f64::from(at.0),
        y: view.bounds().size.height - f64::from(at.1),
    };
    let Some(ns_window) = view.window() else {
        return false;
    };
    // The event is made as a press at the pointer, which the session needs to begin; the system
    // follows the real button from there.
    let event = MouseEvent::with(
        LEFT_MOUSE_DOWN,
        view.convert_point_to_view(in_view, None),
        0,
        ns::ProcessInfo::current().system_uptime(),
        ns_window.window_number(),
        None,
        0,
        1,
        1.0,
    );
    let Some(event) = event else {
        return false;
    };
    // Every item needs a picture, and AppKit raises an exception for one without: a blank one
    // where the drag has none.
    let Some(picture) = image.and_then(ns_image).or_else(blank_image) else {
        return false;
    };
    let (width, height) = image.map_or((1.0, 1.0), DragImage::logical_size);
    // The picture is centered on the pointer.
    let frame = cg::Rect {
        origin: cg::Point {
            x: in_view.x - width / 2.0,
            y: in_view.y - height / 2.0,
        },
        size: cg::Size { width, height },
    };
    let mut writers: Vec<arc::R<ns::Id>> = Vec::new();
    for path in &out.files {
        let url = FileUrl::with_path(&ns::String::with_str(&path.to_string_lossy()));
        writers.extend(url.map(|url| url.as_id_ref().retained()));
    }
    writers.extend(out.later.as_ref().and_then(lazy_items).into_iter().flatten());
    let text = out.text.as_deref().filter(|t| !t.is_empty());
    writers.extend(text.map(|text| ns::String::with_str(text).as_id_ref().retained()));
    if writers.is_empty() {
        return false;
    }
    let mut items = ns::ArrayMut::<DraggingItem>::with_capacity(writers.len());
    for writer in &writers {
        let item = DraggingItem::alloc().init_with_writer(writer);
        // The same picture on each, one over the other, so that they show as one.
        item.set_dragging_frame(frame, &picture);
        items.push(&item);
    }
    let source = SOURCE.with(|source| {
        // SAFETY: the class is `NSObject` with two more methods, so `new` gives a plain object.
        source.get_or_init(|| unsafe { class.new() }).retained()
    });
    SESSION.set(Some(done));
    if view.begin_dragging_session(&items, &event, &source).is_none() {
        SESSION.set(None);
        return false;
    }
    true
}
