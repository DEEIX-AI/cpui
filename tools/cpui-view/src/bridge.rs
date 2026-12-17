//! The host callbacks a guest module may call.

use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use cpui::ClipboardImage;
use cpui::services::HostServices;

/// A byte buffer owned by the side that created it.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct HostBuf {
    /// Pointer to the bytes.
    pub ptr: *mut u8,
    /// Number of initialized bytes.
    pub len: usize,
    /// Allocated capacity.
    pub cap: usize,
}

impl HostBuf {
    /// An empty, null buffer.
    pub const fn null() -> HostBuf {
        HostBuf {
            ptr: std::ptr::null_mut(),
            len: 0,
            cap: 0,
        }
    }

    /// Moves a vector into a buffer the other side can read and hand back to its owner to free.
    pub fn from_vec(mut bytes: Vec<u8>) -> HostBuf {
        let buf = HostBuf {
            ptr: bytes.as_mut_ptr(),
            len: bytes.len(),
            cap: bytes.capacity(),
        };
        std::mem::forget(bytes);
        buf
    }

    /// Reads the bytes of a non-null buffer.
    ///
    /// # Safety
    ///
    /// `self` must have been created by [`HostBuf::from_vec`] on the other side of the boundary
    /// and not freed yet.
    pub unsafe fn bytes(&self) -> &[u8] {
        if self.ptr.is_null() || self.len == 0 {
            &[]
        } else {
            // SAFETY: the caller guarantees the buffer is live for `len` bytes.
            unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
        }
    }

    /// Frees a buffer created by [`HostBuf::from_vec`] on this side.
    ///
    /// # Safety
    ///
    /// `self` must have been created by [`HostBuf::from_vec`] in this allocator and not freed.
    pub unsafe fn free(self) {
        if !self.ptr.is_null() {
            // SAFETY: the caller guarantees provenance and that it was not freed.
            drop(unsafe { Vec::from_raw_parts(self.ptr, self.len, self.cap) });
        }
    }
}

/// Function table the stable host passes to a module.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostVtable {
    /// Host context pointer passed to every callback.
    pub ctx: *mut c_void,
    /// Wakes the host event loop from any thread.
    pub wake: extern "C" fn(usize),
    /// Performs a synchronous service call. Returns 0 with bytes in `out`, -1 for none, or 1
    /// with an error message in `out`.
    pub call: extern "C" fn(
        *mut c_void,
        service: u32,
        request: *const u8,
        request_len: usize,
        out: *mut HostBuf,
    ) -> i32,
    /// Frees a buffer allocated by `call`.
    pub free: extern "C" fn(*mut c_void, HostBuf),
    /// Registers a hosted waker callback and returns its token.
    pub register_waker: extern "C" fn(
        *mut c_void,
        extern "C" fn(*mut c_void),
        extern "C" fn(*mut c_void),
        *mut c_void,
    ) -> u64,
    /// Unregisters a hosted waker and releases its callback.
    pub unregister_waker: extern "C" fn(*mut c_void, u64),
    /// Wakes the callback registered under a token, safely from any thread.
    pub waker_wake: extern "C" fn(usize),
}

/// A copy of the host callbacks with its context pointer.
#[derive(Clone, Copy)]
pub struct Bridge {
    vtable: HostVtable,
    ctx: *mut c_void,
}

// SAFETY: the host vtable's functions are safe to call from any thread; `wake` is documented as
// thread-safe, and `call` is only used on the UI thread from guest code. The context pointer is
// kept alive by the host until the module is destroyed.
unsafe impl Send for Bridge {}
// SAFETY: as above.
unsafe impl Sync for Bridge {}

impl Bridge {
    #[allow(dead_code)]
    pub(crate) fn new(vtable: HostVtable, ctx: *mut c_void) -> Bridge {
        Bridge { vtable, ctx }
    }

    pub(crate) fn wake(&self) {
        (self.vtable.wake)(self.ctx as usize);
    }

    pub(crate) fn waker(&self) -> cpui::Waker {
        cpui::Waker::from_host(self.vtable.wake, self.ctx as usize)
    }

    pub(crate) fn register_waker(
        &self,
        wake: extern "C" fn(*mut c_void),
        release: extern "C" fn(*mut c_void),
        data: *mut c_void,
    ) -> u64 {
        (self.vtable.register_waker)(self.ctx, wake, release, data)
    }

    pub(crate) fn unregister_waker(&self, token: u64) {
        (self.vtable.unregister_waker)(self.ctx, token);
    }

    pub(crate) fn waker_wake_fn(&self) -> extern "C" fn(usize) {
        self.vtable.waker_wake
    }

    fn call(&self, service: u32, request: &[u8]) -> (i32, Vec<u8>) {
        let mut out = HostBuf::null();
        let status =
            (self.vtable.call)(self.ctx, service, request.as_ptr(), request.len(), &mut out);
        // SAFETY: `call` filled `out` with a live buffer allocated by the host.
        let bytes = unsafe { out.bytes() }.to_vec();
        // SAFETY: the host allocated `out` and `free` frees it on the host side.
        (self.vtable.free)(self.ctx, out);
        (status, bytes)
    }
}

struct ModuleServices {
    bridge: Bridge,
    wakers: Mutex<Vec<u64>>,
}

impl HostServices for ModuleServices {
    fn clipboard_text(&self) -> Option<String> {
        let (status, bytes) = self.bridge.call(0, &[]);
        if status != 0 {
            return None;
        }
        String::from_utf8(bytes).ok()
    }

    fn clipboard_image(&self) -> Option<ClipboardImage> {
        let (status, bytes) = self.bridge.call(1, &[]);
        if status != 0 {
            return None;
        }
        ClipboardImage::from_png(bytes)
    }

    fn request(&self, service: &str, request: &[u8]) -> Result<Vec<u8>, String> {
        let mut payload = Vec::with_capacity(4 + service.len() + request.len());
        payload.extend_from_slice(&(service.len() as u32).to_le_bytes());
        payload.extend_from_slice(service.as_bytes());
        payload.extend_from_slice(request);
        let (status, bytes) = self.bridge.call(2, &payload);
        if status == 0 {
            Ok(bytes)
        } else {
            Err(String::from_utf8_lossy(&bytes).into_owned())
        }
    }

    fn take_events(&self, service: &str) -> Vec<Vec<u8>> {
        self.take_events_for(service, None)
    }

    fn take_events_for(&self, service: &str, id: Option<u64>) -> Vec<Vec<u8>> {
        let mut payload = Vec::with_capacity(1 + 8 + service.len());
        payload.push(u8::from(id.is_some()));
        if let Some(id) = id {
            payload.extend_from_slice(&id.to_le_bytes());
        }
        payload.extend_from_slice(service.as_bytes());
        let (status, bytes) = self.bridge.call(3, &payload);
        if status != 0 {
            return Vec::new();
        }
        decode_events(&bytes)
    }

    fn wake(&self) {
        self.bridge.wake();
    }

    fn create_waker(
        &self,
        wake: Box<dyn Fn() + Send + Sync>,
    ) -> Result<cpui::Waker, Box<dyn Fn() + Send + Sync>> {
        extern "C" fn invoke(data: *mut c_void) {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // SAFETY: `data` is the pointer from `Box::into_raw(Box::new(wake))`.
                let wake = unsafe { &*data.cast::<Box<dyn Fn() + Send + Sync>>() };
                wake();
            }));
        }
        extern "C" fn release(data: *mut c_void) {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // SAFETY: called once by the host after unregister with this pointer.
                drop(unsafe { Box::from_raw(data.cast::<Box<dyn Fn() + Send + Sync>>()) });
            }));
        }
        let data = Box::into_raw(Box::new(wake)).cast::<c_void>();
        let token = self.bridge.register_waker(invoke, release, data);
        if token == 0 {
            // SAFETY: registration failed, so we still own the boxed closure.
            let wake = *unsafe { Box::from_raw(data.cast::<Box<dyn Fn() + Send + Sync>>()) };
            return Err(wake);
        }
        self.wakers.lock().unwrap_or_else(|error| error.into_inner()).push(token);
        Ok(cpui::Waker::from_host(
            self.bridge.waker_wake_fn(),
            token as usize,
        ))
    }
}

impl Drop for ModuleServices {
    fn drop(&mut self) {
        let wakers =
            std::mem::take(&mut *self.wakers.lock().unwrap_or_else(|error| error.into_inner()));
        for token in wakers {
            self.bridge.unregister_waker(token);
        }
    }
}

fn decode_events(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut pos = 0;
    let Some(count) = read_u32(bytes, &mut pos) else {
        return Vec::new();
    };
    let mut events = Vec::new();
    for _ in 0..count {
        let Some(len) = read_u32(bytes, &mut pos) else {
            break;
        };
        let Some(end) = pos.checked_add(len as usize) else {
            break;
        };
        let Some(event) = bytes.get(pos..end) else {
            break;
        };
        events.push(event.to_vec());
        pos = end;
    }
    events
}

fn read_u32(bytes: &[u8], pos: &mut usize) -> Option<u32> {
    let end = pos.checked_add(4)?;
    let slice: [u8; 4] = bytes.get(*pos..end)?.try_into().ok()?;
    *pos = end;
    Some(u32::from_le_bytes(slice))
}

pub(crate) fn install(bridge: Bridge) {
    cpui::services::install(Arc::new(ModuleServices {
        bridge,
        wakers: Mutex::new(Vec::new()),
    }));
}
