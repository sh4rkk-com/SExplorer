#[path = "../common/mod.rs"]
mod common;

use super::{forget, item_from_info, recycle, restore};

use common::Scratch;

#[test]
fn a_recycled_file_comes_back_with_its_contents() {
    let dir = Scratch::new("trash-back");
    let file = dir.0.join("ü 100% #1.txt");
    std::fs::write(&file, "text").unwrap();
    let item = recycle(&file).unwrap();
    assert!(!file.exists() && item.stored.exists());
    let read = item_from_info(&item.info).unwrap();
    assert_eq!(read.original, item.original);
    assert_eq!(restore(&item).unwrap(), item.original);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "text");
    assert!(!item.info.exists());
}

#[test]
fn restoring_never_overwrites_a_newer_file() {
    let dir = Scratch::new("trash-newer");
    let file = dir.0.join("a.txt");
    std::fs::write(&file, "old").unwrap();
    let item = recycle(&file).unwrap();
    std::fs::write(&file, "new").unwrap();
    let _ = restore(&item);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
    if item.stored.exists() {
        std::fs::remove_file(&item.stored).unwrap();
        forget(&item.stored);
    }
}

#[test]
fn files_of_one_name_are_kept_apart() {
    let dir = Scratch::new("trash-same");
    let file = dir.file("same.txt", "first");
    let first = recycle(&file).unwrap();
    dir.file("same.txt", "second");
    let second = recycle(&file).unwrap();
    assert_ne!(first.stored, second.stored);
    restore(&first).unwrap();
    assert_eq!(dir.read("same.txt"), "first");
    std::fs::remove_file(&file).unwrap();
    restore(&second).unwrap();
    assert_eq!(dir.read("same.txt"), "second");
}
