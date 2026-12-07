//! Touch text selection: long press, drag handles and the edit menu.

use super::Context;
use crate::edit::Cursor;
use crate::id::Id;
use crate::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditCommand {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// Metadata of a non-disabled `TextInput` built this pass, for the desktop right-click menu.
#[derive(Debug, Clone, Copy)]
pub(crate) struct EditTarget {
    pub(crate) id: Id,
    pub(crate) read_only: bool,
    pub(crate) password: bool,
    pub(crate) has_selection: bool,
    pub(crate) has_text: bool,
    pub(crate) theme: Theme,
}

/// Snapshot of what the open (or fading) desktop text context menu offers.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TextMenuActions {
    pub(crate) editable: bool,
    pub(crate) can_cut: bool,
    pub(crate) can_copy: bool,
    pub(crate) can_paste: bool,
    pub(crate) can_select_all: bool,
}

/// Desktop right-click edit menu (Cut / Copy / Paste / Select All) for `TextInput` and selectable
/// text. Yields to any app-declared `Ui::context_menu`.
#[derive(Debug, Default)]
pub(crate) struct TextContextMenu {
    pub(crate) owner: Option<Id>,
    pub(crate) at: (f32, f32),
    pub(crate) editable: bool,
    pub(crate) opened_in_modal: bool,
    pub(crate) theme: Option<Theme>,
    pub(crate) actions: TextMenuActions,
    pub(crate) fading: bool,
    /// Widget IDs inside the open menu so pressing them keeps focus and text selection.
    pub(crate) widgets: Vec<Id>,
    /// Command chosen from the menu, delivered to `owner` on the next pass.
    pub(crate) command: Option<(Id, EditCommand)>,
    /// Whether an app's `Ui::context_menu` opened during this pass.
    pub(crate) custom_opened: bool,
    /// Whether Escape dismissed the menu this pass, so selectable text keeps its selection.
    pub(crate) escape_consumed: bool,
}

/// Window x, line top and line bottom of a selection end.
pub(crate) type End = (f32, f32, f32);

#[derive(Debug, Default)]
pub(crate) struct TouchSelection {
    /// Selectable text or input holding the selection.
    pub(crate) owner: Option<Id>,
    /// An input, whose menu has cut and paste.
    pub(crate) editable: bool,
    /// Front and back; `None` if not visible.
    pub(crate) ends: [Option<End>; 2],
    /// Only a caret: no handles; the menu has paste and select all.
    pub(crate) collapsed: bool,
    /// The theme `owner` was built under, for the handles and the menu.
    pub(crate) theme: Option<Theme>,
    /// `owner` wrote the ends this pass.
    pub(crate) written: bool,
    /// Text long-pressed this frame.
    pub(crate) long_press: Option<Id>,
    pub(crate) handles: [Option<Id>; 2],
    /// Widgets in the edit menu.
    pub(crate) menu: Vec<Id>,
    /// Dragged handle (0 is front) and its point on the text.
    pub(crate) drag: Option<(usize, (f32, f32))>,
    /// Offset from the finger to the end's line middle.
    grab: (f32, f32),
    /// Menu command, handled by `owner`.
    pub(crate) command: Option<EditCommand>,
}

impl TouchSelection {
    /// Whether `id` is a handle or menu widget.
    pub(crate) fn contains(&self, id: Id) -> bool {
        self.handles.contains(&Some(id)) || self.menu.contains(&id)
    }

    /// Called by `owner`, built under `theme`; both ends are the caret if `collapsed`.
    pub(crate) fn write(
        &mut self,
        theme: Theme,
        editable: bool,
        ends: [Option<End>; 2],
        collapsed: bool,
    ) {
        (self.editable, self.ends, self.collapsed) = (editable, ends, collapsed);
        self.theme = Some(theme);
        self.written = true;
    }
}

impl Context {
    /// Frame start: long press and handle drags. A mouse press leaves touch selection.
    pub(super) fn touch_begin(&mut self) {
        let input = &self.input;
        self.text_menu.command = None;
        let touch = &mut self.touch;
        touch.command = None;
        touch.long_press = None;
        if input.pressed && !input.touch {
            touch.owner = None;
        }
        let on_text =
            |id: &Id| self.selectables.iter().any(|(s, _)| s == id) || self.editables.contains(id);
        if input.touch && input.secondary && self.hot.as_ref().is_some_and(on_text) {
            touch.long_press = self.hot;
            self.secondary = None;
            self.text_menu.owner = None;
        }
        let handle =
            |id: Option<Id>| id.and_then(|id| touch.handles.iter().position(|&h| h == Some(id)));
        if input.pressed
            && let (Some(end), Some((x, y))) = (handle(self.hot), input.pointer)
            && let Some((ex, top, bottom)) = touch.ends[end]
        {
            touch.grab = (ex - x, (top + bottom) / 2.0 - y);
        }
        touch.drag = handle(self.active)
            .filter(|_| input.down)
            .zip(input.pointer)
            .map(|(end, (x, y))| (end, (x + touch.grab.0, y + touch.grab.1)));
    }

    /// Leave touch selection if `owner` wrote nothing this pass.
    pub(super) fn touch_end_pass(&mut self) {
        let touch = &mut self.touch;
        if !std::mem::take(&mut touch.written) {
            (touch.owner, touch.ends) = (None, [None; 2]);
        }
    }
}

/// Moves one end (0 is front) to `pos`; the ends never cross or meet.
pub(crate) fn move_end(cursor: Cursor, end: usize, pos: usize) -> Cursor {
    let range = cursor.selection();
    let crossed = if end == 0 {
        pos >= range.end
    } else {
        pos <= range.start
    };
    if crossed {
        return cursor;
    }
    let anchor = if end == 0 { range.end } else { range.start };
    Cursor::span(anchor, pos)
}

#[cfg(test)]
mod tests;
