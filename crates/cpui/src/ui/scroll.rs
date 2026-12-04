//! Scroll areas and scrollbars, shared by `Ui::scroll`, virtual lists, tables and popups.

use super::{Kind, Response, Ui};
use crate::context::{ScrollState, snap_scroll};
use crate::element::Content;
use crate::id::Id;
use crate::layout::Pin;
use crate::style::Style;

use cpui_render::Rect;

/// Logical pixels, as are the two below.
const BAR: f32 = 6.0;
const BAR_INSET: f32 = 2.0;
const BAR_MIN: f32 = 24.0;

/// The state of a scroll area, list or popup list last laid out, as
/// [`Ui::scroll_metrics`] reports it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ScrollMetrics {
    /// Scrolled distance along the axis, in logical pixels.
    pub offset: f32,
    /// Visible length along the axis.
    pub viewport: f32,
    /// Content length along the axis.
    pub extent: f32,
    /// The area's rectangle in the window.
    pub frame: Rect,
}

impl ScrollMetrics {
    /// The longest offset the content allows.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::ScrollMetrics;
    ///
    /// let metrics = ScrollMetrics { offset: 40.0, viewport: 100.0, extent: 300.0, ..Default::default() };
    /// assert_eq!(metrics.max_offset(), 200.0);
    /// ```
    pub fn max_offset(self) -> f32 {
        (self.extent - self.viewport).max(0.0)
    }

    /// How far the area is scrolled, from 0 at the start to 1 at the end.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::ScrollMetrics;
    ///
    /// let metrics = ScrollMetrics { offset: 100.0, viewport: 100.0, extent: 300.0, ..Default::default() };
    /// assert_eq!(metrics.ratio(), 0.5);
    /// ```
    pub fn ratio(self) -> f32 {
        let max = self.max_offset();
        if max > 0.0 {
            (self.offset / max).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// Where the thumb is, whether or not the scrollbar has faded in. The
/// window-edge resize grips give way to it, so a press on the thumb's outer pixels scrolls
/// instead of resizing the window.
pub(crate) fn thumb_rect(state: &ScrollState) -> Option<Rect> {
    let (start, len, _) = thumb_of(state)?;
    let frame = state.frame;
    Some(if state.horizontal {
        Rect::new(
            frame.x + BAR_INSET + start,
            frame.bottom() - BAR_INSET - BAR,
            len,
            BAR,
        )
    } else {
        Rect::new(
            frame.right() - BAR_INSET - BAR,
            frame.y + BAR_INSET + start,
            BAR,
            len,
        )
    })
}

/// The thumb's offset and length and the track length; `None` if the content fits.
fn thumb_of(state: &ScrollState) -> Option<(f32, f32, f32)> {
    let (view, extent) = (state.viewport, state.extent);
    let side = if state.horizontal {
        state.frame.w
    } else {
        state.frame.h
    };
    let track = side - 2.0 * BAR_INSET;
    if extent <= view || view <= 0.0 || track <= 0.0 {
        return None;
    }
    let len = (track * view / extent).max(BAR_MIN).min(track);
    let top = (track - len) * (state.offset / (extent - view)).clamp(0.0, 1.0);
    Some((top, len, track))
}

impl<'a> Ui<'a> {
    /// Returns whether the scroll area or list of `area` shows the end of its content, or all of
    /// it, as of the last layout: for example to offer a way to the newest messages when the
    /// user has scrolled away from them. An area not laid out yet is at its end.
    ///
    /// `area` is the result of [`List::show`](crate::List::show) or, for a scroll area, of
    /// [`Container::children_with_response`](crate::Container::children_with_response).
    ///
    /// # Examples
    ///
    /// ```
    /// # let messages = vec!["Started", "Waiting for approval"];
    /// # cpui::doctest::show(move |ui| {
    /// let list = ui.list(messages.len()).h(240).stick_to_end().show(|ui, row| {
    ///     ui.text(messages[row]);
    /// });
    /// if !ui.is_scrolled_to_end(&list) && ui.button("Newest").clicked() {
    ///     ui.scroll_to_end(&list);
    /// }
    /// # });
    /// ```
    pub fn is_scrolled_to_end(&self, area: &Response) -> bool {
        self.ctx.scroll.get(&area.id).is_none_or(ScrollState::at_end)
    }

    /// Scrolls the scroll area or list of `area` to the end of its content, including content
    /// added this frame. Takes effect this frame. An area that sticks to its end follows again
    /// from there.
    ///
    /// `area` is the result of [`List::show`](crate::List::show) or, for a scroll area, of
    /// [`Container::children_with_response`](crate::Container::children_with_response), this or
    /// the previous frame.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut jump = true;
    /// # cpui::doctest::show(move |ui| {
    /// let (_, log) = ui.scroll().w_fill().h(160).children_with_response(|ui| {
    ///     for n in 1..=50 {
    ///         ui.text(format_args!("Line {n}"));
    ///     }
    /// });
    /// if std::mem::take(&mut jump) {
    ///     ui.scroll_to_end(&log);
    /// }
    /// # });
    /// ```
    pub fn scroll_to_end(&mut self, area: &Response) {
        if !self.ctx.end_requests.contains(&area.id) {
            self.ctx.end_requests.push(area.id);
        }
        self.ctx.relayout = true;
    }

    /// The last layout's scroll state of the area or list `id`, as returned
    /// by [`Response::id`](crate::Response::id) for [`Ui::scroll`] and [`Ui::list`]; `None`
    /// for an id that is not a scroll area, or before it was first laid out.
    ///
    /// Read it to drive something that follows the scroll position, such as a timeline slider
    /// next to the list.
    ///
    /// # Examples
    ///
    /// ```
    /// # let messages = vec!["Started", "Waiting for approval"];
    /// # cpui::doctest::show(move |ui| {
    /// let list = ui.list(messages.len()).h(240).show(|ui, row| {
    ///     ui.text(messages[row]);
    /// });
    /// if let Some(metrics) = ui.scroll_metrics(list.id()) {
    ///     ui.text(format!("{:.0}%", metrics.ratio() * 100.0));
    /// }
    /// # });
    /// ```
    pub fn scroll_metrics(&self, id: Id) -> Option<ScrollMetrics> {
        self.ctx.scroll.get(&id).map(|state| ScrollMetrics {
            offset: state.offset,
            viewport: state.viewport,
            extent: state.extent,
            frame: state.frame,
        })
    }

    /// The area or list `id`'s scrolled distance, in logical pixels, as of
    /// the last layout; `None` for an id that is not a scroll area.
    ///
    /// # Examples
    ///
    /// ```
    /// # let messages = vec!["Started", "Waiting for approval"];
    /// # cpui::doctest::show(move |ui| {
    /// let list = ui.list(messages.len()).h(240).show(|ui, row| {
    ///     ui.text(messages[row]);
    /// });
    /// if let Some(offset) = ui.scroll_offset(list.id()) {
    ///     ui.text(format!("{offset:.0} px from the top"));
    /// }
    /// # });
    /// ```
    pub fn scroll_offset(&self, id: Id) -> Option<f32> {
        self.scroll_metrics(id).map(|metrics| metrics.offset)
    }

    /// Scrolls the area or list `id` to `offset`, in logical pixels from the
    /// start, clamped to what the content allows. It applies with the next layout, before or
    /// after the area declares itself in the same pass.
    ///
    /// Use it to follow another view's scroll position or to bring an item into view, rather
    /// than rebuilding the interface.
    ///
    /// # Examples
    ///
    /// ```
    /// # let messages = vec!["Started", "Waiting for approval"];
    /// # cpui::doctest::show(move |ui| {
    /// let list = ui.list(messages.len()).h(240).show(|ui, row| {
    ///     ui.text(messages[row]);
    /// });
    /// if ui.button("Back to top").clicked() {
    ///     ui.scroll_to(list.id(), 0.0);
    /// }
    /// # });
    /// ```
    pub fn scroll_to(&mut self, id: Id, offset: f32) {
        if offset.is_finite() {
            self.ctx.pending_scroll.insert(id, offset);
        }
    }

    pub(crate) fn scroll_area<R>(&mut self, style: Style, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        let id = self.next_id(Kind::Scroll);
        let state = self.scroll_state(id);
        let node = self.open(
            Style {
                clip: true,
                ..style
            },
            Content::Box,
        );
        self.ctx.tree.nodes[node as usize].scroll = snap_scroll(state.offset, self.ctx.scale);
        self.ctx.scrollers.push((id, node));
        let result = self.nested(id, f);
        self.scrollbar(id, state);
        self.ctx.tree.close();
        result
    }

    /// Last frame's state of scroll area `id`, first applying a scrollbar drag.
    pub(super) fn scroll_state(&mut self, id: Id) -> ScrollState {
        let thumb = id.with("thumb");
        let ctx = &mut *self.ctx;
        let Some(state) = ctx.scroll.get_mut(&id) else {
            return ScrollState::default();
        };
        let (Some((start, len, track)), Some((x, y))) = (thumb_of(state), ctx.input.pointer) else {
            return *state;
        };
        let at = if state.horizontal {
            x - state.frame.x - BAR_INSET
        } else {
            y - state.frame.y - BAR_INSET
        };
        if ctx.input.pressed && ctx.hot == Some(thumb) {
            state.grab = at - start;
        } else if ctx.active == Some(thumb) && track > len {
            let t = ((at - state.grab) / (track - len)).clamp(0.0, 1.0);
            state.offset = t * (state.extent - state.viewport);
        }
        *state
    }

    /// Places the scrollbar of the open area `id`, shown on overflow while hovered, dragged or
    /// swiped.
    pub(super) fn scrollbar(&mut self, id: Id, state: ScrollState) {
        let Some((start, len, _)) = thumb_of(&state) else {
            return;
        };
        let thumb = id.with("thumb");
        // Read directly rather than through `respond`: like `scroll_state`, a disabled scope
        // still scrolls.
        let ctx = &mut *self.ctx;
        let (hovered, pressed) = (ctx.hovered() == Some(thumb), ctx.active == Some(thumb));
        let shown = ctx.hot_scroll.contains(&Some(id)) || pressed || ctx.scrolling() == Some(id);
        let alpha = ctx.animate(thumb, 0, if shown { 1.0 } else { 0.0 });
        if alpha <= 0.0 {
            return;
        }
        let strength = if hovered || pressed { 0.5 } else { 0.3 };
        let color = self.ctx.theme.foreground.alpha(strength * alpha);
        let style = Style::default().bg(color).rounded(BAR / 2.0);
        let (size, pin) = if state.horizontal {
            let pin = Pin::Bottom {
                left: BAR_INSET + start,
                bottom: BAR_INSET,
            };
            ((len, BAR), pin)
        } else {
            let pin = Pin::Right {
                right: BAR_INSET,
                top: BAR_INSET + start,
            };
            ((BAR, len), pin)
        };
        let node = self.ctx.tree.pinned(style, size, pin);
        self.ctx.elements.push(Content::Box);
        self.ctx.widgets.push((thumb, node));
        self.ctx.grabbers.push(thumb);
    }
}
