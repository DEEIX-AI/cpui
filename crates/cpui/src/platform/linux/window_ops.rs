//! X11 multi-window operations winit lacks: setting and clearing `WM_TRANSIENT_FOR` so modal and
//! popup child windows stay ordered above their parent window. Wayland windows are unaffected.

use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

fn x11_id(window: &Window) -> Option<u32> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok(),
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        _ => None,
    }
}

/// Marks `child` as `WM_TRANSIENT_FOR` `parent` on X11, keeping it ordered above `parent`.
pub(crate) fn attach_child_window(parent: &Window, child: &Window) {
    let (Some(parent_id), Some(child_id)) = (x11_id(parent), x11_id(child)) else {
        return;
    };
    let Ok((conn, _)) = RustConnection::connect(None) else {
        return;
    };
    let _ = conn.change_property32(
        PropMode::REPLACE,
        child_id,
        AtomEnum::WM_TRANSIENT_FOR,
        AtomEnum::WINDOW,
        &[parent_id],
    );
    let _ = conn.flush();
}

/// Clears `WM_TRANSIENT_FOR` on `child` on X11 before closing either window.
pub(crate) fn detach_child_window(_parent: &Window, child: &Window) {
    let Some(child_id) = x11_id(child) else {
        return;
    };
    let Ok((conn, _)) = RustConnection::connect(None) else {
        return;
    };
    let _ = conn.delete_property(child_id, u32::from(AtomEnum::WM_TRANSIENT_FOR));
    let _ = conn.flush();
}
