//! Popconfirm: only its confirm button confirms.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Key, Ui};

#[derive(Default)]
struct Members(u32);

impl App for Members {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let remove = ui.button("Remove member").response();
        let ask = ui.popconfirm(&remove, "Remove this member?").confirm("Remove");
        self.0 += u32::from(ask.danger().confirmed());
    }
}

#[test]
fn a_dangerous_question_is_not_confirmed_by_accident() {
    let mut harness = window(Members::default());
    harness.click(Role::Button, "Remove member");
    harness.settle();
    // The keyboard starts on cancel.
    harness.key(Key::Enter);
    harness.settle();
    assert_eq!(harness.app.0, 0);
    harness.click(Role::Button, "Remove member");
    harness.settle();
    harness.click(Role::Button, "Remove");
    harness.settle();
    assert_eq!(harness.app.0, 1);
}
