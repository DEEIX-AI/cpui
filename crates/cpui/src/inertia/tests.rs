use std::time::Duration;

use super::*;

fn at(start: Instant, ms: u64) -> Instant {
    start + Duration::from_millis(ms)
}

/// Drags `step` every 16 ms for `frames` frames, then lifts `lift_ms` later.
fn flick(step: f32, frames: u64, lift_ms: u64) -> (Inertia, Instant) {
    let (start, id) = (Instant::now(), Id(1));
    let mut inertia = Inertia::default();
    for i in 0..frames {
        inertia.drag(id, step, at(start, i * 16));
    }
    let end = at(start, (frames - 1) * 16 + lift_ms);
    inertia.release(end);
    (inertia, end)
}

#[test]
fn release_speed_comes_from_recent_samples() {
    let (inertia, _) = flick(16.0, 10, 0);
    let (_, speed) = inertia.fling.unwrap();
    assert!((speed - 1000.0).abs() < 1.0, "{speed}");
}

#[test]
fn pausing_before_release_does_not_fling() {
    let (inertia, _) = flick(16.0, 10, 60);
    assert!(!inertia.active());
}

#[test]
fn slow_drag_does_not_fling() {
    let (inertia, _) = flick(0.5, 10, 0);
    assert!(!inertia.active());
}

#[test]
fn fling_decelerates_and_stops() {
    let (mut inertia, _) = flick(16.0, 10, 0);
    let (mut total, mut last) = (0.0, f32::MAX);
    let mut frames = 0;
    while let Some((_, delta)) = inertia.step(1.0 / 60.0) {
        assert!(delta > 0.0 && delta <= last);
        (total, last) = (total + delta, delta);
        frames += 1;
    }
    // From 1000 px/s down to 50 px/s takes about 1.5 s and 475 px.
    assert!((440.0..510.0).contains(&total), "{total}");
    assert!((80..100).contains(&frames), "{frames}");
}

#[test]
fn catching_stops_the_fling() {
    let (mut inertia, _) = flick(16.0, 10, 0);
    assert!(inertia.catch());
    assert!(!inertia.active());
    assert!(!inertia.catch());
}

#[test]
fn notches_in_a_run_glide_on_without_jumping_and_add_up() {
    // Three notches of 120 px, 80 ms apart, drawn at 120 Hz.
    let (id, frame) = (Id(1), 1.0 / 120.0);
    let mut inertia = Inertia::default();
    let mut steps = Vec::new();
    for tick in 0..120 {
        if tick % 10 == 0 && tick < 30 {
            inertia.notch(id, 120.0, Duration::ZERO, frame);
        }
        steps.extend(inertia.glide(frame).map(|(_, step)| step));
    }
    assert!((steps.iter().sum::<f32>() - 360.0).abs() < 0.01);
    // Each notch starting over in its own 125 ms would take about 23 px in a frame; nor does a
    // frame stand still where one arrives.
    let run = &steps[10..30];
    assert!(run.iter().all(|&step| step > 1.0 && step < 18.0), "{run:?}");
}
