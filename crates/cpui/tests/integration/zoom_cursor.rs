//! Interface zoom and cursor icon shapes.

use crate::common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Context, CursorIcon, Options, Theme, Ui};

#[derive(Default)]
struct ZoomApp {
    logical: (f32, f32),
    zoom: f32,
    clicks: u32,
    pending_zoom: Option<f32>,
}

impl App for ZoomApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if let Some(zoom) = self.pending_zoom.take() {
            ui.set_zoom(zoom);
        }
        self.zoom = ui.zoom();
        self.logical = ui.window_size();
        ui.column().p(10).children(|ui| {
            if ui.button("Click").clicked() {
                self.clicks += 1;
            }
        });
    }
}

#[test]
fn set_zoom_scales_logical_size_accessibility_and_pointer_hit_testing() {
    let mut d = Driver::with_size(ZoomApp::default(), 400.0, 300.0);
    assert_eq!(d.app.zoom, 1.0);
    assert_eq!(d.app.logical, (400.0, 300.0));

    // Zoom to 2x: physical size stays 400x300 so logical size halves to 200x150.
    d.app.pending_zoom = Some(2.0);
    d.frame();
    assert_eq!(d.app.zoom, 2.0);
    assert_eq!(d.ctx.zoom(), 2.0);
    assert_eq!(d.app.logical, (200.0, 150.0));

    // Accessibility root transform reflects the combined display + zoom scale.
    let tree = d.ctx.accessibility();
    let root = tree
        .nodes
        .iter()
        .find(|(id, _)| *id == tree.tree.as_ref().unwrap().root)
        .unwrap();
    let transform = root.1.transform().expect("root has scale transform");
    assert_eq!(transform.as_coeffs(), [2.0, 0.0, 0.0, 2.0, 0.0, 0.0]);

    // Clicking the button in zoomed logical coordinates works.
    d.click(Role::Button, "Click");
    assert_eq!(d.app.clicks, 1);

    // Invalid zoom falls back to 1.0.
    for bad in [0.0, -1.5, f32::NAN, f32::INFINITY] {
        d.app.pending_zoom = Some(bad);
        d.frame();
        assert_eq!(d.app.zoom, 1.0);
        assert_eq!(d.app.logical, (400.0, 300.0));
    }
}

#[test]
fn options_and_context_sanitize_zoom() {
    assert_eq!(Options::default().zoom, 1.0);
    assert_eq!(Options::new("App").zoom(1.5).zoom, 1.5);
    assert_eq!(Options::new("App").zoom(0.0).zoom, 1.0);
    assert_eq!(Options::new("App").zoom(-2.0).zoom, 1.0);
    assert_eq!(Options::new("App").zoom(f32::NAN).zoom, 1.0);

    let mut ctx = Context::new(Theme::light());
    ctx.set_zoom(1.25);
    assert_eq!(ctx.zoom(), 1.25);
    ctx.set_zoom(f32::NEG_INFINITY);
    assert_eq!(ctx.zoom(), 1.0);
}

struct CursorApp(CursorIcon);

impl App for CursorApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.set_cursor(self.0);
    }
}

#[test]
fn all_cursor_icons_round_trip_through_frame_output() {
    let cursors = [
        CursorIcon::Default,
        CursorIcon::Pointer,
        CursorIcon::Text,
        CursorIcon::VerticalText,
        CursorIcon::Grab,
        CursorIcon::Grabbing,
        CursorIcon::ResizeHorizontal,
        CursorIcon::ResizeVertical,
        CursorIcon::ResizeNwse,
        CursorIcon::ResizeNesw,
        CursorIcon::ResizeColumn,
        CursorIcon::ResizeRow,
        CursorIcon::Move,
        CursorIcon::AllScroll,
        CursorIcon::Crosshair,
        CursorIcon::Cell,
        CursorIcon::Progress,
        CursorIcon::Wait,
        CursorIcon::Copy,
        CursorIcon::Alias,
        CursorIcon::ContextMenu,
        CursorIcon::Help,
        CursorIcon::ZoomIn,
        CursorIcon::ZoomOut,
        CursorIcon::NotAllowed,
    ];
    let mut d = Driver::new(CursorApp(CursorIcon::Default));
    for cursor in cursors {
        d.app.0 = cursor;
        let out = d.frame();
        assert_eq!(out.cursor, cursor);
    }
}
