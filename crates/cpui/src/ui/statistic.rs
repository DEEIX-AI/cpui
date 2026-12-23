//! Statistic: one figure of a dashboard with its label, unit and change.

use std::fmt::Display;
use std::ops::Range;

use super::{Element, Kind, Response, Tone, Ui, Widget};
use crate::element::Content;
use crate::style::Style;

/// A statistic made by [`Ui::statistic`], set up through [`Element`].
///
/// # Examples
///
/// ```
/// # use cpui::Tone;
/// # cpui::doctest::show(move |ui| {
/// ui.statistic("Response time", 84).unit("ms").change("-12%", Tone::Success);
/// # });
/// ```
#[derive(Debug, Clone)]
pub struct Statistic {
    label: Range<u32>,
    value: Range<u32>,
    unit: Option<Range<u32>>,
    change: Option<(Range<u32>, Tone)>,
}

impl<'a> Ui<'a> {
    /// A figure in large text under a small muted label, as on a dashboard. A screen reader hears
    /// it as one group named by the label.
    ///
    /// `value` is shown as it is displayed: format numbers the way the figure needs, such as with
    /// thousands separators.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().gap(32).children(|ui| {
    ///     ui.statistic("Active users", "112,893");
    ///     ui.statistic("Conversion", format_args!("{:.1}", 4.27)).unit("%");
    /// });
    /// # });
    /// ```
    pub fn statistic(
        &mut self,
        label: impl Display,
        value: impl Display,
    ) -> Element<'_, 'a, Statistic> {
        let statistic = Statistic {
            label: self.push_text(label),
            value: self.push_text(value),
            unit: None,
            change: None,
        };
        Element::new(self, statistic)
    }
}

impl Element<'_, '_, Statistic> {
    /// Small text after the value: what it is counted in.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.statistic("Free space", 218).unit("GB");
    /// # });
    /// ```
    pub fn unit(mut self, unit: impl Display) -> Self {
        let unit = self.ui.push_text(unit);
        self.spec().unit = Some(unit);
        self
    }

    /// How the value changed, after it in the color of `tone`. Whether a rise is good depends on
    /// the figure, so the tone is given rather than read from the text.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Tone;
    /// # cpui::doctest::show(move |ui| {
    /// ui.statistic("Revenue", "$48,200").change("+8.1%", Tone::Success);
    /// ui.statistic("Error rate", "0.9%").change("+0.4%", Tone::Danger);
    /// # });
    /// ```
    pub fn change(mut self, change: impl Display, tone: Tone) -> Self {
        let change = self.ui.push_text(change);
        self.spec().change = Some((change, tone));
        self
    }
}

impl Widget for Statistic {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let id = ui.next_id(Kind::Container);
        let response = ui.respond(id);
        let t = ui.ctx.theme;
        let node = ui.open(Style::column().gap(t.spacing * 0.5), Content::Box);
        ui.decoration(id, node);
        ui.label_text(
            self.label.clone(),
            t.font_size_sm,
            t.muted_foreground,
            false,
        );
        ui.nested(id, |ui| {
            let row = Style::row().gap(t.spacing * 0.75).items_baseline();
            ui.container(row).children(|ui| {
                let value = ui.text_from(self.value).text_px(t.font_size_title);
                value.text_color(t.foreground).font_bold();
                if let Some(unit) = self.unit {
                    ui.text_from(unit).text_sm().text_color(t.muted_foreground);
                }
                if let Some((change, tone)) = self.change {
                    let color = match tone {
                        Tone::Neutral => t.muted_foreground,
                        _ => tone.colors(&t).1,
                    };
                    ui.text_from(change).text_sm().font_medium().text_color(color);
                }
            });
        });
        ui.ctx.tree.close();
        ui.describe(id, node, accesskit::Role::Group).label = self.label;
        response
    }
}
