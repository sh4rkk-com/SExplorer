use super::{path_key, path_within, same_path};
use crate::core::utils::files::{DropEffect, drop_effect, sources_outside};
use std::path::{Path, PathBuf};

#[test]
fn case_counts_and_trailing_slashes_do_not() {
    assert!(same_path(Path::new("/a/b/"), Path::new("/a/b")));
    assert!(!same_path(Path::new("/a/B"), Path::new("/a/b")));
    assert_eq!(path_key(Path::new("/")), "/");
    assert!(path_within(Path::new("/a/b"), Path::new("/")));
    assert!(path_within(Path::new("/a/b"), Path::new("/a")));
    assert!(!path_within(Path::new("/ab"), Path::new("/a")));
    assert!(!path_within(Path::new("/a"), Path::new("/a")));
}

#[test]
fn drops_follow_the_rules_of_explorer() {
    let dir = std::env::temp_dir().join(format!("sexplorer-drop-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("one/two")).unwrap();
    std::fs::create_dir_all(dir.join("other")).unwrap();
    let one = vec![dir.join("one")];
    let to = |target: &str, ctrl, shift| drop_effect(&one, &dir.join(target), ctrl, shift);
    assert_eq!(to("other", false, false), Some(DropEffect::Move));
    assert_eq!(to("other", true, false), Some(DropEffect::Copy));
    assert_eq!(to("one/two", true, false), None);
    assert_eq!(to("", false, false), None);
    assert_eq!(
        drop_effect(&one, Path::new("/proc"), false, false),
        Some(DropEffect::Copy)
    );
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(
        sources_outside(&["/x/a".into(), "/X/b".into()], Path::new("/x")),
        [PathBuf::from("/X/b")]
    );
}
