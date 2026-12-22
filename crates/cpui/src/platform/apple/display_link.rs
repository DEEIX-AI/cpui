//! Frame pacing with `CADisplayLink` on macOS and iOS.

use std::sync::{Arc, Mutex, OnceLock};

#[cfg(target_os = "macos")]
use cidre::objc::Obj;
use cidre::{arc, ca, ns, objc};
use winit::window::Window;

#[cfg(target_os = "macos")]
use super::ns_view;
use super::{Imp, Registered, new_class, sel};

type Tick = Arc<dyn Fn() + Send + Sync>;

/// Callbacks by target object address.
static TICKS: Mutex<Vec<(usize, Tick)>> = Mutex::new(Vec::new());

type Frame = extern "C-unwind" fn(&ns::Id, &objc::Sel, &ca::DisplayLink);

/// Implements `- (void)cpuiFrame:(CADisplayLink *)link`.
extern "C-unwind" fn frame(this: &ns::Id, _cmd: &objc::Sel, _link: &ca::DisplayLink) {
    let this = std::ptr::from_ref(this) as usize;
    let tick = TICKS.lock().ok().and_then(|ticks| {
        let found = ticks.iter().find(|(target, _)| *target == this);
        found.map(|(_, tick)| Arc::clone(tick))
    });
    if let Some(tick) = tick {
        tick();
    }
}

/// The link a view makes, which follows the view's screen.
#[cfg(target_os = "macos")]
trait ViewLink: Obj {
    #[objc::msg_send(displayLinkWithTarget:selector:)]
    fn display_link(
        &self,
        target: &ns::Id,
        selector: &objc::Sel,
    ) -> Option<arc::R<ca::DisplayLink>>;
}

#[cfg(target_os = "macos")]
impl ViewLink for ns::View {}

/// Wakes the interface on each refresh; paused unless animating.
pub(crate) struct DisplayLink {
    link: arc::R<ca::DisplayLink>,
    target: usize,
    running: bool,
}

impl DisplayLink {
    /// Creates a paused link calling `tick`; `None` before macOS 14.
    pub(crate) fn new(
        window: &Window,
        tick: impl Fn() + Send + Sync + 'static,
    ) -> Option<DisplayLink> {
        // On macOS the view creates it, so it follows the view's screen.
        #[cfg(target_os = "macos")]
        let view = {
            let view = ns_view(window)?;
            if !view.responds_to_sel(sel(c"displayLinkWithTarget:selector:")) {
                return None;
            }
            view
        };
        #[cfg(not(target_os = "macos"))]
        let _ = window;
        // SAFETY: the class is `NSObject` with one more method, so `new` gives a plain object.
        let target = unsafe { target_class()?.new() };
        // On the main thread. The target has the method the selector names.
        #[cfg(target_os = "macos")]
        let mut link = view.display_link(&target, sel(c"cpuiFrame:"))?;
        #[cfg(not(target_os = "macos"))]
        let mut link = ca::DisplayLink::with_target_selector(&target, sel(c"cpuiFrame:"));
        let key = target.as_ptr() as usize;
        TICKS.lock().ok()?.push((key, Arc::new(tick)));
        link.set_preferred_frame_rate_range(ca::FrameRateRange {
            min: 60.0,
            max: 120.0,
            preferred: 120.0,
        });
        link.set_paused(true);
        link.add_to_run_loop_for_mode(&ns::RunLoop::main(), ns::RunLoopMode::common());
        Some(DisplayLink {
            link,
            target: key,
            running: false,
        })
    }

    pub(crate) fn set_running(&mut self, running: bool) {
        if running != self.running {
            self.running = running;
            // On the main thread.
            self.link.set_paused(!running);
        }
    }
}

impl Drop for DisplayLink {
    fn drop(&mut self) {
        // Removes the link from the run loop.
        self.link.invalidate();
        if let Ok(mut ticks) = TICKS.lock() {
            ticks.retain(|(target, _)| *target != self.target);
        }
    }
}

fn target_class() -> Option<&'static objc::Class<ns::Id>> {
    static CLASS: OnceLock<Option<Registered>> = OnceLock::new();
    let class = CLASS.get_or_init(|| {
        // SAFETY: the type encoding matches `Frame` (void; self, _cmd, link).
        unsafe {
            let frame = std::mem::transmute::<Frame, Imp>(frame);
            new_class(
                c"CpuiFrameTarget",
                ns::Id::cls(),
                None,
                &[(c"cpuiFrame:", frame, c"v@:@")],
            )
        }
        .map(Registered)
    });
    class.map(|class| class.0)
}
