#[path = "../common/mod.rs"]
mod common;

use super::{Engine, compress_to_zip, extract_archive, numbered_name, rename_item};
use crate::core::file_dialogs::{Answer, Choice, Operation, Question};
use common::Scratch;
use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::sync::Arc;

fn engine<R>(choice: Choice, run: impl FnOnce(&mut Engine) -> R) -> (R, u32) {
    let asked = Cell::new(0);
    let ask = |_: Question| {
        asked.set(asked.get() + 1);
        Answer::once(choice)
    };
    let operation = Operation::begin("test".into(), Arc::default());
    let result = run(&mut Engine::new(&operation, &ask, &|| {}));
    operation.end();
    (result, asked.get())
}

#[test]
fn copies_folders_with_links_and_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let s = Scratch::new("copy");
    let run = s.file("from/tree/run.sh", "x");
    fs::set_permissions(&run, fs::Permissions::from_mode(0o750)).unwrap();
    std::os::unix::fs::symlink("run.sh", s.0.join("from/tree/link")).unwrap();
    fs::create_dir(s.0.join("to")).unwrap();
    let (result, asked) = engine(Choice::Cancel, |e| {
        e.copy_into(&s.0.join("from/tree"), &s.0.join("to"))
    });
    result.unwrap();
    assert_eq!(asked, 0);
    assert_eq!(s.read("to/tree/run.sh"), "x");
    let mode = fs::metadata(s.0.join("to/tree/run.sh")).unwrap();
    assert_eq!(mode.permissions().mode() & 0o777, 0o750);
    assert_eq!(
        fs::read_link(s.0.join("to/tree/link")).unwrap(),
        Path::new("run.sh")
    );
}

#[test]
fn a_name_conflict_is_asked_about_and_the_answer_kept_to() {
    for (choice, expected, copies) in [
        (Choice::Skip, "old", 1),
        (Choice::Replace, "new", 1),
        (Choice::KeepBoth, "old", 2),
    ] {
        let s = Scratch::new(&format!("conflict-{choice:?}"));
        let source = s.file("from/a.txt", "new");
        s.file("to/a.txt", "old");
        let (result, asked) = engine(choice, |e| e.move_into(&source, &s.0.join("to")));
        result.unwrap();
        assert_eq!(asked, 1);
        assert_eq!(s.read("to/a.txt"), expected);
        assert_eq!(fs::read_dir(s.0.join("to")).unwrap().count(), copies);
        assert_eq!(source.exists(), choice == Choice::Skip);
    }
}

#[test]
fn a_folder_is_never_copied_or_moved_into_itself() {
    let s = Scratch::new("itself");
    s.file("dir/a", "1");
    let (result, _) = engine(Choice::Skip, |e| {
        let _ = e.copy_into(&s.0.join("dir"), &s.0.join("dir"));
        let _ = e.move_into(&s.0.join("dir"), &s.0.join("dir"));
    });
    let () = result;
    assert_eq!(s.read("dir/a"), "1");
    assert!(!s.0.join("dir/dir/dir").exists());
}

#[test]
fn deleting_a_link_leaves_what_it_points_to() {
    let s = Scratch::new("link");
    s.file("real/keep", "1");
    let link = s.0.join("link");
    std::os::unix::fs::symlink(s.0.join("real"), &link).unwrap();
    engine(Choice::Yes, |e| e.delete(&link)).0.unwrap();
    assert!(fs::symlink_metadata(&link).is_err());
    assert_eq!(s.read("real/keep"), "1");
}

#[test]
fn a_rename_never_replaces_another_file() {
    let s = Scratch::new("rename");
    let a = s.file("a", "a");
    s.file("b", "b");
    assert!(rename_item(&a, "b").is_err());
    assert_eq!((s.read("a"), s.read("b")), ("a".into(), "b".into()));
    rename_item(&a, "A").unwrap();
    assert_eq!(s.read("A"), "a");
}

#[test]
fn numbered_names_are_free_and_keep_the_extension() {
    let s = Scratch::new("number");
    let first = s.file("a.txt", "");
    let second = numbered_name(&first);
    assert!(!second.exists());
    assert_eq!(second.extension().unwrap(), "txt");
    fs::write(&second, "").unwrap();
    assert!(!numbered_name(&first).exists());
}

#[test]
fn a_zip_comes_out_as_it_went_in() {
    if crate::core::desktop_entries::find_program("zip").is_none()
        || crate::core::desktop_entries::find_program("unzip").is_none()
    {
        return;
    }
    let s = Scratch::new("zip");
    s.file("-odd name/ü.txt", "inside");
    let zip = compress_to_zip(&[s.0.join("-odd name")]).unwrap();
    fs::rename(s.0.join("-odd name"), s.0.join("before")).unwrap();
    extract_archive(&zip).unwrap();
    let mut found = Vec::new();
    let mut waiting = vec![s.0.clone()];
    while let Some(dir) = waiting.pop() {
        for entry in fs::read_dir(dir).unwrap().flatten() {
            if entry.path().is_dir() {
                waiting.push(entry.path());
            } else if entry.file_name() == "ü.txt" {
                found.push(fs::read_to_string(entry.path()).unwrap());
            }
        }
    }
    assert_eq!(found, ["inside", "inside"]);
}

#[test]
fn an_answer_for_all_is_asked_for_once() {
    let s = Scratch::new("for-all");
    let sources = ["a", "b", "c"].map(|name| {
        s.file(&format!("to/{name}"), "old");
        s.file(&format!("from/{name}"), "new")
    });
    let asked = Cell::new(0);
    let ask = |_: Question| {
        asked.set(asked.get() + 1);
        Answer {
            choice: Choice::Replace,
            for_all: true,
        }
    };
    let operation = Operation::begin("test".into(), Arc::default());
    let mut engine = Engine::new(&operation, &ask, &|| {});
    for source in &sources {
        engine.copy_into(source, &s.0.join("to")).unwrap();
    }
    operation.end();
    assert_eq!(asked.get(), 1);
    assert_eq!(
        ["to/a", "to/b", "to/c"].map(|name| s.read(name)),
        ["new"; 3]
    );
}

#[test]
fn cancelling_leaves_both_files_as_they_were() {
    let s = Scratch::new("cancel");
    let source = s.file("from/a.txt", "new");
    s.file("to/a.txt", "old");
    let (result, asked) = engine(Choice::Cancel, |e| e.move_into(&source, &s.0.join("to")));
    assert!(result.is_err());
    assert_eq!(asked, 1);
    assert_eq!(
        (s.read("from/a.txt"), s.read("to/a.txt")),
        ("new".into(), "old".into())
    );
    assert_eq!(fs::read_dir(s.0.join("to")).unwrap().count(), 1);
}
