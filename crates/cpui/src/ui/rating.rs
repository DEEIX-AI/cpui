//! Rating: a row of stars to choose how many.

use std::f32::consts::{PI, TAU};

use cpui_render::{FillRule, Path};

use super::{Element, Kind, Response, Size, Ui, Widget};
use crate::input::{Key, KeySet};

const KEYS: KeySet = KeySet::of(&[
    Key::Left,
    Key::Right,
    Key::Up,
    Key::Down,
    Key::Home,
    Key::End,
]);

/// The radius of a star's inner corners, as a share of its points'.
const INNER: f32 = 0.46;

/// A rating made by [`Ui::rating`], set up through [`Element`].
///
/// # Examples
///
/// ```
/// # let mut stars = 4;
/// # cpui::doctest::show(move |ui| {
/// ui.rating(&mut stars).clearable().aria_label("Your rating");
/// # });
/// ```
#[derive(Debug)]
pub struct Rating<'v> {
    value: &'v mut u8,
    max: u8,
    size: Size,
    clearable: bool,
    read_only: bool,
}

impl<'a> Ui<'a> {
    /// A row of five stars, `value` of them filled. 0 means not rated yet.
    ///
    /// Clicking a star rates with that many. Focused, the arrow keys add or take away one star,
    /// Home goes to one and End to all. A value above the number of stars shows them all, and is
    /// written only when the user changes it.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut stars = 0;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.rating(&mut stars).changed() {
    ///     // Save the new rating.
    /// }
    /// # });
    /// ```
    pub fn rating<'u>(&'u mut self, value: &'u mut u8) -> Element<'u, 'a, Rating<'u>> {
        let rating = Rating {
            value,
            max: 5,
            size: Size::Medium,
            clearable: false,
            read_only: false,
        };
        Element::new(self, rating)
    }
}

impl Element<'_, '_, Rating<'_>> {
    /// How many stars there are, at least one.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut score = 7;
    /// # cpui::doctest::show(move |ui| {
    /// ui.rating(&mut score).max(10);
    /// # });
    /// ```
    pub fn max(self, stars: u8) -> Self {
        self.with(|r| r.max = stars.max(1))
    }

    /// Lets the user take the rating back to 0, by clicking the last filled star again or with
    /// the arrow keys.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut stars = 3;
    /// # cpui::doctest::show(move |ui| {
    /// ui.rating(&mut stars).clearable();
    /// # });
    /// ```
    pub fn clearable(self) -> Self {
        self.with(|r| r.clearable = true)
    }

    /// Shows the stars without letting the user change them, as beside someone else's review.
    /// Unlike a disabled rating it is not dimmed.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.rating(&mut 4).read_only().small();
    /// # });
    /// ```
    pub fn read_only(self) -> Self {
        self.with(|r| r.read_only = true)
    }

    /// Small stars.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut stars = 3;
    /// # cpui::doctest::show(move |ui| {
    /// ui.rating(&mut stars).small();
    /// # });
    /// ```
    pub fn small(self) -> Self {
        self.with(|r| r.size = Size::Small)
    }

    /// Large stars.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut stars = 3;
    /// # cpui::doctest::show(move |ui| {
    /// ui.rating(&mut stars).large();
    /// # });
    /// ```
    pub fn large(self) -> Self {
        self.with(|r| r.size = Size::Large)
    }
}

/// Makes `path` a star with its points `radius` from the middle at `center`.
fn star(path: &mut Path, center: (f32, f32), radius: f32) {
    path.clear();
    for corner in 0..10_u8 {
        let r = if corner % 2 == 0 {
            radius
        } else {
            radius * INNER
        };
        let (sin, cos) = (f32::from(corner) / 10.0 * TAU - PI / 2.0).sin_cos();
        let (x, y) = (center.0 + r * cos, center.1 + r * sin);
        if corner == 0 {
            path.move_to(x, y);
        } else {
            path.line_to(x, y);
        }
    }
    path.close();
}

impl Widget for Rating<'_> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let Rating {
            value: target,
            max,
            size,
            clearable,
            read_only,
        } = self;
        let disabled = ui.disabled;
        let live = !disabled && !read_only;
        let t = ui.ctx.theme;
        // The pointer sets the value before the stars are drawn.
        let id = ui.peek_id(Kind::Canvas);
        let before = ui.respond(id);
        let (focused, ring) = match read_only {
            true => (false, 0.0),
            false => ui.take_focus(id, KEYS),
        };
        let previous = *target;
        let mut value = previous;
        let least = u8::from(!clearable);
        if focused {
            for &key in ui.ctx.input.widget_keys() {
                value = match key {
                    Key::Right | Key::Up => value.saturating_add(1).min(max),
                    // Not yet rated, there is nothing to take away.
                    Key::Left | Key::Down if value > least => (value.min(max) - 1).max(least),
                    Key::Home => 1,
                    Key::End => max,
                    _ => continue,
                };
            }
        }
        // Each star has a slot, with its share of the gaps, so that there is none to miss.
        let height = size.height(&t);
        let slot = (size.font(&t) + 8.0).round();
        let radius = slot / 2.0 - 2.0;
        let pointed = live.then(|| ui.ctx.local_pointer_for(id)).flatten().map(|(x, _)| {
            let left = ui.ctx.local_rect_of(id).unwrap_or(before.last_rect).x;
            ((x - left) / slot).floor().clamp(0.0, f32::from(max - 1)) as u8 + 1
        });
        if before.clicked
            && let Some(n) = pointed
        {
            value = if clearable && n == value { 0 } else { n };
        }
        // Under the pointer, the stars a click would fill.
        let shown = match pointed {
            Some(n) if before.hovered && !before.clicked => n,
            _ => value,
        };
        let mut path = ui.local_mut((id, "star"), Path::new, std::mem::take);
        let canvas = ui.canvas(slot * f32::from(max), height).rounded(t.radius_sm);
        let canvas = if live {
            canvas
        } else {
            canvas.pointer_events_none()
        };
        let mut response = canvas.paint(|p| {
            let theme = *p.theme();
            let (w, h) = (slot * f32::from(max), height);
            if ring > 0.0 {
                let color = theme.ring.alpha(theme.ring.a * ring);
                p.rounded(
                    cpui_render::Rect::new(0.0, 0.0, w, h),
                    theme.radius_sm,
                    color,
                );
            }
            let faded = if disabled {
                theme.disabled_opacity
            } else {
                1.0
            };
            for i in 0..max {
                star(&mut path, (slot * (f32::from(i) + 0.5), h / 2.0), radius);
                let color = if i < shown {
                    theme.warning
                } else {
                    theme.border_strong
                };
                p.fill_path(&path, FillRule::NonZero, color.alpha(color.a * faded));
            }
        });
        ui.local_mut((id, "star"), Path::new, |kept| *kept = path);
        if let Some(&(_, node)) = ui.ctx.widgets.last() {
            let role = match read_only {
                true => accesskit::Role::Meter,
                false => accesskit::Role::Slider,
            };
            if !read_only {
                ui.focus_order(id, node);
            }
            let access = ui.describe(id, node, role);
            access.numeric = Some((f64::from(value), 0.0, f64::from(max), Some(1.0)));
            access.disabled = disabled;
        }
        response.changed = value != previous;
        if response.changed {
            *target = value;
        }
        response
    }
}
