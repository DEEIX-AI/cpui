//! Buttons.

use std::fmt::Display;
use std::ops::Range;

use cpui_render::Color;

use super::{Element, IconName, Kind, Response, Size, Ui, Widget};
use crate::action::{Action, ActionKey};
use crate::element::Content;
use crate::input::{KeySet, Shortcut};
use crate::style::{Length, Sizing, Style};

/// The look of a button.
///
/// # Examples
///
/// ```
/// # use cpui::ButtonVariant;
/// # let destructive = true;
/// # cpui::doctest::show(move |ui| {
/// let variant = if destructive {
///     ButtonVariant::Danger
/// } else {
///     ButtonVariant::Primary
/// };
/// ui.button("Apply").variant(variant);
/// # });
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ButtonVariant {
    /// The main action: accent background.
    Primary,
    /// An ordinary action: [`Theme::secondary`](crate::Theme::secondary) background.
    #[default]
    Secondary,
    /// A transparent button with a border.
    Outline,
    /// No background until hovered.
    Ghost,
    /// A destructive action: red background.
    Danger,
    /// Accent text without a background.
    Link,
}

/// A button made by [`Ui::button`], set up through [`Element`].
///
/// # Examples
///
/// ```
/// # use cpui::IconName;
/// # cpui::doctest::show(move |ui| {
/// ui.button("Save").primary().w_fill();
/// ui.button("Cancel").outline().small();
/// ui.button("Delete").icon(IconName::Trash).danger().disabled(true);
/// # });
/// ```
#[derive(Debug, Clone)]
pub struct Button {
    text: Range<u32>,
    width: Sizing,
    variant: ButtonVariant,
    size: Size,
    /// `DisCometix` patch: a horizontal padding other than the size's own.
    padding: Option<f32>,
    /// `DisCometix` patch: a height other than the size's own.
    height: Option<f32>,
    /// `DisCometix` patch: a text and icon color other than the variant's own.
    text_color: Option<Color>,
    icon: Option<IconName>,
    icon_end: Option<IconName>,
    icon_only: bool,
    loading: bool,
    /// The action triggered on click and its first key.
    action: Option<(ActionKey, Option<Shortcut>)>,
}

impl<'a> Ui<'a> {
    /// A button showing `text`. It is neutral unless a variant such as
    /// [`primary`](Element::primary) is set.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut count = 0;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Add one").clicked() {
    ///     count += 1;
    /// }
    /// ui.text(format_args!("Clicked {count} times"));
    /// # });
    /// ```
    pub fn button(&mut self, text: impl Display) -> Element<'_, 'a, Button> {
        let text = self.push_text(text);
        self.button_from(text)
    }

    pub(crate) fn button_from(&mut self, text: Range<u32>) -> Element<'_, 'a, Button> {
        let button = Button {
            text,
            width: Sizing::Fit,
            variant: ButtonVariant::default(),
            size: Size::Medium,
            padding: None,
            height: None,
            text_color: None,
            icon: None,
            icon_end: None,
            icon_only: false,
            loading: false,
            action: None,
        };
        Element::new(self, button)
    }
}

impl Element<'_, '_, Button> {
    /// The look.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::ButtonVariant;
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Cancel").variant(ButtonVariant::Ghost);
    /// # });
    /// ```
    pub fn variant(self, variant: ButtonVariant) -> Self {
        self.with(|b| b.variant = variant)
    }

    /// The main action: accent background.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Save").primary();
    /// # });
    /// ```
    pub fn primary(self) -> Self {
        self.variant(ButtonVariant::Primary)
    }

    /// A transparent button with a border.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Export").outline();
    /// # });
    /// ```
    pub fn outline(self) -> Self {
        self.variant(ButtonVariant::Outline)
    }

    /// No background until hovered.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("More").ghost();
    /// # });
    /// ```
    pub fn ghost(self) -> Self {
        self.variant(ButtonVariant::Ghost)
    }

    /// A destructive action.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Delete account").danger();
    /// # });
    /// ```
    pub fn danger(self) -> Self {
        self.variant(ButtonVariant::Danger)
    }

    /// Accent text without a background.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().children(|ui| {
    ///     ui.text("No account yet?");
    ///     ui.button("Sign up").link();
    /// });
    /// # });
    /// ```
    pub fn link(self) -> Self {
        self.variant(ButtonVariant::Link)
    }

    /// The small size.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Edit").outline().small();
    /// # });
    /// ```
    pub fn small(self) -> Self {
        self.with(|b| b.size = Size::Small)
    }

    /// The large size.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Get started").primary().large();
    /// # });
    /// ```
    pub fn large(self) -> Self {
        self.with(|b| b.size = Size::Large)
    }

    /// The size of the widget this button belongs to.
    pub(crate) fn control_size(self, size: Size) -> Self {
        self.with(|b| b.size = size)
    }

    /// The horizontal padding, instead of the one the size sets.
    ///
    /// `DisCometix` patch: the app lines its buttons up with gpui's, whose padding differs from the
    /// theme's; defaults to the size's own, so buttons without it look as before.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Reply").primary().padding(16);
    /// # });
    /// ```
    pub fn padding(self, padding: impl Length) -> Self {
        self.with(|b| b.padding = Some(padding.px().max(0.0)))
    }

    /// The height, instead of the one the size sets.
    ///
    /// `DisCometix` patch: the app's buttons follow gpui's control heights; defaults to the size's
    /// own, so buttons without it look as before.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Post").primary().height(32);
    /// # });
    /// ```
    pub fn height(self, height: impl Length) -> Self {
        self.with(|b| b.height = Some(height.px().max(1.0)))
    }

    /// The text and icon color, instead of the variant's own.
    ///
    /// `DisCometix` patch: the app's quiet actions (such as clearing the search history) use the
    /// theme's secondary text color the way gpui's buttons do; defaults to the variant's own, so
    /// buttons without it look as before.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// let muted = ui.theme().muted_foreground;
    /// ui.button("Clear").ghost().text_color(muted);
    /// # });
    /// ```
    pub fn text_color(self, color: Color) -> Self {
        self.with(|b| b.text_color = Some(color))
    }

    /// The width; a plain length is a fixed width.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("OK").w(120);
    /// # });
    /// ```
    pub fn w(self, width: impl Into<Sizing>) -> Self {
        let width = width.into();
        self.with(|b| b.width = width)
    }

    /// Takes the remaining width.
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().w(240).children(|ui| {
    ///     ui.button("Sign in").primary().w_fill();
    /// });
    /// # });
    /// ```
    pub fn w_fill(self) -> Self {
        self.w(Sizing::FILL)
    }

    /// Shows the icon `icon` before the text.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("New").icon(IconName::Plus).primary();
    /// ui.button("Delete").icon(IconName::Trash).danger();
    /// # });
    /// ```
    pub fn icon(self, icon: IconName) -> Self {
        self.with(|b| b.icon = Some(icon))
    }

    /// Shows the icon `icon` after the text.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Next").icon_end(IconName::ChevronRight);
    /// # });
    /// ```
    pub fn icon_end(self, icon: IconName) -> Self {
        self.with(|b| b.icon_end = Some(icon))
    }

    /// Shows only the icon; the text stays the accessible name. Without an icon the text shows.
    ///
    /// Add a [`tooltip`](Element::tooltip): debug builds check for one.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Refresh").icon(IconName::Refresh).ghost().icon_only().tooltip("Refresh");
    /// # });
    /// ```
    pub fn icon_only(self) -> Self {
        self.with(|b| b.icon_only = true)
    }

    /// While `loading`, shows a spinner in place of the icon and ignores clicks.
    ///
    /// # Examples
    ///
    /// ```
    /// # let saving = true;
    /// # cpui::doctest::show(move |ui| {
    /// ui.button("Save").primary().loading(saving);
    /// # });
    /// ```
    pub fn loading(self, loading: bool) -> Self {
        self.with(|b| b.loading = loading).disabled(loading)
    }

    /// Triggers `action` on click; handle it in [`Ui::action`], together with the action's keys.
    /// The button is disabled while the action is ([`Ui::set_action_enabled`]).
    ///
    /// The tooltip shows the action's first key, using the button's text if it has none. A later
    /// [`tooltip`](Element::tooltip) replaces both.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// cpui::actions! {
    ///     enum Command {
    ///         Rescan = "rescan",
    ///     }
    /// }
    ///
    /// # cpui::doctest::show(move |ui| {
    /// if ui.action(Command::Rescan) {
    ///     // Scan again.
    /// }
    /// ui.button("Rescan").icon(IconName::Refresh).action(Command::Rescan);
    /// # });
    /// ```
    pub fn action<A: Action>(mut self, action: A) -> Self {
        let action = ActionKey::of(action);
        let key = self.ui.ctx.keymap().first_key(action);
        let enabled = self.ui.ctx.action_enabled(action);
        if key.is_some() && self.tooltip.is_none() {
            self.tooltip = Some(self.spec().text.clone());
        }
        self.tooltip_key = key;
        self.with(|b| b.action = Some((action, key))).disabled(!enabled)
    }
}

impl Widget for Button {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let id = ui.next_id(Kind::Button);
        let disabled = ui.disabled;
        let mut response = ui.respond(id);
        let (focused, ring) = ui.take_focus(id, KeySet::ACTIVATE);
        if ui.activated(focused) {
            response.activate();
        }
        if response.clicked
            && let Some((action, _)) = self.action
        {
            ui.ctx.trigger(action);
        }
        let t = ui.ctx.theme;
        let hover = ui.ctx.animate(id, 0, if response.hovered { 1.0 } else { 0.0 });
        let clear = t.muted.alpha(0.0);
        // (background, hover, pressed, text, border).
        let (bg, over, down, text, border) = match self.variant {
            ButtonVariant::Primary => (
                t.accent,
                t.accent_hover,
                t.accent_active,
                t.accent_foreground,
                None,
            ),
            ButtonVariant::Danger => (
                t.danger,
                t.danger_hover,
                t.danger_active,
                t.danger_foreground,
                None,
            ),
            ButtonVariant::Secondary => (
                t.secondary,
                t.secondary.mix(t.secondary_foreground, 0.05),
                t.secondary.mix(t.secondary_foreground, 0.1),
                t.secondary_foreground,
                None,
            ),
            ButtonVariant::Outline => (
                t.surface,
                t.muted,
                t.muted.mix(t.foreground, 0.06),
                t.foreground,
                Some(t.border_strong),
            ),
            ButtonVariant::Ghost => (
                clear,
                t.muted,
                t.muted.mix(t.foreground, 0.06),
                t.foreground,
                None,
            ),
            ButtonVariant::Link => (
                clear,
                clear,
                clear,
                t.accent.mix(t.accent_hover, hover),
                None,
            ),
        };
        let mut background = if response.pressed {
            down
        } else {
            bg.mix(over, hover)
        };
        let mut text = text;
        // DisCometix patch: a disabled primary button fades to a tint of the accent with muted
        // text, matching gpui's, instead of the whole button at half opacity.
        let primary_disabled = disabled && !self.loading && self.variant == ButtonVariant::Primary;
        if primary_disabled {
            background = t.accent.alpha(0.15);
            text = t.muted_foreground.alpha(0.5);
        }
        // DisCometix patch: an explicit text color replaces the variant's own.
        if let Some(color) = self.text_color {
            text = color;
        }
        let (height, px, size) = (
            self.height.unwrap_or_else(|| self.size.height(&t)),
            self.padding.unwrap_or_else(|| self.size.padding(&t)),
            self.size.font(&t),
        );
        let px = if self.variant == ButtonVariant::Link && self.padding.is_none() {
            2.0
        } else {
            px
        };
        let mut style = Style::row()
            .w(self.width)
            .h(height)
            .px(px)
            .rounded(t.radius)
            .bg(background)
            .center();
        if let Some(border) = border {
            style = style.border(1, border);
        }
        style = style.dimmed(&t, disabled && !self.loading && !primary_disabled);
        style = style.focus_ring(&t, ring);
        let icon_size = size + 2.0;
        let icon = if self.loading { None } else { self.icon };
        let has_icon = self.loading || icon.is_some();
        let icon_only = self.icon_only && has_icon;
        debug_assert!(
            !icon_only || ui.tooltip_pending,
            "an icon-only button needs a tooltip"
        );
        if icon_only {
            style = style.w(height).p(0);
        } else if has_icon || self.icon_end.is_some() {
            // DisCometix patch: the gap between the icon and the text follows gpui's button,
            // 4 px small and 8 px medium or large, instead of the theme's spacing.
            style = style.gap(match self.size {
                Size::Small => 4.0,
                Size::Medium | Size::Large => 8.0,
            });
        }
        let node = ui.open(style, Content::Box);
        ui.interactive(id, node);
        if self.loading {
            ui.spinner_leaf(icon_size, text);
        } else if let Some(icon) = icon {
            ui.icon_leaf(icon, icon_size, text);
        }
        if !icon_only {
            ui.text_leaf_range(self.text.clone(), size, text, false);
            if let Some(icon) = self.icon_end {
                ui.icon_leaf(icon, icon_size, text);
            }
        }
        ui.ctx.tree.close();
        let access = ui.describe(id, node, accesskit::Role::Button);
        (access.label, access.disabled) = (self.text, disabled);
        access.shortcut = self.action.and_then(|(_, key)| key);
        response
    }
}
