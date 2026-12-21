//! Integrated title bar geometry and desktop button layout on Linux.
//!
//! Reads the active desktop's `Gtk/DecorationLayout` (via XSETTINGS on X11 or GTK `settings.ini`
//! as a fallback), falling back to standard right-aligned `minimize,maximize,close` (UKUI/Kylin,
//! KDE, XFCE, GNOME).

use std::path::PathBuf;

use winit::window::Window;

use super::xsettings;
use crate::window::{TitleBarInsets, TitleBarLayout, parse_gtk_decoration_layout};

const DEFAULT_LAYOUT: &str = ":minimize,maximize,close";
const BUTTON_WIDTH: f32 = 34.0;
const BAR_HEIGHT: f32 = 48.0;
const MARGIN_X: f32 = 6.0;

fn read_gtk_ini_layout() -> Option<String> {
    let config_dir = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    for rel in ["gtk-3.0/settings.ini", "gtk-4.0/settings.ini"] {
        let Ok(raw) = std::fs::read_to_string(config_dir.join(rel)) else {
            continue;
        };
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('#') || trimmed.starts_with('[') {
                continue;
            }
            if let Some((k, v)) = trimmed.split_once('=')
                && k.trim().eq_ignore_ascii_case("gtk-decoration-layout")
            {
                let val = v.trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

fn desktop_layout_string() -> String {
    xsettings::decoration_layout()
        .filter(|s| !s.trim().is_empty())
        .or_else(read_gtk_ini_layout)
        .unwrap_or_else(|| DEFAULT_LAYOUT.to_string())
}

/// The platform-defined caption button layout for `window`, empty in full screen.
pub(crate) fn title_bar_layout(window: &Window, resizable: bool) -> TitleBarLayout {
    if window.fullscreen().is_some() {
        return TitleBarLayout::default();
    }
    let raw = desktop_layout_string();
    let (left, right) = parse_gtk_decoration_layout(&raw, resizable);
    if left.is_empty() && right.is_empty() {
        let (dl, dr) = parse_gtk_decoration_layout(DEFAULT_LAYOUT, resizable);
        return TitleBarLayout {
            left: dl,
            right: dr,
            button_width: BUTTON_WIDTH,
            height: BAR_HEIGHT,
            margin_x: MARGIN_X,
            windows_style: false,
        };
    }
    TitleBarLayout {
        left,
        right,
        button_width: BUTTON_WIDTH,
        height: BAR_HEIGHT,
        margin_x: MARGIN_X,
        windows_style: false,
    }
}

/// Insets reserved for the window control buttons of an integrated title bar on Linux.
pub(crate) fn title_bar_insets(window: &Window, resizable: bool) -> TitleBarInsets {
    title_bar_layout(window, resizable).insets()
}
