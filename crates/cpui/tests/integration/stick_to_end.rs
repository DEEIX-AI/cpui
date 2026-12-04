//! Scroll areas and lists that keep to their end while there, and scrolling to the end.

use crate::common::Driver;
use cpui::{App, Ui};

/// A log of `lines` lines in a 200 × 100 scroll area at the top left, sticky or not, or a list of
/// as many rows.
#[derive(Default)]
struct Log {
    lines: usize,
    sticky: bool,
    list: bool,
    horizontal: bool,
    jump: bool,
    at_end: bool,
}

impl App for Log {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let area = if self.list {
            let list = ui.list(self.lines).row_height(20).w(200).h(100);
            let list = if self.sticky {
                list.stick_to_end()
            } else {
                list
            };
            list.show(|ui, row| {
                ui.text(format_args!("Line {row}"));
            })
        } else {
            let (_, area) = (ui.scroll().w(200).h(100))
                .when(self.horizontal, |area| area.flex_row().gap(8))
                .when(self.sticky, |area| area.stick_to_end())
                .children_with_response(|ui| {
                    for line in 0..self.lines {
                        ui.text(format_args!("Line {line}"));
                    }
                });
            area
        };
        if std::mem::take(&mut self.jump) {
            ui.scroll_to_end(&area);
        }
        self.at_end = ui.is_scrolled_to_end(&area);
    }
}

fn log(lines: usize, sticky: bool) -> Driver<Log> {
    let mut d = Driver::new(Log {
        lines,
        sticky,
        ..Log::default()
    });
    d.frame();
    d
}

/// Where line `line` is, if it is built.
fn line(d: &Driver<Log>, line: usize) -> Option<cpui::accesskit::Rect> {
    let text = format!("Line {line}");
    let nodes = d.nodes().into_iter();
    nodes
        .filter(|(_, n)| n.value() == Some(text.as_str()))
        .find_map(|(_, n)| n.bounds())
}

/// Whether line `line` is wholly inside the area.
fn in_view(d: &Driver<Log>, number: usize) -> bool {
    line(d, number).is_some_and(|r| r.x0 >= 0.0 && r.x1 <= 200.5 && r.y0 >= 0.0 && r.y1 <= 100.5)
}

/// Scrolls with the wheel over the area.
fn wheel(d: &mut Driver<Log>, dy: f32) {
    d.ctx.input.pointer = Some((10.0, 10.0));
    d.ctx.input.scroll = dy;
    d.frame();
    d.frame();
}

#[test]
fn a_sticky_area_starts_at_its_end_and_follows_new_lines_in_the_same_frame() {
    let mut d = log(20, true);
    assert!(in_view(&d, 19) && !in_view(&d, 0));
    assert!(d.app.at_end);
    for lines in [21, 30, 31] {
        d.app.lines = lines;
        d.frame();
        assert!(in_view(&d, lines - 1), "line {} of {lines}", lines - 1);
    }
}

#[test]
fn scrolling_away_stops_following_and_scrolling_back_follows_again() {
    let mut d = log(20, true);
    wheel(&mut d, -60.0);
    assert!(!d.app.at_end);
    let before = line(&d, 10);
    d.app.lines = 25;
    d.frame();
    assert_eq!(line(&d, 10), before, "what the user reads stays in place");
    assert!(!in_view(&d, 24));
    wheel(&mut d, 1000.0);
    assert!(d.app.at_end && in_view(&d, 24));
    d.app.lines = 26;
    d.frame();
    assert!(in_view(&d, 25), "follows again");
}

#[test]
fn an_area_that_does_not_stick_keeps_its_place() {
    let mut d = log(20, false);
    assert!(in_view(&d, 0) && !d.app.at_end);
    d.app.lines = 25;
    d.frame();
    assert!(in_view(&d, 0));
}

#[test]
fn scroll_to_end_reaches_lines_added_in_the_same_frame() {
    let mut d = log(20, false);
    d.app.lines = 40;
    d.app.jump = true;
    d.frame();
    assert!(in_view(&d, 39));
    // A sticky area brought back to its end follows again.
    let mut d = log(20, true);
    wheel(&mut d, -60.0);
    d.app.jump = true;
    d.frame();
    d.app.lines = 21;
    d.frame();
    assert!(in_view(&d, 20));
}

#[test]
fn content_that_fits_is_at_its_end() {
    let d = log(3, false);
    assert!(d.app.at_end && in_view(&d, 0) && in_view(&d, 2));
}

#[test]
fn a_sticky_list_builds_and_shows_its_last_rows() {
    let mut d = Driver::new(Log {
        lines: 10_000,
        sticky: true,
        list: true,
        ..Log::default()
    });
    d.frame();
    assert!(in_view(&d, 9_999) && d.app.at_end);
    d.app.lines = 10_050;
    d.frame();
    assert!(
        in_view(&d, 10_049),
        "rows added at the end are built and shown"
    );
    wheel(&mut d, -100.0);
    assert!(!d.app.at_end);
    d.app.lines = 10_060;
    d.frame();
    assert!(!in_view(&d, 10_059));
    d.app.jump = true;
    d.frame();
    assert!(in_view(&d, 10_059) && d.app.at_end);
}

#[test]
fn a_horizontal_area_sticks_to_its_right_end() {
    let mut d = Driver::new(Log {
        lines: 12,
        sticky: true,
        horizontal: true,
        ..Log::default()
    });
    d.frame();
    assert!(in_view(&d, 11) && !in_view(&d, 0));
    d.app.lines = 13;
    d.frame();
    assert!(in_view(&d, 12));
}

#[test]
fn slow_scrolling_away_escapes_a_sticky_area_and_scrolling_back_reattaches() {
    let mut d = log(20, true);
    let initial = line(&d, 19).unwrap().y0;
    // Sub-pixel upward steps interleaved with idle frames (as on a 120 Hz trackpad).
    for _ in 0..80 {
        d.ctx.input.pointer = Some((10.0, 10.0));
        d.ctx.input.scroll = -0.5;
        d.frame();
        d.frame();
    }
    assert!(!d.app.at_end);
    let moved = line(&d, 19).map(|r| r.y0);
    assert!(
        moved.is_none_or(|y| y > initial + 30.0),
        "expected line 19 to scroll down out of view, got {moved:?} (initial {initial})"
    );
    let pinned = line(&d, 12);
    d.app.lines = 25;
    d.frame();
    assert_eq!(
        line(&d, 12),
        pinned,
        "new lines do not pull back to the end"
    );
    assert!(!in_view(&d, 24));
    // Scroll slowly back to the end and verify sticky following resumes.
    wheel(&mut d, 1000.0);
    assert!(d.app.at_end && in_view(&d, 24));
    d.app.lines = 26;
    d.frame();
    assert!(in_view(&d, 25));
}

#[test]
fn slow_scrolling_away_detaches_even_while_lines_are_appended() {
    let mut d = log(20, true);
    d.ctx.input.pointer = Some((10.0, 10.0));
    d.ctx.input.scroll = -0.5;
    d.app.lines = 21;
    d.frame();
    assert!(!d.app.at_end);
    let stayed = line(&d, 18);
    d.app.lines = 25;
    d.frame();
    assert_eq!(line(&d, 18), stayed);
    assert!(!in_view(&d, 24));
}

#[test]
fn slow_scrolling_away_escapes_sticky_lists_and_horizontal_areas() {
    let mut list = Driver::new(Log {
        lines: 200,
        sticky: true,
        list: true,
        ..Log::default()
    });
    list.frame();
    assert!(list.app.at_end && in_view(&list, 199));
    for _ in 0..100 {
        list.ctx.input.pointer = Some((10.0, 10.0));
        list.ctx.input.scroll = -0.5;
        list.frame();
    }
    assert!(!list.app.at_end && !in_view(&list, 199));

    let mut horiz = Driver::new(Log {
        lines: 12,
        sticky: true,
        horizontal: true,
        ..Log::default()
    });
    horiz.frame();
    assert!(horiz.app.at_end && in_view(&horiz, 11));
    for _ in 0..100 {
        horiz.ctx.input.pointer = Some((10.0, 10.0));
        horiz.ctx.input.scroll_x = -0.5;
        horiz.frame();
    }
    assert!(!horiz.app.at_end && !in_view(&horiz, 11));
}

#[test]
fn scrolling_up_when_content_fits_still_follows_future_growth() {
    let mut d = log(3, true);
    assert!(d.app.at_end);
    d.ctx.input.pointer = Some((10.0, 10.0));
    d.ctx.input.scroll = -0.5;
    d.frame();
    assert!(d.app.at_end);
    d.app.lines = 20;
    d.frame();
    assert!(d.app.at_end && in_view(&d, 19));
}
