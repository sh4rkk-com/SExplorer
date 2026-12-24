#[path = "../common/mod.rs"]
mod common;

use super::{DropEffect, copy_name_with, drop_effect, sources_outside};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[test]
fn copy_names_follow_explorer() {
    let none = |_: &OsStr| false;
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
    let taken = |name: &OsStr| name == "photo - Copy.png" || name == "photo - Copy (2).png";
    assert_eq!(
        copy_name_with(Path::new("C:/a/photo.png"), false, taken).unwrap(),
        "photo - Copy (3).png"
    );
}

#[test]
fn drops_onto_own_folder_are_ignored() {
    let dir = &common::local_path("C:\\Users\\me\\Downloads");
    let sources = vec![
        common::local_path("C:\\Users\\me\\Downloads\\a.png"),
        common::retyped("C:\\Users\\me\\Downloads").join("b.png"),
        common::local_path("C:\\Users\\me\\Desktop\\c.png"),
        common::local_path("C:\\Users\\me\\Downloads"),
    ];
    assert_eq!(
        sources_outside(&sources, dir),
        vec![common::local_path("C:\\Users\\me\\Desktop\\c.png")]
    );
}

#[cfg(windows)]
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
    let dir = common::Scratch::new("drops");
    dir.file("data/photos/2024/a.png", "");
    dir.file("data/photos2/b.png", "");
    let at = |name: &str| dir.0.join(name.replace('/', std::path::MAIN_SEPARATOR_STR));
    let folder = vec![at("data").join("photos")];
    let effect = |target: &str, ctrl: bool| drop_effect(&folder, &at(target), ctrl, false);
    assert_eq!(effect("data/photos", false), None);
    assert_eq!(effect("data/photos/2024", true), None);
    assert_eq!(effect("data", false), None);
    /* A sibling whose name only starts with the folder's name is a valid target. */
    assert_eq!(effect("data/photos2", false), Some(DropEffect::Move));
    assert_eq!(effect("data/photos2", true), Some(DropEffect::Copy));
    assert_eq!(drop_effect(&[], &at("data"), false, false), None);
}
