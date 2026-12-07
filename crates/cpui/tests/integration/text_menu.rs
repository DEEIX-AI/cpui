//! Desktop right-click context menu on `TextInput` and selectable `Text` / `RichText`.

use crate::common::{Driver, rect_center};
use cpui::accesskit::Role;
use cpui::{App, Key, Locale, Rect, Style, Ui};

#[derive(Default)]
struct EditorPage {
    normal: String,
    read_only: String,
    password: String,
    disabled: String,
    normal_changed: u32,
    normal_rect: Rect,
    read_only_rect: Rect,
    password_rect: Rect,
    disabled_rect: Rect,
}

impl App for EditorPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(12)).children(|ui| {
            let r = ui.text_input(&mut self.normal).w(240).response();
            self.normal_changed += u32::from(r.changed());
            self.normal_rect = r.rect();

            self.read_only_rect =
                ui.text_input(&mut self.read_only).w(240).read_only().response().rect();

            self.password_rect =
                ui.text_input(&mut self.password).w(240).password().response().rect();

            self.disabled_rect =
                ui.text_input(&mut self.disabled).w(240).disabled(true).response().rect();
        });
    }
}

fn right_click<A: App>(d: &mut Driver<A>, rect: impl FnOnce(&A) -> Rect) {
    let at = rect_center(rect(&d.app));
    d.ctx.input.pointer = Some(at);
    d.ctx.input.secondary = true;
    d.frame();
}

fn menu_items<A: App>(d: &Driver<A>) -> Vec<(String, bool)> {
    d.nodes()
        .into_iter()
        .filter(|(_, n)| n.role() == Role::MenuItem)
        .map(|(_, n)| (n.label().unwrap_or("").to_owned(), n.is_disabled()))
        .collect()
}

fn menu_open<A: App>(d: &Driver<A>) -> bool {
    d.nodes().iter().any(|(_, n)| n.role() == Role::Menu)
}

fn focused_role<A: App>(d: &Driver<A>) -> Option<Role> {
    let tree = d.ctx.accessibility();
    tree.nodes.iter().find(|(id, _)| *id == tree.focus).map(|(_, n)| n.role())
}

#[test]
fn right_click_text_input_select_all_copy_cut_and_keeps_focus() {
    let mut d = Driver::with_size(
        EditorPage {
            normal: "hello world".to_owned(),
            ..Default::default()
        },
        480.0,
        360.0,
    );
    assert!(!menu_open(&d));

    // Right-clicking an unfocused input focuses it and opens the edit menu.
    right_click(&mut d, |a| a.normal_rect);
    assert!(menu_open(&d));
    assert_eq!(focused_role(&d), Some(Role::TextInput));
    assert_eq!(
        menu_items(&d),
        vec![
            ("Cut".into(), true),
            ("Copy".into(), true),
            ("Paste".into(), false),
            ("Select All".into(), false),
        ]
    );

    // Select All closes the menu, keeps focus, and selects all text.
    d.click(Role::MenuItem, "Select All");
    assert!(!menu_open(&d));
    assert_eq!(focused_role(&d), Some(Role::TextInput));

    // With text selected, Cut and Copy are enabled.
    right_click(&mut d, |a| a.normal_rect);
    assert_eq!(
        menu_items(&d),
        vec![
            ("Cut".into(), false),
            ("Copy".into(), false),
            ("Paste".into(), false),
            ("Select All".into(), false),
        ]
    );

    // Copy puts the selected text on the clipboard without mutating value.
    let copy_pos = crate::common::center(&d.node(Role::MenuItem, "Copy"));
    let out = d.click_at(copy_pos);
    assert_eq!(out.clipboard.as_deref(), Some("hello world"));
    assert_eq!(d.app.normal, "hello world");
    assert_eq!(focused_role(&d), Some(Role::TextInput));

    // Cut copies to clipboard, clears the text, reports changed, and keeps focus.
    right_click(&mut d, |a| a.normal_rect);
    let cut_pos = crate::common::center(&d.node(Role::MenuItem, "Cut"));
    let out = d.click_at(cut_pos);
    assert_eq!(out.clipboard.as_deref(), Some("hello world"));
    assert_eq!(d.app.normal, "");
    assert_eq!(d.app.normal_changed, 1);
    assert_eq!(focused_role(&d), Some(Role::TextInput));
}

#[test]
fn read_only_password_and_disabled_inputs_respect_restrictions() {
    let mut d = Driver::with_size(
        EditorPage {
            read_only: "readonly text".to_owned(),
            password: "secret".to_owned(),
            disabled: "cannot edit".to_owned(),
            ..Default::default()
        },
        480.0,
        360.0,
    );

    // Read-only: Select All works; Cut and Paste stay disabled; Copy works once selected.
    right_click(&mut d, |a| a.read_only_rect);
    d.click(Role::MenuItem, "Select All");
    right_click(&mut d, |a| a.read_only_rect);
    assert_eq!(
        menu_items(&d),
        vec![
            ("Cut".into(), true),
            ("Copy".into(), false),
            ("Paste".into(), true),
            ("Select All".into(), false),
        ]
    );
    let copy_pos = crate::common::center(&d.node(Role::MenuItem, "Copy"));
    let out = d.click_at(copy_pos);
    assert_eq!(out.clipboard.as_deref(), Some("readonly text"));

    // Password: Cut and Copy stay disabled even after Select All.
    right_click(&mut d, |a| a.password_rect);
    d.click(Role::MenuItem, "Select All");
    right_click(&mut d, |a| a.password_rect);
    assert_eq!(
        menu_items(&d),
        vec![
            ("Cut".into(), true),
            ("Copy".into(), true),
            ("Paste".into(), false),
            ("Select All".into(), false),
        ]
    );
    d.key(Key::Escape);
    assert!(!menu_open(&d));

    // Disabled input does not open a context menu.
    right_click(&mut d, |a| a.disabled_rect);
    assert!(!menu_open(&d));
}

#[derive(Default)]
struct LabelsPage {
    plain_rect: Rect,
    selectable_rect: Rect,
    rich_rect: Rect,
}

impl App for LabelsPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(16)).children(|ui| {
            self.plain_rect = ui.text("plain label").response().rect();
            self.selectable_rect = ui.text("copyable label").selectable().response().rect();
            self.rich_rect = ui
                .rich_text::<()>(|t| {
                    t.text("rich ");
                    t.bold("selectable");
                })
                .selectable()
                .response()
                .rect();
        });
    }
}

#[test]
fn selectable_text_and_rich_text_offer_copy_and_select_all() {
    let mut d = Driver::with_size(LabelsPage::default(), 480.0, 320.0);

    // Non-selectable text does not open the edit menu.
    right_click(&mut d, |a| a.plain_rect);
    assert!(!menu_open(&d));

    // Selectable Text: offers only Copy (initially disabled) and Select All.
    right_click(&mut d, |a| a.selectable_rect);
    assert_eq!(
        menu_items(&d),
        vec![("Copy".into(), true), ("Select All".into(), false)]
    );
    d.click(Role::MenuItem, "Select All");
    assert!(!menu_open(&d));

    // After Select All, Copy is enabled and copies the full text.
    right_click(&mut d, |a| a.selectable_rect);
    assert_eq!(
        menu_items(&d),
        vec![("Copy".into(), false), ("Select All".into(), false)]
    );
    // Pressing Escape dismisses the menu without clearing the text selection.
    d.key(Key::Escape);
    assert!(!menu_open(&d));

    right_click(&mut d, |a| a.selectable_rect);
    assert_eq!(
        menu_items(&d),
        vec![("Copy".into(), false), ("Select All".into(), false)]
    );
    let copy_pos = crate::common::center(&d.node(Role::MenuItem, "Copy"));
    let out = d.click_at(copy_pos);
    assert_eq!(out.clipboard.as_deref(), Some("copyable label"));

    // Selectable RichText also supports Select All and Copy.
    right_click(&mut d, |a| a.rich_rect);
    assert_eq!(
        menu_items(&d),
        vec![("Copy".into(), true), ("Select All".into(), false)]
    );
    d.click(Role::MenuItem, "Select All");
    right_click(&mut d, |a| a.rich_rect);
    let copy_pos = crate::common::center(&d.node(Role::MenuItem, "Copy"));
    let out = d.click_at(copy_pos);
    assert_eq!(out.clipboard.as_deref(), Some("rich selectable"));
}

#[derive(Default)]
struct CustomMenuPage {
    value: String,
    input_rect: Rect,
    label_rect: Rect,
    custom_clicked: u32,
}

impl App for CustomMenuPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(16)).children(|ui| {
            let input = ui.text_input(&mut self.value).w(240).response();
            self.input_rect = input.rect();
            ui.context_menu(&input).children(|ui| {
                self.custom_clicked += u32::from(ui.menu_item("Custom Action").clicked());
            });

            let label = ui.text("custom label").selectable().response();
            self.label_rect = label.rect();
            ui.context_menu(&label).children(|ui| {
                ui.menu_item("Label Menu");
            });
        });
    }
}

#[test]
fn custom_context_menu_takes_priority_over_default_text_menu() {
    let mut d = Driver::with_size(
        CustomMenuPage {
            value: "hello".to_owned(),
            ..Default::default()
        },
        480.0,
        320.0,
    );

    // Direct custom context_menu on a TextInput overrides the default edit menu.
    right_click(&mut d, |a| a.input_rect);
    assert_eq!(menu_items(&d), vec![("Custom Action".into(), false)]);
    d.click(Role::MenuItem, "Custom Action");
    assert_eq!(d.app.custom_clicked, 1);

    // Direct custom context_menu on a selectable Text also overrides it.
    right_click(&mut d, |a| a.label_rect);
    assert_eq!(menu_items(&d), vec![("Label Menu".into(), false)]);
}

#[test]
fn keyboard_navigation_outside_click_and_locale_work() {
    let mut d = Driver::with_size(
        EditorPage {
            normal: "abc".to_owned(),
            ..Default::default()
        },
        480.0,
        360.0,
    );

    // Arrow keys navigate enabled items (Paste, Select All) and Enter chooses.
    right_click(&mut d, |a| a.normal_rect);
    d.key(Key::Down); // Paste
    d.key(Key::Down); // Select All
    d.key(Key::Enter);
    assert!(!menu_open(&d));
    assert_eq!(focused_role(&d), Some(Role::TextInput));

    // Verify Select All took effect by reopening and checking Copy is enabled.
    right_click(&mut d, |a| a.normal_rect);
    assert_eq!(
        menu_items(&d)[1],
        ("Copy".into(), false),
        "keyboard Enter on Select All should select all text"
    );

    // Clicking outside closes the menu.
    d.click_at((450.0, 340.0));
    assert!(!menu_open(&d));

    // Locale changes menu labels.
    let zh = Locale::zh_cn();
    d.ctx.set_locale(zh);
    d.frame();
    right_click(&mut d, |a| a.normal_rect);
    let labels: Vec<String> = menu_items(&d).into_iter().map(|(l, _)| l).collect();
    assert_eq!(labels, vec![zh.cut, zh.copy, zh.paste, zh.select_all]);
}
