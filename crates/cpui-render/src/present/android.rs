//! Presentation on Android directly through `ANativeWindow` with a retained backbuffer.
#![allow(unsafe_code)] // NDK `ANativeWindow` calls and pixel buffer copy

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::Duration;

use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::Instant;
use crate::draw::canvas::{Canvas, IRect};
use crate::region::Region;

/// Idle time before releasing the retained backbuffer; longer than the caret blink.
const RELEASE_IDLE: Duration = Duration::from_secs(2);

const WINDOW_FORMAT_RGBA_8888: i32 = 1;
const WINDOW_FORMAT_RGBX_8888: i32 = 2;

#[repr(C)]
struct ANativeWindow {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ARect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct ANativeWindow_Buffer {
    width: i32,
    height: i32,
    stride: i32,
    format: i32,
    bits: *mut c_void,
    reserved: [u32; 6],
}

#[link(name = "android")]
// SAFETY: declarations match `<android/native_window.h>` (NDK API 9+).
unsafe extern "C" {
    fn ANativeWindow_acquire(window: *mut ANativeWindow);
    fn ANativeWindow_release(window: *mut ANativeWindow);
    fn ANativeWindow_setBuffersGeometry(
        window: *mut ANativeWindow,
        width: i32,
        height: i32,
        format: i32,
    ) -> i32;
    fn ANativeWindow_lock(
        window: *mut ANativeWindow,
        out_buffer: *mut ANativeWindow_Buffer,
        in_out_dirty_bounds: *mut ARect,
    ) -> i32;
    fn ANativeWindow_unlockAndPost(window: *mut ANativeWindow) -> i32;
}

pub(crate) struct Presenter {
    native_window: NonNull<ANativeWindow>,
    /// Retained `0xAARRGGBB` pixels so partial damage only repaints and copies dirty bounds.
    backbuffer: Vec<u32>,
    valid: bool,
    /// At least 1, in physical pixels.
    width: u32,
    /// At least 1, in physical pixels.
    height: u32,
    /// `None` when released or never presented.
    presented: Option<Instant>,
}

impl Presenter {
    /// # Errors
    ///
    /// Fails if the window has no `AndroidNdk` handle.
    pub(crate) fn new(window: &Arc<Window>) -> Result<Self, String> {
        let raw = window.window_handle().map_err(|e| e.to_string())?.as_raw();
        let RawWindowHandle::AndroidNdk(handle) = raw else {
            return Err("expected AndroidNdk window handle".into());
        };
        let native_window = NonNull::new(handle.a_native_window.as_ptr().cast::<ANativeWindow>())
            .ok_or_else(|| "null ANativeWindow handle".to_owned())?;
        // SAFETY: `native_window` is a live `ANativeWindow` from winit; balanced in `Drop`.
        unsafe { ANativeWindow_acquire(native_window.as_ptr()) };

        let mut presenter = Self {
            native_window,
            backbuffer: Vec::new(),
            valid: false,
            width: 1,
            height: 1,
            presented: None,
        };
        let size = super::surface_size(window);
        presenter.resize(size.width, size.height, window.scale_factor());
        Ok(presenter)
    }

    /// Sizes below 1 become 1.
    pub(crate) fn resize(&mut self, width: u32, height: u32, _scale: f64) {
        self.width = width.max(1);
        self.height = height.max(1);
        self.valid = false;
        self.configure_buffers();
    }

    fn configure_buffers(&self) {
        // SAFETY: `self.native_window` is acquired and live.
        unsafe {
            let rc = ANativeWindow_setBuffersGeometry(
                self.native_window.as_ptr(),
                self.width as i32,
                self.height as i32,
                WINDOW_FORMAT_RGBX_8888,
            );
            if rc != 0 {
                ANativeWindow_setBuffersGeometry(
                    self.native_window.as_ptr(),
                    self.width as i32,
                    self.height as i32,
                    WINDOW_FORMAT_RGBA_8888,
                );
            }
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Draws into the retained backbuffer and copies the dirty bounds into the locked native
    /// window buffer. Always returns `true`.
    pub(crate) fn frame(
        &mut self,
        paint: impl FnOnce(Canvas<'_>, Option<u32>) -> Option<Region>,
    ) -> bool {
        let (width, height) = (self.width as usize, self.height as usize);
        let needed = width * height;
        if self.backbuffer.len() != needed {
            self.backbuffer.resize(needed, 0);
            self.valid = false;
        }
        let was_valid = self.valid;
        let age = was_valid.then_some(1);
        let painted = paint(
            Canvas::new(&mut self.backbuffer[..], width, height, width),
            age,
        );
        self.valid = true;

        let all = IRect::new(0, 0, width as i32, height as i32);
        let bounds = painted.filter(|_| was_valid).and_then(|region| {
            let mut bounds: Option<IRect> = None;
            for rect in region.iter().map(|r| r.intersect(all)) {
                if !rect.is_empty() {
                    bounds = Some(match bounds {
                        Some(cur) => cur.union(rect),
                        None => rect,
                    });
                }
            }
            bounds
        });
        // Nothing painted means the system asked for the frame (e.g. a config transition);
        // present the full buffer so WindowManager leaves DRAW_PENDING.
        let bounds = bounds.unwrap_or(all);
        let mut dirty = ARect {
            left: bounds.x0,
            top: bounds.y0,
            right: bounds.x1,
            bottom: bounds.y1,
        };

        let mut out_buf = ANativeWindow_Buffer {
            width: 0,
            height: 0,
            stride: 0,
            format: 0,
            bits: std::ptr::null_mut(),
            reserved: [0; 6],
        };
        // SAFETY: `self.native_window` is acquired and live; `out_buf` and `dirty` are valid
        // stack pointers.
        let rc =
            unsafe { ANativeWindow_lock(self.native_window.as_ptr(), &mut out_buf, &mut dirty) };
        if rc != 0 {
            return true;
        }

        let valid_buf = !out_buf.bits.is_null()
            && out_buf.bits.cast::<u32>().is_aligned()
            && out_buf.width > 0
            && out_buf.height > 0
            && out_buf.stride >= out_buf.width
            && matches!(
                out_buf.format,
                WINDOW_FORMAT_RGBA_8888 | WINDOW_FORMAT_RGBX_8888
            );
        if valid_buf {
            let buf_w = out_buf.width as usize;
            let buf_h = out_buf.height as usize;
            if (buf_w, buf_h) != (width, height) {
                self.valid = false;
            }
            let copy_w = width.min(buf_w);
            let copy_h = height.min(buf_h);
            let x0 = (dirty.left.max(0) as usize).min(copy_w);
            let y0 = (dirty.top.max(0) as usize).min(copy_h);
            let x1 = (dirty.right.max(0) as usize).min(copy_w);
            let y1 = (dirty.bottom.max(0) as usize).min(copy_h);
            if x0 < x1 && y0 < y1 {
                let dst_stride = out_buf.stride as usize;
                let dst_base = out_buf.bits.cast::<u32>();
                for y in y0..y1 {
                    let src_row = &self.backbuffer[y * width + x0..y * width + x1];
                    // SAFETY: `dst_base` is non-null, 4-byte aligned, and points to
                    // `out_buf.height * out_buf.stride` pixels; `y < copy_h <= out_buf.height`
                    // and `x0 < x1 <= copy_w <= out_buf.width <= out_buf.stride`.
                    let dst_row = unsafe {
                        std::slice::from_raw_parts_mut(dst_base.add(y * dst_stride + x0), x1 - x0)
                    };
                    for (dst, &src) in dst_row.iter_mut().zip(src_row) {
                        *dst = bgra_to_rgba(src);
                    }
                }
            }
        } else {
            self.valid = false;
        }
        // SAFETY: `ANativeWindow_lock` returned 0, so we must unlock and post.
        unsafe { ANativeWindow_unlockAndPost(self.native_window.as_ptr()) };
        if !valid_buf {
            self.configure_buffers();
        }
        self.presented = Some(Instant::now());
        true
    }

    /// When to release the idle backbuffer; `None` if released or never presented.
    pub(crate) fn purgeable_at(&self) -> Option<Instant> {
        if self.backbuffer.is_empty() {
            return None;
        }
        self.presented.map(|at| at + RELEASE_IDLE)
    }

    /// Releases the retained backbuffer after [`RELEASE_IDLE`].
    pub(crate) fn make_idle_purgeable(&mut self) {
        if self.purgeable_at().is_some_and(|at| Instant::now() >= at) {
            self.backbuffer = Vec::new();
            self.valid = false;
            self.presented = None;
        }
    }

    pub(crate) fn set_foreground(&mut self, _foreground: bool) {}

    /// Always 0: the retained backbuffer is managed by this presenter.
    pub(crate) fn take_reclaimed(&mut self) -> u32 {
        0
    }

    /// Whether the last frame is still shown, so an unchanged one can be skipped.
    pub(crate) fn retains(&self) -> bool {
        false
    }

    pub(crate) fn set_transparent(&mut self, _transparent: bool) -> bool {
        false
    }

    pub(crate) fn restore(&mut self) {}

    pub(crate) fn set_occluded(&mut self, _occluded: bool) -> bool {
        false
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        // SAFETY: balances `ANativeWindow_acquire` in `Presenter::new`.
        unsafe { ANativeWindow_release(self.native_window.as_ptr()) };
    }
}

#[inline]
const fn bgra_to_rgba(px: u32) -> u32 {
    0xFF00_0000 | (px & 0x0000_FF00) | ((px & 0x00FF_0000) >> 16) | ((px & 0x0000_00FF) << 16)
}
