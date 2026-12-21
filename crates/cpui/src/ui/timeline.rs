//! Timeline: events in the order they happened, such as the history of an order.

use std::fmt::{self, Debug, Display, Formatter};
use std::ops::Range;

use super::{IconSource, Kind, Tone, Ui};
use crate::element::Content;
use crate::style::Style;

/// The space between an event's marker and the line to the next event.
const LINE_GAP: f32 = 4.0;

/// A timeline, declared with [`Ui::timeline`].
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// ui.timeline().children(|timeline| {
///     timeline.item("Created").description("09:14");
///     timeline.item("Deployed").description("09:20");
/// });
/// # });
/// ```
#[must_use = "a timeline is declared by `children`"]
pub struct Timeline<'u, 'a> {
    ui: &'u mut Ui<'a>,
}

/// Declares the events of a [`Timeline`], passed to the closure of [`Timeline::children`].
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// ui.timeline().children(|timeline| {
///     timeline.item("Opened");
///     timeline.item("Closed");
/// });
/// # });
/// ```
pub struct TimelineUi<'u, 'a> {
    ui: &'u mut Ui<'a>,
    /// How many events are declared so far.
    count: usize,
    /// The line and the text column of the last event placed.
    last: Option<(u32, u32)>,
}

/// One event, created by [`TimelineUi::item`] and placed on drop or by
/// [`children`](TimelineItem::children).
///
/// # Examples
///
/// ```
/// # use cpui::Tone;
/// # cpui::doctest::show(move |ui| {
/// ui.timeline().children(|timeline| {
///     timeline.item("Build failed").tone(Tone::Danger).description("2 minutes ago");
/// });
/// # });
/// ```
pub struct TimelineItem<'u, 'a> {
    ui: &'u mut Ui<'a>,
    last: &'u mut Option<(u32, u32)>,
    title: Range<u32>,
    description: Option<Range<u32>>,
    icon: Option<IconSource>,
    tone: Tone,
    /// Its place among the events, from 0.
    index: usize,
    shown: bool,
}

impl Debug for Timeline<'_, '_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("Timeline").finish_non_exhaustive()
    }
}

impl Debug for TimelineUi<'_, '_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimelineUi").field("count", &self.count).finish_non_exhaustive()
    }
}

impl Debug for TimelineItem<'_, '_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimelineItem")
            .field("tone", &self.tone)
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

impl<'a> Ui<'a> {
    /// Events in the order they happened, such as the history of an order, a deploy log or an
    /// activity feed, down a column. Each event has a dot, or an icon, joined by a line to the
    /// next one.
    ///
    /// Screen readers read the events as a list named "Timeline" (translated by the
    /// [locale](crate::Locale)), each by its name and description. The color of an event is not
    /// read: say what it means in its name or description. For the stages of a task, with one
    /// of them current, use [`steps`](Ui::steps).
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::{IconName, Tone};
    /// # cpui::doctest::show(move |ui| {
    /// ui.timeline().children(|timeline| {
    ///     timeline.item("Order placed").description("12 May, 09:14");
    ///     timeline.item("Payment declined").tone(Tone::Danger).description("12 May, 09:15");
    ///     timeline.item("Shipped").icon(IconName::Truck).children(|ui| {
    ///         ui.button("Track parcel").link();
    ///     });
    /// });
    /// # });
    /// ```
    pub fn timeline(&mut self) -> Timeline<'_, 'a> {
        Timeline { ui: self }
    }
}

impl<'a> Timeline<'_, 'a> {
    /// Declares the events with `f`, returning what it returns.
    ///
    /// # Examples
    ///
    /// ```
    /// # let log = [("Started", "09:00"), ("Finished", "09:42")];
    /// # cpui::doctest::show(move |ui| {
    /// ui.timeline().children(|timeline| {
    ///     for (event, time) in log {
    ///         timeline.item(event).description(time);
    ///     }
    /// });
    /// # });
    /// ```
    pub fn children<R>(self, f: impl FnOnce(&mut TimelineUi<'_, 'a>) -> R) -> R {
        let ui = self.ui;
        let label = ui.push_text(ui.ctx.locale.timeline);
        let id = ui.next_id(Kind::Container);
        let node = ui.open(Style::column().w_fill(), Content::Box);
        let (result, count, last) = ui.nested(id, |ui| {
            let mut timeline = TimelineUi {
                ui,
                count: 0,
                last: None,
            };
            let result = f(&mut timeline);
            (result, timeline.count, timeline.last)
        });
        ui.ctx.tree.close();
        // Each event draws the line down to the next and leaves room under it: the last has
        // no next.
        if let Some((line, text)) = last {
            let nodes = &mut ui.ctx.tree.nodes;
            nodes[line as usize].style.background = None;
            nodes[text as usize].style.padding.bottom = 0.0;
        }
        let access = ui.describe(id, node, accesskit::Role::List);
        (access.label, access.size_of_set) = (label, Some(count));
        result
    }
}

impl<'a> TimelineUi<'_, 'a> {
    /// An event named `text`, with a dot in the accent color.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.timeline().children(|timeline| {
    ///     timeline.item("Signed up");
    ///     timeline.item("Invited a teammate");
    /// });
    /// # });
    /// ```
    pub fn item(&mut self, text: impl Display) -> TimelineItem<'_, 'a> {
        let index = self.count;
        self.count += 1;
        let title = self.ui.push_text(text);
        TimelineItem {
            ui: self.ui,
            last: &mut self.last,
            title,
            description: None,
            icon: None,
            tone: Tone::Accent,
            index,
            shown: false,
        }
    }
}

impl<'a> TimelineItem<'_, 'a> {
    /// Muted text under the event's name, such as when it happened.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.timeline().children(|timeline| {
    ///     timeline.item("Backup finished").description("Today, 03:00");
    /// });
    /// # });
    /// ```
    pub fn description(mut self, text: impl Display) -> Self {
        self.description = Some(self.ui.push_text(text));
        self
    }

    /// An icon in place of the dot, in the same color.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// ui.timeline().children(|timeline| {
    ///     timeline.item("Released 1.0").icon(IconName::Rocket);
    /// });
    /// # });
    /// ```
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// The color of the dot or the icon: [`Tone::Accent`] unless set, and the muted color for
    /// [`Tone::Neutral`], as for an event still to come.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Tone;
    /// # cpui::doctest::show(move |ui| {
    /// ui.timeline().children(|timeline| {
    ///     timeline.item("Tests passed").tone(Tone::Success);
    ///     timeline.item("Review").tone(Tone::Neutral);
    /// });
    /// # });
    /// ```
    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// Places the event with the content declared by `f` under its name and description, such
    /// as a comment, a link or a button, and returns the result of `f`.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let undo = ui.timeline().children(|timeline| {
    ///     timeline.item("File deleted").description("Just now").children(|ui| {
    ///         ui.button("Undo").small().clicked()
    ///     })
    /// });
    /// # });
    /// ```
    pub fn children<R>(mut self, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        self.build(f, true)
    }

    /// Without `content`, no room for it under the name.
    fn build<R>(&mut self, f: impl FnOnce(&mut Ui<'a>) -> R, content: bool) -> R {
        self.shown = true;
        let ui = &mut *self.ui;
        let t = ui.ctx.theme;
        let size = t.control_height_sm;
        let glyph = t.font_size_sm + 2.0;
        let dot = (glyph * 0.6).round();
        let color = match self.tone {
            Tone::Neutral => t.muted_foreground,
            Tone::Accent => t.accent,
            Tone::Success => t.success,
            Tone::Warning => t.warning,
            Tone::Danger => t.danger,
        };
        let id = ui.next_id(Kind::Row);
        let node = ui.open(
            Style::row().w_fill().items_start().gap(t.spacing),
            Content::Box,
        );
        // The line down to the next event, from under the marker to above the next event's dot,
        // past the bottom of this one, whose text keeps the events apart.
        let mark = if self.icon.is_some() { glyph } else { dot };
        let rule = Style::default()
            .absolute()
            .left((glyph / 2.0).floor())
            .top(((size + mark) / 2.0).floor() + LINE_GAP)
            .bottom(LINE_GAP - ((size - dot) / 2.0).floor())
            .w(1)
            .bg(t.border);
        let line = ui.leaf(rule, (0.0, 0.0), Content::Rule);
        let (title, description, icon) = (
            self.title.clone(),
            self.description.clone(),
            self.icon.take(),
        );
        let (text, result) = ui.nested(id, |ui| {
            // The marker, level with the middle of the name's line.
            ui.open(Style::row().size(glyph, size).center(), Content::Box);
            match icon {
                Some(icon) => {
                    ui.icon_slot(&icon, glyph, color);
                }
                None => {
                    ui.open(
                        Style::default().size(dot, dot).rounded(dot / 2.0).bg(color),
                        Content::Box,
                    );
                    ui.ctx.tree.close();
                }
            }
            ui.ctx.tree.close();
            let text = ui.open(Style::column().w_fill().pb(t.spacing * 2.0), Content::Box);
            // The item speaks for its name and description, which are not read again.
            let described = ui.ctx.access.len();
            ui.open(
                Style::row().w_fill().min_h(size).items_center(),
                Content::Box,
            );
            ui.text_from(title.clone()).w_fill();
            ui.ctx.tree.close();
            if let Some(description) = description.clone() {
                ui.text_from(description).text_sm().muted().w_fill();
            }
            ui.ctx.access.truncate(described);
            let result = if content {
                ui.open(Style::column().w_fill().pt(t.spacing), Content::Box);
                let result = f(ui);
                ui.ctx.tree.close();
                result
            } else {
                f(ui)
            };
            ui.ctx.tree.close();
            (text, result)
        });
        ui.ctx.tree.close();
        *self.last = Some((line, text));
        let access = ui.describe(id, node, accesskit::Role::ListItem);
        (access.label, access.position_in_set) = (title, Some(self.index));
        if let Some(description) = description {
            access.description = description;
        }
        result
    }
}

impl Drop for TimelineItem<'_, '_> {
    fn drop(&mut self) {
        if !self.shown && !std::thread::panicking() {
            self.build(|_| {}, false);
        }
    }
}
