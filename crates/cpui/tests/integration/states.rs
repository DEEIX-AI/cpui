//! Hover, press and focus-within looks with motion, and clickable containers.

use std::time::Duration;

use cpui::{App, Color, IconName, MotionEffect, Rect, Response, Sizing, Theme, Ui};
use cpui_test::{Harness, Role, Setup};

use crate::common::{rect_center, sized};

const BASE: u32 = 0xffffff;
const HOVER: u32 = 0x102030;
const ACTIVE: u32 = 0x405060;

#[derive(Default)]
struct Card {
    text: String,
    card: Option<Response>,
    card_clicks: u32,
    button_clicks: u32,
    /// An icon, a progress bar and a spinner in the card, with whether each is hovered; and an
    /// icon on its own.
    shows: [(Rect, bool); 3],
    alone: Rect,
    alone_clicks: u32,
}

impl App for Card {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let card = ui
            .column()
            .w(200)
            .h(120)
            .p(10)
            .gap(10)
            .bg(Color::hex(BASE))
            .hover(|s| s.bg(Color::hex(HOVER)))
            .active(|s| s.bg(Color::hex(ACTIVE)))
            .focus_within(|s| s.border(4, Color::hex(0xff0000)));
        let (_, card) = card.children_with_response(|ui| {
            self.button_clicks += u32::from(ui.button("按钮").clicked());
            ui.text_input(&mut self.text);
            ui.row().gap(10).children(|ui| {
                self.shows = [
                    ui.icon(IconName::Folder).response(),
                    ui.progress(0.5).w(40).response(),
                    ui.spinner().response(),
                ]
                .map(|shown| (shown.rect(), shown.hovered()));
            });
        });
        self.card_clicks += u32::from(card.clicked());
        self.card = Some(card);
        let alone = ui.icon(IconName::Folder).response();
        self.alone = alone.rect();
        self.alone_clicks += u32::from(alone.clicked());
    }
}

fn card() -> Harness<Card> {
    sized(Card::default(), 300.0, 200.0)
}

/// Inside the bottom right corner: the plain card background.
const CORNER: (f32, f32) = (190.0, 110.0);

fn color(harness: &Harness<Card>) -> u32 {
    let image = harness.snapshot();
    image.pixels[(CORNER.1 as u32 * image.width + CORNER.0 as u32) as usize] & 0x00ff_ffff
}

/// The border at the top left.
fn edge(harness: &Harness<Card>) -> u32 {
    let image = harness.snapshot();
    image.pixels[(image.width + 1) as usize] & 0x00ff_ffff
}

#[test]
fn hover_and_press_change_the_look_and_reach_ancestors() {
    let mut harness = card();
    assert_eq!(color(&harness), BASE);
    harness.move_to(CORNER);
    assert_eq!(color(&harness), HOVER);
    assert!(harness.app.card.unwrap().hovered());
    // Over its button the card is still hovered.
    let button = harness.get(Role::Button, "按钮").center();
    harness.move_to(button);
    assert_eq!(color(&harness), HOVER);
    assert!(harness.app.card.unwrap().hovered());
    harness.press_at(button);
    assert_eq!(color(&harness), ACTIVE);
    harness.release_at(button);
    assert_eq!(color(&harness), HOVER);
    harness.move_to((290.0, 190.0));
    assert_eq!(color(&harness), BASE);
}

#[test]
fn hover_and_press_override_individual_edges_without_losing_the_other() {
    struct Row;
    impl App for Row {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.row()
                .size(40, 20)
                .bg(Color::hex(BASE))
                .border(1, Color::hex(0))
                .border_t(2, Color::hex(0))
                .hover(|s| {
                    s.border_t(0, Color::hex(0))
                        .border_b(1, Color::hex(HOVER))
                        .border_r(1, Color::hex(HOVER))
                })
                .active(|s| s.border_l(1, Color::hex(ACTIVE)).border_r(0, Color::hex(0)))
                .children(|ui| {
                    // Untouched sides of the uniform border stay behind the child.
                    ui.row().fill().bg(Color::hex(BASE));
                });
        }
    }
    let mut h = sized(Row, 80.0, 40.0);
    let edges = |h: &Harness<Row>| {
        let s = h.snapshot();
        let at = |x: u32, y: u32| s.pixels[(y * s.width + x) as usize] & 0xffffff;
        (at(20, 19), at(0, 10), at(39, 10), at(20, 0))
    };
    h.move_to((12.0, 12.0));
    assert_eq!(edges(&h), (HOVER, BASE, HOVER, BASE));
    h.press();
    assert_eq!(edges(&h), (HOVER, ACTIVE, BASE, BASE));
    h.release();
    assert_eq!(edges(&h), (HOVER, BASE, HOVER, BASE));
}

#[test]
fn clicks_on_a_control_inside_belong_to_it_and_on_a_decoration_to_the_card() {
    let mut harness = card();
    harness.click_at(CORNER);
    assert_eq!(
        harness.app.card_clicks, 1,
        "a click on the card's empty area"
    );
    harness.click(Role::Button, "按钮");
    assert_eq!(harness.app.button_clicks, 1);
    assert_eq!(
        harness.app.card_clicks, 1,
        "a click on the button goes to the button"
    );
    // What only shows something: the card takes its click, and it is hovered for a tooltip.
    for (i, clicks) in (2..5).enumerate() {
        let shown = rect_center(harness.app.shows[i].0);
        harness.move_to(shown);
        assert!(
            harness.app.shows[i].1 && harness.app.card.unwrap().hovered(),
            "{i}"
        );
        harness.press_at(shown);
        assert_eq!(color(&harness), ACTIVE);
        harness.release_at(shown);
        assert_eq!(harness.app.card_clicks, clicks, "{i}");
    }
    harness.click_at(rect_center(harness.app.alone));
    assert_eq!(
        harness.app.alone_clicks, 1,
        "an icon in no card takes its own click"
    );
}

/// A canvas in a card and art drawn over a button, both letting the pointer through.
#[derive(Default)]
struct Drawn {
    card: Option<Response>,
    card_clicks: u32,
    canvas: Rect,
    button_clicks: u32,
}

impl App for Drawn {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let (_, card) = ui.row().p(10).children_with_response(|ui| {
            self.canvas = ui.canvas(20, 20).pointer_events_none().paint(|_| {}).rect();
        });
        self.card_clicks += u32::from(card.clicked());
        self.card = Some(card);
        ui.row().children(|ui| {
            self.button_clicks += u32::from(ui.button("Open").clicked());
            ui.custom_area(0, Sizing::FILL, Sizing::FILL)
                .absolute()
                .inset(0)
                .pointer_events_none();
        });
    }
}

#[test]
fn drawings_the_pointer_passes_through_leave_their_clicks_to_what_is_under_them() {
    let mut harness = sized(Drawn::default(), 300.0, 200.0);
    harness.click_at(rect_center(harness.app.canvas));
    assert!(harness.app.card.unwrap().hovered());
    assert_eq!(harness.app.card_clicks, 1);
    harness.click(Role::Button, "Open");
    assert_eq!(harness.app.button_clicks, 1);
}

#[test]
fn focus_inside_changes_the_look() {
    let mut harness = card();
    assert_eq!(edge(&harness), BASE);
    harness.click_at(harness.only(Role::TextInput).center());
    harness.move_to((290.0, 190.0));
    assert_eq!(edge(&harness), 0xff0000, "the input holds focus");
}

#[test]
fn state_changes_ease_over_the_motion_duration() {
    let setup = Setup::new().size(300, 200).motion(true);
    let mut harness = Harness::with(setup, Card::default());
    harness.move_to(CORNER);
    harness.advance(Duration::from_millis(16));
    let midway = color(&harness);
    assert!(
        midway != BASE && midway != HOVER,
        "mid transition: {midway:06x}"
    );
    harness.settle();
    assert_eq!(color(&harness), HOVER);
}

#[test]
fn turning_off_scroll_motion_keeps_hover_and_focus_fading() {
    let theme = Theme::light().with_motion_effect(MotionEffect::Scroll, false);
    let setup = Setup::new().size(300, 200).theme(theme).motion(true);
    let mut harness = Harness::with(setup, Card::default());
    harness.move_to(CORNER);
    harness.advance(Duration::from_millis(16));
    let midway = color(&harness);
    assert!(
        midway != BASE && midway != HOVER,
        "hover still fades: {midway:06x}"
    );
    harness.advance(Duration::from_millis(200));
    assert_eq!(color(&harness), HOVER);

    let input = harness.only(Role::TextInput).center();
    harness.click_at(input);
    harness.move_to((290.0, 190.0));
    harness.advance(Duration::from_millis(16));
    let edge_mid = edge(&harness);
    assert!(
        edge_mid != BASE && edge_mid != 0xff0000,
        "focus still fades: {edge_mid:06x}"
    );
    harness.advance(Duration::from_millis(200));
    assert_eq!(edge(&harness), 0xff0000);
}

struct Button;

impl App for Button {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.button("Button");
    }
}

#[test]
fn turning_off_feedback_motion_settles_controls_and_stops_repainting() {
    let setup = Setup::new().size(300, 200).motion(true);
    let mut harness = Harness::with(setup, Button);
    assert!(harness.hover(Role::Button, "Button").repaint, "hover fades");
    harness
        .ctx
        .set_theme(Theme::light().with_motion_effect(MotionEffect::Feedback, false));
    assert!(!harness.frame().repaint, "hover settles at once");
    // Turning it back on restores the fade.
    harness.ctx.set_theme(Theme::light());
    assert!(harness.leave().repaint, "hover fades out again");
}

struct Loading {
    busy: bool,
}

impl App for Loading {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if self.busy {
            ui.spinner();
            ui.progress(None).w(120);
            ui.progress_ring(None);
        }
        ui.button("Save").loading(self.busy);
    }
}

#[test]
fn loading_indicators_stay_still_without_motion_and_resume_with_it() {
    let mut h = sized(Loading { busy: true }, 240.0, 180.0);
    let still = h.snapshot().pixels.clone();
    let frame = h.advance(Duration::from_millis(250));
    assert!(!frame.repaint);
    assert!(frame.wake.is_none());
    assert_eq!(h.snapshot().pixels, still);

    h.ctx.set_theme(Theme::light());
    let moving = h.frame();
    assert!(moving.repaint);
    assert!(moving.wake.is_some());
    assert!(h.snapshot().pixels != still);

    h.app.busy = false;
    h.settle();
    assert!(h.output().wake.is_none());
}
