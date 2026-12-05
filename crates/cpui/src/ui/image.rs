use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{Element, Kind, Response, Ui, Widget};
use crate::element::Content;
use crate::style::{Sizing, Style};

/// A bitmap of non-premultiplied RGBA pixels in rows. Clones share the data.
///
/// Each bitmap made counts as a new image and is drawn again, so keep one across frames and make
/// another only when its pixels change. Drawn smaller, a bitmap is averaged once at each size and
/// kept while it is shown.
///
/// `Bitmap::from_png`, `Bitmap::from_jpeg` and `Bitmap::from_webp` need the `png`, `jpeg` and
/// `webp` features. Decode other formats yourself and use [`Bitmap::from_rgba`].
///
/// # Examples
///
/// ```
/// use cpui::Bitmap;
///
/// let red = [255_u8, 0, 0, 255].repeat(4);
/// let bitmap = Bitmap::from_rgba(2, 2, red).unwrap();
/// assert_eq!(bitmap.size(), (2, 2));
/// assert!(Bitmap::from_rgba(2, 2, vec![0_u8; 3]).is_none());
/// ```
#[derive(Clone)]
pub struct Bitmap {
    width: u32,
    height: u32,
    rgba: Arc<[u8]>,
    key: u64,
}

impl PartialEq for Bitmap {
    fn eq(&self, other: &Self) -> bool {
        self.size() == other.size() && self.rgba == other.rgba
    }
}

impl Bitmap {
    /// Creates a `width` × `height` bitmap. Returns `None` unless `rgba` is `width × height × 4`
    /// bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::Bitmap;
    ///
    /// // A 2 × 1 bitmap: a red and a green pixel.
    /// let rgba = vec![255, 0, 0, 255, 0, 255, 0, 255];
    /// let bitmap = Bitmap::from_rgba(2, 1, rgba).unwrap();
    /// assert_eq!(bitmap.size(), (2, 1));
    /// ```
    pub fn from_rgba(width: u32, height: u32, rgba: impl Into<Arc<[u8]>>) -> Option<Bitmap> {
        let rgba = rgba.into();
        let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        static NEXT: AtomicU64 = AtomicU64::new(0);
        (rgba.len() == len).then(|| Bitmap {
            width,
            height,
            rgba,
            key: NEXT.fetch_add(1, Ordering::Relaxed),
        })
    }

    /// Decodes a PNG of any color type and bit depth to 8-bit RGBA. Needs the `png` feature.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid PNG or a decoded image over 256 MB.
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(feature = "png")]
    /// # {
    /// use cpui::Bitmap;
    ///
    /// // A 1 × 1 opaque red PNG.
    /// const RED: &[u8] = &[
    ///     0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
    ///     0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
    ///     0x00, 0x90, 0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78,
    ///     0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0xc9, 0xfe, 0x92,
    ///     0xef, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    /// ];
    /// let bitmap = Bitmap::from_png(RED).unwrap();
    /// assert_eq!(bitmap.size(), (1, 1));
    /// assert!(Bitmap::from_png(b"not a png").is_err());
    /// # }
    /// ```
    #[cfg(feature = "png")]
    pub fn from_png(bytes: &[u8]) -> Result<Bitmap, ImageError> {
        let (width, height, rgba) = png_rgba(bytes).map_err(ImageError)?;
        Bitmap::from_rgba(width, height, rgba)
            .ok_or_else(|| ImageError("the decoded data does not match the image size".into()))
    }

    /// Decodes a baseline or progressive JPEG to 8-bit RGBA. Needs the `jpeg` feature.
    ///
    /// The metadata orientation is not applied.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid JPEG or a decoded image over 256 MB.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # #[cfg(feature = "jpeg")]
    /// # {
    /// use cpui::Bitmap;
    ///
    /// let bytes = std::fs::read("photo.jpg").unwrap();
    /// match Bitmap::from_jpeg(&bytes) {
    ///     Ok(photo) => println!("{:?}", photo.size()),
    ///     Err(error) => eprintln!("photo.jpg: {error}"),
    /// }
    /// # }
    /// ```
    #[cfg(feature = "jpeg")]
    pub fn from_jpeg(bytes: &[u8]) -> Result<Bitmap, ImageError> {
        use zune_jpeg::JpegDecoder;
        use zune_jpeg::zune_core::bytestream::ZCursor;
        use zune_jpeg::zune_core::colorspace::ColorSpace;
        use zune_jpeg::zune_core::options::DecoderOptions;

        let error = |e: zune_jpeg::errors::DecodeErrors| ImageError(e.to_string());
        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
        decoder.decode_headers().map_err(error)?;
        let info = decoder.info().ok_or_else(|| ImageError("the image has no header".into()))?;
        let (width, height) = (u32::from(info.width), u32::from(info.height));
        if u64::from(width) * u64::from(height) * 4 > 256 * 1024 * 1024 {
            return Err(ImageError("the image is too large".into()));
        }
        let rgba = decoder.decode().map_err(error)?;
        Bitmap::from_rgba(width, height, rgba)
            .ok_or_else(|| ImageError("the decoded data does not match the image size".into()))
    }

    /// Decodes a lossy, lossless or animated (first frame) WebP to 8-bit RGBA. Needs the `webp`
    /// feature.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid WebP or a decoded image over 256 MB.
    ///
    /// # Examples
    ///
    /// ```
    /// # #[cfg(feature = "webp")]
    /// # {
    /// use cpui::Bitmap;
    ///
    /// // A 1 × 1 lossless opaque red WebP.
    /// const RED: &[u8] = &[
    ///     0x52, 0x49, 0x46, 0x46, 0x1c, 0x00, 0x00, 0x00, 0x57, 0x45, 0x42, 0x50, 0x56, 0x50,
    ///     0x38, 0x4c, 0x0f, 0x00, 0x00, 0x00, 0x2f, 0x00, 0x00, 0x00, 0x00, 0x07, 0x10, 0xfd,
    ///     0x8f, 0xfe, 0x07, 0x22, 0xa2, 0xff, 0x01, 0x00,
    /// ];
    /// let bitmap = Bitmap::from_webp(RED).unwrap();
    /// assert_eq!(bitmap.size(), (1, 1));
    /// assert!(Bitmap::from_webp(b"not a webp").is_err());
    /// # }
    /// ```
    #[cfg(feature = "webp")]
    pub fn from_webp(bytes: &[u8]) -> Result<Bitmap, ImageError> {
        use image_webp::WebPDecoder;

        const MAX_BYTES: u64 = 256 * 1024 * 1024;
        let error = |e: image_webp::DecodingError| ImageError(e.to_string());
        let mut decoder = WebPDecoder::new(std::io::Cursor::new(bytes)).map_err(error)?;
        decoder.set_memory_limit(MAX_BYTES as usize);
        let (width, height) = decoder.dimensions();
        if u64::from(width) * u64::from(height) * 4 > MAX_BYTES {
            return Err(ImageError("the image is too large".into()));
        }
        let size = decoder
            .output_buffer_size()
            .ok_or_else(|| ImageError("the image is too large".into()))?;
        let mut buffer = vec![0; size];
        decoder.read_image(&mut buffer).map_err(error)?;
        let rgba = match decoder.has_alpha() {
            true => buffer,
            false => (buffer.as_chunks::<3>().0.iter())
                .flat_map(|&[r, g, b]| [r, g, b, 255])
                .collect(),
        };
        Bitmap::from_rgba(width, height, rgba)
            .ok_or_else(|| ImageError("the decoded data does not match the image size".into()))
    }

    /// The width and height in pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Bitmap;
    /// # let photo = Bitmap::from_rgba(4, 2, vec![128_u8; 32]).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// let (w, h) = photo.size();
    /// // Scale to a width of 200, keeping the aspect ratio.
    /// ui.image(&photo).size(200, 200.0 * h as f32 / w as f32);
    /// # });
    /// ```
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub(crate) fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Tells images apart: shared by clones, and new for each bitmap made, even from reused pixels.
    pub(crate) fn key(&self) -> u64 {
        self.key
    }

    /// The `width` × `height` pixels at `(x, y)` scaled to `size`. Each pixel is the average of
    /// the source area it covers, partly covered pixels weighing as much as they are covered,
    /// and colors weighing by alpha so that clear pixels do not darken edges. Along an axis that
    /// grows, each pixel takes the nearest source pixel, as an image drawn larger does.
    pub(crate) fn scaled(
        &self,
        (x, y, width, height): (u32, u32, u32, u32),
        size: (u32, u32),
    ) -> Bitmap {
        let columns = Spans::new(x, width, size.0);
        let rows = Spans::new(y, height, size.1);
        let pixels = self.rgba.as_chunks::<4>().0;
        // Premultiplied sums of a source row under each column, kept for the next target row,
        // which may start on the same source row; and of the rows of a target row.
        let (mut row, mut row_at) = (vec![[0.0_f32; 4]; size.0 as usize], None);
        let mut premultiplied = Vec::with_capacity(self.width as usize);
        let mut sum = vec![[0.0_f32; 4]; size.0 as usize];
        let mut out = Vec::with_capacity(size.0 as usize * size.1 as usize * 4);
        for target in 0..size.1 as usize {
            sum.fill([0.0; 4]);
            let (first, weights) = rows.of(target);
            for (source, &weight) in (first..).zip(weights) {
                if row_at != Some(source) {
                    let line = &pixels[source * self.width as usize..][..self.width as usize];
                    premultiplied.clear();
                    premultiplied.extend(line.iter().map(|&[r, g, b, a]| {
                        let a = f32::from(a);
                        [f32::from(r) * a, f32::from(g) * a, f32::from(b) * a, a]
                    }));
                    for (column, pixel) in row.iter_mut().enumerate() {
                        let (first, weights) = columns.of(column);
                        let mut total = [0.0; 4];
                        for (p, weight) in premultiplied[first..].iter().zip(weights) {
                            for (total, channel) in total.iter_mut().zip(p) {
                                *total += channel * weight;
                            }
                        }
                        *pixel = total;
                    }
                    row_at = Some(source);
                }
                for (total, pixel) in sum.iter_mut().zip(&row) {
                    for (total, channel) in total.iter_mut().zip(pixel) {
                        *total += channel * weight;
                    }
                }
            }
            for &[r, g, b, a] in &sum {
                let color = |c: f32| if a > 0.0 { (c / a).round() as u8 } else { 0 };
                out.extend([color(r), color(g), color(b), a.round() as u8]);
            }
        }
        Bitmap::from_rgba(size.0, size.1, out).expect("the size matches the pixels")
    }
}

/// Which source pixels along one axis make up each target pixel, and how much each weighs.
struct Spans {
    /// Per target pixel: its first source pixel and the range of its weights.
    spans: Vec<(usize, std::ops::Range<usize>)>,
    weights: Vec<f32>,
}

impl Spans {
    /// `source` pixels from `from` onto `target` pixels.
    fn new(from: u32, source: u32, target: u32) -> Spans {
        let mut spans = Vec::with_capacity(target as usize);
        let mut weights = Vec::new();
        let step = f64::from(source) / f64::from(target);
        for at in 0..target {
            let start = weights.len();
            if step <= 1.0 {
                // The nearest source pixel, as an image drawn larger takes it.
                let source_at = u64::from(at) * u64::from(source) / u64::from(target);
                spans.push((from as usize + source_at as usize, start..start + 1));
                weights.push(1.0);
                continue;
            }
            let (left, right) = (f64::from(at) * step, f64::from(at + 1) * step);
            let first = left.floor() as u32;
            let last = (right.ceil() as u32).min(source);
            for pixel in first..last {
                let covered = right.min(f64::from(pixel + 1)) - left.max(f64::from(pixel));
                weights.push((covered / step) as f32);
            }
            spans.push(((from + first) as usize, start..weights.len()));
        }
        Spans { spans, weights }
    }

    /// The first source pixel of target pixel `at`, and the weights of it and those after it.
    fn of(&self, at: usize) -> (usize, &[f32]) {
        let (first, ref range) = self.spans[at];
        (first, &self.weights[range.clone()])
    }
}

/// Decodes a PNG of any color type and depth to its size and 8-bit RGBA, up to 256 MB decoded.
#[cfg(any(feature = "png", windows))]
pub(crate) fn png_rgba(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    use png::{ColorType, Transformations};

    let error = |e: png::DecodingError| e.to_string();
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(Transformations::normalize_to_color8());
    decoder.set_limits(png::Limits {
        bytes: 256 * 1024 * 1024,
    });
    let mut reader = decoder.read_info().map_err(error)?;
    let size = reader.output_buffer_size().ok_or_else(|| "the image is too large".to_owned())?;
    let mut buffer = vec![0; size];
    let info = reader.next_frame(&mut buffer).map_err(error)?;
    buffer.truncate(info.buffer_size());
    let rgba: Vec<u8> = match info.color_type {
        ColorType::Rgba => buffer,
        ColorType::Rgb => (buffer.as_chunks::<3>().0.iter())
            .flat_map(|&[r, g, b]| [r, g, b, 255])
            .collect(),
        ColorType::GrayscaleAlpha => {
            (buffer.as_chunks::<2>().0.iter()).flat_map(|&[g, a]| [g, g, g, a]).collect()
        }
        ColorType::Grayscale => buffer.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        ColorType::Indexed => {
            return Err("unexpanded palette image".into());
        }
    };
    Ok((info.width, info.height, rgba))
}

/// An error from `Bitmap::from_png`, `Bitmap::from_jpeg` or `Bitmap::from_webp`.
///
/// # Examples
///
/// ```
/// # #[cfg(feature = "png")]
/// # {
/// use cpui::Bitmap;
///
/// if let Err(error) = Bitmap::from_png(b"not a png") {
///     eprintln!("cannot show the image: {error}");
/// }
/// # }
/// ```
#[cfg(any(feature = "png", feature = "jpeg", feature = "webp"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageError(String);

#[cfg(any(feature = "png", feature = "jpeg", feature = "webp"))]
impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "cannot decode the image: {}", self.0)
    }
}

#[cfg(any(feature = "png", feature = "jpeg", feature = "webp"))]
impl std::error::Error for ImageError {}

impl fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Bitmap({}×{})", self.width, self.height)
    }
}

/// An image made by [`Ui::image`], set up through [`Element`].
///
/// # Examples
///
/// ```
/// # use cpui::Bitmap;
/// # let pixels = vec![0x80_u8; 16 * 16 * 4];
/// # let photo = Bitmap::from_rgba(16, 16, pixels).unwrap();
/// # cpui::doctest::show(move |ui| {
/// ui.image(&photo).size(64, 64).tooltip("Profile photo");
/// # });
/// ```
#[derive(Debug, Clone)]
pub struct Image {
    bitmap: Bitmap,
    width: Sizing,
    height: Sizing,
    alt: Range<u32>,
}

impl<'a> Ui<'a> {
    /// Shows `bitmap`, one logical pixel per pixel unless sized.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Bitmap;
    /// # let pixels = vec![0x80_u8; 32 * 32 * 4];
    /// # let icon = Bitmap::from_rgba(32, 32, pixels).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// ui.image(&icon);
    /// # });
    /// ```
    pub fn image(&mut self, bitmap: &Bitmap) -> Element<'_, 'a, Image> {
        let image = Image {
            bitmap: bitmap.clone(),
            width: Sizing::Fit,
            height: Sizing::Fit,
            alt: 0..0,
        };
        Element::new(self, image)
    }
}

impl Element<'_, '_, Image> {
    /// The accessible name. Without it the image is decorative and not announced.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Bitmap;
    /// # let pixels = vec![0x80_u8; 16 * 16 * 4];
    /// # let photo = Bitmap::from_rgba(16, 16, pixels).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// ui.image(&photo).alt("Profile photo of Ada");
    /// # });
    /// ```
    pub fn alt(mut self, text: impl fmt::Display) -> Self {
        let range = self.ui.push_text(text);
        self.spec().alt = range;
        self
    }

    /// The width and height; a plain length is a fixed size.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Bitmap;
    /// # let pixels = vec![0x80_u8; 16 * 16 * 4];
    /// # let photo = Bitmap::from_rgba(16, 16, pixels).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// ui.image(&photo).size(48, 48);
    /// # });
    /// ```
    pub fn size(self, width: impl Into<Sizing>, height: impl Into<Sizing>) -> Self {
        let (width, height) = (width.into(), height.into());
        self.with(|i| (i.width, i.height) = (width, height))
    }

    /// The width; a plain length is a fixed width.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::{Bitmap, Sizing};
    /// # let pixels = vec![0x80_u8; 16 * 16 * 4];
    /// # let banner = Bitmap::from_rgba(16, 16, pixels).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// ui.image(&banner).w(Sizing::FILL).h(80);
    /// # });
    /// ```
    pub fn w(self, width: impl Into<Sizing>) -> Self {
        let width = width.into();
        self.with(|i| i.width = width)
    }

    /// The height; a plain length is a fixed height.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Bitmap;
    /// # let pixels = vec![0x80_u8; 16 * 16 * 4];
    /// # let photo = Bitmap::from_rgba(16, 16, pixels).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// ui.image(&photo).h(24);
    /// # });
    /// ```
    pub fn h(self, height: impl Into<Sizing>) -> Self {
        let height = height.into();
        self.with(|i| i.height = height)
    }
}

impl Widget for Image {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let id = ui.next_id(Kind::Image);
        let response = ui.respond(id);
        let style = Style::default().w(self.width).h(self.height);
        let content = (self.bitmap.width as f32, self.bitmap.height as f32);
        let node = ui.leaf(style, content, Content::Image(self.bitmap));
        ui.decoration(id, node);
        if !self.alt.is_empty() {
            ui.describe(id, node, accesskit::Role::Image).label = self.alt;
        }
        response
    }
}
