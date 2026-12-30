//! Selecting and copying labels, and double-click word selection in inputs.

use crate::common::window;
use cpui::{App, Key, Rect, Style, Ui};
use cpui_test::Harness;

struct Page {
    name: String,
    input: Rect,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(10).w(360)).children(|ui| {
            ui.text("hello world 你好").selectable();
            ui.text("不可选中的文字");
            self.input = ui.text_input(&mut self.name).response().rect();
        });
    }
}

fn page() -> Harness<Page> {
    window(Page {
        name: "alpha beta".into(),
        input: Rect::new(0.0, 0.0, 0.0, 0.0),
    })
}

fn press(harness: &mut Harness<Page>, at: (f32, f32)) {
    harness.press_at(at);
}

fn copied(harness: &mut Harness<Page>) -> Option<String> {
    harness.key(Key::Copy).clipboard
}

#[test]
fn dragging_across_a_selectable_label_selects_its_text() {
    let mut harness = page();
    press(&mut harness, (20.0, 28.0));
    harness.move_to((370.0, 28.0));
    harness.release();
    assert_eq!(copied(&mut harness).as_deref(), Some("hello world 你好"));
    press(&mut harness, (200.0, 250.0));
    harness.release();
    assert_eq!(copied(&mut harness), None);
}

#[test]
fn a_label_menu_takes_editing_keys_from_the_focused_input() {
    use cpui_test::Role;

    let mut h = page();
    let label = "hello world 你好";
    h.click_at(h.only(Role::TextInput).center());
    // Both keys can arrive in the frame that opens the menu.
    h.ctx.input.push_key(Key::SelectAll);
    h.ctx.input.push_key(Key::Cut);
    h.secondary_click(Role::Label, label);
    assert_eq!(h.app.name, "alpha beta");
    assert_eq!(h.key(Key::Copy).clipboard.as_deref(), Some(label));

    h.key(Key::Down);
    h.key(Key::SelectAll);
    assert_eq!(h.key(Key::Copy).clipboard.as_deref(), Some(label));
}

#[test]
fn tracked_labels_wrap_and_copy_from_the_visible_line() {
    use cpui::{Align, Font};
    use cpui_test::Role;

    const TEXT: &str = "AA AA";
    const SPACING: f32 = 14.0;
    #[derive(Default)]
    struct Label {
        spacing: f32,
        clamp: Option<u32>,
        first_edge: f32,
    }
    impl App for Label {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let font = Font::ui(18.0);
            let fonts = ui.font_system();
            let pair = fonts.measure(font, "AA") + SPACING;
            let ellipsis = fonts.measure(font, "…");
            let width = if self.clamp.is_some() {
                (pair + ellipsis).ceil() + 2.0
            } else {
                // Both words would fit if the gap between the break units were dropped.
                fonts.measure(font, TEXT) + 3.5 * SPACING
            };
            self.first_edge = (width - ellipsis) / 2.0;
            let label = ui
                .text(TEXT)
                .text_size(18)
                .letter_spacing(self.spacing)
                .line_height(24)
                .text_align(Align::Center)
                .w(width)
                .selectable();
            if let Some(lines) = self.clamp {
                label.line_clamp(lines);
            }
        }
    }

    let mut harness = window(Label::default());
    let rect = |h: &Harness<Label>| h.get(Role::Label, TEXT).rect();
    assert_eq!(rect(&harness).h, 24.0);
    harness.app.spacing = SPACING;
    harness.frame();
    assert_eq!(rect(&harness).h, 48.0, "spacing wraps the second word");
    harness.app.clamp = Some(1);
    harness.frame();
    let r = rect(&harness);
    assert_eq!(r.h, 24.0);
    // Begin at the first caret boundary and drag past the visible end, over the ellipsis.
    harness.press_at((r.x + harness.app.first_edge, r.y + 12.0));
    harness.move_to((r.right() - 1.0, r.y + 12.0));
    harness.release();
    assert_eq!(harness.key(Key::Copy).clipboard.as_deref(), Some("A"));
}

#[test]
fn a_selection_across_a_middle_ellipsis_copies_the_omitted_text() {
    use cpui::{Font, TextDirection};
    use cpui_test::Role;

    const NAME: &str = "Ae\u{301}report-2026-final👩‍💻Z";
    const SHOWN: &str = "Ae\u{301}…👩‍💻Z";

    struct Name([f32; 2]);
    impl App for Name {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let font = Font::ui(18.0);
            let fonts = ui.font_system();
            let width = fonts.measure(font, SHOWN).ceil() + 1.0;
            self.0 = ["Ae\u{301}".len(), SHOWN.len() - 1]
                .map(|i| fonts.caret_x(font, SHOWN, TextDirection::Ltr, i));
            ui.text(NAME).text_size(18).w(width).truncate_middle().selectable();
            ui.text("another file").selectable();
        }
    }

    let mut h = window(Name([0.0; 2]));
    let label = h.get(Role::Label, NAME).rect();
    let [start, end] = h.app.0.map(|x| (label.x + x, label.y + label.h / 2.0));
    h.drag_at(start, end);
    // Both commands arrive before the next frame. Copy takes the selection as it was.
    h.ctx.input.push_key(Key::Copy);
    assert_eq!(
        h.key(Key::SelectAll).clipboard.as_deref(),
        Some("report-2026-final👩‍💻")
    );
    assert_eq!(h.key(Key::Copy).clipboard.as_deref(), Some(NAME));

    h.secondary_click(Role::Label, "another file");
    h.ctx.input.push_key(Key::SelectAll);
    assert_eq!(h.key(Key::Copy).clipboard.as_deref(), Some("another file"));
}

#[test]
fn double_click_selects_a_word_and_triple_click_everything() {
    let mut harness = page();
    for _ in 0..2 {
        press(&mut harness, (30.0, 28.0));
        harness.release();
    }
    assert_eq!(copied(&mut harness).as_deref(), Some("hello"));
    press(&mut harness, (30.0, 28.0));
    harness.release();
    assert_eq!(copied(&mut harness).as_deref(), Some("hello world 你好"));
}

#[test]
fn plain_labels_are_not_selectable() {
    let mut harness = page();
    press(&mut harness, (20.0, 55.0));
    harness.move_to((200.0, 55.0));
    harness.release();
    assert_eq!(copied(&mut harness), None);
}

#[test]
fn double_click_in_a_text_input_keeps_the_whole_word() {
    let mut harness = page();
    let at = (
        harness.app.input.x + 16.0,
        harness.app.input.y + harness.app.input.h / 2.0,
    );
    for _ in 0..2 {
        press(&mut harness, at);
        harness.release();
    }
    assert_eq!(copied(&mut harness).as_deref(), Some("alpha"));
}
