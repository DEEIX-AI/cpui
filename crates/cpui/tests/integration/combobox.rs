//! Comboboxes: typing in the field filters the options, for one value or several, or in free
//! text mode is the value itself.

use std::cell::Cell;
use std::fmt;
use std::time::Duration;

use crate::common::{highlight, rect_center, row_span, window};
use cpui::accesskit::Role;
use cpui::{App, Key, Rect, Shortcut, Sizing, Style, Ui};
use cpui_test::{Harness, Setup};

const FRUITS: [(u8, &str); 5] = [
    (1, "Apple"),
    (2, "Apricot"),
    (3, "Banana"),
    (4, "Cherry"),
    (5, "Grape"),
];

#[derive(Default)]
struct Page {
    fruit: u8,
    changes: u32,
    submits: u32,
    pastes: u32,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        // The button above keeps the list below the combobox.
        ui.button("Other");
        let combobox = ui.combobox(&mut self.fruit, &FRUITS).placeholder("Pick").w(200).response();
        self.changes += u32::from(combobox.changed());
        self.submits += u32::from(combobox.submitted());
        self.pastes += u32::from(combobox.pasted());
    }
}

fn options(harness: &Harness<impl App>) -> Vec<String> {
    (harness.all(Role::ListBoxOption).iter())
        .map(|option| option.name().unwrap().to_owned())
        .collect()
}

fn open(harness: &mut Harness<impl App>) {
    harness.click_at(harness.only(Role::ComboBox).center());
    harness.frame();
}

#[test]
fn it_shows_the_placeholder_until_a_value_matches() {
    let mut harness = window(Page::default());
    let node = harness.only(Role::ComboBox).node;
    assert_eq!((node.value(), node.placeholder()), (None, Some("Pick")));
    assert_eq!(node.is_expanded(), Some(false));
    harness.app.fruit = 3;
    harness.frame();
    assert_eq!(harness.only(Role::ComboBox).node.value(), Some("Banana"));
}

#[test]
fn a_closed_unfocused_combobox_skips_match_formatting() {
    struct Label {
        text: &'static str,
        formats: Cell<usize>,
    }

    impl fmt::Display for Label {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            self.formats.set(self.formats.get() + 1);
            f.write_str(self.text)
        }
    }

    struct Picker {
        selected: Vec<u8>,
        multiple: bool,
        width: Option<Sizing>,
        options: [(u8, Label); 2],
    }

    impl App for Picker {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.column().w(260).children(|ui| {
                let field = if self.multiple {
                    ui.multi_combobox(&mut self.selected, &self.options)
                } else {
                    ui.combobox(&mut self.selected[0], &self.options)
                };
                field.when_some(self.width, |field, width| field.w(width));
            });
        }
    }

    for (width, multiple, formats) in [
        (Some(Sizing::Fixed(200.0)), false, 0),
        (Some(Sizing::FILL), false, 0),
        (Some(Sizing::Percent(0.75)), false, 0),
        (None, true, 0),
        (None, false, 1), // Automatic width still checks its measurement cache.
    ] {
        let mut harness = window(Picker {
            selected: vec![1],
            multiple,
            width,
            options: [(1, "Apple"), (2, "Pear")].map(|(id, text)| {
                (
                    id,
                    Label {
                        text,
                        formats: Cell::new(0),
                    },
                )
            }),
        });
        harness.app.options[1].1.formats.set(0);
        harness.frame();
        let field = harness.only(Role::ComboBox);
        assert_eq!(field.node.is_expanded(), Some(false));
        assert_eq!(
            harness.app.options[1].1.formats.get(),
            formats,
            "unselected label formats with width {width:?}, multiple: {multiple}"
        );

        harness.app.options[1].1.text = "Green pear";
        harness.click_at(field.center());
        harness.frame();
        harness.click(Role::ListBoxOption, "Green pear");
        let expected: &[u8] = if multiple { &[1, 2] } else { &[2] };
        assert_eq!(harness.app.selected, expected);
    }
}

#[test]
fn typing_filters_the_options_ignoring_case() {
    let mut harness = window(Page::default());
    open(&mut harness);
    assert_eq!(harness.only(Role::ComboBox).node.is_expanded(), Some(true));
    assert_eq!(options(&harness).len(), 5);
    harness.type_text("AP");
    harness.frame();
    assert_eq!(options(&harness), ["Apple", "Apricot", "Grape"]);
    harness.type_text("r");
    harness.frame();
    assert_eq!(options(&harness), ["Apricot"]);
    harness.type_text("zz");
    harness.frame();
    assert!(options(&harness).is_empty());
    harness.get(Role::Label, "No results");
    assert_eq!(
        (harness.app.fruit, harness.app.changes),
        (0, 0),
        "filtering does not change the value"
    );
}

#[test]
fn composing_does_not_filter_until_mixed_text_is_committed() {
    #[derive(Default)]
    struct Picker {
        selected: u8,
    }

    impl App for Picker {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.button("Other");
            ui.combobox(
                &mut self.selected,
                &[
                    (1, "工具Tool"),
                    (2, "Tool软件Kit"),
                    (3, "TOOL软件下载"),
                    (4, "tool"),
                ],
            );
        }
    }

    let mut harness = window(Picker::default());
    open(&mut harness);
    harness.type_text("tOOL");
    harness.frame();
    assert_eq!(
        options(&harness),
        ["工具Tool", "Tool软件Kit", "TOOL软件下载", "tool"]
    );

    let preedit = "ruanjian";
    assert!(harness.compose(preedit).ime);
    assert_eq!(harness.only(Role::ComboBox).node.value(), Some("tOOL"));
    assert_eq!(
        options(&harness),
        ["工具Tool", "Tool软件Kit", "TOOL软件下载", "tool"]
    );

    harness.type_text("软件");
    harness.frame();
    assert_eq!(options(&harness), ["Tool软件Kit", "TOOL软件下载"]);

    harness.type_text("kIT");
    harness.frame();
    assert_eq!(options(&harness), ["Tool软件Kit"]);
    harness.key(Key::Enter);
    assert_eq!(harness.app.selected, 2);
}

#[test]
fn keys_the_list_takes_leave_the_typing_order_intact() {
    let mut harness = window(Page::default());
    open(&mut harness);
    // In one frame: the list takes Down, and Backspace still removes the `x` typed before it.
    harness.ctx.input.text.push_str("ap");
    harness.ctx.input.push_key(Key::Down);
    harness.ctx.input.text.push('x');
    harness.ctx.input.push_key(Key::Backspace);
    harness.type_text("r");
    harness.frame();
    assert_eq!(harness.only(Role::ComboBox).node.value(), Some("apr"));
}

#[test]
fn han_queries_match_contiguous_text_in_mixed_labels() {
    #[derive(Default)]
    struct Picker(usize);

    impl App for Picker {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.button("Other");
            ui.combobox(
                &mut self.0,
                &[
                    (1, "工具Kit"),
                    (2, "工具CATALOG"),
                    (3, "工Tool具"),
                    (4, "Device工具Kit"),
                ],
            )
            .w(200);
        }
    }

    let mut harness = window(Picker::default());
    harness.click_at(harness.only(Role::ComboBox).center());
    harness.frame();

    let preedit = "gongju";
    assert!(harness.compose(preedit).ime);
    assert_eq!(harness.only(Role::ListBox).node.size_of_set(), Some(4));
    harness.compose("");

    harness.type_text("工具");
    assert_eq!(
        options(&harness),
        ["工具Kit", "工具CATALOG", "Device工具Kit"]
    );
    harness.type_text("kIT");
    assert_eq!(options(&harness), ["工具Kit", "Device工具Kit"]);
    harness.key(Key::Down);
    harness.key(Key::Enter);
    assert_eq!(harness.app.0, 4);
}

#[test]
fn arrows_move_through_the_matches_and_enter_chooses() {
    let mut harness = window(Page::default());
    open(&mut harness);
    harness.type_text("a");
    harness.frame();
    assert_eq!(options(&harness), ["Apple", "Apricot", "Banana", "Grape"]);
    harness.key(Key::Down);
    harness.key(Key::Down);
    harness.key(Key::Up);
    harness.key(Key::Enter);
    assert_eq!((harness.app.fruit, harness.app.changes), (2, 1));
    let node = harness.only(Role::ComboBox).node;
    assert_eq!(
        (node.value(), node.is_expanded()),
        (Some("Apricot"), Some(false))
    );
    assert!(
        options(&harness).is_empty(),
        "the list closes after a selection"
    );
    // Focus stays: an arrow shows every option again, with the current one highlighted.
    harness.key(Key::Down);
    harness.frame();
    assert_eq!(options(&harness).len(), 5);
    assert_eq!(
        harness.app.fruit, 2,
        "the arrow that opens it does not move"
    );
    harness.key(Key::Down);
    harness.key(Key::Enter);
    assert_eq!(harness.app.fruit, 3);
}

#[test]
fn clicking_an_option_chooses_it() {
    let mut harness = window(Page::default());
    open(&mut harness);
    harness.click(Role::ListBoxOption, "Cherry");
    harness.frame();
    assert_eq!((harness.app.fruit, harness.app.changes), (4, 1));
    open(&mut harness);
    let selected: Vec<_> = (harness.all(Role::ListBoxOption).into_iter())
        .filter(|option| option.node.is_selected() == Some(true))
        .map(|option| option.name().unwrap().to_owned())
        .collect();
    assert_eq!(selected, ["Cherry"]);
    // Choosing the same option is not a change.
    harness.click(Role::ListBoxOption, "Cherry");
    harness.frame();
    assert_eq!(harness.app.changes, 1);
}

#[test]
fn escape_and_a_press_outside_close_it_without_choosing() {
    let mut harness = window(Page::default());
    open(&mut harness);
    harness.type_text("ban");
    harness.key(Key::Escape);
    harness.frame();
    assert!(options(&harness).is_empty());
    assert_eq!(harness.app.fruit, 0);
    open(&mut harness);
    assert_eq!(options(&harness).len(), 5);
    harness.click(Role::Button, "Other");
    harness.frame();
    assert!(options(&harness).is_empty());
    assert_eq!((harness.app.fruit, harness.app.changes), (0, 0));
}

#[test]
fn typing_in_the_closed_field_opens_the_list() {
    let mut harness = window(Page::default());
    harness.key(Key::Tab);
    harness.key(Key::Tab);
    assert_eq!(harness.only(Role::ComboBox).node.is_expanded(), Some(false));
    harness.type_text("ch");
    harness.frame();
    assert_eq!(options(&harness), ["Cherry"]);
    harness.key(Key::Enter);
    assert_eq!(harness.app.fruit, 4);
    assert_eq!(harness.only(Role::ComboBox).node.value(), Some("Cherry"));
}

#[test]
fn closing_without_choosing_puts_the_chosen_option_back() {
    let mut harness = window(Page {
        fruit: 3,
        ..Page::default()
    });
    open(&mut harness);
    // The chosen text is selected, so typing replaces it; every option shows until then.
    assert_eq!(options(&harness).len(), 5);
    harness.type_text("gr");
    harness.frame();
    assert_eq!(harness.only(Role::ComboBox).node.value(), Some("gr"));
    harness.key(Key::Escape);
    harness.frame();
    assert_eq!(harness.only(Role::ComboBox).node.value(), Some("Banana"));
    assert_eq!((harness.app.fruit, harness.app.changes), (3, 0));
    // Closing the list leaves the keyboard in the field.
    assert_eq!(harness.focused(), Some(harness.only(Role::ComboBox)));
}

#[derive(Default)]
struct Many {
    fruits: Vec<u8>,
    changes: u32,
}

impl App for Many {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.button("Other");
        let combobox = ui.multi_combobox(&mut self.fruits, &FRUITS).placeholder("Pick");
        self.changes += u32::from(combobox.changed());
    }
}

#[test]
fn several_options_are_chosen_and_removed() {
    let mut harness = window(Many::default());
    let field = harness.only(Role::ComboBox);
    assert_eq!(field.node.placeholder(), Some("Pick"));
    harness.click_at(field.center());
    harness.frame();
    harness.click(Role::ListBoxOption, "Banana");
    harness.frame();
    // The list stays open for the next one.
    harness.click(Role::ListBoxOption, "Apple");
    harness.frame();
    assert_eq!(
        (harness.app.fruits.clone(), harness.app.changes),
        (vec![3, 1], 2)
    );
    assert_eq!(harness.only(Role::ComboBox).node.is_expanded(), Some(true));
    // Typing filters, Enter chooses, and the text is cleared for the next search.
    harness.type_text("gr");
    harness.frame();
    harness.key(Key::Enter);
    harness.frame();
    assert_eq!(harness.app.fruits, [3, 1, 5]);
    assert_eq!(harness.only(Role::ComboBox).node.value(), None);
    // Choosing a chosen option removes it.
    harness.click(Role::ListBoxOption, "Apple");
    harness.frame();
    assert_eq!(harness.app.fruits, [3, 5]);
    // Backspace in the empty field removes the last one.
    harness.key(Key::Backspace);
    assert_eq!(harness.app.fruits, [3]);
    // Each chosen option has a button that removes it.
    let remove = (harness.all(Role::Button).into_iter())
        .find(|button| button.node.description() == Some("Banana"));
    harness.click_at(remove.expect("a button to remove Banana").center());
    harness.frame();
    assert!(harness.app.fruits.is_empty());
    assert_eq!(harness.only(Role::ComboBox).node.is_expanded(), Some(true));
    assert_eq!(harness.app.changes, 6);
}

/// Text and a list key in one frame act in the order they arrived, whether the list was open.
#[test]
fn typed_text_and_a_list_key_in_one_frame_act_in_order() {
    let mut harness = window(Many {
        fruits: vec![1],
        changes: 0,
    });
    harness.click_at(harness.only(Role::ComboBox).center());
    harness.frame();
    harness.ctx.input.text.push_str("Grape");
    harness.ctx.input.push_key(Key::Enter);
    harness.frame();
    assert_eq!(harness.app.fruits, [1, 5]);

    // The closed field opens on the text and Enter chooses from the filtered list.
    let mut harness = window(Many {
        fruits: vec![1],
        changes: 0,
    });
    harness.click_at(harness.only(Role::ComboBox).center());
    harness.frame();
    harness.key(Key::Escape);
    harness.frame();
    assert_eq!(harness.only(Role::ComboBox).node.is_expanded(), Some(false));
    harness.ctx.input.text.push_str("Grape");
    harness.ctx.input.push_key(Key::Enter);
    harness.frame();
    assert_eq!(harness.app.fruits, [1, 5]);
}

/// An input method's composition keeps the chosen options until it ends.
#[test]
fn an_input_method_composition_leaves_the_chosen_options_alone() {
    for key in [Key::Backspace, Key::Enter] {
        let mut harness = window(Many {
            fruits: vec![1],
            changes: 0,
        });
        harness.click_at(harness.only(Role::ComboBox).center());
        harness.frame();
        assert_eq!(harness.only(Role::ComboBox).node.is_expanded(), Some(true));
        harness.compose("ni");
        harness.key(key);
        assert_eq!(harness.ctx.input.preedit, "ni");
        assert_eq!(harness.app.fruits, [1]);
    }
}

/// Tags the user may create: the app adds each one to its options and chooses it.
#[derive(Default)]
struct Tags {
    known: Vec<(String, String)>,
    chosen: Vec<String>,
    created: Option<String>,
    made: Vec<String>,
}

impl App for Tags {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.button("Other");
        ui.multi_combobox(&mut self.chosen, &self.known)
            .creatable(&mut self.created)
            .changed();
        if let Some(name) = self.created.take() {
            self.known.push((name.clone(), name.clone()));
            self.chosen.push(name.clone());
            self.made.push(name);
        }
    }
}

#[test]
fn a_typed_text_that_matches_no_option_is_offered_as_a_new_one() {
    let known = ["Apple", "Apricot"].map(|name| (name.to_owned(), name.to_owned()));
    let mut harness = window(Tags {
        known: known.into(),
        ..Tags::default()
    });
    open(&mut harness);
    // Text that names an option, whatever its case, offers nothing: Enter chooses the option.
    harness.type_text("APPLE");
    harness.frame();
    assert_eq!(options(&harness), ["Apple"]);
    harness.key(Key::Enter);
    assert_eq!((harness.app.chosen.len(), harness.app.made.len()), (1, 0));
    // Text some options contain adds a row after them, reached with the arrow keys.
    harness.type_text("ap");
    harness.frame();
    assert_eq!(options(&harness), ["Apple", "Apricot", "Create “ap”"]);
    harness.key(Key::Down);
    harness.key(Key::Down);
    harness.key(Key::Enter);
    harness.frame();
    assert_eq!(harness.app.made, ["ap"]);
    // The field is cleared and the list stays open with the new option in it.
    assert_eq!(harness.only(Role::ComboBox).node.value(), None);
    assert_eq!(options(&harness), ["Apple", "Apricot", "ap"]);
    // With no match the row is the only one, the spaces around the text are left out, and a
    // click is as good as Enter.
    harness.type_text(" Fig ");
    harness.frame();
    assert_eq!(options(&harness), ["Create “Fig”"]);
    harness.key(Key::Enter);
    harness.type_text("Kiwi");
    harness.frame();
    harness.click(Role::ListBoxOption, "Create “Kiwi”");
    harness.frame();
    assert_eq!(harness.app.made, ["ap", "Fig", "Kiwi"]);
}

#[test]
fn a_click_on_the_arrow_or_a_check_is_on_the_field_or_its_option() {
    let mut harness = window(Many::default());
    // The arrow is past the end of the text, and a check at the end of its option.
    let text = harness.only(Role::ComboBox).node.bounds().unwrap();
    harness.click_at((text.x1 as f32 + 13.0, (text.y0 + text.y1) as f32 / 2.0));
    assert_eq!(harness.only(Role::ComboBox).node.is_expanded(), Some(true));
    harness.click(Role::ListBoxOption, "Banana");
    harness.frame();
    let option = harness.get(Role::ListBoxOption, "Banana").node.bounds().unwrap();
    harness.click_at((
        option.x1 as f32 - 13.0,
        (option.y0 + option.y1) as f32 / 2.0,
    ));
    assert!(harness.app.fruits.is_empty());
}

struct NumberedLabel {
    number: usize,
    formats: Cell<usize>,
}

impl fmt::Display for NumberedLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.formats.set(self.formats.get() + 1);
        write!(f, "Option {}", self.number)
    }
}

/// A combobox of a thousand options.
struct Thousand {
    value: usize,
    options: Vec<(usize, NumberedLabel)>,
}

impl App for Thousand {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.button("Other");
        ui.combobox(&mut self.value, &self.options).w(200);
    }
}

#[test]
fn a_long_list_builds_and_formats_the_options_near_view_and_follows_the_keyboard() {
    let options = (0..1000)
        .map(|i| {
            (
                i,
                NumberedLabel {
                    number: i,
                    formats: Cell::new(0),
                },
            )
        })
        .collect();
    let mut harness = window(Thousand { value: 0, options });
    harness.click_at(harness.only(Role::ComboBox).center());
    harness.frame();
    assert_eq!(harness.only(Role::ListBox).node.size_of_set(), Some(1000));
    for (_, label) in &harness.app.options {
        label.formats.set(0);
    }
    harness.frame();
    let formats: usize = harness.app.options.iter().map(|(_, label)| label.formats.get()).sum();
    assert!(formats < 60, "formatted {formats} labels");

    let built = |harness: &Harness<Thousand>| harness.all(Role::ListBoxOption).len();
    assert!(built(&harness) < 60, "built {} options", built(&harness));
    for _ in 0..100 {
        harness.key(Key::Down);
    }
    assert!(built(&harness) < 60);
    assert_eq!(
        harness.get(Role::ListBoxOption, "Option 100").node.position_in_set(),
        Some(100)
    );
    harness.key(Key::Enter);
    assert_eq!(harness.app.value, 100);

    // Opening with a selection further down and then clearing a query both restore all rows.
    harness.key(Key::Down);
    assert_eq!(
        harness.get(Role::ListBoxOption, "Option 100").node.is_selected(),
        Some(true)
    );
    harness.type_text("999");
    harness.frame();
    assert_eq!(harness.only(Role::ListBox).node.size_of_set(), Some(1));
    for _ in 0..3 {
        harness.key(Key::Backspace);
    }
    assert_eq!(harness.only(Role::ListBox).node.size_of_set(), Some(1000));
    harness.app.options.clear();
    harness.frame();
    assert_eq!(harness.only(Role::ListBox).node.size_of_set(), Some(0));
    harness.key(Key::Enter);
    assert_eq!(harness.app.value, 100);
}

#[test]
fn the_highlight_follows_the_active_option() {
    let mut harness = window(Page::default());
    open(&mut harness);
    let apple = harness.get(Role::ListBoxOption, "Apple").rect();
    let apricot = harness.get(Role::ListBoxOption, "Apricot").rect();
    let (x, top, bottom) = (apple.x + 5.0, apple.y - 2.0, apricot.bottom() + 2.0);
    assert_eq!(highlight(&harness, x, top, bottom), row_span(apple));
    harness.key(Key::Down);
    assert_eq!(highlight(&harness, x, top, bottom), row_span(apricot));
}

#[test]
fn enter_chooses_the_active_option_before_the_highlight_arrives() {
    let mut harness = Harness::with(Setup::new().size(400, 300).motion(true), Page::default());
    open(&mut harness);
    harness.settle();
    let apple = harness.get(Role::ListBoxOption, "Apple").rect();
    let x = apple.x + 5.0;
    let span =
        |harness: &Harness<Page>| highlight(harness, x, apple.y - 2.0, apple.bottom() + 60.0);
    assert_eq!(span(&harness), row_span(apple));
    harness.key(Key::Down);
    assert_eq!(span(&harness), row_span(apple), "no time passed yet");
    harness.key(Key::Enter);
    assert_eq!(harness.app.fruit, 2, "Enter chose the active option");
}

#[test]
fn reversing_retargets_the_highlight_from_where_it_is() {
    let mut harness = Harness::with(Setup::new().size(400, 300).motion(true), Page::default());
    open(&mut harness);
    harness.settle();
    let apple = harness.get(Role::ListBoxOption, "Apple").rect();
    let apricot = harness.get(Role::ListBoxOption, "Apricot").rect();
    let x = apple.x + 5.0;
    let span =
        |harness: &Harness<Page>| highlight(harness, x, apple.y - 40.0, apricot.bottom() + 40.0);
    harness.key(Key::Down);
    harness.advance(Duration::from_millis(50));
    let moving = span(&harness).expect("the highlight is moving");
    assert!(
        moving.0 > apple.y && moving.0 < apricot.y,
        "between rows: {moving:?}"
    );
    harness.key(Key::Up);
    assert_eq!(
        span(&harness),
        Some(moving),
        "it carries on from where it is"
    );
    harness.advance(Duration::from_millis(400));
    assert_eq!(span(&harness), row_span(apple));
}

#[test]
fn the_highlight_stays_with_its_row_as_the_list_scrolls_and_clips() {
    const LONG: [(usize, &str); 16] = [
        (0, "Option 00"),
        (1, "Option 01"),
        (2, "Option 02"),
        (3, "Option 03"),
        (4, "Option 04"),
        (5, "Option 05"),
        (6, "Option 06"),
        (7, "Option 07"),
        (8, "Option 08"),
        (9, "Option 09"),
        (10, "Option 10"),
        (11, "Option 11"),
        (12, "Option 12"),
        (13, "Option 13"),
        (14, "Option 14"),
        (15, "Option 15"),
    ];

    struct Long {
        value: usize,
    }

    impl App for Long {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.button("Other");
            ui.combobox(&mut self.value, &LONG).w(200);
        }
    }

    let mut harness = Harness::with(Setup::new().size(400, 300).motion(true), Long { value: 0 });
    harness.click_at(harness.only(Role::ComboBox).center());
    harness.settle();
    let panel = harness.only(Role::ListBox).rect();
    let at = rect_center(panel);
    // The pointer rests in the list: it takes over the highlight only when it moves, so the
    // keyboard and the scrolls below leave the active option alone.
    harness.move_to(at);
    harness.settle();
    let on = harness
        .all(Role::ListBoxOption)
        .into_iter()
        .find(|row| row.rect().y <= at.1 && at.1 < row.rect().bottom())
        .and_then(|row| row.node.position_in_set())
        .expect("the pointer is over an option");
    for _ in on..8 {
        harness.key(Key::Down);
    }
    harness.settle();
    let active = harness.get(Role::ListBoxOption, "Option 08").rect();
    let x = active.x + 5.0;
    let span = |harness: &Harness<Long>| highlight(harness, x, panel.y, panel.bottom());
    assert_eq!(span(&harness), row_span(active));

    // Scrolling the list moves the highlight with its row at once.
    harness.scroll_at(at, 0.0, 28.0);
    let active = harness.get(Role::ListBoxOption, "Option 08").rect();
    assert_eq!(span(&harness), row_span(active));
    harness.scroll_at(at, 0.0, -28.0);
    let active = harness.get(Role::ListBoxOption, "Option 08").rect();
    assert_eq!(span(&harness), row_span(active));

    // A scroll while the highlight is moving carries it along with its rows.
    harness.key(Key::Down);
    harness.advance(Duration::from_millis(50));
    let moving = span(&harness).expect("the highlight is moving");
    let next = harness.get(Role::ListBoxOption, "Option 09").rect().y;
    harness.scroll_at(at, 0.0, 28.0);
    let moved = span(&harness).expect("the highlight is still shown");
    let next = next - harness.get(Role::ListBoxOption, "Option 09").rect().y;
    assert_ne!(next, 0.0, "the list scrolled");
    assert_eq!(moved.0, moving.0 - next);
    harness.advance(Duration::from_millis(400));
    let active = harness.get(Role::ListBoxOption, "Option 09").rect();
    assert_eq!(span(&harness), row_span(active));

    // Scrolled out of view, the highlight is clipped away with its row.
    harness.scroll_at(at, 0.0, -400.0);
    harness.settle();
    let panel = harness.only(Role::ListBox).rect();
    assert_eq!(highlight(&harness, x, panel.y, panel.bottom()), None);
}

#[test]
fn filtering_out_the_active_option_drops_the_highlight() {
    let mut harness = window(Page::default());
    open(&mut harness);
    let apple = harness.get(Role::ListBoxOption, "Apple").rect();
    let x = apple.x + 5.0;
    let panel = harness.only(Role::ListBox).rect();
    assert!(highlight(&harness, x, panel.y, panel.bottom()).is_some());
    harness.type_text("zz");
    harness.frame();
    assert!(options(&harness).is_empty());
    assert_eq!(highlight(&harness, x, panel.y, panel.bottom()), None);
}

#[test]
fn a_field_over_a_combobox_scrolled_out_of_view_takes_the_press() {
    #[derive(Default)]
    struct Scrolled {
        name: String,
        fruit: u8,
    }

    impl App for Scrolled {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.text_input(&mut self.name).w(200);
            ui.scroll().h(80).children(|ui| {
                ui.combobox(&mut self.fruit, &FRUITS).w(200);
                ui.column().h(200);
            });
        }
    }

    let mut harness = window(Scrolled::default());
    // The combobox scrolls up under the field.
    harness.scroll_at((50.0, 60.0), 0.0, 40.0);
    harness.click_at(harness.only(Role::TextInput).center());
    harness.type_text("Kiwi");
    assert_eq!(harness.app.name, "Kiwi");
}

/// When the app lowercases the value of a free text combobox.
#[derive(Default, Clone, Copy)]
enum Tidy {
    #[default]
    Never,
    AsItChanges,
    WhenBlurred,
}

/// A domain to pick or to type: a combobox in free text mode, whose options are shown without
/// their `.com`.
#[derive(Default)]
struct Domain {
    known: [(String, String); 3],
    off: &'static [&'static str],
    value: String,
    changes: u32,
    submits: u32,
    pastes: u32,
    blurs: u32,
    tidy: Tidy,
    /// Asked for with `creatable`, to see that free text mode offers no row to create the text.
    created: Option<String>,
}

impl App for Domain {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        // The button above keeps the list below the combobox.
        ui.button("Other");
        let off: Vec<String> = self.off.iter().map(|domain| (*domain).to_owned()).collect();
        let field = ui
            .combobox(&mut self.value, &self.known)
            .placeholder("Domain")
            .aria_label("Email domain")
            .creatable(&mut self.created)
            .free_text()
            .w(200);
        let field = field.when(!self.off.is_empty(), |field| field.disabled_options(&off));
        let field = field.response();
        self.changes += u32::from(field.changed());
        self.submits += u32::from(field.submitted());
        self.pastes += u32::from(field.pasted());
        self.blurs += u32::from(field.lost_focus());
        let tidy = match self.tidy {
            Tidy::Never => false,
            Tidy::AsItChanges => field.changed() || field.lost_focus(),
            Tidy::WhenBlurred => field.lost_focus(),
        };
        if tidy {
            self.value = self.value.to_lowercase();
        }
    }
}

fn domains(tidy: Tidy) -> Harness<Domain> {
    window(Domain {
        known: ["gmail.com", "outlook.com", "hotmail.com"].map(|domain| {
            (
                domain.to_owned(),
                domain.trim_end_matches(".com").to_owned(),
            )
        }),
        tidy,
        ..Domain::default()
    })
}

/// The combobox of a page, read as its user sees it.
trait FieldExt {
    /// The text the field shows.
    fn shown(&self) -> Option<String>;

    /// Whether the list of the combobox is open.
    fn expanded(&self) -> bool;

    /// The text the field shows, whether the list is open, and whether the field has the focus.
    fn field(&self) -> (Option<String>, bool, bool);

    /// Tabs to the field of the combobox, which selects its text.
    fn focus_field(&mut self);

    /// The text the combobox named `name` shows.
    fn shown_text(&self, name: &str) -> Option<String>;
}

impl<A: App> FieldExt for Harness<A> {
    fn shown(&self) -> Option<String> {
        self.only(Role::ComboBox).node.value().map(str::to_owned)
    }

    fn expanded(&self) -> bool {
        self.only(Role::ComboBox).node.is_expanded() == Some(true)
    }

    fn field(&self) -> (Option<String>, bool, bool) {
        let field = self.only(Role::ComboBox);
        let text = field.node.value().map(str::to_owned);
        (text, self.expanded(), self.focused() == Some(field))
    }

    fn focus_field(&mut self) {
        self.key(Key::Tab);
        self.key(Key::Tab);
        assert_eq!(self.focused(), Some(self.only(Role::ComboBox)));
    }

    fn shown_text(&self, name: &str) -> Option<String> {
        self.get(Role::ComboBox, name).node.value().map(str::to_owned)
    }
}

#[test]
fn a_free_text_combobox_shows_a_value_that_is_no_option() {
    let mut harness = domains(Tidy::Never);
    let node = harness.only(Role::ComboBox).node;
    assert_eq!((node.value(), node.placeholder()), (None, Some("Domain")));
    harness.app.value = "example.org".to_owned();
    harness.frame();
    let node = harness.only(Role::ComboBox).node;
    assert_eq!(
        (node.value(), node.placeholder()),
        (Some("example.org"), None)
    );
    // An option is shown by its text, and an emptied value by the placeholder.
    harness.app.value = "gmail.com".to_owned();
    harness.frame();
    assert_eq!(harness.shown().as_deref(), Some("gmail"));
    harness.app.value.clear();
    harness.frame();
    let node = harness.only(Role::ComboBox).node;
    assert_eq!((node.value(), node.placeholder()), (None, Some("Domain")));
}

#[test]
fn free_text_shows_the_placeholder_as_soon_as_the_field_is_emptied() {
    let mut harness = domains(Tidy::Never);
    harness.focus_field();
    harness.type_text("a");
    assert_eq!(harness.shown().as_deref(), Some("a"));
    // The frame the last character goes, not the one after.
    harness.key(Key::Backspace);
    let node = harness.only(Role::ComboBox).node;
    assert_eq!((node.value(), node.placeholder()), (None, Some("Domain")));
    harness.type_text("b");
    assert_eq!(harness.shown().as_deref(), Some("b"));
}

#[test]
fn free_text_follows_the_typing_and_enter_chooses_or_submits() {
    let mut harness = domains(Tidy::Never);
    harness.focus_field();
    // Enter with the list closed submits the text, here the empty one.
    harness.key(Key::Enter);
    assert_eq!((harness.app.submits, harness.app.changes), (1, 0));
    harness.type_text("out");
    assert_eq!(harness.app.value, "out");
    assert_eq!(harness.field(), (Some("out".to_owned()), true, true));
    assert_eq!(options(&harness), ["outlook"]);
    // Enter on the match chooses it, and is no submission.
    harness.key(Key::Enter);
    assert_eq!(
        (
            harness.app.value.as_str(),
            harness.app.submits,
            harness.app.changes
        ),
        ("outlook.com", 1, 2)
    );
    assert_eq!(harness.field(), (Some("outlook".to_owned()), false, true));
    // The choice is selected, so typing replaces it; matching nothing, Enter submits it.
    harness.type_text("zz");
    assert!(options(&harness).is_empty());
    harness.key(Key::Enter);
    assert_eq!((harness.app.value.as_str(), harness.app.submits), ("zz", 2));
    assert_eq!(harness.field(), (Some("zz".to_owned()), false, true));
    harness.key(Key::Enter);
    assert_eq!((harness.app.value.as_str(), harness.app.submits), ("zz", 3));
    // Text and Enter in one frame: the text is taken first, and Enter acts on the list it leaves.
    harness.ctx.input.text.push_str("qq");
    harness.key(Key::Enter);
    assert_eq!(
        (harness.app.value.as_str(), harness.app.submits),
        ("zzqq", 4)
    );
    harness.shortcut(Shortcut::command('a'));
    harness.ctx.input.text.push_str("out");
    harness.key(Key::Enter);
    assert_eq!(
        (harness.app.value.as_str(), harness.app.submits),
        ("outlook.com", 4)
    );
}

#[test]
fn free_text_takes_what_an_input_method_commits() {
    let mut harness = domains(Tidy::Never);
    harness.focus_field();
    assert!(harness.compose("nihao").ime);
    assert_eq!((harness.app.value.as_str(), harness.app.changes), ("", 0));
    harness.type_text("你好");
    assert_eq!(
        (harness.app.value.as_str(), harness.app.changes),
        ("你好", 1)
    );
    harness.key(Key::Escape);
    assert!(harness.app.value.is_empty());
}

#[test]
fn enter_submits_the_text_when_no_option_can_be_chosen() {
    let mut harness = window(Domain {
        known: [
            ("gmail.com", "Gmail"),
            ("outlook.com", "Outlook"),
            ("hotmail.com", "Hotmail"),
        ]
        .map(|(domain, text)| (domain.to_owned(), text.to_owned())),
        off: &["outlook.com", "gmail.com", "hotmail.com"],
        ..Domain::default()
    });
    harness.focus_field();
    harness.type_text("out");
    assert_eq!(options(&harness), ["Outlook"]);
    harness.key(Key::Enter);
    assert_eq!(
        (
            harness.app.value.as_str(),
            harness.app.submits,
            harness.app.changes
        ),
        ("out", 1, 1)
    );
    assert!(!harness.expanded());
}

#[test]
fn a_change_the_app_makes_to_the_value_waits_until_the_typing_ends() {
    let mut harness = domains(Tidy::AsItChanges);
    harness.focus_field();
    harness.type_text("Out");
    assert_eq!(harness.app.value, "out", "the app lowercased it at once");
    assert_eq!(harness.shown().as_deref(), Some("Out"));
    // The caret is where the typing left it, in the text as typed.
    harness.key(Key::Home);
    harness.type_text("x");
    assert_eq!(harness.shown().as_deref(), Some("xOut"));
    assert_eq!(harness.app.value, "xout");
    // Once the focus leaves, the field shows the value as the app left it.
    harness.click(Role::Button, "Other");
    assert_eq!(harness.app.blurs, 1);
    assert_eq!(harness.field(), (Some("xout".to_owned()), false, false));
}

#[test]
fn losing_the_focus_hands_the_text_over_for_the_app_to_normalize() {
    let mut harness = domains(Tidy::WhenBlurred);
    harness.focus_field();
    harness.type_text("Ex");
    assert_eq!((harness.app.value.as_str(), harness.app.blurs), ("Ex", 0));
    // Text and the key that leaves in one frame: the value is the text when the focus goes.
    harness.ctx.input.text.push('a');
    harness.key(Key::Tab);
    harness.frame();
    assert_eq!((harness.app.value.as_str(), harness.app.blurs), ("exa", 1));
    harness.frame();
    assert_eq!(harness.field(), (Some("exa".to_owned()), false, false));
}

#[test]
fn a_paste_into_free_text_is_reported_with_the_text_in_the_value() {
    let mut harness = domains(Tidy::WhenBlurred);
    harness.focus_field();
    harness.ctx.input.shortcuts.push(Shortcut::command('v'));
    harness.type_text("Example.COM");
    assert_eq!(
        (
            harness.app.pastes,
            harness.app.changes,
            harness.app.value.as_str()
        ),
        (1, 1, "Example.COM")
    );
    assert_eq!(harness.shown().as_deref(), Some("Example.COM"));
    // With nothing on the clipboard it is reported as well, changing nothing.
    harness.shortcut(Shortcut::command('v'));
    assert_eq!((harness.app.pastes, harness.app.changes), (2, 1));
    harness.click(Role::Button, "Other");
    assert_eq!(harness.shown().as_deref(), Some("example.com"));
}

#[test]
fn escape_puts_back_the_value_the_typing_began_with() {
    // From an empty field, Escape empties it again.
    let mut harness = domains(Tidy::Never);
    harness.focus_field();
    harness.type_text("q");
    assert_eq!(harness.app.value, "q");
    harness.key(Key::Escape);
    assert!(harness.app.value.is_empty());
    let node = harness.only(Role::ComboBox).node;
    assert_eq!((node.value(), node.placeholder()), (None, Some("Domain")));

    let mut harness = domains(Tidy::Never);
    harness.app.value = "gmail.com".to_owned();
    harness.frame();
    // With the list open and nothing typed, Escape changes nothing.
    open(&mut harness);
    harness.key(Key::Escape);
    assert_eq!(
        (harness.app.value.as_str(), harness.app.changes),
        ("gmail.com", 0)
    );
    harness.focus_field();
    harness.type_text("out");
    assert_eq!(harness.app.value, "out");
    harness.key(Key::Escape);
    assert_eq!(harness.app.value, "gmail.com");
    assert_eq!(
        harness.app.changes, 2,
        "each edit, then putting the value back"
    );
    assert_eq!(harness.field(), (Some("gmail".to_owned()), false, true));
    // What Enter submitted is what the next typing goes back to.
    harness.shortcut(Shortcut::command('a'));
    harness.type_text("zz");
    harness.key(Key::Enter);
    assert_eq!(harness.app.value, "zz");
    harness.shortcut(Shortcut::command('a'));
    harness.type_text("qq");
    harness.key(Key::Escape);
    assert_eq!(harness.app.value, "zz");
    assert_eq!(harness.shown().as_deref(), Some("zz"));
}

#[test]
fn escape_cancels_edits_delivered_with_it() {
    let mut harness = domains(Tidy::Never);
    harness.app.value = "gmail.com".to_owned();
    harness.focus_field();
    // The first character and Escape may arrive together, before the list has opened.
    harness.ctx.input.text.push('a');
    harness.key(Key::Escape);
    assert_eq!(harness.field(), (Some("gmail".to_owned()), false, true));
    assert_eq!(harness.app.changes, 0);

    harness.type_text("x");
    harness.ctx.input.text.push_str("new");
    harness.key(Key::Escape);
    assert_eq!(harness.field(), (Some("gmail".to_owned()), false, true));
    assert_eq!(
        (harness.app.value.as_str(), harness.app.changes),
        ("gmail.com", 2)
    );

    // An edit key in the same batch must not delete part of the restored label either.
    harness.type_text("x");
    harness.ctx.input.push_key(Key::Backspace);
    harness.key(Key::Escape);
    assert_eq!(harness.field(), (Some("gmail".to_owned()), false, true));
    assert_eq!(harness.app.value, "gmail.com");

    // Cancelling also discards the edits when the last one left the label in the field.
    harness.shortcut(Shortcut::command('a'));
    harness.type_text("discard");
    harness.shortcut(Shortcut::command('a'));
    harness.type_text("gmail");
    harness.key(Key::Escape);
    harness.key(Key::Undo);
    assert_eq!(harness.app.value, "gmail.com");
}

#[test]
fn escape_without_editing_keeps_the_apps_new_value() {
    let mut harness = domains(Tidy::Never);
    harness.focus_field();
    harness.key(Key::Down);
    harness.app.value = "other.org".to_owned();
    harness.key(Key::Escape);
    assert_eq!(harness.field(), (Some("other.org".to_owned()), false, true));
    assert_eq!(harness.app.changes, 0);
}

#[test]
fn free_text_offers_no_row_to_create_the_text() {
    let mut harness = domains(Tidy::Never);
    harness.focus_field();
    harness.type_text("o");
    assert_eq!(options(&harness), ["outlook", "hotmail"]);
    harness.type_text("zz");
    assert!(options(&harness).is_empty());
    harness.get(Role::Label, "No results");
    harness.key(Key::Enter);
    assert_eq!(
        (harness.app.value.as_str(), harness.app.created.is_none()),
        ("ozz", true)
    );
}

#[test]
fn a_free_text_combobox_is_named_and_expands_as_any_combobox() {
    let mut harness = domains(Tidy::Never);
    assert_eq!(harness.only(Role::ComboBox).name(), Some("Email domain"));
    assert!(!harness.expanded());
    harness.click_at(harness.only(Role::ComboBox).center());
    harness.frame();
    assert_eq!(harness.only(Role::ListBox).node.size_of_set(), Some(3));
    assert_eq!(options(&harness), ["gmail", "outlook", "hotmail"]);
    assert!(harness.expanded());
    harness.click(Role::ListBoxOption, "hotmail");
    harness.frame();
    assert_eq!(
        (harness.app.value.as_str(), harness.app.created.is_none()),
        ("hotmail.com", true)
    );
    assert_eq!(harness.field(), (Some("hotmail".to_owned()), false, true));
}

#[test]
fn a_multiple_combobox_ignores_free_text() {
    #[derive(Default)]
    struct Tags {
        chosen: Vec<String>,
        known: [(String, String); 3],
        changes: u32,
    }

    impl App for Tags {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.button("Other");
            let combobox = ui.multi_combobox(&mut self.chosen, &self.known);
            self.changes += u32::from(combobox.free_text().changed());
        }
    }

    let known = ["gmail.com", "outlook.com", "hotmail.com"].map(|domain| {
        (
            domain.to_owned(),
            domain.trim_end_matches(".com").to_owned(),
        )
    });
    let mut harness = window(Tags {
        known,
        ..Tags::default()
    });
    open(&mut harness);
    harness.type_text("zz");
    assert!(harness.app.chosen.is_empty());
    assert_eq!(harness.app.changes, 0);
    assert_eq!(harness.only(Role::ComboBox).node.value(), Some("zz"));
}

#[test]
fn enter_after_an_opening_arrow_only_chooses() {
    let mut harness = window(Page {
        fruit: 3,
        ..Page::default()
    });
    harness.focus_field();
    harness.ctx.input.push_key(Key::Down);
    harness.key(Key::Enter);
    assert_eq!((harness.app.fruit, harness.app.submits), (3, 0));
    assert!(!harness.expanded());

    let mut harness = domains(Tidy::Never);
    harness.focus_field();
    harness.ctx.input.push_key(Key::Down);
    harness.ctx.input.push_key(Key::Down);
    harness.key(Key::Enter);
    assert_eq!(
        (harness.app.value.as_str(), harness.app.submits),
        ("outlook.com", 0)
    );
}

#[test]
fn enter_after_an_empty_paste_submits_the_closed_field() {
    let mut harness = window(Page::default());
    harness.focus_field();
    harness.ctx.input.push_shortcut(Shortcut::command('v'));
    harness.key(Key::Enter);
    assert_eq!((harness.app.pastes, harness.app.submits), (1, 1));
    assert!(!harness.expanded());
}

#[test]
fn enter_with_the_last_edit_chooses_the_first_enabled_match() {
    let mut harness = domains(Tidy::Never);
    harness.app.off = &["outlook.com"];
    harness.focus_field();
    harness.ctx.input.text.push('o');
    harness.key(Key::Enter);
    assert_eq!(
        (harness.app.value.as_str(), harness.app.submits),
        ("hotmail.com", 0)
    );
}

#[test]
fn enter_uses_the_matches_left_by_editing_keys_in_the_same_frame() {
    for edit in [Key::Backspace, Key::Delete, Key::Undo] {
        let mut harness = domains(Tidy::Never);
        harness.focus_field();
        harness.type_text("out");
        harness.ctx.input.push_shortcut(Shortcut::command('v'));
        harness.type_text("z");
        if edit == Key::Delete {
            harness.key(Key::Left);
        }
        harness.ctx.input.push_key(edit);
        harness.key(Key::Enter);
        assert_eq!(harness.app.value, "outlook.com", "{edit:?}");
        assert_eq!(harness.app.submits, 0);
    }
}

#[test]
fn submitting_with_the_last_character_closes_the_list_in_that_frame() {
    let mut harness = domains(Tidy::AsItChanges);
    harness.focus_field();
    harness.ctx.input.text.push_str("ZZ");
    harness.key(Key::Enter);
    assert_eq!(harness.app.submits, 1);
    assert_eq!(harness.field(), (Some("zz".to_owned()), false, true));
    assert!(harness.all(Role::ListBox).is_empty());
}

#[test]
fn replacing_the_label_with_the_bound_value_only_changes_the_filter() {
    let mut harness = domains(Tidy::Never);
    harness.app.value = "outlook.com".to_owned();
    harness.focus_field();
    harness.type_text("outlook.com");
    assert_eq!(harness.app.changes, 0);
    assert_eq!(
        harness.field(),
        (Some("outlook.com".to_owned()), true, true)
    );
    assert!(options(&harness).is_empty());
}

#[test]
fn enter_in_a_closed_field_is_submitted_without_opening_the_list() {
    let mut harness = window(Page::default());
    harness.focus_field();
    harness.key(Key::Enter);
    assert_eq!((harness.app.submits, harness.app.changes), (1, 0));
    assert_eq!(harness.only(Role::ComboBox).node.is_expanded(), Some(false));
}

#[test]
fn enter_choosing_an_option_is_not_a_submission() {
    let mut harness = window(Page::default());
    open(&mut harness);
    harness.key(Key::Down);
    harness.key(Key::Enter);
    assert_eq!((harness.app.fruit, harness.app.submits), (2, 0));
    // Nor is Enter on a list with nothing in it to choose.
    harness.type_text("zz");
    harness.key(Key::Enter);
    assert_eq!((harness.app.fruit, harness.app.submits), (2, 0));
}

#[test]
fn a_paste_into_the_field_is_reported_while_only_choosing() {
    let mut harness = window(Page::default());
    harness.focus_field();
    harness.ctx.input.shortcuts.push(Shortcut::command('v'));
    harness.type_text("ap");
    assert_eq!(
        (harness.app.pastes, harness.app.changes, harness.app.fruit),
        (1, 0, 0),
        "the paste filters, and changes no value"
    );
    assert_eq!(options(&harness), ["Apple", "Apricot", "Grape"]);
}

#[test]
fn a_value_changed_from_outside_shows_once_the_typing_ends() {
    let mut harness = domains(Tidy::Never);
    harness.focus_field();
    harness.type_text("out");
    harness.app.value = "other.org".to_owned();
    harness.frame();
    // The typing goes on from the text as typed, and the value is the app's until the next edit.
    assert_eq!(harness.shown().as_deref(), Some("out"));
    assert_eq!(harness.app.value, "other.org");
    harness.type_text("l");
    assert_eq!(
        harness.app.value, "outl",
        "the next edit writes the text back"
    );
    harness.click(Role::Button, "Other");
    assert_eq!(harness.shown().as_deref(), Some("outl"));
    // At rest, the field follows the value.
    harness.app.value = "other.org".to_owned();
    harness.frame();
    assert_eq!(harness.shown().as_deref(), Some("other.org"));
}

#[test]
fn arrows_and_enter_choose_from_the_options_in_free_text() {
    let mut harness = domains(Tidy::Never);
    harness.app.value = "example.org".to_owned();
    harness.frame();
    harness.focus_field();
    // An arrow opens the list on every option, and Enter takes the one it rests on.
    harness.key(Key::Down);
    assert_eq!(options(&harness), ["gmail", "outlook", "hotmail"]);
    harness.key(Key::Enter);
    assert_eq!(
        (harness.app.value.as_str(), harness.app.submits),
        ("gmail.com", 0)
    );
    // The arrows move through the matches, and Enter takes the one they reach.
    harness.type_text("o");
    assert_eq!(options(&harness), ["outlook", "hotmail"]);
    harness.key(Key::Down);
    harness.key(Key::Enter);
    assert_eq!(harness.app.value, "hotmail.com");
    // Text that is an option's, whatever its case, chooses that option over the text as typed.
    harness.type_text("OUTLOOK");
    harness.key(Key::Enter);
    assert_eq!(
        (harness.app.value.as_str(), harness.app.submits),
        ("outlook.com", 0)
    );
}

#[test]
fn undo_in_the_field_reaches_the_value() {
    let mut harness = domains(Tidy::Never);
    harness.focus_field();
    harness.type_text("a");
    // A paste is an undo step of its own, apart from the typing before it.
    harness.ctx.input.shortcuts.push(Shortcut::command('v'));
    harness.type_text("b");
    assert_eq!(harness.app.value, "ab");
    harness.shortcut(Shortcut::command('z'));
    assert_eq!((harness.app.value.as_str(), harness.app.changes), ("a", 3));
    assert_eq!(harness.shown().as_deref(), Some("a"));
}

#[test]
fn undo_restores_an_options_value_even_when_its_label_is_typed_literally() {
    let mut harness = domains(Tidy::Never);
    harness.app.value = "outlook.com".to_owned();
    harness.focus_field();
    harness.type_text("outlook");
    assert_eq!(harness.app.value, "outlook");
    harness.key(Key::Undo);
    assert_eq!(harness.app.value, "outlook.com");
    assert_eq!(harness.shown().as_deref(), Some("outlook"));
    harness.key(Key::Redo);
    assert_eq!(harness.app.value, "outlook");

    harness.ctx.input.shortcuts.push(Shortcut::command('v'));
    harness.type_text("xyz");
    harness.key(Key::Undo);
    assert_eq!(harness.app.value, "outlook");
    harness.key(Key::Undo);
    harness.click(Role::Button, "Other");
    assert_eq!(harness.app.value, "outlook.com");
}

#[test]
fn with_no_options_at_all_a_free_text_combobox_is_a_field_that_submits() {
    #[derive(Default)]
    struct Bare {
        value: String,
        submits: u32,
    }

    impl App for Bare {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let known: [(String, String); 0] = [];
            let field = ui
                .combobox(&mut self.value, &known)
                .placeholder("Anything")
                .free_text()
                .w(200)
                .response();
            self.submits += u32::from(field.submitted());
        }
    }

    let mut harness = window(Bare::default());
    harness.focus_field();
    harness.type_text("a");
    assert_eq!(harness.only(Role::ListBox).node.size_of_set(), Some(0));
    harness.key(Key::Enter);
    assert_eq!(
        (
            harness.app.value.as_str(),
            harness.app.submits,
            harness.expanded()
        ),
        ("a", 1, false)
    );
}

/// The pixels a page is drawn with.
trait PixelsExt {
    /// The colors of the pixels at `points`, as `0xRRGGBB`.
    fn colors(&self, points: &[(f32, f32)]) -> Vec<u32>;

    /// The colors down the middle of the top edge of `rect`: the focus ring, then the border.
    fn top_edge(&self, rect: Rect) -> Vec<u32>;

    /// The colors of the border of the open list and of its surface just inside.
    fn list_colors(&self) -> Vec<u32>;
}

impl<A: App> PixelsExt for Harness<A> {
    fn colors(&self, points: &[(f32, f32)]) -> Vec<u32> {
        let image = self.snapshot();
        let width = image.width as usize;
        points
            .iter()
            .map(|&(x, y)| image.pixels[y as usize * width + x as usize] & 0x00ff_ffff)
            .collect()
    }

    fn top_edge(&self, rect: Rect) -> Vec<u32> {
        let x = rect.x + rect.w / 2.0;
        self.colors(&[
            (x, rect.y - 4.0),
            (x, rect.y - 3.0),
            (x, rect.y - 2.0),
            (x, rect.y - 1.0),
            (x, rect.y),
        ])
    }

    fn list_colors(&self) -> Vec<u32> {
        let rect = self.only(Role::ListBox).rect();
        self.colors(&[
            (rect.x + rect.w / 2.0, rect.y),
            (rect.x + 3.0, rect.y + 3.0),
        ])
    }
}

/// A combobox that only chooses and one in free text mode, apart so that neither's list is over
/// the other, over the same background.
#[derive(Default)]
struct Pair {
    fruit: u8,
    text: String,
    /// The two fields, border included, as the comboboxes' own responses report them.
    fields: (Rect, Rect),
}

impl App for Pair {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let domains = ["gmail.com", "outlook.com", "hotmail.com"]
            .map(|domain| (domain.to_owned(), domain.trim_end_matches(".com")));
        ui.container(Style::column().p(16).w_fill().h_fill()).children(|ui| {
            ui.row().gap(60).children(|ui| {
                let a = ui
                    .combobox(&mut self.fruit, &FRUITS)
                    .placeholder("Pick")
                    .aria_label("Pick")
                    .w(150)
                    .response();
                let b = ui
                    .combobox(&mut self.text, &domains)
                    .placeholder("Type")
                    .aria_label("Type")
                    .free_text()
                    .w(150)
                    .response();
                self.fields = (a.rect(), b.rect());
            });
        });
    }
}

fn pair(motion: bool) -> Harness<Pair> {
    Harness::with(
        Setup::new().size(400, 300).motion(motion),
        Pair {
            fruit: 1,
            text: "example.org".to_owned(),
            ..Pair::default()
        },
    )
}

#[test]
fn a_free_text_combobox_is_drawn_as_any_combobox() {
    let mut harness = pair(false);
    let (a, b) = harness.app.fields;
    assert_eq!(
        (harness.shown_text("Pick"), harness.shown_text("Type")),
        (Some("Apple".to_owned()), Some("example.org".to_owned()))
    );

    // The field at rest, hovered, and focused by Tab.
    let rest = harness.top_edge(a);
    assert_eq!(harness.top_edge(b), rest, "at rest");
    harness.move_to(rect_center(a));
    let hovered = harness.top_edge(a);
    harness.move_to(rect_center(b));
    assert_ne!(hovered, rest, "the sample sees the hover");
    assert_eq!(harness.top_edge(b), hovered, "hovered");
    harness.leave();
    harness.key(Key::Tab);
    let focused = harness.top_edge(a);
    harness.key(Key::Tab);
    assert_ne!(focused, hovered, "the sample sees the focus");
    assert_eq!(harness.top_edge(b), focused, "focused");
    // Typing, with the list open under the field.
    harness.type_text("exa");
    let typing = harness.top_edge(b);
    harness.key(Key::Tab);
    harness.type_text("ap");
    assert_eq!(harness.top_edge(a), typing, "typing with the list open");

    // The list: opened by a click on each, and with no option matching.
    harness.key(Key::Escape);
    harness.click_at(rect_center(a));
    let list = harness.list_colors();
    harness.key(Key::Escape);
    harness.click_at(rect_center(b));
    assert_eq!(harness.list_colors(), list, "open under either field");
    harness.type_text("zz");
    assert!(options(&harness).is_empty());
    assert_eq!(harness.list_colors(), list, "with no results");

    // With motion on, the list fades in the same way under either field.
    let mut harness = pair(true);
    let (a, b) = harness.app.fields;
    harness.click_at(rect_center(a));
    harness.advance(Duration::from_millis(40));
    let fading = harness.list_colors();
    harness.settle();
    let shown = harness.list_colors();
    assert_ne!(fading, shown, "the sample sees the fade");
    harness.key(Key::Escape);
    harness.settle();
    harness.click_at(rect_center(b));
    harness.advance(Duration::from_millis(40));
    assert_eq!(harness.list_colors(), fading, "fading in");
    harness.settle();
    assert_eq!(harness.list_colors(), shown);
}
