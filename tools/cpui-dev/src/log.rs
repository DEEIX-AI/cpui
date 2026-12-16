//! Terminal output of the dev host, kept in one place so lines stay short and consistent.

use std::fmt::Display;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

const NAME: &str = "cpui-dev";

#[cfg(windows)]
fn enable_virtual_terminal() -> bool {
    #[allow(unsafe_code)]
    // SAFETY: queries and updates the current process's standard error console mode; handles are
    // not dereferenced.
    unsafe {
        use windows_sys::Win32::System::Console::{
            ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE,
            SetConsoleMode,
        };
        let handle = GetStdHandle(STD_ERROR_HANDLE);
        let mut mode = 0;
        GetConsoleMode(handle, &mut mode) != 0
            && SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
    }
}

fn colors_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| {
        if std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty()) {
            return false;
        }
        if std::env::var_os("CLICOLOR").is_some_and(|value| value == "0") {
            return false;
        }
        if std::env::var_os("CLICOLOR_FORCE").is_some_and(|value| value != "0") {
            return true;
        }
        if !std::io::stderr().is_terminal() {
            return false;
        }
        #[cfg(windows)]
        if !enable_virtual_terminal() {
            return false;
        }
        true
    })
}

fn paint(code: &str, text: impl Display) -> String {
    if colors_enabled() {
        format!("\x1b[{code}m{text}\x1b[0m")
    } else {
        text.to_string()
    }
}

/// Prints the startup banner with the module and watched paths.
pub fn banner(package: Option<&str>, roots: &[PathBuf]) {
    eprintln!();
    eprintln!(
        "  {} {}",
        paint("1;36", "CPUI dev"),
        paint("2", env!("CARGO_PKG_VERSION"))
    );
    eprintln!();
    eprintln!(
        "  {}  {}    {}",
        paint("36", "\u{27a4}"),
        paint("2", "Module:"),
        paint("1", package.unwrap_or("workspace"))
    );
    for root in roots {
        eprintln!(
            "  {}  {}  {}",
            paint("36", "\u{27a4}"),
            paint("2", "Watching:"),
            shown(root)
        );
    }
    eprintln!();
}

/// A path with the platform's separators, however the command line wrote it.
fn shown(path: &Path) -> String {
    let mut text = path.display().to_string();
    if cfg!(windows) {
        text = if let Some(rest) = text.strip_prefix("\\\\?\\UNC\\") {
            format!("\\\\{rest}")
        } else if let Some(rest) = text.strip_prefix("\\\\?\\") {
            rest.to_owned()
        } else {
            text
        };
        text = text.replace('/', "\\");
    }
    text
}

fn prefix() -> String {
    paint("2", format!("[{NAME}]"))
}

/// Prints a successful hot swap.
pub fn hmr(paths: &[PathBuf], elapsed: Duration) {
    eprintln!(
        "{} {}  {}  {}",
        prefix(),
        paint("1;32", "hmr update"),
        files(paths),
        paint("2", format!("({:.2}s)", elapsed.as_secs_f32()))
    );
}

/// Prints a failed rebuild, with the compiler's diagnostics below it.
pub fn hmr_error(paths: &[PathBuf], elapsed: Duration, error: &str) {
    eprintln!(
        "{} {}  {}  {}",
        prefix(),
        paint("1;31", "hmr error"),
        files(paths),
        paint("2", format!("({:.2}s)", elapsed.as_secs_f32()))
    );
    for line in error.lines() {
        eprintln!("           {line}");
    }
}

/// Prints a host error, indenting continuation lines.
pub fn error(message: &str) {
    let mut lines = message.lines();
    if let Some(first) = lines.next() {
        eprintln!("{} {}  {first}", prefix(), paint("1;31", "error"));
    }
    for line in lines {
        eprintln!("           {line}");
    }
}

/// Prints a host warning.
pub fn warning(message: &str) {
    eprintln!("{} {}   {message}", prefix(), paint("1;33", "warn"));
}

/// The first changed file, and how many more there are.
fn files(paths: &[PathBuf]) -> String {
    match paths {
        [] => "module".to_owned(),
        [one] => shown(one),
        [first, rest @ ..] => format!("{} (+{} more)", shown(first), rest.len()),
    }
}
