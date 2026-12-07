//! Virtual list: only visible rows are built, laid out and drawn.

pub(crate) mod heights;

use super::scroll::{ScrollSetup, Scrollbar};
use super::{Kind, Response, Ui};
use crate::context::scroll_px;
use crate::element::Content;
use crate::id::Id;
use crate::style::{Align, Length, Sizing, Style};
use heights::VariableListPass;

/// The least scroll from `offset` that shows `[top, top + height]`, or `top` if taller than
/// `viewport`. The layout clamps it to the end.
pub(crate) fn row_offset_range(offset: f32, viewport: f32, top: f32, height: f32) -> f32 {
    let lowest = top + height - viewport;
    offset.max(lowest).min(top)
}

/// The least scroll from `offset` that shows the whole of row `row`, or its top if it is taller
/// than `viewport`; a row past the end is the last. The layout clamps it to the end.
fn row_offset(offset: f32, viewport: f32, row: usize, row_height: f32, count: usize) -> f32 {
    let top = row.min(count.saturating_sub(1)) as f32 * row_height;
    row_offset_range(offset, viewport, top, row_height)
}

/// Rows of one height in any scroll area, of which only those near view are built; the others
/// leave their space. Created by [`Ui::begin_culled`].
pub(crate) struct Culled {
    id: Id,
    node: u32,
    window: (f32, f32),
    row_height: f32,
    next: usize,
    skipped: usize,
}

impl<'a> Ui<'a> {
    /// The part of `id`'s height to build rows in: last pass's visible part and a screen's
    /// height on each side, or the window's height before it was laid out. A pass whose visible
    /// part leaves it is rebuilt.
    pub(crate) fn cull_window(&self, id: Id) -> (f32, f32) {
        match self.ctx.rects_of(id) {
            Some((visible, full)) if visible.h > 0.0 => {
                let top = visible.y - full.y;
                let margin = self.renderer.logical_size().1;
                (top - margin, top + visible.h + margin)
            }
            Some(_) => (0.0, 0.0),
            None => (0.0, self.renderer.logical_size().1),
        }
    }

    /// Opens a column of rows `row_height` tall, identified by `id`, for [`Ui::culled_row`].
    pub(crate) fn begin_culled(&mut self, id: Id, row_height: f32) -> Culled {
        let window = self.cull_window(id);
        let node = self.open(Style::column().w_fill(), Content::Box);
        Culled {
            id,
            node,
            window,
            row_height,
            next: 0,
            skipped: 0,
        }
    }

    /// Whether to build the next row: it is near view, or `keep`. The space of the rows not
    /// built before it is placed first.
    pub(crate) fn culled_row(&mut self, rows: &mut Culled, keep: bool) -> bool {
        let top = rows.next as f32 * rows.row_height;
        rows.next += 1;
        if keep || (top + rows.row_height > rows.window.0 && top < rows.window.1) {
            self.culled_gap(rows);
            true
        } else {
            rows.skipped += 1;
            false
        }
    }

    /// Gives the item just described its index among all, built or not.
    pub(crate) fn set_position(&mut self, index: usize) {
        if let Some(access) = self.ctx.access.last_mut() {
            access.position_in_set = Some(index);
        }
    }

    /// Gives the container just described the number of its items, built or not.
    pub(crate) fn set_size(&mut self, count: usize) {
        if let Some(access) = self.ctx.access.last_mut() {
            access.size_of_set = Some(count);
        }
    }

    pub(crate) fn end_culled(&mut self, mut rows: Culled) {
        self.culled_gap(&mut rows);
        self.ctx.tree.close();
        let Culled {
            id, node, window, ..
        } = rows;
        self.ctx.culled.push((id, node, window.0, window.1));
    }

    fn culled_gap(&mut self, rows: &mut Culled) {
        let h = std::mem::take(&mut rows.skipped) as f32 * rows.row_height;
        if h > 0.0 {
            self.leaf(Style::default().w_fill().h(h), (0.0, 0.0), Content::Box);
        }
    }

    /// A virtual list of `count` rows of equal height. [`List::show`] declares the visible rows.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(100_000).row_height(28).fill().show(|ui, row| {
    ///     ui.text(format_args!("Row {}", row + 1));
    /// });
    /// # });
    /// ```
    pub fn list(&mut self, count: usize) -> List<'_, 'a> {
        let row_height = self.ctx.theme.row_height;
        List {
            ui: self,
            count,
            row_height,
            variable: false,
            style: Style::column().w_fill(),
            stick_to_end: false,
            setup: ScrollSetup::default(),
        }
    }

    /// Scrolls the list of `list`, the result of [`List::show`] this or the previous frame, just
    /// enough to show row `row`: to its top if the row is above, to its bottom if below, and to
    /// its top if it is taller than the view.
    ///
    /// Takes effect this frame, and the rows far from the view are still not declared. A row past
    /// the end shows the last row. A row already shown asks for nothing, so calling this every
    /// frame to keep a selected row in view lets the window idle.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut jump = Some(90_000);
    /// # cpui::doctest::show(move |ui| {
    /// let list = ui.list(100_000).row_height(24).h(240).show(|ui, row| {
    ///     ui.text(format_args!("Row {row}"));
    /// });
    /// if let Some(row) = jump.take() {
    ///     ui.scroll_to_row(&list, row);
    /// }
    /// # });
    /// ```
    pub fn scroll_to_row(&mut self, list: &Response, row: usize) {
        if let Some(state) = self.ctx.scroll.get(&list.id)
            && state.viewport > 0.0
        {
            if let Some(vh) = self.ctx.list_heights.get(&list.id)
                && vh.count() > 0
            {
                let idx = row.min(vh.count() - 1);
                let target = row_offset_range(
                    state.offset,
                    state.viewport,
                    vh.offset_of(idx),
                    vh.height(idx),
                );
                if target == state.offset && vh.is_measured(idx) {
                    return;
                }
            } else if state.row > 0.0 {
                let count = (state.extent / state.row).round() as usize;
                if row_offset(state.offset, state.viewport, row, state.row, count) == state.offset {
                    return;
                }
            }
        }
        let requests = &mut self.ctx.row_requests;
        match requests.iter_mut().find(|(id, _)| *id == list.id) {
            Some(request) => request.1 = row,
            None => requests.push((list.id, row)),
        }
        self.ctx.relayout = true;
    }

    /// Calls `row` for visible rows only, keyed by index. With `hit`, the list takes the pointer
    /// below its rows. Returns the list's id and the start of the row widgets in `widgets`.
    pub(crate) fn virtual_list(
        &mut self,
        count: usize,
        row_height: f32,
        style: Style,
        setup: ScrollSetup,
        hit: bool,
        mut row: impl FnMut(&mut Ui<'a>, usize),
    ) -> (Id, usize) {
        let id = self.next_id(Kind::List);
        if let Some(snap) = setup.snap {
            self.ctx.snaps.push((id, snap));
        }
        let fallback = self.renderer.logical_size().1;
        if let Some(at) = self.ctx.row_requests.iter().position(|&(list, _)| list == id) {
            let (_, index) = self.ctx.row_requests.swap_remove(at);
            let state = self.ctx.scroll.entry(id).or_default();
            let viewport = if state.viewport > 0.0 {
                state.viewport
            } else {
                fallback
            };
            let offset = row_offset(state.offset, viewport, index, row_height, count);
            // A fling or wheel glide would carry it off.
            if offset != state.offset {
                state.offset = offset;
                self.ctx.stop_scrolling(id);
            }
        }
        self.ctx.scroll.entry(id).or_default().row = row_height;
        let state = self.scroll_state(id, false);
        let (offset, viewport) = (state.offset, state.viewport);
        let viewport = if viewport > 0.0 { viewport } else { fallback };
        // Negative values and NaN become 0.
        let first = ((offset / row_height).floor() as usize).min(count);
        let last = (((offset + viewport) / row_height).ceil() as usize + 1).min(count);

        let node = self.open(
            Style {
                clip: true,
                gap: 0.0,
                ..setup.make_room(style, true, false)
            },
            Content::Box,
        );
        self.ctx.tree.nodes[node as usize].scroll = (0, scroll_px(offset, self.ctx.scale));
        self.ctx.scrollers.push((id, node, false));
        if hit {
            self.ctx.widgets.push((id, node));
        }
        let widgets = self.ctx.widgets.len();
        self.leaf(
            Style::default().h(first as f32 * row_height),
            (0.0, 0.0),
            Content::Box,
        );
        let single_line = std::mem::replace(&mut self.single_line, true);
        for index in first..last {
            self.open(Style::row().w_fill().h(row_height), Content::Box);
            self.nested(id.with(index), |ui| row(ui, index));
            self.ctx.tree.close();
        }
        self.single_line = single_line;
        self.leaf(
            Style::default().h((count - last) as f32 * row_height),
            (0.0, 0.0),
            Content::Box,
        );
        self.scrollbar(id, state, false, setup.show);
        self.ctx.tree.close();
        (id, widgets)
    }

    /// Variable-height virtual list: measures built rows after layout, caches their heights in an
    /// O(log N) prefix tree, and renders only the visible rows (plus one row overscan on each
    /// side).
    fn variable_list(
        &mut self,
        count: usize,
        estimated_row_height: f32,
        style: Style,
        setup: ScrollSetup,
        hit: bool,
        mut row: impl FnMut(&mut Ui<'a>, usize),
    ) -> (Id, usize) {
        let id = self.next_id(Kind::List);
        if let Some(snap) = setup.snap {
            self.ctx.snaps.push((id, snap));
        }
        let frame = self.ctx.frames;
        let fallback = self.renderer.logical_size().1;
        self.ctx
            .list_heights
            .entry(id)
            .or_default()
            .sync(count, estimated_row_height, frame);

        let mut scrolled_to = None;
        if let Some(at) = self.ctx.row_requests.iter().position(|&(list, _)| list == id) {
            let (_, index) = self.ctx.row_requests.swap_remove(at);
            if count > 0 {
                let idx = index.min(count - 1);
                let (top, h) = {
                    let vh = &self.ctx.list_heights[&id];
                    (vh.offset_of(idx), vh.height(idx))
                };
                let state = self.ctx.scroll.entry(id).or_default();
                let viewport = if state.viewport > 0.0 {
                    state.viewport
                } else {
                    fallback
                };
                let offset = row_offset_range(state.offset, viewport, top, h);
                if offset != state.offset {
                    state.offset = offset;
                    self.ctx.stop_scrolling(id);
                }
                scrolled_to = Some(idx);
            }
        }

        // `row = 0.0` marks variable-height mode so snap and scroll_to_row consult `list_heights`.
        self.ctx.scroll.entry(id).or_default().row = 0.0;
        let state = self.scroll_state(id, false);
        let offset = state.offset;
        let viewport = if state.viewport > 0.0 {
            state.viewport
        } else {
            fallback
        };

        let (first, last, top_spacer, bottom_spacer) = if count == 0 {
            (0, 0, 0.0, 0.0)
        } else {
            let vh = &self.ctx.list_heights[&id];
            let visible_first = vh.row_at(offset).min(count);
            let visible_last = (vh.row_at(offset + viewport) + 1).min(count);
            let mut first = visible_first.saturating_sub(1);
            let mut last = (visible_last + 1).min(count);
            if let Some(target) = scrolled_to {
                first = first.min(target);
                last = last.max((target + 1).min(count));
            }
            let top_h = vh.offset_of(first);
            let bottom_h = (vh.total_height() - vh.offset_of(last)).max(0.0);
            (first, last, top_h, bottom_h)
        };

        let node = self.open(
            Style {
                clip: true,
                gap: 0.0,
                ..setup.make_room(style, true, false)
            },
            Content::Box,
        );
        self.ctx.tree.nodes[node as usize].scroll = (0, scroll_px(offset, self.ctx.scale));
        self.ctx.scrollers.push((id, node, false));
        if hit {
            self.ctx.widgets.push((id, node));
        }
        let widgets = self.ctx.widgets.len();
        if top_spacer > 0.0 {
            self.leaf(Style::default().h(top_spacer), (0.0, 0.0), Content::Box);
        }
        let rows_start = self.ctx.variable_list_rows.len();
        for index in first..last {
            let row_node = self.open(Style::column().w_fill(), Content::Box);
            self.ctx.variable_list_rows.push(row_node);
            self.nested(id.with(index), |ui| row(ui, index));
            self.ctx.tree.close();
        }
        let rows_end = self.ctx.variable_list_rows.len();
        if bottom_spacer > 0.0 {
            self.leaf(Style::default().h(bottom_spacer), (0.0, 0.0), Content::Box);
        }
        self.scrollbar(id, state, false, setup.show);
        self.ctx.tree.close();

        self.ctx.variable_lists.push(VariableListPass {
            id,
            list_node: node,
            first,
            rows: rows_start..rows_end,
            scrolled_to,
            offset,
        });
        (id, widgets)
    }
}

/// A virtual list being declared; created by [`Ui::list`]. It fills its container's width by
/// default.
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// ui.list(1000).row_height(24).h(240).show(|ui, row| {
///     ui.text(format_args!("Line {}", row + 1));
/// });
/// # });
/// ```
#[must_use = "a list is placed by `show`"]
pub struct List<'u, 'a> {
    ui: &'u mut Ui<'a>,
    count: usize,
    row_height: f32,
    variable: bool,
    style: Style,
    stick_to_end: bool,
    setup: ScrollSetup,
}

impl<'a> List<'_, 'a> {
    /// The row height in logical pixels. The default is the theme's row height. Rows hold text,
    /// so the height grows with the window's text size as the theme's heights do.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(100).row_height(20).h(200).show(|ui, row| {
    ///     ui.text(row).text_sm();
    /// });
    /// # });
    /// ```
    pub fn row_height(mut self, height: impl Length) -> Self {
        self.row_height = self.ui.ctx.theme.taller(height.px().max(1.0));
        self.variable = false;
        self
    }

    /// Lets each row take its own laid-out height, using `height` (in logical pixels) as the
    /// estimate for rows not yet measured.
    ///
    /// Unlike [`Self::row_height`], each row is laid out as a full-width column whose text can
    /// wrap across multiple lines. Measured heights are cached per list in an O(log N) prefix
    /// tree and reset automatically when the list's width changes; scrolling upward compensates
    /// for newly measured rows above the viewport so on-screen content stays anchored.
    ///
    /// # Examples
    ///
    /// ```
    /// # let messages = ["Short", "A longer message that wraps onto more than one line"];
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(messages.len()).estimated_row_height(36).h(240).show(|ui, row| {
    ///     ui.text(messages[row]);
    /// });
    /// # });
    /// ```
    pub fn estimated_row_height(mut self, height: impl Length) -> Self {
        self.row_height = self.ui.ctx.theme.taller(height.px().max(1.0));
        self.variable = true;
        self
    }

    /// The width; a plain length is a fixed width.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(100).w(160).h(200).show(|ui, row| {
    ///     ui.text(row);
    /// });
    /// # });
    /// ```
    pub fn w(mut self, width: impl Into<Sizing>) -> Self {
        self.style = self.style.w(width);
        self
    }

    /// The height; a plain length is a fixed height.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(100).h(240).show(|ui, row| {
    ///     ui.text(row);
    /// });
    /// # });
    /// ```
    pub fn h(mut self, height: impl Into<Sizing>) -> Self {
        self.style = self.style.h(height);
        self
    }

    /// Takes the remaining height.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().fill().children(|ui| {
    ///     ui.heading("Log");
    ///     ui.list(500).h_fill().show(|ui, row| {
    ///         ui.text(row);
    ///     });
    /// });
    /// # });
    /// ```
    pub fn h_fill(mut self) -> Self {
        self.style = self.style.h_fill();
        self
    }

    /// Takes the remaining width and height.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(500).fill().show(|ui, row| {
    ///     ui.text(row);
    /// });
    /// # });
    /// ```
    pub fn fill(mut self) -> Self {
        self.style = self.style.fill();
        self
    }

    /// A 1 logical pixel border in the theme's [`border`](crate::Theme::border) color.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(100).h(200).bordered().rounded_md().show(|ui, row| {
    ///     ui.text(row);
    /// });
    /// # });
    /// ```
    pub fn bordered(mut self) -> Self {
        self.style = self.style.border(1, self.ui.ctx.theme.border);
        self
    }

    /// The theme's control [`radius`](crate::Theme::radius).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(100).h(200).bordered().rounded_md().show(|ui, row| {
    ///     ui.text(row);
    /// });
    /// # });
    /// ```
    pub fn rounded_md(mut self) -> Self {
        self.style = self.style.rounded(self.ui.ctx.theme.radius);
        self
    }

    /// Replaces the list's style with `style`.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Style;
    /// # cpui::doctest::show(move |ui| {
    /// let t = ui.theme();
    /// let framed = Style::column().w_fill().h(200).border(1, t.border).rounded(t.radius);
    /// ui.list(50).style(framed).show(|ui, row| {
    ///     ui.text(row);
    /// });
    /// # });
    /// ```
    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    /// Keeps the list at its last row while it is there. Rows added at the end stay in view, as
    /// in a chat or a log, until the user scrolls away, and follow again once they scroll back.
    /// The list starts at its end.
    ///
    /// # Examples
    ///
    /// ```
    /// # let messages = vec!["Started", "Waiting for approval"];
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(messages.len()).h(240).stick_to_end().show(|ui, row| {
    ///     ui.text(messages[row]);
    /// });
    /// # });
    /// ```
    pub fn stick_to_end(mut self) -> Self {
        self.stick_to_end = true;
        self
    }

    /// Sets when the list's scrollbar shows: by default while the pointer is over it and while
    /// it scrolls.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::Scrollbar;
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(500).h(240).scrollbar(Scrollbar::Scroll).show(|ui, row| {
    ///     ui.text(format_args!("Row {}", row + 1));
    /// });
    /// # });
    /// ```
    pub fn scrollbar(mut self, show: Scrollbar) -> Self {
        self.setup.show = show;
        self
    }

    /// Keeps a strip of the list for its scrollbar, so that the bar covers no row, and showing
    /// or hiding it moves nothing: for rows with buttons at their far edge.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(50).h(240).scrollbar_gutter().show(|ui, row| {
    ///     ui.row().w_fill().justify_between().children(|ui| {
    ///         ui.text(format_args!("Process {}", row + 1));
    ///         ui.button("Remove").icon(IconName::Close).icon_only().tooltip("Remove");
    ///     });
    /// });
    /// # });
    /// ```
    pub fn scrollbar_gutter(mut self) -> Self {
        self.setup.gutter = true;
        self
    }

    /// Brings the list to rest with a row's start at its start: once the user stops
    /// scrolling it, it glides to the nearest, as a carousel or a paged list does. Scrolling from
    /// code leaves it where it puts it.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(500).h(240).snap_start().show(|ui, row| {
    ///     ui.text(format_args!("Row {}", row + 1));
    /// });
    /// # });
    /// ```
    pub fn snap_start(mut self) -> Self {
        self.setup.snap = Some(Align::Start);
        self
    }

    /// Brings the list to rest with a row's center at its center: once the user stops
    /// scrolling it, it glides to the nearest, as a carousel or a paged list does. Scrolling from
    /// code leaves it where it puts it.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(500).h(240).snap_center().show(|ui, row| {
    ///     ui.text(format_args!("Row {}", row + 1));
    /// });
    /// # });
    /// ```
    pub fn snap_center(mut self) -> Self {
        self.setup.snap = Some(Align::Center);
        self
    }

    /// Brings the list to rest with a row's end at its end: once the user stops
    /// scrolling it, it glides to the nearest, as a carousel or a paged list does. Scrolling from
    /// code leaves it where it puts it.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.list(500).h(240).snap_end().show(|ui, row| {
    ///     ui.text(format_args!("Row {}", row + 1));
    /// });
    /// # });
    /// ```
    pub fn snap_end(mut self) -> Self {
        self.setup.snap = Some(Align::End);
        self
    }

    /// Places the list and returns its interaction result. `row` is called only for the visible
    /// rows, each keyed by its index. At any scroll position only one screen of rows is built,
    /// laid out and drawn.
    ///
    /// As with containers, the pointer over a widget in a row counts as over the list. Pass the
    /// result to [`Ui::context_menu`] for a context menu on the list.
    ///
    /// # Examples
    ///
    /// ```
    /// # let names = ["Alpha", "Beta", "Gamma"];
    /// # cpui::doctest::show(move |ui| {
    /// let list = ui.list(names.len()).h(120).show(|ui, row| {
    ///     ui.text(names[row]);
    /// });
    /// ui.context_menu(&list).children(|ui| {
    ///     ui.menu_item("Copy all");
    /// });
    /// # });
    /// ```
    pub fn show(self, row: impl FnMut(&mut Ui<'a>, usize)) -> Response {
        let ui = self.ui;
        let live = !ui.disabled;
        let (style, setup) = (self.style, self.setup);
        let (id, widgets) = if self.variable {
            ui.variable_list(self.count, self.row_height, style, setup, live, row)
        } else {
            ui.virtual_list(self.count, self.row_height, style, setup, live, row)
        };
        if self.stick_to_end {
            ui.ctx.sticky.push(id);
        }
        let mut response = ui.respond(id);
        response.hovered = live && ui.within(id, widgets, ui.ctx.hovered());
        response.pressed = live && ui.within(id, widgets, ui.ctx.active.or(ui.ctx.touched));
        response.secondary_clicked = live && ui.within(id, widgets, ui.ctx.secondary);
        response.middle_clicked = live && ui.within(id, widgets, ui.ctx.middle_clicked);
        response
    }
}
