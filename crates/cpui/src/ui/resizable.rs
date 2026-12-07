//! Split panes with a draggable divider.

use super::splitter::SplitterPanel;
use super::{Splitter, Ui};
use crate::style::Length;

/// Two panes with a draggable divider, created by [`Ui::resizable`].
///
/// Declare [`first`](Resizable::first), then [`second`](ResizableSecond::second). It is the
/// two-pane convenience over [`Splitter`], with the first pane's size kept by the app. For more
/// than two panes, use [`Ui::splitter`].
///
/// # Examples
///
/// ```
/// # let mut sidebar = 200.0;
/// # cpui::doctest::show(move |ui| {
/// ui.resizable(&mut sidebar)
///     .min(120)
///     .max(360)
///     .first(|ui| {
///         ui.text("Folders");
///     })
///     .second(|ui| {
///         ui.text("Files");
///     });
/// # });
/// ```
#[must_use = "a split is declared by `first` and then `second`"]
pub struct Resizable<'u, 'a> {
    split: Splitter<'u, 'a>,
    size: &'u mut f32,
    min: f32,
    max: f32,
}

/// A [`Resizable`] whose first pane is declared.
///
/// # Examples
///
/// ```
/// # let mut top = 120.0;
/// # cpui::doctest::show(move |ui| {
/// let rest = ui.resizable(&mut top).vertical().first(|ui| {
///     ui.text("Editor");
/// });
/// rest.second(|ui| {
///     ui.text("Output");
/// });
/// # });
/// ```
#[must_use = "declare the second pane with `second`"]
pub struct ResizableSecond<'u, 'a> {
    split: Splitter<'u, 'a>,
    size: &'u mut f32,
    min: f32,
}

impl<'a> Ui<'a> {
    /// Two panes side by side with a draggable divider.
    ///
    /// `size` is the first pane's width in logical pixels, written back when the user moves the
    /// divider. The split fills its space and the second pane takes the rest.
    ///
    /// The divider takes the focus, showing the focus ring when reached from the keyboard. Arrow
    /// keys move it, and Home and End go to the [`min`](Resizable::min) and
    /// [`max`](Resizable::max) limits.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut sidebar = 200.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.resizable(&mut sidebar)
    ///     .first(|ui| {
    ///         ui.text("Sidebar");
    ///     })
    ///     .second(|ui| {
    ///         ui.text("Content");
    ///     });
    /// # });
    /// ```
    pub fn resizable<'u>(&'u mut self, size: &'u mut f32) -> Resizable<'u, 'a> {
        Resizable {
            split: self.splitter(),
            size,
            min: 0.0,
            max: f32::INFINITY,
        }
    }
}

impl<'u, 'a> Resizable<'u, 'a> {
    /// Stacks the panes, first on top. `size` is then the first pane's height.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut top = 160.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.resizable(&mut top)
    ///     .vertical()
    ///     .first(|ui| {
    ///         ui.text("Editor");
    ///     })
    ///     .second(|ui| {
    ///         ui.text("Output");
    ///     });
    /// # });
    /// ```
    pub fn vertical(mut self) -> Self {
        self.split.set_vertical();
        self
    }

    /// The smallest size of the first pane. The second pane keeps at least the same size.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut sidebar = 200.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.resizable(&mut sidebar).min(120).first(|_| {}).second(|_| {});
    /// # });
    /// ```
    pub fn min(mut self, size: impl Length) -> Self {
        self.min = size.px();
        self
    }

    /// The largest size of the first pane.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut sidebar = 200.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.resizable(&mut sidebar).max(360).first(|_| {}).second(|_| {});
    /// # });
    /// ```
    pub fn max(mut self, size: impl Length) -> Self {
        self.max = size.px();
        self
    }

    /// Declares the first pane, a clipping column, followed by the divider.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut sidebar = 200.0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.resizable(&mut sidebar)
    ///     .first(|ui| {
    ///         ui.text("Sidebar");
    ///     })
    ///     .second(|_| {});
    /// # });
    /// ```
    pub fn first(self, f: impl FnOnce(&mut Ui<'a>)) -> ResizableSecond<'u, 'a> {
        let shown = *self.size;
        let pane = SplitterPanel::new().size(shown).min(self.min).max(self.max);
        let split = self.split.sizes(&[shown, Splitter::FILL]).panel(pane, f);
        ResizableSecond {
            split,
            size: self.size,
            min: self.min,
        }
    }
}

impl<'a> ResizableSecond<'_, 'a> {
    /// Declares the second pane and returns the result of `f`.
    ///
    /// The pane is a clipping column taking the remaining space.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut sidebar = 200.0;
    /// # cpui::doctest::show(move |ui| {
    /// let rows = ui.resizable(&mut sidebar).first(|_| {}).second(|ui| {
    ///     ui.text("Content");
    ///     3
    /// });
    /// assert_eq!(rows, 3);
    /// # });
    /// ```
    pub fn second<R>(self, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        let ResizableSecond { split, size, min } = self;
        let (split, result) = split.panel_result(SplitterPanel::new().min(min), f);
        let response = split.end();
        // The window fitting the split changes only the shown size, not the caller's value.
        if response.changed
            && let Some(&first) = response.sizes.first()
        {
            *size = first;
        }
        result
    }
}
