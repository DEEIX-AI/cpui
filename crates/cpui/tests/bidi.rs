//! Right-to-left text: alignment, hit testing and editing.

mod common;

use common::Driver;
use cpui::{App, Key, Rect, Style, Ui};

struct Page {
    value: String,
    input: Rect,
    wrapped: bool,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(10).w(360)).children(|ui| {
            ui.text("שלום עולם").w_fill().selectable();
            self.input = ui
                .text_input(&mut self.value)
                .when(self.wrapped, |input| input.multiline(4).w(120))
                .response()
                .rect();
        });
    }
}

fn page(value: &str) -> Driver<Page> {
    let app = Page {
        value: value.into(),
        input: Rect::new(0.0, 0.0, 0.0, 0.0),
        wrapped: false,
    };
    Driver::with_size(app, 400.0, 200.0)
}

impl Driver<Page> {
    fn focus_input(&mut self) {
        self.click_node(&self.first(if self.app.wrapped {
            cpui::accesskit::Role::MultilineTextInput
        } else {
            cpui::accesskit::Role::TextInput
        }));
    }

    /// Copies the selection and returns the clipboard text.
    fn copied(&mut self) -> Option<String> {
        self.ctx.input.keys.push(Key::Copy);
        self.frame().clipboard
    }

    /// The caret's byte offset: a zero-width word joiner is typed there and deleted again.
    fn caret(&mut self) -> usize {
        self.type_text("\u{2060}");
        let at = self.app.value.find('\u{2060}').expect("typed at the caret");
        self.key(Key::Backspace);
        at
    }

    /// Presses `key` until the caret stops moving, and returns the offsets it stopped at.
    fn walk(&mut self, key: Key) -> Vec<usize> {
        let mut seen = vec![self.caret()];
        for _ in 0..self.app.value.len() + 2 {
            self.key(key);
            let at = self.caret();
            if seen.last() == Some(&at) {
                break;
            }
            seen.push(at);
        }
        seen
    }
}

#[test]
fn a_right_to_left_label_starts_at_the_right() {
    let mut d = page("");
    // Dragging left from the right edge over the first word selects the logical start.
    d.ctx.input.pointer = Some((338.0, 28.0));
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    d.ctx.input.pointer = Some((280.0, 28.0));
    d.frame();
    (d.ctx.input.released, d.ctx.input.down) = (true, false);
    d.frame();
    let copied = d.copied().unwrap_or_default();
    assert!(
        !copied.is_empty() && "שלום עולם".starts_with(&copied),
        "{copied:?}"
    );
}

#[test]
fn clicking_left_of_hebrew_in_an_input_puts_the_caret_at_its_end() {
    let mut d = page("שלום");
    let input = d.app.input;
    // In a right-to-left paragraph the end is on the left.
    d.click_at((input.x + 13.0, input.y + input.h / 2.0));
    d.type_text("א");
    assert_eq!(d.app.value, "שלוםא");
}

#[test]
fn horizontal_arrows_follow_the_visual_order_of_hebrew_graphemes() {
    let mut d = page("ש\u{05b8}לום");
    let input = d.app.input;
    d.click_at((input.x + input.w - 12.0, input.y + input.h / 2.0));
    d.key(Key::Left);
    d.type_text("א");
    assert_eq!(d.app.value, "ש\u{05b8}אלום");
    d.key(Key::Right);
    d.type_text("ב");
    assert_eq!(d.app.value, "ש\u{05b8}באלום");
}

#[test]
fn horizontal_arrows_skip_duplicate_visual_positions_in_mixed_text() {
    let mut d = page("abc אבג def");
    d.focus_input();
    d.key(Key::Home);
    let mut previous = d.frame().ime_area.unwrap().x;
    for _ in 0..8 {
        d.ctx.input.keys.push(Key::Right);
        let x = d.frame().ime_area.unwrap().x;
        assert!(
            x > previous,
            "the caret stayed at {previous} or went backwards to {x}"
        );
        previous = x;
    }
}

#[test]
fn right_can_cross_a_soft_wrap_in_right_to_left_text() {
    let text = "א".repeat(44);
    let mut d = page(&text);
    d.app.wrapped = true;
    d.frame();
    d.focus_input();
    d.key(Key::SelectAll);
    d.key(Key::Left);
    d.type_text("!");
    assert_eq!(
        d.app.value,
        format!("{text}!"),
        "Left collapses to the RTL end across lines"
    );

    for _ in 0..50 {
        d.key(Key::Right);
    }
    d.type_text("^");
    assert_eq!(d.app.value, format!("^{text}!"));
}

#[test]
fn left_can_cross_a_soft_wrap_in_a_mixed_paragraph() {
    let text = format!("a {}", "א".repeat(44));
    let mut d = page(&text);
    d.app.wrapped = true;
    d.frame();
    d.focus_input();
    d.key(Key::SelectAll);
    d.key(Key::Right);
    d.type_text("!");
    assert_eq!(d.app.value, format!("{text}!"));

    for _ in 0..60 {
        d.key(Key::Left);
    }
    d.type_text("^");
    assert_eq!(d.app.value, format!("^{text}!"));
}

#[test]
fn shift_and_selection_collapse_follow_the_visual_direction() {
    let mut d = page("ש\u{05b8}לום");
    d.focus_input();
    d.key(Key::Home);
    d.ctx.input.shift = true;
    d.key(Key::Left);
    d.ctx.input.shift = false;
    assert_eq!(d.copied().as_deref(), Some("ש\u{05b8}"));

    d.key(Key::Left);
    d.type_text("!");
    assert_eq!(d.app.value, "ש\u{05b8}!לום");
}

#[test]
fn word_arrows_move_in_the_same_visual_direction_as_character_arrows() {
    let mut d = page("שלום עולם");
    d.focus_input();
    d.key(Key::Home);
    d.key(Key::WordLeft);
    d.type_text("!");
    assert_eq!(d.app.value, "שלום! עולם");
    d.key(Key::WordRight);
    d.type_text("^");
    assert_eq!(d.app.value, "^שלום! עולם");
}

#[test]
fn typing_after_arabic_keeps_the_text_in_order() {
    let mut d = page("");
    let input = d.app.input;
    d.click_at((input.x + input.w / 2.0, input.y + input.h / 2.0));
    d.type_text("مرحبا");
    d.type_text(" 123");
    assert_eq!(d.app.value, "مرحبا 123");
    d.key(Key::Home);
    d.type_text("x");
    assert_eq!(d.app.value, "xمرحبا 123");
}

#[test]
fn arrows_reach_inside_right_to_left_runs_that_start_or_end_a_wrapped_row() {
    // Wraps after the first Hebrew word, and puts the second one alone on a row.
    let text = "abc אבגדהוזחטי def ghi jkl מנסעפצקרשת mno";
    let runs = ["אבגדהוזחטי", "מנסעפצקרשת"].map(|run| {
        let start = text.find(run).unwrap();
        start..start + run.len()
    });
    let mut d = page(text);
    d.app.wrapped = true;
    d.frame();
    d.focus_input();
    for (collapse, key, from, to) in [
        (Key::Left, Key::Right, 0, text.len()),
        (Key::Right, Key::Left, text.len(), 0),
    ] {
        d.key(Key::SelectAll);
        d.key(collapse);
        let seen = d.walk(key);
        assert_eq!(
            (seen[0], seen[seen.len() - 1]),
            (from, to),
            "{key:?} crosses every row"
        );
        for run in &runs {
            for (i, _) in text[run.clone()].char_indices().skip(1) {
                let inside = run.start + i;
                assert!(seen.contains(&inside), "{key:?} skips {inside} in {seen:?}");
            }
        }
    }
}

#[test]
fn arrows_cross_paragraphs_of_both_directions_without_turning_back() {
    let text = "first line\n\nאבג דהו\nlast";
    let mut d = page(text);
    d.app.wrapped = true;
    d.frame();
    d.focus_input();
    for (collapse, key, from, to) in [
        (Key::Left, Key::Right, 0, text.len()),
        (Key::Right, Key::Left, text.len(), 0),
    ] {
        d.key(Key::SelectAll);
        d.key(collapse);
        let seen = d.walk(key);
        assert_eq!(
            (seen[0], seen[seen.len() - 1]),
            (from, to),
            "{key:?} in {seen:?}"
        );
        let mut visited = seen.clone();
        visited.sort_unstable();
        visited.dedup();
        assert_eq!(visited.len(), seen.len(), "{key:?} turns back in {seen:?}");
        assert_eq!(
            visited.len(),
            text.chars().count() + 1,
            "{key:?} skips in {seen:?}"
        );
    }
}
