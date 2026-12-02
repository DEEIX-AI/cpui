//! Reading an image from the system clipboard.
//!
//! Composer paste (Ctrl+V with a screenshot or a copied image) needs the
//! clipboard's image, which the text-only clipboard of upstream 0.1.1 never reads. The image is
//! returned encoded, so callers decode it with whatever codec they already link (`Bitmap::from_png`
//! with the `png` feature, or an image crate).
//!
//! Windows reads the registered `PNG` format first and falls back to a DIB (converted to a BMP
//! file); macOS and iOS read the pasteboard's PNG data; Linux asks the X11 selection for
//! `image/png`. Other platforms report `None`.

use crate::platform::{ClipboardImageData, clipboard_image, clipboard_text};

/// The encoded format of a [`ClipboardImage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClipboardImageFormat {
    /// PNG bytes, starting with the signature.
    Png,
    /// BMP bytes, starting with `BM`: a clipboard DIB with a file header in front.
    Bmp,
}

/// An image read from the system clipboard, still encoded.
///
/// Paste an image with `read_clipboard_image()`, decode
/// [`data`](ClipboardImage::data) with `Bitmap::from_png` for PNG (the `png` feature) or an image
/// decoder for the other formats, then upload or show it. The dimensions are known without
/// decoding.
#[derive(Debug, Clone)]
pub struct ClipboardImage {
    /// The encoding of [`data`](ClipboardImage::data).
    pub format: ClipboardImageFormat,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Encoded bytes in [`format`](ClipboardImage::format).
    pub data: Vec<u8>,
}

/// Reads plain text from the system clipboard, with `\n` newlines.
///
/// The selection quote bar's "copy quote" memory must compare the
/// clipboard's current text with the copied block before auto-inserting it into the
/// composer, which the write-only clipboard of upstream 0.1.1 cannot do. Returns `None`
/// when the clipboard holds no text.
///
/// # Examples
///
/// ```no_run
/// # fn main() {
/// if let Some(text) = cpui::read_clipboard_text() {
///     println!("{text}");
/// }
/// # }
/// ```
pub fn read_clipboard_text() -> Option<String> {
    clipboard_text()
}

/// Reads an image from the system clipboard.
///
/// Returns `None` when the clipboard holds no image this platform can read.
///
/// # Examples
///
/// ```no_run
/// # fn main() {
/// if let Some(image) = cpui::read_clipboard_image() {
///     println!("{}x{} {:?}", image.width, image.height, image.format);
/// }
/// # }
/// ```
pub fn read_clipboard_image() -> Option<ClipboardImage> {
    let (format, data) = match clipboard_image()? {
        ClipboardImageData::Png(data) => (ClipboardImageFormat::Png, data),
        ClipboardImageData::Bmp(data) => (ClipboardImageFormat::Bmp, data),
    };
    let (width, height) = dimensions(format, &data)?;
    Some(ClipboardImage {
        format,
        width,
        height,
        data,
    })
}

/// The pixel size encoded in the header of `data`.
fn dimensions(format: ClipboardImageFormat, data: &[u8]) -> Option<(u32, u32)> {
    let size = match format {
        ClipboardImageFormat::Png => png_size(data)?,
        ClipboardImageFormat::Bmp => bmp_size(data)?,
    };
    (size.0 > 0 && size.1 > 0).then_some(size)
}

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// The IHDR chunk follows the signature and its length and type fields.
fn png_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 24 || data[..8] != PNG_SIGNATURE || &data[12..16] != b"IHDR" {
        return None;
    }
    let be =
        |at: usize| -> Option<u32> { Some(u32::from_be_bytes(data[at..at + 4].try_into().ok()?)) };
    Some((be(16)?, be(20)?))
}

/// Width and height of a BMP file's DIB header, negative heights being top-down.
fn bmp_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 26 || &data[..2] != b"BM" {
        return None;
    }
    let le16 = |at: usize| u16::from_le_bytes([data[at], data[at + 1]]);
    let le32 = |at: usize| u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    // A BITMAPCOREHEADER sizes with 16-bit fields; the other headers with 32-bit ones.
    match le32(14) {
        12 => Some((u32::from(le16(18)), u32::from(le16(20)))),
        40.. => {
            let width = le32(18) as i32;
            let height = le32(22) as i32;
            Some((width.unsigned_abs(), height.unsigned_abs()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_dimensions_are_read_from_the_header() {
        let mut data = PNG_SIGNATURE.to_vec();
        data.extend_from_slice(&13_u32.to_be_bytes());
        data.extend_from_slice(b"IHDR");
        data.extend_from_slice(&640_u32.to_be_bytes());
        data.extend_from_slice(&480_u32.to_be_bytes());
        assert_eq!(png_size(&data), Some((640, 480)));
        assert_eq!(png_size(&data[..20]), None);
        assert_eq!(png_size(b"not a png at all, but long"), None);
    }

    #[test]
    fn bmp_dimensions_are_read_from_the_info_header() {
        let mut data = vec![0_u8; 54];
        data[..2].copy_from_slice(b"BM");
        data[14..18].copy_from_slice(&40_u32.to_le_bytes());
        data[18..22].copy_from_slice(&320_i32.to_le_bytes());
        // A negative height marks a top-down bitmap.
        data[22..26].copy_from_slice(&(-200_i32).to_le_bytes());
        assert_eq!(bmp_size(&data), Some((320, 200)));
        assert_eq!(bmp_size(b"BM short"), None);
    }
}
