//! Pointer: hover, clicks, drags, scroll routing and which popup a press falls in.

use std::time::Duration;

use cpui_render::Rect;

use super::Context;
use crate::id::Id;
use crate::layout::NONE;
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
        self.under_pointer() != (self.hot, self.hot_decoration, self.hot_scroll)
    }

    /// The widget under the pointer, the decoration in it the pointer is on, and the vertical and
    /// horizontal scroll areas it hovers, which a touch does not. A finger that scrolls is over
    /// nothing.
    pub(super) fn under_pointer(&self) -> (Option<Id>, Option<Id>, [Option<Id>; 2]) {
        if self.touch_scrolling {
            return (None, None, [None; 2]);
        }
        let top = |hits| self.topmost(hits).map(|(id, _)| id);
        let scrollers = match self.input.touch {
            true => [None; 2],
            false => [top(&self.scroll_hits), top(&self.scroll_hits_x)],
        };
        let widget = top(&self.hits);
        match widget.and_then(|id| self.pressed_through.get(&id)) {
            Some(&owner) => (Some(owner), widget, scrollers),
            None => (widget, None, scrollers),
        }
    }

    /// Finds the widget that takes the presses on each decoration: the nearest one it is in on
    /// its layer that is not a decoration itself. A decoration in none takes its own.
    pub(super) fn press_through_decorations(&mut self) {
        self.pressed_through.clear();
        if self.decorations.is_empty() {
            return;
        }
        // The widget of each node, if any, but decorations.
        let owners = &mut self.node_widgets;
        owners.clear();
        owners.resize(self.tree.nodes.len(), None);
        for &(id, node) in &self.widgets {
            owners[node as usize] = Some(id);
        }
        for &(_, node) in &self.decorations {
            owners[node as usize] = None;
        }
        for &(id, node) in &self.decorations {
            let layer = self.layers[node as usize];
            let mut at = self.tree.nodes[node as usize].parent;
            while at != NONE && self.layers[at as usize] == layer {
                if let Some(owner) = owners[at as usize] {
                    self.pressed_through.insert(id, owner);
                    break;
                }
                at = self.tree.nodes[at as usize].parent;
            }
        }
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
        let widget = self.topmost(&self.hits).map(|(id, _)| id);
        let widget = widget.map(|id| self.pressed_through.get(&id).copied().unwrap_or(id));
        widget.is_some_and(|id| self.grabbers.contains(&id))
    }

    /// Scroll area being dragged or flinging.
    pub(crate) fn scrolling(&self) -> Option<Id> {
        self.inertia.target()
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

    /// The innermost area in `start`'s chain that still has room to scroll in `delta`'s direction.
    fn scroll_target(&self, start: Id, delta: f32) -> Option<Id> {
        let mut current = Some(start);
        while let Some(id) = current {
            let state = self.scroll.get(&id)?;
            if state.room(delta) > 0.0 {
                return Some(id);
            }
            current = state.parent;
        }
        None
    }

    /// Scrolls `start` by `delta`, passing any remainder past its edge up to enclosing scroll
    /// areas on the same layer and axis. Returns `(moved, outermost, remaining)`: the outermost
    /// area that moved (if any), the outermost area reached in the chain, and any distance left
    /// unconsumed past the outermost edge.
    pub(super) fn scroll_chain(&mut self, start: Id, delta: f32) -> (Option<Id>, Id, f32) {
        let mut remaining = delta;
        let mut moved = None;
        let mut outermost = start;
        let mut current = Some(start);
        while let Some(id) = current {
            outermost = id;
            let Some(state) = self.scroll.get_mut(&id) else {
                break;
            };
            let parent = state.parent;
            let room = state.room(remaining);
            if room > 0.0 {
                let max = (state.extent - state.viewport).max(0.0);
                let take = remaining.signum() * remaining.abs().min(room);
                state.offset = (state.offset + take).clamp(0.0, max);
                remaining -= take;
                moved = Some(id);
                if remaining.abs() <= 1e-4 {
                    return (moved, outermost, 0.0);
                }
            }
            current = parent;
        }
        (moved, outermost, remaining)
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
                Some(id) => self.scroll.get(&id).is_some_and(|s| s.horizontal),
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
        // A wheel's notches glide, unless motion is off.
        let glides =
            self.input.scroll_notches && !self.input.touch_scroll && self.theme.motion > 0.0;
        for (id, delta) in [(vertical, dy), (horizontal, dx)] {
            if let Some(id) = id
                && delta != 0.0
            {
                if glides {
                    match self.scroll_target(id, delta) {
                        Some(target) => self.inertia.notch(target, delta),
                        None => self.inertia.settle(),
                    }
                    continue;
                }
                let (moved, outermost, _) = self.scroll_chain(id, delta);
                if self.input.touch_scroll {
                    match moved {
                        Some(target) => self.inertia.drag(target, delta, now),
                        // Record a zero-velocity drag on the edge area so its scrollbar stays
                        // visible while the finger holds, without launching a fling on lift.
                        None => self.inertia.drag(outermost, 0.0, now),
                    }
                }
            }
        }
    }

    /// Releasing on the pressed widget clicks it.
    pub(super) fn release(&mut self) {
        self.clicked = self.active.filter(|&a| self.hot == Some(a));
        self.active = None;
    }

    /// The widget the mouse pointer hovers. A touch does not hover.
    pub(crate) fn hovered(&self) -> Option<Id> {
        self.hot.filter(|_| !self.input.touch)
    }

    /// The decoration the mouse pointer is on in the hovered widget.
    pub(crate) fn hovered_decoration(&self) -> Option<Id> {
        self.hot_decoration.filter(|_| !self.input.touch)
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

    /// Returns whether the pointer is in `panel` or a popup opened from it, by the last layout.
    pub(crate) fn pointer_inside(&self, panel: Id) -> bool {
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
