//! The notification service of each platform, as a `Backend` with the same methods.

#[cfg(target_os = "android")]
mod android;
#[cfg(target_vendor = "apple")]
mod apple;
#[cfg(all(unix, not(any(target_vendor = "apple", target_os = "android"))))]
mod linux;
#[cfg(not(any(unix, windows)))]
mod unsupported;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "android")]
pub(crate) use android::Backend;
#[cfg(target_vendor = "apple")]
pub(crate) use apple::Backend;
#[cfg(all(unix, not(any(target_vendor = "apple", target_os = "android"))))]
pub(crate) use linux::Backend;
#[cfg(not(any(unix, windows)))]
pub(crate) use unsupported::Backend;
#[cfg(windows)]
pub(crate) use windows::Backend;
