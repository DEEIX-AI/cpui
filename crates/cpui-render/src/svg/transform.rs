//! 2D affine transforms, SVG `transform` lists and `viewBox` mapping.

use zeno::Transform;

use crate::Rect;

/// A 2D affine transform `[a, b, c, d, e, f]` mapping `(x, y)` to
/// `(a*x + c*y + e, b*x + d*y + f)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Matrix(pub(crate) [f32; 6]);

impl Default for Matrix {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Matrix {
    pub(crate) const IDENTITY: Matrix = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    pub(crate) const fn translate(tx: f32, ty: f32) -> Matrix {
        Matrix([1.0, 0.0, 0.0, 1.0, tx, ty])
    }

    pub(crate) const fn scale(sx: f32, sy: f32) -> Matrix {
        Matrix([sx, 0.0, 0.0, sy, 0.0, 0.0])
    }

    pub(crate) fn rotate(degrees: f32) -> Matrix {
        let (s, c) = degrees.to_radians().sin_cos();
        Matrix([c, s, -s, c, 0.0, 0.0])
    }

    pub(crate) fn skew_x(degrees: f32) -> Matrix {
        Matrix([1.0, 0.0, degrees.to_radians().tan(), 1.0, 0.0, 0.0])
    }

    pub(crate) fn skew_y(degrees: f32) -> Matrix {
        Matrix([1.0, degrees.to_radians().tan(), 0.0, 1.0, 0.0, 0.0])
    }

    /// Concatenates `self` followed by `other`: `self * other` (points pass through `other` first,
    /// then `self`).
    pub(crate) fn mul(self, other: Matrix) -> Matrix {
        let [a1, b1, c1, d1, e1, f1] = self.0;
        let [a2, b2, c2, d2, e2, f2] = other.0;
        Matrix([
            a1 * a2 + c1 * b2,
            b1 * a2 + d1 * b2,
            a1 * c2 + c1 * d2,
            b1 * c2 + d1 * d2,
            a1 * e2 + c1 * f2 + e1,
            b1 * e2 + d1 * f2 + f1,
        ])
    }

    /// Transforms a 2D point.
    #[inline]
    pub(crate) fn map_point(self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d, e, f] = self.0;
        (a * x + c * y + e, b * x + d * y + f)
    }

    /// Returns the inverse matrix, or `None` if singular.
    pub(crate) fn invert(self) -> Option<Matrix> {
        let [a, b, c, d, e, f] = self.0;
        let det = a * d - b * c;
        if det.abs() <= 1e-12 || !det.is_finite() {
            return None;
        }
        let inv = 1.0 / det;
        Some(Matrix([
            d * inv,
            -b * inv,
            -c * inv,
            a * inv,
            (c * f - d * e) * inv,
            (b * e - a * f) * inv,
        ]))
    }

    /// Converts to `zeno::Transform` (whose constructor takes `xx, yx, xy, yy, x, y`).
    pub(crate) fn to_zeno(self) -> Transform {
        let [a, b, c, d, e, f] = self.0;
        Transform::new(a, b, c, d, e, f)
    }
}

/// Horizontal or vertical alignment of a `preserveAspectRatio` attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AlignAxis {
    Min,
    Mid,
    Max,
}

/// How `viewBox` fits into its viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PreserveAspectRatio {
    None,
    Align {
        x: AlignAxis,
        y: AlignAxis,
        slice: bool,
    },
}

impl Default for PreserveAspectRatio {
    fn default() -> Self {
        PreserveAspectRatio::Align {
            x: AlignAxis::Mid,
            y: AlignAxis::Mid,
            slice: false,
        }
    }
}

/// Parses an SVG `preserveAspectRatio` attribute value.
pub(crate) fn parse_preserve_aspect_ratio(value: &str) -> PreserveAspectRatio {
    let mut parts = value.split_ascii_whitespace();
    let Some(first) = parts.next() else {
        return PreserveAspectRatio::default();
    };
    let align_tok = if first == "defer" {
        match parts.next() {
            Some(tok) => tok,
            None => return PreserveAspectRatio::default(),
        }
    } else {
        first
    };
    if align_tok == "none" {
        return PreserveAspectRatio::None;
    }
    let slice = matches!(parts.next(), Some("slice"));
    let (x, y) = match align_tok {
        "xMinYMin" => (AlignAxis::Min, AlignAxis::Min),
        "xMidYMin" => (AlignAxis::Mid, AlignAxis::Min),
        "xMaxYMin" => (AlignAxis::Max, AlignAxis::Min),
        "xMinYMid" => (AlignAxis::Min, AlignAxis::Mid),
        "xMidYMid" => (AlignAxis::Mid, AlignAxis::Mid),
        "xMaxYMid" => (AlignAxis::Max, AlignAxis::Mid),
        "xMinYMax" => (AlignAxis::Min, AlignAxis::Max),
        "xMidYMax" => (AlignAxis::Mid, AlignAxis::Max),
        "xMaxYMax" => (AlignAxis::Max, AlignAxis::Max),
        _ => return PreserveAspectRatio::default(),
    };
    PreserveAspectRatio::Align { x, y, slice }
}

/// Computes the transform mapping `view_box` into `viewport` according to `aspect`.
pub(crate) fn view_box_transform(
    view_box: Rect,
    viewport: Rect,
    aspect: PreserveAspectRatio,
) -> Matrix {
    if view_box.w <= 0.0 || view_box.h <= 0.0 || viewport.w <= 0.0 || viewport.h <= 0.0 {
        return Matrix::IDENTITY;
    }
    let sx_raw = viewport.w / view_box.w;
    let sy_raw = viewport.h / view_box.h;
    match aspect {
        PreserveAspectRatio::None => Matrix::translate(viewport.x, viewport.y)
            .mul(Matrix::scale(sx_raw, sy_raw))
            .mul(Matrix::translate(-view_box.x, -view_box.y)),
        PreserveAspectRatio::Align { x, y, slice } => {
            let s = if slice {
                sx_raw.max(sy_raw)
            } else {
                sx_raw.min(sy_raw)
            };
            let extra_x = viewport.w - view_box.w * s;
            let extra_y = viewport.h - view_box.h * s;
            let dx = match x {
                AlignAxis::Min => 0.0,
                AlignAxis::Mid => extra_x * 0.5,
                AlignAxis::Max => extra_x,
            };
            let dy = match y {
                AlignAxis::Min => 0.0,
                AlignAxis::Mid => extra_y * 0.5,
                AlignAxis::Max => extra_y,
            };
            Matrix::translate(viewport.x + dx, viewport.y + dy)
                .mul(Matrix::scale(s, s))
                .mul(Matrix::translate(-view_box.x, -view_box.y))
        }
    }
}

/// Parses an SVG `transform="..."` attribute list into a combined [`Matrix`].
pub(crate) fn parse_transform(input: &str) -> Matrix {
    let mut combined = Matrix::IDENTITY;
    let mut rest = input.trim();
    while !rest.is_empty() {
        let Some(open) = rest.find('(') else {
            break;
        };
        let name = rest[..open].trim().trim_start_matches(',');
        let after = &rest[open + 1..];
        let Some(close) = after.find(')') else {
            break;
        };
        let args = parse_number_list(&after[..close]);
        rest = after[close + 1..].trim();
        let step = match name {
            "matrix" if args.len() == 6 => {
                Matrix([args[0], args[1], args[2], args[3], args[4], args[5]])
            }
            "translate" if args.len() == 1 => Matrix::translate(args[0], 0.0),
            "translate" if args.len() == 2 => Matrix::translate(args[0], args[1]),
            "scale" if args.len() == 1 => Matrix::scale(args[0], args[0]),
            "scale" if args.len() == 2 => Matrix::scale(args[0], args[1]),
            "rotate" if args.len() == 1 => Matrix::rotate(args[0]),
            "rotate" if args.len() == 3 => Matrix::translate(args[1], args[2])
                .mul(Matrix::rotate(args[0]))
                .mul(Matrix::translate(-args[1], -args[2])),
            "skewX" if args.len() == 1 => Matrix::skew_x(args[0]),
            "skewY" if args.len() == 1 => Matrix::skew_y(args[0]),
            _ => continue,
        };
        combined = combined.mul(step);
    }
    combined
}

/// Parses a comma- and/or whitespace-separated list of numbers.
pub(crate) fn parse_number_list(input: &str) -> Vec<f32> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n' | b',') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if let Some((val, next)) = scan_number(input, i) {
            out.push(val);
            i = next;
        } else {
            break;
        }
    }
    out
}

/// Scans one floating-point number starting at byte offset `start`, supporting leading signs,
/// leading dots (`.5`), and scientific notation (`1e-4`), stopping before a second decimal point
/// or sign separating compact coordinates (e.g. `10-5.2.3`).
pub(crate) fn scan_number(input: &str, start: usize) -> Option<(f32, usize)> {
    let bytes = input.as_bytes();
    let mut i = start;
    if i >= bytes.len() {
        return None;
    }
    if matches!(bytes[i], b'+' | b'-') {
        i += 1;
    }
    let mut digits = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        digits = true;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            digits = true;
            i += 1;
        }
    }
    if !digits {
        return None;
    }
    if i < bytes.len() && matches!(bytes[i], b'e' | b'E') {
        let exp_start = i;
        i += 1;
        if i < bytes.len() && matches!(bytes[i], b'+' | b'-') {
            i += 1;
        }
        let exp_digits_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == exp_digits_start {
            // Bare `e` not followed by exponent digits: backtrack.
            i = exp_start;
        }
    }
    let val = input[start..i].parse::<f32>().ok()?;
    val.is_finite().then_some((val, i))
}
