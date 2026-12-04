//! Nested submenus in menu bars, context menus, dropdown menus and popovers.

use crate::common::{Driver, center};
use cpui::accesskit::Role;
use cpui::{App, Key, Style, Ui};

#[derive(Default)]
struct MenuApp {
    open: Vec<&'static str>,
    chosen: Option<&'static str>,
    wrap: bool,
}

impl App for MenuApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.open.clear();
        ui.menu_bar().children(|ui| {
            let file = ui.menu("File").children(|ui| {
                if ui.menu_item("New").clicked() {
                    self.chosen = Some("New");
                }
                let recent = ui.submenu("Open Recent").children(|ui| {
                    if ui.menu_item("main.rs").clicked() {
                        self.chosen = Some("main.rs");
                    }
                    let older = ui.submenu("Older").children(|ui| {
                        if ui.menu_item("archive.rs").clicked() {
                            self.chosen = Some("archive.rs");
                        }
                        if ui.menu_item("Wrap").checked(self.wrap).clicked() {
                            self.wrap = !self.wrap;
                        }
                    });
                    if older.is_some() {
                        self.open.push("Older");
                    }
                });
                if recent.is_some() {
                    self.open.push("Open Recent");
                }
                let export = ui.submenu("Export").children(|ui| {
                    if ui.menu_item("PDF").clicked() {
                        self.chosen = Some("PDF");
                    }
                });
                if export.is_some() {
                    self.open.push("Export");
                }
                let locked = ui.submenu("Locked").disabled(true).children(|ui| {
                    ui.menu_item("Hidden");
                });
                if locked.is_some() {
                    self.open.push("Locked");
                }
            });
            if file.is_some() {
                self.open.push("File");
            }
            let edit = ui.menu("Edit").children(|ui| {
                if ui.menu_item("Undo").clicked() {
                    self.chosen = Some("Undo");
                }
            });
            if edit.is_some() {
                self.open.push("Edit");
            }
        });
        ui.column().p(20).children(|ui| {
            ui.text("Document");
        });
    }
}

fn menu_app() -> Driver<MenuApp> {
    Driver::with_size(MenuApp::default(), 700.0, 400.0)
}

fn hover<A: App>(d: &mut Driver<A>, role: Role, label: &str) {
    d.ctx.input.pointer = Some(center(&d.node(role, label)));
    d.frame();
    d.frame();
}

fn focused_label<A: App>(d: &Driver<A>) -> Option<String> {
    let tree = d.ctx.accessibility();
    tree.nodes
        .iter()
        .find(|(id, _)| *id == tree.focus)
        .and_then(|(_, n)| n.label().map(str::to_owned))
}

#[test]
fn hovering_opens_switches_and_closes_submenus() {
    let mut d = menu_app();
    d.click(Role::MenuItem, "File");
    assert_eq!(d.app.open, ["File"]);
    assert_eq!(
        d.node(Role::MenuItem, "Open Recent").is_expanded(),
        Some(false)
    );

    hover(&mut d, Role::MenuItem, "Open Recent");
    assert_eq!(d.app.open, ["Open Recent", "File"]);
    assert_eq!(
        d.node(Role::MenuItem, "Open Recent").is_expanded(),
        Some(true)
    );

    // Moving to a sibling submenu switches cleanly.
    hover(&mut d, Role::MenuItem, "Export");
    assert_eq!(d.app.open, ["Export", "File"]);

    // Moving to a plain item closes the open submenu.
    hover(&mut d, Role::MenuItem, "New");
    assert_eq!(d.app.open, ["File"]);
}

#[test]
fn choosing_in_deep_submenu_closes_whole_chain_while_checked_keeps_it_open() {
    let mut d = menu_app();
    d.click(Role::MenuItem, "File");
    hover(&mut d, Role::MenuItem, "Open Recent");
    hover(&mut d, Role::MenuItem, "Older");
    assert_eq!(d.app.open, ["Older", "Open Recent", "File"]);

    // Clicking a checked item inside a nested submenu keeps the whole chain open.
    d.click(Role::MenuItemCheckBox, "Wrap");
    d.frame();
    assert!(d.app.wrap);
    assert_eq!(d.app.open, ["Older", "Open Recent", "File"]);

    // Clicking a leaf item closes all three levels.
    d.click(Role::MenuItem, "archive.rs");
    d.frame();
    assert_eq!(d.app.chosen, Some("archive.rs"));
    assert!(d.app.open.is_empty());
}

#[test]
fn right_opens_submenu_and_left_or_escape_closes_one_level_at_a_time() {
    let mut d = menu_app();
    d.click(Role::MenuItem, "File");
    // Move to "Open Recent" (second item).
    d.key(Key::Down);
    d.key(Key::Down);
    assert_eq!(focused_label(&d).as_deref(), Some("Open Recent"));

    // Right opens the submenu instead of switching to Edit, and focuses its first item.
    d.key(Key::Right);
    assert_eq!(d.app.open, ["Open Recent", "File"]);
    assert_eq!(focused_label(&d).as_deref(), Some("main.rs"));

    // Navigate to nested "Older" and open it with Right.
    d.key(Key::Down);
    assert_eq!(focused_label(&d).as_deref(), Some("Older"));
    d.key(Key::Right);
    assert_eq!(d.app.open, ["Older", "Open Recent", "File"]);
    assert_eq!(focused_label(&d).as_deref(), Some("archive.rs"));

    // Left closes only "Older" and returns focus to its trigger.
    d.key(Key::Left);
    assert_eq!(d.app.open, ["Open Recent", "File"]);
    assert_eq!(focused_label(&d).as_deref(), Some("Older"));

    // Escape closes only "Open Recent" and returns focus to its trigger.
    d.key(Key::Escape);
    assert_eq!(d.app.open, ["File"]);
    assert_eq!(focused_label(&d).as_deref(), Some("Open Recent"));

    // With no submenu open, Left now cycles to Edit in the menu bar.
    d.key(Key::Left);
    assert_eq!(d.app.open, ["Edit"]);
}

#[test]
fn disabled_submenu_cannot_open() {
    let mut d = menu_app();
    d.click(Role::MenuItem, "File");
    assert!(d.node(Role::MenuItem, "Locked").is_disabled());
    hover(&mut d, Role::MenuItem, "Locked");
    d.click(Role::MenuItem, "Locked");
    assert_eq!(d.app.open, ["File"]);
}

#[derive(Default)]
struct ContextAndDropdown {
    chosen: Option<&'static str>,
}

impl App for ContextAndDropdown {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(12)).children(|ui| {
            let file = ui.button("report.txt").response();
            ui.context_menu(&file).children(|ui| {
                ui.submenu("Refactor").children(|ui| {
                    if ui.menu_item("Rename").clicked() {
                        self.chosen = Some("Rename");
                    }
                });
            });
            let more = ui.button("More").response();
            ui.dropdown_menu(&more).children(|ui| {
                ui.submenu("Share").children(|ui| {
                    if ui.menu_item("Copy Link").clicked() {
                        self.chosen = Some("Copy Link");
                    }
                });
            });
        });
    }
}

#[test]
fn submenu_works_in_context_menu_and_dropdown_menu() {
    let mut d = Driver::with_size(ContextAndDropdown::default(), 700.0, 400.0);

    // Context menu -> Refactor -> Rename.
    let at = center(&d.node(Role::Button, "report.txt"));
    d.ctx.input.pointer = Some(at);
    d.ctx.input.secondary = true;
    d.frame();
    d.frame();
    hover(&mut d, Role::MenuItem, "Refactor");
    d.click(Role::MenuItem, "Rename");
    d.frame();
    assert_eq!(d.app.chosen, Some("Rename"));
    assert!(
        !d.nodes().iter().any(|(_, n)| n.role() == Role::Menu),
        "context menu and submenu closed after choosing"
    );

    // Dropdown menu -> Share -> Copy Link.
    d.click(Role::Button, "More");
    d.frame();
    hover(&mut d, Role::MenuItem, "Share");
    d.click(Role::MenuItem, "Copy Link");
    d.frame();
    assert_eq!(d.app.chosen, Some("Copy Link"));
    assert!(
        !d.nodes().iter().any(|(_, n)| n.role() == Role::Menu),
        "dropdown menu and submenu closed after choosing"
    );
}

#[derive(Default)]
struct PopoverSubmenu {
    chosen: Option<&'static str>,
}

impl App for PopoverSubmenu {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            let trigger = ui.button("Actions").response();
            ui.popover(&trigger).children(|ui| {
                ui.submenu("Export").children(|ui| {
                    if ui.menu_item("SVG").clicked() {
                        self.chosen = Some("SVG");
                    }
                });
            });
        });
    }
}

#[test]
fn submenu_works_inside_popover() {
    let mut d = Driver::with_size(PopoverSubmenu::default(), 600.0, 300.0);
    d.click(Role::Button, "Actions");
    d.frame();
    hover(&mut d, Role::MenuItem, "Export");
    d.click(Role::MenuItem, "SVG");
    d.frame();
    assert_eq!(d.app.chosen, Some("SVG"));
    assert!(
        !d.nodes().iter().any(|(_, n)| n.role() == Role::Menu),
        "popover and submenu closed after choosing"
    );
}
