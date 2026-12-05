//! Pointer: hover, clicks, drags, scroll routing and which popup a press falls in.

use std::time::Duration;

use cpui_render::Rect;

use super::Context;
use crate::id::Id;
use crate::platform::Instant;

/// Longest gap within a double click.
const DOUBLE_CLICK_TIME: Duration = Duration::from_millis(500);
/// Largest distance within a double click, in logical pixels.
const DOUBLE_CLICK_DISTANCE: f32 = 4.0;

/// How near the edge of a scroll area a drag scrolls it, in logical pixels.
const SCROLL_EDGE: f32 = 32.0;
/// How fast a drag at the very edge of a scroll area scrolls it, in logical pixels per second.
const SCROLL_SPEED: f32 = 960.0;

impl Context {
    /// Returns whether pointer motion changed the hover, requiring a redraw.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Hello;
    /// # impl cpui::App for Hello {
    /// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
    /// #         ui.button("Hello");
    /// #     }
    /// # }
    /// # fn main() -> Result<(), cpui::Error> {
    /// # let mut target = cpui::Offscreen::new(200.0, 100.0, 1.0)?;
    /// # let mut ctx = cpui::Context::new(cpui::Theme::light());
    /// # let mut app = Hello;
    /// # ctx.frame(&mut target, &mut app);
    /// ctx.input.pointer = Some((10.0, 10.0));
    /// if ctx.hover_changed() {
    ///     ctx.frame(&mut target, &mut app);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn hover_changed(&self) -> bool {
        self.under_pointer() != (self.hot, self.hot_scroll)
    }

    /// The widget under the pointer, and the vertical and horizontal scroll areas it hovers, which
    /// a touch does not. A finger that scrolls is over nothing.
    pub(super) fn under_pointer(&self) -> (Option<Id>, [Option<Id>; 2]) {
        if self.touch_scrolling {
            return (None, [None; 2]);
        }
        let top = |hits| self.topmost(hits).map(|(id, _)| id);
        let scrollers = match self.input.touch {
            true => [None; 2],
            false => [top(&self.scroll_hits), top(&self.scroll_hits_x)],
        };
        (top(&self.hits), scrollers)
    }

    /// Returns whether the hovered widget handles drags, so touch movement should not scroll.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Hello;
    /// # impl cpui::App for Hello {
    /// #     fn ui(&mut self, ui: &mut cpui::Ui<'_>) {
    /// #         ui.button("Hello");
    /// #     }
    /// # }
    /// # fn main() -> Result<(), cpui::Error> {
    /// # let mut target = cpui::Offscreen::new(200.0, 100.0, 1.0)?;
    /// # let mut ctx = cpui::Context::new(cpui::Theme::light());
    /// # let mut app = Hello;
    /// # ctx.frame(&mut target, &mut app);
    /// ctx.input.pointer = Some((10.0, 10.0));
    /// // Finger movement scrolls unless the widget under it handles dragging.
    /// let scroll_by_touch = !ctx.pointer_grabbed();
    /// assert!(scroll_by_touch);
    /// # Ok(())
    /// # }
    /// ```
    pub fn pointer_grabbed(&self) -> bool {
        (self.topmost(&self.hits)).is_some_and(|(id, _)| self.grabbers.contains(&id))
    }

    /// Scroll area being dragged or flinging.
    pub(crate) fn scrolling(&self) -> Option<Id> {
        self.inertia.target()
    }

    /// The scroll sink under the pointer that takes the wheel this frame.
    ///
    /// `top` is the topmost widget under the pointer and its layer. A sink covered by a higher
    /// layer gives way. So does a scroll area on top of it, or declared after it in the same
    /// layer (one inside the sink): the innermost scrollable thing under the pointer gets the
    /// wheel, and the sink takes it only where nothing else would.
    pub(super) fn scroll_sink(&self, top: Option<(Id, u16)>) -> Option<Id> {
        let (id, layer) = self.topmost(&self.scroll_sink_hits)?;
        if top.is_some_and(|(_, above)| layer < above) {
            return None;
        }
        let node = self.scroll_nodes.get(&id).copied().unwrap_or(u32::MAX);
        let scrolls = [&self.scroll_hits, &self.scroll_hits_x]
            .iter()
            .filter_map(|hits| self.topmost(hits))
            .any(|(scroll, scroll_layer)| {
                let inner = self.scroll_nodes.get(&scroll).is_some_and(|&n| n > node);
                scroll_layer > layer || (scroll_layer == layer && inner)
            });
        (!scrolls).then_some(id)
    }

    /// Stops a fling on a press in its scroll area that nothing above covers, and returns whether
    /// it did, so that the press is not a click. A press elsewhere reaches its widget, and the
    /// fling goes on.
    pub(crate) fn catch_fling(&mut self) -> bool {
        let (Some(id), Some((x, y))) = (self.inertia.flinging(), self.input.pointer) else {
            return false;
        };
        let top = self.topmost(&self.hits).map(|(_, layer)| layer);
        let mut areas = self.scroll_hits.iter().chain(&self.scroll_hits_x);
        let on = areas.any(|&(area, rect, layer)| {
            area == id && rect.contains(x, y) && top.is_none_or(|top| layer >= top)
        });
        on && self.inertia.catch()
    }

    /// `top` is the topmost widget under the pointer and its layer.
    pub(super) fn route_scroll(&mut self, top: Option<(Id, u16)>, now: Instant) {
        let (mut dx, mut dy) = (self.input.scroll_x, self.input.scroll);
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        // Areas covered by a higher layer do not scroll.
        let reachable = |hits| {
            (self.topmost(hits)).filter(|&(_, layer)| top.is_none_or(|(_, above)| layer >= above))
        };
        let vertical = reachable(&self.scroll_hits).map(|(id, _)| id);
        let horizontal = reachable(&self.scroll_hits_x).map(|(id, _)| id);
        if self.input.touch_scroll {
            // A drag keeps the axis it started with.
            let sideways = match self.inertia.dragging() {
                Some(id) => horizontal == Some(id),
                None => horizontal.is_some() && (dx.abs() > dy.abs() || vertical.is_none()),
            };
            if sideways {
                dy = 0.0;
            } else {
                dx = 0.0;
            }
        } else if vertical.is_none() && dx == 0.0 {
            // Only a horizontal area: the vertical wheel scrolls it.
            (dx, dy) = (dy, 0.0);
        }
        for (id, delta) in [(vertical, dy), (horizontal, dx)] {
            if let Some(id) = id
                && delta != 0.0
                && let Some(state) = self.scroll.get_mut(&id)
            {
                state.offset += delta;
                if self.input.touch_scroll {
                    self.inertia.drag(id, delta, now);
                }
            }
        }
    }

    /// Releasing on the pressed widget clicks it.
    pub(super) fn release(&mut self) {
        self.clicked = self.active.filter(|&a| self.hot == Some(a));
        self.active = None;
        // DisCometix patch: the drag ends with the press.
        self.drag_start = None;
    }

    /// The widget the mouse pointer hovers. A touch does not hover.
    pub(crate) fn hovered(&self) -> Option<Id> {
        self.hot.filter(|_| !self.input.touch)
    }

    /// Extends the click count if within [`DOUBLE_CLICK_TIME`] and [`DOUBLE_CLICK_DISTANCE`].
    pub(super) fn count_click(&mut self, now: Instant) {
        let at = self.input.pointer.unwrap_or_default();
        let near = self.last_press.is_some_and(|(t, p)| {
            now.saturating_duration_since(t) <= DOUBLE_CLICK_TIME
                && (at.0 - p.0).abs() <= DOUBLE_CLICK_DISTANCE
                && (at.1 - p.1).abs() <= DOUBLE_CLICK_DISTANCE
        });
        self.clicks = if near { self.clicks + 1 } else { 1 };
        self.last_press = Some((now, at));
    }

    /// Held and moved from the press position.
    pub(crate) fn dragged(&self) -> bool {
        let pressed_at = self.last_press.map(|(_, at)| at);
        self.input.down && self.input.pointer != pressed_at
    }

    /// Higher layers win, then later declarations.
    pub(super) fn topmost(&self, hits: &[(Id, Rect, u16)]) -> Option<(Id, u16)> {
        let (x, y) = self.input.pointer?;
        let mut best: Option<(Id, u16)> = None;
        for &(id, rect, layer) in hits {
            if rect.contains(x, y) && best.is_none_or(|(_, top)| layer >= top) {
                best = Some((id, layer));
            }
        }
        best
    }

    /// Returns whether this press is in `panel` or a popup opened from it, by the last layout.
    pub(crate) fn press_inside(&self, panel: Id) -> bool {
        let Some((_, mut layer)) = self.topmost(&self.hits) else {
            return false;
        };
        let Some(own) = (self.hits.iter()).find(|h| h.0 == panel).map(|h| h.2) else {
            return false;
        };
        loop {
            if layer == own {
                return true;
            }
            if layer < own {
                return false;
            }
            layer = self.layer_parents[usize::from(layer)];
        }
    }

    /// Returns `(visible, full)` rects of `id` if `(x, y)` lies inside it without being occluded
    /// by a higher overlay layer.
    pub(crate) fn pointer_in_widget(&self, id: Id, x: f32, y: f32) -> Option<(Rect, Rect)> {
        let (visible, full) = self.rects_of(id)?;
        if !visible.contains(x, y) {
            return None;
        }
        let own = self.hits.iter().find(|h| h.0 == id).map(|h| h.2)?;
        if let Some((_, top)) = self.topmost(&self.hits)
            && top > own
        {
            return None;
        }
        Some((visible, full))
    }

    /// Scrolls the area under the pointer toward an edge it is near, faster nearer the edge.
    /// Returns whether it can go on scrolling, so that frames keep coming.
    pub(crate) fn drag_scroll(&mut self) -> bool {
        let Some((x, y)) = self.input.pointer else {
            return false;
        };
        // Areas covered by a higher layer, such as an open menu, do not scroll.
        let top = self.topmost(&self.hits).map(|(_, layer)| layer);
        let mut more = false;
        for horizontal in [false, true] {
            let hits = if horizontal {
                &self.scroll_hits_x
            } else {
                &self.scroll_hits
            };
            let Some((id, layer)) = self.topmost(hits) else {
                continue;
            };
            let Some(&(_, area, _)) = hits.iter().find(|h| h.0 == id) else {
                continue;
            };
            if top.is_some_and(|top| layer < top) {
                continue;
            }
            let (at, start, len) = match horizontal {
                true => (x, area.x, area.w),
                false => (y, area.y, area.h),
            };
            let edge = SCROLL_EDGE.min(len / 4.0);
            let toward = if at < start + edge {
                (at - start) / edge - 1.0
            } else if at > start + len - edge {
                1.0 - (start + len - at) / edge
            } else {
                continue;
            };
            let Some(state) = self.scroll.get_mut(&id) else {
                continue;
            };
            let end = (state.extent - state.viewport).max(0.0);
            state.offset = (state.offset + toward * SCROLL_SPEED * self.dt).clamp(0.0, end);
            more |= if toward < 0.0 {
                state.offset > 0.0
            } else {
                state.offset < end
            };
        }
        more
    }
}
