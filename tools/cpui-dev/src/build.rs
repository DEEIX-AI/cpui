//! Builds the app module and watches its sources.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

use notify::{RecursiveMode, Watcher as NotifyWatcher};

use crate::module::{BuiltModule, HostShared};

/// Paths needed to refresh the generated shim's copied sources before a build.
#[derive(Debug, Clone)]
pub struct ShimPaths {
    /// Directory the copied files are relative to.
    pub root_dir: PathBuf,
    /// Original entry source file.
    pub entry: PathBuf,
    /// Directory the shim's source files are copied into.
    pub include_dir: PathBuf,
    /// Generated crate root that includes the entry source.
    pub lib_rs: PathBuf,
}

/// The original CLI selection, kept so manifest changes can regenerate the shim.
#[derive(Debug, Clone)]
pub struct BuildRequest {
    pub package: Option<String>,
    pub manifest_path: Option<PathBuf>,
    pub watch: Vec<PathBuf>,
    pub cwd: PathBuf,
    pub example: Option<String>,
    pub bin: Option<String>,
}

/// Parameters for building the app's cdylib.
#[derive(Debug, Clone)]
pub struct BuildConfig {
    /// Cargo package to build.
    pub package: Option<String>,
    /// Optional manifest path.
    pub manifest_path: Option<PathBuf>,
    /// Directories to watch; empty means the manifest/current directory.
    pub watch: Vec<PathBuf>,
    /// Working directory cargo runs in, captured at startup.
    pub cwd: PathBuf,
    /// Optional Cargo example target selected with `--example`.
    pub example: Option<String>,
    /// Optional Cargo binary target selected with `--bin`.
    pub bin: Option<String>,
    /// Generated module name, for the startup banner.
    pub module_name: Option<String>,
    /// Cargo target directory, shared with the workspace when building a generated shim.
    pub target_dir: Option<PathBuf>,
    /// Paths passed explicitly with `--watch`, which watch every file under directory roots.
    pub explicit_watch: Vec<PathBuf>,
    /// Generated shim library target name, used to pick the right cdylib artifact.
    pub shim_lib: Option<String>,
    /// Set once `shim::prepare` has generated the shim, so builds refresh its copied sources.
    pub shim: Option<ShimPaths>,
    /// Original CLI request, used by `shim::refresh` before each rebuild.
    pub request: Option<BuildRequest>,
}

impl Default for BuildConfig {
    fn default() -> BuildConfig {
        BuildConfig {
            package: None,
            manifest_path: None,
            watch: Vec::new(),
            cwd: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            example: None,
            bin: None,
            module_name: None,
            target_dir: None,
            explicit_watch: Vec::new(),
            shim_lib: None,
            shim: None,
            request: None,
        }
    }
}

impl BuildConfig {
    /// Resolves relative `--watch` paths against the working directory, or the nearest ancestor
    /// that has them, so running from a crate subdirectory still watches the intended sources.
    pub fn resolve_watch(&mut self) -> Result<(), String> {
        let mut resolved = Vec::with_capacity(self.watch.len());
        for path in &self.watch {
            let direct = if path.is_absolute() {
                path.clone()
            } else {
                self.cwd.join(path)
            };
            if direct.exists() {
                resolved.push(direct);
                continue;
            }
            let found = (!path.is_absolute()).then(|| {
                self.cwd
                    .ancestors()
                    .skip(1)
                    .map(|ancestor| ancestor.join(path))
                    .find(|candidate| candidate.exists())
            });
            match found.flatten() {
                Some(candidate) => resolved.push(candidate),
                None => {
                    return Err(format!(
                        "watch path {} does not exist (from {})",
                        path.display(),
                        self.cwd.display()
                    ));
                }
            }
        }
        self.watch = resolved;
        Ok(())
    }
}

/// Runs `cargo build` and returns the cdylib artifact path.
pub fn build_cdylib(config: &BuildConfig) -> Result<PathBuf, String> {
    if let Some(shim) = &config.shim {
        crate::shim::sync_shim(shim)?;
    }
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command
        .current_dir(&config.cwd)
        .arg("build")
        .arg("--message-format=json-render-diagnostics");
    if let Some(target_dir) = &config.target_dir {
        command.env("CARGO_TARGET_DIR", target_dir);
    }
    if let Some(manifest) = &config.manifest_path {
        command.arg("--manifest-path").arg(manifest);
    }
    if let Some(package) = &config.package {
        command.arg("-p").arg(package);
    }
    let output = command.output().map_err(|error| format!("cannot run cargo: {error}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut artifact = None;
    for line in stdout.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if value.get("reason").and_then(|value| value.as_str()) != Some("compiler-artifact") {
            continue;
        }
        let is_cdylib = value
            .get("target")
            .and_then(|target| target.get("kind"))
            .and_then(|kind| kind.as_array())
            .is_some_and(|kind| kind.iter().any(|kind| kind.as_str() == Some("cdylib")));
        if !is_cdylib {
            continue;
        }
        if let Some(expected) = config.shim_lib.as_deref()
            && value
                .get("target")
                .and_then(|target| target.get("name"))
                .and_then(|name| name.as_str())
                != Some(expected)
        {
            continue;
        }
        let Some(filenames) = value.get("filenames").and_then(|value| value.as_array()) else {
            continue;
        };
        for filename in filenames {
            let Some(path) = filename.as_str().map(PathBuf::from) else {
                continue;
            };
            let is_library = path
                .extension()
                .and_then(|extension| extension.to_str())
                .is_some_and(|extension| matches!(extension, "dll" | "so" | "dylib"));
            if is_library {
                artifact = Some(path);
            }
        }
    }
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.trim().is_empty() {
            return Err(format!("cargo build failed ({})", output.status));
        }
        return Err(stderr.trim().to_owned());
    }
    artifact.ok_or_else(|| "cargo build produced no cdylib artifact".to_owned())
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    size: u64,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let metadata = std::fs::metadata(path).ok()?;
    Some(Stamp {
        modified: metadata.modified().ok(),
        size: metadata.len(),
    })
}

fn watched(path: &Path, explicit: bool) -> bool {
    if path.is_dir() {
        return false;
    }
    if explicit {
        return true;
    }
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("");
    if path.components().any(|component| {
        matches!(
            component.as_os_str().to_str(),
            Some("target" | ".git" | ".hg" | ".svn" | "node_modules")
        )
    }) {
        return false;
    }
    name == "Cargo.toml"
        || name == "Cargo.lock"
        || name == "rust-toolchain.toml"
        || path.extension().and_then(|extension| extension.to_str()) == Some("rs")
}

fn collect(path: &Path, explicit: bool, out: &mut BTreeMap<PathBuf, Stamp>) {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return;
    };
    if metadata.file_type().is_symlink() {
        return;
    }
    if metadata.is_dir() {
        let Ok(entries) = std::fs::read_dir(path) else {
            return;
        };
        for entry in entries.flatten() {
            let child = entry.path();
            if child.file_name().and_then(|name| name.to_str()).is_some_and(|name| {
                matches!(name, "target" | ".git" | ".hg" | ".svn" | "node_modules")
            }) {
                continue;
            }
            collect(&child, explicit, out);
        }
    } else if watched(path, explicit) {
        if let Some(stamp) = stamp(path) {
            out.insert(path.to_path_buf(), stamp);
        }
    }
}

fn stamps(roots: &[PathBuf], explicit_roots: &[PathBuf]) -> BTreeMap<PathBuf, Stamp> {
    let mut out = BTreeMap::new();
    for root in roots {
        let explicit = root.is_file() || explicit_roots.contains(root);
        collect(root, explicit, &mut out);
    }
    out
}

struct Watcher {
    roots: Vec<PathBuf>,
    explicit_roots: Vec<PathBuf>,
    last: BTreeMap<PathBuf, Stamp>,
}

impl Watcher {
    fn new(roots: Vec<PathBuf>, explicit_roots: Vec<PathBuf>) -> Watcher {
        let last = stamps(&roots, &explicit_roots);
        Watcher {
            roots,
            explicit_roots,
            last,
        }
    }

    fn changed(&mut self) -> Vec<PathBuf> {
        let now = stamps(&self.roots, &self.explicit_roots);
        let mut changed = Vec::new();
        for (path, stamp) in &now {
            if self.last.get(path) != Some(stamp) {
                changed.push(path.clone());
            }
        }
        for path in self.last.keys() {
            if !now.contains_key(path) {
                changed.push(path.clone());
            }
        }
        self.last = now;
        changed
    }
}

fn excluded_event_path(path: &Path) -> bool {
    path.components().any(|component| {
        matches!(
            component.as_os_str().to_str(),
            Some("target" | ".git" | ".hg" | ".svn" | "node_modules")
        )
    })
}

fn setup_os_watcher(roots: &[PathBuf], tx: mpsc::Sender<()>) -> Option<notify::RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        let Ok(event) = event else {
            return;
        };
        if !matches!(
            event.kind,
            notify::EventKind::Create(_)
                | notify::EventKind::Modify(_)
                | notify::EventKind::Remove(_)
                | notify::EventKind::Any
                | notify::EventKind::Other
        ) {
            return;
        }
        if event.paths.iter().all(|path| excluded_event_path(path)) {
            return;
        }
        let _ = tx.send(());
    })
    .ok()?;
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for root in roots {
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.clone());
        if root.is_dir() {
            if dirs.iter().any(|dir| root.starts_with(dir)) {
                continue;
            }
            dirs.retain(|dir| !dir.starts_with(&root));
            dirs.push(root);
        } else if root.is_file() {
            files.push(root);
        }
    }
    let mut ok = true;
    for dir in &dirs {
        if let Err(error) = watcher.watch(dir, RecursiveMode::Recursive) {
            crate::log::warning(&format!("cannot watch {}: {error}", dir.display()));
            ok = false;
        }
    }
    for file in files {
        if dirs.iter().any(|dir| file.starts_with(dir)) {
            continue;
        }
        if let Err(error) = watcher.watch(&file, RecursiveMode::NonRecursive) {
            crate::log::warning(&format!("cannot watch {}: {error}", file.display()));
            ok = false;
        }
    }
    ok.then_some(watcher)
}

/// Starts the watch/build thread. It queues new module artifacts on `shared` and wakes the host.
pub fn spawn_watcher(config: BuildConfig, shared: Arc<HostShared>) -> std::thread::JoinHandle<()> {
    let roots = watched_roots(&config);
    let explicit = config.explicit_watch.clone();
    let watcher = Watcher::new(roots.clone(), explicit);
    let banner_name = config.module_name.clone().or_else(|| config.package.clone());
    let (events, receiver) = mpsc::channel();
    let os_watcher = setup_os_watcher(&roots, events);
    if os_watcher.is_none() {
        crate::log::warning("OS file watcher unavailable; falling back to polling");
    }
    std::thread::Builder::new()
        .name("cpui-dev-watch".into())
        .spawn(move || {
            crate::log::banner(banner_name.as_deref(), &roots);
            let mut config = config;
            let mut watcher = watcher;
            let _os_watcher = os_watcher;
            let mut sequence = 1000u64;
            while !shared.is_stopped() {
                let triggered = if _os_watcher.is_some() {
                    match receiver.recv_timeout(Duration::from_millis(250)) {
                        Ok(()) => true,
                        Err(RecvTimeoutError::Timeout) => false,
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(200));
                    true
                };
                if shared.is_stopped() {
                    break;
                }
                if !triggered {
                    continue;
                }
                // Let editors finish writing; coalesce a burst of events.
                if _os_watcher.is_some() {
                    let deadline = Instant::now() + Duration::from_millis(500);
                    loop {
                        let now = Instant::now();
                        if now >= deadline {
                            break;
                        }
                        let wait = (deadline - now).min(Duration::from_millis(150));
                        match receiver.recv_timeout(wait) {
                            Ok(()) => continue,
                            Err(_) => break,
                        }
                    }
                } else {
                    std::thread::sleep(Duration::from_millis(150));
                }
                let mut changed = watcher.changed();
                if changed.is_empty() {
                    continue;
                }
                changed.sort();
                changed.dedup();
                // Shorter paths in the log when they are under the working directory.
                let changed: Vec<PathBuf> = changed
                    .into_iter()
                    .map(|path| {
                        path.strip_prefix(&config.cwd).map_or(path.clone(), Path::to_path_buf)
                    })
                    .collect();
                let started = Instant::now();
                let built = crate::shim::refresh(&mut config).and_then(|()| build_cdylib(&config));
                match built {
                    Ok(artifact) => {
                        sequence += 1;
                        match crate::module::copy_library(&artifact, sequence) {
                            Ok(copy) => {
                                shared.queue_artifact(BuiltModule {
                                    path: copy,
                                    changed,
                                    build: started.elapsed(),
                                });
                            }
                            Err(error) => {
                                crate::log::error(&error);
                                shared.set_error(Some(format!("module copy failed: {error}")));
                                shared.wake();
                            }
                        }
                    }
                    Err(error) => {
                        crate::log::hmr_error(&changed, started.elapsed(), &error);
                        let message = format!("build failed:\n{error}");
                        shared.set_error(Some(message));
                        shared.wake();
                    }
                }
            }
        })
        .expect("spawn watcher thread")
}

fn watched_roots(config: &BuildConfig) -> Vec<PathBuf> {
    if !config.watch.is_empty() {
        return config.watch.clone();
    }
    if let Some(manifest) = &config.manifest_path {
        if let Some(parent) = manifest.parent() {
            let parent = if parent.is_absolute() {
                parent.to_path_buf()
            } else {
                config.cwd.join(parent)
            };
            return vec![parent];
        }
    }
    vec![config.cwd.clone()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_watch_paths_resolve_from_subdirectories() {
        let root = std::env::temp_dir().join(format!("cpui-dev-watch-{}", std::process::id()));
        let src = root.join("src");
        let sub = root.join("tools").join("host");
        std::fs::create_dir_all(&src).expect("create src");
        std::fs::create_dir_all(&sub).expect("create sub");
        let mut config = BuildConfig {
            cwd: sub,
            watch: vec![PathBuf::from("src")],
            ..BuildConfig::default()
        };
        config.resolve_watch().expect("resolve");
        assert_eq!(config.watch, vec![src]);
        let _ = std::fs::remove_dir_all(root);
    }
}
