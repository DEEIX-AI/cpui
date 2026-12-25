//! Skeletons: a block the size it is given, which pulses only while the theme has motion. And the
//! spinner, which is drawn again only as often as it turns.

use std::time::{Duration, Instant};

use cpui::accesskit::Role;
use cpui::{App, Context, Offscreen, Style, Theme, Ui};
use cpui_test::{Harness, Setup};

use crate::common::sized;

struct Page;

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(8).w(300)).children(|ui| {
            ui.skeleton();
            ui.skeleton().w(40).h(40).rounded_full();
        });
    }
}

fn frames(motion: f32) -> (bool, usize) {
    let theme = Theme {
        motion,
        ..Theme::light()
    };
    let mut harness = Harness::with(Setup::new().size(300, 200).theme(theme).motion(true), Page);
    let out = harness.frame();
    let background = harness.snapshot().pixels[0];
    let drawn = harness.snapshot().pixels.iter().filter(|&&p| p != background).count();
    (out.repaint, drawn)
}

#[test]
fn it_pulses_only_with_motion() {
    let (repaint, drawn) = frames(0.12);
    assert!(repaint, "asks for the next frame while it pulses");
    // A line 260 wide and one line of text high, and a circle 40 across.
    assert!(drawn > 260 * 14 + 1000, "{drawn} pixels drawn");
    let (repaint, _) = frames(0.0);
    assert!(!repaint, "still without motion");
}

/// Until sized, a skeleton is as high as a line of body text.
#[test]
fn it_is_one_line_of_text_high() {
    struct Lines;
    impl App for Lines {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.container(Style::column().w(300)).children(|ui| {
                ui.skeleton();
                ui.text("Loaded");
            });
        }
    }
    let text = sized(Lines, 300.0, 200.0).get(Role::Label, "Loaded").rect();
    assert_eq!(text.y, text.h, "the text starts one of its own lines down");
}

/// Drawn again only when it asks to be woken, a spinner looks as it does drawn on every refresh.
#[test]
fn a_spinner_drawn_only_on_change_turns_the_same() {
    struct Loading;
    impl App for Loading {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.spinner();
        }
    }
    let window = || {
        let target = Offscreen::new(40.0, 40.0, 1.0).unwrap();
        (target, Context::new(Theme::light()))
    };
    let (mut every, mut woken) = (window(), window());
    let start = Instant::now();
    let (mut wake, mut drawn) = (Some(start), 0);
    for i in 0..=480_u32 {
        let now = start + Duration::from_secs(1) * i / 120;
        every.1.input.time = Some(now);
        every.1.frame(&mut every.0, &mut Loading);
        if wake.is_some_and(|at| now >= at) {
            woken.1.input.time = Some(now);
            let out = woken.1.frame(&mut woken.0, &mut Loading);
            assert!(!out.repaint, "no frame on every refresh");
            wake = out.wake;
            drawn += 1;
        }
        assert!(
            every.0.snapshot().pixels == woken.0.snapshot().pixels,
            "frame {i}"
        );
    }
    // Once at the start, then at each of the 8 spokes it turns a second.
    assert_eq!(drawn, 1 + 4 * 8);
}
