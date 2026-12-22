//! Presentation on Apple platforms: the CPU draws into an `IOSurface` shown by a `CALayer`
//! sublayer, without another copy.

#![allow(unsafe_code)] // IOSurface raw pointers and Objective-C messages

use std::time::{Duration, Instant};

use cidre::{arc, ca, cf, cg, define_obj_type, io, ns, objc};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::draw::canvas::Canvas;
use crate::region::Region;

/// `kCVPixelFormatType_32BGRA`, matching a little-endian `0xAARRGGBB`.
const PIXEL_FORMAT_BGRA: u32 = u32::from_be_bytes(*b"BGRA");

/// The compositor may hold the displayed and the queued surface; the third is drawn.
const MAX_SURFACES: usize = 3;

/// Longest wait for a free surface before skipping the frame.
const SURFACE_WAIT: Duration = Duration::from_millis(4);

/// Idle time before surfaces off screen become purgeable: they stop counting as process memory
/// and may be reclaimed. Longer than a frame, shorter than the caret blink.
const PURGEABLE_IDLE: Duration = Duration::from_millis(100);

/// Idle time before the spare becomes purgeable; longer than the caret blink.
const SPARE_IDLE: Duration = Duration::from_secs(2);

/// `kIOSurfacePurgeableNonVolatile`, `kIOSurfacePurgeableVolatile` and `kIOSurfacePurgeableEmpty`.
const NON_VOLATILE: u32 = 0;
const VOLATILE: u32 = 1;
const EMPTY: u32 = 2;

// SAFETY: matches IOSurface's declaration, and QuartzCore's constant string, valid for the whole
// process.
unsafe extern "C" {
    fn IOSurfaceSetPurgeable(buffer: &io::Surf, new_state: u32, old_state: *mut u32) -> i32;
    static kCAGravityTopLeft: &'static ca::LayerContentsGravity;
}

define_obj_type!(
    /// The window's `NSView` or `UIView`.
    View(ns::Id)
);

impl View {
    #[cfg(target_os = "macos")]
    #[objc::msg_send(setWantsLayer:)]
    fn set_wants_layer(&self, wants: bool);

    #[objc::msg_send(layer)]
    fn layer(&self) -> Option<arc::R<ca::Layer>>;
}

struct Surface {
    surface: arc::R<io::Surf>,
    /// Pixels per row; alignment may pad beyond the width.
    stride: usize,
    purgeable: bool,
    /// Frame serial last drawn; 0 means never.
    drawn: u64,
}

impl Surface {
    /// `None` if the system cannot allocate it.
    fn new(width: u32, height: u32) -> Option<Self> {
        let values =
            [width as i32, height as i32, 4, PIXEL_FORMAT_BGRA as i32].map(cf::Number::from_i32);
        let keys: [&cf::Type; 4] = [
            io::surface::key::width(),
            io::surface::key::height(),
            io::surface::key::bytes_per_element(),
            io::surface::key::pixel_format(),
        ];
        let values: [&cf::Type; 4] = [&values[0], &values[1], &values[2], &values[3]];
        // Width, height, element size and pixel format, as `IOSurfaceCreate` requires.
        let properties = cf::Dictionary::with_keys_values(&keys, &values)?;
        let mut surface = io::Surf::create(&properties)?;
        // Tag as sRGB, or wide-gamut displays oversaturate it.
        surface.set_value(
            io::surface::key::color_space(),
            cg::color_space::names::srgb(),
        );
        let stride = surface.bytes_per_row() / 4;
        Some(Self {
            surface,
            stride,
            purgeable: false,
            drawn: 0,
        })
    }

    /// Returns whether the content was lost when becoming non-purgeable.
    fn set_purgeable(&mut self, purgeable: bool) -> bool {
        if self.purgeable == purgeable {
            return false;
        }
        let state = if purgeable { VOLATILE } else { NON_VOLATILE };
        let mut old = 0u32;
        // SAFETY: the surface is valid, and `old` points to a `u32` used only during the call.
        unsafe { IOSurfaceSetPurgeable(&self.surface, state, &mut old) };
        self.purgeable = purgeable;
        !purgeable && old == EMPTY
    }

    fn in_use(&self) -> bool {
        self.surface.is_in_use()
    }
}

pub(crate) struct Presenter {
    layer: arc::R<ca::Layer>,
    /// Cleared on resize. Idle ones are kept, purgeable, to avoid recreating them.
    surfaces: Vec<Surface>,
    /// Where the search starts next.
    next: usize,
    width: u32,
    height: u32,
    /// The displayed surface, purgeable only while invisible.
    shown: Option<usize>,
    /// The previously displayed surface, preferred next.
    spare: Option<usize>,
    /// Start of the idle period (last draw, or a postponed marking); `None` if nothing is pending.
    idle_since: Option<Instant>,
    /// Frames drawn, for buffer ages.
    serial: u64,
    /// Surfaces whose content the system reclaimed, since [`Self::take_reclaimed`].
    reclaimed: u32,
}

impl Presenter {
    /// Adds a dedicated sublayer to the window's view.
    ///
    /// # Errors
    ///
    /// Fails off the main thread, for a handle other than `AppKit` or `UIKit`, or without a view
    /// layer.
    pub(crate) fn new(window: &Window) -> Result<Self, String> {
        if !ns::Thread::is_main_thread() {
            return Err("must be created on the main thread".into());
        }

        let mut root: arc::R<ca::Layer> =
            match window.window_handle().map_err(|e| e.to_string())?.as_raw() {
                #[cfg(target_os = "macos")]
                RawWindowHandle::AppKit(handle) => {
                    // SAFETY: `ns_view` is a valid `NSView` of a live window on the main thread.
                    let view: &View = unsafe { handle.ns_view.cast().as_ref() };
                    view.set_wants_layer(true);
                    view.layer().ok_or("the view has no layer")?
                }
                RawWindowHandle::UiKit(handle) => {
                    // SAFETY: `ui_view` is a live `UIView` on the main thread; it always has a
                    // `layer`.
                    let view: &View = unsafe { handle.ui_view.cast().as_ref() };
                    view.layer().ok_or("the view has no layer")?
                }
                _ => return Err("an AppKit or UIKit window handle is required".into()),
            };

        let mut layer = ca::Layer::new();
        layer.set_anchor_point(cg::Point { x: 0.0, y: 0.0 });
        // macOS layers have a bottom-left origin: flip it.
        layer.set_geometry_flipped(cfg!(target_os = "macos"));
        // SAFETY: a constant exported by QuartzCore.
        layer.set_contents_gravity(unsafe { kCAGravityTopLeft });
        layer.set_opaque(true);
        root.add_sublayer(&layer);

        let mut presenter = Self {
            layer,
            surfaces: Vec::new(),
            next: 0,
            width: 0,
            height: 0,
            shown: None,
            idle_since: None,
            spare: None,
            serial: 0,
            reclaimed: 0,
        };
        let size = super::surface_size(window);
        presenter.resize(size.width, size.height, window.scale_factor());
        Ok(presenter)
    }

    /// Matches the sublayer to the root; a new size discards the surfaces.
    pub(crate) fn resize(&mut self, width: u32, height: u32, scale: f64) {
        // Disable implicit animations.
        ca::Transaction::begin();
        ca::Transaction::set_disable_actions(true);

        if let Some(root) = self.layer.superlayer() {
            self.layer.set_frame(cg::Rect {
                origin: cg::Point { x: 0.0, y: 0.0 },
                size: root.bounds().size,
            });
        }

        self.layer.set_contents_scale(scale);
        ca::Transaction::commit();

        let size = (width.max(1), height.max(1));

        if size != (self.width, self.height) {
            (self.width, self.height) = size;
            self.surfaces.clear();
            self.next = 0;
            (self.shown, self.spare) = (None, None);
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Draws a free surface with `paint` and shows it.
    ///
    /// The second argument of `paint` is the buffer's age, `None` if unknown; what it returns is
    /// unused here. Returns `false`
    /// without calling `paint` when no surface can be had (all busy, or allocation or locking
    /// fails). Retry at the next refresh.
    ///
    /// # Panics
    ///
    /// Panics if the `IOSurface` base address is not aligned for `u32`, which should not happen.
    pub(crate) fn frame(
        &mut self,
        paint: impl FnOnce(Canvas<'_>, Option<u32>) -> Option<Region>,
    ) -> bool {
        let Some(index) = self.acquire() else {
            return false;
        };
        let lost = self.surfaces[index].set_purgeable(false);
        self.reclaimed += u32::from(lost);
        let drawn = self.surfaces[index].drawn;
        let age = (!lost && drawn != 0).then(|| (self.serial + 1 - drawn) as u32);
        let surface = &mut self.surfaces[index];
        // SAFETY: the surface is valid and `seed` may be null. Until unlocked below, only the
        // canvas given to `paint` writes it.
        let locked =
            unsafe { surface.surface.lock(io::SurfLockOpts::default(), std::ptr::null_mut()) };
        // The base address is unusable: drop this surface and skip the frame.
        if locked.is_err() {
            self.surfaces.remove(index);
            let after = |at: Option<usize>| match at {
                Some(k) if k == index => None,
                Some(k) if k > index => Some(k - 1),
                at => at,
            };
            (self.shown, self.spare) = (after(self.shown), after(self.spare));
            self.next = 0;
            return false;
        }

        let len = surface.stride * self.height as usize;
        let base = surface.surface.base_address().cast::<u32>();
        assert!(
            base.is_aligned(),
            "the IOSurface base address is not aligned for `u32`"
        );
        // SAFETY: the surface is locked, so the base is valid, and aligned as asserted. `len` comes
        // from its row bytes and height, within the mapping. `paint` accepts any lifetime, so it
        // cannot keep the slice past the unlock.
        let px = unsafe { std::slice::from_raw_parts_mut(base, len) };
        let _ = paint(
            Canvas::new(
                px,
                self.width as usize,
                self.height as usize,
                surface.stride,
            ),
            age,
        );

        let surface = &mut surface.surface;
        // SAFETY: locked above, not yet unlocked; `seed` may be null.
        let _ = unsafe { surface.unlock(io::SurfLockOpts::default(), std::ptr::null_mut()) };

        ca::Transaction::begin();
        ca::Transaction::set_disable_actions(true);
        // Setting the same `contents` object does not refresh, so clear it first. An
        // `IOSurfaceRef` is toll-free bridged to `IOSurface`, which `CALayer` accepts.
        self.layer.set_cf_contents(None);
        self.layer.set_cf_contents(Some(surface));
        ca::Transaction::commit();
        self.serial += 1;
        self.surfaces[index].drawn = self.serial;
        self.spare = self.shown.filter(|&k| k != index);
        self.shown = Some(index);
        self.idle_since = Some(Instant::now());
        true
    }

    /// Picks a surface, creating or waiting for one; `None` if none can be had.
    fn acquire(&mut self) -> Option<usize> {
        if self.surfaces.iter().all(Surface::in_use) {
            if self.surfaces.len() < MAX_SURFACES {
                // If allocation fails, wait for an existing surface.
                match Surface::new(self.width, self.height) {
                    Some(surface) => self.surfaces.push(surface),
                    None if self.surfaces.is_empty() => return None,
                    None => self.wait_for_free(),
                }
            } else {
                self.wait_for_free();
            }
        }

        let count = self.surfaces.len();
        let spare = self.spare.filter(|&k| k < count && !self.surfaces[k].in_use());
        let mut others = (0..count).map(|k| (self.next + k) % count);
        let index = spare.or_else(|| others.find(|&k| !self.surfaces[k].in_use()))?;
        self.next = (index + 1) % count;
        Some(index)
    }

    fn wait_for_free(&self) {
        let deadline = Instant::now() + SURFACE_WAIT;
        while self.surfaces.iter().all(Surface::in_use) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_micros(100));
        }
    }

    /// Going to the background marks idle surfaces purgeable at once.
    pub(crate) fn set_foreground(&mut self, foreground: bool) {
        if !foreground {
            self.idle_since = None;
            self.make_idle_purgeable();
        }
    }

    /// While invisible, the displayed surface is purgeable too; redraw once visible. Returns
    /// whether its content was lost.
    pub(crate) fn set_occluded(&mut self, occluded: bool) -> bool {
        if occluded {
            self.idle_since = None;
            self.make_idle_purgeable();
        }
        let shown = self.shown.and_then(|k| self.surfaces.get_mut(k));
        shown.is_some_and(|surface| surface.set_purgeable(occluded))
    }

    /// Returns and resets the count of surfaces whose content the system reclaimed.
    pub(crate) fn take_reclaimed(&mut self) -> u32 {
        std::mem::take(&mut self.reclaimed)
    }

    /// Shows the alpha of the frames, which are premultiplied, or covers what is behind the
    /// layer; returns `transparent`. The window shows through only if it is not opaque either.
    pub(crate) fn set_transparent(&mut self, transparent: bool) -> bool {
        self.layer.set_opaque(!transparent);
        transparent
    }

    /// Nothing to do: the layer keeps showing its surface whatever the window's state.
    pub(crate) fn restore(&mut self) {}

    /// Whether the last frame is still shown, so an unchanged one can be skipped.
    pub(crate) fn retains(&self) -> bool {
        self.shown.is_some()
    }

    /// When to mark idle surfaces purgeable; `None` once all are.
    ///
    /// Drawing may stop, so schedule a call to [`Self::make_idle_purgeable`] then.
    pub(crate) fn purgeable_at(&self) -> Option<Instant> {
        let pending = |k: usize| Some(k) != self.shown && !self.surfaces[k].purgeable;
        let spare = self.spare.filter(|&k| k < self.surfaces.len() && pending(k));
        let others = (0..self.surfaces.len()).any(|k| Some(k) != spare && pending(k));
        let wait = match (others, spare) {
            (true, _) => PURGEABLE_IDLE,
            (false, Some(_)) => SPARE_IDLE,
            (false, None) => return None,
        };
        Some(self.idle_since.map_or_else(Instant::now, |t| t + wait))
    }

    /// Marks idle surfaces purgeable: the spare after [`SPARE_IDLE`], others after
    /// [`PURGEABLE_IDLE`], all at once without an idle start. Busy ones are retried.
    pub(crate) fn make_idle_purgeable(&mut self) {
        let now = Instant::now();
        let idle = self.idle_since.map(|t| now.duration_since(t));
        if idle.is_some_and(|idle| idle < PURGEABLE_IDLE) {
            return;
        }
        let (mut retry, mut kept) = (false, false);
        for (k, surface) in self.surfaces.iter_mut().enumerate() {
            if Some(k) == self.shown || surface.purgeable {
                continue;
            }
            if Some(k) == self.spare && idle.is_some_and(|idle| idle < SPARE_IDLE) {
                kept = true;
            } else if surface.in_use() {
                retry = true;
            } else {
                surface.set_purgeable(true);
            }
        }
        if retry {
            self.idle_since = Some(now);
        } else if !kept {
            self.idle_since = None;
        }
    }
}
