//! 2D vector paths and stroke styles rasterized through `swash::zeno`.
//!
//! [`Path`] records subpaths of lines, Bézier curves and circular arcs. [`Frame::fill_path`] and
//! [`Frame::stroke_path`] rasterize them into the frame with antialiasing, using the same
//! `swash::zeno` stroker that draws icons and [`Stroke`](crate::Stroke) shapes.

use std::f32::consts::{FRAC_PI_2, TAU};
use std::hash::{Hash, Hasher};

use swash::zeno::{self, Origin, Point, Transform, Vector, Verb};

use crate::cache::FxHasher;
use crate::draw::canvas::{Canvas, IRect, Stroke};
use crate::geometry::pixel;

/// How overlapping subpaths determine what is inside a filled [`Path`].
///
/// # Examples
///
/// ```
/// # use cpui_render::{Color, FillRule, Path};
/// # cpui_render::doctest::frame(|frame| {
/// let mut path = Path::new();
/// path.move_to(10.0, 10.0)
///     .line_to(90.0, 10.0)
///     .line_to(90.0, 70.0)
///     .line_to(10.0, 70.0)
///     .close()
///     .move_to(30.0, 25.0)
///     .line_to(70.0, 25.0)
///     .line_to(70.0, 55.0)
///     .line_to(30.0, 55.0)
///     .close();
/// let clip = frame.bounds();
/// frame.fill_path(&path, FillRule::EvenOdd, Color::hex(0x2563eb), clip);
/// # });
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum FillRule {
    /// Non-zero winding rule: a point is inside if its net winding count is non-zero.
    #[default]
    NonZero,
    /// Even-odd rule: a point is inside if a ray from it crosses an odd number of edges.
    EvenOdd,
}

impl FillRule {
    pub(crate) fn to_zeno(self) -> zeno::Fill {
        match self {
            FillRule::NonZero => zeno::Fill::NonZero,
            FillRule::EvenOdd => zeno::Fill::EvenOdd,
        }
    }
}

/// The shape drawn at the open ends of a stroked [`Path`].
///
/// # Examples
///
/// ```
/// # use cpui_render::{LineCap, StrokeStyle};
/// let style = StrokeStyle::new(3.0).cap(LineCap::Round);
/// assert_eq!(style.width(), 3.0);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum LineCap {
    /// Flat end flush with the endpoint.
    #[default]
    Butt,
    /// Semicircle extending half the stroke width past the endpoint.
    Round,
    /// Square extending half the stroke width past the endpoint.
    Square,
}

impl LineCap {
    pub(crate) fn to_zeno(self) -> zeno::Cap {
        match self {
            LineCap::Butt => zeno::Cap::Butt,
            LineCap::Round => zeno::Cap::Round,
            LineCap::Square => zeno::Cap::Square,
        }
    }
}

/// The shape drawn where two segments meet in a stroked [`Path`].
///
/// # Examples
///
/// ```
/// # use cpui_render::{LineJoin, StrokeStyle};
/// let style = StrokeStyle::new(2.0).join(LineJoin::Round);
/// assert_eq!(style.width(), 2.0);
/// ```
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum LineJoin {
    /// Sharp corner extended until the outer edges meet, or beveled beyond the miter limit.
    #[default]
    Miter,
    /// Circular arc joining the outer edges.
    Round,
    /// Flat chamfer connecting the outer edges directly.
    Bevel,
}

impl LineJoin {
    pub(crate) fn to_zeno(self) -> zeno::Join {
        match self {
            LineJoin::Miter => zeno::Join::Miter,
            LineJoin::Round => zeno::Join::Round,
            LineJoin::Bevel => zeno::Join::Bevel,
        }
    }
}

/// Parameters for stroking a [`Path`]: width, caps, joins, miter limit and dash pattern.
///
/// Lengths are in logical pixels.
///
/// # Examples
///
/// ```
/// # use cpui_render::{Color, LineCap, LineJoin, Path, StrokeStyle};
/// # cpui_render::doctest::frame(|frame| {
/// let mut path = Path::new();
/// path.move_to(10.0, 20.0).line_to(90.0, 20.0).line_to(90.0, 60.0);
/// let dashes = [8.0, 4.0];
/// let style = StrokeStyle::new(2.0)
///     .cap(LineCap::Round)
///     .join(LineJoin::Round)
///     .dash(&dashes, 0.0);
/// let clip = frame.bounds();
/// frame.stroke_path(&path, style, Color::hex(0x18181b), clip);
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokeStyle<'a> {
    width: f32,
    cap: LineCap,
    join: LineJoin,
    miter_limit: f32,
    dashes: &'a [f32],
    dash_offset: f32,
}

impl Default for StrokeStyle<'static> {
    fn default() -> Self {
        Self::new(1.0)
    }
}

impl<'a> StrokeStyle<'a> {
    /// A solid stroke of `width` logical pixels with butt caps and miter joins.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::StrokeStyle;
    /// let style = StrokeStyle::new(2.5);
    /// assert_eq!(style.width(), 2.5);
    /// ```
    #[must_use]
    pub const fn new(width: f32) -> StrokeStyle<'static> {
        StrokeStyle {
            width,
            cap: LineCap::Butt,
            join: LineJoin::Miter,
            miter_limit: 4.0,
            dashes: &[],
            dash_offset: 0.0,
        }
    }

    /// Sets the end cap for open subpaths.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::{LineCap, StrokeStyle};
    /// let style = StrokeStyle::new(2.0).cap(LineCap::Round);
    /// assert_eq!(style.width(), 2.0);
    /// ```
    #[must_use]
    pub const fn cap(mut self, cap: LineCap) -> Self {
        self.cap = cap;
        self
    }

    /// Sets the join between connected segments.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::{LineJoin, StrokeStyle};
    /// let style = StrokeStyle::new(2.0).join(LineJoin::Bevel);
    /// assert_eq!(style.width(), 2.0);
    /// ```
    #[must_use]
    pub const fn join(mut self, join: LineJoin) -> Self {
        self.join = join;
        self
    }

    /// Sets the maximum ratio of miter length to half stroke width before falling back to a bevel.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::{LineJoin, StrokeStyle};
    /// let style = StrokeStyle::new(2.0).join(LineJoin::Miter).miter_limit(6.0);
    /// assert_eq!(style.width(), 2.0);
    /// ```
    #[must_use]
    pub const fn miter_limit(mut self, limit: f32) -> Self {
        self.miter_limit = limit;
        self
    }

    /// Sets a repeating dash pattern (alternating drawn and gap lengths, in logical pixels)
    /// starting at `offset` along each subpath.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::StrokeStyle;
    /// let dashes = [6.0, 3.0];
    /// let style = StrokeStyle::new(1.5).dash(&dashes, 1.0);
    /// assert_eq!(style.width(), 1.5);
    /// ```
    #[must_use]
    pub const fn dash<'b>(self, dashes: &'b [f32], offset: f32) -> StrokeStyle<'b> {
        StrokeStyle {
            width: self.width,
            cap: self.cap,
            join: self.join,
            miter_limit: self.miter_limit,
            dashes,
            dash_offset: offset,
        }
    }

    /// Returns the stroke width in logical pixels.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::StrokeStyle;
    /// assert_eq!(StrokeStyle::new(3.0).width(), 3.0);
    /// ```
    pub const fn width(&self) -> f32 {
        self.width
    }

    /// Exposes fields for `cpui`'s frame arena without widening the public API.
    #[doc(hidden)]
    pub const fn parts(&self) -> (f32, LineCap, LineJoin, f32, &'a [f32], f32) {
        (
            self.width,
            self.cap,
            self.join,
            self.miter_limit,
            self.dashes,
            self.dash_offset,
        )
    }

    /// Builds a `zeno::Stroke` in physical pixels, scaling dashes into `scaled_dashes`.
    pub(crate) fn to_zeno<'b>(
        self,
        scale: f32,
        scaled_dashes: &'b mut Vec<f32>,
    ) -> zeno::Stroke<'b> {
        let mut stroke = zeno::Stroke::new(self.width * scale);
        stroke.scale(false);
        stroke.cap(self.cap.to_zeno());
        stroke.join(self.join.to_zeno());
        stroke.miter_limit(self.miter_limit);
        if !self.dashes.is_empty() {
            scaled_dashes.clear();
            scaled_dashes.extend(self.dashes.iter().map(|&d| d * scale));
            stroke.dash(scaled_dashes.as_slice(), self.dash_offset * scale);
        }
        stroke
    }
}

/// A recorded 2D vector path in logical pixels.
///
/// Reuse a `Path` across frames with [`Path::clear`] to avoid reallocating its buffers.
///
/// # Examples
///
/// ```
/// # use cpui_render::{Color, FillRule, Path};
/// # cpui_render::doctest::frame(|frame| {
/// let mut path = Path::new();
/// path.move_to(20.0, 60.0)
///     .quad_to(60.0, 10.0, 100.0, 60.0)
///     .close();
/// let clip = frame.bounds();
/// frame.fill_path(&path, FillRule::NonZero, Color::hex(0x2563eb), clip);
/// # });
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Path {
    verbs: Vec<Verb>,
    points: Vec<Point>,
    has_point: bool,
}

impl Path {
    /// An empty path.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let path = Path::new();
    /// assert!(path.is_empty());
    /// ```
    #[must_use]
    pub const fn new() -> Path {
        Path {
            verbs: Vec::new(),
            points: Vec::new(),
            has_point: false,
        }
    }

    /// Empties the path, keeping its allocated capacity for reuse.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.move_to(0.0, 0.0).line_to(10.0, 10.0);
    /// path.clear();
    /// assert!(path.is_empty());
    /// ```
    pub fn clear(&mut self) {
        self.verbs.clear();
        self.points.clear();
        self.has_point = false;
    }

    /// Whether no commands have been added.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// assert!(path.is_empty());
    /// path.move_to(1.0, 2.0);
    /// assert!(!path.is_empty());
    /// ```
    pub fn is_empty(&self) -> bool {
        self.verbs.is_empty()
    }

    /// Starts a new subpath at `(x, y)`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.move_to(10.0, 20.0).line_to(40.0, 20.0);
    /// assert!(!path.is_empty());
    /// ```
    pub fn move_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.builder().move_to(x, y);
        self
    }

    /// Adds a line segment to `(x, y)`. Starts a subpath there if none is open.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.move_to(0.0, 0.0).line_to(20.0, 10.0);
    /// assert!(!path.is_empty());
    /// ```
    pub fn line_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.builder().line_to(x, y);
        self
    }

    /// Adds a quadratic Bézier curve with control point `(cx, cy)` to `(x, y)`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.move_to(0.0, 20.0).quad_to(20.0, 0.0, 40.0, 20.0);
    /// assert!(!path.is_empty());
    /// ```
    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) -> &mut Self {
        self.builder().quad_to(cx, cy, x, y);
        self
    }

    /// Adds a cubic Bézier curve with control points `(c1x, c1y)` and `(c2x, c2y)` to `(x, y)`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.move_to(0.0, 20.0)
    ///     .cubic_to(10.0, 0.0, 30.0, 40.0, 40.0, 20.0);
    /// assert!(!path.is_empty());
    /// ```
    pub fn cubic_to(
        &mut self,
        c1x: f32,
        c1y: f32,
        c2x: f32,
        c2y: f32,
        x: f32,
        y: f32,
    ) -> &mut Self {
        self.builder().cubic_to(c1x, c1y, c2x, c2y, x, y);
        self
    }

    /// Adds a circular arc centered at `center` with `radius`, sweeping from `from` to `to`
    /// (radians; 0 points right, screen y points down, so positive spans sweep clockwise).
    ///
    /// Connects with a line from the current point if a subpath is already open; otherwise moves
    /// to the arc's start.
    ///
    /// # Examples
    ///
    /// ```
    /// # use std::f32::consts::PI;
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.arc((30.0, 30.0), 16.0, -PI, 0.0);
    /// assert!(!path.is_empty());
    /// ```
    pub fn arc(&mut self, center: (f32, f32), radius: f32, from: f32, to: f32) -> &mut Self {
        self.builder().arc(center, radius, from, to);
        self
    }

    /// Closes the current subpath back to its starting point.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.move_to(0.0, 0.0).line_to(20.0, 0.0).line_to(10.0, 20.0).close();
    /// assert!(!path.is_empty());
    /// ```
    pub fn close(&mut self) -> &mut Self {
        self.builder().close();
        self
    }

    fn builder(&mut self) -> PathBuilder<'_> {
        PathBuilder {
            verbs: &mut self.verbs,
            points: &mut self.points,
            has_point: &mut self.has_point,
        }
    }

    pub(crate) fn data(&self) -> (&[Point], &[Verb]) {
        (&self.points, &self.verbs)
    }
}

/// Records path verbs into a reusable buffer, passed to canvas path closures.
///
/// # Examples
///
/// ```
/// # use cpui_render::Path;
/// let mut path = Path::new();
/// path.move_to(0.0, 0.0).line_to(40.0, 0.0).line_to(20.0, 30.0).close();
/// assert!(!path.is_empty());
/// ```
pub struct PathBuilder<'a> {
    verbs: &'a mut Vec<Verb>,
    points: &'a mut Vec<Point>,
    has_point: &'a mut bool,
}

impl PathBuilder<'_> {
    /// Starts a new subpath at `(x, y)`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.move_to(4.0, 8.0).line_to(24.0, 8.0);
    /// assert!(!path.is_empty());
    /// ```
    pub fn move_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.verbs.push(Verb::MoveTo);
        self.points.push(Point::new(x, y));
        *self.has_point = true;
        self
    }

    /// Adds a line segment to `(x, y)`. Starts a subpath there if none is open.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.move_to(0.0, 0.0).line_to(16.0, 12.0);
    /// assert!(!path.is_empty());
    /// ```
    pub fn line_to(&mut self, x: f32, y: f32) -> &mut Self {
        if !*self.has_point {
            return self.move_to(x, y);
        }
        self.verbs.push(Verb::LineTo);
        self.points.push(Point::new(x, y));
        self
    }

    /// Adds a quadratic Bézier curve with control point `(cx, cy)` to `(x, y)`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.move_to(0.0, 16.0).quad_to(16.0, 0.0, 32.0, 16.0);
    /// assert!(!path.is_empty());
    /// ```
    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) -> &mut Self {
        if !*self.has_point {
            self.move_to(cx, cy);
        }
        self.verbs.push(Verb::QuadTo);
        self.points.push(Point::new(cx, cy));
        self.points.push(Point::new(x, y));
        self
    }

    /// Adds a cubic Bézier curve with control points `(c1x, c1y)` and `(c2x, c2y)` to `(x, y)`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.move_to(0.0, 16.0)
    ///     .cubic_to(8.0, 0.0, 24.0, 32.0, 32.0, 16.0);
    /// assert!(!path.is_empty());
    /// ```
    pub fn cubic_to(
        &mut self,
        c1x: f32,
        c1y: f32,
        c2x: f32,
        c2y: f32,
        x: f32,
        y: f32,
    ) -> &mut Self {
        if !*self.has_point {
            self.move_to(c1x, c1y);
        }
        self.verbs.push(Verb::CurveTo);
        self.points.push(Point::new(c1x, c1y));
        self.points.push(Point::new(c2x, c2y));
        self.points.push(Point::new(x, y));
        self
    }

    /// Adds a circular arc centered at `center` with `radius`, sweeping from `from` to `to`
    /// (radians; 0 points right, screen y points down).
    ///
    /// # Examples
    ///
    /// ```
    /// # use std::f32::consts::PI;
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.arc((20.0, 20.0), 10.0, 0.0, PI);
    /// assert!(!path.is_empty());
    /// ```
    pub fn arc(&mut self, center: (f32, f32), radius: f32, from: f32, to: f32) -> &mut Self {
        push_arc(
            self.verbs,
            self.points,
            center,
            radius,
            from,
            to,
            *self.has_point,
            false,
        );
        if radius.is_finite() && radius > 0.0 && from.is_finite() && to.is_finite() {
            *self.has_point = true;
        }
        self
    }

    /// Closes the current subpath back to its starting point.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::Path;
    /// let mut path = Path::new();
    /// path.move_to(0.0, 0.0).line_to(10.0, 0.0).line_to(5.0, 10.0).close();
    /// assert!(!path.is_empty());
    /// ```
    pub fn close(&mut self) -> &mut Self {
        if *self.has_point {
            self.verbs.push(Verb::Close);
            *self.has_point = false;
        }
        self
    }
}

/// Reusable arena of recorded path geometry for `cpui`'s per-frame canvas commands.
#[doc(hidden)]
#[derive(Default)]
pub struct PathStorage {
    verbs: Vec<Verb>,
    points: Vec<Point>,
}

/// Slice range inside [`PathStorage`]: `(verb_start, verb_end, point_start, point_end)`.
#[doc(hidden)]
pub type PathSpan = (u32, u32, u32, u32);

impl PathStorage {
    /// Empties recorded paths while keeping capacity.
    pub fn clear(&mut self) {
        self.verbs.clear();
        self.points.clear();
    }

    /// Records a path via `build` and returns its span plus a content hash.
    pub fn record(&mut self, build: impl FnOnce(&mut PathBuilder<'_>)) -> (PathSpan, u64) {
        let v0 = self.verbs.len() as u32;
        let p0 = self.points.len() as u32;
        let mut has_point = false;
        let mut builder = PathBuilder {
            verbs: &mut self.verbs,
            points: &mut self.points,
            has_point: &mut has_point,
        };
        build(&mut builder);
        let v1 = self.verbs.len() as u32;
        let p1 = self.points.len() as u32;
        let mut hasher = FxHasher::default();
        for &v in &self.verbs[v0 as usize..v1 as usize] {
            (v as u8).hash(&mut hasher);
        }
        for p in &self.points[p0 as usize..p1 as usize] {
            p.x.to_bits().hash(&mut hasher);
            p.y.to_bits().hash(&mut hasher);
        }
        ((v0, v1, p0, p1), hasher.finish())
    }

    pub(crate) fn data(&self, (v0, v1, p0, p1): PathSpan) -> (&[Point], &[Verb]) {
        (
            &self.points[p0 as usize..p1 as usize],
            &self.verbs[v0 as usize..v1 as usize],
        )
    }
}

/// Reusable `zeno` buffers owned by the renderer so vector rasterization stays allocation-free.
#[derive(Default)]
pub(crate) struct VectorScratch {
    pub(crate) zeno: zeno::Scratch,
    pub(crate) mask: Vec<u8>,
    pub(crate) verbs: Vec<Verb>,
    pub(crate) points: Vec<Point>,
    pub(crate) dashes: Vec<f32>,
}

/// Appends a circular arc approximated with at most 4 cubic Bézier segments (max 90° each).
///
/// When `connect` is true, connects with `LineTo` from the current point; otherwise starts a new
/// subpath with `MoveTo`. When `close_full` is true and the arc covers a full turn, closes the
/// loop so stroked circles have no cap seam.
#[allow(clippy::too_many_arguments)]
fn push_arc(
    verbs: &mut Vec<Verb>,
    points: &mut Vec<Point>,
    (cx, cy): (f32, f32),
    radius: f32,
    from: f32,
    to: f32,
    connect: bool,
    close_full: bool,
) {
    if !radius.is_finite() || radius < 0.0 || !from.is_finite() || !to.is_finite() {
        return;
    }
    if radius == 0.0 {
        let p = Point::new(cx, cy);
        if connect {
            verbs.push(Verb::LineTo);
            points.push(p);
        } else {
            verbs.push(Verb::MoveTo);
            points.push(p);
            verbs.push(Verb::LineTo);
            points.push(p);
        }
        return;
    }
    let mut span = to - from;
    let from = from.rem_euclid(TAU) % TAU;
    let full = span.abs() >= TAU - 1e-4;
    if full {
        span = if span >= 0.0 { TAU } else { -TAU };
    }
    let (s0, c0) = from.sin_cos();
    let start = Point::new(cx + radius * c0, cy + radius * s0);
    if connect {
        verbs.push(Verb::LineTo);
    } else {
        verbs.push(Verb::MoveTo);
    }
    points.push(start);

    if span == 0.0 {
        if !connect {
            verbs.push(Verb::LineTo);
            points.push(start);
        }
        return;
    }

    let segments = (span.abs() / FRAC_PI_2 - 1e-4).ceil().max(1.0) as usize;
    let step = span / segments as f32;
    let k = (4.0 / 3.0) * (step / 4.0).tan();

    let (mut sin0, mut cos0) = (s0, c0);
    let mut p0 = start;
    for i in 0..segments {
        let last = i + 1 == segments;
        let a1 = from + (i + 1) as f32 * step;
        let (sin1, cos1) = if full && last { (s0, c0) } else { a1.sin_cos() };
        let p3 = if full && last {
            start
        } else {
            Point::new(cx + radius * cos1, cy + radius * sin1)
        };
        let cp1 = Point::new(p0.x - k * radius * sin0, p0.y + k * radius * cos0);
        let cp2 = Point::new(p3.x + k * radius * sin1, p3.y - k * radius * cos1);
        verbs.push(Verb::CurveTo);
        points.push(cp1);
        points.push(cp2);
        points.push(p3);
        (sin0, cos0, p0) = (sin1, cos1, p3);
    }
    if full && close_full {
        verbs.push(Verb::Close);
    }
}

/// Converts [`Stroke`] primitives (icons, checkmarks, focus outlines) into `zeno` verbs/points.
pub(crate) fn write_strokes(shapes: &[Stroke], verbs: &mut Vec<Verb>, points: &mut Vec<Point>) {
    verbs.clear();
    points.clear();
    for &shape in shapes {
        match shape {
            Stroke::Line(x0, y0, x1, y1) => {
                verbs.push(Verb::MoveTo);
                points.push(Point::new(x0, y0));
                verbs.push(Verb::LineTo);
                points.push(Point::new(x1, y1));
            }
            Stroke::Circle(cx, cy, r) => {
                push_arc(verbs, points, (cx, cy), r, 0.0, TAU, false, true);
            }
            Stroke::Arc(cx, cy, r, from, to) => {
                if to >= from {
                    push_arc(verbs, points, (cx, cy), r, from, to, false, true);
                }
            }
        }
    }
}

/// Returns the rounded-cap/join `zeno::Stroke` used by [`Frame::stroke`](crate::Frame::stroke).
pub(crate) fn round_stroke(width: f32, scale: f32) -> zeno::Stroke<'static> {
    let mut stroke = zeno::Stroke::new(width * scale);
    stroke.scale(false);
    stroke.cap(zeno::Cap::Round);
    stroke.join(zeno::Join::Round);
    stroke
}

/// Computes the exact clipped physical bounds of `path` under `style` and `transform`.
pub(crate) fn raster_bounds(
    path: (&[Point], &[Verb]),
    style: zeno::Style<'_>,
    transform: Transform,
    scratch: &mut zeno::Scratch,
) -> Option<IRect> {
    if path.1.is_empty() {
        return None;
    }
    let b = scratch.bounds(path, style, Some(transform));
    if !b.min.x.is_finite() || !b.min.y.is_finite() || !b.max.x.is_finite() || !b.max.y.is_finite()
    {
        return None;
    }
    let area = IRect {
        x0: pixel(b.min.x.floor()),
        y0: pixel(b.min.y.floor()),
        x1: pixel(b.max.x.ceil()),
        y1: pixel(b.max.y.ceil()),
    };
    (!area.is_empty()).then_some(area)
}

/// Rasterizes `path` into `scratch.mask` for the visible area `area` (moved by `shift` whole
/// physical pixels) and composites it onto `canvas`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn rasterize_to_canvas(
    canvas: &mut Canvas<'_>,
    path: (&[Point], &[Verb]),
    style: zeno::Style<'_>,
    transform: Transform,
    shift: (i32, i32),
    color: u32,
    area: IRect,
    zeno: &mut zeno::Scratch,
    mask: &mut Vec<u8>,
) {
    let (w, h) = (area.width(), area.height());
    let len = w * h;
    if len == 0 {
        return;
    }
    if mask.len() < len {
        mask.resize(len, 0);
    }
    mask[..len].fill(0);
    zeno::Mask::with_scratch(path, zeno)
        .style(style)
        .transform(Some(transform))
        .origin(Origin::TopLeft)
        .size(w as u32, h as u32)
        .offset(Vector::new(
            (shift.0 - area.x0) as f32,
            (shift.1 - area.y0) as f32,
        ))
        .render_into(&mut mask[..len], Some(w));
    canvas.coverage(area, &mask[..len], color, area);
}

/// Rasterizes [`Stroke`] primitives into an owned coverage mask matching `area`, for `StrokeCache`.
pub(crate) fn rasterize_stroke_mask(
    shapes: &[Stroke],
    width: f32,
    scale: f32,
    area: IRect,
    scratch: &mut VectorScratch,
) -> Box<[u8]> {
    let (w, h) = (area.width(), area.height());
    let mut data = vec![0u8; w * h];
    write_strokes(shapes, &mut scratch.verbs, &mut scratch.points);
    let path = (scratch.points.as_slice(), scratch.verbs.as_slice());
    let transform = Transform::new(scale, 0.0, 0.0, scale, 0.0, 0.0);
    let style = zeno::Style::Stroke(round_stroke(width, scale));
    zeno::Mask::with_scratch(path, &mut scratch.zeno)
        .style(style)
        .transform(Some(transform))
        .origin(Origin::TopLeft)
        .size(w as u32, h as u32)
        .offset(Vector::new(-area.x0 as f32, -area.y0 as f32))
        .render_into(&mut data, Some(w));
    data.into_boxed_slice()
}

/// Draws [`Stroke`] primitives directly onto `canvas` through `zeno`, moved by `shift` whole
/// physical pixels and reusing `scratch`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_strokes_direct(
    canvas: &mut Canvas<'_>,
    shapes: &[Stroke],
    width: f32,
    scale: f32,
    shift: (i32, i32),
    color: u32,
    clip: IRect,
    scratch: &mut VectorScratch,
) {
    write_strokes(shapes, &mut scratch.verbs, &mut scratch.points);
    let path = (scratch.points.as_slice(), scratch.verbs.as_slice());
    let transform = Transform::new(scale, 0.0, 0.0, scale, 0.0, 0.0);
    let style = zeno::Style::Stroke(round_stroke(width, scale));
    let Some(bounds) = raster_bounds(path, style, transform, &mut scratch.zeno) else {
        return;
    };
    let Some(v) = canvas.visible(bounds.translate(shift), clip) else {
        return;
    };
    rasterize_to_canvas(
        canvas,
        path,
        style,
        transform,
        shift,
        color,
        v,
        &mut scratch.zeno,
        &mut scratch.mask,
    );
}
