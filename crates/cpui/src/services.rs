//! Platform services that a host runtime can provide when the interface runs in another module.
//!
//! A normal app uses the platform directly. A hosted module installs a [`HostServices`] so
//! clipboard reads and optional crates such as `cpui-desktop` and `cpui-notify` go through the
//! process that owns the windows and platform callbacks.

use std::sync::{Arc, Mutex, OnceLock};

use crate::{ClipboardImage, Waker};

/// Services the host process provides to a hosted interface.
pub trait HostServices: Send + Sync {
    /// Reads the system clipboard's text.
    fn clipboard_text(&self) -> Option<String>;
    /// Reads the system clipboard as an image, as PNG.
    fn clipboard_image(&self) -> Option<ClipboardImage>;
    /// Performs a named service request and returns its encoded response.
    ///
    /// # Errors
    ///
    /// Returns an error message when the service is unavailable or rejects the request.
    fn request(&self, service: &str, request: &[u8]) -> Result<Vec<u8>, String>;
    /// Takes queued encoded events for a named service.
    fn take_events(&self, service: &str) -> Vec<Vec<u8>>;
    /// Takes queued encoded events for a named service and one handle id.
    ///
    /// Hosts that can route by handle override this so polling one handle does not drain another's
    /// events. The default forwards to [`HostServices::take_events`].
    fn take_events_for(&self, service: &str, _id: Option<u64>) -> Vec<Vec<u8>> {
        self.take_events(service)
    }
    /// Wakes the host's event loop, safely callable from any thread.
    fn wake(&self);
    /// Wraps `wake` in a host-owned waker that remains safe if the host later unloads the module.
    ///
    /// # Errors
    ///
    /// Returns `wake` back when the host does not support hosted wakers.
    fn create_waker(
        &self,
        wake: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Waker, Box<dyn Fn() + Send + Sync>> {
        Err(wake)
    }
}

fn slot() -> &'static Mutex<Option<Arc<dyn HostServices>>> {
    static HOST: OnceLock<Mutex<Option<Arc<dyn HostServices>>>> = OnceLock::new();
    HOST.get_or_init(|| Mutex::new(None))
}

/// Installs host services for this copy of the library and returns the previous ones.
///
/// A host module installs its bridge before creating contexts; normal apps leave it unset.
pub fn install(services: Arc<dyn HostServices>) -> Option<Arc<dyn HostServices>> {
    slot().lock().unwrap_or_else(|error| error.into_inner()).replace(services)
}

/// Removes the installed host services, returning them if any.
pub fn uninstall() -> Option<Arc<dyn HostServices>> {
    slot().lock().unwrap_or_else(|error| error.into_inner()).take()
}

/// Returns the installed host services, if any.
pub fn installed() -> Option<Arc<dyn HostServices>> {
    slot().lock().unwrap_or_else(|error| error.into_inner()).clone()
}

/// Reads clipboard text through the installed host services, or the platform when none is set.
pub fn clipboard_text() -> Option<String> {
    match installed() {
        Some(services) => services.clipboard_text(),
        None => native_clipboard_text(),
    }
}

/// Reads a clipboard image through the installed host services, or the platform when none is set.
pub fn clipboard_image() -> Option<ClipboardImage> {
    match installed() {
        Some(services) => services.clipboard_image(),
        None => native_clipboard_image(),
    }
}

/// Reads the platform clipboard's text directly, bypassing installed host services.
pub fn native_clipboard_text() -> Option<String> {
    crate::platform::clipboard_text()
}

/// Reads a platform clipboard image directly, bypassing installed host services.
pub fn native_clipboard_image() -> Option<ClipboardImage> {
    crate::platform::clipboard_image()
}

/// Sends a named service request to installed host services.
///
/// # Errors
///
/// Returns an error when no host services are installed or the service rejects the request.
pub fn request(service: &str, request: &[u8]) -> Result<Vec<u8>, String> {
    let Some(services) = installed() else {
        return Err("no host services are installed".to_owned());
    };
    services.request(service, request)
}

/// Takes queued encoded events for `service` from installed host services.
pub fn take_events(service: &str) -> Vec<Vec<u8>> {
    installed().map(|services| services.take_events(service)).unwrap_or_default()
}

/// Takes queued encoded events for `service` and one handle id from installed host services.
pub fn take_events_for(service: &str, id: u64) -> Vec<Vec<u8>> {
    installed()
        .map(|services| services.take_events_for(service, Some(id)))
        .unwrap_or_default()
}

/// Wakes the host event loop through installed host services, if any.
pub fn wake() {
    if let Some(services) = installed() {
        services.wake();
    }
}

/// Wraps `wake` in a host-owned waker when services are installed.
///
/// # Errors
///
/// Returns `wake` back when no host services are installed or the host cannot register it.
pub fn create_waker(
    wake: Box<dyn Fn() + Send + Sync>,
) -> Result<Waker, Box<dyn Fn() + Send + Sync>> {
    match installed() {
        Some(services) => services.create_waker(wake),
        None => Err(wake),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mock;

    impl HostServices for Mock {
        fn clipboard_text(&self) -> Option<String> {
            Some("from host".into())
        }

        fn clipboard_image(&self) -> Option<ClipboardImage> {
            ClipboardImage::from_rgba(2, 1, vec![255, 0, 0, 255, 0, 255, 0, 128])
        }

        fn request(&self, _: &str, _: &[u8]) -> Result<Vec<u8>, String> {
            Ok(vec![7])
        }

        fn take_events(&self, _: &str) -> Vec<Vec<u8>> {
            vec![vec![9]]
        }

        fn wake(&self) {}
    }

    #[test]
    fn installed_services_supply_clipboard_reads_and_requests() {
        let previous = install(Arc::new(Mock));
        assert_eq!(clipboard_text().as_deref(), Some("from host"));
        let image = clipboard_image().expect("host image");
        assert_eq!(image.size(), (2, 1));
        assert!(image.png().starts_with(b"\x89PNG"));
        assert_eq!(request("tray", &[1]).as_deref(), Ok(&[7u8][..]));
        assert_eq!(take_events("tray"), vec![vec![9]]);
        wake();
        if let Some(previous) = previous {
            install(previous);
        } else {
            uninstall();
        }
    }
}
