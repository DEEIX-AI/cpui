//! Subtree 2D scale and translate transforms: layout, painting, partial redraws, pointer
//! interaction, drags, focus, scrolling, popups, IME and accessibility.

use crate::common::{rect_center, sized, window};
use cpui::accesskit::Role;
use cpui::{App, Color, Context, CursorIcon, Key, Offscreen, Rect, Theme, Ui};

fn pixel(snap: &cpui::Snapshot, x: u32, y: u32) -> u32 {
    snap.pixels[(y * snap.width + x) as usize]
}

fn color_rgb(c: Color) -> u32 {
    let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    (ch(c.r) << 16) | (ch(c.g) << 8) | ch(c.b)
}

fn dark_bounds(snap: &cpui::Snapshot) -> Option<(u32, u32, u32, u32)> {
    let mut bounds: Option<(u32, u32, u32, u32)> = None;
    for y in 0..snap.height {
        for x in 0..snap.width {
            let p = pixel(snap, x, y);
            let r = (p >> 16) & 0xff;
            let g = (p >> 8) & 0xff;
            let b = p & 0xff;
            if r < 0xd0 || g < 0xd0 || b < 0xd0 {
                bounds = Some(match bounds {
                    Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                    None => (x, y, x, y),
                });
            }
        }
    }
    bounds
}

#[test]
fn scaled_and_translated_painting_matches_transformed_bounds() {
    struct BoxApp {
        scale: f32,
        pan: (f32, f32),
        fill: Color,
    }
    impl App for BoxApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.stack()
                .fill()
                .overflow_hidden()
                .scale(self.scale)
                .translate(self.pan.0, self.pan.1)
                .children(|ui| {
                    ui.row()
                        .absolute()
                        .left(20)
                        .top(10)
                        .size(80, 40)
                        .bg(self.fill)
                        .children(|_| {});
                });
        }
    }

    let fill = Color::hex(0x2563eb);
    let mut harness = sized(
        BoxApp {
            scale: 0.5,
            pan: (50.0, 30.0),
            fill,
        },
        300.0,
        200.0,
    );
    let snap = harness.snapshot();
    let expected = color_rgb(fill);
    // Local (20, 10, 80, 40) at scale 0.5 + pan (50, 30) -> window (60, 35, 40, 20).
    assert_eq!(pixel(snap, 70, 45) & 0x00ff_ffff, expected);
    assert_eq!(pixel(snap, 99, 54) & 0x00ff_ffff, expected);
    // Outside transformed box (and at old unscaled coords) stays background.
    assert_ne!(pixel(snap, 58, 45) & 0x00ff_ffff, expected);
    assert_ne!(pixel(snap, 102, 45) & 0x00ff_ffff, expected);
    assert_ne!(pixel(snap, 30, 20) & 0x00ff_ffff, expected);

    // Zoom to 2x and pan so part is clipped at the viewport's right edge.
    harness.app.scale = 2.0;
    harness.app.pan = (220.0, 10.0);
    harness.frame();
    let snap = harness.snapshot();
    // Local x=20..100 -> window x=260..420, clipped at viewport width 300.
    // Local y=10..50 -> window y=30..110.
    assert_eq!(pixel(snap, 265, 50) & 0x00ff_ffff, expected);
    assert_eq!(pixel(snap, 299, 105) & 0x00ff_ffff, expected);
    assert_ne!(pixel(snap, 70, 45) & 0x00ff_ffff, expected);
}

#[test]
fn text_is_rasterized_at_the_scaled_size() {
    struct LabelApp(f32);
    impl App for LabelApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().p(16).scale(self.0).children(|ui| {
                ui.text("HELLO").text_size(16);
            });
        }
    }

    let h_half = sized(LabelApp(0.5), 300.0, 120.0);
    let h_one = sized(LabelApp(1.0), 300.0, 120.0);
    let h_two = sized(LabelApp(2.0), 300.0, 120.0);

    let size_of = |snap: &cpui::Snapshot| {
        let (x0, y0, x1, y1) = dark_bounds(snap).expect("text should draw ink");
        (x1 - x0 + 1, y1 - y0 + 1)
    };
    let (w_half, hh_half) = size_of(h_half.snapshot());
    let (w_one, hh_one) = size_of(h_one.snapshot());
    let (w_two, hh_two) = size_of(h_two.snapshot());

    assert!(
        w_half < w_one && w_one < w_two,
        "text width should grow with scale: {w_half} < {w_one} < {w_two}"
    );
    assert!(
        hh_half < hh_one && hh_one < hh_two,
        "text height should grow with scale: {hh_half} < {hh_one} < {hh_two}"
    );
    let ratio_up = w_two as f32 / w_one as f32;
    let ratio_down = w_one as f32 / w_half as f32;
    assert!((1.7..=2.3).contains(&ratio_up), "2x ratio={ratio_up}");
    assert!((1.7..=2.3).contains(&ratio_down), "0.5x ratio={ratio_down}");
}

#[test]
fn partial_redraws_during_zoom_and_pan_match_full_frames() {
    struct Graph {
        scale: f32,
        pan: (f32, f32),
        value: f32,
    }
    impl App for Graph {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.stack()
                .fill()
                .overflow_hidden()
                .scale(self.scale)
                .translate(self.pan.0, self.pan.1)
                .children(|ui| {
                    ui.card().absolute().left(20).top(20).w(180).children(|ui| {
                        ui.heading("Node");
                        ui.slider(&mut self.value, 0.0..=1.0);
                        ui.row().h(24).rounded_md().overflow_hidden().bg_muted().children(|ui| {
                            ui.button("Apply").primary();
                        });
                    });
                });
        }
    }

    let steps = [
        (1.0, (0.0, 0.0), 0.25),
        (0.5, (40.0, 30.0), 0.25),
        (0.5, (85.5, 12.25), 0.6),
        (1.75, (-10.0, 5.0), 0.9),
        (0.25, (100.0, 60.0), 0.1),
    ];
    let theme = Theme {
        motion: 0.0,
        ..Theme::light()
    };
    let mut target = Offscreen::with_fonts(400.0, 300.0, 1.0, &cpui_test::fonts()).unwrap();
    let mut ctx = Context::new(theme);
    let mut app = Graph {
        scale: 1.0,
        pan: (0.0, 0.0),
        value: 0.25,
    };

    for (scale, pan, value) in steps {
        (app.scale, app.pan, app.value) = (scale, pan, value);
        ctx.frame(&mut target, &mut app);

        let mut fresh_target =
            Offscreen::with_fonts(400.0, 300.0, 1.0, &cpui_test::fonts()).unwrap();
        let mut fresh_ctx = Context::new(theme);
        let mut fresh_app = Graph { scale, pan, value };
        fresh_ctx.frame(&mut fresh_target, &mut fresh_app);

        assert_eq!(
            target.snapshot().pixels,
            fresh_target.snapshot().pixels,
            "partial frame must match full frame at scale={scale}, pan={pan:?}"
        );
    }
}

#[test]
fn pointer_hit_testing_hover_and_clicks_follow_scale_and_translate() {
    #[derive(Default)]
    struct ClickApp {
        scale: f32,
        pan: (f32, f32),
        clicks: u32,
        hovered: bool,
        button_rect: Rect,
    }
    impl App for ClickApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.stack()
                .fill()
                .overflow_hidden()
                .scale(self.scale)
                .translate(self.pan.0, self.pan.1)
                .children(|ui| {
                    ui.column().absolute().left(40).top(20).children(|ui| {
                        let btn = ui.button("Trigger").w(120).response();
                        self.button_rect = btn.rect();
                        self.hovered = btn.hovered();
                        if btn.clicked() {
                            self.clicks += 1;
                        }
                    });
                });
        }
    }

    let mut harness = window(ClickApp {
        scale: 0.5,
        pan: (100.0, 60.0),
        ..Default::default()
    });
    // Button is at local (40, 20), width 120 -> window (120, 70), width 60.
    let rect = harness.app.button_rect;
    assert!((rect.x - 120.0).abs() < 0.5, "rect={rect:?}");
    assert!((rect.y - 70.0).abs() < 0.5, "rect={rect:?}");
    assert!((rect.w - 60.0).abs() < 0.5, "rect={rect:?}");

    // Clicking at the old unscaled location (60, 30) must NOT hit.
    harness.click_at((60.0, 30.0));
    assert_eq!(harness.app.clicks, 0);

    // Hovering at the transformed center hovers the button.
    let (cx, cy) = rect_center(rect);
    harness.move_to((cx, cy));
    assert!(harness.app.hovered);

    // Clicking through accessibility (cpui-test uses AccessKit bounds) hits the scaled button.
    harness.click(Role::Button, "Trigger");
    assert_eq!(harness.app.clicks, 1);

    // Works at 25% and 200% too.
    for (scale, pan) in [(0.25, (150.0, 120.0)), (2.0, (-40.0, 10.0))] {
        harness.app.scale = scale;
        harness.app.pan = pan;
        harness.frame();
        let before = harness.app.clicks;
        harness.click(Role::Button, "Trigger");
        assert_eq!(harness.app.clicks, before + 1, "scale={scale}");
    }
}

#[test]
fn slider_text_input_ime_and_cursor_work_inside_transformed_subtree() {
    struct NodeApp {
        scale: f32,
        pan: (f32, f32),
        gain: f32,
        name: String,
        slider_rect: Rect,
        input_rect: Rect,
    }
    impl App for NodeApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.stack()
                .fill()
                .overflow_hidden()
                .scale(self.scale)
                .translate(self.pan.0, self.pan.1)
                .children(|ui| {
                    ui.card().absolute().left(20).top(20).w(200).gap(8).children(|ui| {
                        self.slider_rect =
                            ui.slider(&mut self.gain, 0.0..=100.0).w(160).response().rect();
                        self.input_rect = ui
                            .text_input(&mut self.name)
                            .w(160)
                            .placeholder("Label")
                            .response()
                            .rect();
                    });
                });
        }
    }

    let mut harness = sized(
        NodeApp {
            scale: 0.5,
            pan: (60.0, 40.0),
            gain: 0.0,
            name: String::from("abc"),
            slider_rect: Rect::default(),
            input_rect: Rect::default(),
        },
        400.0,
        300.0,
    );

    // Drag slider from left edge to middle, then right edge in transformed window coordinates.
    let sr = harness.app.slider_rect;
    assert!((sr.w - 80.0).abs() < 0.5, "160 local * 0.5 = 80: {sr:?}");
    let sy = sr.y + sr.h / 2.0;
    harness.drag_at((sr.x + 2.0, sy), (sr.x + sr.w / 2.0, sy));
    assert!(
        (harness.app.gain - 50.0).abs() < 6.0,
        "midpoint drag should set ~50, got {}",
        harness.app.gain
    );
    harness.drag_at((sr.x + sr.w / 2.0, sy), (sr.right() - 1.0, sy));
    assert!(
        harness.app.gain > 95.0,
        "right-edge drag should reach ~100, got {}",
        harness.app.gain
    );

    // Hovering text input sets I-beam cursor; clicking focuses, types and sets transformed IME.
    let ir = harness.app.input_rect;
    let out = harness.move_to((ir.x + ir.w / 2.0, ir.y + ir.h / 2.0));
    assert_eq!(out.cursor, CursorIcon::Text);

    let out = harness.click_at((ir.right() - 4.0, ir.y + ir.h / 2.0));
    assert!(out.ime, "text input should enable IME");
    let ime = out.ime_area.expect("focused input should report IME area");
    assert!(
        ime.x >= ir.x && ime.x <= ir.right() && ime.y >= ir.y && ime.y <= ir.bottom(),
        "IME area {ime:?} should fall inside transformed input rect {ir:?}"
    );
    harness.type_text("!");
    assert_eq!(harness.app.name, "abc!");
}

#[test]
fn drag_and_drop_and_track_pointer_work_inside_transformed_subtree() {
    #[derive(Default)]
    struct DragApp {
        source: Rect,
        target: Rect,
        area: Rect,
        dropped: Option<u32>,
        moves: u32,
    }
    impl App for DragApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.stack().fill().scale(0.5).translate(40.0, 20.0).children(|ui| {
                ui.row().absolute().left(20).top(20).gap(40).children(|ui| {
                    let src = ui.button("Source").w(100).response();
                    self.source = src.rect();
                    ui.drag_source(&src, || 7_u32);
                    let dst = ui.button("Target").w(100).response();
                    self.target = dst.rect();
                    if let Some(v) = ui.drop_target::<u32>(&dst).drop() {
                        self.dropped = Some(v);
                    }
                    let canvas = ui.canvas(100, 40).track_pointer().paint(|_| {});
                    self.area = canvas.rect();
                    if canvas.hovered() {
                        self.moves += 1;
                        ui.set_cursor(CursorIcon::Crosshair);
                    }
                });
            });
        }
    }

    let mut harness = window(DragApp::default());
    let src = rect_center(harness.app.source);
    let dst = rect_center(harness.app.target);
    harness.drag_at(src, dst);
    assert_eq!(harness.app.dropped, Some(7));

    let area = harness.app.area;
    let out = harness.move_to((area.x + 10.0, area.y + 10.0));
    assert_eq!(out.cursor, CursorIcon::Crosshair);
    harness.ctx.input.pointer = Some((area.x + 15.0, area.y + 10.0));
    assert!(
        harness.ctx.pointer_moved(),
        "track_pointer inside transformed canvas should request frames on motion"
    );
}

#[test]
fn keyboard_focus_and_scrolling_work_inside_transformed_subtree() {
    #[derive(Default)]
    struct ScrollNodeApp {
        scale: f32,
        clicked: Option<usize>,
        scroll_rect: Rect,
    }
    impl App for ScrollNodeApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.stack()
                .fill()
                .overflow_hidden()
                .scale(self.scale)
                .translate(30.0, 20.0)
                .children(|ui| {
                    ui.column().absolute().left(10).top(10).w(180).gap(8).children(|ui| {
                        let (_, area) =
                            ui.scroll().w(180).h(120).gap(4).children_with_response(|ui| {
                                for i in 0..12 {
                                    if ui.button(format!("Item {i}")).w_fill().clicked() {
                                        self.clicked = Some(i);
                                    }
                                }
                            });
                        self.scroll_rect = area.rect();
                    });
                });
        }
    }

    let mut harness = sized(
        ScrollNodeApp {
            scale: 0.5,
            ..Default::default()
        },
        400.0,
        300.0,
    );
    let sr = harness.app.scroll_rect;
    assert!(
        (sr.w - 90.0).abs() < 0.5 && (sr.h - 60.0).abs() < 0.5,
        "sr={sr:?}"
    );

    // Tab navigates focus into the scaled scroll area and scrolls hidden items into view.
    for _ in 0..8 {
        harness.key(Key::Tab);
    }
    harness.key(Key::Enter);
    assert_eq!(harness.app.clicked, Some(7));

    // Wheel over the scaled scroll area scrolls it.
    let before = harness.get(Role::Button, "Item 0").rect().y;
    harness.scroll_at((sr.x + sr.w / 2.0, sr.y + sr.h / 2.0), 0.0, -80.0);
    let after = harness.get(Role::Button, "Item 0").rect().y;
    assert!(
        after > before,
        "scrolling up should move items down: before={before}, after={after}"
    );
}

#[test]
fn popups_open_in_window_coordinates_anchored_to_transformed_triggers() {
    #[derive(Default)]
    struct PopupApp {
        trigger_rect: Rect,
        open: bool,
    }
    impl App for PopupApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.stack().fill().scale(0.5).translate(100.0, 50.0).children(|ui| {
                ui.column().absolute().left(40).top(20).children(|ui| {
                    let btn = ui.button("Options").w(120).response();
                    self.trigger_rect = btn.rect();
                    if btn.clicked() {
                        self.open = !self.open;
                    }
                    if self.open {
                        ui.popover(&btn).children(|ui| {
                            ui.button("Choice").w(100);
                        });
                    }
                });
            });
        }
    }

    let mut harness = window(PopupApp::default());
    harness.click(Role::Button, "Options");
    assert!(harness.app.open);

    let trigger = harness.app.trigger_rect;
    let choice = harness.get(Role::Button, "Choice").rect();
    // Popup is unscaled (Choice keeps full 100px width) and opens below the transformed trigger.
    assert!(
        (choice.w - 100.0).abs() < 1.0,
        "popup should be unscaled: {choice:?}"
    );
    assert!(
        choice.y >= trigger.bottom(),
        "popup {choice:?} should anchor below transformed trigger {trigger:?}"
    );
    assert!(
        (choice.x - trigger.x).abs() < 20.0,
        "popup {choice:?} should align horizontally with transformed trigger {trigger:?}"
    );
}

#[test]
fn nested_transforms_and_scroll_outer_compose() {
    #[derive(Default)]
    struct NestedApp {
        clicks: u32,
        btn_rect: Rect,
    }
    impl App for NestedApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.scroll().fill().children(|ui| {
                ui.column().scale(0.5).translate(20.0, 10.0).children(|ui| {
                    ui.column().scale(2.0).translate(10.0, 4.0).children(|ui| {
                        let btn = ui.button("Deep").w(80).response();
                        self.btn_rect = btn.rect();
                        if btn.clicked() {
                            self.clicks += 1;
                        }
                    });
                });
            });
        }
    }

    let mut harness = window(NestedApp::default());
    // 0.5 * 2.0 = 1.0 net scale -> 80px width; origin = (20 + 10*0.5, 10 + 4*0.5) = (25, 12).
    let r = harness.app.btn_rect;
    assert!((r.x - 25.0).abs() < 0.5, "r={r:?}");
    assert!((r.y - 12.0).abs() < 0.5, "r={r:?}");
    assert!((r.w - 80.0).abs() < 0.5, "r={r:?}");
    harness.click(Role::Button, "Deep");
    assert_eq!(harness.app.clicks, 1);
}

#[test]
fn non_finite_and_out_of_range_transform_values_are_sanitized() {
    struct EdgeApp {
        scale: f32,
        pan: (f32, f32),
    }
    impl App for EdgeApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().scale(self.scale).translate(self.pan.0, self.pan.1).children(|ui| {
                ui.button("OK").w(100);
            });
        }
    }

    let mut harness = window(EdgeApp {
        scale: f32::NAN,
        pan: (f32::NAN, f32::INFINITY),
    });
    let r = harness.get(Role::Button, "OK").rect();
    assert!((r.w - 100.0).abs() < 0.5, "r={r:?}");
    assert_eq!((r.x, r.y), (0.0, 0.0));

    harness.app.scale = -3.0;
    harness.frame();
    let r = harness.get(Role::Button, "OK").rect();
    assert!((r.w - 100.0).abs() < 0.5, "r={r:?}");

    harness.app.scale = 0.001;
    harness.frame();
    let r = harness.get(Role::Button, "OK").rect();
    assert!((r.w - 5.0).abs() < 0.5, "clamped to 0.05: {r:?}");
}

#[test]
fn rich_text_links_selectable_text_and_custom_area_work_when_transformed() {
    #[derive(Default)]
    struct RichCustomApp {
        link_clicked: bool,
        custom_rect: Rect,
        label_rect: Rect,
    }
    impl App for RichCustomApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.stack().fill().scale(0.5).translate(40.0, 20.0).children(|ui| {
                ui.column().absolute().left(20).top(20).gap(12).children(|ui| {
                    let clicked = ui
                        .rich_text(|t| {
                            t.text("See ");
                            t.link("docs", 1);
                        })
                        .clicked_key();
                    self.link_clicked |= clicked == Some(1);
                    self.label_rect = ui.text("Copy me").selectable().response().rect();
                    self.custom_rect = ui.custom_area(1, 100, 40).response().rect();
                });
            });
        }

        fn paint(&mut self, key: u32, frame: &mut cpui::Frame<'_>, rect: Rect) {
            if key == 1 {
                frame.rect(rect, Color::hex(0x16a34a));
            }
        }
    }

    let mut harness = window(RichCustomApp::default());
    harness.click(Role::Link, "docs");
    assert!(harness.app.link_clicked);

    // Custom area draws at its transformed window coordinates.
    let cr = harness.app.custom_rect;
    assert!(
        (cr.w - 50.0).abs() < 0.5 && (cr.h - 20.0).abs() < 0.5,
        "cr={cr:?}"
    );
    let (cx, cy) = rect_center(cr);
    assert_eq!(
        pixel(harness.snapshot(), cx as u32, cy as u32) & 0x00ff_ffff,
        color_rgb(Color::hex(0x16a34a))
    );

    // Double-clicking selectable text inside the scaled subtree selects and copies the word.
    let lr = harness.app.label_rect;
    let at = (lr.x + 4.0, lr.y + lr.h / 2.0);
    harness.click_at(at);
    harness.click_at(at);
    let out = harness.key(Key::Copy);
    assert_eq!(out.clipboard.as_deref(), Some("Copy"));
}

#[test]
fn scroll_areas_and_overlays_ignore_scale_and_translate_on_themselves() {
    struct IgnoredApp;
    impl App for IgnoredApp {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.scroll().w(200).h(100).scale(0.5).translate(80, 40).children(|ui| {
                ui.button("InsideScroll").w(100);
            });
            ui.overlay(cpui::Place::At(20.0, 140.0))
                .scale(0.5)
                .translate(80, 40)
                .children(|ui| {
                    ui.button("InsideOverlay").w(100);
                });
        }
    }

    let harness = window(IgnoredApp);
    let in_scroll = harness.get(Role::Button, "InsideScroll").rect();
    let in_overlay = harness.get(Role::Button, "InsideOverlay").rect();
    assert!((in_scroll.w - 100.0).abs() < 0.5, "in_scroll={in_scroll:?}");
    assert!(
        (in_overlay.w - 100.0).abs() < 0.5,
        "in_overlay={in_overlay:?}"
    );
}
