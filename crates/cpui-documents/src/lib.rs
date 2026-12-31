//! Choose documents with the system picker. Android uses the Storage Access Framework.
//!
//! Keep the returned [`Request`] until [`Request::take`] gives a result. Access is scoped to
//! what the user selected. The provider may be remote, so do file I/O on a worker thread.
//! For desktop paths use [`cpui::Ui::show_file_dialog`] instead.

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
mod readme {}

use std::io::{self, Read, Write};
use std::sync::{Mutex, mpsc};

use cpui::{FileDialog, Waker};

#[cfg(target_os = "android")]
mod android;

/// A pending choice, owned by the caller that opened the picker.
///
/// # Examples
///
/// ```no_run
/// # use cpui::{FileDialog, Waker};
/// # let waker = Waker::new(|| {});
/// let request = cpui_documents::Request::show(FileDialog::open_folder(), waker);
/// ```
#[must_use]
#[derive(Debug)]
pub struct Request(mpsc::Receiver<Outcome>);

struct Pending {
    send: mpsc::Sender<Outcome>,
    waker: Waker,
}

// There is one activity result slot. Dropping a Request must not free it before its
// result arrives, or a delayed save destination could reach a different document.
static PENDING: Mutex<Option<Pending>> = Mutex::new(None);

fn complete(result: Outcome) {
    let pending = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(Pending { send, waker }) = pending
        && send.send(result).is_ok()
    {
        waker.wake();
    }
}

/// The result of a document picker.
///
/// # Examples
///
/// ```no_run
/// # use cpui_documents::{Request, Outcome};
/// # fn check(request: &Request) {
/// if let Some(Outcome::Chosen(files)) = request.take() {
///     for file in files {
///         println!("{:?}", file.display_name());
///     }
/// }
/// # }
/// ```
#[derive(Debug)]
#[non_exhaustive]
pub enum Outcome {
    /// The chosen documents, in selection order.
    Chosen(Vec<Document>),
    /// The user dismissed the picker.
    Cancelled,
    /// Another picker is open, the integration is absent, or the system could not deliver a choice.
    Unavailable,
}

impl Request {
    /// Shows a document picker and wakes the application when the choice is ready.
    ///
    /// Android supports all four [`FileDialog`] kinds. Its system picker controls the title
    /// and starting location. A desktop directory path cannot name an Android document tree.
    /// Other platforms return [`Outcome::Unavailable`].
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # use cpui::{FileDialog, Waker};
    /// # let waker = Waker::new(|| {});
    /// let dialog = FileDialog::open_files().filter("Images", &["png", "jpg"]);
    /// let request = cpui_documents::Request::show(dialog, waker);
    /// ```
    pub fn show(dialog: FileDialog, waker: Waker) -> Self {
        #[cfg(target_os = "android")]
        let launch = android::show;
        #[cfg(not(target_os = "android"))]
        let launch = |_: &FileDialog| false;
        Self::start(dialog, waker, launch)
    }

    fn start(dialog: FileDialog, waker: Waker, launch: impl FnOnce(&FileDialog) -> bool) -> Self {
        let (send, receive) = mpsc::channel();
        let mut slot = PENDING.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            drop(slot);
            let _ = send.send(Outcome::Unavailable);
            waker.wake();
        } else {
            *slot = Some(Pending { send, waker });
            drop(slot);
            if !launch(&dialog) {
                complete(Outcome::Unavailable);
            }
        }
        Self(receive)
    }

    /// Takes this request's result once, without waiting.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn check(request: &cpui_documents::Request) {
    /// if let Some(outcome) = request.take() {
    ///     println!("{outcome:?}");
    /// }
    /// # }
    /// ```
    pub fn take(&self) -> Option<Outcome> {
        self.0.try_recv().ok()
    }
}

/// A document or folder granted by the user for the current session.
///
/// # Examples
///
/// ```no_run
/// # fn describe(document: &cpui_documents::Document) {
/// if let Ok(name) = document.display_name() {
///     println!("{name}");
/// }
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct Document {
    uri: String,
    folder: bool,
    readable: bool,
    writable: bool,
}

impl Document {
    /// Returns the provider URI, for use with native document APIs.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn inspect(document: &cpui_documents::Document) {
    /// let uri = document.uri();
    /// # }
    /// ```
    pub fn uri(&self) -> &str {
        &self.uri
    }

    /// Returns whether the user picked a folder.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn check(document: &cpui_documents::Document) {
    /// if document.is_folder() {
    ///     println!("Selected a folder");
    /// }
    /// # }
    /// ```
    pub fn is_folder(&self) -> bool {
        self.folder
    }

    /// Asks the provider for a display name. Use it as a label only.
    ///
    /// # Errors
    ///
    /// Returns an error if the provider or name is unavailable.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn inspect(document: &cpui_documents::Document) -> std::io::Result<()> {
    /// let name = document.display_name()?;
    /// # Ok(()) }
    /// ```
    pub fn display_name(&self) -> io::Result<String> {
        #[cfg(target_os = "android")]
        return android::display_name(self);
        #[cfg(not(target_os = "android"))]
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Reads from the selected document. The stream may be non-seekable.
    /// A provider can still report an error at the end of a stream.
    ///
    /// # Errors
    ///
    /// Returns an error for folders, lost access or a failed read.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn read(document: &cpui_documents::Document) -> std::io::Result<()> {
    /// let text = document.read(|stream| std::io::read_to_string(stream))?;
    /// # Ok(()) }
    /// ```
    pub fn read<T>(&self, read: impl FnOnce(&mut dyn Read) -> io::Result<T>) -> io::Result<T> {
        self.file(false, |file| read(file))
    }

    /// Writes to the selected document, truncating it when opened. Return an error from the
    /// callback if the write failed so the provider can discard partial data. Some providers
    /// cannot roll back a write. Keep the original data until this method succeeds.
    ///
    /// # Errors
    ///
    /// Returns an error for folders, missing write access or a failed write.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn save(document: &cpui_documents::Document) -> std::io::Result<()> {
    /// document.write(|stream| stream.write_all(b"Notes"))?;
    /// # Ok(()) }
    /// ```
    pub fn write<T>(&self, write: impl FnOnce(&mut dyn Write) -> io::Result<T>) -> io::Result<T> {
        self.file(true, |file| write(file))
    }

    fn file<T>(
        &self,
        write: bool,
        use_file: impl FnOnce(&mut std::fs::File) -> io::Result<T>,
    ) -> io::Result<T> {
        if self.folder {
            return Err(io::ErrorKind::IsADirectory.into());
        }
        if (write && !self.writable) || (!write && !self.readable) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        #[cfg(target_os = "android")]
        return android::file(&self.uri, write, use_file);
        #[cfg(not(target_os = "android"))]
        {
            let _ = use_file;
            Err(io::ErrorKind::Unsupported.into())
        }
    }

    /// Creates a new document in a chosen folder. The provider chooses a unique name.
    ///
    /// # Errors
    ///
    /// Returns an error if this is not a folder or the provider refuses the operation.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// # fn create(folder: &cpui_documents::Document) -> std::io::Result<()> {
    /// let notes = folder.create_file("notes.txt", "text/plain")?;
    /// # Ok(()) }
    /// ```
    pub fn create_file(&self, name: &str, mime: &str) -> io::Result<Document> {
        if !self.folder {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        if !self.writable {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if matches!(name, "" | "." | "..")
            || name.contains(['/', '\\', '\0'])
            || matches!(mime, "" | "vnd.android.document/directory")
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        #[cfg(target_os = "android")]
        return android::create(self, name, mime);
        #[cfg(not(target_os = "android"))]
        Err(io::ErrorKind::Unsupported.into())
    }
}

#[cfg(test)]
mod tests;
