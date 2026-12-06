//! Linear and radial gradients.

use crate::{Color, Rect};

/// A smooth transition between colors across a box: from one color through an optional middle one
/// to another.
///
/// Colors blend with premultiplied alpha, so a transparent end fades its neighbor without turning
/// gray. Before the first stop and after the last, the gradient keeps their colors.
///
/// # Examples
///
/// ```
/// # use cpui_render::{Color, ColorStop, Gradient};
/// // Left to right, through white in the middle.
/// let blue = Color::hex(0x2563eb);
/// let mut fade = Gradient::linear(90.0, blue, blue.alpha(0.0)).via(Color::hex(0xffffff));
/// assert_eq!(fade.via.map(|stop| stop.at), Some(0.5));
/// // Reach white sooner.
/// fade.via = Some(ColorStop::new(Color::hex(0xffffff), 0.3));
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub struct Gradient {
    /// Along a line or around the center.
    pub shape: GradientShape,
    /// The first color.
    pub from: ColorStop,
    /// The middle color, if any.
    pub via: Option<ColorStop>,
    /// The last color.
    pub to: ColorStop,
}

/// How the colors of a [`Gradient`] are laid out over its box.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum GradientShape {
    /// Along a line through the center at an angle in degrees, clockwise from pointing up: 90
    /// runs left to right, 180 top to bottom. The line is long enough for the corners to get
    /// the first and last colors.
    Linear(f32),
    /// Outward from the center in an ellipse of the box's proportions, reaching the last color
    /// at the corners.
    Radial,
}

/// A color at a position along a [`Gradient`], from 0 at its start to 1 at its end.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorStop {
    /// The color.
    pub color: Color,
    /// Where, from 0 to 1.
    pub at: f32,
}

impl ColorStop {
    /// `color` at `at`, from 0 to 1.
    pub const fn new(color: Color, at: f32) -> ColorStop {
        ColorStop { color, at }
    }
}

impl Gradient {
    /// From `from` to `to` along a line at `angle` degrees, clockwise from pointing up.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::{Color, Gradient};
    /// // Top to bottom.
    /// let shade = Gradient::linear(180.0, Color::hex(0xffffff), Color::hex(0xf4f4f5));
    /// ```
    pub const fn linear(angle: f32, from: Color, to: Color) -> Gradient {
        Gradient::new(GradientShape::Linear(angle), from, to)
    }

    /// From `from` at the center to `to` at the corners.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::{Color, Gradient};
    /// let glow = Gradient::radial(Color::hex(0x2563eb).alpha(0.3), Color::hex(0x2563eb).alpha(0.0));
    /// ```
    pub const fn radial(from: Color, to: Color) -> Gradient {
        Gradient::new(GradientShape::Radial, from, to)
    }

    const fn new(shape: GradientShape, from: Color, to: Color) -> Gradient {
        Gradient {
            shape,
            from: ColorStop::new(from, 0.0),
            via: None,
            to: ColorStop::new(to, 1.0),
        }
    }

    /// Passes through `color` halfway.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui_render::{Color, Gradient};
    /// let black = Color::hex(0x000000);
    /// let band = Gradient::linear(90.0, black, black).via(Color::hex(0xffffff));
    /// ```
    pub const fn via(mut self, color: Color) -> Gradient {
        self.via = Some(ColorStop::new(color, 0.5));
        self
    }

    /// The stops in order, each at least as far as the one before.
    pub(crate) fn stops(&self) -> ([ColorStop; 3], usize) {
        let mut stops = [self.from, self.to, self.to];
        let count = match self.via {
            Some(via) => {
                stops[1] = via;
                3
            }
            None => 2,
        };
        let mut reached = f32::NEG_INFINITY;
        for stop in &mut stops[..count] {
            stop.at = stop.at.max(reached);
            reached = stop.at;
        }
        (stops, count)
    }
}

/// Entries in a gradient's color table: enough that neighbors differ by at most one level.
pub(crate) const RAMP: usize = 256;

/// Fills `ramp` with the gradient's colors at evenly spaced positions from 0 to 1, as
/// `0xAARRGGBB`, each passed through `ink` (the frame's opacity).
pub(crate) fn ramp(gradient: &Gradient, ink: impl Fn(Color) -> Color, ramp: &mut Vec<u32>) {
    let (stops, count) = gradient.stops();
    let stops = &stops[..count];
    let premultiplied = |c: Color| [c.r * c.a, c.g * c.a, c.b * c.a, c.a];
    ramp.clear();
    ramp.extend((0..RAMP).map(|i| {
        let t = i as f32 / (RAMP - 1) as f32;
        let next = stops.iter().position(|s| s.at > t).unwrap_or(count);
        let color = match next {
            0 => stops[0].color,
            n if n == count => stops[count - 1].color,
            n => {
                let (a, b) = (stops[n - 1], stops[n]);
                let k = (t - a.at) / (b.at - a.at);
                let (p, q) = (premultiplied(a.color), premultiplied(b.color));
                let [r, g, b, alpha] = std::array::from_fn(|i| p[i] + (q[i] - p[i]) * k);
                if alpha <= 0.0 {
                    Color { a: 0.0, ..a.color }
                } else {
                    Color {
                        r: r / alpha,
                        g: g / alpha,
                        b: b / alpha,
                        a: alpha,
                    }
                }
            }
        };
        ink(color).argb()
    }));
}

/// Where each pixel falls along a gradient laid out over a box, in physical pixels.
#[derive(Clone, Copy)]
pub(crate) enum Layout {
    /// The position is `x * dx + y * dy + t0`.
    Linear { dx: f32, dy: f32, t0: f32 },
    /// The position is the distance from the center in units of the ellipse's radii.
    Radial { cx: f32, cy: f32, kx: f32, ky: f32 },
}

impl Layout {
    /// Lays `shape` out over `area` (physical pixels).
    pub(crate) fn new(shape: GradientShape, area: Rect) -> Layout {
        let (cx, cy) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        match shape {
            GradientShape::Linear(angle) => {
                let (sin, cos) = angle.to_radians().sin_cos();
                let (ux, uy) = (sin, -cos);
                let length = (area.w * sin).abs() + (area.h * cos).abs();
                let scale = if length > 0.0 { 1.0 / length } else { 0.0 };
                let (dx, dy) = (ux * scale, uy * scale);
                Layout::Linear {
                    dx,
                    dy,
                    t0: 0.5 - cx * dx - cy * dy,
                }
            }
            GradientShape::Radial => {
                let reach = |half: f32| match half * std::f32::consts::SQRT_2 {
                    r if r > 0.0 => 1.0 / r,
                    _ => 0.0,
                };
                Layout::Radial {
                    cx,
                    cy,
                    kx: reach(area.w / 2.0),
                    ky: reach(area.h / 2.0),
                }
            }
        }
    }

    /// The color in `ramp` at the pixel center `(x, y)`.
    #[inline(always)]
    pub(crate) fn at(self, ramp: &[u32], x: f32, y: f32) -> u32 {
        let t = match self {
            Layout::Linear { dx, dy, t0 } => x * dx + y * dy + t0,
            Layout::Radial { cx, cy, kx, ky } => {
                let (u, v) = ((x - cx) * kx, (y - cy) * ky);
                (u * u + v * v).sqrt()
            }
        };
        let i = (t * (RAMP - 1) as f32 + 0.5).clamp(0.0, (RAMP - 1) as f32);
        ramp[i as usize]
    }
}
