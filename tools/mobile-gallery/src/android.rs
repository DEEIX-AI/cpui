//! The System menu exercises Android integrations on the same gallery as the other hosts.

use std::io::{self, Read};
use std::sync::mpsc;

use cpui::{App, Bitmap, ClipboardImage, FileDialog, FileDialogKind, Frame, Rect, Ui};
use cpui_documents::{Document, Outcome, Request};
use cpui_notify::{Notification, Notifications};

use super::gallery::Gallery;

pub(super) struct Mobile {
    gallery: Gallery,
    notifications: Option<Result<Notifications, cpui_notify::Error>>,
    picker: Option<(Request, FileDialogKind)>,
    message: Option<mpsc::Receiver<io::Result<String>>>,
}

impl Mobile {
    pub(super) fn new() -> Self {
        Self {
            gallery: Gallery::new(),
            notifications: None,
            picker: None,
            message: None,
        }
    }
}

impl App for Mobile {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let center = self
            .notifications
            .get_or_insert_with(|| Notifications::new("CPUI Gallery", ui.waker()));
        if let Ok(center) = center {
            for key in center.clicked() {
                ui.toast(format_args!("Opened {key}"));
            }
        }
        if let Some((request, kind)) = &self.picker
            && let Some(outcome) = request.take()
        {
            let kind = *kind;
            self.picker = None;
            match outcome {
                Outcome::Chosen(files) => {
                    let waker = ui.waker();
                    let (tx, rx) = mpsc::channel();
                    self.message = Some(rx);
                    let note = match kind {
                        FileDialogKind::SaveFile | FileDialogKind::OpenFolder => {
                            self.gallery.note.clone()
                        }
                        _ => String::new(),
                    };
                    std::thread::spawn(move || {
                        let _ = tx.send(use_documents(files, kind, &note));
                        waker.wake();
                    });
                }
                Outcome::Cancelled => {}
                _ => {
                    ui.toast("Picker unavailable").danger();
                }
            }
        }
        if let Some(message) = self.message.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.message = None;
            match message {
                Ok(text) => {
                    ui.toast(text).success();
                }
                Err(error) => {
                    ui.toast(error).danger();
                }
            }
        }
        self.gallery.ui_with_menus(ui, |ui| {
            ui.menu("System").children(|ui| {
                let busy = self.picker.is_some() || self.message.is_some();
                for (label, make) in [
                    ("Open…", FileDialog::open_file as fn() -> FileDialog),
                    ("Open multiple…", FileDialog::open_files),
                    ("Save note…", FileDialog::save_file),
                    ("Save note in folder…", FileDialog::open_folder),
                ] {
                    if ui.menu_item(label).disabled(busy).clicked() {
                        let mut dialog = make();
                        let kind = dialog.kind;
                        if kind == FileDialogKind::SaveFile {
                            dialog = dialog.file_name("Note.txt").filter("Text", &["txt"]);
                        }
                        self.picker = Some((Request::show(dialog, ui.waker()), kind));
                    }
                }
                ui.menu_separator();
                if ui.menu_item("Copy swatch").clicked()
                    && let Some(swatch) = Bitmap::from_rgba(32, 32, [37, 99, 235, 255].repeat(1024))
                    && let Some(image) = ClipboardImage::from_bitmap(&swatch)
                {
                    ui.copy_image(image);
                }
                if ui.menu_item("Paste image").clicked() {
                    if let Some(image) = ui.clipboard_image() {
                        let (w, h) = image.size();
                        ui.toast(format_args!("Pasted {w} × {h} image"));
                    } else {
                        ui.toast("No image available");
                    }
                }
                ui.menu_separator();
                if ui.menu_item("Send notification").clicked() {
                    let note = Notification::new("CPUI Gallery")
                        .body("Open the gallery")
                        .show_in_front(true);
                    match center {
                        Ok(center) => {
                            if let Err(error) = center.send("gallery", note) {
                                ui.toast(error).danger();
                            }
                        }
                        Err(error) => {
                            ui.toast(error).danger();
                        }
                    }
                }
                if ui.menu_item("Remove notification").clicked()
                    && let Ok(center) = center
                {
                    center.remove("gallery");
                }
            });
        });
    }

    fn paint(&mut self, tag: u32, frame: &mut Frame<'_>, rect: Rect) {
        self.gallery.paint(tag, frame, rect);
    }
}

fn use_documents(files: Vec<Document>, kind: FileDialogKind, note: &str) -> io::Result<String> {
    match kind {
        FileDialogKind::OpenFile | FileDialogKind::OpenFiles => {
            // Sample a bounded prefix. A cloud document might be large or non-seekable.
            let mut bytes = 0;
            for file in &files {
                bytes += file.read(|stream| io::copy(&mut stream.take(4096), &mut io::sink()))?;
            }
            let noun = if files.len() == 1 { "file" } else { "files" };
            Ok(format!("Read {bytes} bytes from {} {noun}", files.len()))
        }
        FileDialogKind::SaveFile | FileDialogKind::OpenFolder => {
            let mut target = files.into_iter().next().ok_or(io::ErrorKind::NotFound)?;
            if target.is_folder() {
                target = target.create_file("Note.txt", "text/plain")?;
            }
            target.write(|stream| stream.write_all(note.as_bytes()))?;
            Ok(target
                .display_name()
                .map_or_else(|_| "Saved note".into(), |name| format!("Saved {name}")))
        }
        _ => Err(io::ErrorKind::Unsupported.into()),
    }
}
