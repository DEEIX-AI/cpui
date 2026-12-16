//! Terminal output of the dev host, kept in one place so lines stay short and consistent.

use std::path::{Path, PathBuf};
use std::time::Duration;

const NAME: &str = "cpui-dev";

/// Prints the startup banner with the module and watched paths.
pub fn banner(package: Option<&str>, roots: &[PathBuf]) {
    eprintln!();
    eprintln!("  CPUI dev {}", env!("CARGO_PKG_VERSION"));
    eprintln!();
    eprintln!("  \u{27a4}  Module:    {}", package.unwrap_or("workspace"));
    for root in roots {
        eprintln!("  \u{27a4}  Watching:  {}", shown(root));
    }
    eprintln!();
}

/// A path with the platform's separators, however the command line wrote it.
fn shown(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) {
        text.replace('/', "\\")
    } else {
        text
    }
}

/// Prints a successful hot swap.
pub fn hmr(paths: &[PathBuf], elapsed: Duration) {
    eprintln!(
        "[{NAME}] hmr update  {}  ({:.2}s)",
        files(paths),
        elapsed.as_secs_f32()
    );
}

/// Prints a failed rebuild, with the compiler's diagnostics below it.
pub fn hmr_error(paths: &[PathBuf], elapsed: Duration, error: &str) {
    eprintln!(
        "[{NAME}] hmr error  {}  ({:.2}s)",
        files(paths),
        elapsed.as_secs_f32()
    );
    for line in error.lines() {
        eprintln!("           {line}");
    }
}

/// Prints a host error, indenting continuation lines.
pub fn error(message: &str) {
    let mut lines = message.lines();
    if let Some(first) = lines.next() {
        eprintln!("[{NAME}] error  {first}");
    }
    for line in lines {
        eprintln!("           {line}");
    }
}

/// Prints a host warning.
pub fn warning(message: &str) {
    eprintln!("[{NAME}] warn   {message}");
}

/// The first changed file, and how many more there are.
fn files(paths: &[PathBuf]) -> String {
    match paths {
        [] => "module".to_owned(),
        [one] => shown(one),
        [first, rest @ ..] => format!("{} (+{} more)", shown(first), rest.len()),
    }
}
