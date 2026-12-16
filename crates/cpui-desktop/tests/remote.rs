//! Integration test for the remote desktop-service backend, without touching the OS.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use cpui::{Bitmap, Key, Shortcut};
use cpui_desktop::{
    Acquired, Event, GlobalShortcuts, SingleInstance, Tray, TrayEvent, TrayItem, TrayMenu,
};

struct MockHost {
    requests: Mutex<Vec<(String, Vec<u8>)>>,
    events: Mutex<HashMap<String, VecDeque<Vec<u8>>>>,
}

impl cpui::services::HostServices for MockHost {
    fn clipboard_text(&self) -> Option<String> {
        None
    }

    fn clipboard_image(&self) -> Option<cpui::ClipboardImage> {
        None
    }

    fn request(&self, service: &str, request: &[u8]) -> Result<Vec<u8>, String> {
        self.requests.lock().unwrap().push((service.to_owned(), request.to_vec()));
        let kind = *request.first().unwrap_or(&255);
        match (service, kind) {
            ("tray", 0) => {
                let mut r = Reader::new(request);
                let _ = r.u8();
                assert_eq!(r.str(), "app");
                assert_eq!(r.bitmap().size(), (1, 1));
                Ok(9u64.to_le_bytes().to_vec())
            }
            ("shortcuts", 0) => Ok(10u64.to_le_bytes().to_vec()),
            ("shortcuts", 1) => Ok(vec![0]),
            ("single_instance", 0) => {
                let mut response = vec![0];
                response.extend_from_slice(&11u64.to_le_bytes());
                Ok(response)
            }
            _ => Ok(Vec::new()),
        }
    }

    fn take_events(&self, service: &str) -> Vec<Vec<u8>> {
        self.events
            .lock()
            .unwrap()
            .get_mut(service)
            .map(|queue| queue.drain(..).collect())
            .unwrap_or_default()
    }

    fn wake(&self) {}
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { bytes, pos: 0 }
    }

    fn take(&mut self, n: usize) -> &'a [u8] {
        let end = self.pos + n;
        let slice = &self.bytes[self.pos..end];
        self.pos = end;
        slice
    }

    fn u8(&mut self) -> u8 {
        self.take(1)[0]
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take(4).try_into().unwrap())
    }

    fn str(&mut self) -> String {
        let len = self.u32() as usize;
        String::from_utf8(self.take(len).to_vec()).unwrap()
    }

    fn bitmap(&mut self) -> Bitmap {
        let width = self.u32();
        let height = self.u32();
        let rgba = self.take((width * height * 4) as usize).to_vec();
        Bitmap::from_rgba(width, height, rgba).unwrap()
    }
}

fn push_u32(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn push_str(bytes: &mut Vec<u8>, text: &str) {
    push_u32(bytes, text.len() as u32);
    bytes.extend_from_slice(text.as_bytes());
}

#[cfg(unix)]
fn push_os_str(bytes: &mut Vec<u8>, text: &str) {
    push_str(bytes, text);
}

#[cfg(windows)]
fn push_os_str(bytes: &mut Vec<u8>, text: &str) {
    let units: Vec<u16> = text.encode_utf16().collect();
    push_u32(bytes, (units.len() * 2) as u32);
    for unit in units {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
}

#[cfg(not(any(unix, windows)))]
fn push_os_str(bytes: &mut Vec<u8>, text: &str) {
    push_str(bytes, text);
}

#[test]
fn remote_desktop_services_bridge_requests_and_events() {
    let host = Arc::new(MockHost {
        requests: Mutex::new(Vec::new()),
        events: Mutex::new(HashMap::new()),
    });
    {
        let mut queues = host.events.lock().unwrap();

        // Tray: a menu pick for tray 9.
        let mut event = Vec::new();
        event.extend_from_slice(&9u64.to_le_bytes());
        event.push(1);
        push_str(&mut event, "quit");
        queues.entry("tray".into()).or_default().push_back(event);

        // Shortcuts: F5 pressed for shortcuts 10.
        let mut event = Vec::new();
        event.extend_from_slice(&10u64.to_le_bytes());
        event.push(0);
        event.extend_from_slice(&[0, 1, 27, 0]); // no mods, named F5 (code 27)
        queues.entry("shortcuts".into()).or_default().push_back(event);

        // Single instance: activation for instance 11.
        let mut event = Vec::new();
        event.extend_from_slice(&11u64.to_le_bytes());
        push_os_str(&mut event, "C:/work");
        push_str(&mut event, "launch-token");
        push_u32(&mut event, 2);
        push_os_str(&mut event, "--open");
        push_os_str(&mut event, "a.txt");
        queues.entry("single_instance".into()).or_default().push_back(event);
    }
    cpui::services::install(host.clone());

    let icon = Bitmap::from_rgba(1, 1, vec![0, 0, 0, 255]).unwrap();
    let tray = Tray::new("app", &icon).expect("remote tray");
    tray.set_tooltip("tip");
    tray.set_menu(&TrayMenu::new().item(TrayItem::new("open", "Open")));
    let events: Vec<_> = tray.events().collect();
    assert_eq!(events, vec![TrayEvent::Menu("quit".into())]);
    drop(tray);

    let shortcuts = GlobalShortcuts::new("app").expect("remote shortcuts");
    shortcuts.register(Shortcut::new(Key::F5), "test").expect("register");
    let events: Vec<_> = shortcuts.events().collect();
    assert_eq!(events, vec![Event::Pressed(Shortcut::new(Key::F5))]);
    shortcuts.unregister(Shortcut::new(Key::F5));
    drop(shortcuts);

    let Acquired::Held(instance) = SingleInstance::acquire("app").expect("remote single instance")
    else {
        panic!("the mock host holds the instance");
    };
    let activations: Vec<_> = instance.activations().collect();
    assert_eq!(activations.len(), 1);
    assert_eq!(activations[0].cwd(), PathBuf::from("C:/work"));
    assert_eq!(activations[0].activation_token(), Some("launch-token"));
    assert_eq!(
        activations[0].args(),
        &[OsString::from("--open"), OsString::from("a.txt")]
    );
    drop(instance);

    let requests = host.requests.lock().unwrap();
    let kinds: Vec<_> = requests
        .iter()
        .map(|(service, payload)| (service.as_str(), payload[0]))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("tray", 0),
            ("tray", 2),
            ("tray", 3),
            ("tray", 4),
            ("shortcuts", 0),
            ("shortcuts", 1),
            ("shortcuts", 2),
            ("shortcuts", 3),
            ("single_instance", 0),
            ("single_instance", 1),
        ]
    );
    drop(requests);
    cpui::services::uninstall();
}
