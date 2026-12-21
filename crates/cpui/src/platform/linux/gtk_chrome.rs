//! Real OS-rendered window control buttons on Linux via runtime `dlopen` of `libgtk-3.so.0` and
//! `libcairo.so.2`.
//!
//! Renders `window.csd.background > headerbar.titlebar > button.titlebutton.{minimize,maximize,close}`
//! using the desktop's active GTK3 theme CSS and icon theme (`window-minimize-symbolic`,
//! `window-maximize-symbolic`, `window-restore-symbolic`, `window-close-symbolic`) onto offscreen
//! Cairo ARGB32 surfaces, then caches the resulting RGBA [`Bitmap`]s per `(dark, scale, size)`.
//! All GTK calls are serialized on a single dedicated worker thread so GTK never races with winit.

#![allow(unsafe_code)] // Runtime FFI into libgtk-3.so.0 and libcairo.so.2 via dlopen/dlsym.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_double, c_int, c_uint, c_void};
use std::path::PathBuf;
use std::ptr;
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Mutex, OnceLock};

use crate::Bitmap;
use crate::window::{NativeButtonSprites, NativeCaptionSprites, TitleBarLayout};

const CAIRO_FORMAT_ARGB32: c_int = 0;
const GTK_STATE_FLAG_NORMAL: c_uint = 0;
const GTK_STATE_FLAG_ACTIVE: c_uint = 1 << 0;
const GTK_STATE_FLAG_PRELIGHT: c_uint = 1 << 1;
const GTK_ICON_LOOKUP_USE_BUILTIN: c_int = 1 << 4;
const GTK_ICON_LOOKUP_FORCE_SYMBOLIC: c_int = 1 << 7;

#[repr(C)]
#[derive(Clone, Copy)]
struct GdkRGBA {
    red: c_double,
    green: c_double,
    blue: c_double,
    alpha: c_double,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct CacheKey {
    dark: bool,
    scale_pct: u32,
    btn_w: u32,
    btn_h: u32,
}

struct RenderReq {
    key: CacheKey,
    scale: f32,
    reply: mpsc::SyncSender<Option<NativeCaptionSprites>>,
}

static WORKER: OnceLock<Option<SyncSender<RenderReq>>> = OnceLock::new();
static CACHE: OnceLock<Mutex<HashMap<CacheKey, Option<NativeCaptionSprites>>>> = OnceLock::new();

/// Returns cached OS-rendered GTK3 window control sprites for the current theme/scale/geometry,
/// or `None` if `libgtk-3.so.0` / `libcairo.so.2` or a display is unavailable.
pub(crate) fn caption_sprites(
    dark: bool,
    scale: f32,
    layout: &TitleBarLayout,
) -> Option<NativeCaptionSprites> {
    if layout.is_empty() {
        return None;
    }
    let scale = scale.clamp(0.5, 4.0);
    let btn_w = layout.button_width.round().max(24.0) as u32;
    let btn_h = (layout.height - 12.0).round().max(26.0) as u32;
    let key = CacheKey {
        dark,
        scale_pct: (scale * 100.0).round() as u32,
        btn_w,
        btn_h,
    };

    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.get(&key)
    {
        return cached.clone();
    }

    let tx = WORKER.get_or_init(spawn_gtk_worker).as_ref()?;
    let (reply_tx, reply_rx) = mpsc::sync_channel(1);
    if tx
        .send(RenderReq {
            key,
            scale,
            reply: reply_tx,
        })
        .is_err()
    {
        return None;
    }
    let sprites = reply_rx.recv().ok().flatten();
    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 16 {
            guard.clear();
        }
        guard.insert(key, sprites.clone());
    }
    sprites
}

fn spawn_gtk_worker() -> Option<SyncSender<RenderReq>> {
    // Only spin up GTK when a graphical session exists.
    let has_display = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty())
        || std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    if !has_display {
        return None;
    }
    let (tx, rx) = mpsc::sync_channel::<RenderReq>(8);
    let (ready_tx, ready_rx) = mpsc::sync_channel::<bool>(1);
    let spawned = std::thread::Builder::new().name("cpui-gtk-chrome".into()).spawn(move || {
        let Some(api) = GtkApi::load() else {
            let _ = ready_tx.send(false);
            return;
        };
        let _ = ready_tx.send(true);
        while let Ok(req) = rx.recv() {
            let rendered = api.render_all(req.key, req.scale);
            let _ = req.reply.send(rendered);
        }
    });
    if spawned.is_err() {
        return None;
    }
    match ready_rx.recv() {
        Ok(true) => Some(tx),
        _ => None,
    }
}

struct GtkApi {
    _gtk_lib: *mut c_void,
    _cairo_lib: *mut c_void,
    base_theme: Option<String>,
    gtk_settings_get_default: unsafe extern "C" fn() -> *mut c_void,
    g_object_set_bool: unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *const c_void),
    g_object_set_str:
        unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, *const c_void),
    g_object_unref: unsafe extern "C" fn(*mut c_void),
    gtk_icon_theme_get_default: unsafe extern "C" fn() -> *mut c_void,
    gtk_icon_theme_lookup_icon_for_scale:
        unsafe extern "C" fn(*mut c_void, *const c_char, c_int, c_int, c_int) -> *mut c_void,
    gtk_icon_info_load_symbolic: unsafe extern "C" fn(
        *mut c_void,
        *const GdkRGBA,
        *const GdkRGBA,
        *const GdkRGBA,
        *const GdkRGBA,
        *mut c_int,
        *mut *mut c_void,
    ) -> *mut c_void,
    gtk_icon_info_load_symbolic_for_context:
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_int, *mut *mut c_void) -> *mut c_void,
    gdk_pixbuf_get_width: unsafe extern "C" fn(*mut c_void) -> c_int,
    gdk_pixbuf_get_height: unsafe extern "C" fn(*mut c_void) -> c_int,
    gtk_window_get_type: unsafe extern "C" fn() -> usize,
    gtk_header_bar_get_type: unsafe extern "C" fn() -> usize,
    gtk_button_get_type: unsafe extern "C" fn() -> usize,
    gtk_widget_path_new: unsafe extern "C" fn() -> *mut c_void,
    gtk_widget_path_unref: unsafe extern "C" fn(*mut c_void),
    gtk_widget_path_append_type: unsafe extern "C" fn(*mut c_void, usize) -> c_int,
    gtk_widget_path_iter_set_object_name: unsafe extern "C" fn(*mut c_void, c_int, *const c_char),
    gtk_widget_path_iter_add_class: unsafe extern "C" fn(*mut c_void, c_int, *const c_char),
    gtk_style_context_new: unsafe extern "C" fn() -> *mut c_void,
    gtk_style_context_set_path: unsafe extern "C" fn(*mut c_void, *mut c_void),
    gtk_style_context_set_parent: unsafe extern "C" fn(*mut c_void, *mut c_void),
    gtk_style_context_set_state: unsafe extern "C" fn(*mut c_void, c_uint),
    gtk_style_context_get_color: unsafe extern "C" fn(*mut c_void, c_uint, *mut GdkRGBA),
    gtk_render_background:
        unsafe extern "C" fn(*mut c_void, *mut c_void, c_double, c_double, c_double, c_double),
    gtk_render_frame:
        unsafe extern "C" fn(*mut c_void, *mut c_void, c_double, c_double, c_double, c_double),
    gtk_render_icon:
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, c_double, c_double),
    cairo_image_surface_create: unsafe extern "C" fn(c_int, c_int, c_int) -> *mut c_void,
    cairo_surface_flush: unsafe extern "C" fn(*mut c_void),
    cairo_image_surface_get_data: unsafe extern "C" fn(*mut c_void) -> *const u8,
    cairo_image_surface_get_stride: unsafe extern "C" fn(*mut c_void) -> c_int,
    cairo_surface_destroy: unsafe extern "C" fn(*mut c_void),
    cairo_create: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    cairo_save: unsafe extern "C" fn(*mut c_void),
    cairo_restore: unsafe extern "C" fn(*mut c_void),
    cairo_scale: unsafe extern "C" fn(*mut c_void, c_double, c_double),
    cairo_translate: unsafe extern "C" fn(*mut c_void, c_double, c_double),
    cairo_set_source_rgba:
        unsafe extern "C" fn(*mut c_void, c_double, c_double, c_double, c_double),
    cairo_new_sub_path: unsafe extern "C" fn(*mut c_void),
    cairo_arc: unsafe extern "C" fn(*mut c_void, c_double, c_double, c_double, c_double, c_double),
    cairo_close_path: unsafe extern "C" fn(*mut c_void),
    cairo_fill: unsafe extern "C" fn(*mut c_void),
    cairo_destroy: unsafe extern "C" fn(*mut c_void),
}

unsafe fn dlopen_lib(name: &CStr) -> *mut c_void {
    // SAFETY: `name` is a valid NUL-terminated library name.
    unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) }
}

unsafe fn sym<T: Copy>(lib: *mut c_void, name: &CStr) -> Option<T> {
    // SAFETY: `lib` is a live dlopen handle and `name` is NUL-terminated; caller guarantees `T`
    // matches the C function signature.
    let ptr = unsafe { libc::dlsym(lib, name.as_ptr()) };
    if ptr.is_null() {
        return None;
    }
    // SAFETY: function pointers have the same layout as `*mut c_void` on POSIX targets.
    Some(unsafe { std::mem::transmute_copy(&ptr) })
}

impl GtkApi {
    fn load() -> Option<Self> {
        // SAFETY: dynamically loads system GTK3 and Cairo libraries if installed on the host.
        unsafe {
            let gtk_lib = dlopen_lib(c"libgtk-3.so.0");
            if gtk_lib.is_null() {
                return None;
            }
            let cairo_lib = dlopen_lib(c"libcairo.so.2");
            if cairo_lib.is_null() {
                return None;
            }
            let gtk_init_check: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char) -> c_int =
                sym(gtk_lib, c"gtk_init_check")?;
            if gtk_init_check(ptr::null_mut(), ptr::null_mut()) == 0 {
                return None;
            }
            let gtk_settings_get_default: unsafe extern "C" fn() -> *mut c_void =
                sym(gtk_lib, c"gtk_settings_get_default")?;
            let g_object_get_str: unsafe extern "C" fn(
                *mut c_void,
                *const c_char,
                *mut *mut c_char,
                *const c_void,
            ) = sym(gtk_lib, c"g_object_get")?;
            let g_free: unsafe extern "C" fn(*mut c_void) = sym(gtk_lib, c"g_free")?;

            let mut base_theme = None;
            let settings = gtk_settings_get_default();
            if !settings.is_null() {
                let mut raw: *mut c_char = ptr::null_mut();
                g_object_get_str(settings, c"gtk-theme-name".as_ptr(), &mut raw, ptr::null());
                if !raw.is_null() {
                    if let Ok(s) = CStr::from_ptr(raw).to_str()
                        && !s.is_empty()
                    {
                        base_theme = Some(s.to_string());
                    }
                    g_free(raw.cast());
                }
            }

            Some(Self {
                _gtk_lib: gtk_lib,
                _cairo_lib: cairo_lib,
                base_theme,
                gtk_settings_get_default,
                g_object_set_bool: sym(gtk_lib, c"g_object_set")?,
                g_object_set_str: sym(gtk_lib, c"g_object_set")?,
                g_object_unref: sym(gtk_lib, c"g_object_unref")?,
                gtk_icon_theme_get_default: sym(gtk_lib, c"gtk_icon_theme_get_default")?,
                gtk_icon_theme_lookup_icon_for_scale: sym(
                    gtk_lib,
                    c"gtk_icon_theme_lookup_icon_for_scale",
                )?,
                gtk_icon_info_load_symbolic: sym(gtk_lib, c"gtk_icon_info_load_symbolic")?,
                gtk_icon_info_load_symbolic_for_context: sym(
                    gtk_lib,
                    c"gtk_icon_info_load_symbolic_for_context",
                )?,
                gdk_pixbuf_get_width: sym(gtk_lib, c"gdk_pixbuf_get_width")?,
                gdk_pixbuf_get_height: sym(gtk_lib, c"gdk_pixbuf_get_height")?,
                gtk_window_get_type: sym(gtk_lib, c"gtk_window_get_type")?,
                gtk_header_bar_get_type: sym(gtk_lib, c"gtk_header_bar_get_type")?,
                gtk_button_get_type: sym(gtk_lib, c"gtk_button_get_type")?,
                gtk_widget_path_new: sym(gtk_lib, c"gtk_widget_path_new")?,
                gtk_widget_path_unref: sym(gtk_lib, c"gtk_widget_path_unref")?,
                gtk_widget_path_append_type: sym(gtk_lib, c"gtk_widget_path_append_type")?,
                gtk_widget_path_iter_set_object_name: sym(
                    gtk_lib,
                    c"gtk_widget_path_iter_set_object_name",
                )?,
                gtk_widget_path_iter_add_class: sym(gtk_lib, c"gtk_widget_path_iter_add_class")?,
                gtk_style_context_new: sym(gtk_lib, c"gtk_style_context_new")?,
                gtk_style_context_set_path: sym(gtk_lib, c"gtk_style_context_set_path")?,
                gtk_style_context_set_parent: sym(gtk_lib, c"gtk_style_context_set_parent")?,
                gtk_style_context_set_state: sym(gtk_lib, c"gtk_style_context_set_state")?,
                gtk_style_context_get_color: sym(gtk_lib, c"gtk_style_context_get_color")?,
                gtk_render_background: sym(gtk_lib, c"gtk_render_background")?,
                gtk_render_frame: sym(gtk_lib, c"gtk_render_frame")?,
                gtk_render_icon: sym(gtk_lib, c"gtk_render_icon")?,
                cairo_image_surface_create: sym(cairo_lib, c"cairo_image_surface_create")?,
                cairo_surface_flush: sym(cairo_lib, c"cairo_surface_flush")?,
                cairo_image_surface_get_data: sym(cairo_lib, c"cairo_image_surface_get_data")?,
                cairo_image_surface_get_stride: sym(cairo_lib, c"cairo_image_surface_get_stride")?,
                cairo_surface_destroy: sym(cairo_lib, c"cairo_surface_destroy")?,
                cairo_create: sym(cairo_lib, c"cairo_create")?,
                cairo_save: sym(cairo_lib, c"cairo_save")?,
                cairo_restore: sym(cairo_lib, c"cairo_restore")?,
                cairo_scale: sym(cairo_lib, c"cairo_scale")?,
                cairo_translate: sym(cairo_lib, c"cairo_translate")?,
                cairo_set_source_rgba: sym(cairo_lib, c"cairo_set_source_rgba")?,
                cairo_new_sub_path: sym(cairo_lib, c"cairo_new_sub_path")?,
                cairo_arc: sym(cairo_lib, c"cairo_arc")?,
                cairo_close_path: sym(cairo_lib, c"cairo_close_path")?,
                cairo_fill: sym(cairo_lib, c"cairo_fill")?,
                cairo_destroy: sym(cairo_lib, c"cairo_destroy")?,
            })
        }
    }

    fn render_all(&self, key: CacheKey, scale: f32) -> Option<NativeCaptionSprites> {
        // SAFETY: runs exclusively on the dedicated GTK worker thread after `gtk_init_check`.
        unsafe {
            let settings = (self.gtk_settings_get_default)();
            if !settings.is_null() {
                if let Some(base) = &self.base_theme {
                    let target = sibling_gtk_theme(base, key.dark).unwrap_or_else(|| base.clone());
                    if let Ok(c_theme) = CString::new(target) {
                        (self.g_object_set_str)(
                            settings,
                            c"gtk-theme-name".as_ptr(),
                            c_theme.as_ptr(),
                            ptr::null(),
                        );
                    }
                }
                (self.g_object_set_bool)(
                    settings,
                    c"gtk-application-prefer-dark-theme".as_ptr(),
                    c_int::from(key.dark),
                    ptr::null(),
                );
            }
        }
        let minimize =
            self.render_button_states(key, scale, c"window-minimize-symbolic", c"minimize")?;
        let maximize =
            self.render_button_states(key, scale, c"window-maximize-symbolic", c"maximize")?;
        let restore = self
            .render_button_states(key, scale, c"window-restore-symbolic", c"maximize")
            .unwrap_or_else(|| maximize.clone());
        let close = self.render_button_states(key, scale, c"window-close-symbolic", c"close")?;
        Some(NativeCaptionSprites {
            minimize,
            maximize,
            restore,
            close,
        })
    }

    fn render_button_states(
        &self,
        key: CacheKey,
        scale: f32,
        icon_name: &CStr,
        css_class: &CStr,
    ) -> Option<NativeButtonSprites> {
        let normal = self.render_one(key, scale, icon_name, css_class, GTK_STATE_FLAG_NORMAL)?;
        let hover = self.render_one(key, scale, icon_name, css_class, GTK_STATE_FLAG_PRELIGHT)?;
        let active = self.render_one(
            key,
            scale,
            icon_name,
            css_class,
            GTK_STATE_FLAG_ACTIVE | GTK_STATE_FLAG_PRELIGHT,
        )?;
        Some(NativeButtonSprites {
            normal,
            hover,
            active,
        })
    }

    fn render_one(
        &self,
        key: CacheKey,
        scale: f32,
        icon_name: &CStr,
        css_class: &CStr,
        state: c_uint,
    ) -> Option<Bitmap> {
        // SAFETY: all GTK/Cairo handles are created and destroyed within this call on the GTK thread.
        unsafe {
            let icon_theme = (self.gtk_icon_theme_get_default)();
            if icon_theme.is_null() {
                return None;
            }

            // Build parent headerbar style context (`window.background.csd > headerbar.titlebar`).
            let bar_path = (self.gtk_widget_path_new)();
            let i0 = (self.gtk_widget_path_append_type)(bar_path, (self.gtk_window_get_type)());
            (self.gtk_widget_path_iter_add_class)(bar_path, i0, c"background".as_ptr());
            (self.gtk_widget_path_iter_add_class)(bar_path, i0, c"csd".as_ptr());
            let i1 = (self.gtk_widget_path_append_type)(bar_path, (self.gtk_header_bar_get_type)());
            (self.gtk_widget_path_iter_set_object_name)(bar_path, i1, c"headerbar".as_ptr());
            (self.gtk_widget_path_iter_add_class)(bar_path, i1, c"titlebar".as_ptr());

            let bar_ctx = (self.gtk_style_context_new)();
            (self.gtk_style_context_set_path)(bar_ctx, bar_path);

            // Build child button style context (`... > button.titlebutton.<class>`).
            let btn_path = (self.gtk_widget_path_new)();
            let b0 = (self.gtk_widget_path_append_type)(btn_path, (self.gtk_window_get_type)());
            (self.gtk_widget_path_iter_add_class)(btn_path, b0, c"background".as_ptr());
            (self.gtk_widget_path_iter_add_class)(btn_path, b0, c"csd".as_ptr());
            let b1 = (self.gtk_widget_path_append_type)(btn_path, (self.gtk_header_bar_get_type)());
            (self.gtk_widget_path_iter_set_object_name)(btn_path, b1, c"headerbar".as_ptr());
            (self.gtk_widget_path_iter_add_class)(btn_path, b1, c"titlebar".as_ptr());
            let b2 = (self.gtk_widget_path_append_type)(btn_path, (self.gtk_button_get_type)());
            (self.gtk_widget_path_iter_set_object_name)(btn_path, b2, c"button".as_ptr());
            (self.gtk_widget_path_iter_add_class)(btn_path, b2, c"titlebutton".as_ptr());
            (self.gtk_widget_path_iter_add_class)(btn_path, b2, css_class.as_ptr());

            let btn_ctx = (self.gtk_style_context_new)();
            (self.gtk_style_context_set_path)(btn_ctx, btn_path);
            (self.gtk_style_context_set_parent)(btn_ctx, bar_ctx);
            (self.gtk_style_context_set_state)(btn_ctx, state);

            // Inspect the theme's NORMAL-state foreground to detect whether the host GTK theme
            // honored our requested light/dark polarity (some minimal/custom themes ship only a
            // light or only a dark stylesheet with no sibling theme).
            let mut normal_fg = GdkRGBA {
                red: 0.0,
                green: 0.0,
                blue: 0.0,
                alpha: 1.0,
            };
            (self.gtk_style_context_get_color)(btn_ctx, GTK_STATE_FLAG_NORMAL, &mut normal_fg);
            let normal_lum =
                0.2126 * normal_fg.red + 0.7152 * normal_fg.green + 0.0722 * normal_fg.blue;
            let theme_mismatched =
                (key.dark && normal_lum < 0.45) || (!key.dark && normal_lum > 0.55);

            // Check the state's foreground color so light-only / dark-only themes (and hover
            // rules with inverted text color) always keep legible contrast over the title bar.
            let mut fg = normal_fg;
            (self.gtk_style_context_get_color)(btn_ctx, state, &mut fg);
            let lum = 0.2126 * fg.red + 0.7152 * fg.green + 0.0722 * fg.blue;
            let is_close_hot = css_class == c"close" && state != GTK_STATE_FLAG_NORMAL;
            let override_fg = if is_close_hot {
                (lum < 0.6).then_some(GdkRGBA {
                    red: 1.0,
                    green: 1.0,
                    blue: 1.0,
                    alpha: 1.0,
                })
            } else if key.dark && lum < 0.45 {
                Some(GdkRGBA {
                    red: 0.92,
                    green: 0.93,
                    blue: 0.96,
                    alpha: 1.0,
                })
            } else if !key.dark && lum > 0.55 {
                Some(GdkRGBA {
                    red: 0.08,
                    green: 0.08,
                    blue: 0.10,
                    alpha: 1.0,
                })
            } else {
                None
            };

            // Request exact physical pixels (16 logical px * scale) so fractional HiDPI (e.g.
            // 1.25x, 1.5x) rasterizes symbolic SVGs at crisp native scale without 2x oversizing.
            let icon_px = (16.0 * scale).round().clamp(12.0, 64.0) as c_int;
            let icon_info = (self.gtk_icon_theme_lookup_icon_for_scale)(
                icon_theme,
                icon_name.as_ptr(),
                icon_px,
                1,
                GTK_ICON_LOOKUP_USE_BUILTIN | GTK_ICON_LOOKUP_FORCE_SYMBOLIC,
            );
            let pixbuf = if !icon_info.is_null() {
                let mut err: *mut c_void = ptr::null_mut();
                let pb = if let Some(ref color) = override_fg {
                    (self.gtk_icon_info_load_symbolic)(
                        icon_info,
                        color,
                        ptr::null(),
                        ptr::null(),
                        ptr::null(),
                        ptr::null_mut(),
                        &mut err,
                    )
                } else {
                    (self.gtk_icon_info_load_symbolic_for_context)(
                        icon_info,
                        btn_ctx,
                        ptr::null_mut(),
                        &mut err,
                    )
                };
                (self.g_object_unref)(icon_info);
                pb
            } else {
                ptr::null_mut()
            };

            let px_w = ((key.btn_w as f32) * scale).round().max(1.0) as c_int;
            let px_h = ((key.btn_h as f32) * scale).round().max(1.0) as c_int;
            let surf = (self.cairo_image_surface_create)(CAIRO_FORMAT_ARGB32, px_w, px_h);
            let cr = (self.cairo_create)(surf);

            // In an integrated title bar the app owns the bar surface background, so NORMAL-state
            // caption buttons stay transparent (themes like UKUI hardcode opaque #ffffff / #393A3E
            // fills on `headerbar button.titlebutton`). Hover and pressed states render the real
            // OS GTK theme pill & border when theme polarity matches; if the host desktop only has
            // an opposite-polarity theme, paint a clean translucent pill so hover never flashes an
            // opaque light box on dark mode (or vice versa).
            if state != GTK_STATE_FLAG_NORMAL {
                (self.cairo_save)(cr);
                (self.cairo_scale)(cr, f64::from(scale), f64::from(scale));
                let w_f = f64::from(key.btn_w);
                let h_f = f64::from(key.btn_h);
                let pad = 2.0;
                let draw_w = (w_f - pad * 2.0).max(16.0);
                let draw_h = (h_f - pad * 2.0).max(16.0);
                if theme_mismatched && !is_close_hot {
                    let is_active = (state & GTK_STATE_FLAG_ACTIVE) != 0;
                    let (r, g, b, a) = match (key.dark, is_active) {
                        (true, true) => (1.0, 1.0, 1.0, 0.16),
                        (true, false) => (1.0, 1.0, 1.0, 0.10),
                        (false, true) => (0.0, 0.0, 0.0, 0.14),
                        (false, false) => (0.0, 0.0, 0.0, 0.08),
                    };
                    self.fill_rounded_rect(cr, pad, pad, draw_w, draw_h, 6.0, r, g, b, a);
                } else {
                    (self.gtk_render_background)(btn_ctx, cr, pad, pad, draw_w, draw_h);
                    (self.gtk_render_frame)(btn_ctx, cr, pad, pad, draw_w, draw_h);
                }
                (self.cairo_restore)(cr);
            }

            // Paint the system icon pixbuf centered at exact device pixels (scaling down if a
            // non-SVG bitmap icon theme returned a larger fixed size).
            let mut has_icon = false;
            if !pixbuf.is_null() {
                let pb_w = (self.gdk_pixbuf_get_width)(pixbuf);
                let pb_h = (self.gdk_pixbuf_get_height)(pixbuf);
                if pb_w > 0 && pb_h > 0 {
                    let target = f64::from(icon_px);
                    let max_dim = f64::from(pb_w.max(pb_h));
                    let icon_scale = if (max_dim - target).abs() > 1.0 {
                        target / max_dim
                    } else {
                        1.0
                    };
                    let drawn_w = f64::from(pb_w) * icon_scale;
                    let drawn_h = f64::from(pb_h) * icon_scale;
                    let ix = ((f64::from(px_w) - drawn_w) / 2.0).round();
                    let iy = ((f64::from(px_h) - drawn_h) / 2.0).round();
                    (self.cairo_save)(cr);
                    (self.cairo_translate)(cr, ix, iy);
                    if (icon_scale - 1.0).abs() > f64::EPSILON {
                        (self.cairo_scale)(cr, icon_scale, icon_scale);
                    }
                    (self.gtk_render_icon)(btn_ctx, cr, pixbuf, 0.0, 0.0);
                    (self.cairo_restore)(cr);
                    has_icon = true;
                }
                (self.g_object_unref)(pixbuf);
            }

            (self.cairo_surface_flush)(surf);
            let data = (self.cairo_image_surface_get_data)(surf);
            let stride = (self.cairo_image_surface_get_stride)(surf) as usize;
            let bitmap = if has_icon && !data.is_null() && stride >= (px_w as usize) * 4 {
                let mut rgba = vec![0u8; (px_w as usize) * (px_h as usize) * 4];
                for y in 0..(px_h as usize) {
                    let row = std::slice::from_raw_parts(data.add(y * stride), (px_w as usize) * 4);
                    for x in 0..(px_w as usize) {
                        let s = x * 4;
                        let d = (y * (px_w as usize) + x) * 4;
                        // Cairo ARGB32 on little-endian is premultiplied [B, G, R, A].
                        #[cfg(target_endian = "little")]
                        let (b, g, r, a) = (row[s], row[s + 1], row[s + 2], row[s + 3]);
                        #[cfg(target_endian = "big")]
                        let (a, r, g, b) = (row[s], row[s + 1], row[s + 2], row[s + 3]);
                        if a == 0 {
                            continue;
                        } else if a == 255 {
                            rgba[d] = r;
                            rgba[d + 1] = g;
                            rgba[d + 2] = b;
                            rgba[d + 3] = 255;
                        } else {
                            let af = u16::from(a);
                            rgba[d] = ((u16::from(r) * 255 + af / 2) / af).min(255) as u8;
                            rgba[d + 1] = ((u16::from(g) * 255 + af / 2) / af).min(255) as u8;
                            rgba[d + 2] = ((u16::from(b) * 255 + af / 2) / af).min(255) as u8;
                            rgba[d + 3] = a;
                        }
                    }
                }
                Bitmap::from_rgba(px_w as u32, px_h as u32, rgba)
            } else {
                None
            };

            (self.cairo_destroy)(cr);
            (self.cairo_surface_destroy)(surf);
            (self.g_object_unref)(btn_ctx);
            (self.g_object_unref)(bar_ctx);
            (self.gtk_widget_path_unref)(btn_path);
            (self.gtk_widget_path_unref)(bar_path);
            bitmap
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn fill_rounded_rect(
        &self,
        cr: *mut c_void,
        x: c_double,
        y: c_double,
        w: c_double,
        h: c_double,
        radius: c_double,
        r: c_double,
        g: c_double,
        b: c_double,
        a: c_double,
    ) {
        let rad = radius.min(w / 2.0).min(h / 2.0);
        let pi = std::f64::consts::PI;
        // SAFETY: `cr` is a live Cairo context created in `render_one`.
        unsafe {
            (self.cairo_new_sub_path)(cr);
            (self.cairo_arc)(cr, x + w - rad, y + rad, rad, -pi / 2.0, 0.0);
            (self.cairo_arc)(cr, x + w - rad, y + h - rad, rad, 0.0, pi / 2.0);
            (self.cairo_arc)(cr, x + rad, y + h - rad, rad, pi / 2.0, pi);
            (self.cairo_arc)(cr, x + rad, y + rad, rad, pi, 1.5 * pi);
            (self.cairo_close_path)(cr);
            (self.cairo_set_source_rgba)(cr, r, g, b, a);
            (self.cairo_fill)(cr);
        }
    }
}

/// Finds a sibling light/dark GTK3 theme when a desktop splits polarity into separate theme names
/// (for example Kylin/UKUI's `ukui-white` and `ukui-black`, or `Breeze` and `Breeze-Dark`).
fn sibling_gtk_theme(base: &str, dark: bool) -> Option<String> {
    let candidates = sibling_theme_candidates(base, dark);
    if candidates.is_empty() {
        return None;
    }
    let mut dirs = Vec::with_capacity(5);
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(data_home).join("themes"));
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        let h = PathBuf::from(home);
        dirs.push(h.join(".local/share/themes"));
        dirs.push(h.join(".themes"));
    }
    dirs.push(PathBuf::from("/usr/local/share/themes"));
    dirs.push(PathBuf::from("/usr/share/themes"));

    candidates
        .into_iter()
        .find(|name| dirs.iter().any(|d| d.join(name).join("gtk-3.0/gtk.css").is_file()))
}

fn sibling_theme_candidates(base: &str, dark: bool) -> Vec<String> {
    let mut out = Vec::new();
    if dark {
        if let Some(stem) = base.strip_suffix("-white") {
            out.push(format!("{stem}-black"));
            out.push(format!("{stem}-dark"));
        } else if let Some(stem) = base.strip_suffix("-White") {
            out.push(format!("{stem}-Black"));
            out.push(format!("{stem}-Dark"));
        } else if let Some(stem) = base.strip_suffix("-light") {
            out.push(format!("{stem}-dark"));
            out.push(format!("{stem}-Dark"));
        } else if let Some(stem) = base.strip_suffix("-Light") {
            out.push(format!("{stem}-Dark"));
            out.push(format!("{stem}-dark"));
        } else if !base.ends_with("-dark")
            && !base.ends_with("-Dark")
            && !base.ends_with("-black")
            && !base.ends_with("-Black")
        {
            out.push(format!("{base}-dark"));
            out.push(format!("{base}-Dark"));
        }
    } else if let Some(stem) = base.strip_suffix("-black") {
        out.push(format!("{stem}-white"));
        out.push(format!("{stem}-light"));
    } else if let Some(stem) = base.strip_suffix("-Black") {
        out.push(format!("{stem}-White"));
        out.push(format!("{stem}-Light"));
    } else if let Some(stem) = base.strip_suffix("-dark") {
        out.push(format!("{stem}-light"));
        out.push(format!("{stem}-Light"));
        out.push(stem.to_string());
    } else if let Some(stem) = base.strip_suffix("-Dark") {
        out.push(format!("{stem}-Light"));
        out.push(format!("{stem}-light"));
        out.push(stem.to_string());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::sibling_theme_candidates;

    #[test]
    fn maps_ukui_and_standard_light_dark_theme_pairs() {
        assert_eq!(
            sibling_theme_candidates("ukui-white", true),
            vec!["ukui-black", "ukui-dark"]
        );
        assert_eq!(
            sibling_theme_candidates("ukui-black", false),
            vec!["ukui-white", "ukui-light"]
        );
        assert_eq!(
            sibling_theme_candidates("Breeze", true),
            vec!["Breeze-dark", "Breeze-Dark"]
        );
        assert_eq!(
            sibling_theme_candidates("Breeze-Dark", false),
            vec!["Breeze-Light", "Breeze-light", "Breeze"]
        );
    }
}
