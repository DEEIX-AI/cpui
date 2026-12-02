//! Clipboard text and images: `NSPasteboard` on macOS, `UIPasteboard` on iOS.

use std::ffi::c_void;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
#[cfg(target_os = "macos")]
use objc2::runtime::Bool;
use objc2::{class, msg_send};

use super::rust_string;

const UTF8: usize = 4;

#[cfg(target_os = "macos")]
#[link(name = "AppKit", kind = "framework")]
// SAFETY: matches AppKit's symbols, global NSString pointers valid for the whole process.
unsafe extern "C" {
    static NSPasteboardTypeString: &'static AnyObject;
    static NSPasteboardTypePNG: &'static AnyObject;
}

pub(super) fn ns_string(text: &str) -> Option<Retained<AnyObject>> {
    // SAFETY: the uninitialized `alloc` result is initialized at once; the bytes are valid for the
    // call with the right length; failure returns nil.
    unsafe {
        let string: Allocated<AnyObject> = msg_send![class!(NSString), alloc];
        let bytes = text.as_ptr().cast::<c_void>();
        msg_send![string, initWithBytes: bytes, length: text.len(), encoding: UTF8]
    }
}

pub(crate) fn text() -> Option<String> {
    // SAFETY: public pasteboard methods on the main thread; the result is nil or a valid NSString.
    unsafe {
        #[cfg(target_os = "macos")]
        let string: *mut AnyObject = {
            let board: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
            msg_send![board, stringForType: NSPasteboardTypeString]
        };
        #[cfg(target_os = "ios")]
        let string: *mut AnyObject = {
            let board: *mut AnyObject = msg_send![class!(UIPasteboard), generalPasteboard];
            msg_send![board, string]
        };
        (!string.is_null()).then(|| rust_string(string))
    }
}

/// The pasteboard's PNG image, if it holds one.
///
/// DisCometix patch: pasting a copied image into the composer. Only PNG is read; a pasteboard
/// with just TIFF or a file URL reports no image.
pub(crate) fn image() -> Option<Vec<u8>> {
    // SAFETY: public pasteboard methods on the main thread; nil results are checked, and the
    // data's bytes are copied while the autoreleased NSData is alive.
    unsafe {
        #[cfg(target_os = "macos")]
        let data: *mut AnyObject = {
            let board: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
            msg_send![board, dataForType: NSPasteboardTypePNG]
        };
        #[cfg(target_os = "ios")]
        let data: *mut AnyObject = {
            let png = ns_string("public.png")?;
            let board: *mut AnyObject = msg_send![class!(UIPasteboard), generalPasteboard];
            msg_send![board, dataForPasteboardType: &*png]
        };
        if data.is_null() {
            return None;
        }
        let len: usize = msg_send![data, length];
        let bytes: *const u8 = msg_send![data, bytes];
        (len > 0 && !bytes.is_null()).then(|| std::slice::from_raw_parts(bytes, len).to_vec())
    }
}

pub(crate) fn set_text(text: &str) {
    let Some(string) = ns_string(text) else {
        return;
    };
    // SAFETY: public pasteboard methods on the main thread; `string` is a valid NSString.
    unsafe {
        #[cfg(target_os = "macos")]
        {
            let board: *mut AnyObject = msg_send![class!(NSPasteboard), generalPasteboard];
            let _: isize = msg_send![board, clearContents];
            let _: Bool = msg_send![board, setString: &*string, forType: NSPasteboardTypeString];
        }
        #[cfg(target_os = "ios")]
        {
            let board: *mut AnyObject = msg_send![class!(UIPasteboard), generalPasteboard];
            let _: () = msg_send![board, setString: &*string];
        }
    }
}
