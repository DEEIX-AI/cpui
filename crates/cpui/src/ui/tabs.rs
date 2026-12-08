use std::fmt::Display;
use std::ops::Range;

use super::collapsible::REVEAL;
use super::{Element, Kind, Response, Ui, Widget};
use crate::element::Content;
use crate::id::Id;
use crate::input::{Key, KeySet};
use crate::style::Style;
use crate::theme::Theme;

/// A tab bar, declared with [`Ui::tabs`].
///
/// # Examples
///
/// ```
/// # let mut page = 0;
/// # cpui::doctest::show(move |ui| {
/// ui.tabs(&mut page, &[(0, "General"), (1, "Advanced")]).disabled(true);
/// # });
/// ```
#[derive(Debug)]
pub struct Tabs<'v, V, T> {
    value: &'v mut V,
    tabs: &'v [(V, T)],
    line: bool,
    off: (u32, u32),
}

impl<'a> Ui<'a> {
    /// A tab bar choosing one of `tabs`.
    ///
    /// The tab matching `value` is selected; clicking another sets `value`. While focused, Left and
    /// Right switch tabs, and Home and End go to the first and the last. Declare the page content
    /// after it.
    ///
    /// # Examples
    ///
    /// ```
    /// #[derive(PartialEq, Clone, Copy)]
    /// enum Page {
    ///     General,
    ///     Privacy,
    /// }
    /// # let mut page = Page::General;
    /// # cpui::doctest::show(move |ui| {
    /// ui.tabs(&mut page, &[(Page::General, "General"), (Page::Privacy, "Privacy")]);
    /// match page {
    ///     Page::General => ui.text("General settings"),
    ///     Page::Privacy => ui.text("Privacy settings"),
    /// };
    /// # });
    /// ```
    pub fn tabs<'u, V: PartialEq + Clone, T: Display>(
        &'u mut self,
        value: &'u mut V,
        tabs: &'u [(V, T)],
    ) -> Element<'u, 'a, Tabs<'u, V, T>> {
        let tabs = Tabs {
            value,
            tabs,
            line: false,
            off: (0, 0),
        };
        Element::new(self, tabs)
    }
}

impl<V: PartialEq + Clone, T: Display> Element<'_, '_, Tabs<'_, V, T>> {
    /// Disables the tabs of these values: they are dimmed, cannot be pressed, and the arrow
    /// keys pass over them. The app may still show one of them.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut page = 0;
    /// # let signed_out = true;
    /// # cpui::doctest::show(move |ui| {
    /// let tabs = [(0, "General"), (1, "Sync")];
    /// let locked: &[i32] = if signed_out { &[1] } else { &[] };
    /// ui.tabs(&mut page, &tabs).disabled_tabs(locked);
    /// # });
    /// ```
    pub fn disabled_tabs(mut self, values: &[V]) -> Self {
        let mut tabs: &[(V, T)] = &[];
        self = self.with(|t| tabs = t.tabs);
        let off = self.ui.note_off(tabs, values);
        self.with(|t| t.off = off)
    }

    /// The line variant, suited to page headers: no background, a line under the selected tab.
    ///
    /// The default is a raised card.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut page = 0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.tabs(&mut page, &[(0, "Overview"), (1, "Activity"), (2, "Settings")]).line();
    /// # });
    /// ```
    pub fn line(self) -> Self {
        self.with(|t| t.line = true)
    }
}

impl<V: PartialEq + Clone, T: Display> Widget for Tabs<'_, V, T> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let Tabs {
            value,
            tabs,
            line,
            off,
        } = self;
        let id = ui.next_id(Kind::Tabs);
        let disabled = ui.disabled;
        let mut response = ui.respond(id);
        let keys = KeySet::of(&[Key::Left, Key::Right, Key::Home, Key::End]);
        let (focused, ring) = ui.take_focus(id, keys);
        let t = ui.ctx.theme;
        let mut current = tabs.iter().position(|(v, _)| v == value);
        if focused && !tabs.is_empty() {
            let changed;
            let ends = Some((Key::Home, Key::End));
            let keys = (Key::Left, Key::Right);
            (current, changed) = ui.arrow_choice(keys, ends, current, tabs.len(), off);
            response.changed |= changed;
        }
        // The tabs lie over one mark, which slides to the selected tab.
        let pad = if line { 0.0 } else { 3.0 };
        let style = Style::stack().h(t.control_height).p(pad);
        let style = if line {
            style.rounded(t.radius_sm)
        } else {
            style.bg(t.muted).rounded(t.radius)
        };
        let style = style.focus_ring(&t, ring).dimmed(&t, disabled);
        let node = ui.open(style, Content::Box);
        ui.interactive(id, node);
        let mut chosen = None;
        ui.nested(id, |ui| {
            let inset = if line { t.spacing * 1.5 } else { 0.0 };
            let selected =
                current.map(|i| ui.nested(id.with(("key", i)), |ui| ui.peek_id(Kind::Button)));
            let at = selected.and_then(|item| slide(ui, id, item, pad, inset));
            let slides = at.is_some();
            if let Some((x, w, h)) = at {
                let mark = Style::default().w(w);
                let mark = if line {
                    let mark = mark.h(LINE).offset(x, h - LINE);
                    mark.bg(t.foreground).rounded(LINE / 2.0)
                } else {
                    card(&t).w(w).h(h).offset(x, 0)
                };
                let element = if line { Content::Rule } else { Content::Box };
                ui.leaf(mark, (0.0, 0.0), element);
            }
            ui.open(Style::row().h_fill().gap(4).items_stretch(), Content::Box);
            for (i, (_, label)) in tabs.iter().enumerate() {
                let text = ui.push_text(label);
                let look = (Some(i) == current, line, slides);
                let (outer, locked) = (ui.disabled, ui.is_off(off, i));
                ui.disabled |= locked;
                // Dimmed on its own only where the whole list is not.
                if ui.key(i, |ui| tab(ui, text, look, locked && !outer)).clicked {
                    chosen = Some(i);
                }
                ui.disabled = outer;
            }
            ui.ctx.tree.close();
        });
        ui.ctx.tree.close();
        if let Some(i) = chosen {
            response.changed |= Some(i) != current;
            current = Some(i);
        }
        if response.changed
            && let Some(i) = current
        {
            *value = tabs[i].0.clone();
        }
        ui.describe(id, node, accesskit::Role::TabList);
        response
    }
}

const LINE: f32 = 2.0;

/// Where the mark under `item`, the selected item of `list`, goes: its offset from the inside of
/// the list's `pad`, narrowed by `inset` on each side, its width and its height, as laid out last
/// pass, sliding there. `None` before both were laid out.
pub(super) fn slide(
    ui: &mut Ui<'_>,
    list: Id,
    item: Id,
    pad: f32,
    inset: f32,
) -> Option<(f32, f32, f32)> {
    let (outer, rect) = (ui.ctx.full_rect_of(list)?, ui.ctx.full_rect_of(item)?);
    if rect.w <= 0.0 {
        return None;
    }
    let x = ui.ctx.animate_length(list, 2, rect.x - outer.x - pad + inset, REVEAL);
    let w = ui.ctx.animate_length(list, 3, rect.w - 2.0 * inset, REVEAL);
    Some((x, w, rect.h))
}

/// The raised card that marks the selected item on a muted track.
pub(super) fn card(t: &Theme) -> Style {
    Style::default().bg(t.surface).rounded(t.radius_sm).shadow(4, 1, t.shadow)
}

/// One tab. Its own fill or line shows only until the list's mark `slides`: in the first frame,
/// before the tabs are laid out.
fn tab(
    ui: &mut Ui<'_>,
    text: Range<u32>,
    (active, line, slides): (bool, bool, bool),
    dim: bool,
) -> Response {
    let id = ui.next_id(Kind::Button);
    let disabled = ui.disabled;
    let response = ui.respond(id);
    let t = ui.ctx.theme;
    let on = ui.ctx.animate(id, 0, if active { 1.0 } else { 0.0 });
    let hover = ui.ctx.animate(id, 1, if response.hovered { 1.0 } else { 0.0 });
    let mut style = Style::row().px(t.spacing * 1.5).center();
    if line {
        // Equal padding above the line keeps the text centered.
        style = Style::column().px(t.spacing * 1.5).pt(LINE).items_center();
    } else if !slides {
        style = style.rounded(t.radius_sm).bg(t.surface.alpha(on));
        if on > 0.0 {
            style = style.shadow(4, 1, t.shadow.alpha(t.shadow.a * on));
        }
    }
    let node = ui.open(style.dimmed(&t, dim), Content::Box);
    if !disabled {
        ui.ctx.widgets.push((id, node));
    }
    let color = t.muted_foreground.mix(t.foreground, hover).mix(t.foreground, on);
    if line {
        ui.open(Style::row().h_fill().center(), Content::Box);
        ui.text_leaf_range(text.clone(), t.font_size, color, false);
        ui.ctx.tree.close();
        let shown = if slides { 0.0 } else { on };
        let mark = Style::default()
            .w_fill()
            .h(LINE)
            .bg(t.foreground.alpha(shown))
            .rounded(LINE / 2.0);
        ui.leaf(mark, (0.0, 0.0), Content::Rule);
    } else {
        ui.text_leaf_range(text.clone(), t.font_size, color, false);
    }
    ui.ctx.tree.close();
    let access = ui.describe(id, node, accesskit::Role::Tab);
    (access.label, access.selected, access.disabled) = (text, Some(active), disabled);
    response
}
