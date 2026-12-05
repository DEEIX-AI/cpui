//! Nested scroll areas pass scroll past their edges up to enclosing areas on the same layer and
//! axis, without leaking out of overlays.

use std::time::{Duration, Instant};

use cpui::{App, Context, Offscreen, Rect, Style, Theme, Ui};

#[derive(Default)]
struct Nested {
    inner_rows: usize,
    outer_rows: usize,
    inner_rect: Rect,
    inner_offset: f32,
    outer_offset: f32,
}

impl App for Nested {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let (_, outer) = ui.scroll().fill().children_with_response(|ui| {
            let (_, inner) = ui.scroll().w_fill().h(100).children_with_response(|ui| {
                for i in 0..self.inner_rows {
                    ui.container(Style::default().w_fill().h(20));
                    let _ = i;
                }
            });
            self.inner_rect = inner.rect();
            self.inner_offset = ui.scroll_offset(&inner);
            for _ in 0..self.outer_rows {
                ui.container(Style::default().w_fill().h(20));
            }
        });
        self.outer_offset = ui.scroll_offset(&outer);
    }
}

fn nested_harness(inner_rows: usize, outer_rows: usize) -> (Offscreen, Context, Nested) {
    let mut r = Offscreen::new(300.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Nested {
        inner_rows,
        outer_rows,
        ..Nested::default()
    };
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    (r, ctx, app)
}

#[test]
fn nested_scroll_passes_remainder_to_outer_at_both_edges() {
    // Inner: 10 * 20 = 200 px inside 100 px viewport -> max = 100.
    // Outer: 100 + 20 * 20 = 500 px inside 200 px viewport -> max = 300.
    let (mut r, mut ctx, mut app) = nested_harness(10, 20);
    let inside = Some((app.inner_rect.x + 20.0, app.inner_rect.y + 20.0));

    // Scroll inside inner without reaching its edge: outer stays at 0.
    (ctx.input.pointer, ctx.input.scroll) = (inside, 60.0);
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.inner_offset, 60.0);
    assert_eq!(app.outer_offset, 0.0);

    // Next 70 px finishes inner's remaining 40 px and passes 30 px to outer.
    (ctx.input.pointer, ctx.input.scroll) = (inside, 70.0);
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.inner_offset, 100.0);
    assert_eq!(app.outer_offset, 30.0);

    // Further downward scroll goes directly to outer.
    (ctx.input.pointer, ctx.input.scroll) = (inside, 50.0);
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.inner_offset, 100.0);
    assert_eq!(app.outer_offset, 80.0);

    // Scrolling back up by 130 px rewinds inner (100 -> 0) and passes 30 px back to outer (80 -> 50).
    let inside = Some((app.inner_rect.x + 20.0, app.inner_rect.y.max(0.0) + 10.0));
    (ctx.input.pointer, ctx.input.scroll) = (inside, -130.0);
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.inner_offset, 0.0);
    assert_eq!(app.outer_offset, 50.0);
}

#[test]
fn non_overflowing_inner_scroll_area_passes_scroll_straight_to_outer() {
    // Inner content is 3 * 20 = 60 px inside a 100 px viewport (no overflow).
    let (mut r, mut ctx, mut app) = nested_harness(3, 20);
    let inside = Some((app.inner_rect.x + 20.0, app.inner_rect.y + 20.0));

    (ctx.input.pointer, ctx.input.scroll) = (inside, 80.0);
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.inner_offset, 0.0);
    assert_eq!(app.outer_offset, 80.0);
}

#[test]
fn wheel_glide_chains_smoothly_across_nested_scroll_edges() {
    // Inner max = 100, outer max = 300.
    let (mut r, mut ctx, mut app) = nested_harness(10, 20);
    let start = Instant::now();
    let mut ms = 0u64;
    let mut step = |ctx: &mut Context, app: &mut Nested| {
        ms += 16;
        ctx.input.time = Some(start + Duration::from_millis(ms));
        ctx.frame(&mut r, app).repaint
    };
    let inside = Some((app.inner_rect.x + 20.0, app.inner_rect.y + 20.0));
    ctx.input.pointer = inside;

    // 4 notches = 160 px: 100 px finishes inner, 60 px glides smoothly onto outer.
    (ctx.input.scroll, ctx.input.scroll_notches) = (160.0, true);
    assert!(step(&mut ctx, &mut app));
    let mut frames = 0;
    while step(&mut ctx, &mut app) {
        frames += 1;
        assert!(frames < 120, "glide never settled");
    }
    step(&mut ctx, &mut app);
    assert!(
        (app.inner_offset - 100.0).abs() < 0.5,
        "{}",
        app.inner_offset
    );
    assert!(
        (app.outer_offset - 60.0).abs() < 1.0,
        "{}",
        app.outer_offset
    );

    // Another notch while inner is already at bottom glides outer directly.
    ctx.input.pointer = Some((app.inner_rect.x + 20.0, app.inner_rect.y.max(0.0) + 10.0));
    (ctx.input.scroll, ctx.input.scroll_notches) = (40.0, true);
    assert!(step(&mut ctx, &mut app));
    frames = 0;
    while step(&mut ctx, &mut app) {
        frames += 1;
        assert!(frames < 120, "second glide never settled");
    }
    step(&mut ctx, &mut app);
    assert!(
        (app.outer_offset - 100.0).abs() < 1.0,
        "{}",
        app.outer_offset
    );

    // Scrolling past outer's bottom stops the glide cleanly instead of spinning forever.
    (ctx.input.scroll, ctx.input.scroll_notches) = (400.0, true);
    step(&mut ctx, &mut app);
    frames = 0;
    while step(&mut ctx, &mut app) {
        frames += 1;
        assert!(frames < 120, "glide did not stop at outermost edge");
    }
    step(&mut ctx, &mut app);
    assert_eq!(app.outer_offset, 300.0);
    // Once both areas are at their bottom, another downward notch starts no glide.
    (ctx.input.scroll, ctx.input.scroll_notches) = (40.0, true);
    assert!(!step(&mut ctx, &mut app));
}

#[test]
fn touch_drag_chains_to_outer_and_flings_while_inner_fling_stops_at_edge() {
    let (mut r, mut ctx, mut app) = nested_harness(10, 40);
    let start = Instant::now();
    let mut ms = 0u64;
    let mut step = |ctx: &mut Context, app: &mut Nested| {
        ms += 16;
        ctx.input.time = Some(start + Duration::from_millis(ms));
        ctx.frame(&mut r, app).repaint
    };
    let inside = Some((app.inner_rect.x + 20.0, app.inner_rect.y + 20.0));
    ctx.input.pointer = inside;

    // 1. Flick inside inner (below its 100 px limit) and release: inner flings to 100 and stops
    //    at its own edge without flinging outer.
    ctx.input.down = true;
    for _ in 0..3 {
        (ctx.input.scroll, ctx.input.touch_scroll) = (20.0, true);
        step(&mut ctx, &mut app);
    }
    (ctx.input.released, ctx.input.down) = (true, false);
    step(&mut ctx, &mut app);
    let mut frames = 0;
    while step(&mut ctx, &mut app) {
        frames += 1;
        assert!(frames < 300, "inner fling never stopped");
    }
    step(&mut ctx, &mut app);
    assert_eq!(app.inner_offset, 100.0);
    assert_eq!(app.outer_offset, 0.0);

    // 2. Now inner is at bottom: touch dragging further down chains to outer and flings outer.
    ctx.input.down = true;
    for _ in 0..5 {
        (ctx.input.scroll, ctx.input.touch_scroll) = (16.0, true);
        step(&mut ctx, &mut app);
    }
    let released_outer = app.outer_offset;
    assert!(released_outer > 0.0, "drag chained to outer");
    (ctx.input.released, ctx.input.down) = (true, false);
    assert!(step(&mut ctx, &mut app), "outer flings after chained drag");
    frames = 0;
    while step(&mut ctx, &mut app) {
        frames += 1;
        assert!(frames < 300, "outer fling never stopped");
    }
    step(&mut ctx, &mut app);
    assert!(
        app.outer_offset > released_outer + 50.0,
        "outer flung from {released_outer} to {}",
        app.outer_offset
    );
}

#[test]
fn horizontal_nested_scroll_chains_for_wheel_and_touch() {
    #[derive(Default)]
    struct Horizontal {
        inner_rect: Rect,
        inner_offset: f32,
        outer_offset: f32,
    }
    impl App for Horizontal {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let (_, outer) = ui.scroll().style(Style::row().fill()).children_with_response(|ui| {
                let (_, inner) =
                    ui.scroll().style(Style::row().w(120).h_fill()).children_with_response(|ui| {
                        for _ in 0..5 {
                            ui.container(Style::default().w(40).h(40));
                        }
                    });
                self.inner_rect = inner.rect();
                self.inner_offset = ui.scroll_offset(&inner);
                for _ in 0..10 {
                    ui.container(Style::default().w(60).h(40));
                }
            });
            self.outer_offset = ui.scroll_offset(&outer);
        }
    }

    let mut r = Offscreen::new(300.0, 120.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Horizontal::default();
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let inside = Some((app.inner_rect.x + 20.0, app.inner_rect.y + 20.0));

    // Inner max = 200 - 120 = 80. Scrolling 110 px finishes inner and chains 30 px to outer.
    (ctx.input.pointer, ctx.input.scroll_x) = (inside, 110.0);
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.inner_offset, 80.0);
    assert_eq!(app.outer_offset, 30.0);

    // Continued horizontal touch drag stays locked on the horizontal axis even after chaining.
    let start = Instant::now();
    ctx.input.down = true;
    for step in 1..=3u64 {
        ctx.input.time = Some(start + Duration::from_millis(step * 16));
        (
            ctx.input.pointer,
            ctx.input.scroll_x,
            ctx.input.scroll,
            ctx.input.touch_scroll,
        ) = (inside, 20.0, 5.0, true);
        ctx.frame(&mut r, &mut app);
    }
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.inner_offset, 80.0);
    assert_eq!(app.outer_offset, 90.0);
}

#[test]
fn scroll_inside_overlay_does_not_chain_to_background_page() {
    #[derive(Default)]
    struct WithPopover {
        open: bool,
        popup_rect: Rect,
        popup_offset: f32,
        page_offset: f32,
    }
    impl App for WithPopover {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let (_, page) = ui.scroll().fill().children_with_response(|ui| {
                let trigger = ui.button("Open").response();
                if self.open {
                    ui.overlay(cpui::Place::Below(trigger.rect()))
                        .style(Style::column().w(160))
                        .children(|ui| {
                            let (_, pop) =
                                ui.scroll().w_fill().h(60).children_with_response(|ui| {
                                    for i in 0..6 {
                                        let (_, row) = ui
                                            .container(Style::default().w_fill().h(20))
                                            .children_with_response(|_| {});
                                        if i == 0 {
                                            self.popup_rect = row.rect();
                                        }
                                    }
                                });
                            self.popup_offset = ui.scroll_offset(&pop);
                        });
                }
                for _ in 0..30 {
                    ui.container(Style::default().w_fill().h(20));
                }
            });
            self.page_offset = ui.scroll_offset(&page);
        }
    }

    let mut r = Offscreen::new(300.0, 240.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = WithPopover {
        open: true,
        ..WithPopover::default()
    };
    // Frame 1 lays out trigger; frame 2 places overlay below trigger; frame 3 reports popup_rect.
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);

    assert!(
        app.popup_rect.w > 0.0 && app.popup_rect.y > 0.0,
        "{:?}",
        app.popup_rect
    );
    let in_popup = Some((app.popup_rect.x + 20.0, app.popup_rect.y + 10.0));
    // Scroll far past the popup's 60 px max: popup reaches bottom, page behind stays at 0.
    (ctx.input.pointer, ctx.input.scroll) = (in_popup, 200.0);
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.popup_offset, 60.0);
    assert_eq!(app.page_offset, 0.0);
}

#[test]
fn vertical_inner_inside_horizontal_middle_chains_to_vertical_outer() {
    #[derive(Default)]
    struct CrossAxis {
        inner_rect: Rect,
        inner_offset: f32,
        middle_offset: f32,
        outer_offset: f32,
    }
    impl App for CrossAxis {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let (_, outer) = ui.scroll().fill().children_with_response(|ui| {
                let (_, middle) =
                    ui.scroll().style(Style::row().w_fill().h(100)).children_with_response(|ui| {
                        let (_, inner) = ui.scroll().w(140).h(100).children_with_response(|ui| {
                            for _ in 0..8 {
                                ui.container(Style::default().w_fill().h(20));
                            }
                        });
                        self.inner_rect = inner.rect();
                        self.inner_offset = ui.scroll_offset(&inner);
                        ui.container(Style::default().w(400).h(100));
                    });
                self.middle_offset = ui.scroll_offset(&middle);
                for _ in 0..20 {
                    ui.container(Style::default().w_fill().h(20));
                }
            });
            self.outer_offset = ui.scroll_offset(&outer);
        }
    }

    let mut r = Offscreen::new(300.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = CrossAxis::default();
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);

    // Inner max = 60. Vertical scroll of 100 px finishes inner and chains 40 px to outer,
    // skipping the horizontal middle scroller.
    let inside = Some((app.inner_rect.x + 20.0, app.inner_rect.y + 20.0));
    (ctx.input.pointer, ctx.input.scroll) = (inside, 100.0);
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.inner_offset, 60.0);
    assert_eq!(app.middle_offset, 0.0);
    assert_eq!(app.outer_offset, 40.0);
}
