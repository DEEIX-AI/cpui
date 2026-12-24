//! The texts around an input are read by screen readers.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Ui};

struct Product(String, f64);

impl App for Product {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.text_input(&mut self.0).prefix("https://").max_length(20).counter();
        ui.number_input(&mut self.1, 0.0..=999.0).prefix("$").suffix("per month");
    }
}

#[test]
fn prefix_suffix_and_counter_are_read() {
    let harness = window(Product("cpui".into(), 5.0));
    for text in ["https://", "4/20", "$", "per month"] {
        harness.get(Role::Label, text);
    }
}
