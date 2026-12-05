//! Vector path filling, stroking, dashing and partial-redraw damage tracking.

use std::f32::consts::PI;

use cpui::{
    App, Color, Context, FillRule, Frame, LineCap, LineJoin, Offscreen, Path, Rect, Sizing,
    StrokeStyle, Theme, Ui,
};

fn pixel(snap: &cpui::Snapshot, x: u32, y: u32) -> u32 {
    snap.pixels[(y * snap.width + x) as usize]
}

#[test]
fn fill_rules_separate_nonzero_and_evenodd_holes() {
    struct Donut(FillRule);
    impl App for Donut {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let rule = self.0;
            ui.canvas(120, 120).paint(|p| {
                p.fill_path(rule, Color::hex(0x2563eb), |path| {
                    // Two concentric squares wound in the same direction (clockwise).
                    path.move_to(10.0, 10.0)
                        .line_to(110.0, 10.0)
                        .line_to(110.0, 110.0)
                        .line_to(10.0, 110.0)
                        .close()
                        .move_to(35.0, 35.0)
                        .line_to(85.0, 35.0)
                        .line_to(85.0, 85.0)
                        .line_to(35.0, 85.0)
                        .close();
                });
            });
        }
    }

    let render = |rule: FillRule| {
        let mut target = Offscreen::new(120.0, 120.0, 1.0).unwrap();
        let mut ctx = Context::new(Theme::light());
        let mut app = Donut(rule);
        ctx.frame(&mut target, &mut app);
        target.snapshot().pixels.clone()
    };

    let nz = render(FillRule::NonZero);
    let eo = render(FillRule::EvenOdd);
    let blue = 0xff25_63eb;

    // Ring is filled under both rules; center is filled only under NonZero.
    assert_eq!(nz[20 * 120 + 60], blue);
    assert_eq!(eo[20 * 120 + 60], blue);
    assert_eq!(nz[60 * 120 + 60], blue);
    assert_ne!(eo[60 * 120 + 60], blue);
    assert_eq!(eo[60 * 120 + 60], eo[2 * 120 + 2]);
}

#[test]
fn stroke_path_applies_caps_joins_curves_and_dashes() {
    struct Strokes {
        dash_offset: f32,
        cap: LineCap,
    }
    impl App for Strokes {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let (offset, cap) = (self.dash_offset, self.cap);
            ui.canvas(160, 100).paint(|p| {
                // Dashed horizontal line.
                let dashes = [12.0, 12.0];
                let style = StrokeStyle::new(4.0).cap(cap).dash(&dashes, offset);
                p.stroke_path(style, Color::hex(0xdc2626), |path| {
                    path.move_to(10.0, 20.0).line_to(150.0, 20.0);
                });
                // Cubic curve + arc with round join.
                let curve = StrokeStyle::new(3.0).cap(LineCap::Round).join(LineJoin::Round);
                p.stroke_path(curve, Color::hex(0x16a34a), |path| {
                    path.move_to(10.0, 60.0).cubic_to(50.0, 30.0, 90.0, 90.0, 130.0, 60.0).arc(
                        (130.0, 72.0),
                        12.0,
                        -PI / 2.0,
                        PI / 2.0,
                    );
                });
            });
        }
    }

    let mut target = Offscreen::new(160.0, 100.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = Strokes {
        dash_offset: 0.0,
        cap: LineCap::Butt,
    };
    ctx.frame(&mut target, &mut app);
    let snap = target.snapshot();
    let bg = pixel(snap, 2, 2);
    // First dash (x=10..22) is red; first gap (x=22..34) is background.
    assert_eq!(pixel(snap, 16, 20), 0xffdc_2626);
    assert_eq!(pixel(snap, 28, 20), bg);
    // Unchanged second frame causes zero damage.
    assert_eq!(ctx.frame(&mut target, &mut app).damaged, 0.0);

    // Shifting dash offset by 12 flips dash and gap and damages the canvas.
    app.dash_offset = 12.0;
    assert!(ctx.frame(&mut target, &mut app).damaged > 0.0);
    let snap = target.snapshot();
    assert_eq!(pixel(snap, 16, 20), bg);
    assert_eq!(pixel(snap, 28, 20), 0xffdc_2626);

    // Changing cap style also damages the canvas.
    app.cap = LineCap::Square;
    assert!(ctx.frame(&mut target, &mut app).damaged > 0.0);
}

#[test]
fn frame_fill_and_stroke_path_work_in_custom_area() {
    struct CustomPath {
        path: Path,
    }
    impl App for CustomPath {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.custom_area(1, Sizing::Fixed(100.0), Sizing::Fixed(80.0)).revision(1);
        }

        fn paint(&mut self, _tag: u32, frame: &mut Frame<'_>, rect: Rect) {
            self.path.clear();
            self.path
                .move_to(rect.x + 10.0, rect.y + 60.0)
                .quad_to(rect.x + 50.0, rect.y + 5.0, rect.x + 90.0, rect.y + 60.0)
                .close();
            frame.fill_path(&self.path, FillRule::NonZero, Color::hex(0x2563eb), rect);
            let style = StrokeStyle::new(3.0).join(LineJoin::Bevel).miter_limit(2.0);
            frame.stroke_path(&self.path, style, Color::hex(0x18181b), rect);
        }
    }

    let mut target = Offscreen::new(100.0, 80.0, 2.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = CustomPath { path: Path::new() };
    ctx.frame(&mut target, &mut app);
    let snap = target.snapshot();
    // Interior of the arch is blue; top-left corner outside it stays background.
    assert_eq!(pixel(snap, 100, 96), 0xff25_63eb);
    assert_ne!(pixel(snap, 4, 4), 0xff25_63eb);
}
