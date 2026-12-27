use super::*;

#[test]
fn text_after_a_key_waits_for_a_later_pass() {
    let mut input = Input::default();
    input.text.push('x');
    input.push_key(Key::Backspace);
    input.text.push('y');
    input.hold_later();
    assert_eq!(
        (input.text.as_str(), input.keys.as_slice()),
        ("x", &[Key::Backspace][..])
    );
    input.end_frame();
    input.release_held();
    assert_eq!((input.text.as_str(), input.keys.as_slice()), ("y", &[][..]));
}

#[test]
fn keys_after_tab_wait_and_keep_their_place() {
    let mut input = Input::default();
    input.keys.push(Key::Left);
    input.push_key(Key::Tab);
    input.push_key(Key::Backspace);
    input.text.push('z');
    input.hold_later();
    assert_eq!(input.keys, [Key::Left, Key::Tab]);
    input.end_frame();
    input.release_held();
    // Backspace still comes before `z`, so `z` waits once more.
    input.hold_later();
    assert_eq!(
        (input.text.as_str(), input.keys.as_slice()),
        ("", &[Key::Backspace][..])
    );
    input.end_frame();
    input.release_held();
    assert_eq!(input.text, "z");
}

#[test]
fn a_typed_space_stays_with_its_text() {
    let mut input = Input::default();
    input.text.push('a');
    input.push_key(Key::Space);
    input.text.push_str(" b");
    input.hold_later();
    assert_eq!(input.text, "a b");
    assert_eq!(input.keys, [Key::Space]);
}

#[test]
fn text_after_a_space_still_follows_the_key_before_it() {
    let mut input = Input::default();
    input.push_key(Key::Backspace);
    input.push_key(Key::Space);
    input.text.push_str(" x");
    input.hold_later();
    assert_eq!(
        (input.text.as_str(), input.keys.as_slice()),
        ("", &[Key::Backspace][..])
    );
}

#[test]
fn insert_and_delete_copy_paste_and_cut_outside_apple_platforms() {
    let with = |key, ctrl, shift| Shortcut {
        mods: Mods {
            ctrl,
            shift,
            ..Mods::default()
        },
        key: KeyCode::Named(key),
    };
    let (copy, paste, cut) = (
        with(Key::Insert, true, false),
        with(Key::Insert, false, true),
        with(Key::Delete, false, true),
    );
    let expected = match apple() {
        true => (Some(Key::Insert), false, Some(Key::Delete)),
        false => (Some(Key::Copy), true, Some(Key::Cut)),
    };
    assert_eq!((copy.editing(), paste.pastes(), cut.editing()), expected);
}

#[test]
fn pointer_pacer_first_request_is_immediate_and_later_ones_coalesce() {
    let t0 = Instant::now();
    let period = Duration::from_nanos(16_666_667);
    let mut pacer = PointerFramePacer::default();
    assert_eq!(pacer.deadline(), None);

    // First request with no prior frame starts immediately and stays pending until a frame.
    pacer.request(t0);
    assert_eq!(pacer.deadline(), Some(t0));
    pacer.request(t0 + Duration::from_millis(1));
    assert_eq!(
        pacer.deadline(),
        Some(t0),
        "pending request keeps its deadline"
    );
    pacer.frame_started(t0);
    assert_eq!(pacer.deadline(), None);

    // Later requests coalesce to the next start-time slot rather than sliding forward.
    let early = t0 + Duration::from_millis(2);
    pacer.request(early);
    assert_eq!(pacer.deadline(), Some(t0 + period));
    pacer.request(t0 + Duration::from_millis(8));
    pacer.request(t0 + period - Duration::from_nanos(1));
    assert_eq!(pacer.deadline(), Some(t0 + period));

    // A request right after a frame waits for the next interval from that frame's start.
    pacer.frame_started(t0 + period);
    let after = t0 + period + Duration::from_millis(3);
    pacer.request(after);
    assert_eq!(pacer.deadline(), Some(t0 + period + period));
    pacer.frame_started(t0 + period + period);

    // A request arriving a full interval after the last frame start is due immediately.
    pacer.frame_started(t0);
    let late = t0 + period + Duration::from_millis(3);
    pacer.request(late);
    assert_eq!(pacer.deadline(), Some(late));

    // A request arriving while an overdue request is still pending keeps the overdue
    // deadline so the host runs it instead of waiting another interval.
    pacer.frame_started(t0);
    pacer.request(t0 + Duration::from_millis(1));
    pacer.request(t0 + period + Duration::from_millis(4));
    assert_eq!(pacer.deadline(), Some(t0 + period));
}

#[test]
fn pointer_pacer_any_ui_frame_consumes_pending_request() {
    let t0 = Instant::now();
    let period = Duration::from_nanos(16_666_667);
    let mut pacer = PointerFramePacer::default();
    pacer.frame_started(t0);

    let moved = t0 + Duration::from_millis(4);
    pacer.request(moved);
    assert_eq!(pacer.deadline(), Some(t0 + period));

    // A non-pointer UI wake starts a frame earlier than the pointer deadline.
    let wake_frame = t0 + Duration::from_millis(6);
    pacer.frame_started(wake_frame);
    assert_eq!(pacer.deadline(), None);

    // The next move is paced from that frame start, not the earlier one.
    let next_move = wake_frame + Duration::from_millis(2);
    pacer.request(next_move);
    assert_eq!(pacer.deadline(), Some(wake_frame + period));
}

fn simulate_pointer_stream(rate_ns: u64, events: u64) -> (Vec<Instant>, Option<Instant>) {
    let base = Instant::now();
    let mut pacer = PointerFramePacer::default();
    let mut frames = Vec::new();
    for i in 0..events {
        let event_at = base + Duration::from_nanos(rate_ns * i);
        // The host wait wakes at an already scheduled pointer deadline before this event.
        if let Some(deadline) = pacer.deadline().filter(|deadline| *deadline <= event_at) {
            pacer.frame_started(deadline);
            frames.push(deadline);
        }
        pacer.request(event_at);
        // The wait after the event starts a frame whose deadline is already due.
        if let Some(deadline) = pacer.deadline().filter(|deadline| *deadline <= event_at) {
            pacer.frame_started(deadline);
            frames.push(deadline);
        }
    }
    // The last pointer request still has to reach a frame with no further input events.
    let pending_after_last = pacer.deadline();
    if let Some(deadline) = pending_after_last {
        pacer.frame_started(deadline);
        frames.push(deadline);
    }
    assert_eq!(pacer.deadline(), None);
    (frames, pending_after_last)
}

#[test]
fn pointer_pacer_rate_limits_60_120_and_1000_hz_streams_without_starvation() {
    let period = Duration::from_nanos(16_666_667);
    let last_event = |rate_ns: u64, events: u64| Duration::from_nanos(rate_ns * (events - 1));

    // 60 Hz input can start one frame per event, spaced by the pacer interval.
    let (frames_60, pending_60) = simulate_pointer_stream(16_666_667, 60);
    assert_eq!(frames_60.len(), 60);
    assert_eq!(pending_60, None);
    assert!(frames_60.windows(2).all(|pair| pair[1].duration_since(pair[0]) >= period));

    // 120 Hz input is coalesced to ~60 Hz; the last one is flushed after the stream ends.
    let (frames_120, pending_120) = simulate_pointer_stream(8_333_333, 120);
    assert!(
        frames_120.len() >= 55 && frames_120.len() <= 62,
        "{}",
        frames_120.len()
    );
    assert!(frames_120.windows(2).all(|pair| pair[1].duration_since(pair[0]) >= period));
    assert!(
        frames_120.last().unwrap()
            >= &(frames_120.first().copied().unwrap() + last_event(8_333_333, 120)),
        "last event must still reach a frame"
    );
    assert_eq!(pending_120, frames_120.last().copied());

    // 1000 Hz input (one event per millisecond) is coalesced to ~60 frames per second.
    let (frames_1000, pending_1000) = simulate_pointer_stream(1_000_000, 1_000);
    assert!(
        frames_1000.len() >= 58 && frames_1000.len() <= 62,
        "{}",
        frames_1000.len()
    );
    assert!(frames_1000.windows(2).all(|pair| pair[1].duration_since(pair[0]) >= period));
    assert_eq!(pending_1000, frames_1000.last().copied());
    assert!(
        frames_1000.last().unwrap()
            >= &(frames_1000.first().copied().unwrap() + last_event(1_000_000, 1_000)),
        "last 1000 Hz event must still reach a frame"
    );
}

#[test]
fn pointer_pacer_flushes_single_last_move_at_deadline() {
    let t0 = Instant::now();
    let period = Duration::from_nanos(16_666_667);
    let mut pacer = PointerFramePacer::default();
    pacer.frame_started(t0);

    // A lone move before the next refresh stays pending until its deadline.
    let moved = t0 + Duration::from_millis(3);
    pacer.request(moved);
    let deadline = pacer.deadline().expect("last move must schedule a frame");
    assert_eq!(deadline, t0 + period);
    assert!(deadline > moved);

    pacer.frame_started(deadline);
    assert_eq!(
        pacer.deadline(),
        None,
        "the final frame consumes the last move"
    );
}
