//! Steps: where each step stands against the current one, and what screen readers are told.

use crate::common::window;
use cpui::accesskit::{AriaCurrent, Role};
use cpui::{App, Ui};

struct Wizard {
    current: usize,
    vertical: bool,
}

impl App for Wizard {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let steps = ui.steps(self.current);
        let steps = if self.vertical {
            steps.vertical()
        } else {
            steps
        };
        steps.children(|steps| {
            steps.item("Account");
            steps.item("Profile").description("Name and photo");
            steps.item("Review");
        });
    }
}

#[test]
fn steps_are_a_named_list_that_marks_the_current_step_and_those_done() {
    let harness = window(Wizard {
        current: 1,
        vertical: false,
    });
    let list = harness.get(Role::List, "Steps").node;
    assert_eq!(list.size_of_set(), Some(3));

    let account = harness.get(Role::ListItem, "Account").node;
    assert_eq!(account.value(), Some("Done"));
    assert_eq!(account.position_in_set(), Some(1));
    assert_eq!(account.aria_current(), None);

    let profile = harness.get(Role::ListItem, "Profile").node;
    assert_eq!(profile.aria_current(), Some(AriaCurrent::Step));
    assert_eq!(profile.description(), Some("Name and photo"));
    assert_eq!(profile.value(), None);

    let review = harness.get(Role::ListItem, "Review").node;
    assert_eq!((review.value(), review.aria_current()), (None, None));
}

#[test]
fn past_the_last_step_every_step_is_done() {
    let harness = window(Wizard {
        current: 3,
        vertical: false,
    });
    for step in harness.all(Role::ListItem) {
        assert_eq!(step.node.value(), Some("Done"));
        assert_eq!(step.node.aria_current(), None);
    }
}

#[test]
fn steps_go_across_a_row_or_down_a_column() {
    let across = window(Wizard {
        current: 0,
        vertical: false,
    });
    let down = window(Wizard {
        current: 0,
        vertical: true,
    });
    let place =
        |harness: &cpui_test::Harness<Wizard>, name| harness.get(Role::ListItem, name).rect();
    let (first, last) = (place(&across, "Account"), place(&across, "Review"));
    assert!(last.x > first.x + first.w && (last.y - first.y).abs() < 1.0);
    let (first, last) = (place(&down, "Account"), place(&down, "Review"));
    assert!(last.y > first.y + first.h && (last.x - first.x).abs() < 1.0);
}

struct Failed;

impl App for Failed {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.steps(1).children(|steps| {
            steps.item("Cart");
            steps.item("Payment").failed(true);
        });
    }
}

#[test]
fn a_failed_step_is_told_as_failed() {
    let harness = window(Failed);
    let payment = harness.get(Role::ListItem, "Payment").node;
    assert_eq!(payment.value(), Some("Failed"));
    assert_eq!(payment.aria_current(), Some(AriaCurrent::Step));
}
