//! Progress ring: a progress bar bent into a circle.

use std::f32::consts::{PI, TAU};

use cpui_render::{LineCap, Path, StrokeStyle};

use super::{Element, Kind, Response, Ui, Widget};
use crate::style::Length;

/// The width of the line, as a share of the ring's size.
const LINE: f32 = 0.125;
/// The part of a ring of unknown length that turns, and how long a turn takes.
const SWEEP: f32 = 0.25;
const TURN_SECONDS: f32 = 1.0;

/// A progress ring made by [`Ui::progress_ring`], set up through [`Element`].
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// ui.progress_ring(0.62).size(48).tooltip("62% uploaded");
/// # });
/// ```
#[derive(Debug, Clone, Copy)]
pub struct ProgressRing {
    /// `None` while the length of the work is unknown.
    fraction: Option<f64>,
    size: f32,
}

impl<'a> Ui<'a> {
    /// A ring filled clockwise from the top up to `fraction` (0–1), for where a
    /// [`progress`](Ui::progress) bar has no room: in a list row, or around a number. With `None`,
    /// for work of unknown length, a part of it keeps turning.
    ///
    /// # Examples
    ///
    /// ```
    /// # let (done, total) = (3, 8);
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().gap(8).children(|ui| {
    ///     ui.progress_ring(done as f64 / total as f64);
    ///     ui.text(format_args!("{done} of {total} files"));
    /// });
    /// # });
    /// ```
    ///
    /// A stack puts text in the middle:
    ///
    /// ```
    /// # use cpui::Style;
    /// # cpui::doctest::show(move |ui| {
    /// ui.container(Style::stack().center()).children(|ui| {
    ///     ui.progress_ring(0.62).size(64);
    ///     ui.text("62%").text_sm();
    /// });
    /// # });
    /// ```
    pub fn progress_ring(
        &mut self,
        fraction: impl Into<Option<f64>>,
    ) -> Element<'_, 'a, ProgressRing> {
        let fraction = fraction.into().map(|fraction| match fraction.is_nan() {
            true => 0.0,
            false => fraction.clamp(0.0, 1.0),
        });
        let size = self.ctx.theme.font_size + 6.0;
        Element::new(self, ProgressRing { fraction, size })
    }
}

impl Element<'_, '_, ProgressRing> {
    /// The width and height in logical pixels. The line grows with it.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.progress_ring(0.25).size(64);
    /// # });
    /// ```
    pub fn size(self, size: impl Length) -> Self {
        self.with(|ring| ring.size = size.px().max(0.0))
    }
}

impl Widget for ProgressRing {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let ProgressRing { fraction, size } = self;
        let id = ui.peek_id(Kind::Canvas);
        // Eases to a new value, from nothing once the length is known.
        let filled = ui.ctx.animate(id, 0, fraction.unwrap_or(0.0) as f32);
        // Where the filled part starts, in turns from the top, and how much of a turn it is.
        let (start, part) = match fraction {
            Some(_) => (0.0, filled),
            None => {
                let elapsed = ui.ctx.now().saturating_duration_since(ui.ctx.epoch).as_secs_f32();
                ui.ctx.repaint = true;
                ((elapsed / TURN_SECONDS).fract(), SWEEP)
            }
        };
        // Kept from frame to frame, so that a ring at rest allocates nothing.
        let mut path = ui.local_mut((id, "arc"), Path::new, std::mem::take);
        let response = ui.canvas(size, size).decoration().paint(|p| {
            let theme = *p.theme();
            let line = (size * LINE).max(1.5);
            let (center, radius) = ((size / 2.0, size / 2.0), (size - line) / 2.0);
            if radius <= 0.0 {
                return;
            }
            p.circle(center, radius, line, theme.muted);
            if part >= 1.0 {
                p.circle(center, radius, line, theme.accent);
            } else if part > 0.0 {
                let from = start * TAU - PI / 2.0;
                path.clear();
                path.arc(center, radius, from, from + part * TAU);
                p.stroke_path(
                    &path,
                    StrokeStyle::new(line).cap(LineCap::Round),
                    theme.accent,
                );
            }
        });
        ui.local_mut((id, "arc"), Path::new, |kept| *kept = path);
        if let Some(&(id, node)) = ui.ctx.widgets.last() {
            let access = ui.describe(id, node, accesskit::Role::ProgressIndicator);
            access.numeric = fraction.map(|fraction| (fraction, 0.0, 1.0, None));
        }
        response
    }
}
