use super::*;

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// A save dialog pre-filled with a long name writes only the chosen path and one NUL; the tail of
/// the old name stays after it. It is one path, not a folder followed by a file name.
#[test]
fn a_single_path_stops_at_its_own_nul() {
    let mut buffer = utf16("111_58923412_上海某某科技电子普通发票.pdf");
    let chosen = utf16(r"D:\发票.pdf");
    buffer[..chosen.len()].copy_from_slice(&chosen);
    buffer[chosen.len()] = 0;
    assert_eq!(
        selected(&buffer, false, 3),
        vec![PathBuf::from(r"D:\发票.pdf")]
    );
}

/// With multiple selection enabled but only one file picked, Windows still writes one full path;
/// `nFileOffset` points after the separator, not after a NUL.
#[test]
fn one_file_of_a_multiple_selection_is_one_path() {
    let buffer = utf16("C:\\dir\\a.txt\0\0");
    assert_eq!(
        selected(&buffer, true, 7),
        vec![PathBuf::from(r"C:\dir\a.txt")]
    );
}

#[test]
fn a_multiple_selection_joins_every_name() {
    let buffer = utf16("C:\\dir\0a.txt\0b.txt\0\0");
    assert_eq!(
        selected(&buffer, true, 7),
        vec![
            PathBuf::from(r"C:\dir\a.txt"),
            PathBuf::from(r"C:\dir\b.txt")
        ]
    );
}
