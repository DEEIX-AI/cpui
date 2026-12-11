//! File dialogs: requests leave in the frame output, results return in a later frame's input.

use std::path::PathBuf;

use cpui::{App, FileDialog, FileDialogKind, FileDialogOutcome, Rect, Ui};

use crate::common::sized;

#[derive(Default)]
struct Page {
    open: Rect,
    opened: Vec<PathBuf>,
    other: u32,
    /// How the dialogs that chose nothing closed.
    empty: Vec<FileDialogOutcome<'static>>,
}

impl App for Page {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let open = ui.button("打开").response();
        self.open = open.rect();
        if open.clicked() {
            let dialog = FileDialog::open_files().filter("文本", &["txt"]);
            ui.show_file_dialog("open", dialog);
        }
        if let Some(paths) = ui.file_dialog_result("open") {
            self.opened.extend_from_slice(paths);
        }
        match ui.file_dialog_outcome("open") {
            Some(FileDialogOutcome::Cancelled) => self.empty.push(FileDialogOutcome::Cancelled),
            Some(FileDialogOutcome::Unavailable) => self.empty.push(FileDialogOutcome::Unavailable),
            _ => {}
        }
        self.other += u32::from(ui.file_dialog_result("save").is_some());
    }
}

#[test]
fn a_click_requests_the_dialog_once_and_the_result_comes_back_by_key() {
    let mut d = sized(Page::default(), 300.0, 200.0);
    let at = (d.app.open.x + 4.0, d.app.open.y + 4.0);
    assert_eq!(d.press_at(at).file_dialog, None);
    let (id, dialog) = d.release_at(at).file_dialog.unwrap();
    assert_eq!(dialog.kind, FileDialogKind::OpenFiles);
    assert_eq!(dialog.filters[0].extensions, ["txt"]);
    // Linux dialogs have no titles of their own.
    let linux = cfg!(all(
        unix,
        not(any(target_vendor = "apple", target_os = "android"))
    ));
    assert_eq!(dialog.title.as_deref(), linux.then_some("Open File"));
    assert_eq!(d.frame().file_dialog, None);

    let paths = vec![PathBuf::from("/a.txt"), PathBuf::from("/b.txt")];
    d.ctx.input.file_dialog = Some((id, paths.clone()));
    d.frame();
    d.frame();
    assert_eq!(
        d.app.opened, paths,
        "the result goes only to the same key, and only once"
    );
    assert_eq!(d.app.other, 0);

    // A cancel comes with no paths, and a dialog the system could not show apart.
    d.ctx.input.file_dialog = Some((id, Vec::new()));
    d.frame();
    d.ctx.input.file_dialog_unavailable = Some(id);
    d.frame();
    assert_eq!(
        d.app.empty,
        [FileDialogOutcome::Cancelled, FileDialogOutcome::Unavailable]
    );
    assert_eq!(d.app.opened, paths);
}
