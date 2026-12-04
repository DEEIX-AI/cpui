//! Single-line and multiline text inputs with selection, clipboard, caret placement and IME.

use std::fmt::Display;
use std::ops::Range;

use cpui_render::{Font, Rect};

use super::scroll::ScrollMetrics;
use super::{Element, IconName, Kind, Response, Size, Ui, Widget};
use crate::context::ImeTarget;
use crate::edit::Cursor;
use crate::element::Content;
use crate::input::CursorIcon;
use crate::input::KeySet;
use crate::layout::Pin;
use crate::style::{Sizing, Style};

mod editor;
mod state;

use editor::{Editor, Layout};

/// The scrollbar of a multiline input, sized and colored as in scroll areas.
const BAR: f32 = 6.0;
const BAR_INSET: f32 = 2.0;
const BAR_MIN: f32 = 24.0;

/// A programmatic edit of a text input's content, applied at its caret.
///
/// Composer's markdown toolbar, emoji completion and upload insertion
/// need to edit the text where the caret is, which only the input itself knows.
/// Queue one with [`Element::edit_slot`]; the input applies and takes it in its next pass.
///
/// # Examples
///
/// ```
/// # let mut notes = String::new();
/// # let mut edit = Some(cpui::SelectionEdit::Insert("**bold**".into()));
/// # cpui::doctest::show(move |ui| {
/// ui.text_input(&mut notes).multiline(3).edit_slot(&mut edit);
/// # });
/// ```
#[derive(Debug, Clone)]
pub enum SelectionEdit {
    /// Inserts `text` at the caret, replacing the selection; the caret moves after it.
    Insert(String),
    /// Wraps the selection in `before`/`after`. An empty selection inserts the fallback
    /// between them and selects it, so typing replaces it.
    Wrap {
        /// In front of the selection.
        before: String,
        /// Behind the selection.
        after: String,
        /// Inserted and selected when the selection is empty.
        fallback: String,
    },
    /// Removes up to `len` bytes before the caret, then inserts `text`: an autocomplete
    /// replacing the partial word it was triggered on. The selection is collapsed first.
    ReplaceBefore {
        /// How many bytes before the caret to remove; clamped to a char boundary.
        len: usize,
        /// What replaces them; the caret moves after it.
        text: String,
    },
    /// Replaces the byte range `start..end` with `text` and puts the caret at byte `caret` of
    /// the text as it is after the edit: a Markdown rule that rewrites the line around the
    /// caret (list continuation, fences, indentation).
    Replace {
        /// First byte to replace; clamped to a char boundary and to the value's length.
        start: usize,
        /// End of the replaced range; clamped the same way, never before `start`.
        end: usize,
        /// What replaces them.
        text: String,
        /// Where the caret goes, in bytes of the text after the edit.
        caret: usize,
    },
}

/// What a text input reports about its caret every pass, for completion popovers and
/// Markdown editing rules.
///
/// The screen position of the caret is computed by the input itself; apps
/// place a caret-following popover below [`rect`](EditAnchor::rect) and edit the line around
/// [`caret`](EditAnchor::caret).
#[derive(Debug, Clone, Copy, Default)]
pub struct EditAnchor {
    /// The caret's byte position in the value.
    pub caret: usize,
    /// The selection's byte range, start to end; both equal to the caret when collapsed.
    pub selection: (usize, usize),
    /// The caret's rectangle in window logical pixels, one line high.
    pub rect: Rect,
}

/// A text input, declared with [`Ui::text_input`].
///
/// # Examples
///
/// ```
/// # let mut notes = String::new();
/// # cpui::doctest::show(move |ui| {
/// ui.text_input(&mut notes).placeholder("Notes").multiline(4).w(320);
/// # });
/// ```
#[derive(Debug)]
pub struct TextInput<'v> {
    value: &'v mut String,
    placeholder: Range<u32>,
    width: Sizing,
    rows: Option<u32>,
    autofocus: bool,
    /// No frame or padding: the editable part of a combobox, which draws the frame.
    bare: bool,
    password: bool,
    revealable: bool,
    read_only: bool,
    max_length: Option<usize>,
    icon: Option<IconName>,
    icon_end: Option<IconName>,
    clearable: bool,
    size: Size,
    /// A programmatic edit queued by the app, applied and taken once.
    edit_slot: Option<&'v mut Option<SelectionEdit>>,
    /// The caret's byte position is written here every pass.
    report: Option<&'v mut usize>,
    /// The caret, selection and caret rectangle are written here every pass.
    anchor: Option<&'v mut EditAnchor>,
    /// The visible scroll range of the text is written here every pass.
    report_scroll: Option<&'v mut ScrollMetrics>,
    /// No frame, background or padding, like `bare`, but still a text input.
    unframed: bool,
    /// Show a scrollbar while a multiline input's text overflows.
    scrollbar: bool,
    /// The narrowest the text may be, in logical pixels; see [`Element::min_text_width`].
    min_text: f32,
}

impl<'a> Ui<'a> {
    /// A text area editing `value`: three rows of wrapping text, in which Enter starts a new
    /// line. The same as [`text_input`](Self::text_input) with
    /// [`multiline(3)`](Element::multiline); call `multiline` for another number of rows.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut notes = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.textarea(&mut notes).placeholder("Notes");
    /// ui.textarea(&mut notes).multiline(6);
    /// # });
    /// ```
    pub fn textarea<'u>(&'u mut self, value: &'u mut String) -> Element<'u, 'a, TextInput<'u>> {
        self.text_input(value).multiline(3)
    }

    /// A text input editing `value`.
    ///
    /// It fills the width by default and takes focus on click, then typing, IME input and editing
    /// keys. Enter in a single line sets [`submitted`](Element::submitted).
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut query = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// if ui.text_input(&mut query).placeholder("Search").submitted() {
    ///     // Start searching after Enter.
    /// }
    /// # });
    /// ```
    pub fn text_input<'u>(&'u mut self, value: &'u mut String) -> Element<'u, 'a, TextInput<'u>> {
        let input = TextInput {
            value,
            placeholder: 0..0,
            width: Sizing::FILL,
            rows: None,
            autofocus: false,
            bare: false,
            password: false,
            revealable: false,
            read_only: false,
            max_length: None,
            icon: None,
            icon_end: None,
            clearable: false,
            size: Size::Medium,
            edit_slot: None,
            report: None,
            anchor: None,
            report_scroll: None,
            unframed: false,
            scrollbar: true,
            min_text: 0.0,
        };
        Element::new(self, input)
    }
}

impl Element<'_, '_, TextInput<'_>> {
    /// Text shown while empty.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut email = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut email).placeholder("name@example.com");
    /// # });
    /// ```
    pub fn placeholder(mut self, text: impl Display) -> Self {
        let range = self.ui.push_text(text);
        self.spec().placeholder = range;
        self
    }

    /// The width; a plain length is a fixed width.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut code = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut code).placeholder("Code").w(120);
    /// # });
    /// ```
    pub fn w(self, width: impl Into<Sizing>) -> Self {
        let width = width.into();
        self.with(|i| i.width = width)
    }

    /// Takes the remaining width (the default).
    ///
    /// # Examples
    ///
    /// ```
    /// # cpui::doctest::show(move |ui| {
    /// ui.row().w_fill().gap(8).children(|ui| {
    ///     ui.text("Name");
    ///     ui.text_input(&mut String::new()).w_fill();
    /// });
    /// # });
    /// ```
    pub fn w_fill(self) -> Self {
        self.w(Sizing::FILL)
    }

    /// The theme's small control height and note font size.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut filter = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut filter).placeholder("Filter").small();
    /// # });
    /// ```
    pub fn small(self) -> Self {
        self.with(|i| i.size = Size::Small)
    }

    /// The theme's large control height.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut query = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut query).placeholder("Search everything").large();
    /// # });
    /// ```
    pub fn large(self) -> Self {
        self.with(|i| i.size = Size::Large)
    }

    /// The size of the widget this input belongs to.
    pub(crate) fn control_size(self, size: Size) -> Self {
        self.with(|i| i.size = size)
    }

    /// Room for text `width` wide, whatever room the input is given.
    pub(crate) fn min_text_width(self, width: f32) -> Self {
        self.with(|i| i.min_text = width)
    }

    /// Shows `rows` rows of wrapping text; Enter inserts a line break.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut body = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut body).placeholder("Message").multiline(5);
    /// # });
    /// ```
    pub fn multiline(self, rows: u32) -> Self {
        self.with(|i| i.rows = Some(rows.max(1)))
    }

    /// Takes the focus when first shown.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut name = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut name).autofocus();
    /// # });
    /// ```
    pub fn autofocus(self) -> Self {
        self.with(|i| i.autofocus = true)
    }

    /// Draws the input without its own background, border and padding, for a text area inside
    /// a container that draws them.
    ///
    /// Unlike the combobox's internal `bare`, it stays a text input to
    /// assistive technology.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut body = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.column().p(12).bg_surface().bordered().rounded_lg().children(|ui| {
    ///     ui.textarea(&mut body).unframed();
    /// });
    /// # });
    /// ```
    pub fn unframed(self) -> Self {
        self.with(|i| i.unframed = true)
    }

    /// Shows a scrollbar at the end of a multiline input while its text overflows (the default),
    /// and hides it while `show` is false.
    ///
    /// The thumb fades in while the input is hovered, focused or dragged, and
    /// can be dragged; it scrolls the text without moving the caret, until typing or a click in
    /// the text brings the caret back into view. Single-line inputs never show one.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut body = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.textarea(&mut body).scrollbar(false);
    /// # });
    /// ```
    pub fn scrollbar(self, show: bool) -> Self {
        self.with(|i| i.scrollbar = show)
    }

    /// The placeholder, as text already in the frame's strings.
    pub(super) fn placeholder_range(mut self, text: Range<u32>) -> Self {
        self.spec().placeholder = text;
        self
    }

    /// Drops the frame and the padding, for a widget that draws them around the input, and
    /// describes the input as a combobox.
    pub(super) fn bare(self) -> Self {
        self.with(|i| i.bare = true)
    }

    /// Draws every character as a dot.
    ///
    /// Copy and cut are blocked, assistive technology gets dots, and it is always single-line.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut secret = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut secret).placeholder("Password").password();
    /// # });
    /// ```
    pub fn password(self) -> Self {
        self.with(|i| i.password = true)
    }

    /// Adds a button to a [password](Self::password) input that shows what was typed, and
    /// hides it again. The input starts hidden. Ignored without `password`.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut secret = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut secret).password().revealable();
    /// # });
    /// ```
    pub fn revealable(self) -> Self {
        self.with(|i| i.revealable = true)
    }

    /// Makes the text read-only.
    ///
    /// The input still takes the focus, and its text can be selected and copied.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut token = String::from("a1b2-c3d4");
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut token).read_only();
    /// # });
    /// ```
    pub fn read_only(self) -> Self {
        self.with(|i| i.read_only = true)
    }

    /// Limits typing and pasting to `length` characters.
    ///
    /// Longer existing text is left as it is.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut code = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut code).placeholder("6-digit code").max_length(6);
    /// # });
    /// ```
    pub fn max_length(self, length: usize) -> Self {
        self.with(|i| i.max_length = Some(length))
    }

    /// An icon before the text. A multiline input ignores it.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # let mut query = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut query).placeholder("Search").icon(IconName::Search);
    /// # });
    /// ```
    pub fn icon(self, icon: IconName) -> Self {
        self.with(|i| i.icon = Some(icon))
    }

    /// An icon after the text. A multiline input ignores it.
    ///
    /// # Examples
    ///
    /// ```
    /// # use cpui::IconName;
    /// # let mut path = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut path).icon_end(IconName::Folder);
    /// # });
    /// ```
    pub fn icon_end(self, icon: IconName) -> Self {
        self.with(|i| i.icon_end = Some(icon))
    }

    /// Shows a clear button at the end while there is text.
    ///
    /// Clearing reports [`changed`](Element::changed), keeping focus. Ignored if multiline.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut query = String::new();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut query).placeholder("Filter").clearable();
    /// # });
    /// ```
    pub fn clearable(self) -> Self {
        self.with(|i| i.clearable = true)
    }
}

// These two tie the slot's lifetime to the input's value lifetime,
// which the shared anonymous-lifetime impl above cannot express.
impl<'u, 'a> Element<'u, 'a, TextInput<'u>> {
    /// Applies the queued [`SelectionEdit`] at the caret and takes it out of the slot.
    ///
    /// Ignored while [`read_only`](Self::read_only). Applied before the frame's typed input,
    /// at most once even across rebuild passes.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut notes = String::new();
    /// # let mut edit = None;
    /// # cpui::doctest::show(move |ui| {
    /// if ui.button("Bold").clicked() {
    ///     edit = Some(cpui::SelectionEdit::Wrap {
    ///         before: "**".into(), after: "**".into(), fallback: "bold".into(),
    ///     });
    /// }
    /// ui.text_input(&mut notes).multiline(3).edit_slot(&mut edit);
    /// # });
    /// ```
    pub fn edit_slot(self, slot: &'u mut Option<SelectionEdit>) -> Self {
        self.with(|i| i.edit_slot = Some(slot))
    }

    /// Writes the caret's byte position into `slot` every pass.
    ///
    /// Completion-style features use it to find the text being typed at the caret.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut notes = String::new();
    /// # let mut caret = 0;
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut notes).multiline(3).report_caret(&mut caret);
    /// # });
    /// ```
    pub fn report_caret(self, slot: &'u mut usize) -> Self {
        self.with(|i| i.report = Some(slot))
    }

    /// Writes the caret's byte position, the selection's byte range and the caret's rectangle
    /// in window logical pixels into `slot` every pass.
    ///
    /// Caret-following completion popovers place themselves at
    /// [`EditAnchor::rect`]; Markdown editing rules read the caret and selection.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut notes = String::new();
    /// # let mut anchor = cpui::EditAnchor::default();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut notes).multiline(3).report_edit_anchor(&mut anchor);
    /// # });
    /// ```
    pub fn report_edit_anchor(self, slot: &'u mut EditAnchor) -> Self {
        self.with(|i| i.anchor = Some(slot))
    }

    /// Writes the text's visible scroll range into `slot` every pass.
    ///
    /// The markdown editor's split preview follows the source's scroll
    /// position, which only a multiline input knows.
    ///
    /// # Examples
    ///
    /// ```
    /// # let mut notes = String::new();
    /// # let mut scroll = cpui::ScrollMetrics::default();
    /// # cpui::doctest::show(move |ui| {
    /// ui.text_input(&mut notes).multiline(3).report_scroll(&mut scroll);
    /// # });
    /// ```
    pub fn report_scroll(self, slot: &'u mut ScrollMetrics) -> Self {
        self.with(|i| i.report_scroll = Some(slot))
    }
}

impl Widget for TextInput<'_> {
    fn show(self, ui: &mut Ui<'_>) -> Response {
        let TextInput {
            value,
            placeholder,
            width,
            rows,
            autofocus,
            bare,
            password,
            revealable,
            read_only,
            max_length,
            icon,
            icon_end,
            clearable,
            size: control,
            edit_slot,
            report,
            anchor,
            report_scroll,
            unframed,
            scrollbar,
            min_text,
        } = self;
        let rows = if password { None } else { rows };
        let id = ui.next_id(Kind::Input);
        let disabled = ui.disabled;
        if autofocus && !disabled && ui.ctx.full_rect_of(id).is_none() {
            ui.ctx.request_widget_focus(id);
        }
        let mut response = ui.respond(id);
        let theme = ui.ctx.theme;
        let size = control.font(&theme);
        let line = ui.glyph_height(size);
        let pad = (
            control.padding(&theme) * 10.0 / 14.0,
            ((control.height(&theme) - line) / 2.0).max(2.0),
        );
        let multiline = rows.is_some();
        // Icons or a clear button move the border to the outer row and drop the side padding.
        let revealable = password && revealable;
        let grouped =
            !multiline && (icon.is_some() || icon_end.is_some() || clearable || revealable);
        // A bare frame has no room for the icons of a grouped input: keep the frame then.
        let unframed = unframed && !grouped;
        let pad = if bare || unframed { (0.0, 0.0) } else { pad };
        let inset = if grouped { 0.0 } else { pad.0 };
        let (group, clear) = (id.with("group"), id.with("clear"));
        let clear_response = ui.respond(clear);
        let cleared = clearable && !read_only && clear_response.clicked;
        let focus_group = grouped && (cleared || ui.respond(group).clicked);
        let clear_hover = grouped && clear_response.hovered;
        // Shown as typed while its button is on; hidden again when the input goes away.
        let reveal = id.with("reveal");
        let frame = ui.ctx.frames;
        let mut revealed = revealable && ui.ctx.toggles.get(&reveal).is_some_and(|&(on, _)| on);
        let reveal_response = revealable.then(|| ui.respond(reveal));
        if reveal_response.is_some_and(|r| r.clicked) {
            revealed = !revealed;
        }
        if revealable {
            ui.ctx.toggles.insert(reveal, (revealed, frame));
        }
        let focus_group = focus_group || reveal_response.is_some_and(|r| r.clicked);
        let reveal_hover = reveal_response.is_some_and(|r| r.hovered);
        let last = response.last_rect;
        let view = (last.w - 2.0 * inset, last.h - 2.0 * pad.1);
        // A multiline input cannot wrap without a width; rebuild after layout.
        if multiline && last.w <= 0.0 {
            ui.ctx.relayout = true;
        }

        // The text and its caret, as the pointer, touch and keys change them this frame.
        let ctx = &mut *ui.ctx;
        // Keep the undo history alive across this frame's build passes.
        let history = id.with("history");
        state::keep(&mut *ctx, history);
        let kept = ctx.carets.get(&id).map(|&(cursor, scroll, _)| (cursor, scroll));
        let mut scroll = kept.map_or((0.0, 0.0), |(_, scroll)| scroll);
        let (wrapped, lines) = match multiline {
            true => ctx.wraps.remove(&id).map(|(w, l, _)| (w, l)).unwrap_or_default(),
            false => (Default::default(), std::mem::take(&mut ctx.scratch_lines)),
        };
        let mut editor = Editor {
            id,
            value,
            // Placed below, once the text is this frame's.
            cursor: Cursor::at(0),
            lines,
            wrapped,
            layout: Layout {
                renderer: ui.renderer,
                size,
                advance: match multiline {
                    true => crate::wrap::line_advance(line, size),
                    false => line,
                },
                password: password && !revealed,
            },
            // Before the width is known, only paragraphs break: a pixel would put every
            // character on a line of its own.
            wrap: multiline.then_some(if last.w > 0.0 {
                view.0.max(1.0)
            } else {
                f32::INFINITY
            }),
            multiline,
            read_only,
            max_length,
            // Undo and redo, kept per input in the context.
            history,
        };
        editor.cursor = match kept {
            Some((cursor, _)) => cursor.clamp(editor.value),
            None => Cursor::at(editor.value.len()),
        };
        let set_by_access = ctx.access_value.take_if(|(target, _)| *target == id);
        if let Some((_, text)) = set_by_access.filter(|_| !read_only) {
            let before = (editor.value.clone(), editor.cursor);
            if editor.set(text) {
                response.changed = true;
                editor.cursor = editor.cursor.clamp(editor.value);
                state::record(
                    &mut *ctx,
                    history,
                    state::EditKind::Other,
                    before,
                    editor.cursor,
                );
            }
        }
        if cleared && !editor.value.is_empty() {
            // Clearing is undoable like a cut.
            let before = (editor.value.clone(), editor.cursor);
            editor.value.clear();
            editor.cursor = editor.cursor.clamp(editor.value);
            response.changed = true;
            state::record(
                &mut *ctx,
                history,
                state::EditKind::Other,
                before,
                editor.cursor,
            );
        }
        if focus_group && !disabled {
            (ctx.focus, ctx.focus_claimed) = (Some(id), true);
        }
        // A queued programmatic edit applies once, before typed input.
        if !read_only
            && let Some(slot) = edit_slot
            && let Some(edit) = slot.take()
        {
            let before = (editor.value.clone(), editor.cursor);
            apply_selection_edit(&mut editor, edit);
            if *editor.value != before.0 {
                state::record(
                    &mut *ctx,
                    history,
                    state::EditKind::Other,
                    before,
                    editor.cursor,
                );
            }
            response.changed = true;
        }
        editor.relayout();
        let to_text =
            |(x, y): (f32, f32)| (x - last.x - inset + scroll.0, y - last.y - pad.1 + scroll.1);
        if let Some(at) = ctx.input.pointer.map(to_text).filter(|_| !disabled) {
            editor.pointer(ctx, id, at);
        }
        if !disabled {
            ctx.editables.push(id);
        }
        if ctx.touch.long_press == Some(id)
            && let Some(at) = ctx.input.pointer.map(to_text)
        {
            editor.long_press(ctx, id, at);
        }
        let focused = ctx.focus == Some(id) && !disabled;
        if focused && ctx.touch.owner == Some(id) {
            response.changed |= editor.touch(ctx, to_text);
        }
        if focused {
            ctx.claim_keys(KeySet::EDITING);
        }
        if ctx.tabbed == Some(id) {
            ctx.tabbed = None;
            editor.cursor = Cursor::all(editor.value);
        }
        if focused {
            editor.keys(ctx, &mut response);
        }

        // A scrollbar while a multiline input's text overflows. Its thumb is
        // dragged without moving the caret; the caret comes back into view on typing or a click.
        let typed = !ctx.input.text.is_empty() || !ctx.input.keys.is_empty();
        let caret_point = editor.caret_point();
        let extent = editor.lines.len() as f32 * editor.layout.advance;
        let bar = multiline && scrollbar && !disabled;
        let thumb = if bar {
            thumb_of(view.1, extent, scroll.1)
        } else {
            None
        };
        let thumb_id = id.with("thumb");
        let grab_key = id.with("thumb-grab");
        let lock_key = id.with("scroll-lock");
        // Both locals are touched every pass, so the context does not drop them between builds.
        let mut locked = state::local_mut(&mut *ctx, lock_key, || false, |locked| *locked);
        let mut grab = state::local_mut(&mut *ctx, grab_key, || 0.0, |grab| *grab);
        if thumb.is_none() {
            locked = false;
        }
        let press_on_thumb = thumb.is_some() && ctx.input.pressed && ctx.hot == Some(thumb_id);
        if press_on_thumb {
            // Keep the input focused: its keys stay live while the thumb is dragged.
            (ctx.focus, ctx.focus_claimed, ctx.focus_visible) = (Some(id), true, false);
            let top = thumb.map_or(0.0, |(top, _, _)| top);
            let at = ctx.input.pointer.map_or(top, |(_, y)| y - (last.y + pad.1 + BAR_INSET));
            grab = at - top;
            locked = true;
        }
        if ctx.active == Some(thumb_id)
            && ctx.dragged()
            && let Some((_, len, track)) = thumb
        {
            let at = ctx.input.pointer.map_or(0.0, |(_, y)| y - (last.y + pad.1 + BAR_INSET));
            if track > len {
                let t = ((at - grab) / (track - len)).clamp(0.0, 1.0);
                scroll.1 = t * (extent - view.1).max(0.0);
                locked = true;
            }
        }
        if typed || (ctx.input.pressed && !press_on_thumb) {
            locked = false;
        }
        state::local_mut(&mut *ctx, grab_key, || 0.0, |stored| *stored = grab);
        state::local_mut(&mut *ctx, lock_key, || false, |held| *held = locked);
        if locked {
            scroll.1 = scroll.1.clamp(0.0, (extent - view.1).max(0.0));
        } else {
            scroll = editor.scroll_to(caret_point, scroll, view, line);
        }
        // Report the visible scroll range, for split-preview syncing.
        if let Some(slot) = report_scroll {
            *slot = ScrollMetrics {
                offset: scroll.1,
                viewport: view.1,
                extent,
                frame: last,
            };
        }
        let cursor = editor.cursor;
        // Report the caret's byte position to the app.
        if let Some(slot) = report {
            *slot = cursor.caret;
        }
        // Report the caret, the selection and the caret's window rectangle.
        if let Some(slot) = anchor {
            let range = cursor.selection();
            *slot = EditAnchor {
                caret: cursor.caret,
                selection: (range.start, range.end),
                rect: Rect::new(
                    last.x + inset - scroll.0 + caret_point.0,
                    last.y + pad.1 - scroll.1 + caret_point.1,
                    1.0,
                    editor.layout.advance,
                ),
            };
        }
        ctx.carets.insert(id, (cursor, scroll, ctx.frames));
        // Report the selection's ends for touch handles, omitting an end scrolled out of view. A
        // long press on no text leaves only a caret, until typing or a key press.
        let collapsed = !cursor.has_selection();
        let keep =
            !collapsed || (!typed && (ctx.touch.long_press == Some(id) || ctx.touch.collapsed));
        if focused && ctx.touch.owner == Some(id) && keep {
            let origin = (last.x + inset - scroll.0, last.y + pad.1 - scroll.1);
            let range = cursor.selection();
            let ends = [range.start, range.end].map(|pos| {
                // The caret's handle stays with the caret, on the side it is drawn against.
                let (x, y) = match pos == cursor.caret {
                    true => editor.caret_point(),
                    false => editor.point(pos),
                };
                let (x, y) = (origin.0 + x, origin.1 + y);
                let inside = x >= last.x - 1.0
                    && x <= last.right() + 1.0
                    && y >= last.y - 1.0
                    && y + line <= last.bottom() + 1.0;
                inside.then_some((x, y, y + line))
            });
            ctx.touch.write(ctx.theme, true, ends, collapsed);
        }

        // The frame: its border follows hover and focus, and icons sit in an outer row.
        if response.hovered || response.pressed {
            ui.ctx.cursor = CursorIcon::Text;
        }
        let hover = ui.ctx.animate(id, 0, if response.hovered { 1.0 } else { 0.0 });
        let ring = ui.ctx.animate(id, 1, if focused { 1.0 } else { 0.0 });
        let invalid = ui.invalid;
        let advance = editor.layout.advance;
        let height = line + advance * (rows.unwrap_or(1) - 1) as f32;
        // With the caret after the text.
        let min_width = match min_text > 0.0 {
            true => min_text + 2.0 * pad.0 + 2.0,
            false => 0.0,
        };
        let framed = |base: Style| {
            base.w(width)
                .min_w(min_width)
                .h(height + 2.0 * pad.1)
                .px(pad.0)
                .rounded(theme.radius)
                .bg(theme.surface)
                .field_frame(&theme, (hover, ring, ring), invalid)
                .dimmed(&theme, disabled)
        };
        let style = if bare || unframed {
            Style::default().w(width).h(height)
        } else if grouped {
            Style::default().w(Sizing::FILL).h(height + 2.0 * pad.1).py(pad.1)
        } else {
            framed(Style::default()).py(pad.1)
        };
        let (element, text, placeholder_shown, caret) =
            editor.element(ui, placeholder, focused, caret_point, scroll);
        let filled = !editor.value.is_empty();
        let muted = theme.muted_foreground;
        let glyph = size + 2.0;
        if grouped {
            let outer = ui.open(framed(Style::row().gap(theme.spacing * 0.75)), Content::Box);
            if !disabled {
                ui.ctx.widgets.push((group, outer));
            }
            if let Some(icon) = icon {
                ui.icon_leaf(icon, glyph, muted);
            }
        }
        // The scrollbar's thumb, shown while the input is hovered, focused or
        // dragged.
        let bar_thumb = if bar {
            thumb_of(view.1, extent, scroll.1)
        } else {
            None
        };
        let shown = focused
            || response.hovered
            || ui.ctx.hot == Some(thumb_id)
            || ui.ctx.active == Some(thumb_id);
        let bar_alpha = ui.ctx.animate(thumb_id, 0, if shown { 1.0 } else { 0.0 });
        // The thumb is registered as a widget after the input, so that it wins the pointer over
        // the text under it.
        let mut bar_node = None;
        let node = if multiline {
            // A container, so that the thumb can sit inside the frame.
            let outer = ui.open(style, Content::Box);
            let inner = Style::default().w(Sizing::FILL).h(height);
            let node = ui.leaf(inner, (0.0, height), element);
            // Sets the first baseline so the text aligns with labels in a row.
            let metrics = ui.renderer.font_system().metrics(Font::ui(size));
            ui.ctx.tree.set_baseline(node, crate::paint::baseline_in(&metrics, line));
            if let Some((top, len, _)) = bar_thumb
                && bar_alpha > 0.0
            {
                let hovered = ui.ctx.hot == Some(thumb_id) || ui.ctx.active == Some(thumb_id);
                let strength = if hovered { 0.5 } else { 0.3 };
                let color = theme.foreground.alpha(strength * bar_alpha);
                let bar_style = Style::default().bg(color).rounded(BAR / 2.0);
                let pin = Pin::Right {
                    right: BAR_INSET,
                    top: pad.1 + BAR_INSET + top,
                };
                let leaf = ui.ctx.tree.pinned(bar_style, (BAR, len), pin);
                ui.ctx.elements.push(Content::Box);
                bar_node = Some(leaf);
            }
            ui.ctx.tree.close();
            outer
        } else {
            let node = ui.leaf(style, (0.0, height), element);
            // Sets the first baseline so the text aligns with labels in a row.
            let metrics = ui.renderer.font_system().metrics(Font::ui(size));
            ui.ctx.tree.set_baseline(node, crate::paint::baseline_in(&metrics, line));
            node
        };
        // Only an editable input asks for the IME and soft keyboard; read-only text is still
        // selected and copied through keys and touch.
        if focused && !read_only {
            ui.ctx.ime = Some(ImeTarget { id, node, caret });
        }
        ui.interactive(id, node);
        if let Some(bar_node) = bar_node {
            ui.ctx.widgets.push((thumb_id, bar_node));
            ui.ctx.grabbers.push(thumb_id);
        }
        if grouped {
            if clearable && !read_only && filled {
                let color = if clear_hover { theme.foreground } else { muted };
                let button = ui.icon_leaf(IconName::Close, glyph, color);
                if !disabled {
                    ui.ctx.widgets.push((clear, button));
                    if clear_hover {
                        ui.ctx.cursor = CursorIcon::Pointer;
                    }
                }
                let label = ui.push_text(ui.ctx.locale().clear);
                let access = ui.describe(clear, button, accesskit::Role::Button);
                (access.label, access.disabled) = (label, disabled);
            }
            if revealable {
                let color = if reveal_hover {
                    theme.foreground
                } else {
                    muted
                };
                let icon = if revealed {
                    IconName::EyeOff
                } else {
                    IconName::Eye
                };
                let button = ui.icon_leaf(icon, glyph, color);
                if !disabled {
                    ui.ctx.widgets.push((reveal, button));
                    if reveal_hover {
                        ui.ctx.cursor = CursorIcon::Pointer;
                    }
                }
                let locale = ui.ctx.locale();
                let label = if revealed {
                    locale.hide_password
                } else {
                    locale.show_password
                };
                let label = ui.push_text(label);
                let access = ui.describe(reveal, button, accesskit::Role::Button);
                (access.label, access.disabled) = (label, disabled);
                access.toggled = Some(revealed);
            }
            if let Some(icon) = icon_end {
                ui.icon_leaf(icon, glyph, muted);
            }
            ui.ctx.tree.close();
        }
        let role = if bare {
            accesskit::Role::ComboBox
        } else if password {
            accesskit::Role::PasswordInput
        } else if multiline {
            accesskit::Role::MultilineTextInput
        } else {
            accesskit::Role::TextInput
        };
        let access = ui.describe(id, node, role);
        if placeholder_shown {
            access.placeholder = text;
        } else {
            access.value = text;
        }
        (access.disabled, access.read_only) = (disabled, read_only);
        response
    }
}

/// The scrollbar's thumb: `(top, length, track)` within the text view, or `None` while the text
/// fits. The same geometry as scroll areas, which overlay their padding.
fn thumb_of(view: f32, extent: f32, scroll: f32) -> Option<(f32, f32, f32)> {
    let track = view - 2.0 * BAR_INSET;
    if extent <= view || view <= 0.0 || track <= 0.0 {
        return None;
    }
    let len = (track * view / extent).max(BAR_MIN).min(track);
    let top = (track - len) * (scroll / (extent - view)).clamp(0.0, 1.0);
    Some((top, len, track))
}

// Applies a queued programmatic edit to the editor's text and caret.
fn apply_selection_edit(editor: &mut Editor<'_, '_>, edit: SelectionEdit) {
    let (value, cursor) = (&mut *editor.value, &mut editor.cursor);
    match edit {
        SelectionEdit::Insert(text) => {
            crate::edit::replace(value, cursor, &text);
        }
        SelectionEdit::Wrap {
            before,
            after,
            fallback,
        } => {
            let range = cursor.selection();
            let empty = range.is_empty();
            let start = range.start;
            let inner = if empty {
                fallback
            } else {
                value[start..range.end].to_owned()
            };
            let inner_len = inner.len();
            let before_len = before.len();
            crate::edit::replace(value, cursor, &format!("{before}{inner}{after}"));
            if empty {
                // Select the fallback so typing replaces it.
                *cursor = Cursor::span(start + before_len, start + before_len + inner_len);
            }
        }
        SelectionEdit::ReplaceBefore { len, text } => {
            let caret = cursor.caret;
            let mut start = caret.saturating_sub(len);
            while start < caret && !value.is_char_boundary(start) {
                start += 1;
            }
            *cursor = Cursor::span(start, caret);
            crate::edit::replace(value, cursor, &text);
        }
        SelectionEdit::Replace {
            start,
            end,
            text,
            caret,
        } => {
            let len = value.len();
            let mut start = start.min(len);
            while start > 0 && !value.is_char_boundary(start) {
                start -= 1;
            }
            let mut end = end.min(len).max(start);
            while end < len && !value.is_char_boundary(end) {
                end += 1;
            }
            value.replace_range(start..end, &text);
            let mut caret = caret.min(value.len());
            while caret > 0 && !value.is_char_boundary(caret) {
                caret -= 1;
            }
            *cursor = Cursor::at(caret);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BAR, BAR_MIN, thumb_of};

    use crate::app::App;
    use crate::context::Context;
    use crate::id::Id;
    use crate::input::Key;
    use crate::offscreen::Offscreen;
    use crate::theme::Theme;
    use crate::ui::Ui;

    struct Page {
        value: String,
        id: Option<Id>,
    }

    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            // Exercises the undo history and the scrollbar a multiline input
            // grows on overflow.
            self.id = Some(ui.textarea(&mut self.value).autofocus().response().id());
        }
    }

    #[test]
    fn undo_and_redo_keys_restore_what_was_typed() {
        let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
        let mut ctx = Context::new(Theme::light());
        let mut app = Page {
            value: String::new(),
            id: None,
        };
        // Focus the input and lay it out.
        for _ in 0..2 {
            ctx.frame(&mut target, &mut app);
        }
        ctx.input.text.push_str("hello");
        ctx.frame(&mut target, &mut app);
        assert_eq!(app.value, "hello");
        ctx.input.keys.push(Key::Undo);
        ctx.frame(&mut target, &mut app);
        assert_eq!(app.value, "");
        ctx.input.keys.push(Key::Redo);
        ctx.frame(&mut target, &mut app);
        assert_eq!(app.value, "hello");
    }

    #[test]
    fn a_multiline_input_registers_its_scrollbar_on_overflow() {
        let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
        let mut ctx = Context::new(Theme::light());
        let mut app = Page {
            value: "line\n".repeat(12),
            id: None,
        };
        for _ in 0..3 {
            ctx.frame(&mut target, &mut app);
        }
        let thumb = app.id.expect("the input is shown").with("thumb");
        let (visible, full) = ctx.rects_of(thumb).expect("the scrollbar is drawn");
        assert!(full.w >= BAR && full.h >= BAR_MIN);
        assert!(visible.h > 0.0);
    }

    /// A multiline input reports the scroll range its text occupies, for
    /// split-preview syncing.
    #[test]
    fn a_multiline_input_reports_its_scroll_range() {
        struct Page {
            value: String,
            read: crate::ui::ScrollMetrics,
        }

        impl App for Page {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                ui.textarea(&mut self.value)
                    .multiline(3)
                    .autofocus()
                    .report_scroll(&mut self.read);
            }
        }

        let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
        let mut ctx = Context::new(Theme::light());
        let mut app = Page {
            value: "line\n".repeat(12),
            read: crate::ui::ScrollMetrics::default(),
        };
        for _ in 0..3 {
            ctx.frame(&mut target, &mut app);
        }
        assert!(app.read.viewport > 0.0, "{:?}", app.read);
        assert!(app.read.extent > app.read.viewport, "{:?}", app.read);
        assert!(
            app.read.offset > 0.0,
            "the caret's line is scrolled into view"
        );
        assert!(app.read.frame.h > 0.0);
    }

    #[test]
    fn the_scrollbar_thumb_appears_only_on_overflow() {
        assert_eq!(thumb_of(100.0, 100.0, 0.0), None);
        let (top, len, track) = thumb_of(100.0, 400.0, 0.0).unwrap();
        assert_eq!(top, 0.0);
        assert!(len >= BAR_MIN && len < track);
        // Halfway through the text puts the thumb halfway down its track.
        let (half, ..) = thumb_of(100.0, 400.0, 150.0).unwrap();
        assert!(half > 0.0 && half < track - len);
    }
}
