//! System glyph outlines: CoreText supplies them for fonts whose outlines cannot be read here,
//! such as `PingFang` since macOS 15, whose glyphs are only in the undocumented `hvgl` table. The
//! character map and metrics are still read here.

use zeno::{Point, Verb};

#[cfg(target_vendor = "apple")]
pub(crate) use apple::SystemOutlines;

/// A glyph outline: points and verbs apart.
#[derive(Debug, Default, Clone)]
pub(crate) struct GlyphPath {
    pub points: Vec<Point>,
    pub verbs: Vec<Verb>,
}

impl GlyphPath {
    /// Returns the path data in the form zeno takes.
    pub(crate) fn data(&self) -> (&[Point], &[Verb]) {
        (&self.points, &self.verbs)
    }
}

impl skrifa::PathSink for GlyphPath {
    fn move_to(&mut self, x: f32, y: f32) {
        self.points.push(Point::new(x, y));
        self.verbs.push(Verb::MoveTo);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.points.push(Point::new(x, y));
        self.verbs.push(Verb::LineTo);
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.points.extend([Point::new(cx, cy), Point::new(x, y)]);
        self.verbs.push(Verb::QuadTo);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.points
            .extend([Point::new(cx0, cy0), Point::new(cx1, cy1), Point::new(x, y)]);
        self.verbs.push(Verb::CurveTo);
    }

    fn close(&mut self) {
        self.verbs.push(Verb::Close);
    }
}

/// A filled glyph: 8-bit coverage, rows top to bottom. Never built off Apple platforms.
#[derive(Debug)]
#[cfg_attr(not(target_vendor = "apple"), allow(dead_code))]
pub(crate) struct Coverage {
    /// The horizontal offset of the bitmap's left edge from the pen position, in physical pixels
    /// (positive to the right).
    pub left: i32,
    /// The height of the bitmap's top edge above the baseline, in physical pixels (positive
    /// upwards).
    pub top: i32,
    /// The bitmap width in physical pixels.
    pub width: usize,
    /// The bitmap height in physical pixels.
    pub height: usize,
    /// Coverage, `width × height` bytes.
    pub data: Vec<u8>,
}

/// Uninhabited: `hvgl`-only fonts are unusable on this platform.
#[cfg(not(target_vendor = "apple"))]
pub(crate) enum SystemOutlines {}

#[cfg(not(target_vendor = "apple"))]
impl SystemOutlines {
    pub(crate) fn new(
        _path: &std::path::Path,
        _postscript: &str,
        _font: &skrifa::Font,
    ) -> Option<SystemOutlines> {
        None
    }

    pub(crate) fn ink_x(&self, _glyph: u16) -> Option<(f32, f32)> {
        match *self {}
    }

    pub(crate) fn outline(&self, _glyph: u16, _em: f32, _path: &mut GlyphPath) {
        match *self {}
    }

    pub(crate) fn fill(
        &self,
        _glyph: u16,
        _size: f32,
        _dx: f32,
        _shape: (f32, f32),
        _bold: f32,
    ) -> Option<Coverage> {
        match *self {}
    }
}

/// CoreText wrappers. Fonts are immutable and only queried; `// SAFETY:` comments give premises.
#[cfg(target_vendor = "apple")]
// `unsafe` is confined to this module's CoreText and CoreGraphics calls.
#[allow(unsafe_code)]
mod apple {
    use std::ffi::c_void;
    use std::path::Path;

    use cidre::{arc, cf, cg, ct};
    use skrifa::Font;
    use zeno::{Point, Verb};

    use super::{Coverage, GlyphPath};

    /// Font size at which CoreText outlines are taken as 1 em; near common units per em, to keep
    /// precision.
    const SIZE: f64 = 1000.0;

    /// Characters from different ranges for checking glyph IDs.
    const PROBES: [char; 4] = ['a', '0', '中', '。'];

    /// `kCGPathFillStroke`.
    const FILL_STROKE: i32 = 3;

    // SAFETY: matches CoreGraphics' declarations, and CoreText's constant string, valid for the
    // whole process.
    unsafe extern "C" {
        static kCTFontURLAttribute: &'static cf::String;
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: Option<&cg::ColorSpace>,
            bitmap_info: u32,
        ) -> Option<arc::R<cg::Context>>;
        fn CGContextAddPath(context: &mut cg::Context, path: &cg::Path);
        fn CGContextFillPath(context: &mut cg::Context);
        fn CGContextDrawPath(context: &mut cg::Context, mode: i32);
        fn CGContextFlush(context: &mut cg::Context);
    }

    /// A font whose outlines CoreText provides.
    pub(crate) struct SystemOutlines {
        /// At size [`SIZE`].
        font: arc::R<ct::Font>,
    }

    // SAFETY: CoreText fonts are immutable and documented as usable from multiple threads; this
    // type only queries the one it holds.
    unsafe impl Send for SystemOutlines {}
    // SAFETY: CoreText fonts are immutable; through `&self` threads only run read-only queries.
    unsafe impl Sync for SystemOutlines {}

    impl SystemOutlines {
        /// Provides outlines for `font`, opened here from `path`, with PostScript name
        /// `postscript`.
        ///
        /// Returns `None` on failure or if the system's glyph IDs differ from the font's. Creating
        /// from the file avoids another installed copy of the same name.
        pub(crate) fn new(path: &Path, postscript: &str, font: &Font) -> Option<SystemOutlines> {
            let descriptor = descriptor_in(path, postscript)?;
            // No matrix means identity.
            let system = ct::Font::with_font_desc(&descriptor, SIZE, None);

            let same = PROBES.iter().all(|&c| {
                let mut units = [0u16; 2];
                let units = c.encode_utf16(&mut units);
                let mut glyphs = [cg::Glyph::new(0); 2];
                let mapped = system.glyphs_for_characters(units, &mut glyphs).is_ok();
                let theirs = if mapped { glyphs[0].0.0 } else { 0 };
                theirs == crate::text::font::glyph(font, c)
            });
            same.then_some(SystemOutlines { font: system })
        }

        /// Appends the outline of `glyph` to `path`, scaled to 1 em = `em`, y up as in the font.
        /// Glyphs without an outline, such as a space, append nothing.
        pub(crate) fn outline(&self, glyph: u16, em: f32, path: &mut GlyphPath) {
            // No matrix means no transform. A glyph without an outline yields `None`.
            let Some(outline) = self.font.path_for_glyph(cg::Glyph::new(glyph), None) else {
                return;
            };
            let mut sink = Sink {
                path,
                scale: em / SIZE as f32,
            };
            // `CGPathApply` calls `element` synchronously without keeping the pointer to `sink`.
            outline.apply(&mut sink, element);
        }

        /// Returns the outline's horizontal extent in em from the pen; `None` without an outline.
        pub(crate) fn ink_x(&self, glyph: u16) -> Option<(f32, f32)> {
            let identity = cg::AffineTransform {
                a: 1.0,
                b: 0.0,
                c: 0.0,
                d: 1.0,
                tx: 0.0,
                ty: 0.0,
            };
            let outline = self.font.path_for_glyph(cg::Glyph::new(glyph), Some(&identity))?;
            if outline.is_empty() {
                return None;
            }
            let bounds = outline.path_bounding_box();
            let left = bounds.origin.x / SIZE;
            let right = (bounds.origin.x + bounds.size.width) / SIZE;
            Some((left as f32, right as f32))
        }

        /// Fills `glyph` into a coverage bitmap; `None` without an outline.
        ///
        /// `size` is in physical pixels, `dx` the subpixel shift, `slant` the tangent of the shear
        /// angle, `squeeze` the factor on the width and `bold` the stroke width in pixels.
        pub(crate) fn fill(
            &self,
            glyph: u16,
            size: f32,
            dx: f32,
            (slant, squeeze): (f32, f32),
            bold: f32,
        ) -> Option<Coverage> {
            let scale = f64::from(size) / SIZE;
            // CoreGraphics y points up, so positive slant leans right.
            let transform = cg::AffineTransform {
                a: scale * f64::from(squeeze),
                b: 0.0,
                c: scale * f64::from(slant),
                d: scale,
                tx: f64::from(dx),
                ty: 0.0,
            };
            let outline = self.font.path_for_glyph(cg::Glyph::new(glyph), Some(&transform))?;
            if outline.is_empty() {
                return None;
            }
            let bounds = outline.path_bounding_box();
            // A stroke extends half its width on each side.
            let grow = f64::from(bold) / 2.0;
            let (left, bottom) = (
                (bounds.origin.x - grow).floor(),
                (bounds.origin.y - grow).floor(),
            );
            let right = (bounds.origin.x + bounds.size.width + grow).ceil();
            let top = (bounds.origin.y + bounds.size.height + grow).ceil();
            let (width, height) = ((right - left) as usize, (top - bottom) as usize);
            if width == 0 || height == 0 {
                return None;
            }

            let mut data = vec![0u8; width * height];
            // SAFETY: `data` holds `width × height` bytes, `width` per row, matching the sizes;
            // alpha-only bitmaps take no color space. `data` outlives `context` and does not move.
            let mut context = unsafe {
                CGBitmapContextCreate(
                    data.as_mut_ptr().cast(),
                    width,
                    height,
                    8,
                    width,
                    None,
                    cg::ImageAlphaInfo::Only as u32,
                )
            }?;
            // The origin is bottom left but memory starts at the top row, as in `Coverage`.
            context.translate(-left, -bottom);
            // SAFETY: `context` and `outline` are valid for the call.
            unsafe { CGContextAddPath(&mut context, &outline) };
            if bold > 0.0 {
                context.set_line_width(f64::from(bold));
                context.set_line_join(cg::LineJoin::Round);
                // SAFETY: `context` is valid and holds the path added above.
                unsafe { CGContextDrawPath(&mut context, FILL_STROKE) };
            } else {
                // SAFETY: `context` is valid and holds the path added above.
                unsafe { CGContextFillPath(&mut context) };
            }
            // SAFETY: `context` is valid, and `data`, which it draws into, is still alive.
            unsafe { CGContextFlush(&mut context) };
            drop(context);

            Some(Coverage {
                left: left as i32,
                top: top as i32,
                width,
                height,
                data,
            })
        }
    }

    /// Returns a descriptor for `postscript` in the file `path`, giving both URL and name.
    ///
    /// A missing name yields another font, which the caller's glyph ID check rejects.
    fn descriptor_in(path: &Path, postscript: &str) -> Option<arc::R<ct::FontDesc>> {
        let url = cf::Url::with_file_path(path)?;
        let name = cf::String::from_str(postscript);
        // SAFETY: a CoreText constant string valid for the process lifetime.
        let keys: [&cf::String; 2] = [unsafe { kCTFontURLAttribute }, ct::FontDescAttr::name()];
        let values: [&cf::Type; 2] = [&url, &name];
        // The keys are descriptor attribute names, the values have the required types (file URL,
        // string).
        let attributes = cf::DictionaryOf::with_keys_values(&keys, &values);
        Some(ct::FontDesc::with_attributes(&attributes))
    }

    /// Receives path elements as zeno points and verbs.
    struct Sink<'a> {
        path: &'a mut GlyphPath,
        /// From CoreText units to output units.
        scale: f32,
    }

    /// Appends one path element to the [`Sink`] at `info`; the `CGPathApply` callback.
    extern "C" fn element(info: *mut Sink<'_>, element: *mut cg::PathElement) {
        // SAFETY: `info` is the pointer passed to `CGPathApply`, to a `Sink` alive until it
        // returns and borrowed nowhere else; `CGPathApply` guarantees `element` is valid during
        // the callback.
        let (sink, element) = unsafe { (&mut *info, &*element) };
        let scale = sink.scale;
        let verb = match element.type_ {
            cg::PathElementType::MoveToPoint => Verb::MoveTo,
            cg::PathElementType::AddLineToPoint => Verb::LineTo,
            cg::PathElementType::AddQuadCurveToPoint => Verb::QuadTo,
            cg::PathElementType::AddCurveToPoint => Verb::CurveTo,
            cg::PathElementType::CloseSubpath => Verb::Close,
        };
        sink.path.verbs.push(verb);
        // As many points as the element's type has.
        let points = element.points().iter();
        sink.path
            .points
            .extend(points.map(|p| Point::new(p.x as f32 * scale, p.y as f32 * scale)));
    }

    // Only used by macOS tests.
    #[cfg(all(test, target_os = "macos"))]
    mod tests;
}
