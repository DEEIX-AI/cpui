//! Built-in SVG parser and CPU rasterizer.
//!
//! Parses SVG documents into an in-memory tree and rasterizes them directly through `zeno`,
//! [`Canvas`](crate::draw::canvas::Canvas), premultiplied gradient ramps and [`OutlineFonts`],
//! with no external XML or vector crates.

mod color;
mod path;
mod render;
mod transform;
mod xml;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fmt;

use crate::{Color, OutlineFonts, Rect};

use self::transform::{PreserveAspectRatio, parse_number_list, parse_preserve_aspect_ratio};
use self::xml::{CssRule, XmlElement, XmlNode, parse_stylesheet, parse_xml};

/// Maximum decoded RGBA image size in bytes (256 MB), matching PNG/JPEG/WebP limits.
pub(crate) const MAX_RGBA_BYTES: u64 = 256 * 1024 * 1024;

/// An error returned when parsing or rasterizing an [`Svg`].
///
/// # Examples
///
/// ```
/// use cpui_render::Svg;
///
/// let err = Svg::parse(b"not svg").unwrap_err();
/// assert!(!err.to_string().is_empty());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SvgError(String);

impl SvgError {
    pub(crate) fn new(message: impl Into<String>) -> SvgError {
        SvgError(message.into())
    }
}

impl fmt::Display for SvgError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SvgError {}

/// A parsed SVG document that can be rasterized at any pixel size and tint color.
///
/// Parse an SVG once and render it at the display's scale factor or with different
/// `currentColor` values (for example when switching between light and dark themes).
///
/// # Examples
///
/// ```
/// use cpui_render::{Color, Svg};
///
/// let doc = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
///     <circle cx="12" cy="12" r="10" fill="currentColor"/>
/// </svg>"#;
/// let svg = Svg::parse(doc)?;
/// assert_eq!(svg.size(), (24.0, 24.0));
/// let rgba = svg.render_tinted(48, 48, Color::hex(0x2563eb))?;
/// assert_eq!(rgba.len(), 48 * 48 * 4);
/// # Ok::<(), cpui_render::SvgError>(())
/// ```
#[derive(Debug, Clone)]
pub struct Svg {
    pub(crate) root: XmlElement,
    pub(crate) size: (f32, f32),
    pub(crate) view_box: Option<Rect>,
    pub(crate) aspect: PreserveAspectRatio,
    pub(crate) rules: Vec<CssRule>,
    pub(crate) ids: HashMap<String, XmlElement>,
    pub(crate) has_text: bool,
}

impl Svg {
    /// Parses an SVG document from UTF-8 bytes.
    ///
    /// # Errors
    ///
    /// Returns [`SvgError`] if `bytes` is not valid UTF-8, is malformed XML, does not have an
    /// `<svg>` root element, or exceeds nesting or element limits.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui_render::Svg;
    ///
    /// let svg = Svg::parse(br#"<svg width="32" height="16"></svg>"#)?;
    /// assert_eq!(svg.size(), (32.0, 16.0));
    /// # Ok::<(), cpui_render::SvgError>(())
    /// ```
    pub fn parse(bytes: &[u8]) -> Result<Svg, SvgError> {
        let text =
            std::str::from_utf8(bytes).map_err(|_| SvgError::new("SVG data is not valid UTF-8"))?;
        let root = parse_xml(text)?;
        if root.tag != "svg" {
            return Err(SvgError::new("root element is not <svg>"));
        }

        let view_box = root.attr("viewBox").and_then(parse_view_box);
        let aspect = root
            .attr("preserveAspectRatio")
            .map_or_else(PreserveAspectRatio::default, parse_preserve_aspect_ratio);
        let width_attr =
            root.attr("width").and_then(|v| parse_length_abs(v, view_box.map(|vb| vb.w)));
        let height_attr =
            root.attr("height").and_then(|v| parse_length_abs(v, view_box.map(|vb| vb.h)));

        let size = match (width_attr, height_attr, view_box) {
            (Some(w), Some(h), _) => (w, h),
            (Some(w), None, Some(vb)) if vb.w > 0.0 => (w, w * vb.h / vb.w),
            (None, Some(h), Some(vb)) if vb.h > 0.0 => (h * vb.w / vb.h, h),
            (None, None, Some(vb)) => (vb.w, vb.h),
            (Some(w), None, _) => (w, 150.0),
            (None, Some(h), _) => (300.0, h),
            (None, None, None) => (300.0, 150.0),
        };
        let size = (
            if size.0 > 0.0 && size.0.is_finite() {
                size.0
            } else {
                300.0
            },
            if size.1 > 0.0 && size.1.is_finite() {
                size.1
            } else {
                150.0
            },
        );

        let mut rules = Vec::new();
        let mut ids = HashMap::new();
        let mut has_text = false;
        collect_index(&root, &mut rules, &mut ids, &mut has_text);

        Ok(Svg {
            root,
            size,
            view_box,
            aspect,
            rules,
            ids,
            has_text,
        })
    }

    /// Returns the intrinsic `(width, height)` in SVG user units (CSS pixels).
    ///
    /// Derived from `width`/`height` attributes, falling back to `viewBox` dimensions, or
    /// `(300.0, 150.0)` when neither is specified.
    pub fn size(&self) -> (f32, f32) {
        self.size
    }

    /// Returns the parsed `viewBox` rectangle, if present on the root `<svg>`.
    pub fn view_box(&self) -> Option<Rect> {
        self.view_box
    }

    /// Rasterizes the SVG to `width × height` non-premultiplied 8-bit RGBA pixels, resolving
    /// `currentColor` to opaque black.
    ///
    /// # Errors
    ///
    /// Returns [`SvgError`] if `width` or `height` is zero or the output exceeds 256 MB.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui_render::Svg;
    ///
    /// let svg = Svg::parse(br#"<svg viewBox="0 0 10 10"><rect width="10" height="10" fill="red"/></svg>"#)?;
    /// let rgba = svg.render(10, 10)?;
    /// assert_eq!(&rgba[..4], &[255, 0, 0, 255]);
    /// # Ok::<(), cpui_render::SvgError>(())
    /// ```
    pub fn render(&self, width: u32, height: u32) -> Result<Vec<u8>, SvgError> {
        self.render_tinted(width, height, Color::hex(0))
    }

    /// Rasterizes the SVG to `width × height` non-premultiplied 8-bit RGBA pixels, resolving
    /// `currentColor` to `current_color`.
    ///
    /// # Errors
    ///
    /// Returns [`SvgError`] if `width` or `height` is zero or the output exceeds 256 MB.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui_render::{Color, Svg};
    ///
    /// let svg = Svg::parse(br#"<svg viewBox="0 0 10 10"><rect width="10" height="10" fill="currentColor"/></svg>"#)?;
    /// let rgba = svg.render_tinted(10, 10, Color::hex(0x00ff00))?;
    /// assert_eq!(&rgba[..4], &[0, 255, 0, 255]);
    /// # Ok::<(), cpui_render::SvgError>(())
    /// ```
    pub fn render_tinted(
        &self,
        width: u32,
        height: u32,
        current_color: Color,
    ) -> Result<Vec<u8>, SvgError> {
        let local = self.has_text.then(OutlineFonts::new);
        render::rasterize(self, width, height, current_color, local.as_ref())
    }

    /// Rasterizes the SVG using a shared [`OutlineFonts`] registry for `<text>` elements.
    ///
    /// Reuse one [`OutlineFonts`] across calls when rendering many SVGs that contain text.
    ///
    /// # Errors
    ///
    /// Returns [`SvgError`] if `width` or `height` is zero or the output exceeds 256 MB.
    pub fn render_with_fonts(
        &self,
        width: u32,
        height: u32,
        current_color: Color,
        fonts: &OutlineFonts,
    ) -> Result<Vec<u8>, SvgError> {
        render::rasterize(self, width, height, current_color, Some(fonts))
    }
}

/// Collects `<style>` rules, `id`-indexed elements, and whether the document contains `<text>`.
fn collect_index(
    elem: &XmlElement,
    rules: &mut Vec<CssRule>,
    ids: &mut HashMap<String, XmlElement>,
    has_text: &mut bool,
) {
    if elem.tag == "text" {
        *has_text = true;
    }
    if elem.tag == "style" {
        let mut css = String::new();
        for child in &elem.children {
            if let XmlNode::Text(t) = child {
                css.push_str(t);
            }
        }
        rules.extend(parse_stylesheet(&css));
    }
    if let Some(id) = elem.attr("id")
        && !id.is_empty()
    {
        ids.entry(id.to_string()).or_insert_with(|| elem.clone());
    }
    for child in &elem.children {
        if let XmlNode::Element(el) = child {
            collect_index(el, rules, ids, has_text);
        }
    }
}

/// Parses an SVG `viewBox="min-x min-y width height"` attribute.
pub(crate) fn parse_view_box(value: &str) -> Option<Rect> {
    let nums = parse_number_list(value);
    if nums.len() != 4 || nums[2] < 0.0 || nums[3] < 0.0 {
        return None;
    }
    Some(Rect::new(nums[0], nums[1], nums[2], nums[3]))
}

/// Parses an SVG length attribute (unitless, `px`, `pt`, `pc`, `mm`, `cm`, `in`, `em`, `ex`, `%`).
pub(crate) fn parse_length(raw: &str, ref_len: f32, font_size: f32) -> Option<f32> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let (num_str, factor) = if let Some(n) = s.strip_suffix("px") {
        (n, 1.0)
    } else if let Some(n) = s.strip_suffix("pt") {
        (n, 96.0 / 72.0)
    } else if let Some(n) = s.strip_suffix("pc") {
        (n, 16.0)
    } else if let Some(n) = s.strip_suffix("mm") {
        (n, 96.0 / 25.4)
    } else if let Some(n) = s.strip_suffix("cm") {
        (n, 96.0 / 2.54)
    } else if let Some(n) = s.strip_suffix("in") {
        (n, 96.0)
    } else if let Some(n) = s.strip_suffix("rem") {
        (n, 16.0)
    } else if let Some(n) = s.strip_suffix("em") {
        (n, font_size)
    } else if let Some(n) = s.strip_suffix("ex") {
        (n, font_size * 0.5)
    } else if let Some(n) = s.strip_suffix('%') {
        (n, ref_len / 100.0)
    } else {
        (s, 1.0)
    };
    let val = num_str.trim().parse::<f32>().ok()?;
    val.is_finite().then_some(val * factor)
}

/// Parses a root `width`/`height` attribute where `%` is only resolved if a `viewBox` fallback
/// exists; otherwise ignores percentage roots so `viewBox` or default size takes effect.
fn parse_length_abs(raw: &str, fallback: Option<f32>) -> Option<f32> {
    let s = raw.trim();
    if s.ends_with('%') {
        let base = fallback?;
        let pct = s.strip_suffix('%')?.trim().parse::<f32>().ok()?;
        let val = base * pct / 100.0;
        return (val > 0.0 && val.is_finite()).then_some(val);
    }
    let val = parse_length(s, 0.0, 16.0)?;
    (val > 0.0).then_some(val)
}

/// Parses a `0..=1` or `0%..=100%` number (used for opacities and gradient stop offsets).
pub(crate) fn parse_unit_interval(raw: &str) -> Option<f32> {
    let s = raw.trim();
    if let Some(pct) = s.strip_suffix('%') {
        let v = pct.trim().parse::<f32>().ok()?;
        return v.is_finite().then_some((v / 100.0).clamp(0.0, 1.0));
    }
    let v = s.parse::<f32>().ok()?;
    v.is_finite().then_some(v.clamp(0.0, 1.0))
}
