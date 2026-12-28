//! A context menu of a container, over the widgets inside it.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Key, Ui};

#[derive(Default)]
struct Files;

impl App for Files {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let (inner, outer) = ui.column().p(20).gap(8).children_with_response(|ui| {
            ui.button("Plain");
            ui.button("Own menu").response()
        });
        // The outer one first: the order of the menus does not decide.
        ui.context_menu(&outer).children(|ui| {
            ui.menu_item("Outer");
        });
        ui.context_menu(&inner).children(|ui| {
            ui.menu_item("Inner");
        });
    }
}

#[test]
fn the_innermost_target_of_a_secondary_click_opens_its_menu() {
    for (button, shown, hidden) in [("Plain", "Outer", "Inner"), ("Own menu", "Inner", "Outer")] {
        let mut harness = window(Files);
        harness.secondary_click(Role::Button, button);
        harness.settle();
        harness.get(Role::MenuItem, shown);
        assert!(harness.all(Role::MenuItem).iter().all(|item| item.name() != Some(hidden)));
    }
}

const TEXT: &str = "Read, not edited, and copied";

#[derive(Default)]
struct Document;

impl App for Document {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.rich_text::<()>(|t| {
            t.text("Read, not edited, ");
            t.code("and copied");
        })
        .selectable();
    }
}

#[test]
fn a_right_click_on_a_rich_text_paragraph_offers_copy_and_select_all() {
    let mut harness = window(Document::default());
    harness.secondary_click(Role::Label, TEXT);
    harness.settle();
    let names: Vec<String> = harness
        .all(Role::MenuItem)
        .iter()
        .map(|item| item.name().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(names, ["Copy", "Select All"]);
}

#[test]
fn copying_a_selected_rich_text_paragraph_takes_its_text() {
    let mut harness = window(Document::default());
    // A triple click on the paragraph selects all of it.
    for _ in 0..3 {
        harness.click(Role::Label, TEXT);
    }
    assert_eq!(harness.key(Key::Copy).clipboard.as_deref(), Some(TEXT));

    for _ in 0..3 {
        harness.click(Role::Label, TEXT);
    }
    harness.secondary_click(Role::Label, TEXT);
    harness.settle();
    assert_eq!(
        harness.click(Role::MenuItem, "Copy").clipboard.as_deref(),
        Some(TEXT)
    );
}

#[test]
fn an_app_menu_over_a_paragraph_in_a_scroll_area_can_be_chosen() {
    use std::cell::Cell;
    use std::rc::Rc;

    #[derive(Default)]
    struct Preview {
        picked: Rc<Cell<u32>>,
    }

    impl App for Preview {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let picked = Rc::clone(&self.picked);
            ui.scroll().fill().children(|ui| {
                ui.column().w(320).gap(6).children(|ui| {
                    for i in 0..12 {
                        ui.text(format!("Line {i}"));
                    }
                    let paragraph = ui
                        .rich_text::<()>(|t| {
                            t.text("A paragraph of the document");
                        })
                        .selectable()
                        .response();
                    ui.context_menu(&paragraph).children(|ui| {
                        if ui.menu_item("Copy paragraph").clicked() {
                            picked.set(picked.get() + 1);
                        }
                        if ui.menu_item("Copy all").clicked() {
                            picked.set(picked.get() + 10);
                        }
                    });
                });
            });
        }
    }

    let mut harness = window(Preview::default());
    harness.secondary_click(Role::Label, "A paragraph of the document");
    harness.settle();
    harness.click(Role::MenuItem, "Copy paragraph");
    assert_eq!(harness.app.picked.get(), 1);
}
