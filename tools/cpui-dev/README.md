# cpui-dev

`cpui-dev` is a development host for CPUI. It keeps one CPUI window and one host process alive while the app's UI code is rebuilt and swapped in process.

The host is a normal CPUI app: it owns the real windows through `cpui::run`, so input, IME, accessibility, clipboard, file dialogs, drag/drop, theming, tray, shortcuts, single-instance handling and notifications use the same platform layer as a non-hosted app. The app itself is compiled into a cdylib module, loaded into that process with `libloading`, and rendered to an `Offscreen` target. On every successful rebuild the host saves state, loads the new module, restores state, and unloads the old module without recreating the window.

The runtime is a **single application process**. There is no second app process, no local TCP/IPC transport, and no second window/event loop. `cargo` and `rustc` run as short-lived build subprocesses only while compiling; after the build they exit. The old two-process preview implementation is not part of this runtime.

## Quick start

When the `cpui-dev` binary is on `PATH`:

```sh
# From inside a package directory: use its default binary target
cpui-dev serve

# Choose the package, example or binary explicitly
cpui-dev serve -p my-app
cpui-dev serve --example gallery
cpui-dev serve --bin my-app
```

`serve` is optional, so `cpui-dev -p my-app` is equivalent. The native host has no web server; `serve` is just an alias for starting the same dev host, similar to `dx serve`.

Without `-p`, a bare command selects the package whose directory contains the current directory. `--example`/`--bin` also select the unique package containing that target, so pass `-p <package>` if several packages share a target name.

From this workspace without installing the binary, run it through Cargo:

```sh
cargo run -p cpui-dev -- serve -p cpui --example gallery
```

The gallery example is annotated with `#[cpui::hmr(snapshot = serde)]` on its `main`, so no metadata is needed, and its normal entry still works:

```sh
cargo run -p cpui --example gallery
```

A normal single-binary CPUI app needs no `src/lib.rs` and no extra crate layout. Put `#[cpui::hmr]` on its existing `main` and run:

```sh
cpui-dev serve -p my-app
```

See [CLI](#cli) for target selection, watch paths and arguments.

## Architecture

```text
cpui-dev process (single long-lived application process)
├─ CPUI host app (cpui::run)
│  ├─ winit window/event loop, window rendering, theme, title
│  ├─ platform services: IME, AccessKit, clipboard, file dialogs,
│  │  drag/drop, tray, global shortcuts, single instance, notifications
│  ├─ HostApp state: last frames, window commands, pending dialogs,
│  │  restored titles/theme, error overlay
│  ├─ watcher/build thread: OS file events -> cargo build cdylib -> queue copy
│  └─ libloading
│     └─ app module (cdylib, swapped in process)
│        └─ cpui-view guest harness
│           ├─ App (user state) + per-window Context + Offscreen target
│           ├─ protocol codec (bincode messages)
│           └─ C ABI exports + host service bridge
└─ temporary build artifacts under target/cpui-dev/<name> in the workspace
```

### Host process

The host lives in `tools/cpui-dev`:

- `main.rs` parses the CLI, prepares the generated shim, builds the initial module and starts the watcher.
- `host.rs` implements `HostApp`, the `cpui::App` passed to `cpui::run`. It owns the real windows and forwards window/platform requests. It also stores each window's latest `Bitmap`, keeps the last successful frame on errors, and reports build/module failures in the terminal, window title and a persistent danger toast.
- `module.rs` loads a cdylib with `libloading`, checks the ABI version, resolves the exported symbols, copies frames out of module memory immediately, and implements the host-side service bridge (clipboard reads plus desktop/notification services).
- `build.rs` runs `cargo build --message-format=json-render-diagnostics`, selects the resulting cdylib artifact, copies it to a unique versioned path so Windows never locks cargo's output, and watches source changes with OS file events on a background thread (with a polling fallback when the OS watcher is unavailable).
- `log.rs` prints colored `hmr update` / `hmr error` / warnings when stderr is a terminal; it honors `NO_COLOR`, `CLICOLOR=0` and `CLICOLOR_FORCE=1`, and leaves output plain when piped or redirected.
- `shim.rs` discovers the example or binary target from `cargo metadata`, generates the small cdylib wrapper crate under `target/cpui-dev/<name>/`, refreshes the copied target source tree before every build, and rewrites the build parameters to point at that shim.

The host owns all native resources and callbacks: window handles, winit event loop, IME state, AccessKit adapters, clipboard, dialogs, drag sessions, tray, global shortcuts, single-instance endpoint and notifications. A module never owns an OS callback or a long-lived thread. Cross-module work goes through the host bridge and is called on the host UI thread.

### Guest module

The app module is a cdylib built from the generated shim and `tools/cpui-view`:

- `Guest<A>` owns the app value `A`, one `Context` and one `Offscreen` target per open window, and the per-window frame buffer.
- The host sends window open/close notifications, host system state (size, scale, focus, dark mode, insets, monitors, window list) and the complete `InputState` batch as protocol messages.
- The guest applies input to the window `Context`, runs the CPUI app update/render path into the `Offscreen` target, and returns window commands plus theme appearance and accessibility data.
- After tick, pixels are converted to RGBA in the guest buffer. The host reads the frame pointer, copies it into a host `Bitmap`, and draws it in the host window. Pixels are never serialized into the bincode protocol.
- Multiple windows share the same `App` value but have separate `Context`/`Offscreen`/frame state, keyed by CPUI `Window`.

Every ABI entry point catches panics at the module boundary (`catch_unwind`) so Rust unwinding does not cross the C ABI. The module is built with the dev profile (`panic = "unwind"`); release `panic = "abort"` cannot be caught.

### ABI and protocol

The boundary is deliberately narrow:

- A versioned C ABI (`cpui_view` exports, currently `ABI_VERSION = 7`) exposes create/destroy, initial style, window open/close, update, tick, frame pointer, accessibility and state save/load. The host also checks a build-time fingerprint of `cpui-view`'s ABI, protocol and snapshot sources, so a module built from incompatible `cpui-view` sources is rejected even when the version constant was not bumped.
- Messages are plain data encoded with `bincode` + `serde`; Rust structs, trait objects, closures and winit types never cross the boundary.
- Buffers are allocated by the side that hands them out and freed via that side's free function.
- The frame export returns a pointer plus width, height and scale; the host copies it before the next module call.
- The host passes a small vtable for `wake`, service `call`, buffer `free` and hosted-waker registration. Wakers created in a hosted module are registered with the host and dispatch through host code instead of retaining module code pointers.

### Startup and hot-swap flow

1. **Prepare**: `cargo metadata` selects the package and target, validates the target source, generates `target/cpui-dev/<name>/` with a `[lib] crate-type = ["cdylib"]` wrapper, copies the target and its `#[path]`/`mod` files, and writes the shim manifest with the target's dependencies plus `cpui-view`/`cpui`.
2. **Initial build**: `cargo build` builds the generated shim in dev profile. The resulting library is copied to a unique path in the temp directory.
3. **Load**: the host checks the ABI version and fingerprint, calls the module factory with the host bridge and any saved snapshot, and reads the initial `Options` from the module to create the real host window.
4. **Watch**: the watcher listens for OS file events on source files, `#[path]`/`mod`/inline-module/`include!` files and the package manifest (plus any `--watch` paths), then debounces and diffs mtime/size stamps before rebuilding. It ignores `target`, VCS and `node_modules` events. If OS watching is unavailable it falls back to polling.
5. **Rebuild**: on changes it refreshes the shim's source copies from the live target tree (including new or deleted `#[path]`/`mod` files), then runs the same cargo build. A failed build is reported as `hmr error` with compiler diagnostics; the old module keeps rendering and the window stays open.
6. **Swap transaction**: on a successful build the host:
   1. asks the active module for a state snapshot;
   2. loads the new library copy and checks its ABI version and fingerprint;
   3. creates the new module in a staging service hub with the saved app/UI snapshot and current host state;
   4. preflights the new module by running `update` and one `tick` for each open window against the last host state;
   5. if loading, creation or preflight succeeds, destroys and unloads the old module so it releases its host services, commits the staging hub, installs the new module as active, and resets per-module window/frame, command and pending-dialog bookkeeping;
   6. if loading, creation or preflight fails, discards the new library and its staging services, returns any adopted single-instance endpoint to the old hub, and keeps the old module and its last frame, showing the error.

Window geometry, focus, IME state, clipboard contents and the host event loop stay across swaps. A module that opens a tray, shortcuts or notifications re-registers them on reload; a single-instance endpoint acquired again with the same id is handed over to the new module, and restored to the old module if the new module is rejected. Only the app module is replaced.

## State across reloads

Two independent layers survive a reload:

- **App state** is controlled by the `#[cpui::hmr]` `snapshot` option:
  - `snapshot = serde`: derive `serde::Serialize` and `serde::Deserialize` on the app and the harness saves/restores it with bincode. Transient fields can use `#[serde(skip)]`. Bincode is positional, so changing fields while keeping the same byte layout can restore wrong values; use a custom snapshot when the schema needs migrations.
  - `snapshot = custom`: use a hand-written `cpui_view::Snapshot` implementation, which can migrate older bytes.
  - omitted / `snapshot = none`: construct a fresh app on every reload.
- **Framework UI state** is `Context::snapshot()` / `Context::restore()` per window: focus, scroll offsets and measured list rows, toggles, open popups/menus/dialogs, text selection/caret/undo state, and the shared interface settings changed at runtime (light/dark themes, appearance, locale, zoom and text scale). Unknown IDs are dropped when restored. `Ui::local`, hover/pressed/drag/animation state and other transient state are not serialized.
- **Module statics** (`static`, `OnceLock`, thread-locals, task pools and other globals) are not captured automatically: each rebuilt module starts with fresh statics. Keep persistable values in the app value and include them in the app snapshot.

A snapshot failure (bad bytes, schema mismatch, `Snapshot::load` returning `Err`) is logged and falls back to `init()` for the app while the module still loads. The host treats snapshot bytes as opaque; app schema and migrations belong to the app.

## CLI

```text
cpui-dev [serve] [options]

Options:
  -p, --package <name>      Package with the app module
      --example <name>       Cargo example annotated with #[cpui::hmr]
      --bin <name>           Cargo binary annotated with #[cpui::hmr] (auto-selected when unique)
      --manifest-path <path> Cargo.toml of the app workspace
      --watch <path>         Extra file or directory to watch (repeatable)
      -- <args>...           Arguments for the app (read with `cpui_view::args()`)
  -h, --help                 Show this help
```

- The optional `serve` subcommand is just the native dev host; it does not start a server.
- Without `--example`/`--bin`, `cpui-dev` picks the package's single binary target (or the binary named after the package).
- Relative `--watch` paths are resolved from the current directory and its ancestors.
- Arguments after `--` are passed to the app through `cpui_view::args()`.

## Apps with `#[cpui::hmr]`

Annotate a binary or example's `main` (or any function containing a two-argument `cpui::run(options, app)` call):

```rust
#[cpui::hmr(snapshot = serde)]
fn main() -> Result<(), cpui::Error> {
    cpui::run(my_app::options(), my_app::MyApp::new())
}
```

`cpui::hmr` reads the `options` and `app` expressions from the `cpui::run(...)` call, so no metadata is needed. In a normal `cargo build`/`cargo run` the attribute leaves the function unchanged; the `cpui-dev` host compiles the generated shim with the `cpui-hmr-shim` feature enabled, which makes the macro export the module ABI.

The generated shim:

- refreshes the target and its `#[path]`/`mod`/inline-module/`include!` source files (parsed with `syn`) under `target/cpui-dev/<name>/src/include/` before every build, so edits/additions/deletions reach the running module;
- includes the entry file at the shim crate root, so `crate::` paths and sibling module paths keep working;
- normalizes leading inner doc comments/crate attributes so `include!` is valid;
- scans the copied sources for crate names and reuses the package's dependency declarations (path/version/features), and always provides `cpui`, `cpui-view` and `serde`.

Limits of the attribute path:

- the function must contain a two-argument `cpui::run(options, app)` call;
- the macro captures `(options, app)` by transforming the function body in the generated factory, so local `let` bindings, `?`, early returns and branches work for a no-argument, non-async main-style function;
- compiler diagnostics point at copies under `target/cpui-dev/...`;
- `cpui_view::cpui_hmr!` (alias: `cpui_view::export_app!`) remains available for custom manual module wrappers. The supported startup path is `--example <name>`/`--bin <name>` with a `#[cpui::hmr]` entry.

## Platform bridge

The module never owns an OS callback or window. `cpui-view` installs an in-process service bridge during module creation:

- **Window and system state**: all `Options` fields are forwarded when a window opens or is opened by the app; window commands (`FrameOutput`) are applied through the host's existing CPUI window layer; theme and appearance follow the guest.
- **Input**: full `Input` translation (pointer, buttons, scroll/touch/pinch, keys/shortcuts/text, IME preedit/commit and cursor, file drops, drag end, dialog results) crosses the ABI per window.
- **IME**: the host enables IME and places the candidate window from the guest's target; the guest clears composing text when its target changes.
- **Accessibility**: the host's `accesskit_winit` adapter publishes the guest `Context::accessibility()` tree serialized with serde/bincode and forwards `ActionRequest`s back to `Context::accessibility_action`.
- **Clipboard**: reads go through the host service bridge; writes go through the normal `FrameOutput` copy path.
- **File dialogs and drag/drop**: the guest requests them through its UI; the host owns the native dialog/drag session, maps dialog IDs back to the guest, and returns results in the next input batch. For drag out, the guest supplies the drag image and payload; the host shows the image beside the pointer.
- **Desktop services**: `cpui-desktop` (`Tray`, `GlobalShortcuts`, `SingleInstance`) and `cpui-notify` detect an installed service bridge and use a remote backend; the host owns the real objects (with a host-owned `Waker`) and forwards events per handle. Events are routed by handle id so multiple instances do not drain each other's queues. Releasing the guest handle releases the host object; a reloading module that acquires the same single-instance id adopts the existing endpoint.
- **Multi-window**: windows are keyed by `Window`; each has its own `Context`/off-screen target and snapshot keyed by the same window bits, while `App` is shared.

## Module rules and limits

- The module must be built with the dev profile (`panic = "unwind"`). Release `panic = "abort"` cannot be caught.
- The module must not register OS callbacks or keep long-lived background threads; platform work goes through the host bridge. Wakers obtained from `Ui`/`AppControl` and wakers created with `Waker::new(...)` in a hosted module are host-backed, so the waker object itself does not retain module code. A thread spawned by the module still executes module code (and service handles still contain module code), so all guest threads must finish before a swap: the old module library is unloaded when a swap succeeds.
- Only app code (and its `cpui::hmr` shim) is hot-swapped. Changes to the host (`tools/cpui-dev`) itself or host-facing platform code require restarting `cpui-dev`.
- The generated shim manifest and sources are regenerated before every rebuild, so dependency and feature changes in `Cargo.toml` are picked up without restarting `cpui-dev`.
- The generated shim inherits the package edition, feature definitions, workspace profile tables and normal dependency declarations; the package's default features are enabled alongside `cpui-hmr-shim`.
- `Ui::local` (`Box<dyn Any>`) is not serialized; hover/pressed/drag/animation state resets on reload. `Snapshot` covers app-owned values and `Context::snapshot/restore` covers stable UI state. The module's own global/static state also resets on reload; keep persistable state in the app value and serialize it.
- Raw native window handles (`Ui::window_handle`) are not available to a hosted guest; screen information comes from host state.
- Because this is a single process, a native crash, `panic = "abort"`, invalid FFI or memory corruption in a module can still take down the host. Ordinary panics at ABI boundaries are caught and reported, but process isolation is intentionally not provided.
- Process-isolated/TCP transport, subsecond patching and GPU view embedding are not part of this host; the protocol and ABI are kept transport-neutral for a future backend.
