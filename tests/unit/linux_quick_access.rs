use super::parse_bookmark;
use std::path::PathBuf;

#[test]
fn bookmarks_carry_a_path_and_maybe_a_name() {
    assert_eq!(
        parse_bookmark("file:///home/me/My%20Films Films to watch"),
        Some((
            PathBuf::from("/home/me/My Films"),
            Some("Films to watch".into())
        ))
    );
    assert_eq!(
        parse_bookmark("file:///srv"),
        Some((PathBuf::from("/srv"), None))
    );
    assert_eq!(parse_bookmark("sftp://host/dir"), None);
}
