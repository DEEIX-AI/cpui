//! Accordions: one section open at a time, several with `multiple`, the open one kept by the
//! application with `value`, the arrow keys between titles, and switching sections in step.

use std::time::Duration;

use cpui::accesskit::Role;
use cpui::{App, Key, Style, Ui};
use cpui_test::{Harness, Setup};

use crate::common::sized;

#[derive(Default)]
struct Page {
    multiple: bool,
    bound: Option<Option<usize>>,
    /// Which sections ran their content this frame.
    built: Vec<usize>,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.built.clear();
        ui.container(Style::column().p(20).w(360)).children(|ui| {
            let mut accordion = ui.accordion().default_open(1);
            if self.multiple {
                accordion = accordion.multiple();
            }
            if let Some(open) = &mut self.bound {
                accordion = accordion.value(open);
            }
            let built = &mut self.built;
            accordion.children(|a| {
                for (index, title) in ["Shipping", "Returns", "Warranty"].into_iter().enumerate() {
                    a.item(title).children(|ui| {
                        built.push(index);
                        ui.text("Details");
                    });
                }
            });
        });
    }
}

fn page(app: Page) -> Harness<Page> {
    sized(app, 400.0, 400.0)
}

fn expanded(d: &Harness<Page>) -> Vec<bool> {
    let open = |title| d.get(Role::Button, title).node.is_expanded() == Some(true);
    ["Shipping", "Returns", "Warranty"].map(open).to_vec()
}

#[test]
fn opening_a_section_closes_the_open_one() {
    let mut d = page(Page::default());
    d.frame();
    // The default one is open, and only its content runs.
    assert_eq!(expanded(&d), [false, true, false]);
    assert_eq!(d.app.built, [1]);
    d.click(Role::Button, "Warranty");
    assert_eq!(expanded(&d), [false, false, true]);
    assert_eq!(d.app.built, [2]);
    // Clicking the open one closes it, leaving none.
    d.click(Role::Button, "Warranty");
    assert_eq!(expanded(&d), [false, false, false]);
    assert!(d.app.built.is_empty());
}

#[test]
fn with_multiple_each_section_opens_on_its_own() {
    let mut d = page(Page {
        multiple: true,
        ..Page::default()
    });
    d.frame();
    assert_eq!(expanded(&d), [false, true, false]);
    d.click(Role::Button, "Shipping");
    assert_eq!(expanded(&d), [true, true, false]);
    d.click(Role::Button, "Returns");
    assert_eq!(expanded(&d), [true, false, false]);
}

#[test]
fn the_application_can_keep_and_set_the_open_section() {
    let mut d = page(Page {
        bound: Some(Some(0)),
        ..Page::default()
    });
    d.frame();
    // The bound value wins over the default.
    assert_eq!(expanded(&d), [true, false, false]);
    d.click(Role::Button, "Returns");
    assert_eq!(d.app.bound, Some(Some(1)));
    d.app.bound = Some(None);
    d.frame();
    assert_eq!(expanded(&d), [false, false, false]);
    d.app.bound = Some(Some(2));
    d.frame();
    assert_eq!(expanded(&d), [false, false, true]);
}

#[test]
fn arrows_move_between_titles_and_space_opens() {
    let mut d = page(Page::default());
    d.frame();
    d.key(Key::Tab);
    d.key(Key::Down);
    d.key(Key::Down);
    // The focus is on the third title: Space opens it.
    d.key(Key::Space);
    assert_eq!(expanded(&d), [false, false, true]);
    // Down stops at the last; Home goes to the first, End back.
    d.key(Key::Down);
    d.key(Key::Home);
    d.key(Key::Enter);
    assert_eq!(expanded(&d), [true, false, false]);
    d.key(Key::End);
    d.key(Key::Up);
    d.key(Key::Enter);
    assert_eq!(expanded(&d), [false, true, false]);
}

#[test]
fn switching_sections_keeps_what_is_below_still() {
    // Sections of the same height: one closing as the other opens leaves the last title in place.
    // The first section is open, and the second, declared after it, opens.
    let page = Page {
        bound: Some(Some(0)),
        ..Page::default()
    };
    let mut d = Harness::with(Setup::new().size(400, 400).motion(true), page);
    let top = |d: &Harness<Page>, label| d.get(Role::Button, label).rect().y;
    let (returns, last) = (top(&d, "Returns"), top(&d, "Warranty"));
    let title = d.get(Role::Button, "Returns").rect();
    d.click_at((title.x + 10.0, title.y + title.h / 2.0));
    let mut moved = false;
    for _ in 0..20 {
        d.advance(Duration::from_millis(16));
        moved |= top(&d, "Returns") != returns;
        let y = top(&d, "Warranty");
        assert!(
            (y - last).abs() < 0.01,
            "the last title moved to {y} from {last}"
        );
    }
    assert!(moved, "the sections were animated");
}

#[test]
fn a_click_on_the_arrow_opens_the_section() {
    let mut d = page(Page::default());
    let title = d.get(Role::Button, "Warranty").node.bounds().unwrap();
    // The arrow is at the end of the title.
    d.click_at((title.x1 as f32 - 13.0, (title.y0 + title.y1) as f32 / 2.0));
    assert_eq!(expanded(&d), [false, false, true]);
}
