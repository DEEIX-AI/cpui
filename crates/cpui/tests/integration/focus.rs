//! Keyboard focus and shortcuts.

use cpui::{App, Context, Key, Offscreen, Shortcut, Style, Theme, Ui};

#[derive(Default)]
struct Form {
    name: String,
    clicks: u32,
    agree: bool,
    volume: f64,
    tab: usize,
    fruit: usize,
    dialog: bool,
    dialog_clicks: u32,
    saved: u32,
}

impl App for Form {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if ui.shortcut_pressed(Shortcut::command('s')) {
            self.saved += 1;
        }
        ui.container(Style::column().p(20).gap(10).w(300)).children(|ui| {
            ui.text_input(&mut self.name).placeholder("名字");
            self.clicks += u32::from(ui.button("提交").clicked());
            ui.checkbox(&mut self.agree, "同意");
            ui.slider(&mut self.volume, 0.0..=10.0).step(1.0);
            ui.tabs(&mut self.tab, &[(0, "一"), (1, "二"), (2, "三")]);
            ui.select(&mut self.fruit, &[(0, "苹果"), (1, "香蕉"), (2, "橙子")]);
            let mut clicks = 0;
            if self.dialog {
                ui.open_dialog("dialog");
            }
            ui.dialog("dialog").title("对话框").children(|ui| {
                clicks += u32::from(ui.button("甲").clicked());
                clicks += u32::from(ui.button("乙").clicked());
            });
            self.dialog = ui.is_dialog_open("dialog");
            self.dialog_clicks += clicks;
        });
    }
}

struct Driver {
    r: Offscreen,
    ctx: Context,
    app: Form,
}

impl Driver {
    fn new(app: Form) -> Driver {
        let mut d = Driver {
            r: Offscreen::new(400.0, 400.0, 1.0).unwrap(),
            ctx: Context::new(Theme::light()),
            app,
        };
        d.frame();
        d.frame();
        d
    }

    fn frame(&mut self) {
        self.ctx.frame(&mut self.r, &mut self.app);
    }

    fn keys(&mut self, keys: &[Key]) {
        self.ctx.input.keys.extend_from_slice(keys);
        self.frame();
        self.frame();
    }

    fn tab(&mut self, n: usize, back: bool) {
        self.ctx.input.shift = back;
        for _ in 0..n {
            self.keys(&[Key::Tab]);
        }
        self.ctx.input.shift = false;
    }
}

#[test]
fn tab_moves_focus_in_order_and_space_activates() {
    let mut d = Driver::new(Form::default());
    // The second Tab reaches the button.
    d.tab(2, false);
    d.keys(&[Key::Space]);
    assert_eq!(d.app.clicks, 1);
    d.tab(1, false);
    d.keys(&[Key::Space]);
    assert!(d.app.agree);
    d.tab(1, true);
    d.keys(&[Key::Enter]);
    assert_eq!(d.app.clicks, 2);
    assert_eq!(d.app.name, "", "the space did not land in the input");
}

#[test]
fn tabbing_into_an_input_selects_its_text() {
    let mut d = Driver::new(Form {
        name: "旧名字".into(),
        ..Form::default()
    });
    d.tab(1, false);
    d.ctx.input.text.push('新');
    d.frame();
    assert_eq!(d.app.name, "新");
}

#[test]
fn arrows_adjust_the_focused_slider_tabs_and_select() {
    let mut d = Driver::new(Form::default());
    d.tab(4, false);
    d.keys(&[Key::Right, Key::Right, Key::Right]);
    assert_eq!(d.app.volume, 3.0);
    d.keys(&[Key::End]);
    assert_eq!(d.app.volume, 10.0);
    d.tab(1, false);
    d.keys(&[Key::Right, Key::Right, Key::Right]);
    assert_eq!(d.app.tab, 2, "stops at the last one");
    d.tab(1, false);
    d.keys(&[Key::Down]);
    assert_eq!(d.app.fruit, 1);
    d.keys(&[Key::Up, Key::Up]);
    assert_eq!(d.app.fruit, 0);
}

#[test]
fn dialogs_keep_focus_inside() {
    let mut d = Driver::new(Form {
        dialog: true,
        ..Form::default()
    });
    for _ in 0..5 {
        d.tab(1, false);
        d.keys(&[Key::Space]);
    }
    assert_eq!(
        (d.app.dialog_clicks, d.app.clicks, d.app.agree),
        (5, 0, false)
    );
}

#[test]
fn shortcuts_are_reported_to_the_ui() {
    let mut d = Driver::new(Form::default());
    d.ctx.input.shortcuts.push(Shortcut::command('S'));
    d.frame();
    d.frame();
    assert_eq!(d.app.saved, 1);
    d.ctx.input.shortcuts.push(Shortcut::command('s').shift());
    d.frame();
    assert_eq!(d.app.saved, 1, "with Shift held it is a different shortcut");
}

#[test]
fn clear_focus_takes_the_keyboard_back_and_keeps_it() {
    use crate::common::Driver;

    #[derive(Default)]
    struct Search {
        query: String,
        typed: String,
        keys: Vec<Key>,
        focus: bool,
        clear: bool,
    }

    impl App for Search {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let input = ui.text_input(&mut self.query).response();
            if std::mem::take(&mut self.focus) {
                ui.focus(&input);
            }
            if std::mem::take(&mut self.clear) {
                ui.clear_focus();
            }
            // What the app itself reads once no widget has the keyboard.
            self.typed.push_str(&ui.input().text);
            for key in [Key::Backspace, Key::Enter, Key::Left] {
                if ui.key_pressed(key) {
                    self.keys.push(key);
                }
            }
        }
    }

    let mut d = Driver::new(Search::default());
    d.app.focus = true;
    assert!(d.frame().ime, "the focused input takes text");
    d.type_text("ab");
    assert_eq!(d.app.query, "ab");

    d.app.clear = true;
    let out = d.frame();
    assert!(!out.ime && out.ime_area.is_none(), "the app has the keys");
    let tree = d.ctx.accessibility();
    let root = tree.tree.unwrap().root;
    assert_eq!(tree.focus, root, "assistive technology sees no focus");

    let out = d.frame();
    assert!(
        !out.ime,
        "the input is declared again, but only a press or a request focuses it"
    );

    d.app.typed.clear();
    d.type_text("c");
    assert_eq!(d.app.query, "ab", "typing goes to the app, not the input");
    assert_eq!(d.app.typed, "c", "the app reads it from ui.input()");
    d.app.keys.clear();
    d.key(Key::Backspace);
    assert_eq!(
        d.app.keys,
        vec![Key::Backspace],
        "editing keys reach the app"
    );

    d.app.focus = true;
    assert!(d.frame().ime, "focus can still be given back");
}

#[test]
fn clear_focus_drops_a_focus_request_waiting_for_a_dialog() {
    use crate::common::{Driver, center};
    use cpui::accesskit::Role;

    #[derive(Default)]
    struct Behind {
        show_input: bool,
        query: String,
        clear: bool,
    }

    impl App for Behind {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if self.show_input {
                ui.text_input(&mut self.query).autofocus();
            }
            if ui.button("Open").clicked() {
                ui.open_dialog("dialog");
            }
            ui.dialog("dialog").title("Dialog").children(|ui| {
                if ui.button("Close").clicked() {
                    ui.close_dialog("dialog");
                }
            });
            if std::mem::take(&mut self.clear) {
                ui.clear_focus();
            }
        }
    }

    let mut d = Driver::with_size(Behind::default(), 600.0, 400.0);
    d.click(Role::Button, "Open");
    d.frame();
    // The input appears behind the open dialog, so its autofocus waits for the modal layer.
    d.app.show_input = true;
    d.frame();
    d.app.clear = true;
    d.frame();
    let close = d.node(Role::Button, "Close");
    let out = d.click_at(center(&close));
    assert!(
        !out.ime,
        "a request made before clear_focus does not take the keyboard after the dialog closes"
    );
}

#[test]
fn tab_passes_over_a_widget_that_is_no_tab_stop() {
    use crate::common::Driver;
    use cpui::accesskit::Role;

    #[derive(Default)]
    struct Bar(Vec<&'static str>);
    impl App for Bar {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.0.clear();
            for (label, stop) in [("Close", false), ("Save", true), ("Open", true)] {
                if ui.button(label).tab_stop(stop).response().focused() {
                    self.0.push(label);
                }
            }
        }
    }

    let mut d = Driver::new(Bar::default());
    let tab = |d: &mut Driver<Bar>, back: bool| {
        d.ctx.input.shift = back;
        d.key(Key::Tab);
        d.ctx.input.shift = false;
        d.frame();
        d.app.0.clone()
    };
    assert_eq!(tab(&mut d, false), ["Save"]);
    assert_eq!(
        tab(&mut d, true),
        ["Open"],
        "back past it, round to the end"
    );
    d.click(Role::Button, "Close");
    assert_eq!(d.app.0, ["Close"], "a press still focuses it");
    assert_eq!(
        tab(&mut d, false),
        ["Save"],
        "and Tab goes on to its neighbor"
    );
}

#[test]
fn a_focus_ring_the_window_edge_would_cut_goes_inside() {
    // A window button drawn on a canvas, filled by its own painting.
    struct Corner(cpui::Rect);
    impl App for Corner {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.container(Style::row().w_fill().justify_end()).children(|ui| {
                let button = ui.canvas(46, 32).focusable().paint(|p| {
                    let (w, h) = p.size();
                    p.rect(cpui::Rect::new(0.0, 0.0, w, h), p.theme().muted);
                });
                self.0 = button.rect();
            });
        }
    }

    let theme = Theme {
        motion: 0.0,
        ..Theme::light()
    };
    let mut r = Offscreen::new(200.0, 100.0, 1.0).unwrap();
    let mut ctx = Context::new(theme);
    let mut app = Corner(cpui::Rect::default());
    ctx.frame(&mut r, &mut app);
    // The button's last column, at its middle.
    let (x, y) = (
        (app.0.right() - 1.0) as u32,
        (app.0.y + app.0.h / 2.0) as u32,
    );
    let at = |r: &Offscreen| {
        let image = r.snapshot();
        image.pixels[(y * image.width + x) as usize]
    };
    let before = at(&r);
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_ne!(
        at(&r),
        before,
        "the ring shows inside the button, over its fill"
    );
}
