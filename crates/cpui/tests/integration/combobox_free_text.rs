//! A combobox that takes any text: what is written, and what is kept.

use crate::common::window;
use cpui::{App, Key, Ui};

struct Mail(String);

impl App for Mail {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let known = [("gmail.com".to_owned(), "Gmail")];
        ui.combobox(&mut self.0, &known).placeholder("Domain").free_text();
    }
}

#[test]
fn a_text_of_its_own_is_kept() {
    let mut harness = window(Mail("example.org".into()));
    // Opening the list and pressing Enter does not put the first option in its place.
    harness.key(Key::Tab);
    harness.key(Key::Down);
    harness.key(Key::Enter);
    harness.settle();
    assert_eq!(harness.app.0, "example.org");
    harness.key(Key::End);
    harness.type_text(".uk");
    harness.settle();
    assert_eq!(harness.app.0, "example.org.uk");
    harness.key(Key::Escape);
    harness.settle();
    assert_eq!(harness.app.0, "example.org");
}
