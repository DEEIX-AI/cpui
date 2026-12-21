//! Integrated title bar geometry, DWM rounded corners, and native Windows 10/11 caption glyph
//! rendering (`Segoe Fluent Icons` / `Segoe MDL2 Assets`) on Windows.
//!
//! Matches Windows 11 standard caption buttons (`46x32` DIPs on the top-right) while CPUI's
//! sizing frame (`frame.rs`) preserves the native border/shadow/corners and `caption.rs` routes
//! `HTMAXBUTTON` on the maximize button so Windows 11 Snap Layouts open on hover.

use std::collections::HashMap;
use std::ptr;
use std::sync::{Mutex, OnceLock};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC,
    CreateDIBSection, CreateFontW, DIB_RGB_COLORS, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawTextW, FW_NORMAL, GetTextFaceW, OUT_TT_PRECIS, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use winit::window::Window;

use super::hwnd;
use crate::Bitmap;
use crate::window::{
    NativeButtonSprites, NativeCaptionSprites, TitleBarButton, TitleBarInsets, TitleBarLayout,
};

const CAPTION_BUTTON_WIDTH: f32 = 46.0;
const CAPTION_HEIGHT: f32 = 32.0;
const DWMWCP_ROUND: u32 = 2;

// Exact Segoe Fluent Icons / Segoe MDL2 Assets code points used by Windows 10/11 DWM & MyGo.
const GLYPH_MINIMIZE: u16 = 0xE921;
const GLYPH_MAXIMIZE: u16 = 0xE922;
const GLYPH_RESTORE: u16 = 0xE923;
const GLYPH_CLOSE: u16 = 0xE8BB;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct CacheKey {
    dark: bool,
    scale_pct: u32,
    btn_h: u32,
}

static CACHE: OnceLock<Mutex<HashMap<CacheKey, Option<NativeCaptionSprites>>>> = OnceLock::new();

/// Requests native Windows 11 rounded corners on an integrated-title-bar window.
pub(crate) fn apply_rounded_corners(window: &Window) {
    let Some(hwnd) = hwnd(window) else {
        return;
    };
    let pref = DWMWCP_ROUND;
    // SAFETY: `hwnd` is a live window; `pref` is a 4-byte `DWM_WINDOW_CORNER_PREFERENCE`.
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const pref).cast(),
            std::mem::size_of::<u32>() as u32,
        );
    }
}

/// The Windows caption button layout for `window`, empty in full screen.
pub(crate) fn title_bar_layout(window: &Window, resizable: bool) -> TitleBarLayout {
    if window.fullscreen().is_some() {
        return TitleBarLayout::default();
    }
    let mut right = vec![TitleBarButton::Minimize];
    if resizable {
        right.push(TitleBarButton::Maximize);
    }
    right.push(TitleBarButton::Close);
    TitleBarLayout {
        left: Vec::new(),
        right,
        button_width: CAPTION_BUTTON_WIDTH,
        height: CAPTION_HEIGHT,
        margin_x: 0.0,
        windows_style: true,
    }
}

/// Insets reserved for the Windows caption buttons of an integrated title bar.
pub(crate) fn title_bar_insets(window: &Window, resizable: bool) -> TitleBarInsets {
    title_bar_layout(window, resizable).insets()
}

/// Renders and caches native Windows 10/11 caption button sprites using `Segoe Fluent Icons`
/// (with fallback to `Segoe MDL2 Assets`) via Win32 GDI.
pub(crate) fn caption_sprites(
    dark: bool,
    scale: f32,
    layout: &TitleBarLayout,
) -> Option<NativeCaptionSprites> {
    if layout.is_empty() {
        return None;
    }
    let scale = scale.clamp(0.5, 4.0);
    let btn_h = layout.height.round().max(CAPTION_HEIGHT) as u32;
    let key = CacheKey {
        dark,
        scale_pct: (scale * 100.0).round() as u32,
        btn_h,
    };
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.get(&key)
    {
        return cached.clone();
    }
    let rendered = render_win_sprites(dark, scale, btn_h as f32);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 16 {
            guard.clear();
        }
        guard.insert(key, rendered.clone());
    }
    rendered
}

fn render_win_sprites(dark: bool, scale: f32, btn_h: f32) -> Option<NativeCaptionSprites> {
    let w = (CAPTION_BUTTON_WIDTH * scale).round().max(1.0) as u32;
    let h = (btn_h * scale).round().max(1.0) as u32;
    let fg_normal = if dark { [255, 255, 255] } else { [0, 0, 0] };
    let hover_bg = if dark {
        [255, 255, 255, 16]
    } else {
        [0, 0, 0, 12]
    };
    let active_bg = if dark {
        [255, 255, 255, 11]
    } else {
        [0, 0, 0, 22]
    };
    let close_hover_bg = [0xC4, 0x2B, 0x1C, 255];
    let close_active_bg = [0xB2, 0x2A, 0x1B, 255];

    let build = |glyph: u16, is_close: bool| -> Option<NativeButtonSprites> {
        let alpha_mask = rasterize_segoe_glyph(glyph, w, h, scale)?;
        let normal = composite_button(w, h, [0, 0, 0, 0], fg_normal, &alpha_mask)?;
        let hover = if is_close {
            composite_button(w, h, close_hover_bg, [255, 255, 255], &alpha_mask)?
        } else {
            composite_button(w, h, hover_bg, fg_normal, &alpha_mask)?
        };
        let active = if is_close {
            composite_button(w, h, close_active_bg, [255, 255, 255], &alpha_mask)?
        } else {
            composite_button(w, h, active_bg, fg_normal, &alpha_mask)?
        };
        Some(NativeButtonSprites {
            normal,
            hover,
            active,
        })
    };

    Some(NativeCaptionSprites {
        minimize: build(GLYPH_MINIMIZE, false)?,
        maximize: build(GLYPH_MAXIMIZE, false)?,
        restore: build(GLYPH_RESTORE, false)?,
        close: build(GLYPH_CLOSE, true)?,
    })
}

fn composite_button(
    w: u32,
    h: u32,
    bg: [u8; 4],
    fg: [u8; 3],
    glyph_alpha: &[u8],
) -> Option<Bitmap> {
    let pixels = (w as usize) * (h as usize);
    let mut out = vec![0u8; pixels * 4];
    for (pixel, &alpha) in
        out.as_chunks_mut::<4>().0.iter_mut().zip(glyph_alpha.iter().take(pixels))
    {
        let ga = alpha as f32 / 255.0;
        let ba = bg[3] as f32 / 255.0;
        let out_a = ga + ba * (1.0 - ga);
        if out_a > 0.0 {
            let r = (fg[0] as f32 * ga + bg[0] as f32 * ba * (1.0 - ga)) / out_a;
            let g = (fg[1] as f32 * ga + bg[1] as f32 * ba * (1.0 - ga)) / out_a;
            let b = (fg[2] as f32 * ga + bg[2] as f32 * ba * (1.0 - ga)) / out_a;
            pixel[0] = r.round().clamp(0.0, 255.0) as u8;
            pixel[1] = g.round().clamp(0.0, 255.0) as u8;
            pixel[2] = b.round().clamp(0.0, 255.0) as u8;
            pixel[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    Bitmap::from_rgba(w, h, out)
}

fn rasterize_segoe_glyph(glyph: u16, w: u32, h: u32, scale: f32) -> Option<Vec<u8>> {
    // SAFETY: creates a temporary memory DC, 32-bit DIB section, and GDI font, draws white text on
    // black to extract the anti-aliased glyph alpha mask, and releases all GDI objects before return.
    unsafe {
        let hdc = CreateCompatibleDC(ptr::null_mut());
        if hdc.is_null() {
            return None;
        }
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w as i32;
        bi.bmiHeader.biHeight = -(h as i32);
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let mut bits: *mut std::ffi::c_void = ptr::null_mut();
        let hbm = CreateDIBSection(hdc, &bi, DIB_RGB_COLORS, &mut bits, ptr::null_mut(), 0);
        if hbm.is_null() || bits.is_null() {
            DeleteDC(hdc);
            return None;
        }
        let old_bm = SelectObject(hdc, hbm);
        let px_count = (w as usize) * (h as usize);
        std::ptr::write_bytes(bits as *mut u8, 0, px_count * 4);

        let font_height = -((10.0 * scale).round().max(8.0) as i32);
        let select_verified_font =
            |name: &str| -> Option<(*mut std::ffi::c_void, *mut std::ffi::c_void)> {
                let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
                let hfont = CreateFontW(
                    font_height,
                    0,
                    0,
                    0,
                    FW_NORMAL as i32,
                    0,
                    0,
                    0,
                    1,
                    OUT_TT_PRECIS as u32,
                    0,
                    ANTIALIASED_QUALITY as u32,
                    0,
                    wide.as_ptr(),
                );
                if hfont.is_null() {
                    return None;
                }
                let prev = SelectObject(hdc, hfont);
                // `CreateFontW` succeeds even when a font family is missing (e.g. `Segoe Fluent Icons`
                // on Windows 10) and silently maps to Arial/MS Sans Serif, which would render tofu
                // boxes for Private Use Area icon code points. Verify the actually mapped face name.
                let mut face = [0u16; 64];
                let len = GetTextFaceW(hdc, face.len() as i32, face.as_mut_ptr());
                let resolved = if len > 0 {
                    let n = (len as usize).min(face.len());
                    let end = face[..n].iter().position(|&c| c == 0).unwrap_or(n);
                    String::from_utf16_lossy(&face[..end])
                } else {
                    String::new()
                };
                if resolved.eq_ignore_ascii_case(name) {
                    Some((hfont, prev))
                } else {
                    SelectObject(hdc, prev);
                    DeleteObject(hfont);
                    None
                }
            };

        let Some((hfont, old_font)) = select_verified_font("Segoe Fluent Icons")
            .or_else(|| select_verified_font("Segoe MDL2 Assets"))
        else {
            SelectObject(hdc, old_bm);
            DeleteObject(hbm);
            DeleteDC(hdc);
            return None;
        };

        SetBkMode(hdc, TRANSPARENT as i32);
        SetTextColor(hdc, 0x00FF_FFFF);
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: w as i32,
            bottom: h as i32,
        };
        let buf = [glyph];
        DrawTextW(
            hdc,
            buf.as_ptr(),
            1,
            &mut rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );

        let raw = std::slice::from_raw_parts(bits as *const u8, px_count * 4);
        let mut mask = vec![0u8; px_count];
        let mut any = false;
        for (dst, bgra) in mask.iter_mut().zip(raw.as_chunks::<4>().0) {
            let v = bgra[0].max(bgra[1]).max(bgra[2]);
            *dst = v;
            if v > 0 {
                any = true;
            }
        }

        SelectObject(hdc, old_font);
        DeleteObject(hfont);
        SelectObject(hdc, old_bm);
        DeleteObject(hbm);
        DeleteDC(hdc);
        any.then_some(mask)
    }
}
