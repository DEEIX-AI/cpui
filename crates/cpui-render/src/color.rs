//! Colors.

/// Color encoding used by a presentation surface and pre-encoded source pixels.
///
/// # Examples
///
/// ```
/// use cpui_render::{Color, SurfaceColorSpace};
///
/// let srgb_red = Color::hex(0xff0000);
/// let p3_red = SurfaceColorSpace::DisplayP3.ui_color(srgb_red);
/// assert!(p3_red.r < 1.0 && p3_red.g > 0.0);
/// ```
#[non_exhaustive]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum SurfaceColorSpace {
    /// Standard sRGB, the default for ordinary UI surfaces.
    #[default]
    Srgb,
    /// D65 Display P3 with the sRGB transfer function (Apple `IOSurface` presentation).
    DisplayP3,
}

impl SurfaceColorSpace {
    /// Converts a non-premultiplied sRGB UI `color` into this surface's encoding.
    ///
    /// Source pixels already encoded for the surface must not pass through this conversion.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui_render::{Color, SurfaceColorSpace};
    ///
    /// let accent = Color::hex(0x2563eb);
    /// assert_eq!(SurfaceColorSpace::Srgb.ui_color(accent), accent);
    /// let p3 = SurfaceColorSpace::DisplayP3.ui_color(accent);
    /// assert_eq!(p3.a, accent.a);
    /// ```
    #[must_use]
    pub fn ui_color(self, color: Color) -> Color {
        match self {
            Self::Srgb => color,
            Self::DisplayP3 => {
                let [r, g, b] = [color.r, color.g, color.b].map(srgb_to_linear);
                Color {
                    r: linear_to_srgb(0.822462 * r + 0.177538 * g),
                    g: linear_to_srgb(0.033194 * r + 0.966806 * g),
                    b: linear_to_srgb(0.017083 * r + 0.072397 * g + 0.910520 * b),
                    a: color.a,
                }
            }
        }
    }
}

/// A color as non-premultiplied sRGB components in the range 0–1.
///
/// # Examples
///
/// ```
/// # use cpui_render::Color;
/// let blue = Color::hex(0x2563eb);
/// let faint = blue.alpha(0.2);
/// assert_eq!((faint.b, faint.a), (blue.b, 0.2));
///
/// let grey = Color::hex(0x000000).mix(Color::hex(0xffffff), 0.5);
/// assert_eq!(grey.r, 0.5);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    /// Red component, 0–1.
    pub r: f32,
    /// Green component, 0–1.
    pub g: f32,
    /// Blue component, 0–1.
    pub b: f32,
    /// Opacity, from 0 (transparent) to 1 (opaque).
    pub a: f32,
}

impl Color {
    /// Creates an opaque color from a `0xRRGGBB` value.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui_render::Color;
    ///
    /// let blue = Color::hex(0x2563eb);
    /// assert_eq!(blue.a, 1.0);
    /// ```
    pub const fn hex(rgb: u32) -> Color {
        Color {
            r: ((rgb >> 16) & 0xff) as f32 / 255.0,
            g: ((rgb >> 8) & 0xff) as f32 / 255.0,
            b: (rgb & 0xff) as f32 / 255.0,
            a: 1.0,
        }
    }

    /// Returns the same color components with the opacity `a`.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui_render::Color;
    ///
    /// let shadow = Color::hex(0x000000).alpha(0.1);
    /// assert_eq!(shadow.a, 0.1);
    /// ```
    pub const fn alpha(self, a: f32) -> Color {
        Color { a, ..self }
    }

    /// Interpolates each component and the opacity towards `other` by `t` (0–1).
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui_render::Color;
    ///
    /// let white = Color::hex(0xffffff);
    /// let tint = white.mix(Color::hex(0x2563eb), 0.1);
    /// assert!(tint.b > tint.r);
    /// ```
    #[must_use]
    pub fn mix(self, other: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        Color {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

    /// Packs into `0xAARRGGBB`, clamping to 0–1 and rounding.
    pub(crate) fn argb(self) -> u32 {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
        (c(self.a) << 24) | (c(self.r) << 16) | (c(self.g) << 8) | c(self.b)
    }
}

/// Converts a single sRGB channel (`0..=1`) to linear light (IEC 61966-2-1).
pub(crate) fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts a single linear-light channel (`0..=1`) to sRGB (IEC 61966-2-1).
pub(crate) fn linear_to_srgb(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_color_space_preserves_achromatic_colors_and_maps_primaries() {
        for hex in [0x000000, 0x808080, 0xffffff] {
            let color = Color::hex(hex).alpha(0.6);
            let p3 = SurfaceColorSpace::DisplayP3.ui_color(color);
            assert!((p3.r - color.r).abs() < 1e-4, "{hex:06x}: {p3:?}");
            assert!((p3.g - color.g).abs() < 1e-4, "{hex:06x}: {p3:?}");
            assert!((p3.b - color.b).abs() < 1e-4, "{hex:06x}: {p3:?}");
            assert_eq!(p3.a, color.a);
        }
        let red = SurfaceColorSpace::DisplayP3.ui_color(Color::hex(0xff0000));
        assert!((red.r - 0.9175).abs() < 1e-3, "{red:?}");
        assert!((red.g - 0.2003).abs() < 1e-3, "{red:?}");
        assert!((red.b - 0.1386).abs() < 1e-3, "{red:?}");
    }
}
