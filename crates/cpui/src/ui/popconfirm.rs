//! Popconfirm: a question beside the button it guards, answered before the button acts.

use std::fmt::Display;
use std::ops::Range;

use super::{Response, Ui};
use crate::layout::Side;
use crate::style::Align;

/// The panel's width in logical pixels at a text scale of 1.
const WIDTH: f32 = 260.0;

/// A question being declared, created by [`Ui::popconfirm`].
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// let leave = ui.button("Leave").response();
/// if ui.popconfirm(&leave, "Leave the project?").confirm("Leave").confirmed() {
///     // Leave it.
/// }
/// # });
/// ```
#[must_use = "a popconfirm is declared by `confirmed`"]
pub struct Popconfirm<'u, 'a> {
    ui: &'u mut Ui<'a>,
    trigger: Response,
    title: Range<u32>,
    description: Option<Range<u32>>,
    cancel: Range<u32>,
    confirm: Range<u32>,
    danger: bool,
    side: Side,
    align: Align,
}

impl<'a> Ui<'a> {
    /// Asks `title` in a [`popover`](Ui::popover) when `trigger` is clicked, with a button to
    /// cancel and one to confirm. [`confirmed`](Popconfirm::confirmed) shows it and returns true
    /// once, when the user confirms.
    ///
    /// For small actions next to what they change, as in the rows of a list. An
    /// [`alert_dialog`](Ui::alert_dialog) stops the whole window for the large ones.
    ///
    /// Escape, a press outside and the cancel button leave without confirming.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut files = vec!["notes.txt"];
    /// # cpui::doctest::show(move |ui| {
    /// let delete = ui.button("Delete").response();
    /// let ask = ui.popconfirm(&delete, "Delete this file?").confirm("Delete");
    /// if ask.danger().confirmed() {
    ///     files.pop();
    /// }
    /// # });
    /// ```
    pub fn popconfirm(&mut self, trigger: &Response, title: impl Display) -> Popconfirm<'_, 'a> {
        let title = self.push_text(title);
        let locale = self.ctx.locale;
        let cancel = self.push_text(locale.cancel);
        let confirm = self.push_text(locale.ok);
        Popconfirm {
            ui: self,
            trigger: *trigger,
            title,
            description: None,
            cancel,
            confirm,
            danger: false,
            side: Side::Bottom,
            align: Align::Start,
        }
    }
}

impl Popconfirm<'_, '_> {
    /// Text under the question: what will happen.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let clear = ui.button("Clear history").response();
    /// ui.popconfirm(&clear, "Clear the history?")
    ///     .description("Pages stay in your bookmarks.")
    ///     .confirmed();
    /// # });
    /// ```
    pub fn description(mut self, text: impl Display) -> Self {
        self.description = Some(self.ui.push_text(text));
        self
    }

    /// Label of the confirm button; "OK" in the [locale](crate::Locale) by default. Naming the
    /// action reads better.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let end = ui.button("End call").response();
    /// ui.popconfirm(&end, "End the call for everyone?").confirm("End call").confirmed();
    /// # });
    /// ```
    pub fn confirm(mut self, text: impl Display) -> Self {
        self.confirm = self.ui.push_text(text);
        self
    }

    /// Label of the cancel button; "Cancel" in the [locale](crate::Locale) by default.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let stop = ui.button("Stop").response();
    /// ui.popconfirm(&stop, "Stop the upload?").cancel("Keep going").confirmed();
    /// # });
    /// ```
    pub fn cancel(mut self, text: impl Display) -> Self {
        self.cancel = self.ui.push_text(text);
        self
    }

    /// Makes the confirm button red and puts the keyboard on the cancel button at first, for
    /// what cannot be undone.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let delete = ui.button("Delete").response();
    /// ui.popconfirm(&delete, "Delete the account?").confirm("Delete").danger().confirmed();
    /// # });
    /// ```
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// The side of the trigger it opens on, below by default; the opposite one where there is no
    /// room.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Side;
    /// # cpui::doctest::show(move |ui| {
    /// let send = ui.button("Send").response();
    /// ui.popconfirm(&send, "Send without a subject?").side(Side::Top).confirmed();
    /// # });
    /// ```
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    /// Where it sits along that side, its start by default.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Align;
    /// # cpui::doctest::show(move |ui| {
    /// let remove = ui.button("Remove").response();
    /// ui.popconfirm(&remove, "Remove the member?").align(Align::End).confirmed();
    /// # });
    /// ```
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// Shows the question while it is open. Returns true once, when the user confirms.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut draft = String::from("Hello");
    /// # cpui::doctest::show(move |ui| {
    /// let discard = ui.button("Discard").response();
    /// if ui.popconfirm(&discard, "Discard the draft?").confirmed() {
    ///     draft.clear();
    /// }
    /// # });
    /// ```
    pub fn confirmed(self) -> bool {
        let Popconfirm {
            ui,
            trigger,
            title,
            description,
            cancel,
            confirm,
            danger,
            side,
            align,
        } = self;
        let width = ui.ctx.theme.wider(WIDTH);
        let popover = ui.popover(&trigger).side(side).align(align).w(width);
        let described = (accesskit::Role::AlertDialog, title.clone());
        let answer = popover.declare(described, |ui| {
            let gap = ui.ctx.theme.spacing;
            ui.column().w_fill().gap(gap * 0.5).children(|ui| {
                ui.text_from(title).font_medium();
                if let Some(text) = description {
                    ui.text_from(text).text_sm().muted();
                }
            });
            ui.row().w_fill().gap(gap).justify_end().children(|ui| {
                let cancel = ui.button_from(cancel).small().outline().response();
                let confirm = ui.button_from(confirm).small();
                let confirm = confirm.when(danger, |b| b.danger()).when(!danger, |b| b.primary());
                (cancel, confirm.response())
            })
        });
        let asked = (trigger.id, "asked");
        let Some((cancel, confirm)) = answer else {
            ui.local_mut(asked, || false, |asked| *asked = false);
            return false;
        };
        if !ui.local_mut(asked, || false, |asked| std::mem::replace(asked, true)) {
            // The ring shows only if the question was opened from the keyboard.
            ui.ctx.focus = Some(if danger { cancel.id } else { confirm.id });
        }
        if cancel.clicked || confirm.clicked {
            ui.ctx.popups.remove(&trigger.id);
            ui.ctx.focus = Some(trigger.id);
        }
        confirm.clicked
    }
}
