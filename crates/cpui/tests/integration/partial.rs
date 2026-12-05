//! Partial redraws over rotating buffers match full redraws pixel for pixel.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::common::rect_center;
use cpui::{
    App, Bitmap, Color, Context, Edges, Frame, FrameOutput, IconName, Offscreen, Rect, Sizing,
    Style, Theme, Ui,
};

#[test]
fn rebuilding_a_bitmap_from_reused_pixels_repaints_it() {
    struct Picture {
        pixels: Arc<[u8]>,
        red: u8,
    }

    impl App for Picture {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            // The previous frame's Bitmap has been dropped by the time this runs.
            Arc::get_mut(&mut self.pixels).unwrap()[0] = self.red;
            let bitmap = Bitmap::from_rgba(1, 1, self.pixels.clone()).unwrap();
            ui.image(&bitmap).size(16, 16);
        }
    }

    let mut target = Offscreen::new(64.0, 64.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Picture {
        pixels: Arc::from([0, 0, 255, 255]),
        red: 0,
    };
    let pixel = |target: &Offscreen| target.snapshot().pixels[8 * 64 + 8] & 0x00ff_ffff;
    ctx.frame(&mut target, &mut app);
    assert_eq!(pixel(&target), 0x0000ff);
    app.red = 255;
    ctx.frame(&mut target, &mut app);
    assert_eq!(pixel(&target), 0xff00ff);
}

#[derive(Default)]
struct Scene {
    count: u32,
    agree: bool,
    name: String,
    level: u64,
    button: Rect,
    input: Rect,
    check: Rect,
}

impl App for Scene {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let muted = ui.theme().muted_foreground;
        ui.container(Style::column().p(16.0).gap(10.0).w_fill()).children(|ui| {
            ui.heading("局部重画");
            ui.text(format_args!("点了 {} 次，等级 {}", self.count, self.level))
                .text_color(muted);
            ui.row().gap(8).children(|ui| {
                let r = ui.button(format_args!("点击 {}", self.count)).response();
                self.button = r.rect();
                if r.clicked() {
                    self.count += 1;
                    self.level += 1;
                }
                self.check = ui.checkbox(&mut self.agree, "同意").response().rect();
            });
            self.input = ui.text_input(&mut self.name).placeholder("输入文字").response().rect();
            ui.custom_area(1, Sizing::Fixed(120.0), Sizing::Fixed(40.0))
                .opaque()
                .revision(self.level);
        });
        ui.list(500).row_height(22.0).style(Style::column().fill()).show(|ui, i| {
            let bg = if i % 2 == 0 {
                Color::hex(0xf0f3f6)
            } else {
                Color::hex(0xffffff)
            };
            ui.container(Style::row().fill().bg(bg)).children(|ui| {
                ui.text(format_args!("第 {i} 行"));
            });
        });
    }

    fn paint(&mut self, _key: u32, frame: &mut Frame<'_>, rect: Rect) {
        frame.rect(rect, Color::hex(0x202830));
        let w = rect.w * (self.level % 10 + 1) as f32 / 10.0;
        frame.rounded(
            Rect::new(rect.x + 4.0, rect.y + 8.0, w - 8.0, rect.h - 16.0),
            4.0,
            Color::hex(0x3574f0),
        );
    }
}

/// `partial` redraws parts of three rotating buffers; `full` redraws every frame.
struct Pair {
    partial: (Offscreen, Context, Scene),
    full: (Offscreen, Context, Scene),
    frame: usize,
    /// Shared 16.7 ms clock, so motion matches.
    start: std::time::Instant,
    /// Whether the targets keep alpha, which the frame compared must show.
    transparent: bool,
}

impl Pair {
    fn new(target: fn() -> Offscreen, transparent: bool) -> Pair {
        Pair {
            partial: (
                target().with_buffers(3),
                Context::new(Theme::light()),
                Scene::default(),
            ),
            full: (target(), Context::new(Theme::light()), Scene::default()),
            frame: 0,
            start: std::time::Instant::now(),
            transparent,
        }
    }

    /// Feeds both sides `input`, compares a frame and returns the partial side's output.
    fn step(&mut self, input: impl Fn(&mut Context)) -> FrameOutput {
        self.frame += 1;
        let time = Some(self.start + std::time::Duration::from_micros(16_667 * self.frame as u64));
        let (r, ctx, app) = &mut self.partial;
        ctx.input.time = time;
        input(ctx);
        let out = ctx.frame(r, app);
        let (fr, fctx, fapp) = &mut self.full;
        fctx.input.time = time;
        input(fctx);
        fr.invalidate();
        fctx.frame(fr, fapp);

        let (a, b) = (r.snapshot(), fr.snapshot());
        if self.transparent && self.frame == 1 {
            // Otherwise both sides could be opaque and still match: the run would prove nothing
            // about the path that keeps alpha.
            assert!(
                a.pixels.iter().any(|pixel| pixel >> 24 == 0),
                "a target that keeps alpha leaves pixels clear"
            );
            assert!(
                b.pixels.iter().any(|pixel| pixel >> 24 == 0),
                "a target that keeps alpha leaves pixels clear"
            );
        }
        let diff: Vec<usize> =
            (0..a.pixels.len()).filter(|&i| a.pixels[i] != b.pixels[i]).collect();
        if let (Some(&first), Some(&last)) = (diff.first(), diff.last()) {
            let w = a.width as usize;
            panic!(
                "frame {} has {} differing pixels, from ({}, {}) to ({}, {})",
                self.frame,
                diff.len(),
                first % w,
                first / w,
                last % w,
                last / w
            );
        }
        out
    }

    fn scene(&self) -> &Scene {
        &self.partial.2
    }
}

#[test]
fn partial_frames_match_full_frames() {
    exercise(&mut Pair::new(
        || Offscreen::new(480.0, 360.0, 2.0).unwrap(),
        false,
    ));
}

/// A frame that keeps alpha redraws only what changed too, and its alpha stays recovered.
#[test]
fn transparent_partial_frames_match_full_frames() {
    exercise(&mut Pair::new(
        || Offscreen::new_transparent(480.0, 360.0, 2.0).unwrap(),
        true,
    ));
}

fn exercise(p: &mut Pair) {
    let window = 480.0 * 360.0;
    for _ in 0..3 {
        p.step(|_| {});
    }

    let idle = p.step(|_| {});
    assert_eq!(idle.damaged, 0.0);

    let at = rect_center(p.scene().button);
    let hover = p.step(|c| c.input.pointer = Some(at));
    assert!(
        hover.damaged > 0.0 && hover.damaged < window * 0.05,
        "hover repainted {}",
        hover.damaged
    );

    p.step(|c| c.input.pressed = true);
    p.step(|c| c.input.released = true);
    assert_eq!(p.scene().count, 1);
    for _ in 0..3 {
        p.step(|_| {});
    }

    let at = rect_center(p.scene().check);
    p.step(|c| (c.input.pointer, c.input.pressed) = (Some(at), true));
    p.step(|c| c.input.released = true);
    assert!(p.scene().agree);
    let at = rect_center(p.scene().input);
    p.step(|c| (c.input.pointer, c.input.pressed) = (Some(at), true));
    p.step(|c| c.input.released = true);
    p.step(|c| c.input.text.push_str("你好 CPUI"));
    p.step(|c| c.input.preedit = "shi'jie".into());
    p.step(|c| c.input.preedit.clear());
    p.step(|c| c.input.keys.push(cpui::Key::Backspace));
    assert_eq!(p.scene().name, "你好 CPU");

    // Scroll far, then wait for every buffer to catch up.
    let at = (240.0, 330.0);
    for dy in [37.0, 210.0, -15.0, 1000.0, 3.0] {
        p.step(|c| (c.input.pointer, c.input.scroll) = (Some(at), dy));
    }
    for _ in 0..4 {
        p.step(|_| {});
    }

    p.step(|c| c.input.pointer = Some((470.0, 5.0)));
    p.step(|c| c.set_theme(Theme::dark()));
    p.step(|_| {});
    p.step(|c| c.set_theme(Theme::light()));
    for _ in 0..4 {
        p.step(|_| {});
    }
}

/// Wrapped text squeezed shorter than its lines leaves no stale lines behind.
#[test]
fn text_overflowing_its_squeezed_box_is_fully_redrawn() {
    struct Squeezed {
        text: &'static str,
    }
    impl App for Squeezed {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.container(Style::column().p(10)).children(|ui| {
                ui.container(Style::row().w(120).h(20).items_stretch()).children(|ui| {
                    ui.text(self.text);
                });
            });
        }
    }
    let first = "aaaa bbbb cccc dddd eeee ffff gggg";
    let second = "zzzz yyyy xxxx wwww vvvv uuuu tttt";
    let theme = Theme {
        motion: 0.0,
        ..Theme::light()
    };
    let mut partial = Offscreen::new(200.0, 120.0, 1.0).unwrap();
    let mut ctx = Context::new(theme);
    let mut app = Squeezed { text: first };
    ctx.frame(&mut partial, &mut app);
    ctx.frame(&mut partial, &mut app);
    app.text = second;
    ctx.frame(&mut partial, &mut app);

    let mut full = Offscreen::new(200.0, 120.0, 1.0).unwrap();
    let mut fresh = Context::new(theme);
    fresh.frame(&mut full, &mut Squeezed { text: second });
    let (a, b) = (partial.snapshot(), full.snapshot());
    let differ = a.pixels.iter().zip(&b.pixels).filter(|(x, y)| x != y).count();
    assert_eq!(differ, 0, "partial repaint left {differ} stale pixels");
}

/// Glyphs taller than their lines leave nothing behind when the text changes.
#[test]
fn text_taller_than_its_lines_is_fully_redrawn() {
    struct Tight(Color);
    impl App for Tight {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().p(20).children(|ui| {
                ui.text("Ågjpqy").text_size(28).line_height(8).text_color(self.0);
            });
        }
    }
    let mut twins = Twins::new(|| Tight(Color::hex(0x111111)), (480.0, 360.0), 1.0, 1);
    twins.step(|_| {});
    twins.each(|_, app| app.0 = Color::hex(0x2563eb));
    twins.step(|_| {});
}

/// Two copies of an application given the same input: one drawn with partial redraws into
/// rotating buffers, the other redrawn whole every frame.
struct Twins<A> {
    partial: (Offscreen, Context, A),
    full: (Offscreen, Context, A),
    start: Instant,
    ms: u64,
}

impl<A: App> Twins<A> {
    fn new(app: impl Fn() -> A, (w, h): (f32, f32), scale: f32, buffers: usize) -> Self {
        let offscreen = || Offscreen::new(w, h, scale).unwrap();
        let context = || Context::new(Theme::light());
        Twins {
            partial: (offscreen().with_buffers(buffers), context(), app()),
            full: (offscreen(), context(), app()),
            start: Instant::now(),
            ms: 0,
        }
    }

    fn each(&mut self, f: impl Fn(&mut Context, &mut A)) {
        f(&mut self.partial.1, &mut self.partial.2);
        f(&mut self.full.1, &mut self.full.2);
    }

    /// Draws both 16 ms after the last frame, after `input`, and asserts that they match.
    fn step(&mut self, input: impl Fn(&mut Context)) -> FrameOutput {
        self.ms += 16;
        let time = Some(self.start + Duration::from_millis(self.ms));
        self.each(|ctx, _| {
            ctx.input.time = time;
            input(ctx);
        });
        let (renderer, ctx, app) = &mut self.partial;
        let out = ctx.frame(renderer, app);
        let (renderer, ctx, app) = &mut self.full;
        renderer.invalidate();
        ctx.frame(renderer, app);
        let (a, b) = (self.partial.0.snapshot(), self.full.0.snapshot());
        let diff: Vec<usize> =
            (0..a.pixels.len()).filter(|&i| a.pixels[i] != b.pixels[i]).collect();
        if let (Some(&first), Some(&last)) = (diff.first(), diff.last()) {
            let w = a.width as usize;
            panic!(
                "{} stale pixels at {} ms ({}x{}): first=({}, {}) {:08x} vs {:08x}, last=({}, {})",
                diff.len(),
                self.ms,
                a.width,
                a.height,
                first % w,
                first / w,
                a.pixels[first],
                b.pixels[first],
                last % w,
                last / w,
            );
        }
        out
    }

    /// Drags a finger at `at` by `dy`.
    fn drag(&mut self, at: (f32, f32), dy: f32) -> FrameOutput {
        self.step(|c| {
            (c.input.pointer, c.input.scroll) = (Some(at), dy);
            (c.input.touch_scroll, c.input.down) = (true, true);
        })
    }

    /// Lifts the finger and lets the fling run out.
    fn lift(&mut self) {
        self.step(|c| (c.input.released, c.input.down) = (true, false));
        for _ in 0..40 {
            self.step(|c| c.input.pointer = None);
        }
    }

    /// Scrolls the wheel by each of `steps` at `at`, then moves the pointer away.
    fn wheel(&mut self, at: (f32, f32), steps: &[f32]) {
        for &dy in steps {
            self.step(|c| (c.input.pointer, c.input.scroll) = (Some(at), dy));
        }
        for _ in 0..6 {
            self.step(|c| c.input.pointer = None);
        }
    }
}

/// Cards with shadows, which cost more to draw again than to copy, one of them changing.
#[derive(Default)]
struct Feed {
    tick: u32,
}

impl App for Feed {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.row().w_fill().h(36).px(12).bg(Color::hex(0xf3f4f6)).children(|ui| {
            ui.text("动态 Feed");
        });
        // Tags, scrolled sideways.
        ui.scroll().flex_row().w_fill().h(64).p(8).gap(8).children(|ui| {
            for k in 0..12 {
                let tag = ui.row().w(96).h(40).px(8).bg_surface().rounded_md();
                tag.shadow_sm().children(|ui| {
                    ui.text(format_args!("标签 {k}"));
                });
            }
        });
        ui.scroll().fill().children(|ui| {
            ui.column().w_fill().p(12).gap(10).children(|ui| {
                for i in 0..18 {
                    let card = ui.column().w_fill().p(10).gap(4).bg_surface().rounded_md();
                    card.shadow_sm().children(|ui| {
                        ui.heading(format_args!("卡片 Card {i}"));
                        if i == 2 {
                            ui.text(format_args!("Tick {}", self.tick));
                        } else {
                            ui.text("中文测试内容");
                        }
                        if i % 3 == 0 {
                            ui.button(format_args!("Action {i}"));
                        }
                    });
                }
                ui.scroll().w_fill().h(90).children(|ui| {
                    for j in 0..12 {
                        ui.text(format_args!("Nested 嵌套 {j}"));
                    }
                });
            });
        });
    }
}

#[test]
fn scrolled_content_matches_full_frames() {
    let (w, h) = (360.0, 520.0);
    // A top inset of a quarter pixel puts the scroll areas at half physical pixels at 2×.
    for (scale, top) in [
        (1.0, 0.0),
        (1.25, 0.0),
        (1.5, 0.0),
        (2.0, 0.0),
        (2.0, 0.25),
        (2.625, 0.0),
        (3.0, 0.0),
        (3.25, 0.0),
        (3.25, 0.33),
        (3.5, 0.0),
        (1.37, 0.0),
    ] {
        for buffers in 1..=3 {
            let mut twins = Twins::new(Feed::default, (w, h), scale, buffers);
            twins.each(|ctx, _| {
                ctx.set_insets(Edges {
                    top,
                    ..Edges::default()
                })
            });
            for _ in 0..=buffers {
                twins.step(|_| {});
            }
            // Pixels copy at every display scale, even with fractional viewport edges.
            for dx in [30.0, 45.0, -20.0, 60.0] {
                let at = Some((180.0, 70.0));
                let damaged =
                    twins.step(|c| (c.input.pointer, c.input.scroll_x) = (at, dx)).damaged;
                assert!(
                    damaged < w * 64.0 / 2.0,
                    "{scale}× top={top} buf={buffers} dx={dx}: {damaged}"
                );
            }
            for dy in [
                1.0, 1.0, 1.0, 18.0, 23.4, 41.7, -12.1, -35.6, 55.0, -28.0, 28.0,
            ] {
                twins.each(|_, app| app.tick += 1);
                let damaged = twins.drag((180.0, 300.0), dy).damaged;
                assert!(
                    damaged < w * h * 0.45,
                    "{scale}× top={top} buf={buffers} dy={dy}: {damaged}"
                );
            }
            twins.lift();
            twins.wheel((120.0, 260.0), &[24.0, 30.0, -26.0, -18.0, 40.0]);
        }
    }
}

/// Fractional scales scroll by 1 physical pixel per step (no multi-pixel judder) and keep
/// fractional layout, text, strokes, icons, checks, radios and switches bit-exact.
#[test]
fn fractional_scales_copy_smoothly_and_match_full_frames() {
    #[derive(Default)]
    struct RichFeed {
        agree: bool,
        on: bool,
        first_y: f32,
    }
    impl App for RichFeed {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.row().w_fill().h(37.3).px(11.3).bg(Color::hex(0xf3f4f6)).children(|ui| {
                ui.text("Fractional Header").text_size(13.5);
            });
            ui.scroll().fill().children(|ui| {
                ui.column().w_fill().p(11.3).gap(7.3).children(|ui| {
                    for i in 0..24 {
                        let card = ui.column().w_fill().p(9.7).gap(3.3).bg_surface().rounded_md();
                        let (_, r) = card.shadow_md().children_with_response(|ui| {
                            ui.row().gap(6.7).children(|ui| {
                                ui.text(format_args!("Card {i} — fractional 3.25×/3.5×"))
                                    .text_size(12.5);
                                if i % 4 == 0 {
                                    ui.checkbox(&mut self.agree, "Check");
                                } else if i % 4 == 1 {
                                    ui.switch(&mut self.on, "Switch");
                                }
                            });
                            ui.text(
                                "Wrapped fractional text crossing power-of-two coordinates \
                                 with shadowed cards and crisp subpixel glyph placement.",
                            )
                            .text_size(11.5);
                        });
                        if i == 0 {
                            self.first_y = r.rect().y;
                        }
                    }
                });
            });
        }
    }

    let (w, h) = (360.0, 520.0);
    for scale in [1.25, 1.5, 2.625, 3.25, 3.5, 1.37] {
        for buffers in 1..=3 {
            let mut twins = Twins::new(RichFeed::default, (w, h), scale, buffers);
            for _ in 0..=buffers {
                twins.step(|_| {});
            }
            let mut prev_y = twins.partial.2.first_y;
            // Every 1-logical-pixel step must actually advance (no multi-pixel stalled frames).
            // `Response::rect()` reports the previous pass's layout, so check steps 1..9.
            for step in 0..9 {
                let out = twins.drag((180.0, 300.0), 1.0);
                let y = twins.partial.2.first_y;
                if step > 0 {
                    assert!(
                        y < prev_y,
                        "{scale}× buf={buffers} step={step}: stalled at y={y} (prev={prev_y})"
                    );
                }
                assert!(
                    out.damaged < w * h * 0.2,
                    "{scale}× buf={buffers} step={step}: damaged {}",
                    out.damaged
                );
                prev_y = y;
            }
            for dy in [17.3, 41.7, 93.1, -29.4, 128.0, -64.5] {
                let out = twins.drag((180.0, 300.0), dy);
                assert!(
                    out.damaged < w * h * 0.45,
                    "{scale}× buf={buffers} dy={dy}: damaged {}",
                    out.damaged
                );
            }
            twins.lift();
        }
    }
}

/// Non-dyadic fractions such as tenths (`n / 10`) and sixths (`n / 6`) land directly on half
/// physical pixels at `3×` and cross power-of-two boundaries, yet stay bit-exact when content is
/// rasterized in unscrolled coordinates and shifted by whole physical pixels.
#[test]
fn three_x_tenths_and_sixths_match_full_frames() {
    struct FractionalCards {
        denom: f32,
    }
    impl App for FractionalCards {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let d = self.denom;
            ui.row()
                .w_fill()
                .h(36.0 + 1.0 / d)
                .px(12.0)
                .bg(Color::hex(0xf3f4f6))
                .children(|ui| {
                    ui.text("Header");
                });
            ui.scroll().fill().children(|ui| {
                ui.column().w_fill().p(10.0 + 1.0 / d).gap(6.0 + 1.0 / d).children(|ui| {
                    for i in 0..30 {
                        let pad = 8.0 + ((i % 5) + 1) as f32 / d;
                        let gap = 2.0 + ((i % 3) + 1) as f32 / d;
                        let card = ui.column().w_fill().p(pad).gap(gap).bg_surface().rounded_md();
                        card.shadow_md().children(|ui| {
                            ui.heading(format_args!("Card {i} (1/{d})"));
                            ui.text(
                                "Tenths and sixths test crossing power-of-two boundaries \
                                 with rounded corners, shadows, and fractional text.",
                            )
                            .text_size(11.0 + 1.0 / d);
                        });
                    }
                });
            });
        }
    }

    let (w, h) = (360.0, 520.0);
    for denom in [10.0_f32, 6.0] {
        for scale in [3.0_f32, 1.25, 1.5, 3.25, 3.5] {
            for buffers in 1..=3 {
                let mut twins = Twins::new(|| FractionalCards { denom }, (w, h), scale, buffers);
                for _ in 0..=buffers {
                    twins.step(|_| {});
                }
                for dy in [1.0, 1.0, 7.0, 13.0, 31.0, 64.0, -19.0, 95.0, -47.0] {
                    let out = twins.drag((180.0, 300.0), dy);
                    assert!(
                        out.damaged < w * h * 0.45,
                        "denom={denom} {scale}× buf={buffers} dy={dy}: damaged {}",
                        out.damaged
                    );
                }
                twins.lift();
            }
        }
    }
}

#[test]
fn a_virtual_list_keeps_copying_across_rows() {
    struct Rows;
    impl App for Rows {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.row().w_fill().h(32).px(12).children(|ui| {
                ui.text("Header");
            });
            ui.list(1000).row_height(28).fill().show(|ui, i| {
                ui.row().fill().px(12).bg_surface().shadow_sm().children(|ui| {
                    ui.text(format_args!("第 {i} 行 Row"));
                });
            });
            ui.row().w_fill().h(24).px(12).children(|ui| {
                ui.text("Footer");
            });
        }
    }

    let (w, h) = (480.0, 360.0);
    for buffers in 1..=3 {
        let mut twins = Twins::new(|| Rows, (w, h), 2.0, buffers);
        for _ in 0..=buffers {
            twins.step(|_| {});
        }
        // Each crossing of a 28-pixel row adds and drops rows at the ends.
        for dy in [7.0, 7.0, 7.0, 7.0, 14.0, 35.0, -7.0, -28.0, -14.0] {
            let out =
                twins.step(|c| (c.input.pointer, c.input.scroll) = (Some((240.0, 180.0)), dy));
            assert!(
                out.damaged < w * h * 0.45,
                "{buffers} by {dy}: {}",
                out.damaged
            );
        }
    }
}

#[test]
fn content_on_half_pixels_scrolls_past_the_window_top_as_drawn_again() {
    // Quarters of logical pixels put edges and icons on half physical pixels at 2×.
    struct Quarters;
    impl App for Quarters {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.scroll().fill().children(|ui| {
                ui.column().w_fill().p(1.25).gap(0.75).children(|ui| {
                    for i in 0..40 {
                        let card = ui.row().w_fill().p(1.25).gap(4).bg_surface();
                        card.rounded_md().shadow_sm().children(|ui| {
                            ui.icon(IconName::File);
                            ui.text(format_args!("Row {i} crosses the top of the window"));
                        });
                    }
                });
            });
        }
    }
    let (w, h) = (320.0, 480.0);
    for buffers in 1..=3 {
        let mut twins = Twins::new(|| Quarters, (w, h), 2.0, buffers);
        for _ in 0..=buffers {
            twins.step(|_| {});
        }
        // Three physical pixels at a time: each row crosses the top in view, and is copied.
        for _ in 0..32 {
            let damaged = twins.drag((160.0, 240.0), 1.5).damaged;
            assert!(damaged < w * h / 10.0, "{buffers}: {damaged}");
        }
        twins.lift();
    }
}
