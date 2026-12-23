//! Marks on the track of a slider.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Color, Key, Style, Theme, Ui};
use cpui_test::Harness;

/// A slider from 0 to 10 with these marks; with a second value, a range slider.
struct Volume {
    low: u32,
    high: Option<u32>,
    marks: Vec<u32>,
}

impl App for Volume {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).w(256)).children(|ui| match &mut self.high {
            Some(high) => {
                ui.range_slider(&mut self.low, high, 0..=10).marks(&self.marks);
            }
            None => _ = ui.slider(&mut self.low, 0..=10).marks(&self.marks).response(),
        });
    }
}

/// The color just above the track at `value`, where only a mark reaches.
fn above_track(harness: &Harness<Volume>, value: u32) -> Color {
    let track = harness.all(Role::Slider)[0].rect();
    // The thumb, 16 wide, stays inside the track.
    let x = track.x + 8.0 + (track.w - 16.0) * value as f32 / 10.0;
    let image = harness.snapshot();
    let at = (track.y + track.h / 2.0 - 4.5) as usize * image.width as usize + x as usize;
    Color::hex(image.pixels[at] & 0xff_ffff)
}

#[test]
fn marks_stand_at_their_values_in_the_color_of_their_part_of_the_track() {
    let t = Theme::light();
    let harness = window(Volume {
        low: 5,
        high: None,
        marks: vec![2, 8],
    });
    assert_eq!(above_track(&harness, 2), t.accent, "below the value");
    assert_eq!(above_track(&harness, 8), t.border_strong, "above the value");
    assert_eq!(above_track(&harness, 6), t.background, "no mark");

    let harness = window(Volume {
        low: 3,
        high: Some(7),
        marks: vec![1, 5, 9],
    });
    assert_eq!(above_track(&harness, 1), t.border_strong);
    assert_eq!(above_track(&harness, 5), t.accent, "between the values");
    assert_eq!(above_track(&harness, 9), t.border_strong);
}

#[test]
fn marks_outside_the_range_are_not_drawn_and_none_holds_the_value() {
    let mut harness = window(Volume {
        low: 0,
        high: None,
        marks: vec![4, 60],
    });
    assert_eq!(above_track(&harness, 10), Theme::light().background);
    harness.key(Key::Tab);
    harness.key(Key::Right);
    assert_eq!(harness.app.low, 1, "it steps by one, not to the next mark");
}
