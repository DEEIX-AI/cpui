//! What a table without rows says.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Sort, TableColumn, Ui};

struct People {
    names: Vec<&'static str>,
    sort: Option<Sort>,
}

impl App for People {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let columns = [TableColumn::new("Name").sortable()];
        let table = ui.table(&columns, self.names.len()).sort(&mut self.sort);
        table.empty("Nobody matches").show(|row, i| {
            row.text(self.names[i]);
        });
    }
}

#[test]
fn a_table_without_rows_shows_its_text_in_the_middle_of_the_body() {
    let (names, sort) = (vec![], None);
    let mut harness = window(People { names, sort });
    let table = harness.only(Role::Table).rect();
    let text = harness.get(Role::Label, "Nobody matches").rect();
    let middle = |a: f32, b: f32| (a + b) / 2.0;
    assert!((middle(text.x, text.right()) - middle(table.x, table.right())).abs() < 1.5);
    // The body has the height of three rows, under a header as high as one.
    let row = table.h / 4.0;
    let body = middle(table.y + row, table.bottom());
    assert!(
        (middle(text.y, text.bottom()) - body).abs() < 2.0,
        "{text:?} in {table:?}"
    );
    assert!(text.y > table.y + 1.5 * row, "with room around it");

    harness.app.names.push("Ada");
    harness.frame();
    assert!(harness.find(Role::Label, "Nobody matches").is_none());
    assert!(harness.find(Role::Label, "Ada").is_some());
}

#[test]
fn the_header_of_a_table_without_rows_still_sorts() {
    let (names, sort) = (vec![], None);
    let mut harness = window(People { names, sort });
    harness.click(Role::ColumnHeader, "Name");
    assert_eq!(harness.app.sort, Some(Sort::ascending(0)));
}
