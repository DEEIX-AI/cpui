//! Rating: only the user writes the value.

use crate::common::window;
use cpui::{App, Key, Ui};

struct Review {
    stars: u8,
    theirs: u8,
}

impl App for Review {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.rating(&mut self.stars);
        ui.rating(&mut self.theirs).read_only();
    }
}

#[test]
fn only_the_user_writes_a_rating() {
    // A value past the last star is the app's own, and is kept.
    let mut harness = window(Review {
        stars: 9,
        theirs: 2,
    });
    assert_eq!(harness.app.stars, 9);
    harness.key(Key::Tab);
    harness.key(Key::Left);
    assert_eq!((harness.app.stars, harness.app.theirs), (4, 2));
    // The read-only one is no stop: the next Tab comes round to the first again.
    harness.key(Key::Tab);
    harness.key(Key::Right);
    assert_eq!((harness.app.stars, harness.app.theirs), (5, 2));
}
