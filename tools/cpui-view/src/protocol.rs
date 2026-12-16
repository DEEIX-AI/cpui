//! The wire types shared by the dev host and a hosted app module.
//!
//! Everything here is plain data serialized with bincode, so it crosses the module boundary
//! without relying on Rust's ABI. Pixels are not here: they travel through the frame pointer ABI.

use std::path::PathBuf;

use cpui::{
    Appearance, Attention, Bitmap, Color, CursorIcon, DragEnd, DragOut, FileDialog, FileDialogKind,
    FrameOutput, Input, Key, KeyCode, Mods, Monitor, Options, Rect, Shortcut, TextScale, Theme,
    Window,
};
use serde::{Deserialize, Serialize};

/// The largest encoded message accepted from the module boundary.
pub const MAX_MESSAGE_BYTES: usize = 256 * 1024 * 1024;

#[cfg(unix)]
fn path_bytes(path: &std::path::Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(unix)]
fn path_from_bytes(bytes: Vec<u8>) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

#[cfg(windows)]
fn path_bytes(path: &std::path::Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().flat_map(u16::to_le_bytes).collect()
}

#[cfg(windows)]
fn path_from_bytes(bytes: Vec<u8>) -> Option<PathBuf> {
    let (chunks, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    use std::os::windows::ffi::OsStringExt;
    let units: Vec<u16> = chunks.iter().map(|chunk| u16::from_le_bytes(*chunk)).collect();
    Some(PathBuf::from(std::ffi::OsString::from_wide(&units)))
}

#[cfg(not(any(unix, windows)))]
fn path_bytes(path: &std::path::Path) -> Vec<u8> {
    path.to_string_lossy().into_owned().into_bytes()
}

#[cfg(not(any(unix, windows)))]
fn path_from_bytes(bytes: Vec<u8>) -> Option<PathBuf> {
    Some(PathBuf::from(String::from_utf8_lossy(&bytes).into_owned()))
}

mod serde_paths {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S>(paths: &[PathBuf], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let wire: Vec<Vec<u8>> = paths.iter().map(|path| path_bytes(path)).collect();
        wire.serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<PathBuf>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = Vec::<Vec<u8>>::deserialize(deserializer)?;
        wire.into_iter()
            .map(|bytes| path_from_bytes(bytes).ok_or_else(|| serde::de::Error::custom("bad path")))
            .collect()
    }
}

mod serde_dialog {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S>(
        value: &Option<(u64, Vec<PathBuf>)>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match value {
            None => serializer.serialize_none(),
            Some((id, paths)) => {
                let wire: Vec<Vec<u8>> = paths.iter().map(|path| path_bytes(path)).collect();
                serializer.serialize_some(&(*id, wire))
            }
        }
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<(u64, Vec<PathBuf>)>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let wire = Option::<(u64, Vec<Vec<u8>>)>::deserialize(deserializer)?;
        let Some((id, paths)) = wire else {
            return Ok(None);
        };
        let paths = paths
            .into_iter()
            .map(|bytes| path_from_bytes(bytes).ok_or_else(|| serde::de::Error::custom("bad path")))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some((id, paths)))
    }
}

/// Encodes a value for the module boundary.
pub fn encode<T: Serialize>(value: &T) -> Vec<u8> {
    match bincode::serde::encode_to_vec(value, bincode::config::standard()) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("cpui-view: could not encode message: {error}");
            Vec::new()
        }
    }
}

/// Decodes a value from the module boundary.
///
/// # Errors
///
/// Returns an error for malformed, truncated or excessively large messages.
pub fn decode<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    if bytes.len() > MAX_MESSAGE_BYTES {
        return Err("message is too large".to_owned());
    }
    match bincode::serde::decode_from_slice(
        bytes,
        bincode::config::standard().with_limit::<MAX_MESSAGE_BYTES>(),
    ) {
        Ok((value, consumed)) if consumed == bytes.len() => Ok(value),
        Ok(_) => Err("trailing bytes in message".to_owned()),
        Err(error) => Err(error.to_string()),
    }
}

fn color_out(color: Color) -> [f32; 4] {
    [color.r, color.g, color.b, color.a]
}

fn color_in(value: [f32; 4]) -> Color {
    Color {
        r: value[0],
        g: value[1],
        b: value[2],
        a: value[3],
    }
}

/// The theme tokens a host needs to draw its window chrome and fallback background.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeStyle {
    /// Whether the theme is dark.
    pub dark: bool,
    /// Window background.
    pub background: [f32; 4],
    /// Body text.
    pub foreground: [f32; 4],
    /// Raised surfaces.
    pub surface: [f32; 4],
    /// Subtle fill.
    pub muted: [f32; 4],
    /// Secondary text.
    pub muted_foreground: [f32; 4],
    /// Divider and border color.
    pub border: [f32; 4],
    /// Primary accent.
    pub accent: [f32; 4],
    /// Text on accent.
    pub accent_foreground: [f32; 4],
    /// Body font size.
    pub font_size: f32,
    /// Button/input radius.
    pub radius: f32,
    /// Base spacing.
    pub spacing: f32,
}

impl ThemeStyle {
    /// Takes the summary of `theme`.
    pub fn from_theme(theme: &Theme) -> ThemeStyle {
        ThemeStyle {
            dark: theme.is_dark(),
            background: color_out(theme.background),
            foreground: color_out(theme.foreground),
            surface: color_out(theme.surface),
            muted: color_out(theme.muted),
            muted_foreground: color_out(theme.muted_foreground),
            border: color_out(theme.border),
            accent: color_out(theme.accent),
            accent_foreground: color_out(theme.accent_foreground),
            font_size: theme.font_size,
            radius: theme.radius,
            spacing: theme.spacing,
        }
    }

    /// Rebuilds a host theme from this summary.
    pub fn to_theme(&self) -> Theme {
        let mut theme = if self.dark {
            Theme::dark()
        } else {
            Theme::light()
        };
        theme.background = color_in(self.background);
        theme.foreground = color_in(self.foreground);
        theme.surface = color_in(self.surface);
        theme.muted = color_in(self.muted);
        theme.muted_foreground = color_in(self.muted_foreground);
        theme.border = color_in(self.border);
        theme.accent = color_in(self.accent);
        theme.accent_foreground = color_in(self.accent_foreground);
        theme.font_size = self.font_size;
        theme.radius = self.radius;
        theme.spacing = self.spacing;
        theme
    }
}

/// A window icon's pixels.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IconData {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Non-premultiplied RGBA pixels.
    pub rgba: Vec<u8>,
}

macro_rules! define_locale_state {
    ($($field:ident),* $(,)?) => {
        /// The built-in text of the framework, carried for a host that draws its own dialogs.
        #[allow(missing_docs)]
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        pub struct LocaleState {
            $(pub $field: String,)*
            /// Month names, January first.
            pub months: [String; 12],
            /// Short weekday names, Monday first.
            pub weekdays: [String; 7],
            /// Weeks start on Sunday.
            pub week_starts_on_sunday: bool,
            /// Twelve-hour clock.
            pub twelve_hour_clock: bool,
            /// Morning/afternoon comes first.
            pub day_period_first: bool,
        }

        impl LocaleState {
            /// Copies a locale.
            pub fn from_locale(locale: &cpui::Locale) -> LocaleState {
                LocaleState {
                    $($field: locale.$field.to_owned(),)*
                    months: std::array::from_fn(|i| locale.months[i].to_owned()),
                    weekdays: std::array::from_fn(|i| locale.weekdays[i].to_owned()),
                    week_starts_on_sunday: locale.week_starts_on_sunday,
                    twelve_hour_clock: locale.twelve_hour_clock,
                    day_period_first: locale.day_period_first,
                }
            }

            /// Rebuilds a locale, caching the leaked strings per distinct locale.
            pub fn to_locale(&self) -> cpui::Locale {
                use std::sync::{Mutex, OnceLock};
                static CACHE: OnceLock<Mutex<Vec<(LocaleState, cpui::Locale)>>> = OnceLock::new();
                let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
                let mut cache = cache.lock().unwrap_or_else(|error| error.into_inner());
                if let Some((_, locale)) = cache.iter().find(|(state, _)| state == self) {
                    return *locale;
                }
                fn leak(text: &str) -> &'static str {
                    Box::leak(text.to_owned().into_boxed_str())
                }
                let mut locale = cpui::Locale::en();
                $(locale.$field = leak(&self.$field);)*
                locale.months = std::array::from_fn(|i| leak(&self.months[i]));
                locale.weekdays = std::array::from_fn(|i| leak(&self.weekdays[i]));
                locale.week_starts_on_sunday = self.week_starts_on_sunday;
                locale.twelve_hour_clock = self.twelve_hour_clock;
                locale.day_period_first = self.day_period_first;
                cache.push((self.clone(), locale));
                locale
            }
        }
    };
}

define_locale_state!(
    ok,
    cancel,
    cut,
    copy,
    paste,
    select_all,
    decrease,
    increase,
    clear,
    close,
    show_password,
    hide_password,
    search,
    no_results,
    create,
    month_heading,
    previous_month,
    next_month,
    am,
    pm,
    hour,
    minute,
    day_period,
    pagination,
    previous_page,
    next_page,
    page,
    current_page,
    breadcrumb,
    steps,
    step_done,
    step_failed,
    pick_date,
    pick_date_range,
    minimum,
    maximum,
    saturation_brightness,
    hue,
    opacity,
    open_file,
    open_folder,
    save_file,
);

/// The host-side window options of one window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowStyle {
    /// Window title.
    pub title: String,
    /// Content size in logical pixels.
    pub size: (f32, f32),
    /// Position in logical pixels.
    pub position: Option<(f32, f32)>,
    /// Center on open.
    pub centered: bool,
    /// Minimum content size.
    pub min_size: Option<(f32, f32)>,
    /// Maximum content size.
    pub max_size: Option<(f32, f32)>,
    /// Resizable.
    pub resizable: bool,
    /// Start full screen.
    pub fullscreen: bool,
    /// Open maximized.
    pub maximized: bool,
    /// Always on top.
    pub always_on_top: bool,
    /// System decorations.
    pub decorations: bool,
    /// Transparent window.
    pub transparent: bool,
    /// Pointer passes through.
    pub click_through: bool,
    /// Take focus on open.
    pub focused: bool,
    /// Show on open.
    pub visible: bool,
    /// Skip taskbar.
    pub skip_taskbar: bool,
    /// Parent window key.
    pub parent: Option<u64>,
    /// Integrated title bar.
    pub integrated_title_bar: bool,
    /// Window icon.
    pub icon: Option<IconData>,
    /// Desktop app id.
    pub app_id: Option<String>,
    /// Appearance: 0 system, 1 light, 2 dark.
    pub appearance: u8,
    /// Text scale: `None` system, `Some` fixed.
    pub text_scale: Option<f32>,
    /// Built-in framework text.
    pub locale: LocaleState,
    /// Interface zoom factor.
    pub zoom: f32,
    /// Theme summary.
    pub theme: ThemeStyle,
}

/// Encodes an appearance code.
pub fn appearance_to_u8(appearance: Appearance) -> u8 {
    match appearance {
        Appearance::System => 0,
        Appearance::Light => 1,
        Appearance::Dark => 2,
    }
}

/// Decodes an appearance code.
pub fn appearance_from_u8(code: u8) -> Appearance {
    match code {
        1 => Appearance::Light,
        2 => Appearance::Dark,
        _ => Appearance::System,
    }
}

impl WindowStyle {
    /// Takes the host-relevant fields of `options`.
    pub fn from_options(options: &Options) -> WindowStyle {
        let theme = match options.appearance {
            Appearance::Dark => options.themes.1,
            _ => options.themes.0,
        };
        WindowStyle {
            title: options.title.clone(),
            size: options.size,
            position: options.position,
            centered: options.centered,
            min_size: options.min_size,
            max_size: options.max_size,
            resizable: options.resizable,
            fullscreen: options.fullscreen,
            maximized: options.maximized,
            always_on_top: options.always_on_top,
            decorations: options.decorations,
            transparent: options.transparent,
            click_through: options.click_through,
            focused: options.focused,
            visible: options.visible,
            skip_taskbar: options.skip_taskbar,
            parent: options.parent.map(Window::to_bits),
            integrated_title_bar: options.integrated_title_bar,
            icon: options.icon.as_ref().map(|icon| {
                let (width, height) = icon.size();
                IconData {
                    width,
                    height,
                    rgba: icon.rgba().to_vec(),
                }
            }),
            app_id: options.app_id.clone(),
            appearance: appearance_to_u8(options.appearance),
            text_scale: match options.text_scale {
                TextScale::Fixed(scale) => Some(scale),
                _ => None,
            },
            locale: LocaleState::from_locale(&options.locale),
            zoom: options.zoom,
            theme: ThemeStyle::from_theme(&theme),
        }
    }

    /// Makes host `Options` for this style. Fonts and keymap stay in the guest.
    pub fn to_options(&self) -> Options {
        let theme = self.theme.to_theme();
        let mut options = Options::new(self.title.clone());
        options.size = self.size;
        options.position = self.position;
        options.centered = self.centered;
        options.min_size = self.min_size;
        options.max_size = self.max_size;
        options.resizable = self.resizable;
        options.fullscreen = self.fullscreen;
        options.maximized = self.maximized;
        options.always_on_top = self.always_on_top;
        options.decorations = self.decorations;
        options.transparent = self.transparent;
        options.click_through = self.click_through;
        options.focused = self.focused;
        options.visible = self.visible;
        options.skip_taskbar = self.skip_taskbar;
        options.parent = self.parent.map(Window::from_bits);
        options.integrated_title_bar = self.integrated_title_bar;
        options.icon = self
            .icon
            .as_ref()
            .and_then(|icon| Bitmap::from_rgba(icon.width, icon.height, icon.rgba.clone()));
        options.app_id = self.app_id.clone();
        options.appearance = appearance_from_u8(self.appearance);
        options.text_scale = self.text_scale.map_or(TextScale::System, TextScale::Fixed);
        options.locale = self.locale.to_locale();
        options.zoom = self.zoom;
        options.themes = (theme, theme);
        options
    }
}

/// A pinch gesture on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PinchState {
    /// Zoom factor.
    pub factor: f32,
    /// Center in logical pixels.
    pub center: (f32, f32),
}

/// A shortcut key on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyWire {
    /// A character.
    Char(u32),
    /// A named key code.
    Named(u16),
}

/// A shortcut with modifiers on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutState {
    /// Modifier bits: command, control, alt, shift.
    pub mods: u8,
    /// Key.
    pub key: KeyWire,
}

fn mods_from_mods(mods: Mods) -> u8 {
    u8::from(mods.cmd)
        | (u8::from(mods.ctrl) << 1)
        | (u8::from(mods.alt) << 2)
        | (u8::from(mods.shift) << 3)
}

fn mods_from_bits(bits: u8) -> Mods {
    Mods {
        cmd: bits & 1 != 0,
        ctrl: bits & 2 != 0,
        alt: bits & 4 != 0,
        shift: bits & 8 != 0,
    }
}

fn shortcut_out(shortcut: Shortcut) -> ShortcutState {
    ShortcutState {
        mods: mods_from_mods(shortcut.mods),
        key: match shortcut.key {
            KeyCode::Char(c) => KeyWire::Char(c as u32),
            KeyCode::Named(key) => KeyWire::Named(key_to_u16(key).unwrap_or(0)),
        },
    }
}

fn shortcut_in(shortcut: ShortcutState) -> Option<Shortcut> {
    let key = match shortcut.key {
        KeyWire::Char(code) => KeyCode::Char(char::from_u32(code)?),
        KeyWire::Named(code) => KeyCode::Named(key_from_u16(code)?),
    };
    Some(Shortcut {
        mods: mods_from_bits(shortcut.mods),
        key,
    })
}

/// The input of one frame, copied out of [`Input`] so it can cross the module boundary.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InputState {
    /// Pointer position.
    pub pointer: Option<(f32, f32)>,
    /// Primary pressed.
    pub pressed: bool,
    /// Primary released.
    pub released: bool,
    /// Primary held.
    pub down: bool,
    /// Secondary pressed.
    pub secondary: bool,
    /// Middle pressed.
    pub middle_pressed: bool,
    /// Middle released.
    pub middle_released: bool,
    /// Middle held.
    pub middle_down: bool,
    /// Back pressed.
    pub back: bool,
    /// Forward pressed.
    pub forward: bool,
    /// Press cancelled.
    pub cancel: bool,
    /// Vertical scroll.
    pub scroll: f32,
    /// Horizontal scroll.
    pub scroll_x: f32,
    /// Wheel notches.
    pub scroll_notches: bool,
    /// Trackpad gesture began.
    pub scroll_began: bool,
    /// Finger scrolling.
    pub touch_scroll: bool,
    /// Touch input.
    pub touch: bool,
    /// Pinch gesture.
    pub pinch: Option<PinchState>,
    /// Named keys.
    pub keys: Vec<u16>,
    /// Keys added with `Input::push_key`, each with its byte offset in `text`.
    pub key_text: Vec<(u16, usize)>,
    /// Shift held.
    pub shift: bool,
    /// Command/Control held.
    pub command: bool,
    /// The wheel came with Control held by the platform itself.
    pub wheel_control: bool,
    /// Shortcuts.
    pub shortcuts: Vec<ShortcutState>,
    /// Typed text.
    pub text: String,
    /// Composing text.
    pub preedit: String,
    /// Composing cursor.
    pub preedit_cursor: Option<(usize, usize)>,
    /// Dropped files.
    #[serde(with = "serde_paths")]
    pub dropped: Vec<PathBuf>,
    /// Files hovering.
    pub file_hover: bool,
    /// Dropped text.
    pub dropped_text: Option<String>,
    /// Text hovering.
    pub text_hover: bool,
    /// Drag-out completion: 0 none, 1 dropped, 2 cancelled.
    pub drag_ended: u8,
    /// File dialog result with the guest dialog id.
    #[serde(with = "serde_dialog")]
    pub file_dialog: Option<(u64, Vec<PathBuf>)>,
    /// File dialog unavailable with the guest dialog id.
    pub file_dialog_unavailable: Option<u64>,
    /// How long before capture the scroll began, in milliseconds.
    pub scroll_at_ago_ms: Option<f32>,
    /// How long before capture the frame time was fixed, in milliseconds.
    pub time_ago_ms: Option<f32>,
}

fn drag_end_to_u8(end: Option<DragEnd>) -> u8 {
    match end {
        Some(DragEnd::Dropped) => 1,
        Some(DragEnd::Cancelled) => 2,
        _ => 0,
    }
}

fn drag_end_from_u8(code: u8) -> Option<DragEnd> {
    match code {
        1 => Some(DragEnd::Dropped),
        2 => Some(DragEnd::Cancelled),
        _ => None,
    }
}

impl InputState {
    /// Copies one frame of input.
    pub fn from_input(input: &Input) -> InputState {
        let (scroll_at, time) = input.timing();
        InputState {
            pointer: input.pointer,
            pressed: input.pressed,
            released: input.released,
            down: input.down,
            secondary: input.secondary,
            middle_pressed: input.middle_pressed,
            middle_released: input.middle_released,
            middle_down: input.middle_down,
            back: input.back,
            forward: input.forward,
            cancel: input.cancel,
            scroll: input.scroll,
            scroll_x: input.scroll_x,
            scroll_notches: input.scroll_notches,
            scroll_began: input.scroll_began,
            touch_scroll: input.touch_scroll,
            touch: input.touch,
            pinch: input.pinch.map(|pinch| PinchState {
                factor: pinch.factor,
                center: pinch.center,
            }),
            keys: input.keys.iter().filter_map(|&key| key_to_u16(key)).collect(),
            key_text: input
                .key_text_offsets()
                .iter()
                .filter_map(|&(key, at)| key_to_u16(key).map(|code| (code, at)))
                .collect(),
            shift: input.shift,
            command: input.command,
            wheel_control: input.wheel_control(),
            shortcuts: input.shortcuts.iter().copied().map(shortcut_out).collect(),
            text: input.text.clone(),
            preedit: input.preedit.clone(),
            preedit_cursor: input.preedit_cursor,
            dropped: input.dropped.clone(),
            file_hover: input.file_hover,
            dropped_text: input.dropped_text.clone(),
            text_hover: input.text_hover,
            drag_ended: drag_end_to_u8(input.drag_ended),
            file_dialog: input
                .file_dialog
                .as_ref()
                .map(|(id, paths)| (id.to_bits(), paths.clone())),
            file_dialog_unavailable: input.file_dialog_unavailable.map(cpui::Id::to_bits),
            scroll_at_ago_ms: scroll_at.map(|d| d.as_secs_f32() * 1000.0),
            time_ago_ms: time.map(|d| d.as_secs_f32() * 1000.0),
        }
    }

    /// Replaces `input` with this frame's values.
    pub fn apply(&self, input: &mut Input) {
        input.begin_frame();
        input.pointer = self.pointer;
        input.pressed = self.pressed;
        input.released = self.released;
        input.down = self.down;
        input.secondary = self.secondary;
        input.middle_pressed = self.middle_pressed;
        input.middle_released = self.middle_released;
        input.middle_down = self.middle_down;
        input.back = self.back;
        input.forward = self.forward;
        input.cancel = self.cancel;
        input.scroll = self.scroll;
        input.scroll_x = self.scroll_x;
        input.scroll_notches = self.scroll_notches;
        input.scroll_began = self.scroll_began;
        input.touch_scroll = self.touch_scroll;
        input.touch = self.touch;
        input.pinch = self.pinch.map(|pinch| cpui::Pinch {
            factor: pinch.factor,
            center: pinch.center,
        });
        input.keys = self.keys.iter().filter_map(|&code| key_from_u16(code)).collect();
        input.set_key_text_offsets(
            self.key_text
                .iter()
                .filter_map(|&(code, at)| key_from_u16(code).map(|key| (key, at)))
                .collect(),
        );
        input.shift = self.shift;
        input.command = self.command;
        input.set_wheel_control(self.wheel_control);
        input.shortcuts = self.shortcuts.iter().filter_map(|&s| shortcut_in(s)).collect();
        input.text = self.text.clone();
        input.preedit = self.preedit.clone();
        input.preedit_cursor = self.preedit_cursor;
        input.dropped = self.dropped.clone();
        input.file_hover = self.file_hover;
        input.dropped_text = self.dropped_text.clone();
        input.text_hover = self.text_hover;
        input.drag_ended = drag_end_from_u8(self.drag_ended);
        input.file_dialog = self
            .file_dialog
            .as_ref()
            .map(|(id, paths)| (cpui::Id::from_bits(*id), paths.clone()));
        input.file_dialog_unavailable = self.file_dialog_unavailable.map(cpui::Id::from_bits);
        let duration = |ms: Option<f32>| {
            ms.filter(|ms| ms.is_finite())
                .and_then(|ms| std::time::Duration::try_from_secs_f32((ms / 1000.0).max(0.0)).ok())
        };
        input.set_timing(duration(self.scroll_at_ago_ms), duration(self.time_ago_ms));
    }

    /// Whether the frame carries anything besides pointer motion.
    pub fn has_event(&self) -> bool {
        self.pressed
            || self.released
            || self.secondary
            || self.middle_pressed
            || self.middle_released
            || self.back
            || self.forward
            || self.cancel
            || self.scroll != 0.0
            || self.scroll_x != 0.0
            || self.scroll_began
            || self.pinch.is_some()
            || !self.keys.is_empty()
            || !self.shortcuts.is_empty()
            || !self.text.is_empty()
            || !self.preedit.is_empty()
            || !self.dropped.is_empty()
            || self.file_hover
            || self.dropped_text.is_some()
            || self.text_hover
            || self.drag_ended != 0
            || self.file_dialog.is_some()
            || self.file_dialog_unavailable.is_some()
    }
}

/// A rendered drag picture on the wire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DragImageState {
    /// Width in physical pixels.
    pub width: u32,
    /// Height in physical pixels.
    pub height: u32,
    /// Scale of the window the picture was drawn for.
    pub scale: f32,
    /// Non-premultiplied RGBA pixels, row by row from the top.
    pub rgba: Vec<u8>,
}

impl DragImageState {
    /// Copies a rendered drag picture.
    pub fn from_image(image: &cpui::DragImage) -> DragImageState {
        DragImageState {
            width: image.width(),
            height: image.height(),
            scale: image.scale(),
            rgba: image.rgba(),
        }
    }

    /// Rebuilds the picture, or `None` when its dimensions and pixel count do not agree.
    pub fn to_image(&self) -> Option<cpui::DragImage> {
        cpui::DragImage::from_rgba(self.width, self.height, self.scale, self.rgba.clone())
    }
}

/// A drag payload on the wire.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DragOutState {
    /// Text carried.
    pub text: Option<String>,
    /// File paths carried.
    pub files: Vec<String>,
    /// Picture rendered by the guest to show beside the pointer.
    pub image: Option<DragImageState>,
}

impl DragOutState {
    /// Copies a drag payload.
    pub fn from_drag_out(drag: &DragOut) -> DragOutState {
        DragOutState {
            text: drag.as_text().map(str::to_owned),
            files: drag.as_files().iter().map(|path| path.to_string_lossy().into_owned()).collect(),
            image: None,
        }
    }

    /// Rebuilds a drag payload.
    pub fn to_drag_out(&self) -> DragOut {
        if !self.files.is_empty() {
            DragOut::files(self.files.iter().map(PathBuf::from))
        } else {
            DragOut::text(self.text.clone().unwrap_or_default())
        }
    }
}

/// A file dialog request on the wire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FileDialogState {
    /// Kind: 0 open file, 1 open files, 2 open folder, 3 save file.
    pub kind: u8,
    /// Dialog title.
    pub title: Option<String>,
    /// Starting directory.
    pub directory: Option<String>,
    /// Suggested file name.
    pub file_name: Option<String>,
    /// Filters as name and extensions.
    pub filters: Vec<(String, Vec<String>)>,
}

impl FileDialogState {
    /// Copies a file dialog description.
    pub fn from_dialog(dialog: &FileDialog) -> FileDialogState {
        FileDialogState {
            kind: match dialog.kind {
                FileDialogKind::OpenFile => 0,
                FileDialogKind::OpenFiles => 1,
                FileDialogKind::OpenFolder => 2,
                FileDialogKind::SaveFile => 3,
                _ => 0,
            },
            title: dialog.title.clone(),
            directory: dialog.directory.as_ref().map(|path| path.to_string_lossy().into_owned()),
            file_name: dialog.file_name.clone(),
            filters: dialog
                .filters
                .iter()
                .map(|filter| (filter.name.clone(), filter.extensions.clone()))
                .collect(),
        }
    }

    /// Rebuilds a file dialog description.
    pub fn to_dialog(&self) -> FileDialog {
        let mut dialog = match self.kind {
            1 => FileDialog::open_files(),
            2 => FileDialog::open_folder(),
            3 => FileDialog::save_file(),
            _ => FileDialog::open_file(),
        };
        if let Some(title) = &self.title {
            dialog = dialog.title(title.clone());
        }
        if let Some(directory) = &self.directory {
            dialog = dialog.directory(PathBuf::from(directory));
        }
        if let Some(file_name) = &self.file_name {
            dialog = dialog.file_name(file_name.clone());
        }
        for (name, extensions) in &self.filters {
            let extensions: Vec<&str> = extensions.iter().map(String::as_str).collect();
            dialog = dialog.filter(name.clone(), &extensions);
        }
        dialog
    }
}

/// A window request from the hosted app.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WindowCommand {
    /// New title.
    pub title: Option<String>,
    /// Fullscreen state.
    pub fullscreen: Option<bool>,
    /// Always-on-top state.
    pub always_on_top: Option<bool>,
    /// Click-through state.
    pub click_through: Option<bool>,
    /// Window position in logical pixels.
    pub position: Option<(f32, f32)>,
    /// Window content size in logical pixels.
    pub size: Option<(f32, f32)>,
    /// Minimize.
    pub minimize: bool,
    /// Maximized state.
    pub maximized: Option<bool>,
    /// Focus.
    pub focus: bool,
    /// Attention request: outer `None` none, `Some(None)` stop, `Some(Some(0|1))`.
    pub attention: Option<Option<u8>>,
    /// Badge change.
    pub badge: Option<Option<String>>,
    /// Window menu at logical position.
    pub window_menu: Option<(f32, f32)>,
    /// Start window drag.
    pub drag_window: bool,
    /// Start a drag out.
    pub drag_out: Option<DragOutState>,
    /// Do the title-bar double click action.
    pub title_bar_double_click: bool,
    /// Quit the app.
    pub quit: bool,
    /// Show a file dialog with the guest id.
    pub file_dialog: Option<(u64, FileDialogState)>,
    /// Open windows with their styles.
    pub open_windows: Vec<(u64, WindowStyle)>,
    /// Close this window.
    pub close_window: bool,
    /// Close this window if agreed.
    pub request_close: bool,
    /// Hide this window.
    pub hide_window: bool,
    /// Clipboard text to write.
    pub clipboard_text: Option<String>,
    /// Clipboard image PNG bytes to write.
    pub clipboard_image: Option<Vec<u8>>,
    /// Cursor icon code.
    pub cursor: u8,
    /// IME enabled.
    pub ime: bool,
    /// IME target id, used by the host to reset the input method when focus switches inputs.
    pub ime_target: Option<u64>,
    /// IME candidate area in logical pixels.
    pub ime_area: Option<(f32, f32, f32, f32)>,
    /// Repaint requested.
    pub repaint: bool,
    /// Timed redraw in milliseconds from now.
    pub wake_ms: Option<f32>,
    /// Damaged area.
    pub damaged: f32,
}

/// Attention request code.
pub fn attention_to_u8(attention: Attention) -> u8 {
    match attention {
        Attention::Critical => 1,
        _ => 0,
    }
}

/// Attention request from a code.
pub fn attention_from_u8(code: u8) -> Attention {
    match code {
        1 => Attention::Critical,
        _ => Attention::Informational,
    }
}

impl WindowCommand {
    /// Copies what a guest frame output asks for.
    pub fn from_output(
        output: &FrameOutput,
        open_windows: Vec<(u64, WindowStyle)>,
        drag_image: Option<DragImageState>,
        ime_target: Option<u64>,
    ) -> WindowCommand {
        WindowCommand {
            title: output.title.clone(),
            fullscreen: output.fullscreen,
            always_on_top: output.always_on_top,
            click_through: output.click_through,
            position: output.window_position,
            size: output.window_size,
            minimize: output.minimize_window,
            maximized: output.window_maximized,
            focus: output.focus_window,
            attention: output.attention.map(|inner| inner.map(attention_to_u8)),
            badge: output.badge.clone(),
            window_menu: output.window_menu,
            drag_window: output.drag_window,
            drag_out: output.drag_out.as_ref().map(|drag| {
                let mut state = DragOutState::from_drag_out(drag);
                state.image = drag_image;
                state
            }),
            title_bar_double_click: output.title_bar_double_click,
            quit: output.quit,
            file_dialog: output
                .file_dialog
                .as_ref()
                .map(|(id, dialog)| (id.to_bits(), FileDialogState::from_dialog(dialog))),
            open_windows,
            close_window: output.close_window,
            request_close: output.request_close,
            hide_window: output.hide_window,
            clipboard_text: output.clipboard.clone(),
            clipboard_image: output.clipboard_image.as_ref().map(|image| image.png().to_vec()),
            cursor: cursor_to_u8(output.cursor),
            ime: output.ime,
            ime_target,
            ime_area: output.ime_area.map(|area| (area.x, area.y, area.w, area.h)),
            repaint: output.repaint,
            wake_ms: output.wake_in().map(|d| d.as_secs_f32() * 1000.0),
            damaged: output.damaged,
        }
    }
}

/// Host system state of one window, sent with every tick and on open.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HostState {
    /// Content width in unzoomed logical pixels (the guest applies its own interface zoom).
    pub width: f32,
    /// Content height in unzoomed logical pixels.
    pub height: f32,
    /// Display scale: physical pixels per unzoomed logical pixel (without interface zoom).
    pub scale: f32,
    /// System dark mode.
    pub dark: bool,
    /// Window focused.
    pub focused: bool,
    /// Window maximized.
    pub maximized: bool,
    /// Window position.
    pub position: Option<(f32, f32)>,
    /// Title bar insets (left, right, height).
    pub title_bar_insets: (f32, f32, f32),
    /// System text size factor.
    pub system_text_scale: f32,
    /// Monitors visible to the host.
    pub monitors: Vec<MonitorState>,
    /// Open windows in host order.
    pub windows: Vec<u64>,
}

/// Opens a guest window in response to the host creating it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowOpened {
    /// Window key bits.
    pub window: u64,
    /// Initial host state.
    pub state: HostState,
}

/// One window in a host update.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    /// Window key bits.
    pub window: u64,
    /// Visible.
    pub visible: bool,
    /// Minimized.
    pub minimized: bool,
}

/// Host -> guest update input.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateInput {
    /// Open windows in host order.
    pub windows: Vec<WindowState>,
    /// Reopened by the dock.
    pub reopened: bool,
}

/// Guest -> host update result.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UpdateOutput {
    /// Windows to open.
    pub open: Vec<(u64, WindowStyle)>,
    /// Windows to close.
    pub close: Vec<u64>,
    /// Windows to close if agreed.
    pub request_close: Vec<u64>,
    /// Windows to focus, each with the token that lets a compositor allow it.
    pub focus: Vec<(u64, Option<String>)>,
    /// Windows to minimize.
    pub minimize: Vec<u64>,
    /// Windows to show (true) or hide (false).
    pub show: Vec<(u64, bool)>,
    /// Quit.
    pub quit: bool,
}

/// Host -> guest window tick input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickInput {
    /// Window key bits.
    pub window: u64,
    /// Host state.
    pub state: HostState,
    /// Input of this frame.
    pub input: InputState,
}

/// Guest -> host window tick result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TickOutput {
    /// Window key bits.
    pub window: u64,
    /// Window requests and status.
    pub command: WindowCommand,
    /// Whether the frame changed this tick and should be copied by the host.
    pub has_frame: bool,
    /// Physical frame width.
    pub width: u32,
    /// Physical frame height.
    pub height: u32,
    /// Scale of the frame.
    pub scale: f32,
    /// Current theme summary of the guest.
    pub theme: ThemeStyle,
    /// Current appearance code of the guest window.
    pub appearance: u8,
    /// Current interface zoom of the guest window, so the host input coordinates stay aligned.
    pub zoom: f32,
}

/// A monitor description for host system state.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MonitorState {
    /// Bounds (x, y, w, h).
    pub bounds: (f32, f32, f32, f32),
    /// Work area (x, y, w, h).
    pub work_area: (f32, f32, f32, f32),
    /// Scale factor.
    pub scale: f32,
    /// Primary monitor.
    pub primary: bool,
}

impl MonitorState {
    /// Copies a monitor.
    pub fn from_monitor(monitor: Monitor) -> MonitorState {
        MonitorState {
            bounds: (
                monitor.bounds.x,
                monitor.bounds.y,
                monitor.bounds.w,
                monitor.bounds.h,
            ),
            work_area: (
                monitor.work_area.x,
                monitor.work_area.y,
                monitor.work_area.w,
                monitor.work_area.h,
            ),
            scale: monitor.scale,
            primary: monitor.primary,
        }
    }

    /// Rebuilds a monitor.
    pub fn to_monitor(&self) -> Monitor {
        let bounds = self.bounds;
        let work = self.work_area;
        Monitor::new(
            Rect::new(bounds.0, bounds.1, bounds.2, bounds.3),
            Rect::new(work.0, work.1, work.2, work.3),
            self.scale,
            self.primary,
        )
    }
}

fn key_to_u16(key: Key) -> Option<u16> {
    Some(match key {
        Key::Backspace => 1,
        Key::Delete => 2,
        Key::Insert => 3,
        Key::Left => 4,
        Key::Right => 5,
        Key::Up => 6,
        Key::Down => 7,
        Key::WordLeft => 8,
        Key::WordRight => 9,
        Key::SelectAll => 10,
        Key::Copy => 11,
        Key::Cut => 12,
        Key::Undo => 13,
        Key::Redo => 14,
        Key::Home => 15,
        Key::End => 16,
        Key::Enter => 17,
        Key::Tab => 18,
        Key::Space => 19,
        Key::Escape => 20,
        Key::PageUp => 21,
        Key::PageDown => 22,
        Key::F1 => 23,
        Key::F2 => 24,
        Key::F3 => 25,
        Key::F4 => 26,
        Key::F5 => 27,
        Key::F6 => 28,
        Key::F7 => 29,
        Key::F8 => 30,
        Key::F9 => 31,
        Key::F10 => 32,
        Key::F11 => 33,
        Key::F12 => 34,
        _ => return None,
    })
}

fn key_from_u16(code: u16) -> Option<Key> {
    Some(match code {
        1 => Key::Backspace,
        2 => Key::Delete,
        3 => Key::Insert,
        4 => Key::Left,
        5 => Key::Right,
        6 => Key::Up,
        7 => Key::Down,
        8 => Key::WordLeft,
        9 => Key::WordRight,
        10 => Key::SelectAll,
        11 => Key::Copy,
        12 => Key::Cut,
        13 => Key::Undo,
        14 => Key::Redo,
        15 => Key::Home,
        16 => Key::End,
        17 => Key::Enter,
        18 => Key::Tab,
        19 => Key::Space,
        20 => Key::Escape,
        21 => Key::PageUp,
        22 => Key::PageDown,
        23 => Key::F1,
        24 => Key::F2,
        25 => Key::F3,
        26 => Key::F4,
        27 => Key::F5,
        28 => Key::F6,
        29 => Key::F7,
        30 => Key::F8,
        31 => Key::F9,
        32 => Key::F10,
        33 => Key::F11,
        34 => Key::F12,
        _ => return None,
    })
}

/// Cursor icon code.
pub fn cursor_to_u8(cursor: CursorIcon) -> u8 {
    match cursor {
        CursorIcon::Default => 0,
        CursorIcon::Pointer => 1,
        CursorIcon::Text => 2,
        CursorIcon::VerticalText => 3,
        CursorIcon::Grab => 4,
        CursorIcon::Grabbing => 5,
        CursorIcon::ResizeHorizontal => 6,
        CursorIcon::ResizeVertical => 7,
        CursorIcon::ResizeNwse => 8,
        CursorIcon::ResizeNesw => 9,
        CursorIcon::ResizeColumn => 10,
        CursorIcon::ResizeRow => 11,
        CursorIcon::Move => 12,
        CursorIcon::AllScroll => 13,
        CursorIcon::Crosshair => 14,
        CursorIcon::Cell => 15,
        CursorIcon::Progress => 16,
        CursorIcon::Wait => 17,
        CursorIcon::Copy => 18,
        CursorIcon::Alias => 19,
        CursorIcon::ContextMenu => 20,
        CursorIcon::Help => 21,
        CursorIcon::ZoomIn => 22,
        CursorIcon::ZoomOut => 23,
        CursorIcon::NotAllowed => 24,
        _ => 0,
    }
}

/// Cursor icon from a code.
pub fn cursor_from_u8(code: u8) -> Option<CursorIcon> {
    Some(match code {
        0 => CursorIcon::Default,
        1 => CursorIcon::Pointer,
        2 => CursorIcon::Text,
        3 => CursorIcon::VerticalText,
        4 => CursorIcon::Grab,
        5 => CursorIcon::Grabbing,
        6 => CursorIcon::ResizeHorizontal,
        7 => CursorIcon::ResizeVertical,
        8 => CursorIcon::ResizeNwse,
        9 => CursorIcon::ResizeNesw,
        10 => CursorIcon::ResizeColumn,
        11 => CursorIcon::ResizeRow,
        12 => CursorIcon::Move,
        13 => CursorIcon::AllScroll,
        14 => CursorIcon::Crosshair,
        15 => CursorIcon::Cell,
        16 => CursorIcon::Progress,
        17 => CursorIcon::Wait,
        18 => CursorIcon::Copy,
        19 => CursorIcon::Alias,
        20 => CursorIcon::ContextMenu,
        21 => CursorIcon::Help,
        22 => CursorIcon::ZoomIn,
        23 => CursorIcon::ZoomOut,
        24 => CursorIcon::NotAllowed,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_input() -> Input {
        let mut input = Input::default();
        input.pointer = Some((12.5, 34.25));
        input.pressed = true;
        input.released = true;
        input.down = true;
        input.secondary = true;
        input.middle_pressed = true;
        input.middle_released = true;
        input.middle_down = true;
        input.back = true;
        input.forward = true;
        input.cancel = true;
        input.scroll = -24.0;
        input.scroll_x = 8.0;
        input.scroll_notches = true;
        input.scroll_began = true;
        input.touch_scroll = true;
        input.touch = true;
        input.pinch = Some(cpui::Pinch {
            factor: 1.25,
            center: (5.0, 6.0),
        });
        input.text = "he".into();
        input.push_key(cpui::Key::Backspace);
        input.text.push('l');
        input.push_key(cpui::Key::Enter);
        input.text.push('l');
        input.push_key(cpui::Key::SelectAll);
        input.text.push('o');
        input.push_key(cpui::Key::F5);
        input.shift = true;
        input.command = true;
        input.set_wheel_control(true);
        input.shortcuts = vec![
            cpui::Shortcut::command('s').shift(),
            cpui::Shortcut::new(cpui::Key::F2),
        ];
        input.preedit = "nihao".into();
        input.preedit_cursor = Some((1, 3));
        input.dropped = vec![PathBuf::from("a.txt"), PathBuf::from("b.txt")];
        input.file_hover = true;
        input.dropped_text = Some("dragged".into());
        input.text_hover = true;
        input.drag_ended = Some(cpui::DragEnd::Dropped);
        input.file_dialog = Some((cpui::Id::from_bits(42), vec![PathBuf::from("chosen.txt")]));
        input.file_dialog_unavailable = None;
        input.set_timing(
            Some(std::time::Duration::from_millis(12)),
            Some(std::time::Duration::from_millis(3)),
        );
        input
    }

    #[test]
    fn input_state_round_trips_all_fields() {
        let input = sample_input();
        let state = InputState::from_input(&input);
        assert!(state.has_event());
        let bytes = encode(&state);
        let decoded: InputState = decode(&bytes).expect("decode");
        assert_eq!(decoded, state);

        let mut applied = Input::default();
        decoded.apply(&mut applied);
        assert_eq!(applied.pointer, input.pointer);
        assert_eq!(applied.pressed, input.pressed);
        assert_eq!(applied.released, input.released);
        assert_eq!(applied.down, input.down);
        assert_eq!(applied.secondary, input.secondary);
        assert_eq!(applied.middle_pressed, input.middle_pressed);
        assert_eq!(applied.middle_released, input.middle_released);
        assert_eq!(applied.middle_down, input.middle_down);
        assert_eq!(applied.back, input.back);
        assert_eq!(applied.forward, input.forward);
        assert_eq!(applied.cancel, input.cancel);
        assert_eq!(applied.scroll, input.scroll);
        assert_eq!(applied.scroll_x, input.scroll_x);
        assert_eq!(applied.scroll_notches, input.scroll_notches);
        assert_eq!(applied.scroll_began, input.scroll_began);
        assert_eq!(applied.touch_scroll, input.touch_scroll);
        assert_eq!(applied.touch, input.touch);
        assert_eq!(applied.pinch, input.pinch);
        assert_eq!(applied.keys, input.keys);
        assert_eq!(applied.key_text_offsets(), input.key_text_offsets());
        assert_eq!(applied.shift, input.shift);
        assert_eq!(applied.command, input.command);
        assert_eq!(applied.wheel_control(), input.wheel_control());
        assert_eq!(applied.shortcuts, input.shortcuts);
        assert_eq!(applied.text, input.text);
        assert_eq!(applied.preedit, input.preedit);
        assert_eq!(applied.preedit_cursor, input.preedit_cursor);
        assert_eq!(applied.dropped, input.dropped);
        assert_eq!(applied.file_hover, input.file_hover);
        assert_eq!(applied.dropped_text, input.dropped_text);
        assert_eq!(applied.text_hover, input.text_hover);
        assert_eq!(applied.drag_ended, input.drag_ended);
        assert_eq!(applied.file_dialog, input.file_dialog);
        assert_eq!(
            applied.file_dialog_unavailable,
            input.file_dialog_unavailable
        );
        let (scroll_at, time) = applied.timing();
        assert!(scroll_at.is_some_and(|d| d < std::time::Duration::from_millis(500)));
        assert!(time.is_some_and(|d| d < std::time::Duration::from_millis(500)));
    }

    #[test]
    fn window_style_round_trips_host_fields() {
        let icon = Bitmap::from_rgba(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        let options = Options::new("Hello")
            .size(640, 480)
            .min_size(200, 150)
            .max_size(1200, 900)
            .resizable(false)
            .transparent(true)
            .decorations(false)
            .always_on_top(true)
            .centered()
            .icon(icon)
            .appearance(Appearance::Dark)
            .locale(cpui::Locale::zh_cn())
            .zoom(1.25)
            .app_id("com.example.hello");
        let style = WindowStyle::from_options(&options);
        let bytes = encode(&style);
        let decoded: WindowStyle = decode(&bytes).expect("decode");
        assert_eq!(decoded, style);
        let host = decoded.to_options();
        assert_eq!(host.title, "Hello");
        assert_eq!(host.size, (640.0, 480.0));
        assert_eq!(host.min_size, Some((200.0, 150.0)));
        assert_eq!(host.max_size, Some((1200.0, 900.0)));
        assert!(!host.resizable);
        assert!(host.transparent);
        assert!(!host.decorations);
        assert!(host.always_on_top);
        assert_eq!(host.appearance, Appearance::Dark);
        assert_eq!(host.locale, cpui::Locale::zh_cn());
        assert_eq!(host.zoom, 1.25);
        assert_eq!(host.app_id.as_deref(), Some("com.example.hello"));
        assert_eq!(host.icon.as_ref().map(Bitmap::size), Some((2, 1)));
    }

    #[test]
    fn dialog_and_drag_payloads_round_trip() {
        let dialog = FileDialog::open_files()
            .title("Pick")
            .directory("C:/tmp")
            .filter("Text", &["txt", "md"]);
        let state = FileDialogState::from_dialog(&dialog);
        let bytes = encode(&state);
        let decoded: FileDialogState = decode(&bytes).expect("decode");
        assert_eq!(decoded, state);
        let rebuilt = decoded.to_dialog();
        assert_eq!(rebuilt.kind, dialog.kind);
        assert_eq!(rebuilt.title, dialog.title);
        assert_eq!(rebuilt.directory, dialog.directory);
        assert_eq!(rebuilt.filters, dialog.filters);

        let drag = DragOutState::from_drag_out(&DragOut::text("hello"));
        let decoded: DragOutState = decode(&encode(&drag)).expect("decode");
        assert_eq!(decoded.to_drag_out(), DragOut::text("hello"));
        let files = DragOutState::from_drag_out(&DragOut::files(["a.txt", "b.txt"]));
        let decoded: DragOutState = decode(&encode(&files)).expect("decode");
        assert_eq!(decoded.to_drag_out(), DragOut::files(["a.txt", "b.txt"]));

        let picture = cpui::DragImage::from_rgba(2, 1, 1.5, vec![255, 0, 0, 255, 0, 0, 255, 128])
            .expect("picture");
        let state = DragImageState::from_image(&picture);
        let decoded: DragImageState = decode(&encode(&state)).expect("decode drag image");
        assert_eq!(decoded, state);
        let rebuilt = decoded.to_image().expect("rebuild drag image");
        assert_eq!(
            (rebuilt.width(), rebuilt.height(), rebuilt.scale()),
            (2, 1, 1.5)
        );
        assert_eq!(rebuilt.rgba(), vec![255, 0, 0, 255, 0, 0, 255, 128]);
        let mut payload = DragOutState::from_drag_out(&DragOut::text("drag"));
        payload.image = Some(state);
        let decoded: DragOutState = decode(&encode(&payload)).expect("decode drag payload");
        assert_eq!(decoded, payload);
    }

    #[test]
    fn every_message_round_trips() {
        let style = WindowStyle::from_options(
            &Options::new("Window").size(320, 200).locale(cpui::Locale::zh_cn()).zoom(1.25),
        );
        let monitor = MonitorState {
            bounds: (0.0, 0.0, 1920.0, 1080.0),
            work_area: (0.0, 0.0, 1920.0, 1040.0),
            scale: 1.5,
            primary: true,
        };
        assert_eq!(MonitorState::from_monitor(monitor.to_monitor()), monitor);
        let state = HostState {
            width: 320.0,
            height: 200.0,
            scale: 1.5,
            dark: true,
            focused: true,
            maximized: false,
            position: Some((-100.0, 20.0)),
            title_bar_insets: (1.0, 2.0, 30.0),
            system_text_scale: 1.25,
            monitors: vec![monitor],
            windows: vec![1, 2],
        };
        let decoded: HostState = decode(&encode(&state)).expect("decode host state");
        assert_eq!(decoded, state);

        let opened = WindowOpened {
            window: 2,
            state: state.clone(),
        };
        let decoded: WindowOpened = decode(&encode(&opened)).expect("decode opened");
        assert_eq!(decoded, opened);

        let windows = vec![
            WindowState {
                window: 1,
                visible: true,
                minimized: false,
            },
            WindowState {
                window: 2,
                visible: false,
                minimized: true,
            },
        ];
        let update_input = UpdateInput {
            windows: windows.clone(),
            reopened: true,
        };
        let decoded: UpdateInput = decode(&encode(&update_input)).expect("decode update");
        assert_eq!(decoded, update_input);

        let update_output = UpdateOutput {
            open: vec![(3, style.clone())],
            close: vec![1],
            request_close: vec![2],
            focus: vec![(3, Some("launch-token".into()))],
            minimize: vec![2],
            show: vec![(1, true), (2, false)],
            quit: false,
        };
        let decoded: UpdateOutput = decode(&encode(&update_output)).expect("decode output");
        assert_eq!(decoded, update_output);

        let input = InputState::from_input(&sample_input());
        let tick_input = TickInput {
            window: 1,
            state: state.clone(),
            input: input.clone(),
        };
        let decoded: TickInput = decode(&encode(&tick_input)).expect("decode tick input");
        assert_eq!(decoded, tick_input);

        let command = WindowCommand {
            title: Some("Changed".into()),
            fullscreen: Some(true),
            always_on_top: Some(false),
            click_through: Some(true),
            position: Some((10.0, 20.0)),
            size: Some((500.0, 400.0)),
            minimize: true,
            maximized: Some(false),
            focus: true,
            attention: Some(Some(1)),
            badge: Some(Some("3".into())),
            window_menu: Some((4.0, 5.0)),
            drag_window: true,
            drag_out: Some({
                let mut drag = DragOutState::from_drag_out(&DragOut::text("drag"));
                drag.image = Some(DragImageState::from_image(
                    &cpui::DragImage::from_rgba(1, 1, 1.0, vec![10, 20, 30, 255]).expect("picture"),
                ));
                drag
            }),
            title_bar_double_click: true,
            quit: false,
            file_dialog: Some((
                42,
                FileDialogState::from_dialog(&FileDialog::save_file().file_name("out.txt")),
            )),
            open_windows: vec![(3, style.clone())],
            close_window: true,
            request_close: true,
            hide_window: true,
            clipboard_text: Some("copy".into()),
            clipboard_image: Some(vec![1, 2, 3]),
            cursor: cursor_to_u8(CursorIcon::Pointer),
            ime: true,
            ime_target: Some(7),
            ime_area: Some((1.0, 2.0, 3.0, 4.0)),
            repaint: true,
            wake_ms: Some(16.0),
            damaged: 12.5,
        };
        let tick_output = TickOutput {
            window: 1,
            command,
            has_frame: true,
            width: 640,
            height: 480,
            scale: 2.0,
            theme: ThemeStyle::from_theme(&Theme::dark()),
            appearance: appearance_to_u8(Appearance::Dark),
            zoom: 1.0,
        };
        let decoded: TickOutput = decode(&encode(&tick_output)).expect("decode tick output");
        assert_eq!(decoded, tick_output);

        assert_eq!(
            cursor_from_u8(cursor_to_u8(CursorIcon::ZoomOut)),
            Some(CursorIcon::ZoomOut)
        );
        assert_eq!(cursor_from_u8(255), None);
        assert_eq!(
            appearance_from_u8(appearance_to_u8(Appearance::Light)),
            Appearance::Light
        );
        assert_eq!(
            attention_from_u8(attention_to_u8(Attention::Critical)),
            Attention::Critical
        );
        let pinches = vec![PinchState {
            factor: 1.5,
            center: (10.0, 20.0),
        }];
        let decoded: Vec<PinchState> = decode(&encode(&pinches)).expect("decode pinch");
        assert_eq!(decoded, pinches);
    }

    #[test]
    fn malformed_protocol_bytes_are_rejected() {
        assert!(decode::<InputState>(b"").is_err());
        assert!(decode::<InputState>(b"\xff\xff\xff\xff").is_err());
        let state = InputState::default();
        let bytes = encode(&state);
        assert!(decode::<InputState>(&bytes[..bytes.len().saturating_sub(1)]).is_err());
    }
}
