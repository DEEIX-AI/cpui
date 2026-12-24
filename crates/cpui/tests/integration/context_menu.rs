//! A context menu of a container, over the widgets inside it.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Ui};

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
