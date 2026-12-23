#[path = "../common/mod.rs"]
mod common;

use super::{TrashedItem, forget, item_from_info, list, newest_for, original_name, recycle};
use crate::core::file_dialogs::{Answer, Choice, Operation, Question};
use crate::core::undo::{UndoOp, reverse};
use crate::core::utils::files::{Engine, Outcome};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::Scratch;

fn engine<R>(choice: Choice, run: impl FnOnce(&mut Engine) -> R) -> R {
    let ask = |_: Question| Answer::once(choice);
    let operation = Operation::begin("test".into(), Arc::default());
    let mut engine = Engine::new(&operation, &ask, &|| {});
    let result = run(&mut engine);
    engine.finish().unwrap();
    operation.end();
    result
}

fn restore(item: &TrashedItem, choice: Choice) -> Outcome {
    engine(choice, |e| e.restore(item)).unwrap()
}

#[test]
fn a_recycled_file_comes_back_with_its_contents() {
    let dir = Scratch::new("trash-back");
    let file = dir.0.join("ü 100% #1.txt");
    std::fs::write(&file, "text").unwrap();
    let item = recycle(&file).unwrap();
    assert!(!file.exists() && item.stored.exists());
    let read = item_from_info(&item.info).unwrap();
    assert_eq!(read.original, item.original);
    assert_eq!(restore(&item, Choice::Cancel), Outcome::Done);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "text");
    assert!(!item.info.exists());
}

#[test]
fn restoring_never_overwrites_a_newer_file_unasked() {
    let dir = Scratch::new("trash-newer");
    let file = dir.0.join("a.txt");
    std::fs::write(&file, "old").unwrap();
    let item = recycle(&file).unwrap();
    std::fs::write(&file, "new").unwrap();
    assert_eq!(restore(&item, Choice::Skip), Outcome::Kept);
    assert_eq!(dir.read("a.txt"), "new");
    assert!(item.stored.exists() && item.info.exists());
    assert_eq!(restore(&item, Choice::KeepBoth), Outcome::Done);
    assert_eq!(dir.read("a.txt"), "new");
    assert_eq!(dir.read("a (2).txt"), "old");
    assert!(!item.info.exists());
}

#[test]
fn files_of_one_name_are_kept_apart() {
    let dir = Scratch::new("trash-same");
    let file = dir.file("same.txt", "first");
    let first = recycle(&file).unwrap();
    dir.file("same.txt", "second");
    let second = recycle(&file).unwrap();
    assert_ne!(first.stored, second.stored);
    /* Both within one second, and still the last one is known. */
    assert_eq!(newest_for(&file).unwrap().stored, second.stored);
    restore(&first, Choice::Cancel);
    assert_eq!(dir.read("same.txt"), "first");
    std::fs::remove_file(&file).unwrap();
    assert_eq!(original_name(&second.stored).unwrap(), "same.txt");
    restore(&second, Choice::Cancel);
    assert_eq!(dir.read("same.txt"), "second");
}

#[test]
fn odd_and_very_long_names_can_be_recycled() {
    let dir = Scratch::new("trash-long");
    let long = "ü".repeat(127);
    let names: [&[u8]; 4] = [long.as_bytes(), b"-rf \xff\n", &[b'a'; 255], b" .trashinfo"];
    for name in names {
        let file = dir.0.join(std::ffi::OsStr::from_bytes(name));
        for text in ["1", "2"] {
            std::fs::write(&file, text).unwrap();
            recycle(&file).unwrap();
        }
        let item = newest_for(&file).unwrap();
        assert_eq!(item.original, file);
        restore(&item, Choice::Cancel);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "2");
        std::fs::remove_file(&file).unwrap();
        restore(&newest_for(&file).unwrap(), Choice::Cancel);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "1");
        assert!(newest_for(&file).is_none());
    }
}

#[test]
fn a_link_is_recycled_and_not_what_it_leads_to() {
    let dir = Scratch::new("trash-link");
    dir.file("real/a", "1");
    for target in ["real", "nowhere"] {
        let link = dir.0.join(format!("link to {target}"));
        symlink(target, &link).unwrap();
        let item = recycle(&link).unwrap();
        assert!(std::fs::symlink_metadata(&link).is_err());
        assert_eq!(dir.read("real/a"), "1");
        restore(&item, Choice::Cancel);
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new(target));
    }
}

#[test]
fn a_folder_reached_through_a_link_finds_its_items_again() {
    let dir = Scratch::new("trash-alias");
    dir.file("real/a", "1");
    symlink("real", dir.0.join("alias")).unwrap();
    let there = dir.0.join("alias/a");
    recycle(&dir.0.join("real/a")).unwrap();
    engine(Choice::Cancel, |e| {
        reverse(&UndoOp::Recycled(vec![there]), e)
    })
    .unwrap();
    assert_eq!(dir.read("real/a"), "1");
}

#[test]
fn another_drive_has_a_bin_of_its_own_that_is_listed() {
    let shared = Path::new("/dev/shm");
    let device = |path: &Path| {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(path).map(|meta| meta.dev()).ok()
    };
    if device(shared).is_none() || device(shared) == device(&std::env::temp_dir()) {
        return;
    }
    let had_bin = std::fs::read_dir(shared)
        .unwrap()
        .flatten()
        .any(|entry| entry.file_name().as_bytes().starts_with(b".Trash"));
    let file = shared.join(format!("sexplorer-test-{}.txt", std::process::id()));
    std::fs::write(&file, "x").unwrap();
    let item = recycle(&file).unwrap();
    assert!(item.stored.starts_with(shared));
    assert!(list().iter().any(|other| other.stored == item.stored));
    restore(&newest_for(&file).unwrap(), Choice::Cancel);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "x");
    std::fs::remove_file(&file).unwrap();
    if !had_bin {
        let bin = item.stored.parent().and_then(Path::parent).unwrap();
        for dir in [&bin.join("files"), &bin.join("info"), bin] {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

#[test]
fn what_has_no_record_is_listed_but_cannot_be_restored() {
    let dir = Scratch::new("trash-orphan");
    let item = recycle(&dir.file("orphan.txt", "1")).unwrap();
    std::fs::remove_file(&item.info).unwrap();
    let found = list();
    let found = found.iter().find(|i| i.stored == item.stored).unwrap();
    assert_eq!(
        found.original,
        PathBuf::from(item.stored.file_name().unwrap())
    );
    assert_eq!(restore(found, Choice::Skip), Outcome::Kept);
    std::fs::remove_file(&item.stored).unwrap();
    forget(&item.stored);
}
