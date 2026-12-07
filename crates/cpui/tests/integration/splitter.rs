//! Splitters with more than two panels.

use crate::common::{Driver, center};
use cpui::accesskit::{Node, Role};
use cpui::{App, Key, Offscreen, Splitter, SplitterPanel, SplitterResponse, Ui};

struct Page {
    vertical: bool,
    resizable: bool,
    response: Option<SplitterResponse>,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let mut split = ui.splitter();
        if self.vertical {
            split = split.vertical();
        }
        let split = split
            .panel(
                SplitterPanel::new().size(120).min(80).max(400).resizable(self.resizable),
                |ui| {
                    ui.button("A");
                },
            )
            .panel(
                SplitterPanel::new().percent(40.0).min(100).resizable(self.resizable),
                |ui| {
                    ui.button("B");
                },
            )
            .panel(SplitterPanel::new(), |ui| {
                ui.button("C");
            });
        self.response = Some(split.end());
    }
}

fn page(vertical: bool) -> Driver<Page> {
    let app = Page {
        vertical,
        resizable: true,
        response: None,
    };
    Driver::with_size(app, 600.0, 400.0)
}

/// Every divider, left to right and top to bottom.
fn bars<A: App>(d: &Driver<A>) -> Vec<Node> {
    let mut bars: Vec<Node> = (d.nodes().into_iter())
        .filter(|(_, n)| n.role() == Role::Splitter)
        .map(|(_, n)| n)
        .collect();
    bars.sort_by(|a, b| {
        let (a, b) = (a.bounds().unwrap(), b.bounds().unwrap());
        (a.x0, a.y0).partial_cmp(&(b.x0, b.y0)).unwrap()
    });
    bars
}

/// Presses `from`, moves to `to`, and releases.
fn drag<A: App>(d: &mut Driver<A>, from: (f32, f32), to: (f32, f32)) {
    d.ctx.input.pointer = Some(from);
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    d.ctx.input.pointer = Some(to);
    d.frame();
    (d.ctx.input.released, d.ctx.input.down) = (true, false);
    d.frame();
    d.frame();
}

/// The two dividers, left to right.
fn dividers(d: &Driver<Page>) -> Vec<Node> {
    bars(d)
}

/// The boxes of the three buttons and the two dividers, in order.
fn places(d: &Driver<Page>) -> [(f64, f64); 5] {
    let at = |node: Node| {
        let b = node.bounds().unwrap();
        (b.x0, b.y0)
    };
    let bars = dividers(d);
    [
        at(d.node(Role::Button, "A")),
        at(bars[0].clone()),
        at(d.node(Role::Button, "B")),
        at(bars[1].clone()),
        at(d.node(Role::Button, "C")),
    ]
}

fn sizes(d: &Driver<Page>) -> Vec<f32> {
    d.app.response.as_ref().unwrap().sizes.clone()
}

#[test]
fn panels_and_dividers_follow_the_sizes() {
    let d = page(false);
    let [a, bar, b, bar2, c] = places(&d);
    assert_eq!(
        (a.0, bar.0, b.0, bar2.0, c.0),
        (0.0, 120.0, 125.0, 365.0, 370.0)
    );
    assert_eq!((bar.1, bar2.1), (0.0, 0.0));
    assert_eq!(sizes(&d), vec![120.0, 240.0, 230.0]);

    let bars = dividers(&d);
    assert_eq!(bars[0].numeric_value(), Some(120.0));
    assert_eq!(bars[0].min_numeric_value(), Some(80.0));
    assert_eq!(bars[0].max_numeric_value(), Some(260.0));
    assert_eq!(bars[1].numeric_value(), Some(240.0));
    assert_eq!(bars[1].min_numeric_value(), Some(100.0));
    assert_eq!(bars[1].max_numeric_value(), Some(470.0));
}

#[test]
fn a_wider_splitter_keeps_its_proportions() {
    let mut d = page(false);
    d.r = Offscreen::new(900.0, 400.0, 1.0).unwrap();
    d.frame();
    d.frame();
    let sizes = sizes(&d);
    let scale = 890.0 / 590.0;
    for (size, base) in sizes.iter().zip([120.0, 240.0, 230.0]) {
        assert!((size - base * scale).abs() < 0.05, "{sizes:?}");
    }
    let [_, _, b, _, c] = places(&d);
    let scale = f64::from(scale);
    assert!((b.0 - (120.0 * scale + 5.0)).abs() < 1.0, "{b:?}");
    assert!((c.0 - (360.0 * scale + 10.0)).abs() < 1.0, "{c:?}");
}

#[test]
fn vertical_panels_stack() {
    let d = page(true);
    let [a, bar, b, bar2, c] = places(&d);
    assert_eq!(
        (a.1, bar.1, b.1, bar2.1, c.1),
        (0.0, 120.0, 125.0, 285.0, 290.0)
    );
    assert_eq!((bar.0, bar2.0), (0.0, 0.0));
    assert_eq!(sizes(&d), vec![120.0, 160.0, 110.0]);
}

#[test]
fn a_vertical_divider_follows_the_pointer() {
    let mut d = page(true);
    let bar = center(&dividers(&d)[0]);
    d.ctx.input.pointer = Some(bar);
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    for step in 1..=4 {
        d.ctx.input.pointer = Some((bar.0, bar.1 + step as f32 * 10.0));
        d.frame();
        let sizes = sizes(&d);
        let want = 120.0 + step as f32 * 10.0;
        assert!((sizes[0] - want).abs() < 0.01, "step {step}: {sizes:?}");
    }
    (d.ctx.input.released, d.ctx.input.down) = (true, false);
    d.frame();
    d.frame();
    assert_eq!(sizes(&d), vec![160.0, 120.0, 110.0]);
}

#[test]
fn dragging_a_divider_resizes_its_neighbors() {
    let mut d = page(false);
    let drag = |d: &mut Driver<Page>, x: f32| {
        let bar = center(&d.first(Role::Splitter));
        d.ctx.input.pointer = Some(bar);
        (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
        d.frame();
        d.ctx.input.pointer = Some((x, bar.1));
        d.frame();
        (d.ctx.input.released, d.ctx.input.down) = (true, false);
        d.frame();
        d.frame();
    };
    drag(&mut d, 222.5);
    assert_eq!(sizes(&d), vec![220.0, 140.0, 230.0]);
    let [_, bar, b, _, c] = places(&d);
    assert_eq!((bar.0, b.0, c.0), (220.0, 225.0, 370.0));

    // The limits of both neighbors hold.
    drag(&mut d, 10.0);
    assert_eq!(sizes(&d), vec![80.0, 280.0, 230.0]);
    drag(&mut d, 590.0);
    assert_eq!(sizes(&d), vec![260.0, 100.0, 230.0]);
}

#[test]
fn a_divider_follows_the_pointer_step_by_step() {
    let mut d = page(false);
    let bar = center(&dividers(&d)[0]);
    d.ctx.input.pointer = Some(bar);
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    assert_eq!(d.app.response.as_ref().unwrap().resizing, Some(0));
    for step in 1..=8 {
        d.ctx.input.pointer = Some((bar.0 + step as f32 * 10.0, bar.1));
        d.frame();
        let sizes = sizes(&d);
        let want = 120.0 + step as f32 * 10.0;
        assert!((sizes[0] - want).abs() < 0.01, "step {step}: {sizes:?}");
        assert_eq!(d.app.response.as_ref().unwrap().resizing, Some(0));
    }
    for _ in 0..4 {
        d.frame();
    }
    assert_eq!(sizes(&d), vec![200.0, 160.0, 230.0], "still while held");
    (d.ctx.input.released, d.ctx.input.down) = (true, false);
    d.frame();
    d.frame();
    assert_eq!(sizes(&d), vec![200.0, 160.0, 230.0]);
    assert_eq!(d.app.response.as_ref().unwrap().resizing, None);
}

#[test]
fn the_second_divider_follows_the_pointer_too() {
    let mut d = page(false);
    let bar = center(&dividers(&d)[1]);
    d.ctx.input.pointer = Some(bar);
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    for step in 1..=6 {
        d.ctx.input.pointer = Some((bar.0 - step as f32 * 10.0, bar.1));
        d.frame();
        let sizes = sizes(&d);
        let want = 240.0 - step as f32 * 10.0;
        assert!((sizes[1] - want).abs() < 0.01, "step {step}: {sizes:?}");
        assert!((sizes[0] - 120.0).abs() < 0.01, "the first panel stays");
    }
    assert_eq!(sizes(&d), vec![120.0, 180.0, 290.0]);
}

#[test]
fn a_panel_marked_not_resizable_keeps_its_divider_still() {
    let mut d = Driver::with_size(
        Page {
            vertical: false,
            resizable: false,
            response: None,
        },
        600.0,
        400.0,
    );
    let bar = center(&d.first(Role::Splitter));
    d.ctx.input.pointer = Some(bar);
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    d.ctx.input.pointer = Some((400.0, bar.1));
    d.frame();
    assert_eq!(
        d.app.response.as_ref().unwrap().resizing,
        None,
        "a disabled divider is not being dragged"
    );
    (d.ctx.input.released, d.ctx.input.down) = (true, false);
    d.frame();
    d.frame();
    assert_eq!(sizes(&d), vec![120.0, 240.0, 230.0]);
    assert_eq!(d.app.response.as_ref().unwrap().resizing, None);
    d.key(Key::Right);
    assert_eq!(sizes(&d), vec![120.0, 240.0, 230.0]);

    // The panel in the middle disables the divider on its other side too.
    let second = center(&dividers(&d)[1]);
    d.ctx.input.pointer = Some(second);
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    d.ctx.input.pointer = Some((second.0 - 100.0, second.1));
    d.frame();
    assert_eq!(d.app.response.as_ref().unwrap().resizing, None);
    (d.ctx.input.released, d.ctx.input.down) = (true, false);
    d.frame();
    d.frame();
    assert_eq!(sizes(&d), vec![120.0, 240.0, 230.0]);
}

/// The line is drawn across the divider's grab area, and the ring only from the keyboard.
#[test]
fn a_divider_draws_a_line_and_a_focus_ring() {
    let mut d = page(false);
    let at = |d: &Driver<Page>, x: usize| {
        let image = d.r.snapshot();
        image.pixels[(200 * image.width) as usize + x]
    };
    assert_ne!(at(&d, 122), at(&d, 100), "the line shows");
    let plain = at(&d, 120);
    d.click_at(center(&d.first(Role::Splitter)));
    d.ctx.input.pointer = Some((500.0, 300.0));
    d.frame();
    assert_eq!(at(&d, 120), plain, "no ring after a click");
    let mut d = page(false);
    d.key(Key::Tab);
    d.key(Key::Tab);
    assert_ne!(at(&d, 120), plain);
}

#[test]
fn the_keyboard_moves_a_focused_divider() {
    let mut d = page(false);
    d.key(Key::Tab);
    d.key(Key::Tab);
    d.key(Key::Right);
    assert_eq!(sizes(&d), vec![136.0, 224.0, 230.0]);
    d.key(Key::Left);
    assert_eq!(sizes(&d), vec![120.0, 240.0, 230.0]);
    d.key(Key::Home);
    assert_eq!(sizes(&d), vec![80.0, 280.0, 230.0]);
    d.key(Key::End);
    assert_eq!(sizes(&d), vec![260.0, 100.0, 230.0]);
}

struct Bounded {
    response: Option<SplitterResponse>,
}

impl App for Bounded {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let split = ui
            .splitter()
            .panel(SplitterPanel::new().size(200).max_percent(20.0), |ui| {
                ui.button("Wide");
            })
            .panel(SplitterPanel::new(), |ui| {
                ui.button("Rest");
            });
        self.response = Some(split.end());
    }
}

#[test]
fn percentage_limits_resolve_against_the_splitter() {
    let mut d = Driver::with_size(Bounded { response: None }, 600.0, 300.0);
    let sizes = |d: &Driver<Bounded>| d.app.response.as_ref().unwrap().sizes.clone();
    let close = |sizes: &[f32]| (sizes[0] - 120.0).abs() < 0.01 && (sizes[1] - 475.0).abs() < 0.01;
    assert!(close(&sizes(&d)), "{:?}", sizes(&d));
    let bar = center(&d.first(Role::Splitter));
    d.ctx.input.pointer = Some(bar);
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    d.ctx.input.pointer = Some((500.0, bar.1));
    d.frame();
    (d.ctx.input.released, d.ctx.input.down) = (true, false);
    d.frame();
    d.frame();
    assert!(close(&sizes(&d)), "{:?}", sizes(&d));
}

struct Controlled {
    sizes: [f32; 2],
    response: Option<SplitterResponse>,
}

impl App for Controlled {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let split = ui
            .splitter()
            .sizes(&self.sizes)
            .panel(SplitterPanel::new(), |ui| {
                ui.button("Fixed");
            })
            .panel(SplitterPanel::new(), |ui| {
                ui.button("Fill");
            })
            .end();
        if split.changed {
            self.sizes.copy_from_slice(&split.sizes[..2]);
        }
        self.response = Some(split);
    }
}

#[test]
fn controlled_sizes_are_read_every_frame_and_reported_back() {
    let mut d = Driver::with_size(
        Controlled {
            sizes: [180.0, Splitter::FILL],
            response: None,
        },
        600.0,
        300.0,
    );
    let sizes = |d: &Driver<Controlled>| d.app.response.as_ref().unwrap().sizes.clone();
    assert_eq!(sizes(&d), vec![180.0, 415.0], "FILL takes the rest");
    d.app.sizes = [300.0, Splitter::FILL];
    d.frame();
    d.frame();
    assert_eq!(sizes(&d), vec![300.0, 295.0]);

    let bar = center(&d.first(Role::Splitter));
    d.ctx.input.pointer = Some(bar);
    (d.ctx.input.pressed, d.ctx.input.down) = (true, true);
    d.frame();
    d.ctx.input.pointer = Some((bar.0 + 100.0, bar.1));
    d.frame();
    (d.ctx.input.released, d.ctx.input.down) = (true, false);
    d.frame();
    d.frame();
    assert_eq!(d.app.sizes, [400.0, 195.0]);
    assert_eq!(sizes(&d), vec![400.0, 195.0]);
}

#[test]
fn a_controlled_panel_at_zero_stays_there() {
    let mut d = Driver::with_size(
        Controlled {
            sizes: [0.0, 595.0],
            response: None,
        },
        600.0,
        300.0,
    );
    let sizes = |d: &Driver<Controlled>| d.app.response.as_ref().unwrap().sizes.clone();
    assert_eq!(sizes(&d), vec![0.0, 595.0]);
    d.r = Offscreen::new(900.0, 300.0, 1.0).unwrap();
    d.frame();
    d.frame();
    assert_eq!(sizes(&d), vec![0.0, 895.0], "zero is not FILL");
}

struct Capped {
    response: Option<SplitterResponse>,
}

impl App for Capped {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let split = ui
            .splitter()
            .sizes(&[Splitter::FILL, 100.0])
            .panel(SplitterPanel::new().max(300), |ui| {
                ui.button("Capped");
            })
            .panel(SplitterPanel::new(), |ui| {
                ui.button("Fixed");
            });
        self.response = Some(split.end());
    }
}

#[test]
fn a_fill_panel_capped_by_its_max_leaves_the_room_empty() {
    let d = Driver::with_size(Capped { response: None }, 600.0, 300.0);
    assert_eq!(
        d.app.response.as_ref().unwrap().sizes,
        vec![300.0, 100.0],
        "the response matches what was laid out"
    );
    let capped = d.node(Role::Button, "Capped").bounds().unwrap();
    let fixed = d.node(Role::Button, "Fixed").bounds().unwrap();
    assert_eq!((capped.x0, fixed.x0), (0.0, 305.0));
}

struct Nested {
    inner: Option<SplitterResponse>,
    outer: Option<SplitterResponse>,
}

impl App for Nested {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let split = ui
            .splitter()
            .panel(SplitterPanel::new().size(200), |ui| {
                ui.button("Outside");
            })
            .panel(SplitterPanel::new(), |ui| {
                let inner = ui
                    .splitter()
                    .panel(SplitterPanel::new().size(100), |ui| {
                        ui.button("First");
                    })
                    .panel(SplitterPanel::new(), |ui| {
                        ui.button("Second");
                    });
                self.inner = Some(inner.end());
            });
        self.outer = Some(split.end());
    }
}

#[test]
fn splitters_nest_inside_a_panel() {
    let d = Driver::with_size(
        Nested {
            inner: None,
            outer: None,
        },
        600.0,
        300.0,
    );
    let outside = d.node(Role::Button, "Outside").bounds().unwrap();
    let first = d.node(Role::Button, "First").bounds().unwrap();
    let second = d.node(Role::Button, "Second").bounds().unwrap();
    assert_eq!(outside.x0, 0.0);
    assert_eq!(first.x0, 205.0);
    assert_eq!(second.x0, 310.0);
    assert_eq!(d.app.inner.as_ref().unwrap().sizes, vec![100.0, 290.0]);
    assert_eq!(d.app.outer.as_ref().unwrap().sizes, vec![200.0, 395.0]);
}

/// Left beside Top and Bottom, as in the complex combination of a splitter library.
struct Complex {
    outer: Option<SplitterResponse>,
    inner: Option<SplitterResponse>,
}

impl App for Complex {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let outer = ui
            .splitter()
            .panel(SplitterPanel::new().size(200).min(100), |ui| {
                ui.button("Left");
            })
            .panel(SplitterPanel::new(), |ui| {
                let inner = ui
                    .splitter()
                    .vertical()
                    .panel(SplitterPanel::new().size(120).min(60), |ui| {
                        ui.button("Top");
                    })
                    .panel(SplitterPanel::new(), |ui| {
                        ui.button("Bottom");
                    });
                self.inner = Some(inner.end());
            });
        self.outer = Some(outer.end());
    }
}

#[test]
fn a_vertical_split_nests_in_a_panel_of_a_horizontal_one() {
    let mut d = Driver::with_size(
        Complex {
            outer: None,
            inner: None,
        },
        600.0,
        400.0,
    );
    let at = |label| {
        let b = d.node(Role::Button, label).bounds().unwrap();
        (b.x0, b.y0)
    };
    assert_eq!(at("Left"), (0.0, 0.0));
    assert_eq!(at("Top"), (205.0, 0.0));
    assert_eq!(at("Bottom"), (205.0, 125.0));
    assert_eq!(d.app.outer.as_ref().unwrap().sizes, vec![200.0, 395.0]);
    assert_eq!(d.app.inner.as_ref().unwrap().sizes, vec![120.0, 275.0]);

    let bars_now = bars(&d);
    let wide = |n: &&Node| {
        let b = n.bounds().unwrap();
        b.x1 - b.x0 < b.y1 - b.y0
    };
    let outer = center((bars_now.iter()).find(wide).unwrap());
    drag(&mut d, outer, (outer.0 + 100.0, outer.1));
    assert_eq!(d.app.outer.as_ref().unwrap().sizes, vec![300.0, 295.0]);
    assert_eq!(d.app.inner.as_ref().unwrap().sizes, vec![120.0, 275.0]);
    let at = |label| {
        let b = d.node(Role::Button, label).bounds().unwrap();
        (b.x0, b.y0)
    };
    assert_eq!(at("Top"), (305.0, 0.0));
    assert_eq!(at("Bottom"), (305.0, 125.0));

    let bars_now = bars(&d);
    let flat = |n: &&Node| {
        let b = n.bounds().unwrap();
        b.x1 - b.x0 > b.y1 - b.y0
    };
    let inner = center((bars_now.iter()).find(flat).unwrap());
    drag(&mut d, inner, (inner.0, inner.1 + 50.0));
    assert_eq!(d.app.inner.as_ref().unwrap().sizes, vec![170.0, 225.0]);
    assert_eq!(d.app.outer.as_ref().unwrap().sizes, vec![300.0, 295.0]);
    let at = |label| {
        let b = d.node(Role::Button, label).bounds().unwrap();
        (b.x0, b.y0)
    };
    assert_eq!(at("Bottom"), (305.0, 175.0));
}

struct Changing {
    three: bool,
    response: Option<SplitterResponse>,
}

impl App for Changing {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let mut split = ui
            .splitter()
            .panel(SplitterPanel::new().size(100), |ui| {
                ui.button("One");
            })
            .panel(SplitterPanel::new(), |ui| {
                ui.button("Two");
            });
        if self.three {
            split = split.panel(SplitterPanel::new(), |ui| {
                ui.button("Three");
            });
        }
        self.response = Some(split.end());
    }
}

#[test]
fn panels_can_come_and_go() {
    let mut d = Driver::with_size(
        Changing {
            three: false,
            response: None,
        },
        600.0,
        300.0,
    );
    assert_eq!(d.app.response.as_ref().unwrap().sizes, vec![100.0, 495.0]);
    d.app.three = true;
    d.frame();
    assert_eq!(
        d.app.response.as_ref().unwrap().sizes,
        vec![100.0, 245.0, 245.0]
    );
    let two = d.node(Role::Button, "Two").bounds().unwrap();
    let three = d.node(Role::Button, "Three").bounds().unwrap();
    assert_eq!((two.x0, three.x0), (105.0, 355.0));
    d.app.three = false;
    d.frame();
    assert_eq!(d.app.response.as_ref().unwrap().sizes, vec![100.0, 495.0]);
}
