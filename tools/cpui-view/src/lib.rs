//! Guest SDK for CPUI dev modules: the state snapshot contract, the module C ABI and the guest
//! harness that runs an [`App`](cpui::App) inside a hot-swappable library.
//!
//! An app crate builds as a `cdylib` and invokes [`cpui_hmr!`] once to export the ABI. With
//! `snapshot = serde`, an app deriving `serde::Serialize` and `serde::Deserialize` gets its app
//! state saved across reloads without a hand-written [`Snapshot`] implementation:
//!
//! ```ignore
//! #[derive(serde::Serialize, serde::Deserialize)]
//! struct Demo { count: u32 }
//!
//! cpui_view::cpui_hmr! {
//!     app = Demo,
//!     init = || Demo { count: 0 },
//!     options = || cpui::Options::new("Demo").size(640, 480),
//!     snapshot = serde,
//! }
//! ```
//!
//! Use `snapshot = Demo` for a custom [`Snapshot`] implementation (such as one with migrations),
//! or omit `snapshot` to start fresh while still restoring framework UI state.

#![allow(unsafe_code, clippy::missing_errors_doc)]

pub mod abi;
pub mod protocol;

mod backend;
mod bridge;
mod guest;
mod snapshot;

pub use abi::ABI_VERSION;
pub use backend::Backend;
pub use bridge::{Bridge, HostBuf, HostVtable};
pub use guest::Guest;
pub use snapshot::{Snapshot, load_or_init};

include!(concat!(env!("OUT_DIR"), "/abi_fingerprint.rs"));

#[doc(hidden)]
pub mod __private {
    //! Helpers used by [`cpui_hmr`](crate::cpui_hmr).
    pub use crate::snapshot::{load_serde_or_init, save_serde};

    use cpui::Options;

    use crate::{Backend, Bridge, Guest, Snapshot};

    /// Builds a module backend from an app initialized or restored with serde.
    pub fn create_serde<A>(
        app_bytes: Option<&[u8]>,
        init: impl FnOnce() -> A,
        options: impl FnOnce() -> Options,
        bridge: Bridge,
        restored: Vec<(u64, Vec<u8>)>,
    ) -> Result<(Options, Box<dyn Backend>), String>
    where
        A: cpui::App + serde::Serialize + serde::de::DeserializeOwned,
    {
        let app: A = crate::snapshot::load_serde_or_init(app_bytes, init);
        let options = options();
        let saved: fn(&A) -> Vec<u8> = crate::snapshot::save_serde;
        let guest = Guest::new(options.clone(), app, saved, true, bridge, restored);
        Ok((options, Box::new(guest) as Box<dyn Backend>))
    }

    /// Builds a module backend from an app implementing [`Snapshot`].
    pub fn create_snapshot<A>(
        app_bytes: Option<&[u8]>,
        init: impl FnOnce() -> A,
        options: impl FnOnce() -> Options,
        bridge: Bridge,
        restored: Vec<(u64, Vec<u8>)>,
    ) -> Result<(Options, Box<dyn Backend>), String>
    where
        A: cpui::App + Snapshot,
    {
        let app: A = crate::load_or_init::<A>(app_bytes, init);
        let options = options();
        let saved: fn(&A) -> Vec<u8> = |app| <A as Snapshot>::save(app);
        let guest = Guest::new(options.clone(), app, saved, true, bridge, restored);
        Ok((options, Box::new(guest) as Box<dyn Backend>))
    }

    /// Builds a module backend that starts fresh on every reload.
    pub fn create_fresh<A>(
        _app_bytes: Option<&[u8]>,
        init: impl FnOnce() -> A,
        options: impl FnOnce() -> Options,
        bridge: Bridge,
        restored: Vec<(u64, Vec<u8>)>,
    ) -> Result<(Options, Box<dyn Backend>), String>
    where
        A: cpui::App,
    {
        let app = init();
        let options = options();
        let saved: fn(&A) -> Vec<u8> = |_| Vec::new();
        let guest = Guest::new(options.clone(), app, saved, false, bridge, restored);
        Ok((options, Box::new(guest) as Box<dyn Backend>))
    }

    /// Builds a serde-snapshot backend from one factory returning options and a fresh app.
    pub fn create_serde_factory<A, F>(
        app_bytes: Option<&[u8]>,
        factory: F,
        bridge: Bridge,
        restored: Vec<(u64, Vec<u8>)>,
    ) -> Result<(Options, Box<dyn Backend>), String>
    where
        A: cpui::App + serde::Serialize + serde::de::DeserializeOwned,
        F: FnOnce() -> Result<(Options, A), String>,
    {
        let (options, fresh) = factory()?;
        let app: A = crate::snapshot::load_serde_or_init(app_bytes, || fresh);
        let saved: fn(&A) -> Vec<u8> = crate::snapshot::save_serde;
        let guest = Guest::new(options.clone(), app, saved, true, bridge, restored);
        Ok((options, Box::new(guest) as Box<dyn Backend>))
    }

    /// Builds a custom-snapshot backend from one factory returning options and a fresh app.
    pub fn create_snapshot_factory<A, F>(
        app_bytes: Option<&[u8]>,
        factory: F,
        bridge: Bridge,
        restored: Vec<(u64, Vec<u8>)>,
    ) -> Result<(Options, Box<dyn Backend>), String>
    where
        A: cpui::App + Snapshot,
        F: FnOnce() -> Result<(Options, A), String>,
    {
        let (options, fresh) = factory()?;
        let app: A = crate::load_or_init::<A>(app_bytes, || fresh);
        let saved: fn(&A) -> Vec<u8> = |app| <A as Snapshot>::save(app);
        let guest = Guest::new(options.clone(), app, saved, true, bridge, restored);
        Ok((options, Box::new(guest) as Box<dyn Backend>))
    }

    /// Builds a fresh backend from one factory returning options and an app.
    pub fn create_fresh_factory<A, F>(
        app_bytes: Option<&[u8]>,
        factory: F,
        bridge: Bridge,
        restored: Vec<(u64, Vec<u8>)>,
    ) -> Result<(Options, Box<dyn Backend>), String>
    where
        A: cpui::App,
        F: FnOnce() -> Result<(Options, A), String>,
    {
        let _ = app_bytes;
        let (options, app) = factory()?;
        let saved: fn(&A) -> Vec<u8> = |_| Vec::new();
        let guest = Guest::new(options.clone(), app, saved, false, bridge, restored);
        Ok((options, Box::new(guest) as Box<dyn Backend>))
    }

    /// Finishes a captured setup body, turning a missing `cpui::run` into a module error.
    pub trait CaptureResult {
        fn finish<A: cpui::App>(self, out: Option<(Options, A)>) -> Result<(Options, A), String>;
    }

    impl CaptureResult for () {
        fn finish<A: cpui::App>(self, out: Option<(Options, A)>) -> Result<(Options, A), String> {
            out.ok_or_else(|| "cpui::run was not called while initializing the module".to_owned())
        }
    }

    impl<E: std::fmt::Display> CaptureResult for Result<(), E> {
        fn finish<A: cpui::App>(self, out: Option<(Options, A)>) -> Result<(Options, A), String> {
            match self {
                Ok(()) => out.ok_or_else(|| {
                    "cpui::run was not called while initializing the module".to_owned()
                }),
                Err(error) => Err(error.to_string()),
            }
        }
    }

    /// Runs a transformed main body that captures `(Options, App)` at `cpui::run`.
    pub fn capture_factory<A, F, R>(body: F) -> Result<(Options, A), String>
    where
        A: cpui::App,
        F: FnOnce(&mut Option<(Options, A)>) -> R,
        R: CaptureResult,
    {
        let mut out = None;
        let result = body(&mut out);
        result.finish(out)
    }
}

/// Generates the module ABI from expression-style app and options factories.
///
/// Kept for manual wrappers; `#[cpui::hmr]` uses `__cpui_hmr_exports_factory!`.
#[doc(hidden)]
#[macro_export]
macro_rules! __cpui_hmr_exports_expr {
    (options = $options:expr, init = $init:expr, snapshot = serde $(,)?) => {
        $crate::__cpui_hmr_exports_body!(|bridge, app_bytes, restored| {
            $crate::__private::create_serde(app_bytes, || $init, || $options, bridge, restored)
        });
    };
    (options = $options:expr, init = $init:expr, snapshot = custom $(,)?) => {
        $crate::__cpui_hmr_exports_body!(|bridge, app_bytes, restored| {
            $crate::__private::create_snapshot(app_bytes, || $init, || $options, bridge, restored)
        });
    };
    (options = $options:expr, init = $init:expr $(,)?) => {
        $crate::__cpui_hmr_exports_body!(|bridge, app_bytes, restored| {
            $crate::__private::create_fresh(app_bytes, || $init, || $options, bridge, restored)
        });
    };
}

/// Generates the module ABI from one factory returning `(Options, App)`.
#[doc(hidden)]
#[macro_export]
macro_rules! __cpui_hmr_exports_factory {
    (factory = $factory:block, snapshot = serde $(,)?) => {
        $crate::__cpui_hmr_exports_body!(|bridge, app_bytes, restored| {
            $crate::__private::create_serde_factory(
                app_bytes,
                || ::core::result::Result::<_, String>::Ok($factory),
                bridge,
                restored,
            )
        });
    };
    (factory = $factory:block, snapshot = custom $(,)?) => {
        $crate::__cpui_hmr_exports_body!(|bridge, app_bytes, restored| {
            $crate::__private::create_snapshot_factory(
                app_bytes,
                || ::core::result::Result::<_, String>::Ok($factory),
                bridge,
                restored,
            )
        });
    };
    (factory = $factory:block $(,)?) => {
        $crate::__cpui_hmr_exports_body!(|bridge, app_bytes, restored| {
            $crate::__private::create_fresh_factory(
                app_bytes,
                || ::core::result::Result::<_, String>::Ok($factory),
                bridge,
                restored,
            )
        });
    };
    (capture = $capture:expr, snapshot = serde $(,)?) => {
        $crate::__cpui_hmr_exports_body!(|bridge, app_bytes, restored| {
            $crate::__private::create_serde_factory(
                app_bytes,
                || $crate::__private::capture_factory($capture),
                bridge,
                restored,
            )
        });
    };
    (capture = $capture:expr, snapshot = custom $(,)?) => {
        $crate::__cpui_hmr_exports_body!(|bridge, app_bytes, restored| {
            $crate::__private::create_snapshot_factory(
                app_bytes,
                || $crate::__private::capture_factory($capture),
                bridge,
                restored,
            )
        });
    };
    (capture = $capture:expr $(,)?) => {
        $crate::__cpui_hmr_exports_body!(|bridge, app_bytes, restored| {
            $crate::__private::create_fresh_factory(
                app_bytes,
                || $crate::__private::capture_factory($capture),
                bridge,
                restored,
            )
        });
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __cpui_hmr_exports_body {
    (|$bridge:ident, $app_bytes:ident, $restored:ident| $body:expr) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_abi_version() -> u32 {
            $crate::ABI_VERSION
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_abi_fingerprint() -> u64 {
            $crate::ABI_FINGERPRINT
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_create(
            host: *const $crate::HostVtable,
            snapshot: *const u8,
            snapshot_len: usize,
            error: *mut $crate::HostBuf,
        ) -> *mut core::ffi::c_void {
            $crate::abi::create(
                host,
                snapshot,
                snapshot_len,
                error,
                |$bridge, $app_bytes, $restored| $body,
            )
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_destroy(module: *mut core::ffi::c_void) {
            $crate::abi::destroy(module);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_initial_style(
            module: *mut core::ffi::c_void,
            out: *mut $crate::HostBuf,
        ) -> i32 {
            $crate::abi::initial_style(module, out)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_window_opened(
            module: *mut core::ffi::c_void,
            data: *const u8,
            len: usize,
            error: *mut $crate::HostBuf,
        ) -> i32 {
            $crate::abi::window_opened(module, data, len, error)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_window_closed(module: *mut core::ffi::c_void, window: u64) {
            $crate::abi::window_closed(module, window);
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_close_requested(
            module: *mut core::ffi::c_void,
            window: u64,
        ) -> i32 {
            $crate::abi::close_requested(module, window)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_update(
            module: *mut core::ffi::c_void,
            data: *const u8,
            len: usize,
            out: *mut $crate::HostBuf,
        ) -> i32 {
            $crate::abi::update(module, data, len, out)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_tick(
            module: *mut core::ffi::c_void,
            data: *const u8,
            len: usize,
            out: *mut $crate::HostBuf,
        ) -> i32 {
            $crate::abi::tick(module, data, len, out)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_frame(
            module: *mut core::ffi::c_void,
            window: u64,
            width: *mut u32,
            height: *mut u32,
            scale: *mut f32,
        ) -> *const u8 {
            $crate::abi::frame(module, window, width, height, scale)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_accessibility(
            module: *mut core::ffi::c_void,
            window: u64,
            out: *mut $crate::HostBuf,
        ) -> i32 {
            $crate::abi::accessibility(module, window, out)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_accessibility_action(
            module: *mut core::ffi::c_void,
            window: u64,
            data: *const u8,
            len: usize,
        ) -> i32 {
            $crate::abi::accessibility_action(module, window, data, len)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_save_state(
            module: *mut core::ffi::c_void,
            out: *mut $crate::HostBuf,
        ) -> i32 {
            $crate::abi::save_state(module, out)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn cpui_view_free(module: *mut core::ffi::c_void, buf: $crate::HostBuf) {
            $crate::abi::free_buffer(module, buf);
        }
    };
}

/// Returns the arguments passed after `--` to `cpui-dev`, for the hosted app.
///
/// The host writes them to `CPUI_DEV_ARGS` separated by unit separators; an app that runs both
/// standalone and under `cpui-dev` can fall back to its own `std::env::args()`.
///
/// # Examples
///
/// ```
/// // Under `cpui-dev -- --open notes.txt`, `cpui_view::args()` is ["--open", "notes.txt"].
/// let _args = cpui_view::args();
/// ```
pub fn args() -> Vec<String> {
    match std::env::var("CPUI_DEV_ARGS") {
        Ok(value) if !value.is_empty() => {
            parse_args_env(&value).into_iter().map(str::to_owned).collect()
        }
        _ => Vec::new(),
    }
}

/// Splits the host's encoded argument list.
pub(crate) fn parse_args_env(value: &str) -> Vec<&str> {
    value.split('\u{1f}').collect()
}

/// Declares the C ABI exports of a hot-swappable CPUI app.
///
/// `init` creates the app when no snapshot is available or `snapshot` fails to load; `options`
/// creates the main window options. `snapshot` may be:
/// - `serde`: save and restore the app state with serde and bincode (the app type must implement
///   `serde::Serialize` and `serde::Deserialize`);
/// - a type implementing [`Snapshot`]: use its `save` and `load`, including migrations;
/// - omitted: start fresh every reload while still restoring framework UI state.
///
/// The macro must be invoked at the crate root of the app's `cdylib`. All exports catch panics
/// inside the harness.
///
/// # Examples
///
/// ```ignore
/// cpui_view::cpui_hmr! {
///     app = Demo,
///     init = || Demo::default(),
///     options = || cpui::Options::new("Demo").size(640, 480),
///     snapshot = serde,
/// }
/// ```
#[macro_export]
macro_rules! cpui_hmr {
    (
        app = $app:ty,
        init = $init:expr,
        options = $options:expr,
        snapshot = serde $(,)?
    ) => {
        $crate::__cpui_hmr_impl!($app, $init, $options, [serde]);
    };
    (
        app = $app:ty,
        init = $init:expr,
        options = $options:expr,
        snapshot = custom $(,)?
    ) => {
        $crate::__cpui_hmr_impl!($app, $init, $options, [$app]);
    };
    (
        app = $app:ty,
        init = $init:expr,
        options = $options:expr,
        snapshot = $snap:ty $(,)?
    ) => {
        $crate::__cpui_hmr_impl!($app, $init, $options, [$snap]);
    };
    (
        app = $app:ty,
        init = $init:expr,
        options = $options:expr $(,)?
    ) => {
        $crate::__cpui_hmr_impl!($app, $init, $options, []);
    };
}

/// Alias of [`cpui_hmr!`] kept for existing modules.
#[macro_export]
macro_rules! export_app {
    ($($tokens:tt)*) => {
        $crate::cpui_hmr!($($tokens)*);
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __cpui_hmr_impl {
    ($app:ty, $init:expr, $options:expr, $mode:tt) => {
        #[doc(hidden)]
        mod __cpui_hmr_exports {
            #![allow(unsafe_code, missing_docs)]
            use super::*;
            use core::ffi::c_void;
            use $crate::Backend;
            use $crate::HostBuf;
            use $crate::HostVtable;
            use $crate::abi;

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_abi_version() -> u32 {
                $crate::ABI_VERSION
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_create(
                host: *const HostVtable,
                snapshot: *const u8,
                snapshot_len: usize,
                error: *mut HostBuf,
            ) -> *mut c_void {
                abi::create(
                    host,
                    snapshot,
                    snapshot_len,
                    error,
                    |bridge, app_bytes, restored| {
                        $crate::__cpui_hmr_guest!(
                            $app, $init, $options, $mode, bridge, app_bytes, restored
                        )
                    },
                )
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_destroy(module: *mut c_void) {
                abi::destroy(module);
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_initial_style(
                module: *mut c_void,
                out: *mut HostBuf,
            ) -> i32 {
                abi::initial_style(module, out)
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_window_opened(
                module: *mut c_void,
                data: *const u8,
                len: usize,
                error: *mut HostBuf,
            ) -> i32 {
                abi::window_opened(module, data, len, error)
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_window_closed(module: *mut c_void, window: u64) {
                abi::window_closed(module, window);
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_close_requested(module: *mut c_void, window: u64) -> i32 {
                abi::close_requested(module, window)
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_update(
                module: *mut c_void,
                data: *const u8,
                len: usize,
                out: *mut HostBuf,
            ) -> i32 {
                abi::update(module, data, len, out)
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_tick(
                module: *mut c_void,
                data: *const u8,
                len: usize,
                out: *mut HostBuf,
            ) -> i32 {
                abi::tick(module, data, len, out)
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_frame(
                module: *mut c_void,
                window: u64,
                width: *mut u32,
                height: *mut u32,
                scale: *mut f32,
            ) -> *const u8 {
                abi::frame(module, window, width, height, scale)
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_accessibility(
                module: *mut c_void,
                window: u64,
                out: *mut HostBuf,
            ) -> i32 {
                abi::accessibility(module, window, out)
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_accessibility_action(
                module: *mut c_void,
                window: u64,
                data: *const u8,
                len: usize,
            ) -> i32 {
                abi::accessibility_action(module, window, data, len)
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_save_state(module: *mut c_void, out: *mut HostBuf) -> i32 {
                abi::save_state(module, out)
            }

            #[unsafe(no_mangle)]
            pub extern "C" fn cpui_view_free(module: *mut c_void, buf: HostBuf) {
                abi::free_buffer(module, buf);
            }
        }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __cpui_hmr_guest {
    (
        $app:ty,
        $init:expr,
        $options:expr,
        [serde],
        $bridge:ident,
        $app_bytes:ident,
        $restored:ident
    ) => {{
        let app: $app = $crate::__private::load_serde_or_init($app_bytes, $init);
        let options = ($options)();
        let saved: fn(&$app) -> Vec<u8> = $crate::__private::save_serde::<$app>;
        let guest = $crate::Guest::new(options.clone(), app, saved, true, $bridge, $restored);
        Ok((options, Box::new(guest) as Box<dyn $crate::Backend>))
    }};
    (
        $app:ty,
        $init:expr,
        $options:expr,
        [$snap:ty],
        $bridge:ident,
        $app_bytes:ident,
        $restored:ident
    ) => {{
        let app: $app = $crate::load_or_init::<$snap>($app_bytes, $init);
        let options = ($options)();
        let saved: fn(&$app) -> Vec<u8> = |app| <$snap as $crate::Snapshot>::save(app);
        let guest = $crate::Guest::new(options.clone(), app, saved, true, $bridge, $restored);
        Ok((options, Box::new(guest) as Box<dyn $crate::Backend>))
    }};
    (
        $app:ty,
        $init:expr,
        $options:expr,
        [],
        $bridge:ident,
        $app_bytes:ident,
        $restored:ident
    ) => {{
        let _ = $app_bytes;
        let app: $app = ($init)();
        let options = ($options)();
        let saved: fn(&$app) -> Vec<u8> = |_| Vec::new();
        let guest = $crate::Guest::new(options.clone(), app, saved, false, $bridge, $restored);
        Ok((options, Box::new(guest) as Box<dyn $crate::Backend>))
    }};
}

#[cfg(test)]
mod tests {
    #[test]
    fn args_env_splits_at_unit_separators() {
        assert_eq!(super::parse_args_env("a\u{1f}b"), vec!["a", "b"]);
        assert_eq!(super::parse_args_env("one"), vec!["one"]);
    }
}
