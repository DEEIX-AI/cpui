//! Description list: read-only values beside their labels, such as the details of an order.

use std::fmt::{self, Debug, Display, Formatter};
use std::ops::Range;

use super::{Kind, Ui};
use crate::element::Content;
use crate::style::Style;

/// A description list, declared with [`Ui::description_list`].
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// ui.description_list().children(|list| {
///     list.item("Status").text("Shipped");
///     list.item("Ordered").text("12 May 2026");
/// });
/// # });
/// ```
#[must_use = "a description list is declared by `children`"]
pub struct DescriptionList<'u, 'a> {
    ui: &'u mut Ui<'a>,
    vertical: bool,
}

/// Declares the items of a [`DescriptionList`], passed to the closure of
/// [`DescriptionList::children`].
pub struct DescriptionListUi<'u, 'a> {
    ui: &'u mut Ui<'a>,
    /// The width of the label column, or `None` with each label above its value.
    column: Option<f32>,
    /// The width of the widest label declared so far.
    widest: f32,
}

/// A label waiting for its value; created by [`DescriptionListUi::item`].
///
/// # Examples
///
/// ```
/// # cpui::doctest::show(move |ui| {
/// ui.description_list().children(|list| {
///     list.item("Version").text("0.3.0");
/// });
/// # });
/// ```
#[must_use = "an item is placed by `text` or `children`"]
pub struct DescriptionItem<'u, 'a> {
    ui: &'u mut Ui<'a>,
    label: Range<u32>,
    /// The font size of the label.
    size: f32,
    column: Option<f32>,
}

impl Debug for DescriptionList<'_, '_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("DescriptionList")
            .field("vertical", &self.vertical)
            .finish_non_exhaustive()
    }
}

impl Debug for DescriptionListUi<'_, '_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("DescriptionListUi").finish_non_exhaustive()
    }
}

impl Debug for DescriptionItem<'_, '_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.debug_struct("DescriptionItem").finish_non_exhaustive()
    }
}

impl<'a> Ui<'a> {
    /// Read-only values beside their labels, such as the details of an order or a file. The
    /// labels are muted and form a column as wide as the widest, and long values wrap beside it.
    ///
    /// Screen readers read it as a description list, each label as the term its value describes.
    /// For values the user edits, use a [`form`](Ui::form); for many records with the same
    /// values, a [`table`](Ui::table).
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut opened = false;
    /// # cpui::doctest::show(move |ui| {
    /// ui.description_list().children(|list| {
    ///     list.item("Status").children(|ui| {
    ///         ui.badge("Shipped").success();
    ///     });
    ///     list.item("Customer").children(|ui| {
    ///         opened |= ui.button("Ada Lovelace").link().clicked();
    ///     });
    ///     list.item("Ordered").text("12 May 2026");
    /// });
    /// # });
    /// ```
    pub fn description_list(&mut self) -> DescriptionList<'_, 'a> {
        DescriptionList {
            ui: self,
            vertical: false,
        }
    }
}

impl<'a> DescriptionList<'_, 'a> {
    /// Puts each label above its value, as for a narrow panel.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.description_list().vertical().children(|list| {
    ///     list.item("Location").text("~/Documents/Invoices");
    ///     list.item("Size").text("1.2 MB");
    /// });
    /// # });
    /// ```
    pub fn vertical(mut self) -> Self {
        self.vertical = true;
        self
    }

    /// Declares the items with `f`, returning what it returns.
    ///
    /// # Examples
    ///
    /// ```
    /// # let details = [("Width", 1920), ("Height", 1080)];
    /// # cpui::doctest::show(move |ui| {
    /// ui.description_list().children(|list| {
    ///     for (label, pixels) in details {
    ///         list.item(label).text(format_args!("{pixels} px"));
    ///     }
    /// });
    /// # });
    /// ```
    pub fn children<R>(self, f: impl FnOnce(&mut DescriptionListUi<'_, 'a>) -> R) -> R {
        let DescriptionList { ui, vertical } = self;
        let gap = ui.ctx.theme.spacing * 1.5;
        let id = ui.next_id(Kind::Container);
        let width = ui.ctx.forms.get(&id).map_or(0.0, |&(width, _)| width);
        let node = ui.open(Style::column().w_fill().gap(gap), Content::Box);
        let (result, widest) = ui.nested(id, |ui| {
            let mut list = DescriptionListUi {
                ui,
                column: (!vertical).then_some(width),
                widest: 0.0,
            };
            let result = f(&mut list);
            (result, list.widest)
        });
        ui.ctx.tree.close();
        if !vertical {
            // Build again if the label column width changed, as a form does.
            ui.ctx.relayout |= widest != width;
            let frame = ui.ctx.frames;
            ui.ctx.forms.insert(id, (widest, frame));
        }
        ui.describe(id, node, accesskit::Role::DescriptionList);
        result
    }
}

impl<'a> DescriptionListUi<'_, 'a> {
    /// An item named `label`, whose value is given to [`text`](DescriptionItem::text) or
    /// declared by [`children`](DescriptionItem::children).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.description_list().children(|list| {
    ///     list.item("Kind").text("PNG image");
    /// });
    /// # });
    /// ```
    pub fn item(&mut self, label: impl Display) -> DescriptionItem<'_, 'a> {
        let ui = &mut *self.ui;
        let label = ui.push_text(label);
        let size = ui.text_size.unwrap_or(ui.ctx.theme.font_size);
        if self.column.is_some() {
            let text = &ui.ctx.strings[label.start as usize..label.end as usize];
            self.widest = self.widest.max(ui.label_width(text, size));
        }
        DescriptionItem {
            ui,
            label,
            size,
            column: self.column,
        }
    }
}

impl<'a> DescriptionItem<'_, 'a> {
    /// Places the item with `text` as its value.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.description_list().children(|list| {
    ///     list.item("Items").text(3);
    /// });
    /// # });
    /// ```
    pub fn text(self, text: impl Display) {
        self.children(|ui| {
            // As wide as its place, so that a long word such as a path breaks in it.
            ui.text(text).w_fill();
        });
    }

    /// Places the item with the value declared by `f`, such as a badge, a link or a button to
    /// copy it, and returns the result of `f`.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let copy = ui.description_list().children(|list| {
    ///     list.item("Key").children(|ui| {
    ///         ui.row().gap(8).items_center().children(|ui| {
    ///             ui.text("CPUI-2026").mono();
    ///             ui.button("Copy").small().clicked()
    ///         })
    ///     })
    /// });
    /// if copy {
    ///     ui.copy_text("CPUI-2026");
    /// }
    /// # });
    /// ```
    pub fn children<R>(self, f: impl FnOnce(&mut Ui<'a>) -> R) -> R {
        let DescriptionItem {
            ui,
            label,
            size,
            column,
        } = self;
        let t = ui.ctx.theme;
        let id = ui.next_id(Kind::Field);
        let item = match column {
            // The label is level with the first line of the value, however tall that is.
            Some(_) => Style::row().items_baseline().gap(t.spacing * 2.0),
            None => Style::column().gap(t.spacing * 0.25),
        };
        ui.open(item.w_fill(), Content::Box);
        let slot = match column {
            Some(width) => Style::row().w(width),
            None => Style::row(),
        };
        ui.open(slot, Content::Box);
        let term = ui.label_text(label.clone(), size, t.muted_foreground);
        ui.ctx.tree.close();
        ui.describe(id.with("label"), term, accesskit::Role::Term).label = label;
        let value = ui.open(Style::column().w_fill(), Content::Box);
        ui.ctx.tree.nodes[value as usize].yields = true;
        let result = ui.nested(id, f);
        ui.ctx.tree.close();
        ui.ctx.tree.close();
        ui.describe(id, value, accesskit::Role::Definition);
        result
    }
}
