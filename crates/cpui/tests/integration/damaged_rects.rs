//! Damaged rectangles replayed onto the previous frame match the current snapshot pixel for pixel.

use cpui::{
    App, Color, Context, Frame, IconName, Offscreen, PhysicalRect, Rect, Sizing, Theme, Ui,
};

fn prect(x: u32, y: u32, width: u32, height: u32) -> PhysicalRect {
    PhysicalRect {
        x,
        y,
        width,
        height,
    }
}

/// What a host keeps between frames: the previous frame, updated only inside `damaged_rects()`.
struct PreviousFrame {
    pixels: Vec<u32>,
    width: u32,
    height: u32,
    clock: std::time::Instant,
}

impl PreviousFrame {
    fn new(target: &Offscreen) -> Self {
        let snapshot = target.snapshot();
        PreviousFrame {
            pixels: vec![0; snapshot.pixels.len()],
            width: snapshot.width,
            height: snapshot.height,
            clock: std::time::Instant::now(),
        }
    }

    /// Copies each damaged rectangle from `target`'s current snapshot into this image, as a host
    /// writes the rectangles into a persistent texture. Returns how many pixels differed from
    /// the current snapshot before replay, and asserts replay leaves no stale pixels.
    fn apply(&mut self, rects: &[PhysicalRect], target: &Offscreen, frame: &str) -> usize {
        let snapshot = target.snapshot();
        assert_eq!(
            (snapshot.width, snapshot.height),
            (self.width, self.height),
            "{frame}"
        );
        assert_eq!(snapshot.pixels.len(), self.pixels.len(), "{frame}");
        let changed = self
            .pixels
            .iter()
            .zip(&snapshot.pixels)
            .filter(|(kept, current)| kept != current)
            .count();
        if rects.is_empty() {
            assert_eq!(
                changed, 0,
                "{frame}: empty damage list with a changed snapshot"
            );
        }
        assert!(rects.len() <= 3, "{frame}: {} damaged rects", rects.len());
        for (i, rect) in rects.iter().enumerate() {
            assert!(
                rect.width > 0 && rect.height > 0,
                "{frame}: rect {i} is empty"
            );
            assert!(
                rect.x.checked_add(rect.width).is_some_and(|x| x <= self.width)
                    && rect.y.checked_add(rect.height).is_some_and(|y| y <= self.height),
                "{frame}: rect {i} {rect:?} escapes {}x{}",
                self.width,
                self.height
            );
            for (j, other) in rects.iter().enumerate().skip(i + 1) {
                let overlap_x = rect.x < other.x + other.width && other.x < rect.x + rect.width;
                let overlap_y = rect.y < other.y + other.height && other.y < rect.y + rect.height;
                assert!(
                    !(overlap_x && overlap_y),
                    "{frame}: rects {i} and {j} overlap"
                );
            }
            let (x, y) = (rect.x as usize, rect.y as usize);
            let (w, h) = (rect.width as usize, rect.height as usize);
            let stride = self.width as usize;
            for row in y..y + h {
                let start = row * stride + x;
                self.pixels[start..start + w].copy_from_slice(&snapshot.pixels[start..start + w]);
            }
        }
        let first_difference = self
            .pixels
            .iter()
            .zip(&snapshot.pixels)
            .position(|(kept, current)| kept != current);
        assert_eq!(
            first_difference,
            None,
            "{frame}: replaying {rects:?} left stale pixels (first at {:?})",
            first_difference.map(|i| (i % self.width as usize, i / self.width as usize))
        );
        changed
    }
}

fn total_area(rects: &[PhysicalRect]) -> u64 {
    rects.iter().map(|rect| u64::from(rect.width) * u64::from(rect.height)).sum()
}

/// Draws one frame, replaying its damaged rectangles onto `previous`, and returns the output
/// with how many pixels of the previous frame differed from the new snapshot before replay.
fn draw<A: App>(
    ctx: &mut Context,
    target: &mut Offscreen,
    app: &mut A,
    previous: &mut PreviousFrame,
    label: &str,
) -> (cpui::FrameOutput, usize) {
    // Time passes only when the test says so: one 60 Hz frame per draw.
    previous.clock += std::time::Duration::from_secs_f64(1.0 / 60.0);
    ctx.input.time = Some(previous.clock);
    let out = ctx.frame(target, app);
    let changed = previous.apply(out.damaged_rects(), target, label);
    (out, changed)
}

#[derive(Clone, Default)]
struct Scene {
    count: u32,
    agree: bool,
    revision: u64,
}

impl App for Scene {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let muted = ui.theme().muted_foreground;
        ui.column().p(16.0).gap(10.0).w_fill().children(|ui| {
            ui.heading("Damaged rects");
            ui.text(format_args!("count {}", self.count)).text_color(muted);
            ui.row().gap(8.0).children(|ui| {
                if ui.button(format_args!("Count {}", self.count)).clicked() {
                    self.count += 1;
                }
                ui.checkbox(&mut self.agree, "Agree");
            });
            ui.row().gap(8.0).children(|ui| {
                for tag in 1..=2 {
                    ui.custom_area(tag, Sizing::Fixed(120.0), Sizing::Fixed(24.0))
                        .opaque()
                        .revision(self.revision);
                }
            });
        });
    }

    fn paint(&mut self, key: u32, frame: &mut Frame<'_>, rect: Rect) {
        if key == 0 {
            return;
        }
        frame.rect(rect, Color::hex(0x202830));
        let fraction = ((self.revision + u64::from(key)) % 5 + 1) as f32 / 5.0;
        frame.rounded(
            Rect::new(rect.x + 3.0, rect.y + 5.0, rect.w * fraction, rect.h - 10.0),
            4.0,
            Color::hex(0x3574f0),
        );
    }
}

#[test]
fn local_damage_is_replayed_and_static_frames_are_empty() {
    let (w, h, scale) = (640.0, 400.0, 1.5);
    let mut target = Offscreen::new_transparent(w, h, scale).unwrap();
    let mut ctx = Context::new(Theme::dark());
    let mut app = Scene::default();
    let mut previous = PreviousFrame::new(&target);
    let (pw, ph) = (target.snapshot().width, target.snapshot().height);
    let full = u64::from(pw) * u64::from(ph);

    // The first frame redraws the whole target, so starting from a blank previous frame is exact.
    let (first, changed) = draw(
        &mut ctx,
        &mut target,
        &mut app,
        &mut previous,
        "first frame",
    );
    assert!(first.drawn && changed > 0);
    assert_eq!(first.damaged_rects(), &[prect(0, 0, pw, ph)]);

    // Nothing changed: no rectangles, no damaged area, and the snapshot is unchanged.
    let (settled, changed) = draw(&mut ctx, &mut target, &mut app, &mut previous, "settled");
    assert_eq!(settled.damaged, 0.0);
    assert!(
        settled.damaged_rects().is_empty(),
        "{:?}",
        settled.damaged_rects()
    );
    assert_eq!(changed, 0);

    // The custom area revision must change painted pixels before replay is meaningful.
    app.revision += 1;
    let (custom, changed) = draw(
        &mut ctx,
        &mut target,
        &mut app,
        &mut previous,
        "custom areas",
    );
    assert!(changed > 0, "revision must change custom-area pixels");
    assert!(!custom.damaged_rects().is_empty());
    assert!(custom.damaged > 0.0 && custom.damaged < w * h * 0.6);
    assert!(total_area(custom.damaged_rects()) * 10 < full * 6);

    app.agree = true;
    let (checkbox, changed) = draw(&mut ctx, &mut target, &mut app, &mut previous, "checkbox");
    assert!(changed > 0, "checkbox toggle must change pixels");
    assert!(!checkbox.damaged_rects().is_empty());
    assert!(checkbox.damaged > 0.0 && checkbox.damaged < w * h * 0.6);

    app.count += 1;
    let (label, changed) = draw(
        &mut ctx,
        &mut target,
        &mut app,
        &mut previous,
        "button label",
    );
    assert!(changed > 0, "button label must change pixels");
    assert!(!label.damaged_rects().is_empty());
    assert!(label.damaged > 0.0);

    // Once input and animation settle, the target is still again.
    let mut settled = None;
    for _ in 0..60 {
        let (out, changed) = draw(&mut ctx, &mut target, &mut app, &mut previous, "settle");
        if out.damaged == 0.0 && out.damaged_rects().is_empty() {
            assert_eq!(changed, 0);
            settled = Some(());
            break;
        }
    }
    assert_eq!(
        settled,
        Some(()),
        "the interface settles to an empty damage list"
    );
}

#[test]
fn scrolled_pixels_are_replayed_through_the_damaged_rects() {
    struct Rows;
    impl App for Rows {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.row().w_fill().h(36).px(12).bg(Color::hex(0xf3f4f6)).children(|ui| {
                ui.text("Scroll panel");
            });
            ui.scroll().flex_row().w_fill().h(180).p(8).gap(8).children(|ui| {
                for i in 0..14 {
                    let card = ui.row().w(160).h(140).px(8).bg_surface().rounded_md();
                    card.shadow_sm().children(|ui| {
                        ui.icon(IconName::File);
                        ui.text(format_args!("Card {i}"));
                    });
                }
            });
        }
    }

    // 1.5x: a 2 logical pixel drag moves 3 physical pixels, so the scroll copies pixels.
    let (w, h, scale) = (640.0, 400.0, 1.5);
    let mut target = Offscreen::new(w, h, scale).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Rows;
    let mut previous = PreviousFrame::new(&target);
    let (pw, ph) = (target.snapshot().width, target.snapshot().height);
    let full = u64::from(pw) * u64::from(ph);
    let at = (240.0, 120.0);

    let (first, changed) = draw(
        &mut ctx,
        &mut target,
        &mut app,
        &mut previous,
        "first frame",
    );
    assert!(changed > 0);
    assert_eq!(first.damaged_rects(), &[prect(0, 0, pw, ph)]);
    let (settled, changed) = draw(&mut ctx, &mut target, &mut app, &mut previous, "settled");
    assert!(settled.damaged_rects().is_empty());
    assert_eq!(changed, 0);

    for step in 0..8 {
        ctx.input.pointer = Some(at);
        ctx.input.scroll_x = 2.0;
        ctx.input.scroll = 0.0;
        ctx.input.touch_scroll = true;
        ctx.input.down = true;
        let (out, changed) = draw(
            &mut ctx,
            &mut target,
            &mut app,
            &mut previous,
            &format!("drag {step}"),
        );
        assert!(changed > 0, "drag {step} must change pixels");
        assert!(
            !out.damaged_rects().is_empty(),
            "drag {step} must report damage"
        );
        assert!(
            out.damaged < w * h * 0.1,
            "drag {step}: copied scroll declares {}",
            out.damaged
        );
        assert!(
            total_area(out.damaged_rects()) * 10 < full * 6,
            "drag {step}: {:?}",
            out.damaged_rects()
        );
    }
    ctx.input.down = false;
    ctx.input.released = true;
    ctx.input.scroll_x = 0.0;
    let _ = draw(&mut ctx, &mut target, &mut app, &mut previous, "release");
    ctx.input.released = false;
    ctx.input.touch_scroll = false;
    ctx.input.pointer = None;
    for _ in 0..20 {
        let _ = draw(&mut ctx, &mut target, &mut app, &mut previous, "settle");
    }
}

#[test]
fn whole_frame_cases_report_the_whole_physical_target() {
    struct Card;
    impl App for Card {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().p(20.0).gap(8.0).children(|ui| {
                ui.heading("Overlay");
                ui.text("A card over the scene");
            });
        }
    }

    let mut ctx = Context::new(Theme::dark());
    let mut app = Card;

    // First frame, at a fractional scale.
    let mut target = Offscreen::new_transparent(640.0, 400.0, 1.5).unwrap();
    let mut previous = PreviousFrame::new(&target);
    let (out, changed) = draw(
        &mut ctx,
        &mut target,
        &mut app,
        &mut previous,
        "first frame 1.5x",
    );
    assert!(changed > 0);
    assert_eq!(out.damaged_rects(), &[prect(0, 0, 960, 600)]);
    let (settled, _) = draw(
        &mut ctx,
        &mut target,
        &mut app,
        &mut previous,
        "settled 1.5x",
    );
    assert!(settled.damaged_rects().is_empty());

    // Explicit invalidate.
    target.invalidate();
    let (out, _) = draw(&mut ctx, &mut target, &mut app, &mut previous, "invalidate");
    assert_eq!(out.damaged_rects(), &[prect(0, 0, 960, 600)]);

    // Opaque target created at the same size, then rebuilt transparent: a new target redraws all.
    let mut opaque = Offscreen::new(640.0, 400.0, 1.5).unwrap();
    let mut opaque_previous = PreviousFrame::new(&opaque);
    let (out, _) = draw(
        &mut ctx,
        &mut opaque,
        &mut app,
        &mut opaque_previous,
        "opaque build",
    );
    assert_eq!(out.damaged_rects(), &[prect(0, 0, 960, 600)]);
    let mut rebuilt = opaque.transparent(true);
    let mut rebuilt_previous = PreviousFrame::new(&rebuilt);
    let (out, _) = draw(
        &mut ctx,
        &mut rebuilt,
        &mut app,
        &mut rebuilt_previous,
        "transparent rebuild",
    );
    assert_eq!(out.damaged_rects(), &[prect(0, 0, 960, 600)]);
    assert!(
        rebuilt.snapshot().pixels.iter().any(|pixel| pixel >> 24 == 0),
        "a rebuilt transparent target keeps clear pixels"
    );

    // Resize: a new target with new logical extents redraws all.
    let mut resized = Offscreen::new_transparent(720.0, 480.0, 1.5).unwrap();
    let mut resized_previous = PreviousFrame::new(&resized);
    let (out, _) = draw(
        &mut ctx,
        &mut resized,
        &mut app,
        &mut resized_previous,
        "resize",
    );
    assert_eq!(out.damaged_rects(), &[prect(0, 0, 1080, 720)]);

    // Scale change at a different fractional DPI: a new target redraws all.
    let mut rescaled = Offscreen::new_transparent(640.0, 400.0, 1.25).unwrap();
    let mut rescaled_previous = PreviousFrame::new(&rescaled);
    let (out, _) = draw(
        &mut ctx,
        &mut rescaled,
        &mut app,
        &mut rescaled_previous,
        "scale 1.25x",
    );
    assert_eq!(out.damaged_rects(), &[prect(0, 0, 800, 500)]);
    let (settled, changed) = draw(
        &mut ctx,
        &mut rescaled,
        &mut app,
        &mut rescaled_previous,
        "settled 1.25x",
    );
    assert!(settled.damaged_rects().is_empty());
    assert_eq!(changed, 0);
}
