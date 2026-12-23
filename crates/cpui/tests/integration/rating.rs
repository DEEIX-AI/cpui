//! Rating: choosing stars with the pointer, the keyboard and assistive technology.

use crate::common::window;
use cpui::accesskit::{Action, ActionRequest, Role, TreeId};
use cpui::{App, Key, Style, Ui};
use cpui_test::Harness;

#[derive(Default)]
struct Review {
    stars: u8,
    max: Option<u8>,
    clearable: bool,
    read_only: bool,
    disabled: bool,
    changes: u32,
}

impl App for Review {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            let rating = ui.rating(&mut self.stars).disabled(self.disabled);
            let rating = rating.when_some(self.max, |rating, max| rating.max(max));
            let rating = rating.when(self.clearable, |rating| rating.clearable());
            let rating = rating.when(self.read_only, |rating| rating.read_only());
            self.changes += u32::from(rating.changed());
        });
    }
}

/// The middle of the star `n` of five, from 1.
fn star(harness: &Harness<Review>, role: Role, n: u8) -> (f32, f32) {
    let rect = harness.only(role).rect();
    let slot = rect.w / 5.0;
    (rect.x + slot * (f32::from(n) - 0.5), rect.y + rect.h / 2.0)
}

#[test]
fn clicking_a_star_rates_with_that_many() {
    let mut harness = window(Review::default());
    for n in [4, 1, 5] {
        harness.click_at(star(&harness, Role::Slider, n));
        assert_eq!(harness.app.stars, n);
    }
    assert_eq!(harness.app.changes, 3);
    harness.click_at(star(&harness, Role::Slider, 5));
    assert_eq!(
        (harness.app.stars, harness.app.changes),
        (5, 3),
        "chosen again, it stays"
    );
}

#[test]
fn clicking_the_chosen_star_again_clears_a_clearable_rating() {
    let mut harness = window(Review {
        stars: 3,
        clearable: true,
        ..Review::default()
    });
    harness.click_at(star(&harness, Role::Slider, 3));
    assert_eq!((harness.app.stars, harness.app.changes), (0, 1));
    harness.click_at(star(&harness, Role::Slider, 2));
    assert_eq!(harness.app.stars, 2);
}

#[test]
fn arrow_keys_add_and_take_away_stars() {
    let mut harness = window(Review::default());
    harness.key(Key::Tab);
    for (key, stars) in [
        (Key::Right, 1),
        (Key::Up, 2),
        (Key::Left, 1),
        (Key::Down, 1),
        (Key::End, 5),
        (Key::Right, 5),
        (Key::Home, 1),
    ] {
        harness.key(key);
        assert_eq!(harness.app.stars, stars, "after {key:?}");
    }
    harness.app.clearable = true;
    harness.key(Key::Left);
    assert_eq!(harness.app.stars, 0, "a clearable rating goes down to none");
}

#[test]
fn a_rating_out_of_range_is_kept_until_changed() {
    let mut harness = window(Review {
        stars: 9,
        ..Review::default()
    });
    harness.frame();
    assert_eq!((harness.app.stars, harness.app.changes), (9, 0));
    harness.key(Key::Tab);
    harness.key(Key::Left);
    assert_eq!(harness.app.stars, 4);
}

#[test]
fn assistive_technology_reads_and_steps_the_stars() {
    let mut harness = window(Review {
        stars: 2,
        max: Some(10),
        ..Review::default()
    });
    let node = harness.only(Role::Slider).node;
    let range = (node.min_numeric_value(), node.max_numeric_value());
    assert_eq!(
        (node.numeric_value(), range),
        (Some(2.0), (Some(0.0), Some(10.0)))
    );
    assert!(harness.ctx.accessibility_action(ActionRequest {
        action: Action::Increment,
        target_tree: TreeId::ROOT,
        target_node: harness.only(Role::Slider).id,
        data: None,
    }));
    harness.frame();
    assert_eq!(harness.app.stars, 3);
}

#[test]
fn a_read_only_or_disabled_rating_takes_no_input() {
    for (read_only, role) in [(true, Role::Meter), (false, Role::Slider)] {
        let disabled = !read_only;
        let mut harness = window(Review {
            stars: 3,
            read_only,
            disabled,
            ..Review::default()
        });
        assert_eq!(harness.only(role).node.numeric_value(), Some(3.0));
        harness.click_at(star(&harness, role, 5));
        harness.key(Key::Tab);
        harness.key(Key::Right);
        assert_eq!((harness.app.stars, harness.app.changes), (3, 0));
    }
}
