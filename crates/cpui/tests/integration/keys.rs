//! Keys handled by the focused widget or an open popup are not reported to the interface.

use crate::common::window;
use cpui::{App, Key, Style, Ui};
use cpui_test::{Harness, Role};

const WATCHED: [Key; 5] = [
    Key::Backspace,
    Key::Enter,
    Key::Escape,
    Key::Left,
    Key::Space,
];

#[derive(Default)]
struct Page {
    text: String,
    clicks: u32,
    dialog: bool,
    /// Keys seen before the widgets are declared.
    seen: Vec<Key>,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        for key in WATCHED {
            if ui.key_pressed(key) {
                self.seen.push(key);
            }
        }
        ui.container(Style::column().p(20).gap(10).w(300)).children(|ui| {
            ui.text_input(&mut self.text).placeholder("名字");
            self.clicks += u32::from(ui.button("提交").clicked());
        });
        if self.dialog {
            ui.open_dialog("confirm");
        }
        ui.dialog("confirm").title("确认").children(|ui| {
            ui.text("内容");
        });
        self.dialog = ui.is_dialog_open("confirm");
    }
}

fn page() -> Harness<Page> {
    let app = Page {
        text: "张三".into(),
        ..Page::default()
    };
    window(app)
}

trait PageExt {
    fn seen_after(&mut self, key: Key) -> Vec<Key>;
}

impl PageExt for Harness<Page> {
    fn seen_after(&mut self, key: Key) -> Vec<Key> {
        self.app.seen.clear();
        self.key(key);
        self.app.seen.clone()
    }
}

#[test]
fn keys_reach_the_interface_when_nothing_has_focus() {
    let mut harness = page();
    assert_eq!(harness.seen_after(Key::Backspace), [Key::Backspace]);
    assert_eq!(harness.seen_after(Key::Enter), [Key::Enter]);
    assert_eq!(harness.app.text, "张三");
}

#[test]
fn a_focused_text_input_keeps_its_editing_keys() {
    let mut harness = page();
    harness.click_at(harness.only(Role::TextInput).center());
    assert_eq!(harness.seen_after(Key::Backspace), []);
    assert_eq!(harness.app.text, "张");
    assert_eq!(harness.seen_after(Key::Left), []);
    // Inputs ignore Escape.
    assert_eq!(harness.seen_after(Key::Escape), [Key::Escape]);
}

#[test]
fn a_focused_button_keeps_space_and_enter_only() {
    let mut harness = page();
    harness.click(Role::Button, "提交");
    assert_eq!(harness.app.clicks, 1);
    assert_eq!(harness.seen_after(Key::Enter), []);
    assert_eq!(harness.seen_after(Key::Space), []);
    assert_eq!(harness.app.clicks, 3);
    assert_eq!(harness.seen_after(Key::Backspace), [Key::Backspace]);
}

#[test]
fn keys_are_reported_again_after_focus_moves_away() {
    let mut harness = page();
    harness.click_at(harness.only(Role::TextInput).center());
    assert_eq!(harness.seen_after(Key::Backspace), []);
    harness.click(Role::Button, "提交");
    assert_eq!(harness.seen_after(Key::Backspace), [Key::Backspace]);
    assert_eq!(harness.app.text, "张");
}

#[test]
fn an_open_dialog_keeps_escape() {
    let mut harness = page();
    harness.app.dialog = true;
    harness.frame();
    assert_eq!(harness.seen_after(Key::Escape), []);
    assert!(!harness.app.dialog);
    harness.frame();
    assert_eq!(harness.seen_after(Key::Escape), [Key::Escape]);
}

#[test]
fn focus_replay_delivers_input_without_repeating_app_events() {
    #[derive(Default)]
    struct Search {
        paste: bool,
        actions: u32,
        raw_events: u32,
        received: u32,
        target: Option<cpui::Response>,
        text: String,
    }

    impl App for Search {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let paste = cpui::Shortcut::command('v');
            let (trigger, raw) = if self.paste {
                (
                    ui.shortcut_pressed(paste),
                    ui.input().shortcuts.contains(&paste),
                )
            } else {
                (
                    ui.key_pressed(Key::Escape),
                    ui.input().keys.contains(&Key::Escape),
                )
            };
            self.raw_events += u32::from(raw);
            if trigger && let Some(target) = self.target {
                self.actions += 1;
                ui.focus(&target);
            }
            let target = if self.paste {
                ui.text_input(&mut self.text).reject_multiline_paste().response()
            } else {
                ui.canvas(32, 24).keys(&[Key::Escape]).paint(|_| {})
            };
            let received = if self.paste {
                target.pasted() && target.paste_rejected()
            } else {
                ui.key_pressed_on(&target, Key::Escape)
            };
            self.received += u32::from(received);
            self.target = Some(target);
        }
    }

    for paste in [false, true] {
        let mut harness = window(Search {
            paste,
            ..Search::default()
        });
        if paste {
            harness.ctx.input.push_shortcut(cpui::Shortcut::command('v'));
            harness.ctx.input.text.push('a');
            harness.ctx.input.push_paste("rejected\r\n");
            harness.ctx.input.push_paste("bc");
        } else {
            harness.ctx.input.push_key(Key::Escape);
        }
        harness.frame();
        let app = &harness.app;
        assert_eq!(
            (app.actions, app.raw_events, app.received),
            (1, 1, 1),
            "paste: {paste}"
        );
        if paste {
            assert_eq!(app.text, "abc");
        }
    }
}
