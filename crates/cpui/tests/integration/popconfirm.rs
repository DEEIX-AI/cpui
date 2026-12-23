//! Popconfirm: the action runs only once its question is answered.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Key, Style, Ui};
use cpui_test::Harness;

#[derive(Default)]
struct Files {
    danger: bool,
    deleted: u32,
}

impl App for Files {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            let delete = ui.button("Delete").response();
            let ask = ui.popconfirm(&delete, "Delete this file?").confirm("Delete file");
            let ask = ask.description("It cannot be restored.");
            let ask = if self.danger { ask.danger() } else { ask };
            if ask.confirmed() {
                self.deleted += 1;
            }
        });
    }
}

fn asks(harness: &Harness<Files>) -> bool {
    harness.find(Role::AlertDialog, "Delete this file?").is_some()
}

#[test]
fn only_confirming_runs_the_action() {
    let mut harness = window(Files::default());
    assert!(!asks(&harness));
    harness.click(Role::Button, "Delete");
    harness.frame();
    assert!(asks(&harness));
    assert!(harness.find(Role::Label, "It cannot be restored.").is_some());

    harness.click(Role::Button, "Cancel");
    harness.frame();
    assert_eq!((asks(&harness), harness.app.deleted), (false, 0));

    harness.click(Role::Button, "Delete");
    harness.frame();
    harness.click(Role::Button, "Delete file");
    harness.frame();
    assert_eq!((asks(&harness), harness.app.deleted), (false, 1));
}

#[test]
fn escape_and_a_press_outside_leave_it() {
    let mut harness = window(Files::default());
    for outside in [false, true] {
        harness.click(Role::Button, "Delete");
        harness.frame();
        assert!(asks(&harness));
        match outside {
            true => _ = harness.click_at((390.0, 290.0)),
            false => _ = harness.key(Key::Escape),
        }
        harness.frame();
        assert_eq!((asks(&harness), harness.app.deleted), (false, 0));
    }
}

#[test]
fn the_keyboard_starts_on_the_answer_that_does_no_harm() {
    for (danger, focused, deleted) in [(false, "Delete file", 1), (true, "Cancel", 0)] {
        let mut harness = window(Files { danger, deleted: 0 });
        harness.key(Key::Tab);
        harness.key(Key::Enter);
        harness.frame();
        assert_eq!(harness.focused(), Some(harness.get(Role::Button, focused)));

        harness.key(Key::Enter);
        harness.frame();
        assert_eq!((asks(&harness), harness.app.deleted), (false, deleted));
        let trigger = harness.get(Role::Button, "Delete");
        assert_eq!(harness.focused(), Some(trigger), "the focus goes back");
    }
}
