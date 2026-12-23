use super::{parse_copied, parse_uris, uri_of};
use std::path::{Path, PathBuf};

#[test]
fn odd_names_survive_the_way_over_the_clipboard() {
    for name in ["/a b/ü#1%.txt", "/tmp/new\nline", "/plain", "/q?x=1&y"] {
        let path = Path::new(name);
        assert_eq!(parse_uris(&uri_of(path)), [PathBuf::from(name)]);
    }
}

#[test]
fn all_forms_of_file_uris_are_read_and_others_ignored() {
    assert_eq!(
        parse_uris("# comment\r\nfile:///a\r\nfile://host/b\r\nfile:/c\r\nhttps://x/d\r\n"),
        [
            PathBuf::from("/a"),
            PathBuf::from("/b"),
            PathBuf::from("/c")
        ]
    );
}

#[test]
fn cut_and_copied_files_are_told_apart() {
    let files = || vec![PathBuf::from("/a b"), PathBuf::from("/c")];
    assert_eq!(
        parse_copied("cut\nfile:///a%20b\nfile:///c"),
        Some((files(), true))
    );
    assert_eq!(
        parse_copied("copy\nfile:///a%20b\nfile:///c"),
        Some((files(), false))
    );
}
