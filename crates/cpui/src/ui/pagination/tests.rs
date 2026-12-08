use super::{
    Item::{Gap, Page},
    PageLabel, page_items,
};

fn items(current: usize, pages: usize, siblings: usize) -> Vec<super::Item> {
    page_items(current, pages, siblings).collect()
}

#[test]
fn all_pages_show_when_they_fit() {
    assert_eq!(items(0, 1, 1), vec![Page(0)]);
    assert_eq!(items(3, 7, 1), (0..7).map(Page).collect::<Vec<_>>());
    assert_eq!(items(4, 9, 2), (0..9).map(Page).collect::<Vec<_>>());
}

#[test]
fn the_pages_around_the_current_one_show_with_gaps() {
    assert_eq!(
        items(5, 10, 1),
        vec![Page(0), Gap, Page(4), Page(5), Page(6), Gap, Page(9)]
    );
    assert_eq!(
        items(0, 10, 1),
        vec![Page(0), Page(1), Page(2), Gap, Page(9)]
    );
    assert_eq!(
        items(9, 10, 1),
        vec![Page(0), Gap, Page(7), Page(8), Page(9)]
    );
}

#[test]
fn more_siblings_widen_the_window() {
    assert_eq!(
        items(5, 10, 2),
        vec![
            Page(0),
            Gap,
            Page(3),
            Page(4),
            Page(5),
            Page(6),
            Page(7),
            Gap,
            Page(9)
        ]
    );
    // With none either side, the current page shows alone between the ends.
    assert_eq!(items(3, 6, 0), vec![Page(0), Gap, Page(3), Gap, Page(5)]);
}

#[test]
fn the_window_is_ordered_and_keeps_the_current_page() {
    for pages in 0..60 {
        for siblings in 0..12 {
            for current in 0..pages {
                let items = items(current, pages, siblings);
                let shown: Vec<usize> = items
                    .iter()
                    .filter_map(|item| match item {
                        Page(number) => Some(*number),
                        Gap => None,
                    })
                    .collect();
                assert!(shown.windows(2).all(|pair| pair[0] < pair[1]), "{items:?}");
                assert_eq!(shown.first(), Some(&0), "{items:?}");
                assert_eq!(shown.last(), Some(&(pages - 1)), "{items:?}");
                assert!(shown.contains(&current), "{items:?}");
                assert_eq!(items.first(), Some(&Page(0)), "{items:?}");
                assert_eq!(items.last(), Some(&Page(pages - 1)), "{items:?}");
                assert!(
                    items.windows(2).all(|pair| !matches!(pair, [Gap, Gap])),
                    "{items:?}"
                );
                assert!(
                    items.iter().filter(|item| **item == Gap).count() <= 2,
                    "{items:?}"
                );
            }
        }
    }
}

#[test]
fn a_page_is_named_by_the_pattern() {
    assert_eq!(
        PageLabel {
            pattern: "Page {page}",
            page: 4
        }
        .to_string(),
        "Page 5"
    );
    assert_eq!(
        PageLabel {
            pattern: "{page} ページ",
            page: 0
        }
        .to_string(),
        "1 ページ"
    );
    // A pattern without the placeholder gets the number after it.
    assert_eq!(
        PageLabel {
            pattern: "Page",
            page: 1
        }
        .to_string(),
        "Page 2"
    );
}
