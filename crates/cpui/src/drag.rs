//! In-app pointer drag-and-drop: drag sources, drop targets and floating previews.

use std::any::Any;

use crate::context::Context;
use crate::id::Id;
use crate::input::{CursorIcon, Key, KeySet};
use crate::layout::Place;
use crate::style::Style;
use crate::ui::{Response, Ui};

/// Logical distance the pointer must move while held before a press becomes a drag.
pub(crate) const DRAG_SLOP: f32 = 5.0;

/// Offset of the floating preview from the pointer, in logical pixels.
const PREVIEW_OFFSET: (f32, f32) = (12.0, 12.0);

/// A pressed drag source waiting to pass [`DRAG_SLOP`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingDrag {
    pub(crate) source: Id,
    pub(crate) origin: (f32, f32),
}

/// An active in-app drag carrying a typed payload.
pub(crate) struct ActiveDrag {
    pub(crate) source: Id,
    pub(crate) payload: Box<dyn Any>,
    /// Released this frame; targets have this frame to take the payload.
    pub(crate) dropped: bool,
    /// Pointer is currently outside the window bounds.
    pub(crate) outside: bool,
}

/// Drop target interaction for a widget, returned by [`Ui::drop_target`].
///
/// # Examples
///
/// ```
/// # #[derive(Clone, Copy)]
/// # struct Tab(usize);
/// # cpui::doctest::show(move |ui| {
/// let slot = ui.button("Drop here").outline().response();
/// let mut target = ui.drop_target::<Tab>(&slot);
/// if target.hovered() {
///     // Highlight the drop zone.
/// }
/// if let Some(Tab(_index)) = target.drop() {
///     // Move the tab here.
/// }
/// # });
/// ```
pub struct DropTarget<'u, T: 'static> {
    ctx: &'u mut Context,
    hovered: bool,
    relative: Option<(f32, f32)>,
    _marker: std::marker::PhantomData<T>,
}

impl<T: 'static> DropTarget<'_, T> {
    /// Returns whether an active drag carrying `T` is currently over this target.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Card(u32);
    /// # cpui::doctest::show(move |ui| {
    /// let lane = ui.button("Done").outline().response();
    /// let target = ui.drop_target::<Card>(&lane);
    /// if target.hovered() {
    ///     ui.text("Release to move here").muted();
    /// }
    /// # });
    /// ```
    pub fn hovered(&self) -> bool {
        self.hovered
    }

    /// Borrows the dragged payload while a compatible drag hovers this target.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Card(&'static str);
    /// # cpui::doctest::show(move |ui| {
    /// let lane = ui.button("Done").outline().response();
    /// let title = ui.drop_target::<Card>(&lane).payload().map(|c| c.0);
    /// if let Some(title) = title {
    ///     ui.text(title);
    /// }
    /// # });
    /// ```
    pub fn payload(&self) -> Option<&T> {
        self.hovered
            .then(|| self.ctx.drag.as_ref()?.payload.downcast_ref::<T>())
            .flatten()
    }

    /// Returns the pointer's normalized `(x, y)` position within the target (`0.0..=1.0`) while
    /// hovered by a compatible drag.
    ///
    /// Useful for choosing before/after insertion indicators or docking edges.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Tab(usize);
    /// # cpui::doctest::show(move |ui| {
    /// let pane = ui.canvas(200, 120).paint(|_| {});
    /// let target = ui.drop_target::<Tab>(&pane);
    /// if let Some((rx, _ry)) = target.pointer_relative() {
    ///     let left_half = rx < 0.5;
    ///     let _ = left_half;
    /// }
    /// # });
    /// ```
    pub fn pointer_relative(&self) -> Option<(f32, f32)> {
        self.relative
    }

    /// Takes and returns the dropped `T` payload if a compatible drag was released over this
    /// target this frame.
    ///
    /// Once taken, outer drop targets will see `None`.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct Tab(usize);
    /// # cpui::doctest::show(move |ui| {
    /// let slot = ui.button("Tab 2").ghost().response();
    /// if let Some(Tab(_from)) = ui.drop_target::<Tab>(&slot).drop() {
    ///     // Reorder tabs.
    /// }
    /// # });
    /// ```
    pub fn drop(&mut self) -> Option<T> {
        if !self.hovered {
            return None;
        }
        let ready = self.ctx.drag.as_ref().is_some_and(|d| d.dropped && d.payload.is::<T>());
        if !ready {
            return None;
        }
        let drag = self.ctx.drag.take()?;
        self.hovered = false;
        self.relative = None;
        self.ctx.settle = true;
        drag.payload.downcast::<T>().ok().map(|b| *b)
    }
}

impl Context {
    /// Returns whether an in-app drag is currently active.
    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Updates drag state at the start of a frame from pointer, release and Escape input.
    pub(crate) fn drag_begin(&mut self, window: (f32, f32)) {
        if self.input.cancel {
            self.pending_drag = None;
            if self.drag.take().is_some() {
                self.settle = true;
            }
            return;
        }
        if self.drag.is_some() {
            self.claim_keys(KeySet::of(&[Key::Escape]));
            if self.input.keys.contains(&Key::Escape) {
                self.drag = None;
                self.pending_drag = None;
                self.settle = true;
                return;
            }
            let outside = is_outside(self.input.pointer, window);
            let dropped = self.input.released || !self.input.down;
            if let Some(drag) = &mut self.drag {
                drag.outside = outside;
                if dropped {
                    drag.dropped = true;
                }
            }
            if dropped {
                self.settle = true;
            } else {
                self.cursor = CursorIcon::Grabbing;
            }
        } else if !self.input.down {
            self.pending_drag = None;
        }
    }

    /// Keeps drag cursor across later passes of the same frame.
    pub(crate) fn drag_resume(&mut self) {
        if let Some(drag) = &self.drag
            && !drag.dropped
        {
            self.cursor = CursorIcon::Grabbing;
        }
    }

    /// Finishes an unconsumed drop after all passes of a frame have run.
    pub(crate) fn drag_end_frame(&mut self) {
        if self.drag.as_ref().is_some_and(|d| d.dropped) {
            self.drag = None;
        }
        if !self.input.down {
            self.pending_drag = None;
        }
    }
}

fn is_outside(pointer: Option<(f32, f32)>, (w, h): (f32, f32)) -> bool {
    match pointer {
        None => true,
        Some((x, y)) => x < 0.0 || y < 0.0 || x > w || y > h,
    }
}

impl<'a> Ui<'a> {
    /// Makes the widget of `response` a drag source carrying a `T` payload.
    ///
    /// Once the pointer moves past the drag threshold while held, `payload` is called once to
    /// create the dragged value and the source's click is suppressed. Returns whether this widget
    /// is actively being dragged.
    ///
    /// # Examples
    ///
    /// ```
    /// # #[derive(Clone, Copy)]
    /// # struct DragTab(usize);
    /// # cpui::doctest::show(move |ui| {
    /// let tab = ui.button("main.rs").ghost().response();
    /// let dragging = ui.drag_source(&tab, || DragTab(0));
    /// let _ = dragging;
    /// # });
    /// ```
    pub fn drag_source<T: 'static>(
        &mut self,
        response: &Response,
        payload: impl FnOnce() -> T,
    ) -> bool {
        if self.disabled {
            return false;
        }
        let id = response.id;
        if let Some(drag) = &self.ctx.drag {
            return drag.source == id && !drag.dropped;
        }
        if self.ctx.input.pressed
            && self.ctx.active == Some(id)
            && let Some(origin) = self.ctx.input.pointer
        {
            self.ctx.pending_drag = Some(PendingDrag { source: id, origin });
        }
        if let Some(pending) = self.ctx.pending_drag
            && pending.source == id
            && self.ctx.input.down
            && let Some((x, y)) = self.ctx.input.pointer
            && (x - pending.origin.0).hypot(y - pending.origin.1) >= DRAG_SLOP
        {
            let window = self.renderer.logical_size();
            self.ctx.pending_drag = None;
            // Suppress a click on the source when the drag ends.
            self.ctx.active = None;
            self.ctx.touched = None;
            self.ctx.drag = Some(ActiveDrag {
                source: id,
                payload: Box::new(payload()),
                dropped: false,
                outside: is_outside(self.ctx.input.pointer, window),
            });
            self.ctx.cursor = CursorIcon::Grabbing;
            self.ctx.settle = true;
            return true;
        }
        false
    }

    /// Returns whether any in-app pointer drag is currently active.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.is_dragging() {
    ///     ui.text("Dragging…").muted();
    /// }
    /// # });
    /// ```
    pub fn is_dragging(&self) -> bool {
        self.ctx.drag.as_ref().is_some_and(|d| !d.dropped)
    }

    /// Borrows the payload of the active in-app drag if it has type `T`.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct DragFile(&'static str);
    /// # cpui::doctest::show(move |ui| {
    /// if let Some(file) = ui.drag_payload::<DragFile>() {
    ///     ui.text(file.0);
    /// }
    /// # });
    /// ```
    pub fn drag_payload<T: 'static>(&self) -> Option<&T> {
        self.ctx
            .drag
            .as_ref()
            .filter(|d| !d.dropped)
            .and_then(|d| d.payload.downcast_ref::<T>())
    }

    /// Returns whether an active in-app drag has moved outside the window bounds.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// if ui.drag_outside_window() {
    ///     // Show a detach-window hint.
    /// }
    /// # });
    /// ```
    pub fn drag_outside_window(&self) -> bool {
        self.ctx.drag.as_ref().is_some_and(|d| !d.dropped && d.outside)
    }

    /// Takes the payload if a drag of type `T` was released outside the window bounds this frame.
    ///
    /// Useful for tearing off an editor tab or tool pane into a new window with
    /// [`Ui::open_window`].
    ///
    /// # Examples
    ///
    /// ```
    /// # struct DragTab(usize);
    /// # cpui::doctest::show(move |ui| {
    /// if let Some(DragTab(_index)) = ui.take_dropped_outside::<DragTab>() {
    ///     // Open a detached window.
    /// }
    /// # });
    /// ```
    pub fn take_dropped_outside<T: 'static>(&mut self) -> Option<T> {
        let ready = self
            .ctx
            .drag
            .as_ref()
            .is_some_and(|d| d.dropped && d.outside && d.payload.is::<T>());
        if !ready {
            return None;
        }
        let drag = self.ctx.drag.take()?;
        self.ctx.settle = true;
        drag.payload.downcast::<T>().ok().map(|b| *b)
    }

    /// Shows a floating non-interactive preview following the pointer while an in-app drag is
    /// active. Does nothing when no drag is active or the pointer is outside the window.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct DragTab(&'static str);
    /// # cpui::doctest::show(move |ui| {
    /// if let Some(tab) = ui.drag_payload::<DragTab>() {
    ///     let title = tab.0;
    ///     ui.drag_preview(|ui| {
    ///         ui.text(title);
    ///     });
    /// }
    /// # });
    /// ```
    pub fn drag_preview(&mut self, f: impl FnOnce(&mut Ui<'a>)) {
        let Some(drag) = &self.ctx.drag else {
            return;
        };
        if drag.dropped || drag.outside {
            return;
        }
        let Some((x, y)) = self.ctx.input.pointer else {
            return;
        };
        let t = self.ctx.theme;
        let style = Style::column()
            .px(t.spacing * 1.5)
            .py(t.spacing)
            .bg(t.surface)
            .border(1, t.border)
            .rounded(t.radius)
            .shadow(16, 4, t.shadow)
            .opacity(0.9);
        let place = Place::At(x + PREVIEW_OFFSET.0, y + PREVIEW_OFFSET.1);
        self.float_layer(place, style, false, f);
    }

    /// Declares the widget of `response` as a drop target for drags carrying `T`.
    ///
    /// Hit-testing uses the widget's visible clipped rectangle and respects higher overlay layers,
    /// so container drop zones work even when children fill them.
    ///
    /// # Examples
    ///
    /// ```
    /// # struct DragTab(usize);
    /// # cpui::doctest::show(move |ui| {
    /// let zone = ui.canvas(200, 100).paint(|_| {});
    /// let mut target = ui.drop_target::<DragTab>(&zone);
    /// if target.hovered() {
    ///     // Draw a docking indicator.
    /// }
    /// if let Some(DragTab(_tab)) = target.drop() {
    ///     // Dock the tab here.
    /// }
    /// # });
    /// ```
    pub fn drop_target<T: 'static>(&mut self, response: &Response) -> DropTarget<'_, T> {
        let mut hovered = false;
        let mut relative = None;
        if !self.disabled
            && self.ctx.drag.as_ref().is_some_and(|d| !d.outside && d.payload.is::<T>())
            && let Some((x, y)) = self.ctx.input.pointer
            && let Some((visible, full)) = self.ctx.pointer_in_widget(response.id, x, y)
            && visible.contains(x, y)
        {
            hovered = true;
            let rx = if full.w > 0.0 {
                ((x - full.x) / full.w).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let ry = if full.h > 0.0 {
                ((y - full.y) / full.h).clamp(0.0, 1.0)
            } else {
                0.0
            };
            relative = Some((rx, ry));
        }
        DropTarget {
            ctx: self.ctx,
            hovered,
            relative,
            _marker: std::marker::PhantomData,
        }
    }
}
