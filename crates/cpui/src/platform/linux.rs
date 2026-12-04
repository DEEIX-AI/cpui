//! Clipboard text and images on Linux and other Unix desktops via the X11 `CLIPBOARD` selection
//! (through `XWayland` on Wayland). File dialogs are in [`file_dialog`], and the desktop's settings
//! come from the [`portal`] and, on X11, from [`xsettings`].
//!
//! A background thread owns the connection, serving our text and receiving others' text and PNG
//! images, large ones in parts. Our text is sent whole, so text over the X11 request limit is not
//! served.

mod file_dialog;
pub(crate) mod portal;
mod window_ops;
pub(crate) mod xsettings;

pub(crate) use file_dialog::show as show_file_dialog;
pub(crate) use window_ops::{attach_child_window, detach_child_window};

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, Property,
    SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, SelectionRequestEvent, Window, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, COPY_FROM_PARENT, CURRENT_TIME, NONE};

/// Whether `window` is a Wayland window rather than an X11 one.
pub(crate) fn is_wayland(window: &winit::window::Window) -> bool {
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle().map(|handle| handle.as_raw());
    matches!(handle, Ok(RawWindowHandle::Wayland(_)))
}

/// Whether a compositing manager runs on the default X screen, so that windows show their alpha.
/// It owns the selection `_NET_WM_CM_Sn` of screen `n`.
pub(crate) fn composited() -> bool {
    let owned = || {
        let (conn, screen) = RustConnection::connect(None).ok()?;
        let name = format!("_NET_WM_CM_S{screen}");
        let atom = conn.intern_atom(false, name.as_bytes()).ok()?.reply().ok()?.atom;
        let owner = conn.get_selection_owner(atom).ok()?.reply().ok()?.owner;
        Some(owner != NONE)
    };
    owned().unwrap_or(false)
}

/// Longest wait for another program's clipboard, and between the parts of large data.
const TIMEOUT: Duration = Duration::from_millis(500);

/// Largest data taken from another program.
const MAX_BYTES: usize = 256 * 1024 * 1024;

struct Atoms {
    clipboard: Atom,
    utf8: Atom,
    png: Atom,
    targets: Atom,
    incr: Atom,
    /// Window property receiving the data.
    property: Atom,
}

/// What the background thread passes on from the clipboard's owner.
enum Reply {
    /// The data of a target, `None` if refused or too large.
    Data(Atom, Option<Vec<u8>>),
    /// A part of large data arrived; more follow.
    Part,
}

/// Large data arriving in parts.
struct Parts {
    target: Atom,
    data: Vec<u8>,
}

/// The connection and the window receiving selection events.
struct X11 {
    conn: RustConnection,
    window: Window,
    atoms: Atoms,
    /// Text while we own the clipboard.
    owned: Mutex<Option<String>>,
    /// The owner's answers, from the background thread.
    replies: Mutex<Receiver<Reply>>,
    /// Large data arriving for the current request.
    parts: Mutex<Option<Parts>>,
}

/// Connected on first use; a failure is not retried.
static X: OnceLock<Option<&'static X11>> = OnceLock::new();

fn connect() -> Option<&'static X11> {
    let (conn, screen) = RustConnection::connect(None).ok()?;
    let root = conn.setup().roots.get(screen)?.root;
    let window = conn.generate_id().ok()?;
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        window,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        COPY_FROM_PARENT,
        // Each part of large data is announced as a change of the property.
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )
    .ok()?;
    let atom = |name: &[u8]| Some(conn.intern_atom(false, name).ok()?.reply().ok()?.atom);
    let atoms = Atoms {
        clipboard: atom(b"CLIPBOARD")?,
        utf8: atom(b"UTF8_STRING")?,
        png: atom(b"image/png")?,
        targets: atom(b"TARGETS")?,
        incr: atom(b"INCR")?,
        property: atom(b"CPUI_CLIPBOARD")?,
    };
    conn.flush().ok()?;
    let (send, replies) = channel();
    let x: &'static X11 = Box::leak(Box::new(X11 {
        conn,
        window,
        atoms,
        owned: Mutex::new(None),
        replies: Mutex::new(replies),
        parts: Mutex::new(None),
    }));
    std::thread::Builder::new()
        .name("cpui-clipboard".into())
        .spawn(move || serve(x, &send))
        .ok()?;
    Some(x)
}

/// Handles selection events until disconnected.
fn serve(x: &X11, replies: &Sender<Reply>) {
    while let Ok(event) = x.conn.wait_for_event() {
        let reply = match event {
            Event::SelectionRequest(request) => {
                answer(x, &request);
                None
            }
            Event::SelectionClear(clear) => {
                lost(x, clear.selection);
                None
            }
            Event::SelectionNotify(notify) => Some(received(x, notify.target, notify.property)),
            Event::PropertyNotify(notify)
                if notify.atom == x.atoms.property && notify.state == Property::NEW_VALUE =>
            {
                part(x)
            }
            _ => None,
        };
        if let Some(reply) = reply {
            let _ = replies.send(reply);
        }
    }
}

/// Handles selection loss. The notice may arrive after we copied and took ownership again, so check
/// ownership first. Holding the `owned` lock prevents interleaving with [`set_text`].
fn lost(x: &X11, selection: Atom) {
    let mut owned = x.owned.lock().unwrap_or_else(PoisonError::into_inner);
    let owner = (x.conn.get_selection_owner(selection).ok())
        .and_then(|cookie| cookie.reply().ok())
        .map(|reply| reply.owner);
    if owner != Some(x.window) {
        *owned = None;
    }
}

/// Sends our text to a requester, refusing unsupported formats.
fn answer(x: &X11, request: &SelectionRequestEvent) {
    let atoms = &x.atoms;
    let owned = x.owned.lock().unwrap_or_else(PoisonError::into_inner);
    let (target, property, requestor) = (request.target, request.property, request.requestor);
    let string = u32::from(AtomEnum::STRING);
    let done = if target == atoms.targets {
        let formats = [atoms.targets, atoms.utf8, string];
        let kind = AtomEnum::ATOM;
        let set = x.conn.change_property32(PropMode::REPLACE, requestor, property, kind, &formats);
        set.is_ok()
    } else if let Some(text) = owned.as_deref()
        && (target == atoms.utf8 || target == string)
    {
        let bytes = text.as_bytes();
        let set = x.conn.change_property8(PropMode::REPLACE, requestor, property, target, bytes);
        set.is_ok()
    } else {
        false
    };
    let notify = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: request.time,
        requestor,
        selection: request.selection,
        target,
        property: if done { property } else { NONE },
    };
    let _ = x.conn.send_event(false, requestor, EventMask::NO_EVENT, notify);
    let _ = x.conn.flush();
}

/// The owner's answer for `target`, written to `property` or refused with `NONE`. Large data
/// starts arriving in parts.
fn received(x: &X11, target: Atom, property: Atom) -> Reply {
    let mut parts = x.parts.lock().unwrap_or_else(PoisonError::into_inner);
    *parts = None;
    let Some((kind, data)) = (property != NONE).then(|| take(x)).flatten() else {
        return Reply::Data(target, None);
    };
    if kind != x.atoms.incr {
        return Reply::Data(target, Some(data));
    }
    // Deleting the property asks for the first part.
    *parts = Some(Parts {
        target,
        data: Vec::new(),
    });
    Reply::Part
}

/// Takes the next part of large data, if any is arriving; an empty part ends it.
fn part(x: &X11) -> Option<Reply> {
    let mut parts = x.parts.lock().unwrap_or_else(PoisonError::into_inner);
    let mut arriving = parts.take()?;
    let target = arriving.target;
    let Some((_, data)) = take(x) else {
        return Some(Reply::Data(target, None));
    };
    if data.is_empty() {
        return Some(Reply::Data(target, Some(arriving.data)));
    }
    if arriving.data.len() + data.len() > MAX_BYTES {
        return Some(Reply::Data(target, None));
    }
    arriving.data.extend(data);
    *parts = Some(arriving);
    Some(Reply::Part)
}

/// Reads and deletes the property receiving data: its type and bytes.
fn take(x: &X11) -> Option<(Atom, Vec<u8>)> {
    let property = x.atoms.property;
    let request = x.conn.get_property(true, x.window, property, AtomEnum::ANY, 0, u32::MAX);
    let reply = request.ok()?.reply().ok()?;
    Some((reply.type_, reply.value))
}

/// Asks the clipboard's owner for `target`; `None` if refused, unanswered or too large.
fn request(x: &X11, target: Atom) -> Option<Vec<u8>> {
    let replies = x.replies.lock().unwrap_or_else(PoisonError::into_inner);
    // Drop answers that arrived after a timeout, and stop taking parts of one.
    while replies.try_recv().is_ok() {}
    *x.parts.lock().unwrap_or_else(PoisonError::into_inner) = None;
    let atoms = &x.atoms;
    let (window, property) = (x.window, atoms.property);
    let convert = x
        .conn
        .convert_selection(window, atoms.clipboard, target, property, CURRENT_TIME);
    convert.ok()?;
    x.conn.flush().ok()?;
    // Each part gives the owner another `TIMEOUT`.
    loop {
        match replies.recv_timeout(TIMEOUT).ok()? {
            Reply::Data(answered, data) if answered == target => return data,
            Reply::Data(..) | Reply::Part => {}
        }
    }
}

pub(crate) fn text() -> Option<String> {
    let x = (*X.get_or_init(connect))?;
    if let Some(text) = x.owned.lock().unwrap_or_else(PoisonError::into_inner).clone() {
        return Some(text);
    }
    request(x, x.atoms.utf8).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// The clipboard's PNG image; `None` while we own it, as we only copy text.
pub(crate) fn image() -> Option<Vec<u8>> {
    let x = (*X.get_or_init(connect))?;
    if x.owned.lock().unwrap_or_else(PoisonError::into_inner).is_some() {
        return None;
    }
    request(x, x.atoms.png)
}

pub(crate) fn set_text(text: &str) {
    let Some(x) = *X.get_or_init(connect) else {
        return;
    };
    // Hold the lock until the ownership request is sent, so [`lost`] cannot interleave.
    let mut owned = x.owned.lock().unwrap_or_else(PoisonError::into_inner);
    *owned = Some(text.to_owned());
    let _ = x.conn.set_selection_owner(x.window, x.atoms.clipboard, CURRENT_TIME);
    let _ = x.conn.flush();
}
