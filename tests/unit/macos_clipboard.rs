#[path = "../common/mod.rs"]
mod common;

use super::{
    ClipboardFileRead, clear_clipboard_files, copy_text_to_clipboard, is_clipboard_cut,
    read_clipboard_files, set_clipboard_files,
};
use common::Scratch;

fn files() -> Vec<std::path::PathBuf> {
    match read_clipboard_files() {
        ClipboardFileRead::Files(paths) => paths,
        _ => Vec::new(),
    }
}

/* One test, as they share the pasteboard. */
#[test]
fn files_go_over_the_pasteboard_copied_or_cut_and_text_is_no_file() {
    let s = Scratch::new("pasteboard");
    let a = s.file("a b ü.txt", "1");
    let b = s.file("sub/c#1.txt", "2");
    let both = vec![a.clone(), b.clone()];

    assert!(set_clipboard_files(None, &both, false));
    assert_eq!(files(), both);
    assert!(!is_clipboard_cut());

    assert!(set_clipboard_files(None, std::slice::from_ref(&a), true));
    assert_eq!(files(), std::slice::from_ref(&a));
    assert!(is_clipboard_cut());

    /* Copying again forgets the cut. */
    assert!(set_clipboard_files(None, std::slice::from_ref(&b), false));
    assert_eq!(files(), [b]);
    assert!(!is_clipboard_cut());

    assert!(copy_text_to_clipboard(None, "/not/a/file/url"));
    assert!(files().is_empty());

    assert!(set_clipboard_files(None, &[a], false));
    clear_clipboard_files(None);
    assert!(files().is_empty());
    assert!(!set_clipboard_files(None, &[], false));
}
