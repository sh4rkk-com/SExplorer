use super::{DropEffect, copy_name_with, drop_effect, sources_outside};
use std::path::{Path, PathBuf};

#[test]
fn copy_names_follow_explorer() {
    let none = |_: &str| false;
    assert_eq!(
        copy_name_with(Path::new("C:/a/photo.png"), false, none).unwrap(),
        "photo - Copy.png"
    );
    assert_eq!(
        copy_name_with(Path::new("C:/a/archive.tar.gz"), false, none).unwrap(),
        "archive.tar - Copy.gz"
    );
    assert_eq!(
        copy_name_with(Path::new("C:/a/Makefile"), false, none).unwrap(),
        "Makefile - Copy"
    );
    assert_eq!(
        copy_name_with(Path::new("C:/a/.gitignore"), false, none).unwrap(),
        ".gitignore - Copy"
    );
    assert_eq!(
        copy_name_with(Path::new("C:/a/v1.2"), true, none).unwrap(),
        "v1.2 - Copy"
    );
}

#[test]
fn copy_names_skip_taken_ones() {
    let taken = |name: &str| name == "photo - Copy.png" || name == "photo - Copy (2).png";
    assert_eq!(
        copy_name_with(Path::new("C:/a/photo.png"), false, taken).unwrap(),
        "photo - Copy (3).png"
    );
}

#[test]
fn drops_onto_own_folder_are_ignored() {
    let dir = Path::new("C:\\Users\\me\\Downloads");
    let sources = vec![
        PathBuf::from("C:\\Users\\me\\Downloads\\a.png"),
        PathBuf::from("c:\\users\\ME\\downloads\\b.png"),
        PathBuf::from("C:\\Users\\me\\Desktop\\c.png"),
        PathBuf::from("C:\\Users\\me\\Downloads"),
    ];
    assert_eq!(
        sources_outside(&sources, dir),
        vec![PathBuf::from("C:\\Users\\me\\Desktop\\c.png")]
    );
}

#[test]
fn drops_move_on_the_same_drive_and_copy_across_drives() {
    let a = vec![PathBuf::from("C:\\data\\a.txt")];
    assert_eq!(
        drop_effect(&a, Path::new("c:\\Other"), false, false),
        Some(DropEffect::Move)
    );
    assert_eq!(
        drop_effect(&a, Path::new("D:\\Backup"), false, false),
        Some(DropEffect::Copy)
    );
    let mixed = vec![
        PathBuf::from("C:\\data\\a.txt"),
        PathBuf::from("D:\\data\\b.txt"),
    ];
    assert_eq!(
        drop_effect(&mixed, Path::new("C:\\Other"), false, false),
        Some(DropEffect::Copy)
    );
}

#[test]
fn drop_modifier_keys_override_the_drive_rule() {
    let a = vec![PathBuf::from("C:\\data\\a.txt")];
    assert_eq!(
        drop_effect(&a, Path::new("C:\\Other"), true, false),
        Some(DropEffect::Copy)
    );
    assert_eq!(
        drop_effect(&a, Path::new("D:\\Backup"), false, true),
        Some(DropEffect::Move)
    );
    /* Ctrl copies even into the item's own folder, where Explorer makes "a - Copy.txt". */
    assert_eq!(
        drop_effect(&a, Path::new("C:\\data"), true, false),
        Some(DropEffect::Copy)
    );
}

#[test]
fn drops_that_do_nothing_are_refused() {
    let folder = vec![PathBuf::from("C:\\data\\photos")];
    assert_eq!(
        drop_effect(&folder, Path::new("C:\\data\\photos"), false, false),
        None
    );
    assert_eq!(
        drop_effect(&folder, Path::new("c:\\DATA\\photos\\2024"), true, false),
        None
    );
    assert_eq!(
        drop_effect(&folder, Path::new("C:\\data"), false, false),
        None
    );
    /* A sibling whose name only starts with the folder's name is a valid target. */
    assert_eq!(
        drop_effect(&folder, Path::new("C:\\data\\photos2"), false, false),
        Some(DropEffect::Move)
    );
    assert_eq!(drop_effect(&[], Path::new("C:\\data"), false, false), None);
}
