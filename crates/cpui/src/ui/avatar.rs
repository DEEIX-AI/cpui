//! Avatars: a round picture of someone, or their initials, and overlapping groups of them.

use std::fmt::Display;
use std::ops::Range;

use cpui_render::Color;

use super::{Bitmap, Element, Kind, Response, Ui, Widget};
use crate::element::Content;
use crate::style::{Length, Style};
use crate::theme::Theme;

/// How much of each avatar in a group the next one covers, as a part of its size.
const OVERLAP: f32 = 0.25;
/// Width of the ring that sets an avatar in a group apart from the one under it.
const RING: f32 = 2.0;

/// An avatar made by [`Ui::avatar`], set up through [`Element`].
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// ui.avatar("Ada Lovelace").large();
/// # });
/// ```
#[derive(Debug, Clone)]
pub struct Avatar<'v> {
    name: Range<u32>,
    image: Option<&'v Bitmap>,
    size: f32,
    /// `DisCometix` patch: the initials' disc color without a picture, such as an identity color.
    placeholder: Option<Color>,
}

/// The avatars of a group being declared: how many to show, and how many there have been.
#[derive(Debug, Clone, Copy)]
pub(super) struct Grouped {
    max: usize,
    count: usize,
    /// Size of the last one, which the count of the rest takes.
    size: f32,
    /// Size of the first one, which sets the overlap.
    first: Option<f32>,
}

impl<'a> Ui<'a> {
    /// An avatar for the person called `name`: a round picture once given an
    /// [`image`](Element::image), and until then the initials of the name. The name is what
    /// assistive technology reads.
    ///
    /// The initials are the first letters of the first two words, in capitals: "GH" for "Grace
    /// Hopper". A name written as one word in Chinese characters or Korean Hangul shows its last
    /// two characters instead, the given name people there go by: "小明" for "王小明", and "张伟"
    /// whole. Other names in one word show their first letter.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Bitmap;
    /// # let photo = Bitmap::from_rgba(2, 2, vec![128_u8; 16]).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// ui.avatar("Grace Hopper");
    /// ui.avatar("Ada Lovelace").image(&photo);
    /// # });
    /// ```
    pub fn avatar<'u>(&'u mut self, name: impl Display) -> Element<'u, 'a, Avatar<'u>> {
        let name = self.push_text(name);
        let size = self.ctx.theme.control_height;
        let avatar = Avatar {
            name,
            image: None,
            size,
            placeholder: None,
        };
        Element::new(self, avatar)
    }

    /// A group of avatars that overlap, each with a ring in the window's background color. With
    /// [`max`](AvatarGroup::max), the avatars beyond that many are counted in a last one, as
    /// "+3". Each covers a quarter of the one before it; give them all the same size, as the
    /// first one sets the overlap.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.avatar_group().max(2).children(|ui| {
    ///     ui.avatar("Ada Lovelace");
    ///     ui.avatar("Grace Hopper");
    ///     ui.avatar("Alan Turing");
    /// });
    /// # });
    /// ```
    pub fn avatar_group(&mut self) -> AvatarGroup<'_, 'a> {
        AvatarGroup {
            ui: self,
            max: usize::MAX,
        }
    }
}

impl<'u> Element<'u, '_, Avatar<'u>> {
    /// The picture, cropped to a circle around its middle.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Bitmap;
    /// # let photo = Bitmap::from_rgba(2, 2, vec![128_u8; 16]).unwrap();
    /// # cpui::doctest::show(move |ui| {
    /// ui.avatar("Ada Lovelace").image(&photo);
    /// # });
    /// ```
    pub fn image(self, bitmap: &'u Bitmap) -> Self {
        self.with(|a| a.image = Some(bitmap))
    }

    /// The small size, as high as a small control.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.avatar("Ada Lovelace").small();
    /// # });
    /// ```
    pub fn small(self) -> Self {
        let size = self.ui.ctx.theme.control_height_sm;
        self.with(|a| a.size = size)
    }

    /// The large size, as high as a large control.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.avatar("Ada Lovelace").large();
    /// # });
    /// ```
    pub fn large(self) -> Self {
        let size = self.ui.ctx.theme.control_height_lg;
        self.with(|a| a.size = size)
    }

    /// The diameter, by default the height of a control.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.avatar("Ada Lovelace").size(64);
    /// # });
    /// ```
    pub fn size(self, size: impl Length) -> Self {
        let size = size.px().max(1.0);
        self.with(|a| a.size = size)
    }

    /// The disc color behind the initials while there is no [`image`](Self::image), such as the
    /// user's identity color; the initials are drawn in a shade of its hue that stays readable.
    ///
    /// `DisCometix` patch: gpui's avatars place initials on the user's identity color. The default
    /// stays the theme's muted fill, so avatars without it look as before.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Color;
    /// # cpui::doctest::show(move |ui| {
    /// ui.avatar("Ada Lovelace").placeholder_color(Color::hex(0x2563eb));
    /// # });
    /// ```
    pub fn placeholder_color(self, color: Color) -> Self {
        self.with(|a| a.placeholder = Some(color))
    }
}

/// The ink of the initials on a placeholder disc: a shade of the disc's own hue, dark on light
/// discs and light on dark ones, as gpui-component's identity colors are.
fn ink_on(disc: Color) -> Color {
    let (lightness, a, b) = oklab(disc);
    let hue = b.atan2(a).to_degrees();
    // Identity discs come light in the light theme and dark in the dark one (L 0.97 and 0.30).
    let (lightness, chroma) = if lightness > 0.6 {
        (0.50, 0.145)
    } else {
        (0.82, 0.11)
    };
    oklch(lightness, chroma, hue)
}

/// An sRGB channel (0–1) in linear light.
fn linear(channel: f32) -> f32 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

/// `color` in Oklab: lightness, and the a and b axes.
fn oklab(color: Color) -> (f32, f32, f32) {
    let (r, g, b) = (linear(color.r), linear(color.g), linear(color.b));
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    (
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    )
}

/// The sRGB color of `OkLCH` `lightness`, `chroma` and `hue` (degrees), clipped to the gamut.
fn oklch(lightness: f32, chroma: f32, hue: f32) -> Color {
    let hue = hue.to_radians();
    let (a, b) = (chroma * hue.cos(), chroma * hue.sin());
    let l_ = lightness + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = lightness - 0.105_561_346 * a - 0.063_854_17 * b;
    let s_ = lightness - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l, m, s) = (l_ * l_ * l_, m_ * m_ * m_, s_ * s_ * s_);
    let channel = |linear: f32| {
        let srgb = if linear <= 0.0031308 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        srgb.clamp(0.0, 1.0)
    };
    Color {
        r: channel(4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s),
        g: channel(-1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s),
        b: channel(-0.0041960863 * l - 0.703_418_6 * m + 1.707_614_7 * s),
        a: 1.0,
    }
}

/// The initials of `name`, as [`Ui::avatar`] describes them.
fn initials(name: &str) -> (Option<char>, Option<char>) {
    let name = name.trim();
    // Family name first, and people go by the given name, often two characters.
    if !name.is_empty() && name.chars().all(han_or_hangul) {
        let mut back = name.chars().rev();
        let (last, before) = (back.next(), back.next());
        return match before {
            Some(before) => (Some(before), last),
            None => (last, None),
        };
    }
    let mut words = name.split_whitespace().filter_map(|word| word.chars().next());
    (words.next(), words.next())
}

/// Chinese characters and Korean syllables.
fn han_or_hangul(c: char) -> bool {
    matches!(c as u32,
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x3134F
        | 0xAC00..=0xD7A3)
}

/// Writes the initials in capitals, without building a string.
struct Initials((Option<char>, Option<char>));

impl Display for Initials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (first, second) = self.0;
        for letter in first.into_iter().chain(second) {
            write!(f, "{}", letter.to_uppercase())?;
        }
        Ok(())
    }
}

/// `source` as a `side` × `side` circle: its middle square scaled down, and clear outside the
/// circle with a soft edge. Pictures are drawn without smoothing, so this is made at the size
/// it is shown.
fn circle(source: &Bitmap, side: u32) -> Option<Bitmap> {
    let (width, height) = source.size();
    if width == 0 || height == 0 || side == 0 {
        return None;
    }
    let rgba = source.rgba();
    let crop = width.min(height);
    let (left, top) = ((width - crop) / 2, (height - crop) / 2);
    let step = crop as f32 / side as f32;
    let radius = side as f32 / 2.0;
    // The source pixels under pixel `at` of a row or column.
    let span = |at: u32| {
        let from = (at as f32 * step) as u32;
        let to = (((at + 1) as f32 * step).ceil() as u32).clamp(from + 1, crop);
        from.min(crop - 1)..to
    };
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        let rows = span(y);
        for x in 0..side {
            // The source pixels under this one, averaged.
            let (mut sum, mut count) = ([0u32; 4], 0u32);
            for sy in rows.clone() {
                for sx in span(x) {
                    let at = (((top + sy) * width + left + sx) * 4) as usize;
                    for (total, &byte) in sum.iter_mut().zip(&rgba[at..at + 4]) {
                        *total += u32::from(byte);
                    }
                    count += 1;
                }
            }
            let (dx, dy) = (x as f32 + 0.5 - radius, y as f32 + 0.5 - radius);
            let inside = (radius - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            let pixel = sum.map(|total| total / count.max(1));
            out.extend([pixel[0] as u8, pixel[1] as u8, pixel[2] as u8]);
            out.push((pixel[3] as f32 * inside) as u8);
        }
    }
    Bitmap::from_rgba(side, side, out)
}

/// A circle `size` across, its content centered.
fn disc(size: f32) -> Style {
    Style::row().w(size).h(size).center().rounded(9999)
}

/// `DisCometix` patch: the 1px border of an avatar with an identity-colored placeholder, as
/// gpui-component's `IdentityColor` draws it: a shade of the identity hue, light in the light
/// theme and dark in the dark one.
fn identity_border(t: &Theme, disc: Color) -> Color {
    let (_, a, b) = oklab(disc);
    let hue = b.atan2(a).to_degrees();
    if t.is_dark() {
        oklch(0.36, 0.06, hue)
    } else {
        oklch(0.89, 0.05, hue)
    }
}

impl Widget for Avatar<'_> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let id = ui.next_id(Kind::Image);
        let response = ui.respond(id);
        let t = ui.ctx.theme;
        let size = self.size;
        // In a group: counted, shown only up to the group's limit, and ringed.
        let grouped = ui.avatars.as_mut().map(|group| {
            group.count += 1;
            group.size = size;
            group.first.get_or_insert(size);
            group.count <= group.max
        });
        if grouped == Some(false) {
            return response;
        }
        let outer = match grouped {
            Some(_) => disc(size + 2.0 * RING).bg(t.background),
            None => disc(size),
        };
        let node = ui.open(outer, Content::Box);
        ui.ctx.widgets.push((id, node));
        let picture = self.image.and_then(|source| {
            let side = (size * ui.renderer.scale()).round().max(1.0) as u32;
            // Made once for this picture at this size. Keeping the source keeps its address,
            // which tells pictures apart, from being reused by another.
            type Kept = Option<(Bitmap, u32, Bitmap)>;
            ui.local_mut(
                (id, "avatar"),
                || None,
                |kept: &mut Kept| {
                    let stale = |(of, at, _): &(Bitmap, u32, Bitmap)| {
                        of.key() != source.key() || *at != side
                    };
                    if kept.as_ref().is_none_or(stale) {
                        *kept = circle(source, side).map(|round| (source.clone(), side, round));
                    }
                    kept.as_ref().map(|(_, _, round)| round.clone())
                },
            )
        });
        // DisCometix patch: a hue-tinted 1px ring for initials on an identity color (the
        // placeholder API's companion look); avatars without one stay borderless as before.
        let inner = match (self.placeholder, self.image) {
            (Some(identity), None) => disc(size).border(1, identity_border(&t, identity)),
            _ => disc(size),
        };
        match picture {
            Some(round) => {
                ui.leaf(inner, (size, size), Content::Image(round));
            }
            None => {
                let (fill, ink) = match self.placeholder {
                    Some(color) => (color, ink_on(color)),
                    None => (t.muted, t.muted_foreground),
                };
                ui.open(inner.bg(fill), Content::Box);
                let name = &ui.ctx.strings[self.name.start as usize..self.name.end as usize];
                let letters = Initials(initials(name));
                let text = ui.text(letters).text_size(size * 0.4).font_medium();
                text.text_color(ink);
                ui.ctx.tree.close();
            }
        }
        ui.ctx.tree.close();
        ui.describe(id, node, accesskit::Role::Image).label = self.name;
        response
    }
}

/// A group of avatars being declared, created by [`Ui::avatar_group`].
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// ui.avatar_group().children(|ui| {
///     ui.avatar("Ada Lovelace");
///     ui.avatar("Grace Hopper");
/// });
/// # });
/// ```
#[must_use = "a group is declared by `children`"]
pub struct AvatarGroup<'u, 'a> {
    ui: &'u mut Ui<'a>,
    max: usize,
}

impl<'a> AvatarGroup<'_, 'a> {
    /// Shows at most `max` avatars, and counts the rest in one more, as "+3".
    ///
    /// # Examples
    ///
    /// ```
    /// # let people = ["Ada Lovelace", "Grace Hopper", "Alan Turing", "Edsger Dijkstra"];
    /// # cpui::doctest::show(move |ui| {
    /// ui.avatar_group().max(3).children(|ui| {
    ///     for name in people {
    ///         ui.avatar(name);
    ///     }
    /// });
    /// # });
    /// ```
    pub fn max(mut self, max: usize) -> Self {
        self.max = max;
        self
    }

    /// Declares the avatars with `f`. Anything else declared there sits among them.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.avatar_group().children(|ui| {
    ///     ui.avatar("Ada Lovelace").small();
    ///     ui.avatar("Grace Hopper").small();
    /// });
    /// # });
    /// ```
    pub fn children<R>(self, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        let ui = self.ui;
        let t = ui.ctx.theme;
        let row = ui.open(Style::row(), Content::Box);
        let group = Grouped {
            max: self.max,
            count: 0,
            size: t.control_height,
            first: None,
        };
        let outer = ui.avatars.replace(group);
        let result = f(ui);
        let group = std::mem::replace(&mut ui.avatars, outer).unwrap_or(group);
        // Known only once the avatars are declared; sizes in one group are meant to be equal.
        let overlap = group.first.unwrap_or(group.size) * OVERLAP;
        ui.ctx.tree.nodes[row as usize].style.gap = -overlap;
        let rest = group.count.saturating_sub(group.max);
        if rest > 0 {
            let size = group.size;
            ui.open(disc(size + 2.0 * RING).bg(t.background), Content::Box);
            ui.open(disc(size).bg(t.muted), Content::Box);
            let text = ui.text(format_args!("+{rest}")).text_size(size * 0.36).font_medium();
            text.text_color(t.muted_foreground);
            ui.ctx.tree.close();
            ui.ctx.tree.close();
        }
        ui.ctx.tree.close();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_border_keeps_the_hue_and_gpui_lightness() {
        let light = oklch(0.97, 0.032, 120.0);
        let dark = oklch(0.30, 0.05, 120.0);
        for (disc, theme, lightness) in [(light, Theme::light(), 0.89), (dark, Theme::dark(), 0.36)]
        {
            let (l, a, b) = oklab(identity_border(&theme, disc));
            assert!((l - lightness).abs() < 0.02);
            // Clipping to the sRGB gamut shifts the hue a little.
            assert!((b.atan2(a).to_degrees() - 120.0).abs() < 3.0);
        }
    }

    #[test]
    fn ink_shades_the_disc_hue_for_contrast() {
        let light = oklch(0.97, 0.032, 120.0);
        let dark = oklch(0.30, 0.05, 120.0);
        let luma = |c: Color| 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
        assert!(luma(ink_on(light)) < luma(light));
        assert!(luma(ink_on(dark)) > luma(dark));
        // The same hue comes through; clipping to the sRGB gamut shifts it a little.
        let (_, a, b) = oklab(ink_on(light));
        assert!((b.atan2(a).to_degrees() - 120.0).abs() < 3.0);
    }
}
