//! Remote desktop services for hosted app modules, plus the host side that owns the real ones.
#![allow(missing_docs)]

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use cpui::{Bitmap, Key, KeyCode, Mods, Shortcut, Waker};

use crate::{
    Acquired, Activation, Error, Event, GlobalShortcuts, SingleInstance, Tray, TrayEvent, TrayItem,
    TrayMenu,
};

const TRAY: &str = "tray";
const SHORTCUTS: &str = "shortcuts";
const SINGLE_INSTANCE: &str = "single_instance";
const MAX_ITEMS: u32 = 1_000_000;
const MAX_TEXT: u32 = 32 * 1024 * 1024;
const MAX_BITMAP_BYTES: usize = 64 * 1024 * 1024;
const MAX_MENU_DEPTH: usize = 32;

struct Writer {
    bytes: Vec<u8>,
}

impl Writer {
    fn new() -> Writer {
        Writer { bytes: Vec::new() }
    }

    fn u8(&mut self, value: u8) {
        self.bytes.push(value);
    }

    fn bool(&mut self, value: bool) {
        self.u8(u8::from(value));
    }

    fn u32(&mut self, value: u32) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn str(&mut self, text: &str) {
        let mut len = text.len().min(MAX_TEXT as usize);
        while !text.is_char_boundary(len) {
            len -= 1;
        }
        self.u32(len as u32);
        self.bytes.extend_from_slice(&text.as_bytes()[..len]);
    }

    fn os_str(&mut self, text: &OsStr) {
        let bytes = os_to_bytes(text);
        let mut len = bytes.len().min(MAX_TEXT as usize);
        if cfg!(windows) && !len.is_multiple_of(2) {
            len -= 1;
        }
        self.u32(len as u32);
        self.bytes.extend_from_slice(&bytes[..len]);
    }

    fn opt_bool(&mut self, value: Option<bool>) {
        match value {
            None => self.u8(0),
            Some(false) => self.u8(1),
            Some(true) => self.u8(2),
        }
    }

    fn bitmap(&mut self, bitmap: &Bitmap) {
        let (width, height) = bitmap.size();
        self.u32(width);
        self.u32(height);
        self.bytes.extend_from_slice(bitmap.rgba());
    }

    fn menu(&mut self, menu: &TrayMenu) {
        self.menu_at(menu, 0);
    }

    fn menu_at(&mut self, menu: &TrayMenu, depth: usize) {
        let entries = menu.entries();
        if depth >= MAX_MENU_DEPTH {
            self.u32(0);
            return;
        }
        self.u32(entries.len().min(MAX_ITEMS as usize) as u32);
        for entry in entries.iter().take(MAX_ITEMS as usize) {
            match entry {
                crate::tray::Entry::Item(item) => {
                    self.u8(0);
                    self.str(&item.id);
                    self.str(&item.label);
                    self.opt_bool(item.checked);
                    self.bool(item.disabled);
                }
                crate::tray::Entry::Separator => self.u8(1),
                crate::tray::Entry::Submenu { label, menu } => {
                    self.u8(2);
                    self.str(label);
                    self.menu_at(menu, depth + 1);
                }
            }
        }
    }

    fn shortcut(&mut self, shortcut: Shortcut) {
        let mut mods = 0u8;
        mods |= u8::from(shortcut.mods.cmd);
        mods |= u8::from(shortcut.mods.ctrl) << 1;
        mods |= u8::from(shortcut.mods.alt) << 2;
        mods |= u8::from(shortcut.mods.shift) << 3;
        self.u8(mods);
        match shortcut.key {
            KeyCode::Char(c) => {
                self.u8(0);
                self.u32(c as u32);
            }
            KeyCode::Named(key) => {
                self.u8(1);
                self.u16(key_to_u16(key).unwrap_or(0));
            }
        }
    }

    fn u16(&mut self, value: u16) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, pos: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(n).ok_or("overflow")?;
        let slice = self.bytes.get(self.pos..end).ok_or("truncated payload")?;
        self.pos = end;
        Ok(slice)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }

    fn bool(&mut self) -> Result<bool, String> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("invalid bool".into()),
        }
    }

    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }

    fn str(&mut self) -> Result<String, String> {
        let len = self.u32()?;
        if len > MAX_TEXT {
            return Err("string too large".into());
        }
        String::from_utf8(self.take(len as usize)?.to_vec()).map_err(|error| error.to_string())
    }

    fn os_str(&mut self) -> Result<OsString, String> {
        let len = self.u32()?;
        if len > MAX_TEXT {
            return Err("string too large".into());
        }
        let bytes = self.take(len as usize)?.to_vec();
        os_from_bytes(bytes).ok_or_else(|| "invalid OS string".to_owned())
    }

    fn opt_bool(&mut self) -> Result<Option<bool>, String> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(false)),
            2 => Ok(Some(true)),
            _ => Err("invalid option bool".into()),
        }
    }

    fn bitmap(&mut self) -> Result<Bitmap, String> {
        let (width, height) = (self.u32()?, self.u32()?);
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4))
            .ok_or("bitmap too large")?;
        if len > MAX_BITMAP_BYTES {
            return Err("bitmap too large".into());
        }
        let rgba = self.take(len)?.to_vec();
        Bitmap::from_rgba(width, height, rgba).ok_or_else(|| "invalid bitmap".to_owned())
    }

    fn menu(&mut self) -> Result<TrayMenu, String> {
        let mut budget = MAX_ITEMS;
        self.menu_at(0, &mut budget)
    }

    fn menu_at(&mut self, depth: usize, budget: &mut u32) -> Result<TrayMenu, String> {
        if depth >= MAX_MENU_DEPTH {
            return Err("menu too deep".into());
        }
        let count = self.u32()?;
        if count > *budget {
            return Err("menu too large".into());
        }
        *budget -= count;
        let mut menu = TrayMenu::new();
        for _ in 0..count {
            match self.u8()? {
                0 => {
                    let (id, label) = (self.str()?, self.str()?);
                    let checked = self.opt_bool()?;
                    let disabled = self.bool()?;
                    let mut item = TrayItem::new(id, label);
                    if let Some(checked) = checked {
                        item = item.checked(checked);
                    }
                    item = item.disabled(disabled);
                    menu = menu.item(item);
                }
                1 => menu = menu.separator(),
                2 => {
                    let label = self.str()?;
                    let submenu = self.menu_at(depth + 1, budget)?;
                    menu = menu.submenu(label, submenu);
                }
                _ => return Err("invalid menu entry".into()),
            }
        }
        Ok(menu)
    }

    fn shortcut(&mut self) -> Result<Shortcut, String> {
        let mods = self.u8()?;
        let mods = Mods {
            cmd: mods & 1 != 0,
            ctrl: mods & 2 != 0,
            alt: mods & 4 != 0,
            shift: mods & 8 != 0,
        };
        let key = match self.u8()? {
            0 => KeyCode::Char(char::from_u32(self.u32()?).ok_or("invalid character")?),
            1 => KeyCode::Named(key_from_u16(self.u16()?).ok_or("invalid key")?),
            _ => return Err("invalid shortcut key".into()),
        };
        Ok(Shortcut { mods, key })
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
        29 => Key::F7,
        30 => Key::F8,
        31 => Key::F9,
        32 => Key::F10,
        33 => Key::F11,
        34 => Key::F12,
        25 => Key::F3,
        26 => Key::F4,
        27 => Key::F5,
        28 => Key::F6,
        _ => return None,
    })
}

#[cfg(unix)]
fn os_to_bytes(text: &OsStr) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    text.as_bytes().to_vec()
}

#[cfg(unix)]
fn os_from_bytes(bytes: Vec<u8>) -> Option<OsString> {
    use std::os::unix::ffi::OsStringExt;
    Some(OsString::from_vec(bytes))
}

#[cfg(windows)]
fn os_to_bytes(text: &OsStr) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    text.encode_wide().flat_map(u16::to_le_bytes).collect()
}

#[cfg(windows)]
fn os_from_bytes(bytes: Vec<u8>) -> Option<OsString> {
    let (chunks, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    use std::os::windows::ffi::OsStringExt;
    let units: Vec<u16> = chunks.iter().map(|chunk| u16::from_le_bytes(*chunk)).collect();
    Some(OsString::from_wide(&units))
}

#[cfg(not(any(unix, windows)))]
fn os_to_bytes(text: &OsStr) -> Vec<u8> {
    text.to_string_lossy().into_owned().into_bytes()
}

#[cfg(not(any(unix, windows)))]
fn os_from_bytes(bytes: Vec<u8>) -> Option<OsString> {
    Some(String::from_utf8_lossy(&bytes).into_owned().into())
}

fn request(service: &str, payload: &[u8]) -> Result<Vec<u8>, Error> {
    cpui::services::request(service, payload).map_err(Error::Unavailable)
}

#[derive(Debug)]
pub(crate) struct RemoteTray {
    id: u64,
}

impl RemoteTray {
    pub(crate) fn new(app_id: &str, icon: &Bitmap) -> Result<RemoteTray, Error> {
        let mut w = Writer::new();
        w.u8(0);
        w.str(app_id);
        w.bitmap(icon);
        let response = request(TRAY, &w.bytes)?;
        let mut r = Reader::new(&response);
        let id = r.u64().map_err(Error::Unavailable)?;
        Ok(RemoteTray { id })
    }

    pub(crate) fn set_icon(&self, icon: &Bitmap) {
        let mut w = Writer::new();
        w.u8(1);
        w.u64(self.id);
        w.bitmap(icon);
        let _ = request(TRAY, &w.bytes);
    }

    pub(crate) fn set_tooltip(&self, tooltip: &str) {
        let mut w = Writer::new();
        w.u8(2);
        w.u64(self.id);
        w.str(tooltip);
        let _ = request(TRAY, &w.bytes);
    }

    pub(crate) fn set_menu(&self, menu: &TrayMenu) {
        let mut w = Writer::new();
        w.u8(3);
        w.u64(self.id);
        w.menu(menu);
        let _ = request(TRAY, &w.bytes);
    }

    pub(crate) fn events(&self) -> Vec<TrayEvent> {
        let mut events = Vec::new();
        for bytes in cpui::services::take_events_for(TRAY, self.id) {
            let mut r = Reader::new(&bytes);
            let Ok(id) = r.u64() else { continue };
            if id != self.id {
                continue;
            }
            let Ok(kind) = r.u8() else { continue };
            match kind {
                0 => events.push(TrayEvent::Clicked),
                1 => {
                    if let Ok(id) = r.str() {
                        events.push(TrayEvent::Menu(id));
                    }
                }
                _ => {}
            }
        }
        events
    }
}

impl Drop for RemoteTray {
    fn drop(&mut self) {
        let mut w = Writer::new();
        w.u8(4);
        w.u64(self.id);
        let _ = request(TRAY, &w.bytes);
    }
}

#[derive(Debug)]
pub(crate) struct RemoteShortcuts {
    id: u64,
}

impl RemoteShortcuts {
    pub(crate) fn new(app_id: &str) -> Result<RemoteShortcuts, Error> {
        let mut w = Writer::new();
        w.u8(0);
        w.str(app_id);
        let response = request(SHORTCUTS, &w.bytes)?;
        let mut r = Reader::new(&response);
        let id = r.u64().map_err(Error::Unavailable)?;
        Ok(RemoteShortcuts { id })
    }

    pub(crate) fn register(&self, shortcut: Shortcut, description: &str) -> Result<(), Error> {
        let mut w = Writer::new();
        w.u8(1);
        w.u64(self.id);
        w.shortcut(shortcut);
        w.str(description);
        let response = request(SHORTCUTS, &w.bytes)?;
        match response.first().copied().unwrap_or(0) {
            0 => Ok(()),
            1 => Err(Error::Taken),
            2 => Err(Error::Unsupported),
            3 => Err(Error::Unreachable),
            other => Err(Error::Unavailable(format!(
                "shortcut registration failed ({other})"
            ))),
        }
    }

    pub(crate) fn unregister(&self, shortcut: Shortcut) {
        let mut w = Writer::new();
        w.u8(2);
        w.u64(self.id);
        w.shortcut(shortcut);
        let _ = request(SHORTCUTS, &w.bytes);
    }

    pub(crate) fn events(&self) -> Vec<Event> {
        let mut events = Vec::new();
        for bytes in cpui::services::take_events_for(SHORTCUTS, self.id) {
            let mut r = Reader::new(&bytes);
            let Ok(id) = r.u64() else { continue };
            if id != self.id {
                continue;
            }
            let Ok(kind) = r.u8() else { continue };
            let Ok(shortcut) = r.shortcut() else { continue };
            match kind {
                0 => events.push(Event::Pressed(shortcut)),
                1 => events.push(Event::Rejected(shortcut)),
                _ => {}
            }
        }
        events
    }
}

impl Drop for RemoteShortcuts {
    fn drop(&mut self) {
        let mut w = Writer::new();
        w.u8(3);
        w.u64(self.id);
        let _ = request(SHORTCUTS, &w.bytes);
    }
}

pub(crate) fn acquire_remote(
    id: &str,
    args: impl IntoIterator<Item = OsString>,
) -> Result<Acquired, Error> {
    let mut w = Writer::new();
    w.u8(0);
    w.str(id);
    let args: Vec<OsString> = args.into_iter().collect();
    w.u32(args.len() as u32);
    for arg in &args {
        w.os_str(arg);
    }
    let response = request(SINGLE_INSTANCE, &w.bytes)?;
    let mut r = Reader::new(&response);
    match r.u8().map_err(Error::Unavailable)? {
        0 => {
            let host_id = r.u64().map_err(Error::Unavailable)?;
            Ok(Acquired::Held(SingleInstance::from_remote(host_id)))
        }
        1 => Ok(Acquired::Forwarded),
        2 => Err(Error::Unreachable),
        _ => Err(Error::Unavailable("single instance request failed".into())),
    }
}

pub(crate) fn remote_activations(host_id: u64) -> Vec<Activation> {
    let mut out = Vec::new();
    for bytes in cpui::services::take_events_for(SINGLE_INSTANCE, host_id) {
        let mut r = Reader::new(&bytes);
        let Ok(id) = r.u64() else { continue };
        if id != host_id {
            continue;
        }
        let Ok(cwd) = r.os_str() else { continue };
        let Ok(token) = r.str() else { continue };
        let Ok(count) = r.u32() else { continue };
        let mut args = Vec::new();
        let mut ok = true;
        for _ in 0..count {
            match r.os_str() {
                Ok(arg) => args.push(arg),
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            out.push(Activation {
                args,
                cwd: PathBuf::from(cwd),
                token: (!token.is_empty()).then_some(token),
            });
        }
    }
    out
}

pub(crate) fn release_remote(host_id: u64) {
    let mut w = Writer::new();
    w.u8(1);
    w.u64(host_id);
    let _ = request(SINGLE_INSTANCE, &w.bytes);
}

/// Host side: owns the real desktop services and answers guest requests.
pub struct DesktopHost {
    waker: Waker,
    trays: HashMap<u64, Tray>,
    shortcuts: HashMap<u64, GlobalShortcuts>,
    singletons: HashMap<String, (u64, SingleInstance)>,
    /// Staging host id -> (instance id, old host id) adopted from the active hub.
    adopted: HashMap<u64, (String, u64)>,
    next_id: u64,
}

impl DesktopHost {
    pub fn new(waker: Waker) -> DesktopHost {
        DesktopHost {
            waker,
            trays: HashMap::new(),
            shortcuts: HashMap::new(),
            singletons: HashMap::new(),
            adopted: HashMap::new(),
            next_id: 1,
        }
    }

    /// Clears adoption tracking when a staging hub becomes active.
    pub fn clear_adopted(&mut self) {
        self.adopted.clear();
    }

    /// Moves adopted single instances back to `target`, preserving their original host ids.
    pub fn restore_adopted(&mut self, target: &mut DesktopHost) {
        for (host_id, (id, old_host_id)) in self.adopted.drain() {
            let Some((stored, instance)) = self.singletons.remove(&id) else {
                continue;
            };
            if stored == host_id {
                target.singletons.insert(id, (old_host_id, instance));
            } else {
                self.singletons.insert(id, (stored, instance));
            }
        }
    }

    pub fn handle(&mut self, service: &str, payload: &[u8]) -> Result<Vec<u8>, String> {
        match service {
            TRAY => self.handle_tray(payload),
            SHORTCUTS => self.handle_shortcuts(payload),
            SINGLE_INSTANCE => self.handle_single_instance(payload),
            other => Err(format!("unknown desktop service `{other}`")),
        }
    }

    fn handle_tray(&mut self, payload: &[u8]) -> Result<Vec<u8>, String> {
        let mut r = Reader::new(payload);
        let op = r.u8()?;
        match op {
            0 => {
                let app_id = r.str()?;
                let icon = r.bitmap()?;
                let tray = Tray::new(&app_id, &icon).map_err(|e| e.to_string())?;
                tray.wake_with(self.waker.clone());
                let id = self.next_id;
                self.next_id += 1;
                self.trays.insert(id, tray);
                let mut w = Writer::new();
                w.u64(id);
                Ok(w.bytes)
            }
            1 => {
                let id = r.u64()?;
                let icon = r.bitmap()?;
                if let Some(tray) = self.trays.get(&id) {
                    tray.set_icon(&icon);
                }
                Ok(Vec::new())
            }
            2 => {
                let (id, text) = (r.u64()?, r.str()?);
                if let Some(tray) = self.trays.get(&id) {
                    tray.set_tooltip(&text);
                }
                Ok(Vec::new())
            }
            3 => {
                let (id, menu) = (r.u64()?, r.menu()?);
                if let Some(tray) = self.trays.get(&id) {
                    tray.set_menu(&menu);
                }
                Ok(Vec::new())
            }
            4 => {
                let id = r.u64()?;
                self.trays.remove(&id);
                Ok(Vec::new())
            }
            _ => Err("unknown tray operation".into()),
        }
    }

    fn handle_shortcuts(&mut self, payload: &[u8]) -> Result<Vec<u8>, String> {
        let mut r = Reader::new(payload);
        let op = r.u8()?;
        match op {
            0 => {
                let app_id = r.str()?;
                let shortcuts = GlobalShortcuts::new(&app_id).map_err(|e| e.to_string())?;
                shortcuts.wake_with(self.waker.clone());
                let id = self.next_id;
                self.next_id += 1;
                self.shortcuts.insert(id, shortcuts);
                let mut w = Writer::new();
                w.u64(id);
                Ok(w.bytes)
            }
            1 => {
                let (id, shortcut, description) = (r.u64()?, r.shortcut()?, r.str()?);
                let Some(shortcuts) = self.shortcuts.get(&id) else {
                    return Err("shortcut service is not open".into());
                };
                match shortcuts.register(shortcut, &description) {
                    Ok(()) => Ok(vec![0]),
                    Err(Error::Taken) => Ok(vec![1]),
                    Err(Error::Unsupported) => Ok(vec![2]),
                    Err(Error::Unavailable(reason)) => Err(reason),
                    Err(Error::Unreachable) => Ok(vec![3]),
                }
            }
            2 => {
                let (id, shortcut) = (r.u64()?, r.shortcut()?);
                if let Some(shortcuts) = self.shortcuts.get(&id) {
                    shortcuts.unregister(shortcut);
                }
                Ok(Vec::new())
            }
            3 => {
                self.shortcuts.remove(&r.u64()?);
                Ok(Vec::new())
            }
            _ => Err("unknown shortcut operation".into()),
        }
    }

    pub fn handle_single_instance_from(
        &mut self,
        payload: &[u8],
        source: &mut DesktopHost,
    ) -> Result<Vec<u8>, String> {
        let mut r = Reader::new(payload);
        let op = r.u8()?;
        if op == 1 {
            let host_id = r.u64()?;
            if let Some((id, old_host_id)) = self.adopted.remove(&host_id) {
                if let Some((stored, instance)) = self.singletons.remove(&id) {
                    if stored == host_id {
                        source.singletons.insert(id, (old_host_id, instance));
                    } else {
                        self.singletons.insert(id, (stored, instance));
                    }
                }
                return Ok(Vec::new());
            }
            return self.handle_single_instance(payload);
        }
        if op == 0 {
            let id = r.str()?;
            if !self.singletons.contains_key(&id)
                && let Some((old_host_id, instance)) = source.singletons.remove(&id)
            {
                let count = r.u32()?;
                let mut args = Vec::new();
                for _ in 0..count {
                    args.push(r.os_str()?);
                }
                let cwd = std::env::current_dir().unwrap_or_default();
                instance.receive_remote(args, cwd, None);
                instance.wake_with(self.waker.clone());
                let host_id = self.next_id;
                self.next_id += 1;
                self.adopted.insert(host_id, (id.clone(), old_host_id));
                self.singletons.insert(id, (host_id, instance));
                let mut w = Writer::new();
                w.u8(0);
                w.u64(host_id);
                return Ok(w.bytes);
            }
        }
        self.handle_single_instance(payload)
    }

    fn handle_single_instance(&mut self, payload: &[u8]) -> Result<Vec<u8>, String> {
        let mut r = Reader::new(payload);
        let op = r.u8()?;
        if op == 1 {
            let host_id = r.u64()?;
            self.adopted.remove(&host_id);
            self.singletons.retain(|_, (id, _)| *id != host_id);
            return Ok(Vec::new());
        }
        if op != 0 {
            return Ok(Vec::new());
        }
        let id = r.str()?;
        let count = r.u32()?;
        let mut args = Vec::new();
        for _ in 0..count {
            args.push(r.os_str()?);
        }
        if let Some((old_host_id, instance)) = self.singletons.remove(&id) {
            let cwd = std::env::current_dir().unwrap_or_default();
            instance.receive_remote(args, cwd, None);
            let host_id = self.next_id;
            self.next_id += 1;
            self.singletons.insert(id, (host_id, instance));
            if let Some(adopted) = self.adopted.remove(&old_host_id) {
                self.adopted.insert(host_id, adopted);
            }
            let mut w = Writer::new();
            w.u8(0);
            w.u64(host_id);
            return Ok(w.bytes);
        }
        match SingleInstance::acquire_with(&id, args) {
            Ok(Acquired::Held(instance)) => {
                instance.wake_with(self.waker.clone());
                let host_id = self.next_id;
                self.next_id += 1;
                self.singletons.insert(id, (host_id, instance));
                let mut w = Writer::new();
                w.u8(0);
                w.u64(host_id);
                Ok(w.bytes)
            }
            Ok(Acquired::Forwarded) => Ok(vec![1]),
            Err(Error::Unreachable) => Ok(vec![2]),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn take_events(&mut self, service: &str, only: Option<u64>) -> Vec<Vec<u8>> {
        let mut events = Vec::new();
        match service {
            TRAY => {
                for (&id, tray) in &self.trays {
                    if only.is_some_and(|wanted| wanted != id) {
                        continue;
                    }
                    for event in tray.events() {
                        let mut w = Writer::new();
                        w.u64(id);
                        match event {
                            TrayEvent::Clicked => w.u8(0),
                            TrayEvent::Menu(key) => {
                                w.u8(1);
                                w.str(&key);
                            }
                        }
                        events.push(w.bytes);
                    }
                }
            }
            SHORTCUTS => {
                for (&id, shortcuts) in &self.shortcuts {
                    if only.is_some_and(|wanted| wanted != id) {
                        continue;
                    }
                    for event in shortcuts.events() {
                        let mut w = Writer::new();
                        w.u64(id);
                        match event {
                            Event::Pressed(shortcut) => {
                                w.u8(0);
                                w.shortcut(shortcut);
                            }
                            Event::Rejected(shortcut) => {
                                w.u8(1);
                                w.shortcut(shortcut);
                            }
                        }
                        events.push(w.bytes);
                    }
                }
            }
            SINGLE_INSTANCE => {
                for (host_id, instance) in self.singletons.values() {
                    if only.is_some_and(|wanted| wanted != *host_id) {
                        continue;
                    }
                    for activation in instance.activations() {
                        let mut w = Writer::new();
                        w.u64(*host_id);
                        w.os_str(activation.cwd().as_os_str());
                        w.str(activation.activation_token().unwrap_or(""));
                        let args = activation.args();
                        w.u32(args.len() as u32);
                        for arg in args {
                            w.os_str(arg);
                        }
                        events.push(w.bytes);
                    }
                }
            }
            _ => {}
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acquire_payload(id: &str) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(0);
        w.str(id);
        w.u32(0);
        w.bytes
    }

    fn release_payload(host_id: u64) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(1);
        w.u64(host_id);
        w.bytes
    }

    fn response_host_id(bytes: &[u8]) -> u64 {
        assert_eq!(bytes.first(), Some(&0));
        u64::from_le_bytes(bytes[1..9].try_into().expect("host id"))
    }

    #[test]
    fn adopted_single_instance_returns_to_active_on_release_or_abort() {
        let id = "com.example.adopted.test";
        let waker = Waker::new(|| {});
        let mut active = DesktopHost::new(waker.clone());
        let mut staging = DesktopHost::new(waker);
        let old_id = 7;
        active.singletons.insert(id.into(), (old_id, SingleInstance::from_remote(0)));

        let response = staging
            .handle_single_instance_from(&acquire_payload(id), &mut active)
            .expect("staging adopts");
        let new_id = response_host_id(&response);
        assert_ne!(new_id, old_id);
        assert!(!active.singletons.contains_key(id));
        assert_eq!(
            staging.singletons.get(id).map(|(host, _)| *host),
            Some(new_id)
        );

        staging
            .handle_single_instance_from(&release_payload(new_id), &mut active)
            .expect("staging releases");
        assert!(!staging.singletons.contains_key(id));
        assert_eq!(
            active.singletons.get(id).map(|(host, _)| *host),
            Some(old_id)
        );

        let response = staging
            .handle_single_instance_from(&acquire_payload(id), &mut active)
            .expect("staging adopts again");
        let second_id = response_host_id(&response);
        staging.restore_adopted(&mut active);
        assert!(!staging.singletons.contains_key(id));
        assert_eq!(
            active.singletons.get(id).map(|(host, _)| *host),
            Some(old_id)
        );
        assert_ne!(second_id, old_id);
    }
}
