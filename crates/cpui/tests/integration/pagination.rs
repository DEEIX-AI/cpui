//! Pagination: a controlled page, ends that disable, the keyboard, and localization.

use crate::common::Driver;
use cpui::accesskit::Role;
use cpui::{App, Key, Locale, Ui};

#[derive(Default)]
struct Pages {
    page: usize,
    pages: usize,
    siblings: Option<usize>,
    simple: bool,
    disabled: bool,
    changes: usize,
}

impl App for Pages {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let mut pagination = ui.pagination(&mut self.page, self.pages);
        if let Some(siblings) = self.siblings {
            pagination = pagination.siblings(siblings);
        }
        if self.simple {
            pagination = pagination.simple();
        }
        if pagination.disabled(self.disabled).changed() {
            self.changes += 1;
        }
    }
}

fn pages(page: usize, pages: usize) -> Driver<Pages> {
    Driver::new(Pages {
        page,
        pages,
        ..Pages::default()
    })
}

fn simple(page: usize, pages: usize) -> Driver<Pages> {
    Driver::new(Pages {
        page,
        pages,
        simple: true,
        ..Pages::default()
    })
}

fn buttons(d: &Driver<Pages>) -> usize {
    d.nodes().iter().filter(|(_, node)| node.role() == Role::Button).count()
}

/// The buttons and the ellipses between them: the places the group fills.
fn places(d: &Driver<Pages>) -> usize {
    let ellipsis = |node: &cpui::accesskit::Node| node.value() == Some("…");
    d.nodes()
        .iter()
        .filter(|(_, node)| node.role() == Role::Button || ellipsis(node))
        .count()
}

#[test]
fn a_pick_changes_the_page_once() {
    let mut d = pages(0, 10);
    d.click(Role::Button, "Page 3");
    assert_eq!((d.app.page, d.app.changes), (2, 1));
    // The frame after, and the current page, report nothing more.
    d.frame();
    d.click(Role::Button, "Page 3, current");
    assert_eq!(d.app.changes, 1);
    d.click(Role::Button, "Next page");
    d.click(Role::Button, "Previous page");
    d.click(Role::Button, "Previous page");
    assert_eq!((d.app.page, d.app.changes), (1, 4));
}

#[test]
fn the_ends_disable_and_a_page_past_the_end_shows_as_the_last() {
    let first = pages(0, 10);
    assert!(first.node(Role::Button, "Previous page").is_disabled());
    assert!(!first.node(Role::Button, "Next page").is_disabled());
    let last = pages(20, 10);
    assert!(last.node(Role::Button, "Next page").is_disabled());
    assert!(!last.node(Role::Button, "Previous page").is_disabled());
    assert_eq!(
        last.node(Role::Group, "Pagination").value(),
        Some("Page 10")
    );
}

#[test]
fn one_page_or_none_shows_nothing() {
    for count in [0, 1] {
        assert_eq!(buttons(&pages(0, count)), 0);
    }
}

#[test]
fn the_keyboard_stays_on_a_button_as_the_page_changes() {
    // The button of the page picked keeps the focus, though pages shift under the others.
    let mut d = pages(5, 10);
    d.click(Role::Button, "Page 7");
    d.key(Key::Space);
    assert_eq!((d.app.page, d.app.changes), (6, 1));
    // The next button keeps it, and pages again.
    let mut d = pages(0, 10);
    d.click(Role::Button, "Next page");
    d.key(Key::Space);
    assert_eq!(d.app.page, 2);
    // At an end the button disables, and the focus moves to the page reached: Tab goes on from
    // there, rather than from a button that no longer takes it.
    let mut d = pages(1, 10);
    d.click(Role::Button, "Previous page");
    d.key(Key::Tab);
    d.key(Key::Space);
    assert_eq!(d.app.page, 1);
    let mut d = pages(8, 10);
    d.click(Role::Button, "Next page");
    d.ctx.input.shift = true;
    d.key(Key::Tab);
    d.ctx.input.shift = false;
    d.key(Key::Space);
    assert_eq!(d.app.page, 8);
    // The same in the simple form, where the other button takes the focus.
    let mut d = simple(3, 5);
    d.click(Role::Button, "Next page");
    d.key(Key::Space);
    assert_eq!(d.app.page, 3);
    let mut d = simple(1, 2);
    d.click(Role::Button, "Previous page");
    d.key(Key::Space);
    assert_eq!(d.app.page, 1);
}

#[test]
fn the_places_stay_as_many_and_siblings_is_capped() {
    // Seven for the pages and the gaps, and the previous and next buttons.
    for page in [0, 3, 50, 99] {
        let mut d = pages(page, 100);
        assert_eq!(places(&d), 9, "page {page}");
        d.app.siblings = Some(2);
        d.frame();
        assert_eq!(places(&d), 11, "page {page}");
        d.app.siblings = Some(usize::MAX);
        d.frame();
        assert_eq!(places(&d), 17, "page {page}");
    }
}

#[test]
fn the_simple_form_shows_the_page_and_the_count() {
    let mut d = simple(2, 5);
    assert!(d.nodes().iter().any(|(_, node)| node.value() == Some("3 / 5")));
    assert_eq!(buttons(&d), 2);
    d.click(Role::Button, "Next page");
    assert_eq!((d.app.page, d.app.changes), (3, 1));
}

#[test]
fn a_disabled_pagination_does_not_change() {
    let mut d = Driver::new(Pages {
        pages: 10,
        disabled: true,
        ..Pages::default()
    });
    assert!(
        d.nodes()
            .iter()
            .filter(|(_, n)| n.role() == Role::Button)
            .all(|(_, n)| n.is_disabled())
    );
    d.click(Role::Button, "Page 3");
    assert_eq!((d.app.page, d.app.changes), (0, 0));
}

#[test]
fn the_names_follow_the_locale() {
    let mut d = pages(1, 3);
    d.ctx.set_locale(Locale::zh_cn());
    d.frame();
    for name in ["第 1 页", "第 2 页，当前页", "第 3 页", "上一页", "下一页"] {
        d.node(Role::Button, name);
    }
    assert_eq!(d.node(Role::Group, "分页").value(), Some("第 2 页"));
}
