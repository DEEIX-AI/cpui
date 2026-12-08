//! Pagination: a controlled page, ends that disable, gaps between pages, and localization.

use crate::common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Key, Locale, Ui};

struct Page {
    page: usize,
    pages: usize,
    changes: usize,
}

impl Default for Page {
    fn default() -> Page {
        Page {
            page: 0,
            pages: 10,
            changes: 0,
        }
    }
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if ui.pagination(&mut self.page, self.pages).changed() {
            self.changes += 1;
        }
    }
}

fn page(page: usize, pages: usize) -> Driver<Page> {
    Driver::new(Page {
        page,
        pages,
        changes: 0,
    })
}

#[test]
fn a_page_click_changes_the_value_once() {
    let mut d = page(0, 10);
    d.click(Role::Button, "Page 3");
    assert_eq!(d.app.page, 2);
    assert_eq!(d.app.changes, 1);
    // The frame after reports nothing more.
    d.frame();
    assert_eq!(d.app.changes, 1);
    // The current page reports no change.
    d.click(Role::Button, "Page 3, current");
    assert_eq!(d.app.changes, 1);
}

#[test]
fn the_ends_disable_their_buttons() {
    let mut d = page(0, 10);
    assert!(d.node(Role::Button, "Previous page").is_disabled());
    assert!(!d.node(Role::Button, "Next page").is_disabled());
    d.click(Role::Button, "Next page");
    assert_eq!(d.app.page, 1);

    let mut d = page(9, 10);
    assert!(!d.node(Role::Button, "Previous page").is_disabled());
    assert!(d.node(Role::Button, "Next page").is_disabled());
    d.click(Role::Button, "Previous page");
    assert_eq!(d.app.page, 8);
}

#[test]
fn a_page_past_the_end_shows_as_the_last() {
    let d = page(20, 10);
    assert!(d.node(Role::Button, "Next page").is_disabled());
    assert_eq!(d.node(Role::Group, "Pagination").value(), Some("Page 10"));
}

#[test]
fn the_focus_stays_on_the_page_picked() {
    let mut d = page(5, 10);
    d.click(Role::Button, "Page 7");
    assert_eq!(d.app.page, 6);
    assert_eq!(d.app.changes, 1);
    // Space activates the focused button: the page picked, not a neighbor its id moved to.
    d.key(Key::Space);
    assert_eq!(d.app.page, 6);
    assert_eq!(d.app.changes, 1);
}

#[test]
fn the_focus_stays_on_the_next_button() {
    let mut d = page(0, 10);
    d.click(Role::Button, "Next page");
    assert_eq!(d.app.page, 1);
    // Space pages again, rather than jumping to a page number that took its id.
    d.key(Key::Space);
    assert_eq!(d.app.page, 2);
}

#[test]
fn one_page_shows_nothing() {
    let d = page(0, 1);
    assert!(d.nodes().iter().all(|(_, node)| node.role() != Role::Button));
}

#[test]
fn no_pages_shows_nothing() {
    let d = page(0, 0);
    assert!(d.nodes().iter().all(|(_, node)| node.role() != Role::Button));
}

#[test]
fn a_disabled_pagination_does_not_change() {
    struct Disabled {
        page: usize,
        changes: usize,
    }
    impl App for Disabled {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if ui.pagination(&mut self.page, 10).disabled(true).changed() {
                self.changes += 1;
            }
        }
    }
    let mut d = Driver::new(Disabled {
        page: 0,
        changes: 0,
    });
    let disabled = d.nodes().into_iter().filter(|(_, node)| node.role() == Role::Button);
    assert!(disabled.into_iter().all(|(_, node)| node.is_disabled()));
    d.click(Role::Button, "Page 3");
    assert_eq!(d.app.page, 0);
    assert_eq!(d.app.changes, 0);
}

#[test]
fn siblings_show_more_pages() {
    struct Wide {
        page: usize,
    }
    impl App for Wide {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.pagination(&mut self.page, 20).siblings(2);
        }
    }
    let d = Driver::new(Wide { page: 10 });
    for label in ["Page 9", "Page 11, current", "Page 13", "Page 20"] {
        assert!(
            d.nodes().iter().any(|(_, node)| node.label() == Some(label)),
            "{label}"
        );
    }
    assert!(d.nodes().iter().all(|(_, node)| node.label() != Some("Page 3")));
}

struct Simple {
    page: usize,
    pages: usize,
    changes: usize,
}

impl App for Simple {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if ui.pagination(&mut self.page, self.pages).simple().changed() {
            self.changes += 1;
        }
    }
}

#[test]
fn the_simple_form_shows_the_page_and_the_count() {
    let mut d = Driver::new(Simple {
        page: 2,
        pages: 5,
        changes: 0,
    });
    let values: Vec<String> = d
        .nodes()
        .into_iter()
        .filter_map(|(_, node)| node.value().map(str::to_owned))
        .collect();
    assert!(values.iter().any(|value| value == "3 / 5"), "{values:?}");
    assert!(d.nodes().iter().all(|(_, node)| node.label() != Some("Page 3")));
    d.click(Role::Button, "Next page");
    assert_eq!(d.app.page, 3);
    assert_eq!(d.app.changes, 1);
}

#[test]
fn the_simple_ends_keep_the_keyboard_on_a_button() {
    // The last page: the next button disables, so focus moves to the previous one.
    let mut d = Driver::new(Simple {
        page: 3,
        pages: 5,
        changes: 0,
    });
    d.click(Role::Button, "Next page");
    assert_eq!(d.app.page, 4);
    d.key(Key::Space);
    assert_eq!(d.app.page, 3);

    // The first page: the next button was disabled when the press moved focus to it.
    let mut d = Driver::new(Simple {
        page: 1,
        pages: 2,
        changes: 0,
    });
    d.click(Role::Button, "Previous page");
    assert_eq!(d.app.page, 0);
    d.key(Key::Space);
    assert_eq!(d.app.page, 1);
}

#[test]
fn siblings_is_capped() {
    struct Many {
        page: usize,
    }
    impl App for Many {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.pagination(&mut self.page, 100).siblings(usize::MAX);
        }
    }
    let d = Driver::new(Many { page: 0 });
    let buttons = d.nodes().iter().filter(|(_, node)| node.role() == Role::Button).count();
    // Eleven pages, the last, the gap between, and the previous and next buttons.
    assert_eq!(buttons, 14);
}

#[test]
fn few_pages_show_all_and_the_labels_are_localized() {
    let mut d = page(1, 3);
    d.ctx.set_locale(Locale::zh_cn());
    d.frame();
    assert_eq!(
        d.node(Role::Button, "第 2 页，当前页").label(),
        Some("第 2 页，当前页")
    );
    for page in [1, 3] {
        let label = format!("第 {page} 页");
        assert_eq!(d.node(Role::Button, &label).label(), Some(label.as_str()));
    }
    assert!(!d.node(Role::Button, "上一页").is_disabled());
}
