//! What the modules here share of `AppKit`: classes by their symbols, and bitmap images.

use cidre::{arc, define_obj_type, ns, objc};

/// Gives a type the class of a linked framework it stands for: `cls_ptr`, which class methods
/// declared with `objc::msg_send` send to, and `alloc`.
macro_rules! class {
    ($type:ty, $name:ident) => {
        impl $type {
            pub(super) fn cls_ptr() -> *const std::ffi::c_void {
                // SAFETY: matches the framework's symbol, the class, which lives as long as the
                // process.
                unsafe extern "C" {
                    #[link_name = concat!("OBJC_CLASS_$_", stringify!($name))]
                    static CLASS: cidre::objc::Class<$type>;
                }
                (&raw const CLASS).cast()
            }

            #[allow(dead_code)] // not every class is allocated
            pub(super) fn alloc() -> cidre::arc::A<Self> {
                // SAFETY: `cls_ptr` is the address of the class, which lives as long as the
                // process.
                unsafe { &*Self::cls_ptr().cast::<cidre::objc::Class<Self>>() }.alloc()
            }
        }
    };
}
pub(super) use class;

define_obj_type!(
    /// `NSBitmapImageRep`.
    pub(super) BitmapImageRep(ns::Id)
);

class!(BitmapImageRep, NSBitmapImageRep);

impl BitmapImageRep {
    /// `NSBitmapImageFileTypePNG`.
    pub(super) const PNG: ns::UInteger = 4;

    #[objc::msg_send(imageRepWithData:)]
    pub(super) fn with_data(data: &ns::Data) -> Option<arc::R<Self>>;

    #[objc::msg_send(representationUsingType:properties:)]
    pub(super) fn representation(
        &self,
        kind: ns::UInteger,
        properties: &ns::Dictionary<ns::String, ns::Id>,
    ) -> Option<arc::R<ns::Data>>;

    #[objc::msg_send(TIFFRepresentation)]
    pub(super) fn tiff(&self) -> Option<arc::R<ns::Data>>;

    #[objc::msg_send(bitmapData)]
    pub(super) fn bitmap_data(&self) -> *mut u8;

    #[objc::msg_send(bytesPerRow)]
    pub(super) fn bytes_per_row(&self) -> ns::Integer;
}

/// The initializer of an allocated `NSBitmapImageRep`.
pub(super) trait BitmapImageRepInit: Sized {
    #[objc::msg_send(
        initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:
        isPlanar:colorSpaceName:bytesPerRow:bitsPerPixel:
    )]
    #[allow(clippy::too_many_arguments)]
    fn init_with_planes(
        self,
        planes: *mut *mut u8,
        width: ns::Integer,
        height: ns::Integer,
        bits_per_sample: ns::Integer,
        samples_per_pixel: ns::Integer,
        has_alpha: bool,
        is_planar: bool,
        color_space: &ns::String,
        bytes_per_row: ns::Integer,
        bits_per_pixel: ns::Integer,
    ) -> Option<arc::R<BitmapImageRep>>;
}

impl BitmapImageRepInit for arc::A<BitmapImageRep> {}
