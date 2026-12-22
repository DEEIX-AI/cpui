//! macOS file dialogs: `NSOpenPanel` and `NSSavePanel`, run app-modal.
//!
//! winit forbids re-entry, so a one-shot run loop timer opens the dialog outside events.

use std::ffi::c_void;
use std::path::PathBuf;

use cidre::{cf, ns, objc, ut};

use crate::file_dialog::{FileDialog, FileDialogKind};
use crate::platform::Done;

struct Job {
    dialog: FileDialog,
    done: Done,
}

/// Opens `dialog` outside event handling and passes the result to `done`. Main thread only.
pub(crate) fn show(dialog: FileDialog, done: Done) {
    let job = Box::into_raw(Box::new(Job { dialog, done }));
    let mut context = cf::RunLoopTimerCtx {
        version: 0,
        info: job.cast(),
        retain: None,
        release: None,
        desc: None,
    };
    // SAFETY: the context is copied by the timer, which fires once: `run` takes back `job` and
    // frees it.
    let timer = unsafe {
        cf::RunLoopTimer::create_in(
            cf::abs_time_current(),
            0.0,
            cf::OptionFlags(0),
            0,
            run,
            &mut context,
            None,
        )
    };
    let Some(timer) = timer else {
        // SAFETY: no timer holds `job`, which is reclaimed here.
        let job = unsafe { Box::from_raw(job) };
        (job.done)(None);
        return;
    };
    // On the main thread; the loop retains the timer, so our reference is released.
    cf::RunLoop::main().add_timer(&timer, cf::RunLoopMode::default());
}

extern "C-unwind" fn run(_timer: &mut cf::RunLoopTimer, info: *mut c_void) {
    // SAFETY: `info` is the `Box<Job>` from `show`; the timer fires once, so it is reclaimed once.
    let job = unsafe { Box::from_raw(info.cast::<Job>()) };
    let paths = objc::ar_pool(|| present(&job.dialog));
    (job.done)(Some(paths.unwrap_or_default()));
}

fn path(url: &ns::Url) -> PathBuf {
    PathBuf::from(url.path().map(|path| path.to_string()).unwrap_or_default())
}

/// Runs the dialog, on the main thread; `None` if cancelled.
fn present(dialog: &FileDialog) -> Option<Vec<PathBuf>> {
    if dialog.kind == FileDialogKind::SaveFile {
        let mut panel = ns::SavePanel::save_panel();
        panel.set_can_create_directories(true);
        if let Some(name) = dialog.file_name.as_deref() {
            panel.set_name_field_string_value(&ns::String::with_str(name));
        }
        if !accepted(&mut panel, dialog) {
            return None;
        }
        return panel.url().map(|url| vec![path(&url)]);
    }
    let mut panel = ns::OpenPanel::open_panel();
    let folder = dialog.kind == FileDialogKind::OpenFolder;
    let many = dialog.kind == FileDialogKind::OpenFiles;
    panel.set_can_choose_files(!folder);
    panel.set_can_choose_directories(folder);
    panel.set_allows_multiple_selection(many);
    if !accepted(&mut panel, dialog) {
        return None;
    }
    let paths: Vec<PathBuf> = panel.urls().iter().map(path).collect();
    (!paths.is_empty()).then_some(paths)
}

/// Sets what both kinds of panel have and runs `panel`; whether the user accepted it.
fn accepted(panel: &mut ns::SavePanel, dialog: &FileDialog) -> bool {
    if let Some(title) = dialog.title.as_deref() {
        panel.set_message(Some(&ns::String::with_str(title)));
    }
    if let Some(directory) = dialog.directory.as_ref() {
        let url = ns::Url::with_fs_path_str(&directory.to_string_lossy(), true);
        panel.set_directory_url(Some(&url));
    }
    if !dialog.filters.is_empty() {
        let mut types = ns::ArrayMut::<ut::Type>::with_capacity(0);
        let extensions = dialog.filters.iter().flat_map(|f| &f.extensions);
        for kind in extensions.filter_map(|e| ut::Type::with_file_ext(&ns::String::with_str(e))) {
            types.push(&kind);
        }
        panel.set_allowed_content_types(&types);
    }
    panel.run_modal() == ns::ModalResponse::OK
}
