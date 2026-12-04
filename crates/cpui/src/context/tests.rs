//! Tests of transitions, and of the window, drag and scroll patches.

use super::Transition;
use crate::app::App;
use crate::context::Context;
use crate::layout::Place;
use crate::offscreen::Offscreen;
use crate::theme::Theme;
use crate::ui::Ui;
use crate::window::WindowEdge;

/// Values shown at each step of `dt` seconds towards `target`, `motion` 0.2 seconds.
fn run(t: &mut Transition, target: f32, steps: usize) -> Vec<f32> {
    (0..steps).map(|_| t.step(target, 0.02, 0.2)).collect()
}

/// How far each step moved.
fn moves(values: &[f32], start: f32) -> Vec<f32> {
    let mut last = start;
    values
        .iter()
        .map(|&v| std::mem::replace(&mut last, v) - v)
        .map(f32::abs)
        .collect()
}

#[test]
fn both_directions_start_fast_and_settle() {
    for (from, to) in [(0.0, 1.0), (1.0, 0.0)] {
        let mut t = Transition::at(from);
        let shown = run(&mut t, to, 10);
        let steps = moves(&shown, from);
        assert!(
            steps.windows(2).all(|w| w[0] >= w[1]),
            "{from} to {to}: {steps:?}"
        );
        assert_eq!(*shown.last().unwrap(), to);
    }
}

#[test]
fn a_reversal_carries_on_from_where_the_value_is() {
    let mut t = Transition::at(0.0);
    let halfway = *run(&mut t, 1.0, 3).last().unwrap();
    let back = run(&mut t, 0.0, 1)[0];
    // No jump: the first step back starts from what was shown.
    assert!(
        back < halfway && halfway - back < 0.2,
        "{halfway} then {back}"
    );
    // A shorter way back takes less time.
    let rest = run(&mut t, 0.0, 10);
    assert_eq!(
        rest.iter().position(|&v| v == 0.0).map(|i| i < 9),
        Some(true),
        "{rest:?}"
    );
}

#[test]
fn without_motion_the_target_is_shown_at_once() {
    let mut t = Transition::at(0.0);
    assert_eq!(t.step(1.0, 0.016, 0.0), 1.0);
    assert_eq!(t.step(0.0, 0.016, 0.0), 0.0);
}

/// Window control asks reach `FrameOutput`; the defaults stay off.
#[test]
fn window_control_requests_are_reported_in_the_frame_output() {
    struct Controls {
        ask: bool,
    }

    impl App for Controls {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            assert!(!ui.is_maximized());
            assert!(!ui.is_minimized());
            // No window layer here: focus starts off and only the window layer turns it on.
            assert!(!ui.window_focused());
            if self.ask {
                ui.minimize_window();
                ui.maximize_window();
                ui.drag_resize_window(WindowEdge::East);
                ui.focus_window();
            }
        }
    }

    let mut target = Offscreen::new(200.0, 100.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());

    let mut quiet = Controls { ask: false };
    let output = ctx.frame(&mut target, &mut quiet);
    assert!(!output.minimize);
    assert_eq!(output.maximize, None);
    assert_eq!(output.resize, None);
    assert!(!output.focus_window);

    let mut loud = Controls { ask: true };
    let output = ctx.frame(&mut target, &mut loud);
    assert!(output.minimize);
    assert_eq!(output.maximize, Some(true));
    assert_eq!(output.resize, Some(WindowEdge::East));
    assert!(output.focus_window);
}

/// A press on a widget that moves reports its start and per-frame delta, and
/// stops on release.
#[test]
fn a_drag_reports_its_start_and_each_frame_delta() {
    type Seen = (bool, Option<(f32, f32)>, (f32, f32));

    #[derive(Default)]
    struct Page {
        seen: Vec<Seen>,
    }

    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let photo = ui.canvas(100, 100).paint(|_| {});
            let seen = (photo.dragging(), photo.drag_start(), photo.drag_delta());
            self.seen.push(seen);
        }
    }

    let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Page::default();
    let mut frame = |ctx: &mut Context, app: &mut Page| ctx.frame(&mut target, app);

    // Lay out, then press, then move twice, then release.
    ctx.input.pointer = Some((10.0, 10.0));
    frame(&mut ctx, &mut app);
    ctx.input.pressed = true;
    ctx.input.down = true;
    frame(&mut ctx, &mut app);
    assert_eq!(app.seen.last(), Some(&(false, None, (0.0, 0.0))));
    ctx.input.pointer = Some((14.0, 20.0));
    frame(&mut ctx, &mut app);
    assert_eq!(
        app.seen.last(),
        Some(&(true, Some((10.0, 10.0)), (4.0, 10.0)))
    );
    ctx.input.pointer = Some((18.0, 26.0));
    frame(&mut ctx, &mut app);
    assert_eq!(
        app.seen.last(),
        Some(&(true, Some((10.0, 10.0)), (4.0, 6.0)))
    );
    ctx.input.released = true;
    ctx.input.down = false;
    frame(&mut ctx, &mut app);
    assert_eq!(app.seen.last(), Some(&(false, None, (0.0, 0.0))));
}

/// A container with `on_scroll` takes the wheel over its area and the scroll
/// area below does not move; without it the page scrolls again.
#[test]
fn a_scroll_sink_takes_the_wheel_and_the_page_stays() {
    #[derive(Default)]
    struct Page {
        sink: bool,
        taken: Vec<(f32, f32)>,
    }

    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.scroll().w(200).h(100).children(|ui| {
                for row in 0..20 {
                    ui.text(format_args!("row {row}"));
                }
            });
            if self.sink {
                let taken = &mut self.taken;
                ui.overlay(Place::Fill).on_scroll(|delta| taken.push(delta)).children(|ui| {
                    ui.text("overlay");
                });
            }
        }
    }

    let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Page {
        sink: true,
        ..Page::default()
    };
    let scrolled =
        |ctx: &Context| (ctx.scroll.values()).map(|state| state.offset.abs()).sum::<f32>();

    // The overlay's sink is registered by the first frame.
    ctx.input.pointer = Some((50.0, 50.0));
    ctx.frame(&mut target, &mut app);
    ctx.input.scroll = 30.0;
    ctx.frame(&mut target, &mut app);
    assert_eq!(app.taken, vec![(0.0, 30.0)]);
    assert_eq!(scrolled(&ctx), 0.0, "the page behind the overlay scrolled");

    // Without the overlay, the wheel reaches the page's scroll area.
    app.sink = false;
    ctx.frame(&mut target, &mut app);
    ctx.input.scroll = 30.0;
    ctx.frame(&mut target, &mut app);
    assert_eq!(scrolled(&ctx), 30.0);
}

/// `Ui::scroll_to` sets an area's offset after layout, clamped to the
/// content, and `Ui::scroll_offset` and `Ui::scroll_metrics` read the applied offset back.
#[test]
fn scroll_to_sets_the_offset_and_the_metrics_report_it() {
    use crate::id::Id;

    #[derive(Default)]
    struct Page {
        id: Option<Id>,
        seen: Vec<Option<f32>>,
        target: Option<f32>,
    }

    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let (_, scroll) = ui.scroll().w(200).h(100).children_with_response(|ui| {
                for row in 0..20 {
                    ui.text(format_args!("row {row}"));
                }
            });
            self.id = Some(scroll.id());
            self.seen.push(ui.scroll_offset(scroll.id()));
            if let Some(target) = self.target.take() {
                ui.scroll_to(scroll.id(), target);
            }
        }
    }

    let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Page::default();
    ctx.frame(&mut target, &mut app);
    let max = app
        .id
        .and_then(|id| ctx.scroll.get(&id))
        .map(|state| (state.extent - state.viewport).max(0.0))
        .expect("the list is laid out");
    assert!(max > 100.0, "the list overflows: {max}");
    assert_eq!(app.seen.last().copied().flatten(), Some(0.0));

    // Requested after the area declared itself: the next layout applies it.
    app.target = Some(40.0);
    ctx.frame(&mut target, &mut app);
    assert_eq!(app.seen.last().copied().flatten(), Some(40.0));
    let metrics = ctx.scroll.get(&app.id.unwrap()).unwrap();
    assert_eq!(metrics.offset, 40.0);

    // Past the end, the content clamps it.
    app.target = Some(1_000_000.0);
    ctx.frame(&mut target, &mut app);
    let metrics = ctx.scroll.get(&app.id.unwrap()).unwrap();
    assert_eq!(metrics.offset, (metrics.extent - metrics.viewport).max(0.0));
}

/// A scroll area declared inside a sink is inner, so the wheel goes to it and
/// not to the sink's handler nor to the page below.
#[test]
fn a_scroll_area_inside_a_sink_keeps_scrolling() {
    #[derive(Default)]
    struct Page {
        taken: Vec<(f32, f32)>,
    }

    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.scroll().w(200).h(100).children(|ui| {
                for row in 0..20 {
                    ui.text(format_args!("page {row}"));
                }
            });
            let taken = &mut self.taken;
            ui.overlay(Place::Fill).on_scroll(|delta| taken.push(delta)).children(|ui| {
                ui.scroll().w(100).h(50).children(|ui| {
                    for row in 0..20 {
                        ui.text(format_args!("inner {row}"));
                    }
                });
            });
        }
    }

    let mut target = Offscreen::new(400.0, 300.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Page::default();

    ctx.input.pointer = Some((50.0, 25.0));
    ctx.frame(&mut target, &mut app);
    ctx.input.scroll = 30.0;
    ctx.frame(&mut target, &mut app);
    let scrolled: f32 = (ctx.scroll.values()).map(|state| state.offset.abs()).sum();
    assert_eq!(
        app.taken,
        Vec::new(),
        "the sink took the inner list's wheel"
    );
    assert_eq!(scrolled, 30.0, "exactly the inner list scrolled");
}

#[test]
fn a_hairline_separator_stays_out_of_the_base_layer() {
    struct Page;

    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let line = ui.theme().border;
            ui.column().w(100.0).children(|ui| {
                ui.row().w_fill().h(20.0).bg(line);
                ui.row().w_fill().h(1.0).bg(line);
                ui.row().w_fill().h(20.0).bg(line);
            });
        }
    }

    let mut target = Offscreen::new(100.0, 100.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    ctx.frame(&mut target, &mut Page);
    assert!(
        ctx.base.iter().all(|(rect, _)| rect.h > 1.0),
        "a hairline reached the base layer: {:?}",
        ctx.base
    );
}
