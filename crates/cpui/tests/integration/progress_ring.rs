//! The progress ring: how far round it is filled, and what screen readers are told.

use std::time::Duration;

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Color, Style, Theme, Ui};
use cpui_test::Harness;

struct Upload(Option<f64>);

impl App for Upload {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            ui.progress_ring(self.0).size(64);
        });
    }
}

/// The color of the ring's line at `turn`, clockwise from the top, 1 being a whole turn.
fn line_at(harness: &Harness<Upload>, turn: f32) -> Color {
    let ring = harness.only(Role::ProgressIndicator).rect();
    let image = harness.snapshot();
    let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
    // The line is an eighth of the size wide, inside it.
    let radius = ring.w / 2.0 - ring.w / 16.0;
    let x = (ring.x + ring.w / 2.0 + radius * sin) as usize;
    let y = (ring.y + ring.h / 2.0 - radius * cos) as usize;
    Color::hex(image.pixels[y * image.width as usize + x] & 0xff_ffff)
}

#[test]
fn a_ring_fills_clockwise_from_the_top() {
    let t = Theme::light();
    let harness = window(Upload(Some(0.5)));
    let ring = harness.only(Role::ProgressIndicator);
    assert_eq!((ring.rect().w, ring.rect().h), (64.0, 64.0));
    assert_eq!(ring.node.numeric_value(), Some(0.5));
    for turn in [0.1, 0.25, 0.4] {
        assert_eq!(line_at(&harness, turn), t.accent, "{turn} of the way round");
    }
    for turn in [0.6, 0.75, 0.9] {
        assert_eq!(line_at(&harness, turn), t.muted, "{turn} of the way round");
    }
}

#[test]
fn a_ring_is_whole_when_done_and_empty_before_the_start() {
    let t = Theme::light();
    for (fraction, color) in [
        (1.0, t.accent),
        (7.0, t.accent),
        (0.0, t.muted),
        (f64::NAN, t.muted),
    ] {
        let harness = window(Upload(Some(fraction)));
        for turn in [0.0, 0.3, 0.5, 0.8] {
            assert_eq!(
                line_at(&harness, turn),
                color,
                "{fraction}, {turn} of the way round"
            );
        }
    }
}

#[test]
fn a_ring_of_unknown_length_turns_until_it_has_a_fraction() {
    let mut harness = window(Upload(None));
    assert!(
        harness.advance(Duration::from_millis(300)).repaint,
        "it keeps turning"
    );
    let value = harness.only(Role::ProgressIndicator).node.numeric_value();
    assert_eq!(value, None, "and it tells no value");

    harness.app.0 = Some(0.0);
    harness.frame();
    assert!(
        !harness.frame().repaint,
        "with a fraction, it comes to rest"
    );
}
