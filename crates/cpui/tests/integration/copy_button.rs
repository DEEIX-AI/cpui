//! The copy button: what it copies, and how it says so.

use std::time::Duration;

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Key, Style, Ui};

struct Token {
    token: &'static str,
    disabled: bool,
    copied: u32,
}

impl App for Token {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::row().p(20).gap(8)).children(|ui| {
            ui.text(self.token).mono();
            let copy = ui.copy_button(self.token).disabled(self.disabled);
            self.copied += u32::from(copy.clicked());
        });
    }
}

fn page(disabled: bool) -> Token {
    let (token, copied) = ("sk-4242", 0);
    Token {
        token,
        disabled,
        copied,
    }
}

#[test]
fn a_click_copies_the_text_and_says_so_for_a_moment() {
    let mut harness = window(page(false));
    let output = harness.click(Role::Button, "Copy");
    assert_eq!(output.clipboard.as_deref(), Some("sk-4242"));
    assert_eq!(harness.app.copied, 1);
    harness.frame();
    assert!(harness.find(Role::Button, "Copied").is_some());

    harness.advance(Duration::from_secs(1));
    assert!(
        harness.find(Role::Button, "Copied").is_some(),
        "long enough to be seen"
    );
    harness.advance(Duration::from_secs(2));
    assert!(
        harness.find(Role::Button, "Copy").is_some(),
        "then ready for the next time"
    );
}

#[test]
fn the_keyboard_copies_too() {
    let mut harness = window(page(false));
    harness.key(Key::Tab);
    assert_eq!(
        harness.key(Key::Enter).clipboard.as_deref(),
        Some("sk-4242")
    );
}

#[test]
fn a_disabled_copy_button_copies_nothing() {
    let mut harness = window(page(true));
    let output = harness.click(Role::Button, "Copy");
    assert_eq!((output.clipboard, harness.app.copied), (None, 0));
    assert!(harness.find(Role::Button, "Copy").is_some());
}
