//! Runs a CPUI app module in a stable window and swaps it when its sources change.

#![allow(unsafe_code)] // setting the process environment before starting threads

use std::path::PathBuf;

use cpui_dev::build::{BuildConfig, build_cdylib, spawn_watcher};
use cpui_dev::host::run_initial;
use cpui_dev::module::HostShared;

fn main() {
    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("cpui-dev: {message}");
            eprintln!("Try `cpui-dev --help`.");
            std::process::exit(2);
        }
    };
    if args.help {
        print_help();
        return;
    }
    if let Err(error) = run(args.config, args.guest_args) {
        cpui_dev::log::error(&error);
        std::process::exit(1);
    }
}

fn run(mut config: BuildConfig, guest_args: Vec<String>) -> Result<(), String> {
    // SAFETY: called before any other thread is spawned and before the module is loaded.
    unsafe {
        std::env::set_var("CPUI_DEV", "1");
        if guest_args.is_empty() {
            std::env::remove_var("CPUI_DEV_ARGS");
        } else {
            std::env::set_var("CPUI_DEV_ARGS", guest_args.join("\u{1f}"));
        }
    }
    config.resolve_watch()?;
    cpui_dev::shim::prepare(&mut config)?;
    let shared = HostShared::new();
    let watcher = spawn_watcher(config.clone(), shared.clone());
    let artifact = match build_cdylib(&config) {
        Ok(artifact) => artifact,
        Err(error) => {
            shared.stop();
            let _ = watcher.join();
            return Err(error);
        }
    };
    let result = run_initial(&artifact, &[], shared.clone(), 1);
    shared.stop();
    let _ = watcher.join();
    let dir = std::env::temp_dir().join(format!("cpui-dev-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    result
}

struct Args {
    config: BuildConfig,
    guest_args: Vec<String>,
    help: bool,
}

impl Args {
    fn parse(args: impl Iterator<Item = String>) -> Result<Args, String> {
        let mut args = args.peekable();
        // `cpui-dev serve` reads like `dx serve`; the native host has no server, so it is the
        // same as running the host directly.
        if args.peek().is_some_and(|arg| arg == "serve") {
            args.next();
        }
        let mut config = BuildConfig::default();
        let mut guest_args = Vec::new();
        let mut help = false;
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "-h" | "--help" => help = true,
                "-p" | "--package" => {
                    config.package = Some(value(&mut args, &arg)?);
                }
                "--manifest-path" => {
                    config.manifest_path = Some(PathBuf::from(value(&mut args, &arg)?));
                }
                "--example" => {
                    config.example = Some(value(&mut args, &arg)?);
                }
                "--bin" => {
                    config.bin = Some(value(&mut args, &arg)?);
                }
                "--watch" => {
                    config.watch.push(PathBuf::from(value(&mut args, &arg)?));
                }
                "--" => {
                    guest_args.extend(args);
                    break;
                }
                other => return Err(format!("unknown argument `{other}`")),
            }
        }
        Ok(Args {
            config,
            guest_args,
            help,
        })
    }
}

fn value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next().ok_or_else(|| format!("`{flag}` needs a value"))
}

fn print_help() {
    println!(
        "cpui-dev: hot-swap a CPUI app module inside a window that stays open

Usage: cpui-dev [serve] [options]

The optional `serve` is the native equivalent of `dx serve`; it starts the dev host.

Options:
  -p, --package <name>      Package with the app module
      --example <name>       Cargo example annotated with #[cpui::hmr]
      --bin <name>           Cargo binary annotated with #[cpui::hmr] (auto-selected when unique)
      --manifest-path <path> Cargo.toml of the app workspace
      --watch <path>         Extra file or directory to watch (repeatable)
      -- <args>...           Arguments for the app (read with `cpui_view::args()`)
  -h, --help                 Show this help

An example or binary whose `main` is annotated with `#[cpui::hmr]` is compiled into
a generated cdylib shim with no config. For a normal single-binary package, just
run `cpui-dev serve -p <package>` (or `cpui-dev -p <package>`); use `--bin`/`--example`
to choose another target. cpui-dev generates a small cdylib shim under
target/cpui-dev/<name>, builds it, watches its sources, saves app and interface
state, and swaps the new module into the running window without restarting the
process. Build errors keep the previous module."
    );
}
