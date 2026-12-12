//! Description lists: values are read with their labels, and line up beside or under them.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Rect, Ui};
use cpui_test::Harness;

const NOTE: &str = "Leave the parcel with a neighbor if nobody is at home, and ring the bell twice \
    so that they know that it is there";

#[derive(Default)]
struct Order {
    vertical: bool,
    opened: bool,
}

impl App for Order {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let list = ui.description_list();
        let list = if self.vertical { list.vertical() } else { list };
        self.opened |= list.children(|list| {
            list.item("Status").text("Shipped");
            list.item("Delivery instructions").text(NOTE);
            list.item("Customer").children(|ui| ui.button("Ada Lovelace").link().clicked())
        });
    }
}

/// Where the labels are, then where their values are.
fn places(harness: &Harness<Order>) -> (Vec<Rect>, Vec<Rect>) {
    let of = |role| harness.all(role).iter().map(|element| element.rect()).collect();
    (of(Role::Term), of(Role::Definition))
}

#[test]
fn a_screen_reader_reads_each_label_before_its_value() {
    let harness = window(Order::default());
    let tree = harness.ctx.accessibility();
    let node = |id| &tree.nodes.iter().find(|(other, _)| *other == id).unwrap().1;

    let list = harness.only(Role::DescriptionList).node;
    let roles: Vec<_> = list.children().iter().map(|&id| node(id).role()).collect();
    assert_eq!(roles, [Role::Term, Role::Definition].repeat(3));

    let labels: Vec<_> = (list.children().iter().step_by(2)).map(|&id| node(id).label()).collect();
    let expected = ["Status", "Delivery instructions", "Customer"];
    assert_eq!(labels, expected.map(Some));

    let held = |at: usize| node(node(list.children()[at]).children()[0]);
    assert_eq!(held(1).value(), Some("Shipped"));
    assert_eq!(
        (held(5).role(), held(5).label()),
        (Role::Button, Some("Ada Lovelace"))
    );
}

#[test]
fn values_line_up_past_the_widest_label() {
    let harness = window(Order::default());
    let (labels, values) = places(&harness);
    let widest = labels.iter().map(|r| r.right()).fold(0.0, f32::max);
    for value in &values {
        assert_eq!(value.x, values[0].x);
        assert!(value.x > widest, "{value:?} is not past {widest}");
    }
    for label in &labels {
        assert_eq!(label.x, labels[0].x);
    }
}

#[test]
fn a_long_value_wraps_beside_its_label() {
    let harness = window(Order::default());
    let (labels, values) = places(&harness);
    assert!(
        values[1].h > values[0].h * 2.0,
        "{:?} has not wrapped",
        values[1]
    );
    assert!(values[1].right() <= 400.0);
    assert!((values[1].y - labels[1].y).abs() < 1.0);
}

#[test]
fn a_label_is_level_with_a_value_taller_than_text() {
    let harness = window(Order::default());
    let (labels, _) = places(&harness);
    let link = harness.get(Role::Button, "Ada Lovelace").rect();
    let middle = |r: Rect| r.y + r.h / 2.0;
    assert!(
        (middle(link) - middle(labels[2])).abs() <= 1.0,
        "{link:?} {:?}",
        labels[2]
    );
}

#[test]
fn vertical_puts_each_value_under_its_label() {
    let harness = window(Order {
        vertical: true,
        ..Order::default()
    });
    let (labels, values) = places(&harness);
    for (label, value) in labels.iter().zip(&values) {
        assert_eq!(value.x, label.x);
        assert!(value.y >= label.y + label.h);
    }
}

#[test]
fn children_returns_what_a_value_returns() {
    let mut harness = window(Order::default());
    harness.click(Role::Button, "Ada Lovelace");
    assert!(harness.app.opened);
}

struct Commit;

impl App for Commit {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.description_list().children(|list| {
            list.item("Commit").text("596e633f1c0d".repeat(8));
        });
    }
}

#[test]
fn a_value_without_spaces_breaks_instead_of_leaving_the_window() {
    let harness = window(Commit);
    let hash = harness.only(Role::Label).rect();
    assert!(hash.right() <= 400.0, "{hash:?}");
    assert!(hash.h > harness.only(Role::Term).rect().h * 1.5, "{hash:?}");
}

struct Renamed(&'static str);

impl App for Renamed {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.description_list().children(|list| {
            list.item(self.0).text("12 May 2026");
        });
    }
}

#[test]
fn the_label_column_follows_a_longer_label_in_the_same_frame() {
    let mut harness = window(Renamed("Date"));
    let before = harness.only(Role::Definition).rect().x;
    harness.app.0 = "Expected delivery date";
    harness.frame();
    let after = harness.only(Role::Definition).rect().x;
    assert!(after > before && after > harness.only(Role::Term).rect().right());
}
