//! Timeline: events down a column, what screen readers are told, and content under an event.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, IconName, Tone, Ui};

#[derive(Default)]
struct History {
    /// Times "Track parcel" was pressed.
    tracked: u32,
}

impl App for History {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let tracked = ui.timeline().children(|timeline| {
            timeline.item("Order placed").description("12 May, 09:14");
            timeline.item("Payment declined").tone(Tone::Danger);
            timeline
                .item("Shipped")
                .icon(IconName::Truck)
                .children(|ui| ui.button("Track parcel").link().clicked())
        });
        self.tracked += u32::from(tracked);
    }
}

#[test]
fn a_timeline_is_a_named_list_of_events_with_their_descriptions() {
    let harness = window(History::default());
    let list = harness.get(Role::List, "Timeline").node;
    assert_eq!(list.size_of_set(), Some(3));

    let placed = harness.get(Role::ListItem, "Order placed").node;
    assert_eq!(placed.position_in_set(), Some(0));
    assert_eq!(placed.description(), Some("12 May, 09:14"));
    let shipped = harness.get(Role::ListItem, "Shipped").node;
    assert_eq!(shipped.position_in_set(), Some(2));
    // An event speaks for its name and description, which are not read again.
    assert!(harness.all(Role::Label).is_empty());
}

#[test]
fn events_go_down_a_column_and_take_content_under_them() {
    let mut harness = window(History::default());
    let place =
        |harness: &cpui_test::Harness<History>, name| harness.get(Role::ListItem, name).rect();
    let (first, second) = (
        place(&harness, "Order placed"),
        place(&harness, "Payment declined"),
    );
    assert!(second.y >= first.y + first.h && (second.x - first.x).abs() < 1.0);

    let shipped = place(&harness, "Shipped");
    let button = harness.get(Role::Button, "Track parcel").rect();
    assert!(button.y > shipped.y && button.y + button.h <= shipped.y + shipped.h + 0.5);
    harness.click(Role::Button, "Track parcel");
    assert_eq!(harness.app.tracked, 1);
}
