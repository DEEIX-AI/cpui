//! Images on the clipboard, read as PNG whatever form the system keeps them in.

/// Largest image read, decoded: 256 MB, as for [`Bitmap`](crate::Bitmap).
#[cfg(any(windows, test))]
const MAX_BYTES: u64 = 256 * 1024 * 1024;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// An image on the clipboard, such as a screenshot or an image copied in a browser, as PNG. Read
/// it with [`Ui::clipboard_image`](crate::Ui::clipboard_image).
///
/// Upload [`png`](Self::png) as it is, or decode it to show it with
/// [`Bitmap::from_png`](crate::Bitmap), which needs the `png` feature.
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// if ui.button("Paste image").clicked()
///     && let Some(image) = ui.clipboard_image()
///     && image.png().len() <= 8 << 20
/// {
///     // Upload the PNG, up to 8 MB.
/// #   let _ = image;
/// }
/// # });
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardImage {
    width: u32,
    height: u32,
    png: Vec<u8>,
}

impl ClipboardImage {
    /// Width and height in pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if let Some(image) = ui.clipboard_image() {
    ///     let (width, height) = image.size();
    /// #   let _ = (width, height);
    /// }
    /// # });
    /// ```
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The PNG file.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if let Some(image) = ui.clipboard_image() {
    ///     assert!(image.png().starts_with(b"\x89PNG"));
    /// }
    /// # });
    /// ```
    pub fn png(&self) -> &[u8] {
        &self.png
    }

    /// The PNG file, without copying it.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if let Some(image) = ui.clipboard_image() {
    ///     let file: Vec<u8> = image.into_png();
    /// #   let _ = file;
    /// }
    /// # });
    /// ```
    pub fn into_png(self) -> Vec<u8> {
        self.png
    }

    /// A PNG file of a nonempty image; `None` if it is not one or is cut short. Bytes after its
    /// end, which clipboards may pad it with, are dropped.
    #[cfg_attr(any(target_os = "android", target_arch = "wasm32"), allow(dead_code))]
    pub(crate) fn from_png(mut png: Vec<u8>) -> Option<ClipboardImage> {
        let be = |png: &[u8], at: usize| -> Option<usize> {
            let bytes = png.get(at..at.checked_add(4)?)?;
            Some(u32::from_be_bytes(bytes.try_into().ok()?) as usize)
        };
        if png.get(..8)? != PNG_SIGNATURE || png.get(12..16)? != b"IHDR" {
            return None;
        }
        let (width, height) = (be(&png, 16)? as u32, be(&png, 20)? as u32);
        // Chunks: length, type, data and checksum, up to the end chunk.
        let mut at: usize = 8;
        loop {
            let end = at.checked_add(12)?.checked_add(be(&png, at)?)?;
            if end > png.len() {
                return None;
            }
            if &png[at + 4..at + 8] == b"IEND" {
                png.truncate(end);
                break;
            }
            at = end;
        }
        (width > 0 && height > 0).then_some(ClipboardImage { width, height, png })
    }

    /// Encodes `width` × `height` non-premultiplied RGBA pixels, without alpha when all are
    /// opaque.
    #[cfg(any(windows, test))]
    pub(crate) fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Option<ClipboardImage> {
        let opaque = rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
        let (color, pixels) = match opaque {
            true => {
                let rgb = rgba.as_chunks::<4>().0.iter().flat_map(|&[r, g, b, _]| [r, g, b]);
                (png::ColorType::Rgb, rgb.collect())
            }
            false => (png::ColorType::Rgba, rgba),
        };
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(color);
        encoder.set_depth(png::BitDepth::Eight);
        // Read on a paste: speed over a slightly smaller file.
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&pixels).ok()?;
        writer.finish().ok()?;
        Some(ClipboardImage { width, height, png })
    }
}

/// Uncompressed, with the default masks for 16 and 32 bits.
#[cfg(any(windows, test))]
const BI_RGB: u32 = 0;
/// Uncompressed, with color masks.
#[cfg(any(windows, test))]
const BI_BITFIELDS: u32 = 3;
/// Uncompressed, with color and alpha masks.
#[cfg(any(windows, test))]
const BI_ALPHABITFIELDS: u32 = 6;

/// Decodes a device-independent bitmap, the form Windows keeps images in: a header, color masks
/// or a palette, then rows, bottom row first unless the height is negative, each padded to 4
/// bytes. Returns the size and non-premultiplied RGBA rows, top row first; `None` for a
/// compressed or malformed bitmap or one over 256 MB decoded.
#[cfg(any(windows, test))]
pub(crate) fn dib_rgba(dib: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let u16_at = |at: usize| Some(u16::from_le_bytes(dib.get(at..at + 2)?.try_into().ok()?));
    let u32_at = |at: usize| Some(u32::from_le_bytes(dib.get(at..at + 4)?.try_into().ok()?));
    let header = u32_at(0)? as usize;
    // The first header has 16-bit sizes; the later ones extend the 40-byte one.
    let (width, height, bits, compression, used) = match header {
        12 => (
            i32::from(u16_at(4)?),
            i32::from(u16_at(6)?),
            u16_at(10)?,
            BI_RGB,
            0,
        ),
        40.. => {
            let (width, height) = (u32_at(4)? as i32, u32_at(8)? as i32);
            (width, height, u16_at(14)?, u32_at(16)?, u32_at(32)?)
        }
        _ => return None,
    };
    let top_down = height < 0;
    let (width, height) = (u32::try_from(width).ok()?, height.unsigned_abs());
    if width == 0 || height == 0 || u64::from(width) * u64::from(height) * 4 > MAX_BYTES {
        return None;
    }
    // Red, green, blue and alpha masks: from byte 40, in the header from its second version on,
    // else right after it.
    let mut masks_after = 0;
    let masks = match (compression, bits) {
        (BI_RGB, 32) => [0xff_0000, 0xff00, 0xff, 0xff00_0000],
        (BI_RGB, 16) => [0x7c00, 0x3e0, 0x1f, 0],
        (BI_RGB, 1 | 4 | 8 | 24) => [0; 4],
        (BI_BITFIELDS | BI_ALPHABITFIELDS, 16 | 32) => {
            let with_alpha = header >= 56 || compression == BI_ALPHABITFIELDS;
            let alpha = if with_alpha { u32_at(52)? } else { 0 };
            let masks = [u32_at(40)?, u32_at(44)?, u32_at(48)?, alpha];
            let repeated = || (0..3).all(|i| u32_at(header + 4 * i) == Some(masks[i]));
            if header == 40 {
                masks_after = if with_alpha { 16 } else { 12 };
            } else if repeated() {
                // Windows, making a later header from another, repeats the masks after it.
                masks_after = 12;
            }
            masks
        }
        // Run-length, JPEG and PNG compression.
        _ => return None,
    };
    let colors = match bits {
        1 | 4 | 8 if used == 0 || used > 1 << bits => 1 << bits,
        1 | 4 | 8 => used as usize,
        _ => 0,
    };
    let entry = if header == 12 { 3 } else { 4 };
    let palette_at = header + masks_after;
    let palette = dib.get(palette_at..palette_at + colors * entry)?;
    let stride = (width as usize * usize::from(bits)).div_ceil(32) * 4;
    let pixels_at = palette_at + palette.len();
    let pixels =
        dib.get(pixels_at..pixels_at.checked_add(stride.checked_mul(height as usize)?)?)?;
    let channel = |value: u32, mask: u32| {
        let max = u64::from(mask >> mask.trailing_zeros());
        let value = u64::from((value & mask) >> mask.trailing_zeros());
        ((value * 255 + max / 2) / max) as u8
    };
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height as usize {
        let row = if top_down { y } else { height as usize - 1 - y };
        let row = &pixels[row * stride..][..stride];
        for x in 0..width as usize {
            let pixel = match bits {
                16 | 32 => {
                    let value = match bits {
                        16 => u32::from(u16::from_le_bytes([row[x * 2], row[x * 2 + 1]])),
                        _ => u32::from_le_bytes(row[x * 4..x * 4 + 4].try_into().ok()?),
                    };
                    let [r, g, b, a] = masks.map(|mask| (mask != 0).then(|| channel(value, mask)));
                    let color = |c: Option<u8>| c.unwrap_or(0);
                    // Without an alpha mask, opaque.
                    [color(r), color(g), color(b), a.unwrap_or(255)]
                }
                24 => [row[x * 3 + 2], row[x * 3 + 1], row[x * 3], 255],
                _ => {
                    let bit = x * usize::from(bits);
                    let index = (row[bit / 8] >> (8 - usize::from(bits) - bit % 8)) as usize
                        & ((1 << bits) - 1);
                    let color = palette.get(index * entry..index * entry + 3)?;
                    [color[2], color[1], color[0], 255]
                }
            };
            rgba.extend_from_slice(&pixel);
        }
    }
    // The fourth byte of a 32-bit bitmap without an alpha mask is often left zero: opaque.
    if bits == 32 && rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
    }
    Some((width, height, rgba))
}

#[cfg(test)]
mod tests;
