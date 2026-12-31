//! A context menu of a container, over the widgets inside it.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Key, Place, Ui};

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

#[test]
fn a_press_stays_with_the_paragraph_menu_that_received_it() {
    const TEXT: &str = "select part of this paragraph";
    struct Preview {
        hint: bool,
        can_annotate: bool,
        picks: u32,
    }

    impl App for Preview {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.scroll().w(280).h(80).children(|ui| {
                ui.column().h(120).children(|_| {});
                let paragraph = ui
                    .rich_text::<()>(|t| {
                        t.text(TEXT);
                    })
                    .selectable()
                    .response();
                if self.hint {
                    ui.overlay(Place::At(300.0, 200.0)).children(|ui| {
                        ui.text("Hint");
                    });
                }
                if self.can_annotate {
                    ui.context_menu(&paragraph).children(|ui| {
                        self.picks += u32::from(ui.menu_item("Annotate").clicked());
                    });
                }
            });
        }
    }

    let mut h = window(Preview {
        hint: true,
        can_annotate: false,
        picks: 0,
    });
    h.scroll_at((20.0, 40.0), 0.0, 120.0);
    let label = h.get(Role::Label, TEXT);
    let (x, y) = label.center();
    let start = label.rect().x + 1.0;
    h.drag_at((start, y), (x, y));
    let selected = h.key(Key::Copy).clipboard.unwrap();
    assert!(!selected.is_empty() && selected.len() < TEXT.len());
    let inside = ((start + x) / 2.0, y);

    // Replacing the menu must not deliver the release to the new first item.
    h.secondary_click_at(inside);
    h.press_at(h.get(Role::MenuItem, "Copy").center());
    h.app.can_annotate = true;
    h.release();
    assert_eq!(h.app.picks, 0);

    // Removing an unrelated overlay must not cancel a press in the same menu.
    h.secondary_click_at(inside);
    h.app.hint = false;
    h.click(Role::MenuItem, "Annotate");
    assert_eq!(h.app.picks, 1);
    assert_eq!(h.key(Key::Copy).clipboard, Some(selected));
}
