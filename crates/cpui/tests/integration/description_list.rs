//! Description lists: values are read with their labels, and line up beside or under them.

use crate::common::{rect_center, sized, window};
use cpui::accesskit::Role;
use cpui::{App, Key, Rect, Ui};
use cpui_test::Harness;

const NOTE: &str = "Leave the parcel with a neighbor if nobody is at home, and ring the bell twice \
    so that they know that it is there";
const LONG_LABEL: &str = "Requested delivery date, time, and access instructions";
const LONG_TOKEN: &str = concat!(
    "0123456789abcdef0123456789abcdef0123456789abcdef",
    "0123456789abcdef0123456789abcdef0123456789abcdef",
);

struct Order {
    panel_width: f32,
    label: &'static str,
    note: &'static str,
    customer: &'static str,
    vertical: bool,
    opened: bool,
    builds: u32,
}

impl Default for Order {
    fn default() -> Self {
        Self {
            panel_width: 400.0,
            label: "Delivery instructions",
            note: NOTE,
            customer: "Ada Lovelace",
            vertical: false,
            opened: false,
            builds: 0,
        }
    }
}

impl App for Order {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.builds += 1;
        self.opened |= ui.column().w(self.panel_width).children(|ui| {
            let list = ui.description_list();
            let list = if self.vertical { list.vertical() } else { list };
            list.children(|list| {
                list.item("Status").text("Shipped");
                list.item(self.label).text(self.note);
                list.item("Customer").children(|ui| ui.button(self.customer).link().clicked())
            })
        });
    }
}

trait OrderExt {
    fn layout(&self, stacked: bool) -> [(Rect, Rect); 3];
}

impl OrderExt for Harness<Order> {
    fn layout(&self, stacked: bool) -> [(Rect, Rect); 3] {
        let terms = self.all(Role::Term);
        let definitions = self.all(Role::Definition);
        assert_eq!((terms.len(), definitions.len()), (3, 3));
        let (label_x, value_x) = (terms[0].rect().x, definitions[0].rect().x);
        std::array::from_fn(|i| {
            let (label, value) = (terms[i].rect(), definitions[i].rect());
            assert!(label.right() <= self.app.panel_width && value.right() <= self.app.panel_width);
            assert!(value.w > 0.0);
            if stacked {
                assert_eq!(value.x, label.x);
                assert!(value.y >= label.bottom());
            } else {
                assert_eq!((label.x, value.x), (label_x, value_x));
                assert!(value.x > label.right());
            }
            (label, value)
        })
    }
}

#[test]
fn accessibility_exposes_each_term_before_its_definition() {
    let harness = window(Order::default());
    let tree = harness.ctx.accessibility();
    let node = |id| &tree.nodes.iter().find(|(other, _)| *other == id).unwrap().1;

    let list = &tree.nodes.iter().find(|(_, n)| n.role() == Role::DescriptionList).unwrap().1;
    let labels = ["Status", "Delivery instructions", "Customer"];
    assert_eq!(list.children().len(), labels.len() * 2);
    for (pair, label) in list.children().as_chunks::<2>().0.iter().zip(labels) {
        let term = node(pair[0]);
        assert_eq!((term.role(), term.label()), (Role::Term, Some(label)));
        assert_eq!(node(pair[1]).role(), Role::Definition);
    }

    let held = |at: usize| node(node(list.children()[at]).children()[0]);
    assert_eq!(held(1).value(), Some("Shipped"));
    assert_eq!(
        (held(5).role(), held(5).label()),
        (Role::Button, Some("Ada Lovelace"))
    );
}

#[test]
fn horizontal_values_align_and_wrap_beside_their_labels() {
    let harness = window(Order::default());
    let [(_, status), (label, note), (customer, _)] = harness.layout(false);
    assert!(note.h > status.h * 2.0, "{note:?} has not wrapped");
    assert!((note.y - label.y).abs() < 1.0);

    let link = harness.get(Role::Button, "Ada Lovelace").rect();
    assert!(
        (rect_center(link).1 - rect_center(customer).1).abs() <= 1.0,
        "{link:?} {customer:?}"
    );
}

#[test]
fn long_labels_and_unbroken_values_wrap_in_a_narrow_panel() {
    let mut harness = window(Order::default());
    let initial = harness.layout(false)[0].1.x;
    let builds = harness.app.builds;
    harness.app.label = LONG_LABEL;
    harness.frame();
    assert!(harness.layout(false)[0].1.x > initial);
    assert_eq!(
        harness.app.builds,
        builds + 1,
        "changing the label rebuilt the UI"
    );

    // The window is still 400 px wide; the component must use its own available width.
    harness.app.panel_width = 180.0;
    harness.app.note = LONG_TOKEN;
    harness.frame();
    let [(short, _), (long, _), _] = harness.layout(false);
    assert!(long.h > short.h);
    let token = harness.get(Role::Label, LONG_TOKEN).rect();
    assert!(token.right() <= 180.0 && token.h > short.h, "{token:?}");

    harness.app.vertical = true;
    harness.frame();
    let [(short, _), (long, _), _] = harness.layout(true);
    assert!(long.h > short.h);
}

#[test]
fn custom_values_get_room_before_the_list_stacks() {
    let customer = "View the original invoice";
    let mut harness = window(Order {
        label: LONG_LABEL,
        note: "Tomorrow",
        customer,
        ..Order::default()
    });
    let button_w = harness.get(Role::Button, customer).rect().w;
    // Widen again after stacking: the mode follows the current width, not the previous frame.
    for (extra, stacked) in [(64.0, false), (20.0, true), (64.0, false)] {
        harness.app.panel_width = button_w + extra;
        harness.frame();
        harness.layout(stacked);
        let button = harness.get(Role::Button, customer).rect();
        assert_eq!(button.w, button_w);
        assert!(button.right() <= harness.app.panel_width, "{button:?}");
        if stacked {
            harness.click(Role::Button, customer);
            assert!(harness.app.opened);
        }
    }
}

#[test]
fn a_nearly_closed_panel_clips_pixels_and_pointer_hits() {
    let panel = 8.0;
    let mut harness = sized(
        Order {
            panel_width: panel,
            label: "W",
            note: "W",
            ..Order::default()
        },
        400.0,
        640.0,
    );
    let image = harness.snapshot();
    let pitch = image.width as usize;
    let edge = ((panel / 400.0) * image.width as f32).round() as usize;
    let background = *image.pixels.last().unwrap();
    let rows = || image.pixels.chunks_exact(pitch);
    assert!(rows().all(|row| row[edge..].iter().all(|&p| p == background)));
    assert!(rows().any(|row| row[..edge].iter().any(|&p| p != background)));

    let button = harness.get(Role::Button, "Ada Lovelace").rect();
    let (_, y) = rect_center(button);
    assert!(button.right() > panel && y < 640.0);
    harness.click_at(((panel + button.right()) * 0.5, y));
    assert!(!harness.app.opened);
    harness.click_at((panel * 0.5, y));
    assert!(harness.app.opened);
}

struct Actions {
    show_first: bool,
    opened: Option<u32>,
}

impl App for Actions {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.description_list().children(|list| {
            for (id, action) in [
                (1, "Open project"),
                (2, "Open backup"),
                (3, "Open original"),
            ] {
                if id == 1 && !self.show_first {
                    continue;
                }
                let clicked = list.key(id, |list| {
                    list.item("Location").children(|ui| ui.button(action).link().clicked())
                });
                if clicked {
                    self.opened = Some(id);
                }
            }
        });
    }
}

#[test]
fn a_keyed_value_keeps_focus_when_an_earlier_item_disappears() {
    let mut harness = window(Actions {
        show_first: true,
        opened: None,
    });
    harness.key(Key::Tab);
    harness.key(Key::Tab);
    assert_eq!(harness.focused().unwrap().name(), Some("Open backup"));
    harness.app.show_first = false;
    harness.frame();
    assert_eq!(harness.focused().unwrap().name(), Some("Open backup"));
    harness.key(Key::Enter);
    assert_eq!(harness.app.opened, Some(2));
}
