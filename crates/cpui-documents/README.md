# cpui-documents

The optional system document picker for CPUI. Android 8 and later use the Storage Access
Framework. The application gets a session-scoped handle and opens it when needed, including for
cloud documents. Desktop applications can keep using `Ui::show_file_dialog` for local paths.

Add `cpui-documents` alongside `cpui`, use `dev.cpui.CpuiActivity`, and include both crates'
`android/java` directories in the Android source set. See the [Android project](https://github.com/DEEIX-AI/cpui/tree/dev/tools/mobile-gallery/android).
No storage permission is needed.

```rust,no_run
use cpui::{App, FileDialog, Ui};
use cpui_documents::{Outcome, Request};

#[derive(Default)]
struct Editor {
    picker: Option<Request>,
}

impl App for Editor {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        if ui.button("Open").disabled(self.picker.is_some()).clicked() {
            let dialog = FileDialog::open_file().filter("Text", &["txt", "md"]);
            self.picker = Some(Request::show(dialog, ui.waker()));
        }
        if let Some(result) = self.picker.as_ref().and_then(Request::take) {
            self.picker = None;
            match result {
                Outcome::Chosen(files) => {
                    std::thread::spawn(move || {
                        for file in files {
                            let text = file.read(|stream| std::io::read_to_string(stream));
                            println!("{text:?}");
                        }
                    });
                }
                Outcome::Cancelled => {}
                _ => eprintln!("No picker available"),
            }
        }
    }
}
```

Use `FileDialog::open_files()` for multiple documents, `save_file().file_name("notes.txt")`
for a destination, or `open_folder()` for a tree. A folder can create a document with
`create_file("notes.txt", "text/plain")`. Call `file.write(|stream| stream.write_all(bytes))` to truncate and write it.
The stream stays open for the callback. Propagate errors to the caller and provider with `?`.
The provider controls names, file modes and seeking. Keep user data until writes have succeeded.
The picker uses MIME types and allows any type for unknown extensions. Android controls the
starting location and title. No data is copied to a cache or persisted across restarts.
