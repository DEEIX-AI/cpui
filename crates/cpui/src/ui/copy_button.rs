//! Copy button: writes a text to the clipboard and shows that it did.

use std::fmt::Display;
use std::ops::Range;
use std::time::Duration;

use super::{Element, IconName, Kind, Response, Size, Ui, Widget};
use crate::platform::Instant;

/// How long the check mark stays after a copy.
const SHOWN: Duration = Duration::from_secs(2);

/// A copy button made by [`Ui::copy_button`], set up through [`Element`].
///
/// # Examples
///
/// ```
/// # let link = "https://example.com/invite/4242";
/// # cpui::doctest::show(move |ui| {
/// ui.copy_button(link).small();
/// # });
/// ```
#[derive(Debug, Clone)]
pub struct CopyButton {
    text: Range<u32>,
    size: Size,
}

impl<'a> Ui<'a> {
    /// A small icon button that writes `text` to the clipboard, to put beside the text: a key, a
    /// link, a command. For two seconds after a click it shows a check mark, and its tooltip and
    /// name change from "Copy" to "Copied" in the [locale](crate::Locale).
    ///
    /// `clicked` reports the copy. For a button with a label, use
    /// [`copy_text`](Ui::copy_text).
    ///
    /// # Examples
    ///
    /// ```
    /// # let command = "cargo add cpui";
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().gap(8).children(|ui| {
    ///     ui.text(command).mono();
    ///     ui.copy_button(command);
    /// });
    /// # });
    /// ```
    pub fn copy_button(&mut self, text: impl Display) -> Element<'_, 'a, CopyButton> {
        let button = CopyButton {
            text: self.push_text(text),
            size: Size::Medium,
        };
        Element::new(self, button)
    }
}

impl Element<'_, '_, CopyButton> {
    /// A small button.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.copy_button("cargo add cpui").small();
    /// # });
    /// ```
    pub fn small(self) -> Self {
        self.with(|b| b.size = Size::Small)
    }

    /// A large button.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.copy_button("cargo add cpui").large();
    /// # });
    /// ```
    pub fn large(self) -> Self {
        self.with(|b| b.size = Size::Large)
    }
}

impl Widget for CopyButton {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let CopyButton { text, size } = self;
        let key = (ui.peek_id(Kind::Button), "copied");
        let now = ui.ctx.now();
        // When the check mark goes.
        let until = ui.local(key, || None::<Instant>).filter(|&until| now < until);
        let locale = ui.locale();
        let (label, icon) = match until {
            Some(_) => (locale.copied, IconName::Check),
            None => (locale.copy, IconName::Copy),
        };
        let button = ui.button(label).icon(icon).icon_only().ghost().control_size(size);
        let response = button.tooltip(label).response();
        let until = match response.clicked {
            true => {
                let text = ui.ctx.strings[text.start as usize..text.end as usize].to_owned();
                ui.copy_text(text);
                Some(now + SHOWN)
            }
            false => until,
        };
        if let Some(until) = until {
            ui.ctx.wake_at(until);
        }
        ui.local_mut(key, || None, |kept| *kept = until);
        response
    }
}
