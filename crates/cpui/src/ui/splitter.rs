//! Panels with draggable dividers, as in an editor and its sidebars.

use super::{Kind, Ui};
use crate::element::Content;
use crate::id::Id;
use crate::input::{CursorIcon, Key, KeySet};
use crate::style::{Sizing, Style};

/// A 1 px line with 2 px of grab area on each side.
const HANDLE: f32 = 5.0;

/// Distance per arrow key press, also for table column handles.
pub(super) const STEP: f32 = 16.0;

/// How a panel is sized, in logical pixels or as a percentage of the splitter's length.
///
/// # Examples
///
/// ```
/// use cpui::SplitterSize;
///
/// assert_eq!(SplitterSize::Px(120.0).px(600.0), 120.0);
/// assert_eq!(SplitterSize::Percent(25.0).px(600.0), 150.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SplitterSize {
    /// A fixed number of logical pixels.
    Px(f32),
    /// A percentage from 0 to 100 of the splitter's length.
    Percent(f32),
}

impl SplitterSize {
    /// The size in logical pixels, with `extent` as the whole splitter's length.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::SplitterSize;
    ///
    /// assert_eq!(SplitterSize::Percent(50.0).px(400.0), 200.0);
    /// ```
    pub fn px(self, extent: f32) -> f32 {
        match self {
            SplitterSize::Px(px) => px,
            SplitterSize::Percent(percent) => percent / 100.0 * extent,
        }
    }
}

impl From<f32> for SplitterSize {
    fn from(px: f32) -> Self {
        SplitterSize::Px(px)
    }
}

impl From<f64> for SplitterSize {
    fn from(px: f64) -> Self {
        SplitterSize::Px(px as f32)
    }
}

impl From<i32> for SplitterSize {
    fn from(px: i32) -> Self {
        SplitterSize::Px(px as f32)
    }
}

impl From<u32> for SplitterSize {
    fn from(px: u32) -> Self {
        SplitterSize::Px(px as f32)
    }
}

impl From<usize> for SplitterSize {
    fn from(px: usize) -> Self {
        SplitterSize::Px(px as f32)
    }
}

/// One panel of a [`Splitter`], with its size and limits.
///
/// Sizes and limits are fixed pixels or percentages of the splitter's length. A panel without a
/// size shares the space left by the others.
///
/// # Examples
///
/// ```
/// use cpui::SplitterPanel;
///
/// let side = SplitterPanel::new().size(240).min(120).max(360);
/// let rest = SplitterPanel::new();
/// ```
#[derive(Debug, Clone, Copy)]
pub struct SplitterPanel {
    size: Option<SplitterSize>,
    min: SplitterSize,
    max: SplitterSize,
    resizable: bool,
}

impl Default for SplitterPanel {
    fn default() -> SplitterPanel {
        SplitterPanel {
            size: None,
            min: SplitterSize::Px(0.0),
            max: SplitterSize::Px(f32::INFINITY),
            resizable: true,
        }
    }
}

impl SplitterPanel {
    /// A panel that shares the space left by the others.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::SplitterPanel;
    ///
    /// let panel = SplitterPanel::new().min(100);
    /// ```
    pub fn new() -> SplitterPanel {
        SplitterPanel::default()
    }

    /// Sets the panel's size, in pixels.
    ///
    /// It is the size the panel starts with; after that the splitter keeps the size the user
    /// leaves. A percentage sets a share of the splitter's length instead.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::SplitterPanel;
    ///
    /// let panel = SplitterPanel::new().size(240);
    /// ```
    pub fn size(mut self, size: impl Into<SplitterSize>) -> SplitterPanel {
        self.size = Some(size.into());
        self
    }

    /// Sets the panel's size as a percentage of the splitter's length, from 0 to 100.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::SplitterPanel;
    ///
    /// let panel = SplitterPanel::new().percent(30.0);
    /// ```
    pub fn percent(mut self, percent: f32) -> SplitterPanel {
        self.size = Some(SplitterSize::Percent(percent));
        self
    }

    /// Sets the smallest size of the panel.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::SplitterPanel;
    ///
    /// let panel = SplitterPanel::new().min(120);
    /// ```
    pub fn min(mut self, size: impl Into<SplitterSize>) -> SplitterPanel {
        self.min = size.into();
        self
    }

    /// Sets the smallest size as a percentage of the splitter's length, from 0 to 100.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::SplitterPanel;
    ///
    /// let panel = SplitterPanel::new().min_percent(10.0);
    /// ```
    pub fn min_percent(mut self, percent: f32) -> SplitterPanel {
        self.min = SplitterSize::Percent(percent);
        self
    }

    /// Sets the largest size of the panel.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::SplitterPanel;
    ///
    /// let panel = SplitterPanel::new().max(480);
    /// ```
    pub fn max(mut self, size: impl Into<SplitterSize>) -> SplitterPanel {
        self.max = size.into();
        self
    }

    /// Sets the largest size as a percentage of the splitter's length, from 0 to 100.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::SplitterPanel;
    ///
    /// let panel = SplitterPanel::new().max_percent(80.0);
    /// ```
    pub fn max_percent(mut self, percent: f32) -> SplitterPanel {
        self.max = SplitterSize::Percent(percent);
        self
    }

    /// Whether the dividers at the panel's sides can move it. Defaults to `true`.
    ///
    /// # Examples
    ///
    /// ```
    /// use cpui::SplitterPanel;
    ///
    /// let panel = SplitterPanel::new().resizable(false);
    /// ```
    pub fn resizable(mut self, resizable: bool) -> SplitterPanel {
        self.resizable = resizable;
        self
    }

    fn limits(self, extent: Option<f32>) -> (f32, f32) {
        let base = extent.unwrap_or(0.0);
        let min = match self.min {
            SplitterSize::Percent(_) if extent.is_none() => 0.0,
            min => min.px(base),
        }
        .max(0.0);
        let max = match self.max {
            SplitterSize::Percent(_) if extent.is_none() => f32::INFINITY,
            max => max.px(base),
        }
        .max(min);
        (min, max)
    }
}

/// The sizes and ordering kept between frames.
#[derive(Debug, Clone, Default)]
struct State {
    count: usize,
    specs: Vec<SplitterPanel>,
    sizes: Vec<f32>,
    ready: bool,
}

/// Panels side by side or stacked, with draggable dividers between them, created by
/// [`Ui::splitter`].
///
/// Declare each panel with [`panel`](Splitter::panel). A panel is a clipping container sized to
/// its share of the splitter, and its content is declared inside its closure, so a splitter can
/// be nested in one. For two panes whose first size the app keeps, use [`Ui::resizable`], which
/// is a thin wrapper over this widget.
///
/// Every divider takes the focus. Arrow keys move it, and Home and End go to its limits. The
/// sizes the layout resolves are handed out by [`SplitterResponse`]. An app that keeps the sizes
/// itself passes them to [`sizes`](Splitter::sizes) every frame.
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// use cpui::SplitterPanel;
///
/// ui.splitter()
///     .panel(SplitterPanel::new().size(200).min(120), |ui| {
///         ui.text("Files");
///     })
///     .panel(SplitterPanel::new(), |ui| {
///         ui.text("Editor");
///     })
///     .end();
/// # });
/// ```
#[must_use = "a split is declared by its panels"]
pub struct Splitter<'u, 'a> {
    ui: &'u mut Ui<'a>,
    id: Id,
    vertical: bool,
    opened: bool,
    done: bool,
    state: State,
    /// The sizes used to place this frame's panels, one per panel, when `sized`.
    sizes: Vec<f32>,
    sized: bool,
    extent: Option<f32>,
    specs: Vec<SplitterPanel>,
    /// Sizes given by the app, read every frame instead of the ones kept.
    controlled: Option<Vec<f32>>,
    /// Which panels took the room left by the others, as `prepare` placed them.
    fill: Option<Vec<bool>>,
    changed: bool,
    resizing: Option<usize>,
}

/// What a [`Splitter`] did this frame.
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// use cpui::SplitterPanel;
///
/// let split = ui
///     .splitter()
///     .panel(SplitterPanel::new(), |ui| {
///         ui.text("Left");
///     })
///     .panel(SplitterPanel::new(), |ui| {
///         ui.text("Right");
///     })
///     .end();
/// if split.changed {
///     // Save `split.sizes`.
/// }
/// # });
/// ```
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct SplitterResponse {
    /// The size of each panel in logical pixels, in the order declared.
    pub sizes: Vec<f32>,
    /// The divider being dragged, if any.
    pub resizing: Option<usize>,
    /// Whether the user moved a divider this frame. Like [`Response::changed`](crate::Response::changed),
    /// it is true in the rebuild pass where the move happened, so handle it as the interface is
    /// built.
    pub changed: bool,
}

impl<'a> Ui<'a> {
    /// Panels side by side with draggable dividers.
    ///
    /// The splitter fills its space. Call [`vertical`](Splitter::vertical) for stacked panels,
    /// then declare each panel, and call [`end`](Splitter::end) for the result.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// use cpui::SplitterPanel;
    ///
    /// ui.splitter().vertical()
    ///     .panel(SplitterPanel::new().size(120), |ui| {
    ///         ui.text("Output");
    ///     })
    ///     .panel(SplitterPanel::new(), |ui| {
    ///         ui.text("Editor");
    ///     })
    ///     .end();
    /// # });
    /// ```
    pub fn splitter(&mut self) -> Splitter<'_, 'a> {
        let id = self.next_id(Kind::Container);
        let state = self.local((id, "state"), State::default);
        Splitter {
            ui: self,
            id,
            vertical: false,
            opened: false,
            done: false,
            state,
            sizes: Vec::new(),
            sized: false,
            extent: None,
            specs: Vec::new(),
            controlled: None,
            fill: None,
            changed: false,
            resizing: None,
        }
    }
}

impl<'u, 'a> Splitter<'u, 'a> {
    /// A size for [`sizes`](Splitter::sizes) that lets the panel take the room left by the others.
    pub const FILL: f32 = f32::INFINITY;

    /// Stacks the panels, the first on top, instead of placing them side by side.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// use cpui::SplitterPanel;
    ///
    /// ui.splitter().vertical()
    ///     .panel(SplitterPanel::new().size(100), |ui| {
    ///         ui.text("Top");
    ///     })
    ///     .panel(SplitterPanel::new(), |ui| {
    ///         ui.text("Bottom");
    ///     })
    ///     .end();
    /// # });
    /// ```
    pub fn vertical(mut self) -> Self {
        self.set_vertical();
        self
    }

    pub(super) fn set_vertical(&mut self) {
        debug_assert!(!self.opened, "call `vertical` before declaring panels");
        self.vertical = true;
    }

    /// Lays the panels out with `sizes`, one pixel size per panel, instead of the sizes kept.
    ///
    /// The sizes are read every frame and are not written to; the user's changes come back in
    /// [`SplitterResponse::sizes`] as pixels, so pass those back the next frame to keep them. An
    /// entry of [`Splitter::FILL`] lets that panel take the room left by the others, as the
    /// second panel of a two-pane split does; keep it to keep filling. Room left when no entry
    /// fills it is shared in proportion.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// use cpui::{Splitter, SplitterPanel};
    ///
    /// let sizes = [160.0, Splitter::FILL];
    /// ui.splitter()
    ///     .sizes(&sizes)
    ///     .panel(SplitterPanel::new().min(80), |ui| {
    ///         ui.text("Sidebar");
    ///     })
    ///     .panel(SplitterPanel::new(), |ui| {
    ///         ui.text("Content");
    ///     })
    ///     .end();
    /// # });
    /// ```
    pub fn sizes(mut self, sizes: &[f32]) -> Self {
        debug_assert!(!self.opened, "call `sizes` before declaring panels");
        if !sizes.is_empty() {
            self.controlled = Some(sizes.to_vec());
        }
        self
    }

    /// Declares a panel and its content.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// use cpui::SplitterPanel;
    ///
    /// ui.splitter()
    ///     .panel(SplitterPanel::new().size(160), |ui| {
    ///         ui.text("Sidebar");
    ///     })
    ///     .panel(SplitterPanel::new(), |ui| {
    ///         ui.text("Content");
    ///     })
    ///     .end();
    /// # });
    /// ```
    pub fn panel(mut self, spec: SplitterPanel, f: impl FnOnce(&mut Ui<'a>)) -> Self {
        if self.done {
            return self;
        }
        self.open();
        let i = self.specs.len();
        if i > 0 {
            let prev = self.specs[i - 1];
            self.divider(i - 1, prev, spec);
        }
        self.place(i, spec, f);
        self.specs.push(spec);
        self
    }

    /// Declares a panel and returns the result of `f`, for a widget built on this one.
    pub(super) fn panel_result<R>(
        mut self,
        spec: SplitterPanel,
        f: impl FnOnce(&mut Ui<'a>) -> R,
    ) -> (Self, R) {
        debug_assert!(!self.done, "a split is ended once");
        self.open();
        let i = self.specs.len();
        if i > 0 {
            let prev = self.specs[i - 1];
            self.divider(i - 1, prev, spec);
        }
        let result = self.place(i, spec, f);
        self.specs.push(spec);
        (self, result)
    }

    /// Ends the split and returns its sizes and what the user did.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// use cpui::SplitterPanel;
    ///
    /// let split = ui.splitter()
    ///     .panel(SplitterPanel::new(), |ui| {
    ///         ui.text("Left");
    ///     })
    ///     .panel(SplitterPanel::new(), |ui| {
    ///         ui.text("Right");
    ///     })
    ///     .end();
    /// if split.changed {
    ///     // Save `split.sizes`.
    /// }
    /// # });
    /// ```
    pub fn end(mut self) -> SplitterResponse {
        self.open();
        let state = self.close();
        SplitterResponse {
            sizes: state.sizes,
            resizing: self.resizing,
            changed: self.changed,
        }
    }

    /// Reads the sizes and builds this frame's placement before the first panel.
    fn prepare(&mut self) {
        let rect = self.ui.ctx.full_rect_of(self.id);
        self.extent = rect.map(|r| if self.vertical { r.h } else { r.w });
        let Some(extent) = self.extent else {
            return;
        };
        let (count, mut sizes, known, fill) =
            if let Some(controlled) = self.controlled.as_ref().filter(|sizes| !sizes.is_empty()) {
                let mut sizes = Vec::with_capacity(controlled.len());
                let mut fill = Vec::with_capacity(controlled.len());
                for &size in controlled {
                    let (size, is_fill) = controlled_size(size);
                    sizes.push(size);
                    fill.push(is_fill);
                }
                (
                    controlled.len(),
                    sizes,
                    self.state.specs.len() == controlled.len(),
                    Some(fill),
                )
            } else {
                let count = self.state.count;
                if count == 0 || count != self.state.specs.len() {
                    return;
                }
                let usable = (extent - (count as f32 - 1.0) * HANDLE).max(0.0);
                let sizes = if self.state.ready && self.state.sizes.len() == count {
                    self.state.sizes.clone()
                } else {
                    initial(&self.state.specs, extent, usable)
                };
                (count, sizes, true, None)
            };
        let usable = (extent - (count as f32 - 1.0) * HANDLE).max(0.0);
        let (mins, maxs) = if known {
            limits(&self.state.specs, extent)
        } else {
            (vec![0.0; count], vec![f32::INFINITY; count])
        };
        self.fill = fill;
        fit(&mut sizes, &mins, &maxs, usable, self.fill.as_deref());
        self.sizes = sizes;
        self.sized = true;
    }

    /// Opens the outer container once the orientation is known.
    fn open(&mut self) {
        if self.opened {
            return;
        }
        self.opened = true;
        self.prepare();
        let outer = if self.vertical {
            Style::column()
        } else {
            Style::row()
        }
        .fill()
        .items_stretch()
        .overflow_hidden();
        let node = self.ui.open(outer, Content::Box);
        self.ui.ctx.widgets.push((self.id, node));
    }

    fn place<R>(&mut self, i: usize, spec: SplitterPanel, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        let (min, max) = spec.limits(self.extent);
        let mut style = Style::column().overflow_hidden();
        style = if self.vertical {
            style.w_fill()
        } else {
            style.h_fill()
        };
        let size = self.sizes.get(i).copied().filter(|_| self.sized);
        style = match size {
            Some(size) => {
                let size = size.clamp(min, max);
                if self.vertical {
                    style.h(size)
                } else {
                    style.w(size)
                }
            }
            None => match spec.size {
                Some(SplitterSize::Px(px)) => {
                    if self.vertical {
                        style.h(px)
                    } else {
                        style.w(px)
                    }
                }
                Some(SplitterSize::Percent(percent)) => {
                    let percent = percent / 100.0;
                    if self.vertical {
                        style.h(Sizing::Percent(percent))
                    } else {
                        style.w(Sizing::Percent(percent))
                    }
                }
                None => {
                    if self.vertical {
                        style.h_fill()
                    } else {
                        style.w_fill()
                    }
                }
            },
        };
        style = if self.vertical {
            style.min_h(min).max_h(max)
        } else {
            style.min_w(min).max_w(max)
        };
        self.ui.open(style, Content::Box);
        let result = self.ui.nested(self.id.with(("panel", i)), f);
        self.ui.ctx.tree.close();
        result
    }

    /// Places the divider between panels `d` and `d + 1`.
    fn divider(&mut self, d: usize, before: SplitterPanel, after: SplitterPanel) {
        let id = self.id.with(("divider", d));
        let response = self.ui.respond(id);
        let disabled = self.ui.disabled;
        let sizes = (self.sizes.get(d).copied(), self.sizes.get(d + 1).copied());
        let (before_size, after_size) = match (sizes, self.sized) {
            ((Some(before), Some(after)), true) => (before, after),
            _ => (0.0, 0.0),
        };
        let known = self.sized && sizes.0.is_some() && sizes.1.is_some();
        let (min_before, max_before) = before.limits(self.extent);
        let (min_after, max_after) = after.limits(self.extent);
        let total = before_size + after_size;
        let low = min_before.max(total - max_after).max(0.0);
        let high = max_before.min(total - min_after).max(low);
        let enabled = !disabled && known && before.resizable && after.resizable;
        let keys = [
            Key::Left,
            Key::Right,
            Key::Up,
            Key::Down,
            Key::Home,
            Key::End,
        ];
        // A divider that cannot move is not focusable and leaves the arrows to what surrounds it.
        let (focused, ring) = if enabled {
            self.ui.take_focus(id, KeySet::of(&keys))
        } else {
            (false, 0.0)
        };

        if enabled {
            self.ui.ctx.grabbers.push(id);
            if response.hovered || response.pressed {
                self.ui.ctx.cursor = if self.vertical {
                    CursorIcon::ResizeVertical
                } else {
                    CursorIcon::ResizeHorizontal
                };
            }
        }
        if enabled {
            if let Some((x, y)) = self.ui.ctx.input.pointer {
                let rect = response.last_rect;
                let (along, start) = if self.vertical {
                    (y, rect.y)
                } else {
                    (x, rect.x)
                };
                if self.ui.ctx.input.pressed && self.ui.ctx.hot == Some(id) {
                    let grab = along - start;
                    self.ui.local_mut((id, "grab"), || grab, |kept| *kept = grab);
                }
                if response.pressed {
                    let grab = self.ui.local((id, "grab"), || HANDLE / 2.0);
                    if let Some(panel_start) = self.panel_start(d) {
                        // From where the panel starts, not from the size shown: the same pointer
                        // then gives the same size through the passes a frame takes.
                        let target = along - grab - panel_start;
                        self.resize(d, target, low, high);
                    }
                }
            }
            if focused {
                let keys = self.ui.ctx.input.keys.clone();
                for key in keys {
                    let current = self.current(d);
                    let target = match key {
                        Key::Left | Key::Up => current - STEP,
                        Key::Right | Key::Down => current + STEP,
                        Key::Home => low,
                        Key::End => high,
                        _ => continue,
                    };
                    self.resize(d, target, low, high);
                }
            }
        }
        if enabled && response.pressed {
            self.resizing = Some(d);
        }
        let theme = self.ui.ctx.theme;
        let active = enabled && (response.hovered || response.pressed || ring > 0.0);
        let glow = self.ui.ctx.animate(id, 0, if active { 1.0 } else { 0.0 });
        let bar = if self.vertical {
            Style::column().w_fill().h(HANDLE).py(2)
        } else {
            Style::row().h_fill().w(HANDLE).px(2)
        };
        let bar_node = self.ui.open(bar, Content::Box);
        if enabled {
            self.ui.interactive(id, bar_node);
        }
        let line = Style::default().fill().rounded(theme.radius_sm);
        let line = line.bg(theme.border.mix(theme.accent, glow)).focus_ring(&theme, ring);
        self.ui.open(line, Content::Box);
        self.ui.ctx.tree.close();
        self.ui.ctx.tree.close();

        let value = self.current(d);
        let access = self.ui.describe(id, bar_node, accesskit::Role::Splitter);
        access.numeric = Some((
            f64::from(value),
            f64::from(low),
            f64::from(high),
            Some(f64::from(STEP)),
        ));
        access.disabled = disabled || !enabled;
    }

    fn current(&self, d: usize) -> f32 {
        self.sizes.get(d).copied().unwrap_or(0.0)
    }

    /// Where panel `d` starts along the divider's axis, by the last layout.
    fn panel_start(&self, d: usize) -> Option<f32> {
        let rect = self.ui.ctx.full_rect_of(self.id)?;
        let origin = if self.vertical { rect.y } else { rect.x };
        let before: f32 = self.sizes.get(..d)?.iter().sum();
        Some(origin + before + d as f32 * HANDLE)
    }

    fn resize(&mut self, d: usize, target: f32, low: f32, high: f32) {
        if d + 1 >= self.sizes.len() {
            return;
        }
        let before = self.sizes[d];
        let total = before + self.sizes[d + 1];
        let next = target.clamp(low, high);
        if (next - before).abs() <= 0.01 {
            return;
        }
        self.sizes[d] = next;
        self.sizes[d + 1] = (total - next).max(0.0);
        self.changed = true;
    }

    /// Writes this frame's sizes back and closes the container.
    fn close(&mut self) -> State {
        if self.done {
            return self.state.clone();
        }
        self.done = true;
        if self.opened {
            self.ui.ctx.tree.close();
        }
        let count = self.specs.len();
        // Panels that came or went need another pass with their new sizes before the frame ends.
        if self.state.count != count {
            self.ui.ctx.relayout = true;
        }
        let mut state = State {
            count,
            specs: self.specs.clone(),
            sizes: Vec::new(),
            ready: false,
        };
        if let Some(extent) = self.extent {
            let usable = (extent - (count as f32 - 1.0) * HANDLE).max(0.0);
            let (mut sizes, fill): (Vec<f32>, Option<Vec<bool>>) =
                if self.sized && self.sizes.len() == count {
                    (self.sizes.clone(), self.fill.clone())
                } else if let Some(controlled) = &self.controlled {
                    let mut sizes = Vec::with_capacity(count);
                    let mut fill = Vec::with_capacity(count);
                    for i in 0..count {
                        let (size, is_fill) =
                            controlled_size(controlled.get(i).copied().unwrap_or(0.0));
                        sizes.push(size);
                        fill.push(is_fill);
                    }
                    (sizes, Some(fill))
                } else {
                    (initial(&self.specs, extent, usable), None)
                };
            let (mins, maxs) = limits(&self.specs, extent);
            fit(&mut sizes, &mins, &maxs, usable, fill.as_deref());
            state.sizes = sizes;
            state.ready = true;
        }
        self.state = state.clone();
        self.ui.local_mut((self.id, "state"), State::default, |kept| {
            *kept = state.clone()
        });
        state
    }
}

impl Drop for Splitter<'_, '_> {
    fn drop(&mut self) {
        self.close();
    }
}

/// A size given to [`Splitter::sizes`], and whether it fills the room left by the others.
fn controlled_size(size: f32) -> (f32, bool) {
    let fill = size == Splitter::FILL;
    (if size.is_finite() { size } else { 0.0 }, fill)
}

/// The sizes a splitter gives its panels before the user moves anything.
fn initial(specs: &[SplitterPanel], extent: f32, usable: f32) -> Vec<f32> {
    let mut sizes = vec![0.0; specs.len()];
    let mut sum = 0.0;
    let mut flexible = 0;
    for (i, spec) in specs.iter().enumerate() {
        match spec.size {
            Some(size) => {
                sizes[i] = size.px(extent).max(0.0);
                sum += sizes[i];
            }
            None => flexible += 1,
        }
    }
    if flexible > 0 {
        let share = ((usable - sum) / flexible as f32).max(0.0);
        for (i, spec) in specs.iter().enumerate() {
            if spec.size.is_none() {
                sizes[i] = share;
            }
        }
    }
    sizes
}

fn limits(specs: &[SplitterPanel], extent: f32) -> (Vec<f32>, Vec<f32>) {
    specs.iter().map(|spec| spec.limits(Some(extent))).unzip()
}

/// Fits `sizes` into `total` by moving each panel towards its limits.
///
/// Panels keep their proportions while there is room: growing takes from each in proportion to
/// its size, and shrinking from what each has above its minimum. A panel at a limit stays there
/// and the rest take what is left, so a new size scales every panel that is free to move. Panels
/// marked in `fill` take all the room left by the others instead, as flex children do. When the
/// minimums do not fit, they stay and the splitter clips them.
fn fit(sizes: &mut [f32], mins: &[f32], maxs: &[f32], total: f32, fill: Option<&[bool]>) {
    let total = total.max(0.0);
    for i in 0..sizes.len() {
        sizes[i] = sizes[i].clamp(mins[i], maxs[i]);
    }
    for _ in 0..24 {
        let sum: f32 = sizes.iter().sum();
        let diff = total - sum;
        if diff.abs() <= 0.001 {
            return;
        }
        if diff > 0.0 {
            if let Some(fill) = fill
                && fill.iter().any(|&fill| fill)
            {
                let free: Vec<usize> =
                    (0..sizes.len()).filter(|&i| fill[i] && sizes[i] < maxs[i] - 0.001).collect();
                if free.is_empty() {
                    return;
                }
                let share = diff / free.len() as f32;
                for i in free {
                    sizes[i] = (sizes[i] + share).min(maxs[i]);
                }
                continue;
            }
            let weights: Vec<f32> = sizes.iter().map(|size| size.max(0.0)).collect();
            let all: f32 = weights.iter().sum();
            let weights = if all > 0.01 {
                weights
            } else {
                vec![1.0; sizes.len()]
            };
            let all = if all > 0.01 { all } else { sizes.len() as f32 };
            for i in 0..sizes.len() {
                sizes[i] = (sizes[i] + diff * weights[i] / all).min(maxs[i]);
            }
        } else {
            let weights: Vec<f32> =
                (0..sizes.len()).map(|i| (sizes[i] - mins[i]).max(0.0)).collect();
            let all: f32 = weights.iter().sum();
            if all <= 0.01 {
                // Too little room for every minimum: keep the minimums, and let the splitter
                // clip them rather than show a size below what the app asked for.
                return;
            }
            for i in 0..sizes.len() {
                sizes[i] = (sizes[i] + diff * weights[i] / all).max(mins[i]);
            }
        }
    }
}
