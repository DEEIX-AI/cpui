//! Integration test for the remote notifications backend, without a system notification service.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use cpui::Waker;
use cpui_notify::{Notification, Notifications, Permission};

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
            ("notify", 0) => {
                let mut response = vec![0];
                response.extend_from_slice(&3u64.to_le_bytes());
                response.push(0); // Granted
                Ok(response)
            }
            ("notify", 1) => Ok(vec![0]),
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

fn push_str(bytes: &mut Vec<u8>, text: &str) {
    bytes.extend_from_slice(&(text.len() as u32).to_le_bytes());
    bytes.extend_from_slice(text.as_bytes());
}

#[test]
fn remote_notifications_bridge_requests_and_events() {
    let host = Arc::new(MockHost {
        requests: Mutex::new(Vec::new()),
        events: Mutex::new(HashMap::new()),
    });
    {
        let mut queues = host.events.lock().unwrap();

        let mut click = Vec::new();
        click.extend_from_slice(&3u64.to_le_bytes());
        click.push(0);
        push_str(&mut click, "task-1");
        queues.entry("notify".into()).or_default().push_back(click);

        let mut permission = Vec::new();
        permission.extend_from_slice(&3u64.to_le_bytes());
        permission.push(1);
        permission.push(1); // Denied
        queues.entry("notify".into()).or_default().push_back(permission);
    }
    cpui::services::install(host.clone());

    let notifications = Notifications::new("Console", Waker::new(|| {})).expect("remote");
    assert_eq!(notifications.permission(), Permission::Denied);
    assert_eq!(notifications.clicked(), vec!["task-1".to_owned()]);
    assert_eq!(notifications.permission(), Permission::Denied);
    notifications
        .send("task-2", Notification::new("Title").body("Body"))
        .expect("send");
    notifications.remove("task-2");
    notifications.clear();
    notifications.request_permission();
    drop(notifications);

    let requests = host.requests.lock().unwrap();
    let kinds: Vec<_> = requests
        .iter()
        .map(|(service, payload)| (service.as_str(), payload[0]))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("notify", 0),
            ("notify", 1),
            ("notify", 2),
            ("notify", 3),
            ("notify", 4),
            ("notify", 5),
        ]
    );
    drop(requests);
    cpui::services::uninstall();
}
