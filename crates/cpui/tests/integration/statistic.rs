//! Statistic: where its parts stand and what a screen reader hears.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Style, Tone, Ui};

struct Dashboard;

impl App for Dashboard {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(24)).children(|ui| {
            ui.statistic("Response time", 84).unit("ms").change("-12%", Tone::Success);
            ui.statistic("Active users", "112,893");
        });
    }
}

#[test]
fn the_value_stands_large_under_its_label_with_the_unit_and_change_after_it() {
    let harness = window(Dashboard);
    let rect = |text| harness.get(Role::Label, text).rect();
    let (whole, value) = (harness.get(Role::Group, "Response time").rect(), rect("84"));
    let (unit, change) = (rect("ms"), rect("-12%"));
    assert!(
        value.y > whole.y + unit.h - 1.0 && value.x == whole.x,
        "under a line of small text"
    );
    assert!(value.h > unit.h, "the value is larger than its unit");
    assert!(value.right() < unit.x && unit.right() < change.x);
    // The small text shares the baseline of the large: its line ends higher up than the box.
    assert!(unit.bottom() <= value.bottom() && unit.y > value.y);
    assert_eq!(unit.y, change.y);
}

#[test]
fn a_statistic_is_read_as_one_named_group() {
    let harness = window(Dashboard);
    let groups = harness.all(Role::Group);
    let names: Vec<_> = groups.iter().filter_map(|group| group.node.label()).collect();
    assert_eq!(names, ["Response time", "Active users"]);
}
