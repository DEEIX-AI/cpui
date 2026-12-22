//! Clipboard text and images: `NSPasteboard` on macOS, `UIPasteboard` on iOS.

#[cfg(target_os = "ios")]
use cidre::ui;
use cidre::{ns, objc};

#[cfg(target_os = "macos")]
use super::appkit::BitmapImageRep;

#[cfg(target_os = "ios")]
#[link(name = "UIKit", kind = "framework")]
// SAFETY: matches UIKit's declaration: a UIImage in, an autoreleased NSData or nil out.
unsafe extern "C" {
    fn UIImagePNGRepresentation(image: &ui::Image) -> Option<&ns::Data>;
}

/// The pasteboard's text, on the main thread.
pub(crate) fn text() -> Option<String> {
    #[cfg(target_os = "macos")]
    let string = ns::Pasteboard::general().string_for_type(ns::pasteboard_types::string());
    #[cfg(target_os = "ios")]
    let string = ui::Pasteboard::general().string();
    string.map(|string| string.to_string())
}

/// The pasteboard's image as a PNG file: as it is, or converted from the TIFF that most macOS
/// apps copy, and on iOS from an image of any type. Copied files are not an image, though the
/// Finder adds their icon as TIFF.
pub(crate) fn image() -> Option<Vec<u8>> {
    // On the main thread; the data is copied before the pool releases it.
    objc::ar_pool(|| {
        #[cfg(target_os = "macos")]
        let png = {
            let board = ns::Pasteboard::general();
            match board.data_for_type(ns::pasteboard_types::png()) {
                Some(png) => png,
                None => {
                    let files = ns::pasteboard_types::file_url();
                    if board.types().is_some_and(|types| types.contains(files)) {
                        return None;
                    }
                    let tiff = board.data_for_type(ns::pasteboard_types::tiff())?;
                    let image = BitmapImageRep::with_data(&tiff)?;
                    image.representation(BitmapImageRep::PNG, &ns::Dictionary::new())?
                }
            }
        };
        #[cfg(target_os = "ios")]
        let image;
        #[cfg(target_os = "ios")]
        let png = {
            let board = ui::Pasteboard::general();
            // Checked without reading it, which asks the user for permission.
            if !board.has_images() {
                return None;
            }
            image = board.image()?;
            // SAFETY: `image` is a valid UIImage; the data lives until the pool is drained.
            unsafe { UIImagePNGRepresentation(&image) }?
        };
        let bytes = png.bytes();
        // SAFETY: the data object owns `len` bytes at `bytes`, which are copied while it is alive.
        (!bytes.is_null()).then(|| unsafe { std::slice::from_raw_parts(bytes, png.len()) }.to_vec())
    })
}

/// Copies `text` to the pasteboard, on the main thread.
pub(crate) fn set_text(text: &str) {
    let string = ns::String::with_str(text);
    #[cfg(target_os = "macos")]
    {
        let mut board = ns::Pasteboard::general();
        board.clear_contents();
        board.set_string_for_type(&string, ns::pasteboard_types::string());
    }
    #[cfg(target_os = "ios")]
    ui::Pasteboard::general().set_string(Some(&string));
}

/// Copies a PNG file to the pasteboard: as it is, and on macOS also as the TIFF most apps read.
pub(crate) fn set_image(png: &[u8]) {
    // On the main thread; `NSData` copies `png`.
    objc::ar_pool(|| {
        let data = ns::Data::with_bytes(png);
        #[cfg(target_os = "macos")]
        {
            let mut board = ns::Pasteboard::general();
            board.clear_contents();
            board.set_data_for_type(Some(&data), ns::pasteboard_types::png());
            let tiff = BitmapImageRep::with_data(&data).and_then(|image| image.tiff());
            if let Some(tiff) = tiff {
                board.set_data_for_type(Some(&tiff), ns::pasteboard_types::tiff());
            }
        }
        #[cfg(target_os = "ios")]
        ui::Pasteboard::general()
            .set_data_for_pasteboard_type(&data, &ns::String::with_str("public.png"));
    });
}
