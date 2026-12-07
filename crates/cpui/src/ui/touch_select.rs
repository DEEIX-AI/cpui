//! Handles and edit menus for touch selection and desktop right-click on text.

use cpui_render::{Font, Rect};

use super::menu::MENU_MIN_WIDTH;
use super::{Kind, Size, Ui};
use crate::context::touch::{EditCommand, End, TextMenuActions};
use crate::input::{Key, KeySet, Shortcut};
use crate::layout::Place;
use crate::style::Style;

/// Logical pixels, as are the three below.
const KNOB: f32 = 12.0;

/// Grab width of a handle.
const HANDLE_WIDTH: f32 = 28.0;

const MENU_GAP: f32 = 8.0;

const MENU_PAD: f32 = 4.0;

impl Ui<'_> {
    pub(crate) fn touch_selection(&mut self) {
        // A press on last pass's handles or menu keeps the input focused.
        if self.ctx.input.pressed && self.ctx.hot.is_some_and(|id| self.ctx.touch.contains(id)) {
            self.ctx.focus_claimed = true;
        }
        let ctx = &mut *self.ctx;
        // A finger down elsewhere hides the menu.
        let on_menu = ctx.active.or(ctx.hot).is_some_and(|id| ctx.touch.menu.contains(&id));
        let showing_menu = ctx.touch.drag.is_none() && (!ctx.input.down || on_menu);
        let touch = &mut ctx.touch;
        touch.handles = [None; 2];
        touch.menu.clear();
        if touch.owner.is_none() {
            return;
        }
        let (ends, editable, collapsed) = (touch.ends, touch.editable, touch.collapsed);
        let theme = touch.theme.unwrap_or(ctx.theme);
        // The handles and the menu belong to the selected text, and take its theme.
        self.with_theme(theme, |ui| {
            ui.key("cpui-touch-selection", |ui| {
                let accent = ui.ctx.theme.accent;
                for (end, point) in ends.iter().enumerate().filter(|_| !collapsed) {
                    let Some((x, top, bottom)) = *point else {
                        continue;
                    };
                    let line = (bottom - top).max(1.0);
                    let y = if end == 0 { top - KNOB } else { top };
                    let style = Style::column().w(HANDLE_WIDTH).items_center();
                    let (_, id, _) =
                        ui.float_layer(Place::At(x - HANDLE_WIDTH / 2.0, y), style, true, |ui| {
                            let knob =
                                Style::default().size(KNOB, KNOB).rounded(KNOB / 2.0).bg(accent);
                            let stem = Style::default().size(2, line).bg(accent);
                            for style in if end == 0 { [knob, stem] } else { [stem, knob] } {
                                ui.container(style).children(|_| {});
                            }
                        });
                    ui.ctx.grabbers.push(id);
                    ui.ctx.touch.handles[end] = Some(id);
                }
                if showing_menu {
                    ui.edit_menu(ends, editable, collapsed);
                }
            })
        });
    }

    /// The edit menu above or below the selection; sends the command to the selection's owner.
    fn edit_menu(&mut self, ends: [Option<End>; 2], editable: bool, collapsed: bool) {
        let (first, last) = match ends {
            [Some(a), Some(b)] => (a, b),
            [Some(a), None] | [None, Some(a)] => (a, a),
            [None, None] => return,
        };
        let ((x0, top, _), (x1, last_top, bottom)) = (first, last);
        let l = self.ctx.locale;
        let all: [(EditCommand, &str); 4] = [
            (EditCommand::Cut, l.cut),
            (EditCommand::Copy, l.copy),
            (EditCommand::Paste, l.paste),
            (EditCommand::SelectAll, l.select_all),
        ];
        let commands: &[(EditCommand, &str)] = if collapsed {
            &all[2..]
        } else if editable {
            &all
        } else {
            &[all[1], all[3]]
        };
        let t = self.ctx.theme;
        let (font, pad) = (Size::Small.font(&t), Size::Small.padding(&t));
        let width: f32 = commands
            .iter()
            .map(|(_, text)| self.renderer.font_system().measure(Font::ui(font), text) + 2.0 * pad)
            .sum::<f32>()
            + 2.0 * MENU_PAD;
        let height = Size::Small.height(&t) + 2.0 * MENU_PAD;
        // Center on a one-line selection, otherwise align to the start.
        let middle = if (top - last_top).abs() < 1.0 {
            (x0 + x1) / 2.0
        } else {
            x0
        };
        let above = top - KNOB - MENU_GAP - height;
        let y = if above >= MENU_GAP {
            above
        } else {
            bottom + KNOB + MENU_GAP
        };
        let style = Style::row()
            .p(MENU_PAD)
            .bg(t.surface)
            .border(1, t.border)
            .rounded(t.radius)
            .shadow(16, 4, t.shadow);
        let widgets = self.ctx.widgets.len();
        let focus = self.ctx.focus;
        let mut chosen = None;
        self.float_layer(Place::At(middle - width / 2.0, y), style, true, |ui| {
            for &(command, text) in commands {
                if ui.button(text).ghost().small().clicked() {
                    chosen = Some(command);
                }
            }
        });
        let ctx = &mut *self.ctx;
        ctx.touch.menu.extend(ctx.widgets[widgets..].iter().map(|&(id, _)| id));
        if ctx.focus.is_some_and(|id| ctx.touch.menu.contains(&id)) {
            ctx.focus = focus;
        }
        if chosen.is_some() {
            ctx.touch.command = chosen;
        }
    }

    /// Desktop right-click menu (Cut / Copy / Paste / Select All) for `TextInput` and selectable
    /// text. App-declared `Ui::context_menu` takes priority.
    pub(crate) fn text_context_menu(&mut self) {
        if self.ctx.input.pressed
            && self.ctx.hot.is_some_and(|id| self.ctx.text_menu.widgets.contains(&id))
        {
            self.ctx.focus_claimed = true;
        }
        let mut opening = false;
        if !self.ctx.input.touch && !self.ctx.text_menu.custom_opened && self.ctx.input.secondary {
            if let (Some(target), Some(at)) = (self.ctx.secondary, self.ctx.input.pointer) {
                if let Some(edit) = self.ctx.edit_targets.iter().copied().find(|t| t.id == target) {
                    let ctx = &mut *self.ctx;
                    ctx.text_menu.owner = Some(edit.id);
                    ctx.text_menu.at = at;
                    ctx.text_menu.editable = true;
                    ctx.text_menu.opened_in_modal = ctx.modal.is_some();
                    ctx.text_menu.theme = Some(edit.theme);
                    ctx.touch.owner = None;
                    if ctx.focus != Some(edit.id) {
                        ctx.settle = true;
                    }
                    ctx.focus = Some(edit.id);
                    ctx.focus_claimed = true;
                    ctx.focus_visible = false;
                    opening = true;
                } else if let Some(&(_, node)) =
                    self.ctx.selectables.iter().find(|&&(id, _)| id == target)
                {
                    let theme = self.ctx.built_theme_of(node);
                    let ctx = &mut *self.ctx;
                    ctx.text_menu.owner = Some(target);
                    ctx.text_menu.at = at;
                    ctx.text_menu.editable = false;
                    ctx.text_menu.opened_in_modal = ctx.modal.is_some();
                    ctx.text_menu.theme = Some(theme);
                    ctx.touch.owner = None;
                    opening = true;
                } else {
                    self.ctx.text_menu.owner = None;
                }
            } else {
                self.ctx.text_menu.owner = None;
            }
        }
        if self.ctx.input.touch && self.ctx.input.pressed {
            self.ctx.text_menu.owner = None;
        }
        if !self.ctx.text_menu.opened_in_modal && self.ctx.modal.is_some() {
            self.ctx.text_menu.owner = None;
        }
        if let Some(owner) = self.ctx.text_menu.owner {
            if self.ctx.text_menu.editable {
                if let Some(edit) = self.ctx.edit_targets.iter().copied().find(|t| t.id == owner) {
                    self.ctx.text_menu.theme = Some(edit.theme);
                    self.ctx.text_menu.actions = TextMenuActions {
                        editable: true,
                        can_cut: edit.has_selection && !edit.password && !edit.read_only,
                        can_copy: edit.has_selection && !edit.password,
                        can_paste: !edit.read_only,
                        can_select_all: edit.has_text,
                    };
                } else {
                    self.ctx.text_menu.owner = None;
                }
            } else if let Some(&(_, node)) =
                self.ctx.selectables.iter().find(|&&(id, _)| id == owner)
            {
                let theme = self.ctx.built_theme_of(node);
                let has_selection =
                    self.ctx.text_selection.is_some_and(|(id, c)| id == owner && c.has_selection());
                let has_text = !self.ctx.text_of_node(node).is_empty();
                self.ctx.text_menu.theme = Some(theme);
                self.ctx.text_menu.actions = TextMenuActions {
                    editable: false,
                    can_cut: false,
                    can_copy: has_selection,
                    can_paste: false,
                    can_select_all: has_text,
                };
            } else {
                self.ctx.text_menu.owner = None;
            }
        }
        let mut open = self.ctx.text_menu.owner.is_some();
        if !open && !self.ctx.text_menu.fading {
            self.ctx.text_menu.widgets.clear();
            return;
        }
        let theme = self.ctx.text_menu.theme.unwrap_or(self.ctx.theme);
        self.with_theme(theme, |ui| {
            ui.key("cpui-text-context-menu", |ui| {
                let panel = ui.peek_id(Kind::Overlay);
                let key = panel.with("text context menu");
                let outside = Rect::new(0.0, 0.0, 0.0, 0.0);
                if open && !opening && (ui.ctx.input.secondary || ui.dismissed(panel, outside)) {
                    let owner = ui.ctx.text_menu.owner.take();
                    if ui.ctx.input.keys.contains(&Key::Escape) {
                        ui.ctx.text_menu.escape_consumed = true;
                        if ui.ctx.text_menu.editable
                            && let Some(owner) = owner
                        {
                            ui.ctx.focus = Some(owner);
                        }
                    }
                    open = false;
                }
                let shown = ui.float_shown(key, open);
                ui.ctx.text_menu.fading = shown > 0.0;
                if shown <= 0.0 {
                    ui.ctx.text_menu.widgets.clear();
                    return;
                }
                if open {
                    ui.ctx.claim_keys(KeySet::of(&[Key::Up, Key::Down]));
                }
                let at = ui.ctx.text_menu.at;
                let actions = ui.ctx.text_menu.actions;
                let widgets_before = ui.ctx.widgets.len();
                let prev_focus = ui.ctx.focus;
                let style = |s: Style| s.min_w(MENU_MIN_WIDTH).opacity(shown);
                let (chosen, outcome) = ui.inert_unless(open, |ui| {
                    ui.menu_panel(Place::At(at.0, at.1), style, accesskit::Role::Menu, |ui| {
                        let l = ui.ctx.locale;
                        let mut chosen = None;
                        if actions.editable {
                            if ui
                                .menu_item(l.cut)
                                .shortcut(Shortcut::command('x'))
                                .disabled(!actions.can_cut)
                                .clicked()
                            {
                                chosen = Some(EditCommand::Cut);
                            }
                            if ui
                                .menu_item(l.copy)
                                .shortcut(Shortcut::command('c'))
                                .disabled(!actions.can_copy)
                                .clicked()
                            {
                                chosen = Some(EditCommand::Copy);
                            }
                            if ui
                                .menu_item(l.paste)
                                .shortcut(Shortcut::command('v'))
                                .disabled(!actions.can_paste)
                                .clicked()
                            {
                                chosen = Some(EditCommand::Paste);
                            }
                            ui.menu_separator();
                            if ui
                                .menu_item(l.select_all)
                                .shortcut(Shortcut::command('a'))
                                .disabled(!actions.can_select_all)
                                .clicked()
                            {
                                chosen = Some(EditCommand::SelectAll);
                            }
                        } else {
                            if ui
                                .menu_item(l.copy)
                                .shortcut(Shortcut::command('c'))
                                .disabled(!actions.can_copy)
                                .clicked()
                            {
                                chosen = Some(EditCommand::Copy);
                            }
                            if ui
                                .menu_item(l.select_all)
                                .shortcut(Shortcut::command('a'))
                                .disabled(!actions.can_select_all)
                                .clicked()
                            {
                                chosen = Some(EditCommand::SelectAll);
                            }
                        }
                        chosen
                    })
                });
                ui.ctx.text_menu.widgets.clear();
                if !open {
                    return;
                }
                let ctx = &mut *ui.ctx;
                ctx.text_menu
                    .widgets
                    .extend(ctx.widgets[widgets_before..].iter().map(|&(id, _)| id));
                if ctx.focus.is_some_and(|id| ctx.text_menu.widgets.contains(&id))
                    && !ctx.focus_visible
                {
                    ctx.focus = prev_focus;
                }
                if outcome.chosen {
                    let owner = ctx.text_menu.owner.take();
                    if let (Some(owner), Some(command)) = (owner, chosen) {
                        ctx.text_menu.command = Some((owner, command));
                        ctx.settle = true;
                        if ctx.text_menu.editable {
                            ctx.focus = Some(owner);
                            ctx.focus_claimed = true;
                        } else if ctx.focus.is_some_and(|id| ctx.text_menu.widgets.contains(&id)) {
                            ctx.focus = None;
                        }
                    }
                }
            })
        });
    }
}
