//! Loads a CPUI dev module and calls its C ABI.

#![allow(unsafe_code)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::Duration;

use cpui::Waker;
use cpui_desktop::remote::DesktopHost;
use cpui_notify::remote::NotifyHost;
use cpui_view::protocol::{
    TickInput, TickOutput, UpdateInput, UpdateOutput, WindowOpened, WindowStyle, decode, encode,
};
use cpui_view::{ABI_VERSION, HostBuf, HostVtable};
use libloading::Library;

/// Upper bound on a frame copied from a module, to reject corrupt dimensions.
const MAX_FRAME_BYTES: usize = 512 * 1024 * 1024;

struct GuestWaker {
    wake: extern "C" fn(*mut c_void),
    release: extern "C" fn(*mut c_void),
    data: usize,
}

type WakerSlot = Arc<Mutex<Option<GuestWaker>>>;

fn waker_slots() -> &'static Mutex<HashMap<u64, WakerSlot>> {
    static SLOTS: OnceLock<Mutex<HashMap<u64, WakerSlot>>> = OnceLock::new();
    SLOTS.get_or_init(|| Mutex::new(HashMap::new()))
}

static NEXT_WAKER: AtomicU64 = AtomicU64::new(1);

/// A rebuilt module waiting for the host to swap it in, with what to report when it does.
pub struct BuiltModule {
    /// Unique copy of the built library.
    pub path: PathBuf,
    /// Sources that changed, for the log.
    pub changed: Vec<PathBuf>,
    /// How long the build took.
    pub build: Duration,
}

impl BuiltModule {
    /// A module with nothing to report, as tests loading a library directly need.
    pub fn new(path: PathBuf) -> BuiltModule {
        BuiltModule {
            path,
            changed: Vec::new(),
            build: Duration::ZERO,
        }
    }
}

/// State shared between the host app, the module bridge callbacks and the watcher thread.
pub struct HostShared {
    waker: Mutex<Option<Waker>>,
    pending_artifact: Mutex<Option<BuiltModule>>,
    error: Mutex<Option<String>>,
    error_generation: AtomicU64,
    stop: AtomicBool,
}

impl Default for HostShared {
    fn default() -> HostShared {
        HostShared {
            waker: Mutex::new(None),
            pending_artifact: Mutex::new(None),
            error: Mutex::new(None),
            error_generation: AtomicU64::new(0),
            stop: AtomicBool::new(false),
        }
    }
}

impl HostShared {
    /// Creates shared host state.
    pub fn new() -> Arc<HostShared> {
        Arc::new(HostShared::default())
    }

    /// Stores the host waker and wakes immediately if the watcher queued an artifact.
    pub fn set_waker(&self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(|error| error.into_inner()) = Some(waker.clone());
        let pending = self
            .pending_artifact
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_some();
        if pending {
            waker.wake();
        }
    }

    /// Wakes the host event loop from any thread.
    pub fn wake(&self) {
        let waker = self.waker.lock().unwrap_or_else(|error| error.into_inner()).clone();
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Queues a newly built module and wakes the host.
    pub fn queue_artifact(&self, module: BuiltModule) {
        let previous = self
            .pending_artifact
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .replace(module);
        if let Some(previous) = previous {
            let _ = std::fs::remove_file(previous.path);
        }
        self.wake();
    }

    /// Takes the most recently queued module.
    pub fn take_artifact(&self) -> Option<BuiltModule> {
        self.pending_artifact.lock().unwrap_or_else(|error| error.into_inner()).take()
    }

    /// Records a host-visible error message.
    pub fn set_error(&self, error: Option<String>) {
        *self.error.lock().unwrap_or_else(|error| error.into_inner()) = error;
        self.error_generation.fetch_add(1, Ordering::Relaxed);
    }

    /// Returns the last error message, if any.
    pub fn error(&self) -> Option<String> {
        self.error.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }

    /// Returns a counter that changes whenever the recorded error changes.
    pub fn error_generation(&self) -> u64 {
        self.error_generation.load(Ordering::Relaxed)
    }

    /// Marks the watcher loop to stop.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// Whether the watcher loop should stop.
    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

fn write_host_buf(out: *mut HostBuf, bytes: Vec<u8>, status: i32) -> i32 {
    if !out.is_null() && status == 0 {
        // SAFETY: the module passed a valid out pointer for this call.
        unsafe { *out = HostBuf::from_vec(bytes) };
    } else if !out.is_null() {
        // SAFETY: as above.
        unsafe { *out = HostBuf::from_vec(bytes) };
    }
    status
}

struct HostServiceHub {
    desktop: DesktopHost,
    notify: NotifyHost,
}

impl HostServiceHub {
    fn new(host_waker: Waker) -> HostServiceHub {
        HostServiceHub {
            desktop: DesktopHost::new(host_waker.clone()),
            notify: NotifyHost::new(host_waker),
        }
    }

    fn handle(&mut self, service: &str, payload: &[u8]) -> Result<Vec<u8>, String> {
        match service {
            "notify" => self.notify.handle(service, payload),
            _ => self.desktop.handle(service, payload),
        }
    }

    fn take_events(&mut self, service: &str, id: Option<u64>) -> Vec<Vec<u8>> {
        match service {
            "notify" => self.notify.take_events(service, id),
            _ => self.desktop.take_events(service, id),
        }
    }

    fn handle_single_instance_from(
        &mut self,
        payload: &[u8],
        source: &mut HostServiceHub,
    ) -> Result<Vec<u8>, String> {
        self.desktop.handle_single_instance_from(payload, &mut source.desktop)
    }
}

struct ServiceState {
    active: HostServiceHub,
    staging: Option<HostServiceHub>,
    staging_active: bool,
}

/// The context pointer passed to module callbacks.
pub struct HostBridge {
    shared: Arc<HostShared>,
    waker: Waker,
    /// Thread that owns the host UI and the thread-affine desktop service objects.
    ui_thread: ThreadId,
    /// The mutex protects the active/staging hubs; native services stay on `ui_thread`.
    services: Mutex<ServiceState>,
}

// SAFETY: `shared` and the service mutex are thread-safe; `host_call` rejects calls from any
// thread other than the host UI thread before touching native service objects, and `wake` only
// touches `shared`.
unsafe impl Send for HostBridge {}
// SAFETY: as above.
unsafe impl Sync for HostBridge {}

impl HostBridge {
    /// Creates a bridge over `shared` on the host UI thread.
    pub fn new(shared: Arc<HostShared>) -> HostBridge {
        let weak = Arc::downgrade(&shared);
        let waker = Waker::new(move || {
            if let Some(shared) = weak.upgrade() {
                shared.wake();
            }
        });
        HostBridge {
            shared,
            waker: waker.clone(),
            ui_thread: std::thread::current().id(),
            services: Mutex::new(ServiceState {
                active: HostServiceHub::new(waker),
                staging: None,
                staging_active: false,
            }),
        }
    }

    /// Starts routing service calls into a fresh staging hub for the module being loaded.
    pub fn begin_swap(&self) {
        let mut state = self.services.lock().unwrap_or_else(|error| error.into_inner());
        state.staging = Some(HostServiceHub::new(self.waker.clone()));
        state.staging_active = true;
    }

    /// Routes calls back to the old hub so the old module can release its services.
    pub fn route_old(&self) {
        let mut state = self.services.lock().unwrap_or_else(|error| error.into_inner());
        state.staging_active = false;
    }

    /// Makes the staging hub active after the new module was created.
    pub fn commit_swap(&self) {
        let mut state = self.services.lock().unwrap_or_else(|error| error.into_inner());
        let ServiceState {
            active,
            staging,
            staging_active,
        } = &mut *state;
        if let Some(mut hub) = staging.take() {
            hub.desktop.clear_adopted();
            *active = hub;
        }
        *staging_active = false;
    }

    /// Drops the staging hub when the new module could not be created or validated.
    pub fn abort_swap(&self) {
        let mut state = self.services.lock().unwrap_or_else(|error| error.into_inner());
        let ServiceState {
            active,
            staging,
            staging_active,
        } = &mut *state;
        if let Some(mut hub) = staging.take() {
            hub.desktop.restore_adopted(&mut active.desktop);
        }
        *staging_active = false;
    }

    fn handle_service(&self, service: &str, payload: &[u8]) -> Result<Vec<u8>, String> {
        let mut state = self.services.lock().unwrap_or_else(|error| error.into_inner());
        let ServiceState {
            active,
            staging,
            staging_active,
        } = &mut *state;
        if *staging_active {
            if let Some(staging) = staging.as_mut() {
                if service == "single_instance" {
                    return staging.handle_single_instance_from(payload, active);
                }
                return staging.handle(service, payload);
            }
        }
        active.handle(service, payload)
    }

    fn with_services<R>(&self, call: impl FnOnce(&mut HostServiceHub) -> R) -> R {
        let mut state = self.services.lock().unwrap_or_else(|error| error.into_inner());
        if state.staging_active {
            if let Some(staging) = state.staging.as_mut() {
                return call(staging);
            }
        }
        call(&mut state.active)
    }

    fn call(&self, service: u32, request: &[u8], out: *mut HostBuf) -> i32 {
        match service {
            0 => match cpui::services::native_clipboard_text() {
                Some(text) => write_host_buf(out, text.into_bytes(), 0),
                None => {
                    if !out.is_null() {
                        // SAFETY: valid out pointer.
                        unsafe { *out = HostBuf::null() };
                    }
                    -1
                }
            },
            1 => match cpui::services::native_clipboard_image() {
                Some(image) => write_host_buf(out, image.png().to_vec(), 0),
                None => {
                    if !out.is_null() {
                        // SAFETY: valid out pointer.
                        unsafe { *out = HostBuf::null() };
                    }
                    -1
                }
            },
            2 => {
                if request.len() < 4 {
                    return write_host_buf(out, b"bad service request".to_vec(), 1);
                }
                let name_len =
                    u32::from_le_bytes(request[..4].try_into().unwrap_or([0; 4])) as usize;
                let Some(end) = 4usize.checked_add(name_len) else {
                    return write_host_buf(out, b"bad service request".to_vec(), 1);
                };
                let Some(name) = request.get(4..end) else {
                    return write_host_buf(out, b"bad service request".to_vec(), 1);
                };
                let Some(payload) = request.get(end..) else {
                    return write_host_buf(out, b"bad service request".to_vec(), 1);
                };
                let name = String::from_utf8_lossy(name);
                match self.handle_service(&name, payload) {
                    Ok(bytes) => write_host_buf(out, bytes, 0),
                    Err(error) => write_host_buf(out, error.into_bytes(), 1),
                }
            }
            3 => {
                let Some((&filtered, rest)) = request.split_first() else {
                    return write_host_buf(out, b"bad events request".to_vec(), 1);
                };
                let (id, service) = if filtered == 0 {
                    (None, rest)
                } else {
                    let Some((bytes, service)) = rest.split_at_checked(8) else {
                        return write_host_buf(out, b"bad events request".to_vec(), 1);
                    };
                    let id = u64::from_le_bytes(bytes.try_into().unwrap_or([0; 8]));
                    (Some(id), service)
                };
                let service = String::from_utf8_lossy(service);
                let events = self.with_services(|services| services.take_events(&service, id));
                let mut bytes = Vec::new();
                bytes.extend_from_slice(&(events.len() as u32).to_le_bytes());
                for event in events {
                    bytes.extend_from_slice(&(event.len() as u32).to_le_bytes());
                    bytes.extend_from_slice(&event);
                }
                write_host_buf(out, bytes, 0)
            }
            _ => write_host_buf(out, b"unknown host service".to_vec(), 1),
        }
    }
}

extern "C" fn host_wake(ctx: usize) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let ctx = ctx as *mut c_void;
        if !ctx.is_null() {
            // SAFETY: host wakers keep the host bridge alive for the host's lifetime.
            let bridge = unsafe { &*ctx.cast::<HostBridge>() };
            bridge.shared.wake();
        }
    }));
}

extern "C" fn host_register_waker(
    _ctx: *mut c_void,
    wake: extern "C" fn(*mut c_void),
    release: extern "C" fn(*mut c_void),
    data: *mut c_void,
) -> u64 {
    catch_unwind(AssertUnwindSafe(|| {
        let token = NEXT_WAKER.fetch_add(1, Ordering::Relaxed);
        let slot = Arc::new(Mutex::new(Some(GuestWaker {
            wake,
            release,
            data: data as usize,
        })));
        waker_slots()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(token, slot);
        token
    }))
    .unwrap_or(0)
}

extern "C" fn host_unregister_waker(_ctx: *mut c_void, token: u64) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let slot = waker_slots().lock().unwrap_or_else(|error| error.into_inner()).remove(&token);
        if let Some(slot) = slot {
            let callback = slot.lock().unwrap_or_else(|error| error.into_inner()).take();
            if let Some(callback) = callback {
                (callback.release)(callback.data as *mut c_void);
            }
        }
    }));
}

extern "C" fn host_waker_wake(token: usize) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let slot = waker_slots()
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&(token as u64))
            .cloned();
        if let Some(slot) = slot {
            if let Ok(guard) = slot.try_lock() {
                if let Some(callback) = guard.as_ref() {
                    (callback.wake)(callback.data as *mut c_void);
                }
            }
        }
    }));
}

extern "C" fn host_call(
    ctx: *mut c_void,
    service: u32,
    request: *const u8,
    request_len: usize,
    out: *mut HostBuf,
) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let request = if request.is_null() || request_len == 0 {
            &[][..]
        } else {
            // SAFETY: the module passes a live buffer for the duration of the call.
            unsafe { std::slice::from_raw_parts(request, request_len) }
        };
        if ctx.is_null() {
            return write_host_buf(out, b"no host bridge".to_vec(), 1);
        }
        // SAFETY: the host keeps the bridge alive while the module lives.
        let bridge = unsafe { &*ctx.cast::<HostBridge>() };
        if std::thread::current().id() != bridge.ui_thread {
            return write_host_buf(out, b"host service called from a non-UI thread".to_vec(), 1);
        }
        bridge.call(service, request, out)
    }));
    result.unwrap_or_else(|_| {
        if !out.is_null() {
            // SAFETY: valid out pointer.
            unsafe { *out = HostBuf::from_vec(b"host service panicked".to_vec()) };
        }
        1
    })
}

extern "C" fn host_free(_ctx: *mut c_void, buf: HostBuf) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the module only hands back buffers allocated by `host_call` on this side.
        unsafe { buf.free() };
    }));
}

type CreateFn = extern "C" fn(*const HostVtable, *const u8, usize, *mut HostBuf) -> *mut c_void;
type DestroyFn = extern "C" fn(*mut c_void);
type InitialStyleFn = extern "C" fn(*mut c_void, *mut HostBuf) -> i32;
type WindowOpenedFn = extern "C" fn(*mut c_void, *const u8, usize, *mut HostBuf) -> i32;
type WindowClosedFn = extern "C" fn(*mut c_void, u64);
type CloseRequestedFn = extern "C" fn(*mut c_void, u64) -> i32;
type UpdateFn = extern "C" fn(*mut c_void, *const u8, usize, *mut HostBuf) -> i32;
type TickFn = extern "C" fn(*mut c_void, *const u8, usize, *mut HostBuf) -> i32;
type FrameFn = extern "C" fn(*mut c_void, u64, *mut u32, *mut u32, *mut f32) -> *const u8;
type AccessibilityFn = extern "C" fn(*mut c_void, u64, *mut HostBuf) -> i32;
type AccessibilityActionFn = extern "C" fn(*mut c_void, u64, *const u8, usize) -> i32;
type SaveStateFn = extern "C" fn(*mut c_void, *mut HostBuf) -> i32;
type FreeFn = extern "C" fn(*mut c_void, HostBuf);

struct Symbols {
    create: CreateFn,
    destroy: DestroyFn,
    initial_style: InitialStyleFn,
    window_opened: WindowOpenedFn,
    window_closed: WindowClosedFn,
    close_requested: CloseRequestedFn,
    update: UpdateFn,
    tick: TickFn,
    frame: FrameFn,
    accessibility: AccessibilityFn,
    accessibility_action: AccessibilityActionFn,
    save_state: SaveStateFn,
    free: FreeFn,
}

fn symbol<F: Copy>(library: &Library, name: &[u8]) -> Result<F, String> {
    // SAFETY: the caller only uses symbols from a compatible cpui-view module, verified by the
    // ABI version before use.
    unsafe { library.get::<F>(name) }.map(|symbol| *symbol).map_err(|error| {
        format!(
            "missing module symbol {}: {error}",
            String::from_utf8_lossy(name)
        )
    })
}

/// A loaded module library with its resolved symbols.
pub struct LoadedModule {
    library: Option<Library>,
    /// Keeps the vtable context alive for as long as guest code can call it.
    _bridge: Arc<HostBridge>,
    path: PathBuf,
    module: *mut c_void,
    symbols: Symbols,
}

impl LoadedModule {
    /// Loads `path` and creates a module from `snapshot`, if any.
    pub fn load(
        path: &Path,
        bridge: &Arc<HostBridge>,
        snapshot: &[u8],
    ) -> Result<LoadedModule, String> {
        // SAFETY: we validate the ABI version and only call matching symbols.
        let library = unsafe { Library::new(path) }
            .map_err(|error| format!("cannot load module {}: {error}", path.display()))?;
        let abi_version: extern "C" fn() -> u32 = symbol(&library, b"cpui_view_abi_version\0")?;
        let version = abi_version();
        if version != ABI_VERSION {
            return Err(format!(
                "module ABI version {version} does not match host version {ABI_VERSION}"
            ));
        }
        let abi_fingerprint: extern "C" fn() -> u64 =
            symbol(&library, b"cpui_view_abi_fingerprint\0")?;
        let fingerprint = abi_fingerprint();
        if fingerprint != cpui_view::ABI_FINGERPRINT {
            return Err(format!(
                "module ABI fingerprint {fingerprint:#018x} does not match host {:#018x}",
                cpui_view::ABI_FINGERPRINT
            ));
        }
        let symbols = Symbols {
            create: symbol(&library, b"cpui_view_create\0")?,
            destroy: symbol(&library, b"cpui_view_destroy\0")?,
            initial_style: symbol(&library, b"cpui_view_initial_style\0")?,
            window_opened: symbol(&library, b"cpui_view_window_opened\0")?,
            window_closed: symbol(&library, b"cpui_view_window_closed\0")?,
            close_requested: symbol(&library, b"cpui_view_close_requested\0")?,
            update: symbol(&library, b"cpui_view_update\0")?,
            tick: symbol(&library, b"cpui_view_tick\0")?,
            frame: symbol(&library, b"cpui_view_frame\0")?,
            accessibility: symbol(&library, b"cpui_view_accessibility\0")?,
            accessibility_action: symbol(&library, b"cpui_view_accessibility_action\0")?,
            save_state: symbol(&library, b"cpui_view_save_state\0")?,
            free: symbol(&library, b"cpui_view_free\0")?,
        };
        let vtable = HostVtable {
            ctx: Arc::as_ptr(bridge) as *mut c_void,
            wake: host_wake,
            call: host_call,
            free: host_free,
            register_waker: host_register_waker,
            unregister_waker: host_unregister_waker,
            waker_wake: host_waker_wake,
        };
        let mut error = HostBuf::null();
        let (ptr, len) = if snapshot.is_empty() {
            (std::ptr::null(), 0)
        } else {
            (snapshot.as_ptr(), snapshot.len())
        };
        let module = (symbols.create)(&vtable, ptr, len, &mut error);
        let failed = module.is_null();
        let message = if failed {
            // SAFETY: the error buffer was returned by the module, whether creation succeeded or not.
            unsafe { error.bytes() }.to_vec()
        } else {
            Vec::new()
        };
        if !error.ptr.is_null() {
            (symbols.free)(std::ptr::null_mut(), error);
        }
        if failed {
            return Err(String::from_utf8_lossy(&message).into_owned());
        }
        Ok(LoadedModule {
            library: Some(library),
            _bridge: bridge.clone(),
            path: path.to_path_buf(),
            module,
            symbols,
        })
    }

    fn call_buf<T>(
        &self,
        call: impl FnOnce(&mut HostBuf) -> i32,
        decode: impl FnOnce(&[u8]) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut out = HostBuf::null();
        let status = call(&mut out);
        // SAFETY: `call` filled `out` with a module-allocated buffer.
        let bytes = unsafe { out.bytes() }.to_vec();
        (self.symbols.free)(self.module, out);
        if status == 0 {
            decode(&bytes)
        } else {
            Err(String::from_utf8_lossy(&bytes).into_owned())
        }
    }

    /// Returns the module's initial window style.
    pub fn initial_style(&self) -> Result<WindowStyle, String> {
        self.call_buf(|out| (self.symbols.initial_style)(self.module, out), decode)
    }

    /// Notifies the module that a host window opened.
    pub fn window_opened(&self, input: &WindowOpened) -> Result<(), String> {
        let bytes = encode(input);
        let mut error = HostBuf::null();
        let status =
            (self.symbols.window_opened)(self.module, bytes.as_ptr(), bytes.len(), &mut error);
        let message = if status != 0 {
            // SAFETY: the module allocated the error buffer.
            unsafe { error.bytes() }.to_vec()
        } else {
            Vec::new()
        };
        if !error.ptr.is_null() {
            (self.symbols.free)(self.module, error);
        }
        if status == 0 {
            return Ok(());
        }
        Err(String::from_utf8_lossy(&message).into_owned())
    }

    /// Notifies the module that a host window closed.
    pub fn window_closed(&self, window: u64) {
        (self.symbols.window_closed)(self.module, window);
    }

    /// Asks the module whether `window` may close.
    pub fn close_requested(&self, window: u64) -> bool {
        match (self.symbols.close_requested)(self.module, window) {
            1 => true,
            0 => false,
            _ => {
                crate::log::warning("close_requested failed; allowing the window to close");
                true
            }
        }
    }

    /// Runs the app update and returns its window requests.
    pub fn update(&self, input: &UpdateInput) -> Result<UpdateOutput, String> {
        let bytes = encode(input);
        self.call_buf(
            |out| (self.symbols.update)(self.module, bytes.as_ptr(), bytes.len(), out),
            decode,
        )
    }

    /// Draws one window and returns its requests.
    pub fn tick(&self, input: &TickInput) -> Result<TickOutput, String> {
        let bytes = encode(input);
        self.call_buf(
            |out| (self.symbols.tick)(self.module, bytes.as_ptr(), bytes.len(), out),
            decode,
        )
    }

    /// Copies the last frame of `window` into a new byte vector.
    pub fn frame(&self, window: u64) -> Option<(Arc<[u8]>, u32, u32, f32)> {
        let (mut width, mut height, mut scale) = (0u32, 0u32, 1.0f32);
        let ptr = (self.symbols.frame)(self.module, window, &mut width, &mut height, &mut scale);
        if ptr.is_null() || width == 0 || height == 0 {
            return None;
        }
        let len = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
        if len > MAX_FRAME_BYTES {
            return None;
        }
        // SAFETY: the module returns a valid frame pointer of width*height*4 bytes until its next
        // call, and we copy it immediately.
        let bytes: Arc<[u8]> = Arc::from(unsafe { std::slice::from_raw_parts(ptr, len) });
        Some((bytes, width, height, scale))
    }

    /// Returns the serialized accessibility tree.
    pub fn accessibility(&self, window: u64) -> Result<Vec<u8>, String> {
        self.call_buf(
            |out| (self.symbols.accessibility)(self.module, window, out),
            |bytes| Ok(bytes.to_vec()),
        )
    }

    /// Applies a serialized accessibility action.
    pub fn accessibility_action(&self, window: u64, request: &[u8]) -> bool {
        (self.symbols.accessibility_action)(self.module, window, request.as_ptr(), request.len())
            == 1
    }

    /// Saves app and window state.
    pub fn save_state(&self) -> Result<Vec<u8>, String> {
        self.call_buf(
            |out| (self.symbols.save_state)(self.module, out),
            |bytes| Ok(bytes.to_vec()),
        )
    }
}

impl Drop for LoadedModule {
    fn drop(&mut self) {
        if !self.module.is_null() {
            (self.symbols.destroy)(self.module);
            self.module = std::ptr::null_mut();
        }
        self.library.take();
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Copies a built library to a unique path so a loaded module never locks cargo's output.
pub fn copy_library(artifact: &Path, sequence: u64) -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join(format!("cpui-dev-{}", std::process::id()));
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("cannot create {}: {error}", dir.display()))?;
    let name = artifact.file_name().and_then(|name| name.to_str()).unwrap_or("module.dll");
    let copy = dir.join(format!("{sequence}-{name}"));
    std::fs::copy(artifact, &copy).map_err(|error| {
        format!(
            "cannot copy {} to {}: {error}",
            artifact.display(),
            copy.display()
        )
    })?;
    Ok(copy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_a_missing_module_reports_an_error() {
        let shared = HostShared::new();
        let bridge = Arc::new(HostBridge::new(shared));
        let error = LoadedModule::load(Path::new("cpui-dev-no-such-module.dll"), &bridge, &[])
            .err()
            .expect("missing module fails");
        assert!(error.contains("cannot load module"), "{error}");
    }

    #[test]
    fn hosted_wakers_wake_by_token_until_unregistered() {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        extern "C" fn wake(data: *mut c_void) {
            // SAFETY: the test passes a pointer to `COUNT`.
            let count = unsafe { &*data.cast::<AtomicU64>() };
            count.fetch_add(1, Ordering::Relaxed);
        }
        extern "C" fn release(_: *mut c_void) {}
        let token = host_register_waker(
            std::ptr::null_mut(),
            wake,
            release,
            (&COUNT as *const AtomicU64).cast_mut().cast(),
        );
        assert_ne!(token, 0);
        host_waker_wake(token as usize);
        assert_eq!(COUNT.load(Ordering::Relaxed), 1);
        host_unregister_waker(std::ptr::null_mut(), token);
        host_waker_wake(token as usize);
        assert_eq!(COUNT.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn copying_uses_unique_names_and_preserves_bytes() {
        let source =
            std::env::temp_dir().join(format!("cpui-dev-source-{}.bin", std::process::id()));
        std::fs::write(&source, b"module bytes").expect("write source");
        let first = copy_library(&source, 9_000_001).expect("first copy");
        let second = copy_library(&source, 9_000_002).expect("second copy");
        assert_ne!(first, second);
        assert_eq!(std::fs::read(&first).expect("read first"), b"module bytes");
        assert_eq!(
            std::fs::read(&second).expect("read second"),
            b"module bytes"
        );
        let _ = std::fs::remove_file(first);
        let _ = std::fs::remove_file(second);
        let _ = std::fs::remove_file(source);
    }
}
