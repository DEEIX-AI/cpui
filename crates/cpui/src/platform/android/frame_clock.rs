//! Requests a redraw on each display refresh while running, from the system's frame callbacks
//! (Android), as `DisplayLink` does on Apple platforms.
#![allow(unsafe_code)] // NDK calls

use std::cell::Cell;
use std::ffi::{c_long, c_void};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Arc;

use winit::window::Window;

#[repr(C)]
struct AChoreographer {
    _private: [u8; 0],
}

/// Callback timestamp in `CLOCK_MONOTONIC` nanoseconds.
type FrameCallback = unsafe extern "C" fn(frame_time_nanos: c_long, data: *mut c_void);

#[link(name = "android")]
// SAFETY: the declarations match `<android/choreographer.h>`, available since API 24.
// `postFrameCallback` is deprecated since API 29 for its 32-bit frame time on 32-bit systems,
// which is unused here, and is still exported.
unsafe extern "C" {
    fn AChoreographer_getInstance() -> *mut AChoreographer;
    fn AChoreographer_postFrameCallback(
        choreographer: *mut AChoreographer,
        callback: FrameCallback,
        data: *mut c_void,
    );
}

/// What a frame callback needs. Each pending callback holds a reference, so it outlives the
/// clock; one that arrives after the clock stopped or was dropped does nothing.
struct Tick {
    choreographer: NonNull<AChoreographer>,
    window: Arc<Window>,
    running: Cell<bool>,
    /// A callback is pending.
    posted: Cell<bool>,
    /// Observed refresh period in nanoseconds (20-250 Hz), or 0 before two frames.
    period_ns: Cell<i64>,
    prev_frame_time: Cell<Option<c_long>>,
    /// Avoids skipping two consecutive callbacks.
    skipped: Cell<bool>,
}

pub(crate) struct FrameClock(Rc<Tick>);

impl FrameClock {
    /// Call on the event loop's thread, whose looper delivers the callbacks. `None` without a
    /// choreographer.
    pub(crate) fn new(window: &Arc<Window>) -> Option<FrameClock> {
        // SAFETY: called on the event loop's thread, which has a looper.
        let choreographer = NonNull::new(unsafe { AChoreographer_getInstance() })?;
        Some(FrameClock(Rc::new(Tick {
            choreographer,
            window: Arc::clone(window),
            running: Cell::new(false),
            posted: Cell::new(false),
            period_ns: Cell::new(0),
            prev_frame_time: Cell::new(None),
            skipped: Cell::new(false),
        })))
    }

    /// Starts or stops the clock.
    pub(crate) fn set_running(&mut self, running: bool) {
        self.0.running.set(running);
        if running {
            post(&self.0);
        } else {
            self.0.prev_frame_time.set(None);
            self.0.skipped.set(false);
        }
    }
}

impl Drop for FrameClock {
    fn drop(&mut self) {
        self.0.running.set(false);
    }
}

/// Asks for a callback on the next frame, unless one is pending, giving it a reference to `tick`.
fn post(tick: &Rc<Tick>) {
    if tick.posted.replace(true) {
        return;
    }
    let data = Rc::into_raw(Rc::clone(tick)).cast_mut().cast::<c_void>();
    // SAFETY: the choreographer belongs to this thread; `frame` matches `FrameCallback` and takes
    // back the reference in `data` exactly once.
    unsafe { AChoreographer_postFrameCallback(tick.choreographer.as_ptr(), frame, data) };
}

/// Current `CLOCK_MONOTONIC` time in nanoseconds, matching `AChoreographer`'s frame time.
#[allow(clippy::unnecessary_cast)]
fn monotonic_nanos() -> Option<i64> {
    let mut ts = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `ts` is a valid out-pointer for `clock_gettime`.
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    (rc == 0).then(|| (ts.tv_sec as i64) * 1_000_000_000 + (ts.tv_nsec as i64))
}

/// Requests a redraw and asks for the next frame while running, skipping an overdue callback after
/// a slow frame so the following light frame lands on a full refresh period.
#[allow(clippy::unnecessary_cast)]
unsafe extern "C" fn frame(frame_time_nanos: c_long, data: *mut c_void) {
    // SAFETY: `data` is the reference `post` gave away, taken back once here.
    let tick = unsafe { Rc::from_raw(data.cast_const().cast::<Tick>()) };
    tick.posted.set(false);
    if !tick.running.get() {
        return;
    }
    let period_ns = tick.period_ns.get();
    let late = period_ns > 0
        && !tick.skipped.get()
        && monotonic_nanos().is_some_and(|now_ns| {
            let lateness_ns = (now_ns as c_long).wrapping_sub(frame_time_nanos) as i64;
            lateness_ns > period_ns / 4 && lateness_ns < 500_000_000
        });
    if late {
        tick.skipped.set(true);
        tick.prev_frame_time.set(None);
    } else {
        tick.skipped.set(false);
        if let Some(prev) = tick.prev_frame_time.replace(Some(frame_time_nanos)) {
            let delta = frame_time_nanos.wrapping_sub(prev) as i64;
            if (4_000_000..=50_000_000).contains(&delta) {
                tick.period_ns.set(delta);
            }
        }
        tick.window.request_redraw();
    }
    post(&tick);
}
