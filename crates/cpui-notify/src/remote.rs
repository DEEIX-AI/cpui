//! Remote notification bridge for hosted modules, and its host side.
#![allow(missing_docs)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use cpui::Waker;

use crate::shared::Shared;
use crate::{Error, Notification, Notifications, Permission};

const NOTIFY: &str = "notify";
const MAX_TEXT: u32 = 32 * 1024 * 1024;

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
        self.u32(text.len() as u32);
        self.bytes.extend_from_slice(text.as_bytes());
    }
    fn opt_str(&mut self, text: Option<&str>) {
        match text {
            Some(text) => {
                self.u8(1);
                self.str(text);
            }
            None => self.u8(0),
        }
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
    fn opt_str(&mut self) -> Result<Option<String>, String> {
        match self.u8()? {
            0 => Ok(None),
            1 => Ok(Some(self.str()?)),
            _ => Err("invalid option string".into()),
        }
    }
}

fn permission_to_u8(permission: Permission) -> u8 {
    match permission {
        Permission::Granted => 0,
        Permission::Denied => 1,
        Permission::Undetermined => 2,
    }
}

fn permission_from_u8(code: u8) -> Option<Permission> {
    match code {
        0 => Some(Permission::Granted),
        1 => Some(Permission::Denied),
        2 => Some(Permission::Undetermined),
        _ => None,
    }
}

fn error_from_code(code: u8, message: String) -> Error {
    match code {
        1 => Error::Denied,
        2 => Error::Unsupported,
        3 => Error::NotBundled,
        4 => Error::System(message),
        _ => Error::Unavailable(if message.is_empty() {
            "notification service error".into()
        } else {
            message
        }),
    }
}

fn request(payload: &[u8]) -> Result<Vec<u8>, Error> {
    cpui::services::request(NOTIFY, payload).map_err(Error::Unavailable)
}

pub(crate) struct RemoteNotifications {
    id: u64,
    shared: Arc<Shared>,
}

impl RemoteNotifications {
    pub(crate) fn new(app_name: &str, shared: Arc<Shared>) -> Result<RemoteNotifications, Error> {
        let mut w = Writer::new();
        w.u8(0);
        w.str(app_name);
        let response = request(&w.bytes)?;
        let mut r = Reader::new(&response);
        match r.u8().map_err(Error::Unavailable)? {
            0 => {
                let id = r.u64().map_err(Error::Unavailable)?;
                let code = r.u8().map_err(Error::Unavailable)?;
                let permission = permission_from_u8(code)
                    .ok_or_else(|| Error::Unavailable("invalid notification permission".into()))?;
                shared.set_permission(permission);
                Ok(RemoteNotifications { id, shared })
            }
            1 => {
                let code = r.u8().unwrap_or(0);
                let message = r.str().unwrap_or_default();
                Err(error_from_code(code, message))
            }
            _ => Err(Error::Unavailable("invalid notification response".into())),
        }
    }

    pub(crate) fn send(&self, key: &str, notification: Notification) -> Result<(), Error> {
        let mut w = Writer::new();
        w.u8(1);
        w.u64(self.id);
        w.str(key);
        w.str(&notification.title);
        w.opt_str(notification.body.as_deref());
        w.bool(notification.show_in_front);
        w.bool(notification.silent);
        let response = request(&w.bytes)?;
        let mut r = Reader::new(&response);
        match r.u8().map_err(|_| Error::Unavailable("notification response".into()))? {
            0 => Ok(()),
            1 => Err(Error::Denied),
            2 => Err(Error::Unsupported),
            3 => {
                let message =
                    r.str().map_err(|_| Error::Unavailable("notification response".into()))?;
                Err(Error::System(message))
            }
            4 => Err(Error::NotBundled),
            5 => {
                let message =
                    r.str().map_err(|_| Error::Unavailable("notification response".into()))?;
                Err(Error::Unavailable(message))
            }
            _ => Err(Error::Unavailable("invalid notification response".into())),
        }
    }

    pub(crate) fn remove(&self, key: &str) {
        let mut w = Writer::new();
        w.u8(2);
        w.u64(self.id);
        w.str(key);
        let _ = request(&w.bytes);
    }

    pub(crate) fn clear(&self) {
        let mut w = Writer::new();
        w.u8(3);
        w.u64(self.id);
        let _ = request(&w.bytes);
    }

    pub(crate) fn request_permission(&self) {
        let mut w = Writer::new();
        w.u8(4);
        w.u64(self.id);
        let _ = request(&w.bytes);
    }

    pub(crate) fn poll(&self) {
        for bytes in cpui::services::take_events_for(NOTIFY, self.id) {
            let mut r = Reader::new(&bytes);
            let Ok(id) = r.u64() else { continue };
            if id != self.id {
                continue;
            }
            let Ok(kind) = r.u8() else { continue };
            match kind {
                0 => {
                    if let Ok(key) = r.str() {
                        self.shared.click(key);
                    }
                }
                1 => {
                    if let Ok(code) = r.u8()
                        && let Some(permission) = permission_from_u8(code)
                    {
                        self.shared.set_permission(permission);
                    }
                }
                _ => {}
            }
        }
    }
}

impl Drop for RemoteNotifications {
    fn drop(&mut self) {
        let mut w = Writer::new();
        w.u8(5);
        w.u64(self.id);
        let _ = request(&w.bytes);
    }
}

/// Host side that owns the real notification service.
pub struct NotifyHost {
    waker: Waker,
    notifications: HashMap<u64, Notifications>,
    permissions: Mutex<HashMap<u64, Permission>>,
    next_id: u64,
}

impl NotifyHost {
    pub fn new(waker: Waker) -> NotifyHost {
        NotifyHost {
            waker,
            notifications: HashMap::new(),
            permissions: Mutex::new(HashMap::new()),
            next_id: 1,
        }
    }

    pub fn handle(&mut self, service: &str, payload: &[u8]) -> Result<Vec<u8>, String> {
        if service != NOTIFY {
            return Err(format!("unknown notification service `{service}`"));
        }
        let mut r = Reader::new(payload);
        let op = r.u8()?;
        match op {
            0 => {
                let app_name = r.str()?;
                let notifications = match Notifications::new(app_name, self.waker.clone()) {
                    Ok(notifications) => notifications,
                    Err(error) => {
                        let (code, message) = match error {
                            Error::Denied => (1u8, "notifications are denied".to_owned()),
                            Error::Unsupported => (2, error.to_string()),
                            Error::NotBundled => (3, error.to_string()),
                            Error::System(message) => (4, message),
                            Error::Unavailable(message) => (0, message),
                        };
                        let mut w = Writer::new();
                        w.u8(1);
                        w.u8(code);
                        w.str(&message);
                        return Ok(w.bytes);
                    }
                };
                let id = self.next_id;
                self.next_id += 1;
                let permission = notifications.permission();
                if let Ok(mut permissions) = self.permissions.lock() {
                    permissions.insert(id, permission);
                }
                self.notifications.insert(id, notifications);
                let mut w = Writer::new();
                w.u8(0);
                w.u64(id);
                w.u8(permission_to_u8(permission));
                Ok(w.bytes)
            }
            1 => {
                let (id, key) = (r.u64()?, r.str()?);
                let title = r.str()?;
                let body = r.opt_str()?;
                let show_in_front = r.bool()?;
                let silent = r.bool()?;
                let Some(notifications) = self.notifications.get(&id) else {
                    return Err("notifications service is not open".into());
                };
                let mut notification = Notification::new(title);
                if let Some(body) = body {
                    notification = notification.body(body);
                }
                notification = notification.show_in_front(show_in_front).silent(silent);
                let mut w = Writer::new();
                match notifications.send(key, notification) {
                    Ok(()) => w.u8(0),
                    Err(Error::Denied) => w.u8(1),
                    Err(Error::Unsupported) => w.u8(2),
                    Err(Error::System(message)) => {
                        w.u8(3);
                        w.str(&message);
                    }
                    Err(Error::NotBundled) => w.u8(4),
                    Err(Error::Unavailable(message)) => {
                        w.u8(5);
                        w.str(&message);
                    }
                }
                Ok(w.bytes)
            }
            2 => {
                let (id, key) = (r.u64()?, r.str()?);
                if let Some(notifications) = self.notifications.get(&id) {
                    notifications.remove(&key);
                }
                Ok(Vec::new())
            }
            3 => {
                let id = r.u64()?;
                if let Some(notifications) = self.notifications.get(&id) {
                    notifications.clear();
                }
                Ok(Vec::new())
            }
            4 => {
                let id = r.u64()?;
                if let Some(notifications) = self.notifications.get(&id) {
                    notifications.request_permission();
                }
                Ok(Vec::new())
            }
            5 => {
                let id = r.u64()?;
                self.notifications.remove(&id);
                if let Ok(mut permissions) = self.permissions.lock() {
                    permissions.remove(&id);
                }
                Ok(Vec::new())
            }
            _ => Err("unknown notification operation".into()),
        }
    }

    pub fn take_events(&mut self, service: &str, only: Option<u64>) -> Vec<Vec<u8>> {
        if service != NOTIFY {
            return Vec::new();
        }
        let mut events = Vec::new();
        let mut permissions = self.permissions.lock().ok();
        for (&id, notifications) in &mut self.notifications {
            if only.is_some_and(|wanted| wanted != id) {
                continue;
            }
            for key in notifications.clicked() {
                let mut w = Writer::new();
                w.u64(id);
                w.u8(0);
                w.str(&key);
                events.push(w.bytes);
            }
            let permission = notifications.permission();
            if let Some(map) = permissions.as_mut()
                && map.get(&id).copied() != Some(permission)
            {
                map.insert(id, permission);
                let mut w = Writer::new();
                w.u64(id);
                w.u8(1);
                w.u8(permission_to_u8(permission));
                events.push(w.bytes);
            }
        }
        events
    }
}
