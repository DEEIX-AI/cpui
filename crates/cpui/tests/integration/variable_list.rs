//! Variable-height virtual lists: only visible rows are built, wrapped text measures to its true
//! height, `scroll_to_row` and `stick_to_end` work with measured heights, and upward scrolling
//! compensates for newly measured rows above the viewport.

use cpui::accesskit::Role;
use cpui::{App, Context, Offscreen, Theme, Ui};

use crate::common::Driver;

struct Feed {
    count: usize,
    jump: Option<usize>,
    stick: bool,
    snap: bool,
    built: Vec<usize>,
    scroll_offset: f32,
    scroll_extent: f32,
}

impl Feed {
    fn new(count: usize) -> Self {
        Self {
            count,
            jump: None,
            stick: false,
            snap: false,
            built: Vec::new(),
            scroll_offset: 0.0,
            scroll_extent: 0.0,
        }
    }
}

impl App for Feed {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.built.clear();
        let mut list = ui.list(self.count).estimated_row_height(40).w(240).h(200);
        if self.stick {
            list = list.stick_to_end();
        }
        if self.snap {
            list = list.snap_start();
        }
        let resp = list.show(|ui, row| {
            self.built.push(row);
            // Alternate short single-line rows, tall fixed cards, and multi-line wrapped text.
            match row % 3 {
                0 => {
                    ui.column().h(24).w_fill().children(|ui| {
                        ui.text(format_args!("Short {row}")).aria_label(format_args!("row-{row}"));
                    });
                }
                1 => {
                    ui.column().h(96).w_fill().children(|ui| {
                        ui.text(format_args!("Tall {row}")).aria_label(format_args!("row-{row}"));
                    });
                }
                _ => {
                    ui.text(format_args!(
                        "Message {row}: a longer wrapped paragraph that spans multiple lines inside the 240px column"
                    ))
                    .aria_label(format_args!("row-{row}"));
                }
            }
        });
        if let Some(target) = self.jump.take() {
            ui.scroll_to_row(&resp, target);
        }
        if let Some(m) = ui.scroll_metrics(&resp) {
            self.scroll_offset = m.offset;
            self.scroll_extent = m.extent;
        }
    }
}

#[test]
fn variable_list_builds_only_visible_rows_and_measures_distinct_heights() {
    let mut d = Driver::with_size(Feed::new(10_000), 300.0, 260.0);
    // Only a handful of rows near the top are built, not all 10,000.
    assert!(
        d.app.built.len() < 15,
        "built too many rows: {:?}",
        d.app.built
    );
    assert!(d.app.built.contains(&0));
    assert!(d.app.built.contains(&1));
    assert!(d.app.built.contains(&2));

    let height_of = |d: &Driver<Feed>, label: &str| {
        let b = d.node(Role::Label, label).bounds().unwrap();
        (b.y1 - b.y0) as f32
    };
    let h0 = height_of(&d, "row-0");
    let h1 = height_of(&d, "row-1");
    let h2 = height_of(&d, "row-2");
    assert!(
        h2 > h0 + 10.0,
        "wrapped row 2 ({h2}) should be taller than single-line row 0 ({h0})"
    );
    // Row 1 sits inside a 96px card, so row 2 starts at y >= 24 + 96 = 120.
    let b2 = d.node(Role::Label, "row-2").bounds().unwrap();
    assert!(
        b2.y0 >= 119.0,
        "row 2 should start below row 0 (24) + row 1 (96): y0={}",
        b2.y0
    );
    let _ = h1;

    // Steady frame produces zero damage.
    assert_eq!(d.frame().damaged, 0.0);
}

#[test]
fn variable_list_scroll_to_row_frames_distant_tall_row() {
    let mut d = Driver::with_size(Feed::new(10_000), 300.0, 260.0);
    d.app.jump = Some(5_001);
    d.frame();
    assert!(
        d.app.built.contains(&5_001),
        "target row 5001 should be built: {:?}",
        d.app.built
    );
    let b = d.node(Role::Label, "row-5001").bounds().unwrap();
    assert!(
        b.y0 >= -1.0 && b.y1 <= 205.0,
        "row 5001 should be visible: {b:?}"
    );
    assert!(d.app.built.len() < 15);
}

#[test]
fn variable_list_stick_to_end_follows_appended_variable_rows() {
    let mut app = Feed::new(50);
    app.stick = true;
    let mut d = Driver::with_size(app, 300.0, 260.0);
    assert!(
        d.app.built.contains(&49),
        "starts at the end: {:?}",
        d.app.built
    );

    // Append a new tall row; sticky list follows to the new end.
    d.app.count = 52;
    d.frame();
    assert!(
        d.app.built.contains(&51),
        "follows appended row 51: {:?}",
        d.app.built
    );
    let max_offset = (d.app.scroll_extent - 200.0).max(0.0);
    assert!(
        (d.app.scroll_offset - max_offset).abs() < 1.5,
        "offset {} should stay at end {}",
        d.app.scroll_offset,
        max_offset
    );
}

#[test]
fn variable_list_remeasures_wrapped_rows_when_width_changes() {
    struct WrappedFeed;
    impl App for WrappedFeed {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.list(20).estimated_row_height(30).h(200).show(|ui, row| {
                ui.text(format_args!(
                    "Row {row}: this text wraps onto more lines when the window gets narrower"
                ))
                .aria_label(format_args!("wrap-{row}"));
            });
        }
    }

    let mut ctx = Context::new(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    let mut wide = Offscreen::new(500.0, 220.0, 1.0).unwrap();
    let mut app = WrappedFeed;
    ctx.frame(&mut wide, &mut app);
    let label_h = |ctx: &Context| {
        let (_, n) = ctx
            .accessibility()
            .nodes
            .into_iter()
            .find(|(_, n)| n.role() == Role::Label && n.label() == Some("wrap-0"))
            .unwrap();
        let b = n.bounds().unwrap();
        (b.y1 - b.y0) as f32
    };
    let wide_h = label_h(&ctx);

    let mut narrow = Offscreen::new(140.0, 220.0, 1.0).unwrap();
    ctx.frame(&mut narrow, &mut app);
    let narrow_h = label_h(&ctx);
    assert!(
        narrow_h > wide_h + 10.0,
        "narrower viewport should re-measure wrapped row taller: {wide_h} -> {narrow_h}"
    );
}
