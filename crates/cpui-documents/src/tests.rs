use super::*;

fn document(uri: &str, writable: bool) -> Document {
    Document {
        uri: uri.into(),
        folder: false,
        readable: true,
        writable,
    }
}

#[test]
fn a_late_save_destination_never_reaches_another_request() {
    let save = || Request::start(FileDialog::save_file(), Waker::new(|| {}), |_| true);
    let choose = |uri| complete(Outcome::Chosen(vec![document(uri, true)]));
    drop(save());
    let busy = save();
    assert!(matches!(busy.take(), Some(Outcome::Unavailable)));
    choose("content://example/old");
    assert!(busy.take().is_none());

    let next = save();
    assert!(next.take().is_none());
    choose("content://example/new");
    let Some(Outcome::Chosen(files)) = next.take() else {
        panic!("missing destination")
    };
    assert_eq!(files[0].uri(), "content://example/new");
    assert!(next.take().is_none());
}

#[test]
fn a_read_only_grant_never_opens_a_target_for_truncation() {
    let file = document("content://example/read-only", false);
    let error = file.write(|stream| stream.write_all(b"replacement")).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    let tree = Document {
        folder: true,
        ..file
    };
    let error = tree.create_file("new.txt", "text/plain").unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
}
