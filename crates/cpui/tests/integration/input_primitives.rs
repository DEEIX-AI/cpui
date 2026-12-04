//! Input primitives: middle and side buttons, full live modifiers, raw key events and pinch.

use crate::common::{Driver, center};
use cpui::accesskit::Role;
use cpui::{App, Key, KeyEvent, KeyState, LogicalKey, ModifierKey, Mods, PhysicalKey, Style, Ui};

#[derive(Default)]
struct InputApp {
    middle_clicks: u32,
    backs: u32,
    forwards: u32,
    pinch_total: f32,
    alt_seen: bool,
    focused_events: Vec<KeyEvent>,
    global_shift_taps: u32,
}

impl App for InputApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if ui.back_pressed() {
            self.backs += 1;
        }
        if ui.forward_pressed() {
            self.forwards += 1;
        }
        self.pinch_total += ui.pinch();
        if ui.input().mods.alt {
            self.alt_seen = true;
        }
        for &event in &ui.input().key_events {
            if event.state == KeyState::Pressed
                && !event.repeat
                && event.key == Some(LogicalKey::Modifier(ModifierKey::Shift))
            {
                self.global_shift_taps += 1;
            }
        }
        ui.container(Style::column().p(20).gap(8)).children(|ui| {
            if ui.button("main.rs").middle_clicked() {
                self.middle_clicks += 1;
            }
            let editor = ui.custom_area(0, 120, 40).focusable().response();
            self.focused_events.extend_from_slice(ui.key_events_on(&editor));
        });
    }
}

#[test]
fn middle_click_completes_only_when_released_on_the_same_widget() {
    let mut d = Driver::new(InputApp::default());
    let at = center(&d.node(Role::Button, "main.rs"));

    // Press and release on the tab -> middle click.
    d.ctx.input.pointer = Some(at);
    (d.ctx.input.middle_pressed, d.ctx.input.middle_down) = (true, true);
    d.frame();
    (d.ctx.input.middle_released, d.ctx.input.middle_down) = (true, false);
    d.frame();
    assert_eq!(d.app.middle_clicks, 1);

    // Press on the tab, release outside -> no middle click.
    d.ctx.input.pointer = Some(at);
    (d.ctx.input.middle_pressed, d.ctx.input.middle_down) = (true, true);
    d.frame();
    d.ctx.input.pointer = Some((350.0, 250.0));
    (d.ctx.input.middle_released, d.ctx.input.middle_down) = (true, false);
    d.frame();
    assert_eq!(d.app.middle_clicks, 1);
}

#[test]
fn back_forward_pinch_and_full_mods_flow_through_input() {
    let mut d = Driver::new(InputApp::default());
    d.ctx.input.back = true;
    d.ctx.input.forward = true;
    d.ctx.input.pinch = 0.25;
    d.ctx.input.mods = Mods {
        alt: true,
        ..Mods::default()
    };
    d.frame();
    assert_eq!(d.app.backs, 1);
    assert_eq!(d.app.forwards, 1);
    assert!((d.app.pinch_total - 0.25).abs() < 1e-6);
    assert!(d.app.alt_seen);

    // Per-frame flags and pinch reset automatically.
    d.frame();
    assert_eq!(d.app.backs, 1);
    assert_eq!(d.app.forwards, 1);
    assert!((d.app.pinch_total - 0.25).abs() < 1e-6);
}

#[test]
fn raw_key_events_reach_global_and_focused_custom_area_with_state_repeat_and_physical() {
    let mut d = Driver::new(InputApp::default());

    let shift_tap = KeyEvent {
        state: KeyState::Pressed,
        key: Some(LogicalKey::Modifier(ModifierKey::Shift)),
        physical: Some(PhysicalKey::ShiftLeft),
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
        repeat: false,
    };
    let shift_repeat = KeyEvent {
        repeat: true,
        ..shift_tap
    };
    d.ctx.input.key_events.push(shift_tap);
    d.ctx.input.key_events.push(shift_repeat);
    d.frame();
    assert_eq!(d.app.global_shift_taps, 1, "repeats are distinguishable");
    assert!(
        d.app.focused_events.is_empty(),
        "unfocused custom area gets no raw key events"
    );

    // Focus the custom area via Tab (button -> custom area).
    d.key(Key::Tab);
    d.key(Key::Tab);
    let press_k = KeyEvent {
        state: KeyState::Pressed,
        key: Some(LogicalKey::Char('k')),
        physical: Some(PhysicalKey::KeyK),
        mods: Mods::default(),
        repeat: false,
    };
    let release_k = KeyEvent {
        state: KeyState::Released,
        ..press_k
    };
    d.ctx.input.key_events.extend([press_k, release_k]);
    d.frame();
    assert_eq!(d.app.focused_events, [press_k, release_k]);

    // Cleared on the next frame.
    d.app.focused_events.clear();
    d.frame();
    assert!(d.app.focused_events.is_empty());
}
