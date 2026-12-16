//! The C ABI entry points the stable host calls in a loaded module.
//!
//! Each function catches panics so unwinding never crosses `extern "C"`. Buffers are allocated
//! on the side that hands them out; the receiver copies the bytes and calls the owner's free
//! function.

#![allow(clippy::not_unsafe_ptr_arg_deref)]

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};

use cpui::Options;

use crate::backend::Backend;
use crate::bridge::{self, Bridge, HostBuf, HostVtable};
use crate::protocol::{TickInput, UpdateInput, WindowOpened, decode, encode};
use crate::snapshot::decode_envelope;

/// The current module ABI version.
pub const ABI_VERSION: u32 = 6;

/// A loaded module.
pub struct Module {
    pub(crate) backend: Box<dyn Backend>,
}

fn write_buf(out: *mut HostBuf, bytes: Vec<u8>) {
    if !out.is_null() {
        // SAFETY: the caller passed a valid out pointer for this call.
        unsafe { *out = HostBuf::from_vec(bytes) };
    }
}

fn write_error(out: *mut HostBuf, message: String) {
    write_buf(out, message.into_bytes());
}

/// Creates a module from the module's own factory.
///
/// The factory receives the host bridge, the restored app bytes and restored per-window UI state.
pub fn create<F>(
    host: *const HostVtable,
    snapshot: *const u8,
    snapshot_len: usize,
    error: *mut HostBuf,
    make: F,
) -> *mut c_void
where
    F: FnOnce(
        Bridge,
        Option<&[u8]>,
        Vec<(u64, Vec<u8>)>,
    ) -> Result<(Options, Box<dyn Backend>), String>,
{
    if host.is_null() {
        write_error(error, "null host vtable".into());
        return std::ptr::null_mut();
    }
    // SAFETY: the module receives a live vtable from the host for its whole lifetime.
    let vtable = unsafe { *host };
    let bridge = Bridge::new(vtable, vtable.ctx);
    let snapshot = if snapshot.is_null() || snapshot_len == 0 {
        &[][..]
    } else {
        // SAFETY: the host passes a live snapshot buffer for the duration of this call.
        unsafe { std::slice::from_raw_parts(snapshot, snapshot_len) }
    };
    let result = catch_unwind(AssertUnwindSafe(|| {
        let decoded = decode_envelope(snapshot);
        if decoded.is_none() {
            eprintln!("cpui-view: ignoring an incompatible state snapshot");
        }
        let (app, windows) = decoded
            .map(|decoded| (decoded.app, decoded.windows))
            .unwrap_or((None, Vec::new()));
        bridge::install(bridge);
        let (_, backend) = make(bridge, app.as_deref(), windows)?;
        Ok::<_, String>(Box::into_raw(Box::new(Module { backend })).cast::<c_void>())
    }));
    match result {
        Ok(Ok(module)) => module,
        Ok(Err(message)) => {
            cpui::services::uninstall();
            write_error(error, message);
            std::ptr::null_mut()
        }
        Err(payload) => {
            cpui::services::uninstall();
            write_error(
                error,
                format!("panic creating module: {}", panic_text(&*payload)),
            );
            std::ptr::null_mut()
        }
    }
}

fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "unknown panic".to_owned()
    }
}

fn module_ref<'a>(module: *mut c_void) -> Option<&'a mut Module> {
    // SAFETY: the host only passes pointers returned by `create` until `destroy`.
    unsafe { module.cast::<Module>().as_mut() }
}

/// Destroys a module.
pub fn destroy(module: *mut c_void) {
    if module.is_null() {
        return;
    }
    struct Uninstall;
    impl Drop for Uninstall {
        fn drop(&mut self) {
            cpui::services::uninstall();
        }
    }
    let _uninstall = Uninstall;
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the pointer came from `Box::into_raw` in `create` and is destroyed once.
        let module = unsafe { Box::from_raw(module.cast::<Module>()) };
        drop(module);
    }));
}

/// Writes the initial window style into `out`.
pub fn initial_style(module: *mut c_void, out: *mut HostBuf) -> i32 {
    let _ = out;
    let result = catch_unwind(AssertUnwindSafe(|| {
        let Some(module) = module_ref(module) else {
            return Err("null module".to_owned());
        };
        Ok(encode(&module.backend.initial_style()))
    }));
    match result {
        Ok(Ok(bytes)) => {
            write_buf(out, bytes);
            0
        }
        Ok(Err(message)) => {
            write_error(out, message);
            1
        }
        Err(payload) => {
            write_error(out, format!("panic: {}", panic_text(&*payload)));
            1
        }
    }
}

fn call_bytes<F, T>(data: *const u8, len: usize, f: F) -> Result<T, String>
where
    F: FnOnce(&[u8]) -> Result<T, String>,
{
    let bytes = if data.is_null() || len == 0 {
        &[][..]
    } else {
        // SAFETY: the host passes a live buffer for the duration of the call.
        unsafe { std::slice::from_raw_parts(data, len) }
    };
    f(bytes)
}

/// Creates a guest window state.
pub fn window_opened(module: *mut c_void, data: *const u8, len: usize, error: *mut HostBuf) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let Some(module) = module_ref(module) else {
            return Err("null module".to_owned());
        };
        call_bytes(data, len, |bytes| {
            let input: WindowOpened = decode(bytes)?;
            module.backend.window_opened(input)
        })
    }));
    match result {
        Ok(Ok(())) => 0,
        Ok(Err(message)) => {
            write_error(error, message);
            1
        }
        Err(payload) => {
            write_error(error, format!("panic: {}", panic_text(&*payload)));
            1
        }
    }
}

/// Drops a guest window state.
pub fn window_closed(module: *mut c_void, window: u64) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(module) = module_ref(module) {
            module.backend.window_closed(window);
        }
    }));
}

/// Asks the app whether the window may close.
pub fn close_requested(module: *mut c_void, window: u64) -> i32 {
    match catch_unwind(AssertUnwindSafe(|| {
        let Some(module) = module_ref(module) else {
            return true;
        };
        module.backend.close_requested(window)
    })) {
        Ok(true) => 1,
        Ok(false) => 0,
        Err(_) => -1,
    }
}

/// Runs `App::update` and returns encoded requests.
pub fn update(module: *mut c_void, data: *const u8, len: usize, out: *mut HostBuf) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let Some(module) = module_ref(module) else {
            return Err("null module".to_owned());
        };
        call_bytes(data, len, |bytes| {
            let input: UpdateInput = decode(bytes)?;
            let output = module.backend.update(input)?;
            Ok(encode(&output))
        })
    }));
    match result {
        Ok(Ok(bytes)) => {
            write_buf(out, bytes);
            0
        }
        Ok(Err(message)) => {
            write_error(out, message);
            1
        }
        Err(payload) => {
            write_error(out, format!("panic: {}", panic_text(&*payload)));
            1
        }
    }
}

/// Draws one window and returns its encoded requests.
pub fn tick(module: *mut c_void, data: *const u8, len: usize, out: *mut HostBuf) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let Some(module) = module_ref(module) else {
            return Err("null module".to_owned());
        };
        call_bytes(data, len, |bytes| {
            let input: TickInput = decode(bytes)?;
            let output = module.backend.tick(input)?;
            Ok(encode(&output))
        })
    }));
    match result {
        Ok(Ok(bytes)) => {
            write_buf(out, bytes);
            0
        }
        Ok(Err(message)) => {
            write_error(out, message);
            1
        }
        Err(payload) => {
            write_error(out, format!("panic: {}", panic_text(&*payload)));
            1
        }
    }
}

/// Returns the last frame's pixels, with their size and scale. Valid until the next call that
/// changes that window's frame.
pub fn frame(
    module: *mut c_void,
    window: u64,
    width: *mut u32,
    height: *mut u32,
    scale: *mut f32,
) -> *const u8 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let module = module_ref(module)?;
        let (bytes, w, h, s) = module.backend.frame(window)?;
        if !width.is_null() {
            // SAFETY: caller passed a valid out pointer.
            unsafe { *width = w };
        }
        if !height.is_null() {
            // SAFETY: caller passed a valid out pointer.
            unsafe { *height = h };
        }
        if !scale.is_null() {
            // SAFETY: caller passed a valid out pointer.
            unsafe { *scale = s };
        }
        Some(bytes.as_ptr())
    }));
    result.ok().flatten().unwrap_or(std::ptr::null())
}

/// Returns the encoded accessibility tree of `window`.
pub fn accessibility(module: *mut c_void, window: u64, out: *mut HostBuf) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let Some(module) = module_ref(module) else {
            return Err("null module".to_owned());
        };
        module.backend.accessibility(window)
    }));
    match result {
        Ok(Ok(bytes)) => {
            write_buf(out, bytes);
            0
        }
        Ok(Err(message)) => {
            write_error(out, message);
            1
        }
        Err(payload) => {
            write_error(out, format!("panic: {}", panic_text(&*payload)));
            1
        }
    }
}

/// Applies an encoded accessibility action to `window`.
pub fn accessibility_action(module: *mut c_void, window: u64, data: *const u8, len: usize) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let Some(module) = module_ref(module) else {
            return Ok(false);
        };
        call_bytes(data, len, |bytes| {
            module.backend.accessibility_action(window, bytes)
        })
    }));
    match result {
        Ok(Ok(true)) => 1,
        Ok(Ok(false)) => 0,
        Ok(Err(_)) | Err(_) => -1,
    }
}

/// Saves app and window state.
pub fn save_state(module: *mut c_void, out: *mut HostBuf) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let Some(module) = module_ref(module) else {
            return Err("null module".to_owned());
        };
        module.backend.save_state()
    }));
    match result {
        Ok(Ok(bytes)) => {
            write_buf(out, bytes);
            0
        }
        Ok(Err(message)) => {
            write_error(out, message);
            1
        }
        Err(payload) => {
            write_error(out, format!("panic: {}", panic_text(&*payload)));
            1
        }
    }
}

/// Frees a buffer created by a module function.
pub fn free_buffer(_module: *mut c_void, buf: HostBuf) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the host only passes buffers returned by this module.
        unsafe { buf.free() };
    }));
}
