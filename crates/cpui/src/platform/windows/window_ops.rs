//! Windows multi-window operations winit lacks: non-activating show, `WS_EX_NOACTIVATE`,
//! Z-order raise without focus, and Win32 owner-window attachment (`GWLP_HWNDPARENT`).

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GWLP_HWNDPARENT, HWND_TOP, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos, ShowWindow, WS_EX_NOACTIVATE,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

fn hwnd(window: &Window) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

#[cfg(target_pointer_width = "64")]
unsafe fn get_window_long(hwnd: HWND, index: i32) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW;
    // SAFETY: caller guarantees `hwnd` is a valid HWND on the owning thread.
    unsafe { GetWindowLongPtrW(hwnd, index) }
}

#[cfg(target_pointer_width = "32")]
unsafe fn get_window_long(hwnd: HWND, index: i32) -> isize {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowLongW;
    // SAFETY: caller guarantees `hwnd` is a valid HWND on the owning thread.
    unsafe { GetWindowLongW(hwnd, index) as isize }
}

#[cfg(target_pointer_width = "64")]
unsafe fn set_window_long(hwnd: HWND, index: i32, value: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW;
    // SAFETY: caller guarantees `hwnd` is a valid HWND on the owning thread and `value` is valid
    // for `index`.
    unsafe {
        SetWindowLongPtrW(hwnd, index, value);
    }
}

#[cfg(target_pointer_width = "32")]
unsafe fn set_window_long(hwnd: HWND, index: i32, value: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongW;
    // SAFETY: caller guarantees `hwnd` is a valid HWND on the owning thread and `value` is valid
    // for `index`.
    unsafe {
        SetWindowLongW(hwnd, index, value as i32);
    }
}

/// Sets or clears `WS_EX_NOACTIVATE` so Windows does not activate a floating popup window.
pub(crate) fn set_non_activating(window: &Window, non_activating: bool) {
    let Some(handle) = hwnd(window) else {
        return;
    };
    // SAFETY: `handle` belongs to a live winit window on the UI thread; toggling `WS_EX_NOACTIVATE`
    // in `GWL_EXSTYLE` is standard Win32 behavior.
    unsafe {
        let ex = get_window_long(handle, GWL_EXSTYLE);
        let flag = WS_EX_NOACTIVATE as isize;
        let next = if non_activating {
            ex | flag
        } else {
            ex & !flag
        };
        if next != ex {
            set_window_long(handle, GWL_EXSTYLE, next);
        }
    }
}

/// Shows `window`, taking keyboard focus only when `activate` is `true`.
pub(crate) fn show_window(window: &Window, activate: bool) {
    if activate {
        window.set_visible(true);
        return;
    }
    let Some(handle) = hwnd(window) else {
        window.set_visible(true);
        return;
    };
    // SAFETY: `handle` is from a live winit window on the UI thread; `SW_SHOWNOACTIVATE` displays
    // the window without activating it or stealing keyboard focus.
    unsafe {
        ShowWindow(handle, SW_SHOWNOACTIVATE);
    }
}

/// Orders `window` to the top without activating it or stealing keyboard focus.
pub(crate) fn order_front_no_activate(window: &Window) {
    let Some(handle) = hwnd(window) else {
        window.set_visible(true);
        return;
    };
    // SAFETY: `handle` is from a live winit window on the UI thread; `SetWindowPos` with
    // `SWP_NOACTIVATE | SWP_SHOWWINDOW` raises and shows without taking focus.
    unsafe {
        SetWindowPos(
            handle,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

/// Sets `parent` as the Win32 owner of `child`, keeping `child` ordered above `parent`.
pub(crate) fn attach_child_window(parent: &Window, child: &Window) {
    let (Some(parent_hwnd), Some(child_hwnd)) = (hwnd(parent), hwnd(child)) else {
        return;
    };
    // SAFETY: both HWNDs belong to live winit windows on the UI thread; ownership is cleared by
    // `detach_child_window` before either window closes.
    unsafe {
        set_window_long(child_hwnd, GWLP_HWNDPARENT, parent_hwnd as isize);
        SetWindowPos(
            child_hwnd,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Clears the Win32 owner of `child` before closing either window.
pub(crate) fn detach_child_window(_parent: &Window, child: &Window) {
    let Some(child_hwnd) = hwnd(child) else {
        return;
    };
    // SAFETY: `child_hwnd` belongs to a live winit window on the UI thread; 0 detaches the owner.
    unsafe {
        set_window_long(child_hwnd, GWLP_HWNDPARENT, 0);
    }
}
