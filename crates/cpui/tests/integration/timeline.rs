//! Timeline: what is under an event stays within a screen reader's reach.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Ui};

#[derive(Default)]
struct Order(bool);

impl App for Order {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.timeline().children(|timeline| {
            timeline.item("Shipped").children(|ui| {
                self.0 |= ui.button("Track parcel").clicked();
            });
        });
    }
}

#[test]
fn a_button_under_an_event_is_listed() {
    let mut harness = window(Order::default());
    harness.click(Role::Button, "Track parcel");
    assert!(harness.app.0);
}
