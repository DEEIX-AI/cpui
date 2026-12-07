//! Range highlights, underlines and strikethroughs on `Text` and `TextInput`.

use cpui::{App, Color, Context, Offscreen, Rect, Style, TextHighlight, Theme, Ui};

fn count_color_in_rect(
    snapshot: &cpui::Snapshot,
    rect: Rect,
    target_rgb: u32,
    tolerance: i32,
) -> usize {
    let tr = ((target_rgb >> 16) & 0xff) as i32;
    let tg = ((target_rgb >> 8) & 0xff) as i32;
    let tb = (target_rgb & 0xff) as i32;
    let x0 = (rect.x.floor() as i32).max(0) as u32;
    let y0 = (rect.y.floor() as i32).max(0) as u32;
    let x1 = (rect.right().ceil() as u32).min(snapshot.width);
    let y1 = (rect.bottom().ceil() as u32).min(snapshot.height);
    let mut hits = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let px = snapshot.pixels[(y * snapshot.width + x) as usize];
            let r = ((px >> 16) & 0xff) as i32;
            let g = ((px >> 8) & 0xff) as i32;
            let b = (px & 0xff) as i32;
            if (r - tr).abs() <= tolerance
                && (g - tg).abs() <= tolerance
                && (b - tb).abs() <= tolerance
            {
                hits += 1;
            }
        }
    }
    hits
}

fn first_label_rect(ctx: &Context) -> Rect {
    let (_, node) = ctx
        .accessibility()
        .nodes
        .into_iter()
        .find(|(_, n)| n.role() == cpui::accesskit::Role::Label)
        .expect("label node in accessibility tree");
    let b = node.bounds().expect("label bounds");
    Rect::new(
        b.x0 as f32,
        b.y0 as f32,
        (b.x1 - b.x0) as f32,
        (b.y1 - b.y0) as f32,
    )
}

#[derive(Default)]
struct LabelPage;

impl App for LabelPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20)).children(|ui| {
            ui.text("hello brave world")
                .highlight(0..5, Color::hex(0xfef08a))
                .underline_range(6..11, Color::hex(0xff0000))
                .strikethrough_range(12..17, Color::hex(0x0000ff));
        });
    }
}

#[test]
fn text_background_underline_and_strikethrough_paint_distinct_pixels() {
    let mut target = Offscreen::new(320.0, 120.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = LabelPage;
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);

    let snap = target.snapshot();
    let r = first_label_rect(&ctx);
    let third = r.w / 3.0;
    let left = Rect::new(r.x, r.y, third, r.h + 4.0);
    let middle = Rect::new(r.x + third, r.y, third, r.h + 4.0);
    let right = Rect::new(r.x + 2.0 * third, r.y, third + 4.0, r.h + 4.0);

    // Background highlight yellow appears in the first word, not the last word.
    assert!(
        count_color_in_rect(snap, left, 0xfef08a, 12) > 20,
        "expected yellow highlight pixels in first word"
    );
    assert_eq!(count_color_in_rect(snap, right, 0xfef08a, 12), 0);

    // Red underline appears in the middle word.
    assert!(
        count_color_in_rect(snap, middle, 0xff0000, 35) > 5,
        "expected red underline pixels in middle word"
    );

    // Blue strikethrough appears in the last word.
    assert!(
        count_color_in_rect(snap, right, 0x0000ff, 35) > 5,
        "expected blue strikethrough pixels in last word"
    );
}

#[derive(Default)]
struct WrappedPage;

impl App for WrappedPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(16).w(130)).children(|ui| {
            // Deliberately pass mid-UTF-8-character offsets, out-of-bounds, empty, and reversed
            // ranges alongside a multi-line highlight covering all lines.
            ui.text("你好世界 hello world across multiple lines").highlights([
                TextHighlight::bg(1..9999, Color::hex(0x00ff00)),
                TextHighlight::underline(
                    std::ops::Range { start: 20, end: 5 },
                    Color::hex(0xff0000),
                ),
                TextHighlight::strikethrough(5..5, Color::hex(0x0000ff)),
            ]);
        });
    }
}

#[test]
fn wrapped_multiline_and_unicode_boundary_clamping_paint_every_line() {
    let mut target = Offscreen::new(220.0, 200.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = WrappedPage;
    ctx.frame(&mut target, &mut app);
    ctx.frame(&mut target, &mut app);

    let snap = target.snapshot();
    let r = first_label_rect(&ctx);
    assert!(r.h > 30.0, "text should wrap onto multiple lines: {r:?}");
    let top_half = Rect::new(r.x, r.y, r.w, r.h / 2.0);
    let bottom_half = Rect::new(r.x, r.y + r.h / 2.0, r.w, r.h / 2.0);
    assert!(
        count_color_in_rect(snap, top_half, 0x00ff00, 12) > 20,
        "expected green highlight on upper wrapped lines"
    );
    assert!(
        count_color_in_rect(snap, bottom_half, 0x00ff00, 12) > 20,
        "expected green highlight on lower wrapped lines"
    );
}

struct InputHighlightPage {
    value: String,
    highlights: Vec<TextHighlight>,
    password: bool,
    rect: Rect,
}

impl App for InputHighlightPage {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(16)).children(|ui| {
            let mut input = ui.text_input(&mut self.value).w(240).placeholder("Type...");
            if self.password {
                input = input.password();
            }
            self.rect = input.highlights(self.highlights.iter().cloned()).response().rect();
        });
    }
}

#[test]
fn text_input_highlights_trigger_partial_damage_and_handle_placeholder_and_password() {
    let mut target = Offscreen::new(320.0, 120.0, 1.0).unwrap();
    let mut ctx = Context::new(Theme::light());
    let mut app = InputHighlightPage {
        value: "search match here".to_owned(),
        highlights: Vec::new(),
        password: false,
        rect: Rect::default(),
    };
    ctx.frame(&mut target, &mut app);
    let settled = ctx.frame(&mut target, &mut app);
    assert_eq!(settled.damaged, 0.0);
    let snap0 = target.snapshot();
    assert_eq!(count_color_in_rect(snap0, app.rect, 0x00ff00, 12), 0);

    // Adding a background highlight invalidates the input and paints green pixels.
    app.highlights = vec![TextHighlight::bg(0..6, Color::hex(0x00ff00))];
    let out1 = ctx.frame(&mut target, &mut app);
    assert!(out1.drawn && out1.damaged > 0.0);
    let snap1 = target.snapshot();
    assert!(count_color_in_rect(snap1, app.rect, 0x00ff00, 12) > 20);

    // Steady frame with the same highlight causes zero damage.
    let out2 = ctx.frame(&mut target, &mut app);
    assert_eq!(out2.damaged, 0.0);

    // Changing to a red underline on a different range updates pixels via partial damage.
    app.highlights = vec![TextHighlight::underline(7..12, Color::hex(0xff0000))];
    let out3 = ctx.frame(&mut target, &mut app);
    assert!(out3.drawn && out3.damaged > 0.0);
    let snap3 = target.snapshot();
    assert_eq!(count_color_in_rect(snap3, app.rect, 0x00ff00, 12), 0);
    assert!(count_color_in_rect(snap3, app.rect, 0xff0000, 35) > 5);

    // Empty value showing placeholder suppresses highlights cleanly without panicking.
    app.value.clear();
    app.highlights = vec![TextHighlight::bg(0..10, Color::hex(0x00ff00))];
    ctx.frame(&mut target, &mut app);
    let snap_empty = target.snapshot();
    assert_eq!(count_color_in_rect(snap_empty, app.rect, 0x00ff00, 12), 0);

    // Password input maps multi-byte UTF-8 ranges cleanly onto masked dots.
    app.value = "你好世界".to_owned();
    app.password = true;
    app.highlights = vec![TextHighlight::bg(0..6, Color::hex(0xfef08a))];
    ctx.frame(&mut target, &mut app);
    let snap_pw = target.snapshot();
    assert!(
        count_color_in_rect(snap_pw, app.rect, 0xfef08a, 12) > 10,
        "expected yellow highlight over masked password characters"
    );
}
