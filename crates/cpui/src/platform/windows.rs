//! Windows features winit lacks: clipboard text and images, file dialogs, the system
//! appearance, the taskbar badge and showing a window the pointer goes through.

// Scope: this module and its children. Every `unsafe` block has a `// SAFETY:` comment.
#![allow(unsafe_code)] // Win32 clipboard, dialog, registry and taskbar APIs

pub(crate) mod appearance;
pub(crate) mod badge;
mod file_dialog;

pub(crate) use file_dialog::{raise as raise_file_dialog, show as show_file_dialog};

use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{LWA_ALPHA, SetLayeredWindowAttributes};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Keeps showing what `window` draws once it is a layered window, as winit makes one the
/// pointer goes through: the system shows such a window only after it is told how. Not for a
/// window that keeps alpha, which is shown from its own bitmap.
pub(crate) fn show_layered(window: &winit::window::Window) {
    let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) else {
        return;
    };
    // SAFETY: the handle is the live window's; full opacity for the whole window has no key.
    unsafe { SetLayeredWindowAttributes(handle.hwnd.get() as _, 0, 255, LWA_ALPHA) };
}

/// NUL-terminated UTF-16 text.
const CF_UNICODETEXT: u32 = 13;
/// A device-independent bitmap without its file header.
const CF_DIB: u32 = 8;
/// The same, with color space information and an alpha mask.
const CF_DIBV5: u32 = 17;

/// Clipboard managers and others hold the clipboard briefly, so retry.
const OPEN_ATTEMPTS: u32 = 5;
const OPEN_RETRY: std::time::Duration = std::time::Duration::from_millis(5);

/// Runs `f` with the clipboard open; `None` if it stays busy.
fn with_clipboard<R>(f: impl FnOnce() -> Option<R>) -> Option<R> {
    for attempt in 0..OPEN_ATTEMPTS {
        // SAFETY: opened without an owner window and, once open, closed whatever `f` returns.
        unsafe {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                let result = f();
                CloseClipboard();
                return result;
            }
        }
        if attempt + 1 < OPEN_ATTEMPTS {
            std::thread::sleep(OPEN_RETRY);
        }
    }
    None
}

pub(crate) fn text() -> Option<String> {
    with_clipboard(|| {
        // SAFETY: the clipboard is open; the valid handle is locked, read as UTF-16 up to a NUL
        // within `GlobalSize` (other programs may omit the NUL), then unlocked.
        unsafe {
            let handle = GetClipboardData(CF_UNICODETEXT);
            if handle.is_null() {
                return None;
            }
            let units = GlobalSize(handle) / 2;
            let data = GlobalLock(handle).cast::<u16>();
            if data.is_null() {
                return None;
            }
            let all = std::slice::from_raw_parts(data, units);
            let len = all.iter().position(|&c| c == 0).unwrap_or(units);
            let text = String::from_utf16_lossy(&all[..len]);
            GlobalUnlock(handle);
            Some(text)
        }
    })
}

pub(crate) fn set_text(text: &str) {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    with_clipboard(|| {
        // SAFETY: the clipboard is open; NUL-terminated UTF-16 is written to movable global memory,
        // which the system owns once handed over; it is freed here if that fails.
        unsafe {
            EmptyClipboard();
            let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
            if memory.is_null() {
                return None;
            }
            let data = GlobalLock(memory).cast::<u16>();
            if data.is_null() {
                GlobalFree(memory);
                return None;
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), data, wide.len());
            GlobalUnlock(memory);
            if SetClipboardData(CF_UNICODETEXT, memory).is_null() {
                GlobalFree(memory);
            }
            Some(())
        }
    });
}

/// The clipboard image: a registered `PNG` format if one is there, else a DIB as a BMP file.
///
/// `DisCometix` patch: screenshots and copied images are pasted into the composer.
pub(crate) fn image() -> Option<super::ClipboardImageData> {
    use super::ClipboardImageData;
    with_clipboard(|| {
        for name in ["PNG", "image/png"] {
            let Some(format) = register(name) else {
                continue;
            };
            if let Some(data) = format_data(format) {
                return Some(ClipboardImageData::Png(data));
            }
        }
        for format in [CF_DIBV5, CF_DIB] {
            if let Some(dib) = format_data(format)
                && let Some(bmp) = dib_as_bmp(&dib)
            {
                return Some(ClipboardImageData::Bmp(bmp));
            }
        }
        None
    })
}

/// The id of the clipboard format called `name`; `None` when it was never registered.
fn register(name: &str) -> Option<u32> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    // SAFETY: a valid NUL-terminated UTF-16 name; the call copies it and registers the format.
    let format = unsafe { RegisterClipboardFormatW(wide.as_ptr()) };
    (format != 0).then_some(format)
}

/// Copies the bytes of one clipboard format; `None` when the format is absent or empty.
fn format_data(format: u32) -> Option<Vec<u8>> {
    // SAFETY: the clipboard is open; the valid handle is locked, read within `GlobalSize`, and
    // unlocked again.
    unsafe {
        let handle = GetClipboardData(format);
        if handle.is_null() {
            return None;
        }
        let size = GlobalSize(handle);
        if size == 0 {
            return None;
        }
        let data = GlobalLock(handle).cast::<u8>();
        if data.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(data, size).to_vec();
        GlobalUnlock(handle);
        Some(bytes)
    }
}

/// `dib` with a BMP file header in front, so that an image decoder accepts the clipboard's DIB.
fn dib_as_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let header = u32::from_le_bytes(dib[0..4].try_into().ok()?);
    if !(12..=dib.len() as u32).contains(&header) {
        return None;
    }
    // A BITMAPCOREHEADER keeps the bit count right after the 16-bit width and height.
    let bits = match header {
        12 => u16::from_le_bytes(dib[10..12].try_into().ok()?),
        _ => u16::from_le_bytes(dib[14..16].try_into().ok()?),
    };
    let compression = match header {
        12 => 0,
        _ => u32::from_le_bytes(dib[16..20].try_into().ok()?),
    };
    // Bit-field masks follow a BITMAPINFOHEADER before the palette; the later headers carry them.
    let masks: u32 = match (header, compression) {
        (40, 3) => 12,
        (40, 6) => 16,
        _ => 0,
    };
    let palette: u32 = if bits <= 8 {
        let colors: u32 = match header {
            40 => {
                let used = u32::from_le_bytes(dib[32..36].try_into().ok()?);
                if used == 0 { 1 << bits } else { used }
            }
            _ => 1 << bits,
        };
        colors.checked_mul(if header == 12 { 3 } else { 4 })?
    } else {
        0
    };
    let offset = 14 + header + masks + palette;
    let mut bmp = Vec::with_capacity(14 + dib.len());
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&(14 + dib.len() as u32).to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&offset.to_le_bytes());
    bmp.extend_from_slice(dib);
    Some(bmp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dib_becomes_a_bmp_file() {
        let mut dib = vec![0_u8; 40 + 16];
        dib[0..4].copy_from_slice(&40_u32.to_le_bytes());
        dib[14..16].copy_from_slice(&32_u16.to_le_bytes());
        let bmp = dib_as_bmp(&dib).unwrap();
        assert_eq!(&bmp[..2], b"BM");
        assert_eq!(bmp.len(), 14 + dib.len());
        // 14-byte file header, then the 40-byte info header and the pixels.
        assert_eq!(u32::from_le_bytes(bmp[10..14].try_into().unwrap()), 54);
        assert_eq!(&bmp[14..], &dib[..]);
    }

    #[test]
    fn a_short_or_unknown_dib_is_refused() {
        assert!(dib_as_bmp(&[0; 12]).is_none());
        let mut dib = vec![0_u8; 40];
        dib[0..4].copy_from_slice(&7_u32.to_le_bytes());
        assert!(dib_as_bmp(&dib).is_none());
    }
}
