//! Windows: a named pipe is both the instance's name and its door. Only its first instance can
//! be made, so the process that makes it is the instance, and the system takes the name back when
//! the process ends, however it ends. Later launches open it and hand over their message.
//!
//! All I/O on the pipe is overlapped, and every wait is also a wait for the endpoint to close or
//! for a deadline, after which the call is cancelled and finished before the wait returns. So
//! dropping the endpoint never waits for a client, and a client never leaves a thread behind. The
//! pipe has many instances: one waits for the next launch while others take a message, so
//! launches that arrive together do not wait for each other.
//!
//! The pipe's security descriptor grants access only to the current user's SID (excluding other
//! local accounts and built-in groups such as Administrators), and refuses remote clients. Both
//! sides also verify the peer process's token user SID before exchanging launch data, so a pipe
//! pre-created by another local user is refused rather than written to.
//!
//! Scope: this module. Every `unsafe` block has a `// SAFETY:` comment.
#![allow(unsafe_code)] // Win32 calls

use std::ffi::{OsStr, c_void};
use std::fs::OpenOptions;
use std::io;
use std::mem::size_of;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::IntoRawHandle;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree, WAIT_OBJECT_0};
use windows::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{
    GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile,
    SECURITY_ANONYMOUS, SECURITY_SQOS_PRESENT, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
    PIPE_WAIT,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcess, INFINITE, OpenProcess, OpenProcessToken,
    PROCESS_QUERY_LIMITED_INFORMATION, ResetEvent, SetEvent, WaitForMultipleObjects,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;
use windows::core::{PCWSTR, PWSTR};

use super::{Claim, Sent};
use crate::Error;
use crate::single_instance::message::{self, ACK, HEADER};
use crate::single_instance::{Shared, name};

/// How long either side waits on the other.
const WAIT: Duration = Duration::from_secs(2);
/// The pipe's buffers, in bytes: a command line fits.
const BUFFER: u32 = 64 * 1024;
/// How many launches are read at once; one more is read by the thread that waits for launches.
const WORKERS: usize = 8;
/// `ERROR_ACCESS_DENIED`, which making the first instance of a pipe that exists gives, and
/// opening one this process may not write to, as an elevated instance's from a normal launch.
/// `ERROR_PIPE_BUSY` is what opening one all of whose instances are busy gives.
const DENIED: i32 = 5;
const BUSY: i32 = 231;
/// `ERROR_IO_PENDING`: the call goes on, and the event of its `OVERLAPPED` is set when it ends.
const PENDING: i32 = 997;
/// `ERROR_PIPE_CONNECTED`: the client came between the pipe's making and the call to wait for it.
const CONNECTED: i32 = 535;
/// `ERROR_OPERATION_ABORTED`: what a call that was cancelled ends with.
const ABORTED: i32 = 995;
/// `ERROR_INSUFFICIENT_BUFFER`: the first `GetTokenInformation` call only reports the size needed.
const INSUFFICIENT_BUFFER: i32 = 122;

/// What this process keeps while it is the instance.
#[derive(Debug)]
pub(crate) struct Endpoint {
    /// Set to close the endpoint, which every wait of the thread also waits for.
    stop: Arc<Event>,
    thread: Option<JoinHandle<()>>,
}

pub(crate) fn claim(id: &str, shared: &Arc<Shared>) -> Result<Claim, Error> {
    let user_sid = current_user_sid().map_err(|error| unavailable(&error))?;
    let security = SecurityDescriptor::only_user(&user_sid).map_err(|error| unavailable(&error))?;
    let name: Vec<u16> = pipe_name(id, &user_sid).encode_utf16().chain([0]).collect();
    let first = match create(&name, true, &security) {
        Ok(pipe) => pipe,
        Err(error) => {
            return match error.raw_os_error() {
                Some(DENIED | BUSY) => Ok(Claim::Taken),
                _ => Err(unavailable(&error)),
            };
        }
    };
    let stop = Arc::new(Event::new().map_err(|error| unavailable(&error))?);
    let thread = {
        let (shared, stop) = (shared.clone(), stop.clone());
        thread::Builder::new()
            .name("cpui-single-instance".into())
            .spawn(move || serve(first, &name, &user_sid, &security, &shared, &stop))
            .map_err(|error| unavailable(&error))?
    };
    Ok(Claim::Held(Endpoint {
        stop,
        thread: Some(thread),
    }))
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.stop.set();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Takes what launches hand over until `stop` is set, and returns once every pipe is closed, so
/// that the name is free again.
fn serve(
    first: Pipe,
    name: &[u16],
    user_sid: &str,
    security: &SecurityDescriptor,
    shared: &Shared,
    stop: &Event,
) {
    let busy = AtomicUsize::new(0);
    let busy = &busy;
    thread::scope(|scope| {
        let mut next = Some(first);
        loop {
            // The next instance is made as soon as the one before has a client, so that the
            // name has one waiting for the launches that follow.
            let made = match next.take() {
                Some(pipe) => Ok(pipe),
                None => create(name, false, security),
            };
            let pipe = match made {
                Ok(pipe) => pipe,
                // Out of memory or handles: wait for some to come back.
                Err(_) if stop.wait(Duration::from_millis(50)) => return,
                Err(_) => continue,
            };
            if pipe.connect(stop).is_err() || stop.is_set() {
                if stop.is_set() {
                    return;
                }
                stop.wait(Duration::from_millis(50));
                continue;
            }
            if busy.load(Ordering::Acquire) >= WORKERS {
                // Too many at once: this one waits for its turn, and the rest for this thread.
                receive(&pipe, user_sid, shared, stop);
                continue;
            }
            busy.fetch_add(1, Ordering::AcqRel);
            let spawned = thread::Builder::new()
                .name("cpui-single-instance-launch".into())
                .spawn_scoped(scope, move || {
                    receive(&pipe, user_sid, shared, stop);
                    busy.fetch_sub(1, Ordering::AcqRel);
                });
            if spawned.is_err() {
                // The closure, and with it the pipe, is gone: the launch is let go.
                busy.fetch_sub(1, Ordering::AcqRel);
            }
        }
    });
}

/// Reads one message from the client, queues it and answers. Anything else is let go.
///
/// Fails closed if the client's process or token cannot be queried (including cross-integrity
/// launches whose token is inaccessible to this process) or belongs to a different user SID.
fn receive(pipe: &Pipe, user_sid: &str, shared: &Shared, stop: &Event) {
    let mut client = 0_u32;
    // SAFETY: the handle is the pipe's, and the pointer is to a live `u32`.
    if unsafe { GetNamedPipeClientProcessId(pipe.handle, &raw mut client) }.is_err() {
        return;
    }
    if !process_matches_user(client, user_sid) {
        return;
    }

    let deadline = Instant::now() + WAIT;
    let mut header = [0; HEADER];
    if pipe.read_exact(&mut header, Some(stop), deadline).is_err() {
        return;
    }
    let Some(len) = message::body_len(&header) else {
        return;
    };
    let mut body = vec![0; len];
    if pipe.read_exact(&mut body, Some(stop), deadline).is_err() {
        return;
    }
    if let Some(activation) = message::decode(&body)
        && !stop.is_set()
    {
        shared.push(activation);
        if pipe.write_all(&[ACK], Some(stop), deadline).is_ok() {
            // The client hangs up once it has read the answer, which closing sooner would drop. One
            // that does not is let go after `WAIT`.
            let _ = pipe.read_exact(&mut [0], Some(stop), Instant::now() + WAIT);
        }
    }
}

pub(crate) fn forward(id: &str, message: &[u8]) -> Result<Sent, Error> {
    let user_sid = current_user_sid().map_err(|error| unavailable(&error))?;
    let name = pipe_name(id, &user_sid);
    let deadline = Instant::now() + WAIT;
    let pipe = loop {
        // Overlapped, so that the exchange can be given up on without leaving a call behind, and
        // `SECURITY_ANONYMOUS` so a squatting server cannot impersonate this process's token.
        let opened = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(FILE_FLAG_OVERLAPPED.0 | SECURITY_SQOS_PRESENT.0 | SECURITY_ANONYMOUS.0)
            .open(&name);
        match opened {
            Ok(file) => match Pipe::own(HANDLE(file.into_raw_handle())) {
                Ok(pipe) => break pipe,
                Err(error) => return Err(unavailable(&error)),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Sent::Gone),
            // Every instance is busy handing over, or has not yet been followed by another: wait
            // for one to be free.
            Err(error) if error.raw_os_error() == Some(BUSY) => {
                if Instant::now() >= deadline {
                    return Err(Error::Unreachable);
                }
                thread::sleep(Duration::from_millis(10));
            }
            // The instance runs with rights this process lacks: it is there, and cannot be told.
            Err(error) if error.raw_os_error() == Some(DENIED) => return Err(Error::Unreachable),
            Err(error) => return Err(unavailable(&error)),
        }
    };
    // Verify the pipe server belongs to the same user before granting foreground rights or writing
    // launch arguments, so a pipe pre-created by another local user is refused.
    let mut server = 0_u32;
    // SAFETY: the handle is the pipe's, and the pointer is to a live `u32`.
    if unsafe { GetNamedPipeServerProcessId(pipe.handle, &raw mut server) }.is_err()
        || !process_matches_user(server, &user_sid)
    {
        return Err(Error::Unreachable);
    }
    // The window the instance brings forward may only come to the front for a process this
    // launch has allowed; this one has the user's last input, and the instance does not.
    // SAFETY: takes a process id and touches no memory.
    let _ = unsafe { AllowSetForegroundWindow(server) };

    let deadline = Instant::now() + WAIT;
    let mut answer = [0];
    let sent = pipe
        .write_all(message, None, deadline)
        .and_then(|()| pipe.read_exact(&mut answer, None, deadline));
    match sent {
        Ok(()) if answer[0] == ACK => Ok(Sent::Done),
        _ => Err(Error::Unreachable),
    }
}

/// An instance of the pipe `name`, NUL-terminated; the first if `first`, which fails if the pipe
/// exists.
fn create(name: &[u16], first: bool, security: &SecurityDescriptor) -> io::Result<Pipe> {
    let mut open = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        open |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let attributes = security.attributes();
    // SAFETY: `name` is NUL-terminated and outlives the call, and `attributes` points to a live
    // self-relative security descriptor owned by `security` for the duration of the call.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(name.as_ptr()),
            open,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            BUFFER,
            BUFFER,
            0,
            Some(&raw const attributes),
        )
    };
    if handle.is_invalid() {
        return Err(io::Error::last_os_error());
    }
    Pipe::own(handle)
}

/// A pipe, open until dropped, for overlapped calls: one at a time, each finished before the next.
struct Pipe {
    handle: HANDLE,
    /// Set by the call in progress when it ends.
    done: Event,
}

// SAFETY: a pipe handle may be used from any thread, and calls on it are made one at a time by
// whoever holds the `Pipe`.
unsafe impl Send for Pipe {}

impl Pipe {
    /// Takes `handle`, which is closed with the pipe, or at once if it cannot be used.
    fn own(handle: HANDLE) -> io::Result<Pipe> {
        match Event::new() {
            Ok(done) => Ok(Pipe { handle, done }),
            Err(error) => {
                // SAFETY: `handle` is the caller's, which it gave up.
                let _ = unsafe { CloseHandle(handle) };
                Err(error)
            }
        }
    }

    /// Waits for a client to open the pipe, until `stop` is set.
    fn connect(&self, stop: &Event) -> io::Result<()> {
        // SAFETY: the handle is the pipe's, and `run` gives the `OVERLAPPED` of the call.
        match self.run(Some(stop), None, |ov| unsafe {
            ConnectNamedPipe(self.handle, Some(ov))
        }) {
            Ok(_) => Ok(()),
            Err(error) if error.raw_os_error() == Some(CONNECTED) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Fills `buf` from the pipe by `deadline`, or until `stop` is set.
    fn read_exact(
        &self,
        buf: &mut [u8],
        stop: Option<&Event>,
        deadline: Instant,
    ) -> io::Result<()> {
        let mut done = 0;
        while done < buf.len() {
            let rest = &mut buf[done..];
            // SAFETY: the handle is the pipe's, `rest` stays borrowed until the call ends, which
            // `run` waits for, and `run` gives the `OVERLAPPED` of the call.
            let read = self.run(stop, Some(deadline), |ov| unsafe {
                ReadFile(self.handle, Some(rest), None, Some(ov))
            })?;
            if read == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            done += read as usize;
        }
        Ok(())
    }

    /// Writes all of `buf` to the pipe by `deadline`, or until `stop` is set.
    fn write_all(&self, buf: &[u8], stop: Option<&Event>, deadline: Instant) -> io::Result<()> {
        let mut done = 0;
        while done < buf.len() {
            let rest = &buf[done..];
            // SAFETY: as in `read_exact`.
            let written = self.run(stop, Some(deadline), |ov| unsafe {
                WriteFile(self.handle, Some(rest), None, Some(ov))
            })?;
            if written == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            done += written as usize;
        }
        Ok(())
    }

    /// Starts a call with `start`, which is given its `OVERLAPPED`, and waits until it ends, `stop`
    /// is set or `deadline`, if any, passes; then cancels it, and returns only once it has ended, so that
    /// nothing it was given is used later. The bytes it moved.
    fn run(
        &self,
        stop: Option<&Event>,
        deadline: Option<Instant>,
        start: impl FnOnce(*mut OVERLAPPED) -> windows::core::Result<()>,
    ) -> io::Result<u32> {
        let mut overlapped = OVERLAPPED {
            hEvent: self.done.0,
            ..OVERLAPPED::default()
        };
        self.done.reset();
        let pending = match start(&raw mut overlapped) {
            Ok(()) => false,
            Err(error) => match win32(&error) {
                error if error.raw_os_error() == Some(PENDING) => true,
                error => return Err(error),
            },
        };
        let mut cancelled = false;
        if pending {
            let mut events = [self.done.0; 2];
            let count = match stop {
                Some(stop) => {
                    events[1] = stop.0;
                    2
                }
                None => 1,
            };
            let wait = deadline.map_or(INFINITE, |deadline| {
                millis(deadline.saturating_duration_since(Instant::now()))
            });
            // SAFETY: the handles are events that stay open through the call.
            let waited = unsafe { WaitForMultipleObjects(&events[..count], false, wait) };
            if waited != WAIT_OBJECT_0 {
                // SAFETY: the handle is the pipe's, and `overlapped` is that of the call.
                let _ = unsafe { CancelIoEx(self.handle, Some(&raw const overlapped)) };
                cancelled = true;
            }
        }
        let mut moved = 0_u32;
        // SAFETY: the handle is the pipe's, `overlapped` is that of the call, and `moved` is live.
        // Waiting is for the end of a call that has finished, or that was cancelled.
        let result = unsafe {
            GetOverlappedResult(self.handle, &raw const overlapped, &raw mut moved, true)
        };
        match result {
            Ok(()) => Ok(moved),
            Err(error) => {
                let error = win32(&error);
                match cancelled && error.raw_os_error() == Some(ABORTED) {
                    true => Err(io::ErrorKind::TimedOut.into()),
                    false => Err(error),
                }
            }
        }
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        // SAFETY: the pipe's own handle, which no call is using: each ends before `run` returns.
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

/// A manual-reset event, which stays set once it is.
#[derive(Debug)]
struct Event(HANDLE);

// SAFETY: an event may be set, reset and waited for from any thread.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}

impl Event {
    fn new() -> io::Result<Event> {
        // SAFETY: no security attributes and no name are passed.
        let handle = unsafe { CreateEventW(None, true, false, PCWSTR::null()) };
        handle.map(Event).map_err(|error| win32(&error))
    }

    fn set(&self) {
        // SAFETY: the handle is this event's, open until it drops.
        let _ = unsafe { SetEvent(self.0) };
    }

    fn reset(&self) {
        // SAFETY: as above.
        let _ = unsafe { ResetEvent(self.0) };
    }

    fn is_set(&self) -> bool {
        self.wait(Duration::ZERO)
    }

    /// Waits up to `timeout` for the event to be set; whether it is.
    fn wait(&self, timeout: Duration) -> bool {
        // SAFETY: as above.
        unsafe { WaitForSingleObject(self.0, millis(timeout)) == WAIT_OBJECT_0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: as above.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// `time` in milliseconds, kept short of the value that means forever.
fn millis(time: Duration) -> u32 {
    u32::try_from(time.as_millis()).map_or(u32::MAX - 1, |ms| ms.min(u32::MAX - 1))
}

/// The error of a Win32 call: its code is the error made an `HRESULT`.
fn win32(error: &windows::core::Error) -> io::Error {
    io::Error::from_raw_os_error(error.code().0 & 0xffff)
}

/// A self-relative Win32 security descriptor allocated by `LocalAlloc` and freed on drop.
struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

// SAFETY: `PSECURITY_DESCRIPTOR` points to an immutable self-relative security descriptor
// allocated on the process heap by `LocalAlloc`, which may be read and freed from any thread.
unsafe impl Send for SecurityDescriptor {}

impl SecurityDescriptor {
    /// Builds a security descriptor whose protected DACL grants full access only to `user_sid`.
    ///
    /// Using `D:P(...)` blocks inheritance and excludes other local accounts as well as built-in
    /// groups like `Administrators`, matching the per-user isolation on Unix.
    fn only_user(user_sid: &str) -> io::Result<Self> {
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;{user_sid})\0").encode_utf16().collect();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `sddl` is a NUL-terminated UTF-16 string and `descriptor` is a live output slot.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &raw mut descriptor,
                None,
            )
        }
        .map_err(|error| win32(&error))?;
        Ok(Self(descriptor))
    }

    fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).unwrap_or(u32::MAX),
            lpSecurityDescriptor: self.0.0,
            bInheritHandle: false.into(),
        }
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            // SAFETY: `self.0` was allocated by
            // `ConvertStringSecurityDescriptorToSecurityDescriptorW` via `LocalAlloc`.
            let _ = unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
        }
    }
}

/// A Win32 handle owned by this scope and closed on drop.
struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: `self.0` is an owned Win32 handle not shared with any other owner.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// A UTF-16 string allocated by Win32 via `LocalAlloc` and freed on drop.
struct LocalString(PWSTR);

impl Drop for LocalString {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was allocated by `ConvertSidToStringSidW` via `LocalAlloc`.
            let _ = unsafe { LocalFree(Some(HLOCAL(self.0.0.cast::<c_void>()))) };
        }
    }
}

/// Returns the string SID of the current process's token user.
fn current_user_sid() -> io::Result<String> {
    // SAFETY: `GetCurrentProcess` returns a pseudo-handle that does not need closing.
    let process = unsafe { GetCurrentProcess() };
    let mut token = HANDLE::default();
    // SAFETY: `process` is the current process pseudo-handle and `token` is a live output slot.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut token) }
        .map_err(|error| win32(&error))?;
    let token = OwnedHandle(token);
    token_user_sid(token.0)
}

/// Returns the string SID of the token user for process `pid`.
fn process_user_sid(pid: u32) -> io::Result<String> {
    // SAFETY: opens a handle to `pid` with query-only rights.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .map_err(|error| win32(&error))?;
    let process = OwnedHandle(process);
    let mut token = HANDLE::default();
    // SAFETY: `process.0` is a valid process handle and `token` is a live output slot.
    unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &raw mut token) }
        .map_err(|error| win32(&error))?;
    let token = OwnedHandle(token);
    token_user_sid(token.0)
}

/// Extracts the string SID from a token opened with `TOKEN_QUERY`.
fn token_user_sid(token: HANDLE) -> io::Result<String> {
    let mut needed = 0_u32;
    // SAFETY: `token` is a valid token handle opened with `TOKEN_QUERY`; passing `None` and `0`
    // queries the required buffer size into `needed`.
    match unsafe { GetTokenInformation(token, TokenUser, None, 0, &raw mut needed) } {
        Ok(()) => {}
        Err(error) => {
            let error = win32(&error);
            if error.raw_os_error() != Some(INSUFFICIENT_BUFFER) {
                return Err(error);
            }
        }
    }
    let byte_len = needed as usize;
    if byte_len < size_of::<TOKEN_USER>() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "token user buffer smaller than TOKEN_USER",
        ));
    }
    // `Vec<u64>` guarantees 8-byte alignment, satisfying `TOKEN_USER`'s alignment requirement.
    let words = byte_len.div_ceil(size_of::<u64>());
    let mut buffer = vec![0_u64; words];
    let capacity = u32::try_from(words * size_of::<u64>()).unwrap_or(needed);
    // SAFETY: `token` is valid, `buffer` is 8-byte aligned with `capacity` writable bytes
    // (at least `needed`), and `needed` is a live `u32`.
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast::<c_void>()),
            capacity,
            &raw mut needed,
        )
    }
    .map_err(|error| win32(&error))?;
    // SAFETY: `GetTokenInformation(TokenUser)` initialized a `TOKEN_USER` at the start of the
    // 8-byte aligned `buffer`, which is at least `size_of::<TOKEN_USER>()` bytes long.
    let sid = unsafe { (*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    let mut raw = PWSTR::null();
    // SAFETY: `sid` points into `buffer` which stays alive for the call, and `raw` is a live slot.
    unsafe { ConvertSidToStringSidW(sid, &raw mut raw) }.map_err(|error| win32(&error))?;
    let guard = LocalString(raw);
    // SAFETY: `guard.0` is a NUL-terminated UTF-16 string allocated by `ConvertSidToStringSidW`
    // and remains valid until `guard` drops.
    unsafe { guard.0.to_string() }
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// Returns whether process `pid` runs under the user SID `expected_sid`.
///
/// Fails closed (`false`) if the process cannot be opened or its token cannot be queried.
fn process_matches_user(pid: u32, expected_sid: &str) -> bool {
    process_user_sid(pid).is_ok_and(|sid| sid == expected_sid)
}

/// The pipe of `id`: pipes are shared by every user of the machine, so the user's SID is in the
/// name.
fn pipe_name(id: &str, user_sid: &str) -> String {
    format!(r"\\.\pipe\{}", name(id, OsStr::new(user_sid)))
}

fn unavailable(error: &io::Error) -> Error {
    Error::Unavailable(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_user_sid_is_valid_sid() {
        let sid = current_user_sid().expect("current process token user SID");
        assert!(sid.starts_with("S-1-"), "unexpected SID format: {sid}");
    }

    #[test]
    fn current_process_matches_current_user() {
        let sid = current_user_sid().expect("current process token user SID");
        let pid = std::process::id();
        assert!(process_matches_user(pid, &sid));
        assert!(!process_matches_user(pid, "S-1-5-18"));
    }

    #[test]
    fn pipe_name_isolates_distinct_sids() {
        let a = pipe_name("com.example.app", "S-1-5-21-1-2-3-1001");
        let b = pipe_name("com.example.app", "S-1-5-21-1-2-3-1002");
        assert!(a.starts_with(r"\\.\pipe\cpui-"));
        assert_ne!(a, b);
    }

    #[test]
    fn security_descriptor_restricts_pipe_dacl_to_current_user() {
        use windows::Win32::Security::Authorization::{
            ConvertSecurityDescriptorToStringSecurityDescriptorW, GetSecurityInfo, SE_KERNEL_OBJECT,
        };
        use windows::Win32::Security::DACL_SECURITY_INFORMATION;

        let sid = current_user_sid().expect("current process token user SID");
        let security = SecurityDescriptor::only_user(&sid).expect("SDDL security descriptor");
        let id = format!("cpui-sec-test-{}", std::process::id());
        let wide: Vec<u16> = pipe_name(&id, &sid).encode_utf16().chain([0]).collect();
        let pipe = create(&wide, true, &security).expect("create pipe with user-only DACL");

        let mut queried = PSECURITY_DESCRIPTOR::default();
        // SAFETY: `pipe.handle` is a live named-pipe handle and `queried` is a live output slot.
        let err = unsafe {
            GetSecurityInfo(
                pipe.handle,
                SE_KERNEL_OBJECT,
                DACL_SECURITY_INFORMATION,
                None,
                None,
                None,
                None,
                Some(&raw mut queried),
            )
        };
        err.ok().expect("query pipe DACL");
        let queried = SecurityDescriptor(queried);

        let mut raw_sddl = PWSTR::null();
        // SAFETY: `queried.0` is a valid security descriptor owned by `queried`, and `raw_sddl` is
        // a live output slot.
        unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                queried.0,
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &raw mut raw_sddl,
                None,
            )
        }
        .expect("format pipe DACL as SDDL");
        let guard = LocalString(raw_sddl);
        // SAFETY: `guard.0` is a NUL-terminated UTF-16 string allocated by Win32.
        let sddl = unsafe { guard.0.to_string() }.expect("valid UTF-16 SDDL");

        assert!(
            sddl.starts_with("D:P("),
            "expected protected DACL, got {sddl}"
        );
        assert_eq!(
            sddl.matches('(').count(),
            1,
            "expected a single ACE, got {sddl}"
        );
        assert!(
            sddl.ends_with(&format!(";;;{sid})")),
            "expected ACE for current user {sid}, got {sddl}"
        );
        assert!(
            !sddl.contains(";;;BA)"),
            "DACL must not grant Administrators: {sddl}"
        );
        assert!(
            !sddl.contains(";;;WD)"),
            "DACL must not grant Everyone: {sddl}"
        );
    }
}
