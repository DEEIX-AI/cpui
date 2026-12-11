//! Floating panels.

use crate::common::{Driver, center};
use cpui::accesskit::Role;
use cpui::{App, Key, Ui};

struct Page {
    at: (f32, f32),
    size: (f32, f32),
    open: bool,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if !self.open {
            return;
        }
        let panel = ui.floating_panel(&mut self.at).title("Layers").closable();
        let (_, response) = panel.resizable(&mut self.size).children_with_response(|ui| {
            ui.button("Hide");
        });
        self.open = !response.closed();
    }
}

fn page() -> Driver<Page> {
    let app = Page {
        at: (40.0, 30.0),
        size: (200.0, 120.0),
        open: true,
    };
    Driver::with_size(app, 600.0, 400.0)
}

/// Drags from `from` to `to`.
fn drag(d: &mut Driver<Page>, from: (f32, f32), to: (f32, f32)) {
    d.press_at(from);
    d.move_to(to);
    d.release_at(to);
    d.frame();
}

#[test]
fn the_title_bar_moves_the_panel_inside_the_window() {
    let mut d = page();
    let bar = center(&d.first(Role::TitleBar));
    // The bar is taken where it is, so the panel moves by the pointer's distance.
    drag(&mut d, bar, (bar.0 + 100.0, bar.1 + 50.0));
    assert_eq!(d.app.at, (140.0, 80.0));
    let at = d.node(Role::Dialog, "Layers").bounds().unwrap();
    assert_eq!((at.x0, at.y0), (140.0, 80.0));

    let bar = center(&d.first(Role::TitleBar));
    drag(&mut d, bar, (-500.0, 900.0));
    assert_eq!(
        d.app.at,
        (4.0, 400.0 - 4.0 - 120.0),
        "it stays inside the window"
    );

    d.click(Role::Button, "Close");
    assert!(!d.app.open, "the close button tells the app");
}

#[test]
fn the_edges_resize_the_panel_down_to_its_minimum() {
    let mut d = page();
    // The bottom right corner: the size follows the pointer.
    drag(&mut d, (238.0, 148.0), (338.0, 198.0));
    assert_eq!((d.app.at, d.app.size), ((40.0, 30.0), (300.0, 170.0)));

    // The top left corner, taken far in: the opposite corner stays, at the minimum size.
    drag(&mut d, (41.0, 31.0), (900.0, 900.0));
    assert_eq!(d.app.size, (160.0, 96.0));
    assert_eq!(d.app.at, (40.0 + 300.0 - 160.0, 30.0 + 170.0 - 96.0));

    // Shift with an arrow on the title bar resizes from the keyboard.
    d.click(Role::TitleBar, "Layers");
    d.ctx.input.shift = true;
    d.key(Key::Right);
    assert_eq!(d.app.size.0, 176.0);
}
