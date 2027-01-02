//! Sliders, tabs, progress bars, bitmaps and bitmap icons.

use std::time::Duration;

use cpui::accesskit::Role;
use cpui::{App, Bitmap, Key, Rect, Style, Theme, Ui};
use cpui_test::{Harness, Setup};

use crate::common::{sized, window};

#[derive(Default)]
struct Controls {
    value: f64,
    slider: Rect,
    changed: u32,
    tab: usize,
    tabs: Rect,
    tab_changes: u32,
    bitmap: Option<Bitmap>,
}

impl App for Controls {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(16).w(300)).children(|ui| {
            let r = ui.slider(&mut self.value, 0.0..=10.0).step(1.0).response();
            self.slider = r.rect();
            self.changed += u32::from(r.changed());
            let tabs = [(0, "概览"), (1, "设置"), (2, "关于")];
            let r = ui.tabs(&mut self.tab, &tabs).response();
            self.tabs = r.rect();
            self.tab_changes += u32::from(r.changed());
            if let Some(bitmap) = &self.bitmap {
                ui.image(bitmap).size(4, 2);
            }
        });
    }
}

#[test]
fn sliders_follow_the_pointer_and_snap_to_steps() {
    let mut harness = window(Controls::default());
    let s = harness.app.slider;
    harness.press_at((s.right() - 1.0, s.y + 8.0));
    harness.frame();
    assert_eq!(harness.app.value, 10.0);
    // About 0.43, rounded by the step to 4.
    harness.move_to((s.x + 8.0 + (s.w - 16.0) * 0.43, s.y + 8.0));
    assert_eq!(harness.app.value, 4.0);
    harness.release();
    harness.move_to((s.x + 1.0, s.y + 8.0));
    assert_eq!(harness.app.value, 4.0);
    assert_eq!(harness.app.changed, 2);
}

#[test]
fn tabs_select_the_clicked_label() {
    let mut harness = window(Controls::default());
    let t = harness.app.tabs;
    // Click inside the third of three similar tabs.
    let at = (t.x + t.w * 0.85, t.y + t.h / 2.0);
    harness.press_at(at);
    harness.release();
    assert_eq!((harness.app.tab, harness.app.tab_changes), (2, 1));
}

#[test]
fn tabs_apply_navigation_keys_in_order_within_one_frame() {
    for (keys, expected) in [
        ([Key::Home, Key::Right], 1),
        ([Key::Right, Key::Home], 0),
        ([Key::End, Key::Left], 1),
        ([Key::Left, Key::End], 2),
    ] {
        for split in [true, false] {
            let mut harness = window(Controls {
                tab: 1,
                ..Controls::default()
            });
            // Tab once to the slider, then to the tabs.
            for _ in 0..2 {
                harness.key(Key::Tab);
            }
            for key in keys {
                harness.ctx.input.keys.push(key);
                if split {
                    harness.frame();
                }
            }
            harness.frame();
            assert_eq!(
                harness.app.tab, expected,
                "keys {keys:?}, separate frames: {split}"
            );
        }
    }
}

#[test]
fn loading_indicators_follow_motion_and_resume_without_replaying_progress() {
    struct Loading(Option<f64>);
    impl App for Loading {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.progress(self.0).w(120);
            ui.progress_ring(self.0);
            if self.0.is_none() {
                ui.button("Save").loading(true);
                ui.skeleton();
            }
        }
    }

    let mut h = sized(Loading(None), 180.0, 140.0);
    let off = h.advance(Duration::from_millis(250));
    assert!(!off.repaint && off.wake.is_none() && off.damaged == 0.0);
    let progress = |h: &Harness<Loading>, expected| {
        let controls = h.all(Role::ProgressIndicator);
        assert_eq!(controls.len(), 2);
        for control in &controls {
            assert_eq!(control.node.numeric_value(), expected);
        }
        controls[0].rect()
    };
    progress(&h, None);

    h.ctx.set_window_focused(false);
    h.ctx.set_theme(Theme::light());
    let moving = h.frame();
    assert!(moving.repaint && moving.wake.is_some(), "active by default");
    h.ctx.set_pause_loading_when_unfocused(true);
    let paused = h.frame();
    assert!(!paused.repaint && paused.wake.is_none());

    h.ctx.set_window_focused(true);
    let resumed = h.advance(Duration::from_millis(100));
    assert!(resumed.repaint && resumed.wake.is_some() && resumed.damaged > 0.0);

    h.ctx.set_window_focused(false);
    h.app.0 = Some(0.75);
    let update = h.frame();
    assert!(update.damaged > 0.0 && !update.repaint && update.wake.is_none());
    // The fill reaches the reported fraction even before the window has focus again.
    let bar = progress(&h, Some(0.75));
    let image = h.snapshot();
    let row = (bar.y + bar.h / 2.0) as usize * image.width as usize;
    let pixel = |fraction: f32| image.pixels[row + (bar.x + bar.w * fraction) as usize];
    assert_ne!(pixel(0.7), pixel(0.8));
    h.ctx.set_window_focused(true);
    assert!(!h.frame().repaint, "the last update was already shown");
}

#[test]
fn bitmaps_check_their_size_and_draw_without_redrawing_when_unchanged() {
    assert!(Bitmap::from_rgba(2, 2, vec![0; 15]).is_none());
    let red_green: Vec<u8> = [[255, 0, 0, 255], [0, 255, 0, 255]].concat();
    let bitmap = Bitmap::from_rgba(2, 1, red_green).unwrap();
    assert_eq!(bitmap.size(), (2, 1));
    let mut harness = window(Controls {
        bitmap: Some(bitmap),
        ..Controls::default()
    });
    let out = harness.frame();
    assert_eq!(out.damaged, 0.0, "the same bitmap is not redrawn");
    // Scaled to 4×2: left red, right green.
    let image = harness.snapshot();
    let reds = image.pixels.iter().filter(|&&p| p & 0xffffff == 0xff0000).count();
    let greens = image.pixels.iter().filter(|&&p| p & 0xffffff == 0x00ff00).count();
    assert_eq!((reds, greens), (4, 4));
}

#[test]
fn bitmaps_drawn_smaller_average_the_pixels_they_cover() {
    struct Images(Vec<(Bitmap, (f32, f32))>, Vec<Rect>);
    impl App for Images {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.1 = (self.0.iter())
                .map(|(bitmap, (w, h))| ui.image(bitmap).size(*w, *h).response().rect())
                .collect();
        }
    }
    let gray = |v: u8| [v, v, v, 255];
    // Black, white and black two pixels wide: each covers one and a half.
    let thirds = [gray(0), gray(255), gray(0)].concat();
    // A 4 × 4 checkerboard 2 × 2: each covers two white pixels of four.
    let board: Vec<u8> =
        (0..16).flat_map(|i| gray(if (i + i / 4) % 2 == 0 { 255 } else { 0 })).collect();
    // Red beside clear, one pixel wide: half covered, and still red.
    let edge = [[255, 0, 0, 255], [0, 0, 0, 0]].concat();
    let images = vec![
        (Bitmap::from_rgba(3, 1, thirds).unwrap(), (2.0, 1.0)),
        (Bitmap::from_rgba(4, 4, board).unwrap(), (2.0, 2.0)),
        (Bitmap::from_rgba(2, 1, edge).unwrap(), (1.0, 1.0)),
    ];
    let mut harness = window(Images(images, Vec::new()));
    harness.frame();
    let image = harness.snapshot();
    let at = |rect: Rect, x: f32, y: f32| {
        let (x, y) = ((rect.x + x) as usize, (rect.y + y) as usize);
        image.pixels[y * image.width as usize + x] & 0xff_ffff
    };
    let [thirds, board, edge] = harness.app.1[..] else {
        panic!("three images")
    };
    assert_eq!([at(thirds, 0.0, 0.0), at(thirds, 1.0, 0.0)], [0x55_5555; 2]);
    assert_eq!(
        [0.0, 1.0].map(|y| [at(board, 0.0, y), at(board, 1.0, y)]),
        [[0x80_8080; 2]; 2]
    );
    assert_eq!(
        at(edge, 0.0, 0.0),
        0xff_7f7f,
        "half red over the white background"
    );
}

#[test]
fn bitmaps_drawn_smaller_stay_averaged_as_they_scroll() {
    struct Board(Bitmap, Rect);
    impl App for Board {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.scroll().w(40).h(60).children(|ui| {
                // At 1.5×, its top is on the middle of a pixel.
                ui.column().pt(7).h(400).children(|ui| {
                    self.1 = ui.image(&self.0).size(3, 3).response().rect();
                });
            });
        }
    }
    let gray = |v: u8| [v, v, v, 255];
    // A 1-pixel checkerboard, drawn smaller: averaged, it has neither black nor white.
    let board = (0..36).flat_map(|i| gray(if (i + i / 6) % 2 == 0 { 255 } else { 0 }));
    let board = Bitmap::from_rgba(6, 6, board.collect::<Vec<u8>>()).unwrap();
    let setup = Setup::new().size(40, 60).scale(1.5);
    let mut harness = Harness::with(setup, Board(board, Rect::default()));
    for step in 0..24 {
        (harness.ctx.input.pointer, harness.ctx.input.scroll) = (Some((20.0, 30.0)), 0.25);
        (harness.ctx.input.touch_scroll, harness.ctx.input.down) = (true, true);
        harness.frame();
        let image = harness.snapshot();
        // Its rect is from before this step: look a pixel inside it.
        let px = |v: f32| (v * 1.5) as u32;
        let r = harness.app.1;
        let (xs, ys) = (
            px(r.x) + 1..px(r.right()) - 1,
            px(r.y) + 1..px(r.bottom()) - 1,
        );
        for (x, y) in ys.flat_map(|y| xs.clone().map(move |x| (x, y))) {
            let p = image.pixels[(y * image.width + x) as usize] & 0xff_ffff;
            assert!(
                p != 0 && p != 0xff_ffff,
                "step {step}: {p:06x} at ({x}, {y})"
            );
        }
    }
}

#[test]
fn a_bitmap_icon_is_scaled_into_the_icon_square_without_stretching() {
    struct Service(Bitmap);
    impl App for Service {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.button("Service").icon(&self.0);
        }
    }
    // Four times an icon's size, twice as wide as tall.
    let red = Bitmap::from_rgba(64, 32, [255, 0, 0, 255].repeat(64 * 32)).unwrap();
    let theme = Theme::light();
    let harness = sized(Service(red), 200.0, 60.0);
    let image = harness.snapshot();
    let (xs, ys): (Vec<u32>, Vec<u32>) = (0..image.width * image.height)
        .filter(|&i| image.pixels[i as usize] & 0xffffff == 0xff0000)
        .map(|i| (i % image.width, i / image.width))
        .unzip();
    let extent = |v: Vec<u32>| v.iter().max().unwrap() - v.iter().min().unwrap() + 1;
    let (w, h, side) = (extent(xs), extent(ys), theme.font_size as u32 + 2);
    assert!(w == side && h.abs_diff(side / 2) <= 1, "{w}×{h} in {side}");
}

#[test]
fn tab_geometry_is_independent_of_selection() {
    struct Pages(usize);
    impl App for Pages {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.tabs(&mut self.0, &[(0, "Import"), (1, "Result")]).line().tab_min_w(240);
        }
    }

    let mut harness = sized(Pages(0), 480.0, 300.0);
    harness.settle();
    let geometry = |harness: &Harness<Pages>| {
        ["Import", "Result"].map(|label| {
            let rect = harness.get(Role::Tab, label).rect();
            (rect.x, rect.w)
        })
    };
    let before = geometry(&harness);
    assert_eq!(before, [(0.0, 240.0), (240.0, 240.0)]);
    harness.click(Role::Tab, "Result");
    harness.settle();
    assert_eq!(harness.app.0, 1);
    assert_eq!(geometry(&harness), before);

    // Spacing is restored when the strip has room for it.
    harness.resize(484.0, 300.0);
    harness.settle();
    assert_eq!(geometry(&harness), [(0.0, 240.0), (244.0, 240.0)]);

    // Too little room for the minimum widths still scrolls to the selected tab.
    harness.resize(440.0, 300.0);
    harness.settle();
    let last = geometry(&harness)[1];
    assert_eq!((last.0 + last.1, last.1), (440.0, 240.0));
    harness.key(Key::Tab);
    harness.key(Key::Home);
    harness.settle();
    assert_eq!(harness.app.0, 0);
    assert_eq!(geometry(&harness)[0], (0.0, 240.0));
}

#[test]
fn tabs_fit_the_container_not_the_window() {
    struct Pages(usize);
    impl App for Pages {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().w(480).children(|ui| {
                ui.tabs(&mut self.0, &[(0, "Import"), (1, "Result")]).line().tab_min_w(240);
            });
        }
    }

    let mut harness = sized(Pages(0), 800.0, 300.0);
    harness.settle();
    let first = harness.get(Role::Tab, "Import").rect();
    let last = harness.get(Role::Tab, "Result").rect();
    assert_eq!((first.w, last.x, last.w), (240.0, 240.0, 240.0));
    harness.click(Role::Tab, "Result");
    harness.settle();
    assert_eq!(harness.get(Role::Tab, "Import").rect(), first);
    assert_eq!(harness.get(Role::Tab, "Result").rect(), last);
}

/// Open files in a window too narrow for their tabs.
struct Files {
    open: Vec<u8>,
    file: u8,
    /// The tab asked to close, which the app removes when it likes.
    asked: Option<u8>,
}

impl App for Files {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let tabs: Vec<(u8, String)> =
            (self.open.iter()).map(|&n| (n, format!("文件 {n}"))).collect();
        let mut closed = None;
        ui.tabs(&mut self.file, &tabs).closable(&mut closed);
        self.asked = closed.or(self.asked);
    }
}

#[test]
fn closable_tabs_scroll_to_the_selection_and_close() {
    let files = Files {
        open: (1..=8).collect(),
        file: 1,
        asked: None,
    };
    let mut harness = sized(files, 240.0, 100.0);
    let tab = |harness: &Harness<Files>, n: u8| {
        let node = harness.get(Role::Tab, &format!("文件 {n}")).node;
        node.bounds().unwrap()
    };
    harness.key(Key::Tab);
    harness.key(Key::End);
    harness.frame();
    assert!(tab(&harness, 8).x1 <= 240.0, "the selection is shown");
    // Delete asks to close the selected tab, which stays selected until the app removes it;
    // then the one before takes its place.
    harness.key(Key::Delete);
    harness.frame();
    assert_eq!((harness.app.asked, harness.app.file), (Some(8), 8));
    harness.app.open.pop();
    harness.frame();
    harness.frame();
    assert_eq!(harness.app.file, 7);
    // A click on another tab's button asks for that one, and selects nothing.
    let before = tab(&harness, 6);
    harness.click_at((before.x1 as f32 - 14.0, before.y0 as f32 + 12.0));
    assert_eq!((harness.app.asked, harness.app.file), (Some(6), 7));
}

/// A selected tab stays in view when a rename or a close changes the tabs around it.
#[test]
fn tabs_keep_the_selection_in_view_when_tabs_change() {
    struct Files {
        tabs: Vec<(u8, String)>,
        selected: u8,
    }

    impl App for Files {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.tabs(&mut self.selected, &self.tabs).closable(&mut None);
        }
    }

    let files = |next: &str| Files {
        tabs: [(1, "A"), (2, "B"), (3, "C"), (4, "D"), (5, next), (6, "F")]
            .into_iter()
            .map(|(n, name)| (n, name.to_owned()))
            .collect(),
        selected: 4,
    };
    let visible = |harness: &Harness<Files>, name: &str| {
        harness.get(Role::Tab, name).node.bounds().unwrap().x1 <= 240.0
    };

    let mut harness = sized(files("E"), 240.0, 100.0);
    harness.settle();
    assert!(visible(&harness, "D"));
    harness.app.tabs[0].1 = "a considerably longer file name".into();
    harness.settle();
    assert!(visible(&harness, "D"));

    let name = "A longer file name";
    let mut harness = sized(files(name), 240.0, 100.0);
    harness.settle();
    assert!(visible(&harness, "D"));
    harness.app.tabs.remove(3);
    harness.app.selected = 5;
    harness.settle();
    assert!(visible(&harness, name));
}

#[test]
fn showing_and_hiding_a_slider_value_keeps_the_editor_in_a_later_popover_focused() {
    struct Filter(String);

    impl App for Filter {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().p(20).gap(16).children(|ui| {
                ui.slider(&mut 5, 0..=10).value_tooltip().w(200);
                let trigger = ui.button("Filter").response();
                ui.popover(&trigger).children(|ui| {
                    ui.text_input(&mut self.0).w(160);
                });
            });
        }
    }

    let mut harness = window(Filter(String::new()));
    harness.click(Role::Button, "Filter");
    harness.settle();
    let editor = harness.only(Role::TextInput).center();
    harness.click_at(editor);
    harness.type_text("a");
    // The bubble must not change the ids of the popover or the editor inside it.
    harness.move_to(harness.only(Role::Slider).center());
    harness.type_text("b");
    harness.move_to(editor);
    harness.type_text("c");
    assert_eq!(harness.app.0, "abc");
}
