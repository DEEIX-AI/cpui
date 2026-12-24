//! Text before and after the value of text and number inputs.

use crate::common::window;
use cpui::accesskit::Role;
use cpui::{App, Style, Ui};

#[derive(Default)]
struct Product {
    site: String,
    price: f64,
    plain: bool,
}

impl App for Product {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20).gap(12).items_start()).children(|ui| {
            ui.text_input(&mut self.site).prefix("https://").suffix(".example.com").w(280);
            // Nothing is left to fill in this row, so the field is as wide as it needs to be.
            ui.row().children(|ui| {
                let price = ui.number_input(&mut self.price, 0.0..=999.0).decimals(2);
                match self.plain {
                    true => price,
                    false => price.prefix("$").suffix("per month"),
                };
            });
        });
    }
}

#[test]
fn text_stands_on_both_sides_and_is_not_part_of_the_value() {
    let mut harness = window(Product::default());
    let label = |name| harness.get(Role::Label, name).rect();
    let (before, after) = (label("https://"), label(".example.com"));
    let input = harness.only(Role::TextInput).rect();
    assert!(before.right() <= input.x && input.right() <= after.x);
    assert!(before.x > 20.0 && after.right() < 300.0, "inside the frame");

    // A press on it goes to the input, as on the rest of the frame.
    harness.click_at((before.x + 4.0, before.y + before.h / 2.0));
    harness.type_text("docs");
    assert_eq!(harness.app.site, "docs");
    assert_eq!(harness.only(Role::TextInput).node.value(), Some("docs"));
}

#[test]
fn a_number_input_makes_room_for_its_unit() {
    let mut harness = window(Product {
        price: 12.5,
        ..Product::default()
    });
    let price = harness.only(Role::SpinButton);
    assert_eq!(price.node.numeric_value(), Some(12.5));
    let room = price.rect().w;
    let unit = harness.get(Role::Label, "per month").rect();
    assert!(harness.get(Role::Label, "$").rect().right() <= price.rect().x);
    assert!(price.rect().right() <= unit.x);

    harness.app.plain = true;
    harness.settle();
    let plain = harness.only(Role::SpinButton).rect();
    // Without them the field has its own padding, 10 or less on each side, and its border.
    assert!(
        room >= plain.w - 22.0,
        "{room} is left for the number, of {}",
        plain.w
    );
}

/// An input with every text around it, in a field.
struct Site(String);

impl App for Site {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.field("Site").description("Shown to everyone").children(|ui| {
            let input = ui.text_input(&mut self.0).prefix("https://").suffix(".example.com");
            input.max_length(20).counter().clearable();
        });
    }
}

#[test]
fn the_texts_are_read_as_they_are_seen_and_the_field_still_names_the_input() {
    let harness = window(Site("docs".into()));
    let tree = harness.ctx.accessibility();
    let read: Vec<_> = tree.nodes.iter().filter_map(|(_, n)| n.value().or(n.label())).collect();
    let around = ["https://", "docs", ".example.com", "4/20", "Clear"];
    assert!(read.windows(5).any(|part| part == around), "{read:?}");

    let input = harness.get(Role::TextInput, "Site");
    assert_eq!(input.node.description(), Some("Shown to everyone"));
}
