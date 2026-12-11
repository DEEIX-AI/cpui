//! Dropdown menus: a click on the trigger opens and closes one, a choice or Escape closes it and
//! returns focus to the trigger, and the arrow keys move between items.

use crate::common::harness;
use cpui::accesskit::{Action, ActionRequest, Role, TreeId};
use cpui::{App, Key, Style, Ui};
use cpui_test::Harness;

#[derive(Default)]
struct Page {
    renamed: u32,
    deleted: u32,
    bold: bool,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            let more = ui.button("More").response();
            ui.dropdown_menu(&more).children(|ui| {
                self.renamed += u32::from(ui.menu_item("Rename").clicked());
                self.deleted += u32::from(ui.menu_item("Delete").danger().clicked());
                let bold = ui.menu_item("Bold").description("Heavier text").checked(self.bold);
                if bold.clicked() {
                    self.bold = !self.bold;
                }
                ui.menu_item("Paste").disabled(true);
            });
        });
    }
}

fn is_open(d: &Harness<Page>) -> bool {
    !d.all(Role::Menu).is_empty()
}

#[test]
fn a_click_opens_it_and_a_choice_closes_it() {
    let mut d = harness(Page::default());
    assert!(!is_open(&d));
    d.click(Role::Button, "More");
    d.frame();
    assert!(is_open(&d));
    d.click(Role::MenuItem, "Rename");
    d.frame();
    assert_eq!((d.app.renamed, d.app.deleted), (1, 0));
    assert!(!is_open(&d));
    assert_eq!(
        d.focused().unwrap().name(),
        Some("More"),
        "focus is back on the trigger"
    );
}

#[test]
fn a_second_click_or_escape_closes_it() {
    let mut d = harness(Page::default());
    d.click(Role::Button, "More");
    d.frame();
    d.click(Role::Button, "More");
    d.frame();
    assert!(!is_open(&d));
    d.click(Role::Button, "More");
    d.frame();
    d.key(Key::Escape);
    d.frame();
    assert!(!is_open(&d));
    assert_eq!(d.focused().unwrap().name(), Some("More"));
}

#[test]
fn arrows_move_between_items_and_enter_chooses() {
    let mut d = harness(Page::default());
    d.click(Role::Button, "More");
    d.frame();
    d.key(Key::Down);
    d.key(Key::Down);
    assert_eq!(d.focused().unwrap().name(), Some("Delete"));
    d.key(Key::Up);
    assert_eq!(d.focused().unwrap().name(), Some("Rename"));
    d.key(Key::Enter);
    d.frame();
    assert_eq!((d.app.renamed, d.app.deleted), (1, 0));
    assert!(!is_open(&d));
}

#[test]
fn a_checked_item_switches_and_leaves_the_menu_open() {
    let mut d = harness(Page::default());
    d.click(Role::Button, "More");
    d.frame();
    let bold = d.get(Role::MenuItemCheckBox, "Bold").node;
    assert_eq!(bold.toggled(), Some(cpui::accesskit::Toggled::False));
    assert_eq!(bold.description(), Some("Heavier text"));
    d.click(Role::MenuItemCheckBox, "Bold");
    d.frame();
    assert!(d.app.bold && is_open(&d));
    let bold = d.get(Role::MenuItemCheckBox, "Bold").node;
    assert_eq!(bold.toggled(), Some(cpui::accesskit::Toggled::True));
    // A screen reader reads its text once, and switches and focuses it as a button.
    assert!(bold.children().is_empty() && bold.supports_action(Action::Focus));
    let request = ActionRequest {
        action: Action::Click,
        target_tree: TreeId::ROOT,
        target_node: d.get(Role::MenuItemCheckBox, "Bold").id,
        data: None,
    };
    assert!(d.ctx.accessibility_action(request));
    d.frame();
    d.frame();
    assert!(!d.app.bold && is_open(&d));
}

#[test]
fn a_disabled_item_cannot_be_chosen() {
    let mut d = harness(Page::default());
    d.click(Role::Button, "More");
    d.frame();
    assert!(d.get(Role::MenuItem, "Paste").node.is_disabled());
    d.click(Role::MenuItem, "Paste");
    d.frame();
    assert!(is_open(&d), "the click chose nothing");
}

#[test]
fn letting_go_on_an_item_after_pressing_the_trigger_chooses_it() {
    let mut d = harness(Page::default());
    d.press_at(d.get(Role::Button, "More").center());
    assert!(is_open(&d), "open while the button is held");
    let item = d.get(Role::MenuItem, "Rename").center();
    d.move_to(item);
    d.release_at(item);
    assert_eq!(d.app.renamed, 1);
    assert!(!is_open(&d));
}
