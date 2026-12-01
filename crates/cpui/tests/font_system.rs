//! `Ui::font_system` and `Ui::scale_factor` match `Frame` during layout before painting.

use cpui::{
    App, Context, CustomOptions, Font, Frame, Offscreen, Rect, Sizing, TextDirection, Theme, Ui,
};

const FONT: Font = Font::ui(14.0);
const SAMPLE: &str = "中文——text";
const LATIN: &str = "Hello";

#[derive(Default, Debug, PartialEq)]
struct Snapshot {
    scale: f32,
    width: f32,
    in_width: f32,
    caret: f32,
    index: usize,
    ascent: f32,
    spans: Vec<(f32, f32)>,
}

#[derive(Default)]
struct Probe {
    ui: Snapshot,
    paint: Snapshot,
    revision: u64,
}

impl App for Probe {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let range = "中文".len()..SAMPLE.len();
        let fonts = ui.font_system();
        let caret = fonts.caret_x(FONT, LATIN, TextDirection::Ltr, 2);
        let mut spans = Vec::new();
        fonts.selection_spans(FONT, LATIN, TextDirection::Ltr, 1..4, |a, b| {
            spans.push((a, b));
        });
        self.ui = Snapshot {
            scale: ui.scale_factor(),
            width: fonts.measure(FONT, SAMPLE),
            in_width: fonts.measure_in(FONT, SAMPLE, range),
            caret,
            index: fonts.index_at(FONT, LATIN, TextDirection::Ltr, caret),
            ascent: fonts.metrics(FONT).ascent,
            spans,
        };
        self.revision = fonts.revision();
        ui.custom(0, Sizing::FILL, 40, CustomOptions::new());
    }

    fn paint(&mut self, _tag: u32, frame: &mut Frame<'_>, _rect: Rect) {
        let range = "中文".len()..SAMPLE.len();
        let caret = frame.caret_x(FONT, LATIN, TextDirection::Ltr, 2);
        let mut spans = Vec::new();
        frame.selection_spans(FONT, LATIN, TextDirection::Ltr, 1..4, |a, b| {
            spans.push((a, b));
        });
        self.paint = Snapshot {
            scale: frame.scale(),
            width: frame.measure(FONT, SAMPLE),
            in_width: frame.measure_in(FONT, SAMPLE, range),
            caret,
            index: frame.index_at(FONT, LATIN, TextDirection::Ltr, caret),
            ascent: frame.metrics(FONT).ascent,
            spans,
        };
    }
}

#[test]
fn ui_exposes_scale_factor_and_font_system_matching_frame() {
    for scale in [1.0, 2.0] {
        let mut target = Offscreen::new(300.0, 120.0, scale).unwrap();
        let mut ctx = Context::new(Theme::light());
        let mut app = Probe::default();
        ctx.frame(&mut target, &mut app);
        assert_eq!(app.ui.scale, scale);
        assert_eq!(app.ui, app.paint);
        assert!(app.ui.width > 0.0 && app.revision > 0);
    }
}
