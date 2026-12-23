//! The character counter of text inputs.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Rect, Style, Ui};
use cpui_test::Harness;

#[derive(Default)]
struct Post {
    text: String,
    limit: Option<usize>,
    multiline: bool,
    input: Rect,
}

impl App for Post {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).w(300)).children(|ui| {
            let input = ui.text_input(&mut self.text).counter();
            let input = input.when_some(self.limit, |i, limit| i.max_length(limit));
            self.input = input.when(self.multiline, |i| i.multiline(2)).response().rect();
        });
    }
}

fn counter(harness: &Harness<Post>, text: &str) -> Rect {
    harness.get(Role::Label, text).rect()
}

#[test]
fn the_counter_follows_the_typing_up_to_the_limit() {
    for multiline in [false, true] {
        let post = Post {
            text: "né".into(),
            limit: Some(5),
            multiline,
            ..Post::default()
        };
        let mut harness = window(post);
        counter(&harness, "2/5");
        let input = harness.app.input;
        harness.click_at((input.x + 40.0, input.y + input.h / 2.0));
        harness.type_text("日");
        counter(&harness, "3/5");
        harness.type_text("本語です");
        assert_eq!(harness.app.text.chars().count(), 5);
        counter(&harness, "5/5");
    }
}

#[test]
fn without_a_limit_it_counts_alone_and_over_one_it_says_so() {
    counter(
        &window(Post {
            text: "four".into(),
            ..Post::default()
        }),
        "4",
    );
    let long = Post {
        text: "too long".into(),
        limit: Some(4),
        ..Post::default()
    };
    counter(&window(long), "8/4");
}

#[test]
fn it_sits_at_the_end_of_one_line_and_under_several() {
    let post = |multiline| Post {
        text: "Hi".into(),
        limit: Some(80),
        multiline,
        ..Post::default()
    };
    let harness = window(post(false));
    let (input, count) = (harness.app.input, counter(&harness, "2/80"));
    assert!(
        input.right() <= count.x && count.right() < 280.0,
        "inside the frame, after the text"
    );
    assert!(input.y < count.y && count.bottom() < input.bottom());

    let harness = window(post(true));
    let (input, count) = (harness.app.input, counter(&harness, "2/80"));
    assert!(
        (input.x, input.right()) == (20.0, 280.0),
        "the input keeps its width"
    );
    assert!(count.y >= input.bottom() && (count.right() - input.right()).abs() < 1.0);
}
