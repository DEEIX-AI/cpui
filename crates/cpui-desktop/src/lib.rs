//! What a desktop program gets from the system, for CPUI applications.
//!
//! [`SingleInstance`] keeps an application to one running process. A launch that finds another
//! one running hands it the working directory and arguments it was started with and exits, and
//! the one running learns of it through [`SingleInstance::activations`]: the way to open a file
//! in the window already there, or to bring that window forward.
//!
//! | Platform | How the running instance is found |
//! |---|---|
//! | macOS, Linux and BSD | A lock on a file and a Unix socket, in the user's own directory |
//! | Windows | A named pipe that other users cannot write to |
//! | Android, iOS, the web | Not needed: the system runs one instance, and [`SingleInstance::acquire`] always holds it |
//!
//! # Examples
//!
//! ```no_run
//! use cpui::{App, AppControl, Options, Ui, Window};
//! use cpui_desktop::{Acquired, SingleInstance};
//!
//! struct Notes {
//!     instance: SingleInstance,
//!     opened: Vec<String>,
//! }
//!
//! impl App for Notes {
//!     fn ui(&mut self, ui: &mut Ui<'_>) {
//!         for path in &self.opened {
//!             ui.text(path);
//!         }
//!     }
//!
//!     fn update(&mut self, app: &mut AppControl<'_>) {
//!         self.instance.wake_with(app.waker());
//!         for activation in self.instance.activations() {
//!             let paths = activation.args().iter().map(|arg| arg.to_string_lossy());
//!             self.opened.extend(paths.map(String::from));
//!             app.focus_window(Window::MAIN);
//!         }
//!     }
//! }
//!
//! fn main() -> Result<(), cpui::Error> {
//!     let instance = match SingleInstance::acquire("com.example.notes") {
//!         Ok(Acquired::Held(instance)) => instance,
//!         // Another instance runs and has the arguments: nothing left to do here.
//!         Ok(Acquired::Forwarded) => return Ok(()),
//!         Err(error) => panic!("cannot tell whether another instance runs: {error}"),
//!     };
//!     cpui::run(Options::new("Notes"), Notes { instance, opened: Vec::new() })
//! }
//! ```

// Where the system runs one instance of an application already, nothing is handed over, and the
// code that does it is not used.
#![cfg_attr(
    any(target_os = "android", target_os = "ios", not(any(unix, windows))),
    allow(dead_code)
)]

/// Compiles the code in the README and the desktop guide as doc tests.
#[cfg(doctest)]
mod guides {
    #[doc = include_str!("../README.md")]
    mod readme {}

    #[doc = include_str!("../../../docs/desktop.md")]
    mod desktop {}

    #[doc = include_str!("../../../docs/zh-CN/desktop.md")]
    mod desktop_zh {}
}

mod single_instance;

pub use single_instance::{Acquired, Activation, SingleInstance};

/// Why the system's help could not be had.
///
/// # Examples
///
/// ```no_run
/// use cpui_desktop::{Acquired, Error, SingleInstance};
///
/// match SingleInstance::acquire("com.example.notes") {
///     Ok(Acquired::Held(_)) => println!("first"),
///     Ok(Acquired::Forwarded) => println!("handed over to the running one"),
///     Err(Error::Unreachable) => eprintln!("the running instance does not answer"),
///     Err(error) => eprintln!("cannot tell: {error}"),
/// }
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// What finds the running instance cannot be used, with the reason: no directory to put a
    /// lock in, a pipe the system refused, or arguments too long to hand over.
    Unavailable(String),
    /// Another instance holds the name but did not take the arguments: it did not answer in
    /// time, or, on Windows, it runs elevated and this process does not.
    Unreachable,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unavailable(reason) => {
                write!(f, "cannot tell whether another instance runs: {reason}")
            }
            Error::Unreachable => f.write_str("the running instance did not take the arguments"),
        }
    }
}

impl std::error::Error for Error {}
