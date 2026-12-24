#[path = "../common/mod.rs"]
mod common;

use super::{
    Engine, compress_to_zip, copy_name_in, extract_archive, numbered_name, rename_item, rename_new,
};
use crate::core::file_dialogs::{Answer, Choice, Operation, Question};
use crate::core::undo::UndoOp;
use common::Scratch;
use std::cell::{Cell, RefCell};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

fn engine<R>(choice: Choice, run: impl FnOnce(&mut Engine) -> R) -> (R, u32) {
    let asked = Cell::new(0);
    let ask = |_: Question| {
        asked.set(asked.get() + 1);
        Answer::once(choice)
    };
    let operation = Operation::begin("test".into(), Arc::default());
    let mut engine = Engine::new(&operation, &ask, &|| {});
    let result = run(&mut engine);
    engine.finish().unwrap();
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

/* A folder on another file system than the scratch folder, where there is one. */
struct OtherDrive(PathBuf);

impl OtherDrive {
    fn new(name: &str) -> Option<Self> {
        let shared = Path::new("/dev/shm");
        let device = |path: &Path| fs::metadata(path).map(|m| m.dev()).ok();
        if device(shared)? == device(&std::env::temp_dir())? {
            return None;
        }
        let dir = shared.join(format!("sexplorer-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir(&dir).ok()?;
        Some(Self(dir))
    }
}

impl Drop for OtherDrive {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn set_attribute(path: &Path, name: &std::ffi::CStr, value: &[u8]) -> bool {
    let path = super::c_path(path).unwrap();
    super::sys::set_attribute(&path, name.as_ptr(), value.as_ptr().cast(), value.len()) == 0
}

fn attribute(path: &Path, name: &std::ffi::CStr) -> Vec<u8> {
    let path = super::c_path(path).unwrap();
    let mut value = vec![0u8; 256];
    let length =
        super::sys::get_attribute(&path, name.as_ptr(), value.as_mut_ptr().cast(), value.len());
    value.truncate(length.max(0) as usize);
    value
}

fn set_time(path: &Path, seconds: i64) {
    let path = super::c_path(path).unwrap();
    let time = libc::timespec {
        tv_sec: seconds,
        tv_nsec: 0,
    };
    unsafe {
        libc::utimensat(
            libc::AT_FDCWD,
            path.as_ptr(),
            [time, time].as_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    };
}

#[test]
fn a_long_name_can_be_replaced_copied_and_kept_twice() {
    let s = Scratch::new("long-names");
    let name = format!("{}.txt", "ü".repeat(125));
    assert_eq!(name.len(), 254);
    let source = s.file(&format!("from/{name}"), "new");
    s.file(&format!("to/{name}"), "old");
    engine(Choice::Replace, |e| e.copy_into(&source, &s.0.join("to")))
        .0
        .unwrap();
    assert_eq!(s.read(&format!("to/{name}")), "new");
    engine(Choice::KeepBoth, |e| e.copy_into(&source, &s.0.join("to")))
        .0
        .unwrap();
    engine(Choice::Cancel, |e| e.copy_into(&source, &s.0.join("from")))
        .0
        .unwrap();
    for dir in ["from", "to"] {
        let names = names_in(&s.0.join(dir));
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.iter().all(|name| name.ends_with(".txt")));
        assert!(!names.iter().any(|name| name.contains('\u{fffd}')));
    }
}

/* APFS and HFS+ only take names that are UTF-8, so macOS cannot have such files at all. */
#[test]
#[cfg(target_os = "linux")]
fn names_that_are_no_text_stay_as_they_are() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let s = Scratch::new("bytes");
    s.file("to/x", "");
    let name = OsStr::from_bytes(b"caf\xe9 \xff\n.txt");
    let source = s.0.join(name);
    fs::write(&source, "1").unwrap();
    fs::write(s.0.join("to").join(name), "2").unwrap();
    engine(Choice::KeepBoth, |e| e.copy_into(&source, &s.0.join("to")))
        .0
        .unwrap();
    let both =
        s.0.join("to")
            .join(OsStr::from_bytes(b"caf\xe9 \xff\n (2).txt"));
    assert_eq!(fs::read_to_string(both).unwrap(), "1");
    engine(Choice::Cancel, |e| e.copy_into(&source, &s.0))
        .0
        .unwrap();
    let copy = s.0.join(OsStr::from_bytes(b"caf\xe9 \xff\n - Copy.txt"));
    assert_eq!(fs::read_to_string(copy).unwrap(), "1");
}

#[test]
fn a_folder_with_a_dot_is_numbered_at_its_end() {
    let s = Scratch::new("number-folder");
    s.file("app-1.2/a", "");
    assert_eq!(numbered_name(&s.0.join("app-1.2")), s.0.join("app-1.2 (2)"));
}

#[test]
fn a_copy_name_taken_by_a_broken_link_is_not_free() {
    let s = Scratch::new("copy-broken");
    let source = s.file("a.txt", "1");
    symlink("/nowhere", s.0.join("a - Copy.txt")).unwrap();
    assert_eq!(copy_name_in(&s.0, &source), s.0.join("a - Copy (2).txt"));
}

#[test]
fn a_copy_keeps_dates_attributes_and_modes() {
    let s = Scratch::new("attributes");
    let file = s.file("from/tree/a", "x");
    s.file("to/other", "");
    let link = s.0.join("from/tree/link");
    symlink("nowhere", &link).unwrap();
    let kept = set_attribute(&file, c"user.sexplorer", b"tag");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o440)).unwrap();
    for path in [&file, &link, &s.0.join("from/tree")] {
        set_time(path, 1_000_000_000);
    }
    engine(Choice::Cancel, |e| {
        e.copy_into(&s.0.join("from/tree"), &s.0.join("to"))
    })
    .0
    .unwrap();
    for name in ["to/tree/a", "to/tree/link", "to/tree"] {
        let meta = fs::symlink_metadata(s.0.join(name)).unwrap();
        assert_eq!(meta.mtime(), 1_000_000_000, "{name}");
    }
    if kept {
        assert_eq!(attribute(&s.0.join("to/tree/a"), c"user.sexplorer"), b"tag");
    }
}

#[test]
fn holes_in_a_file_stay_holes() {
    let s = Scratch::new("sparse");
    s.file("to/x", "");
    let source = s.0.join("disk.img");
    let file = fs::File::create(&source).unwrap();
    file.set_len(300 << 20).unwrap();
    std::os::unix::fs::FileExt::write_all_at(&file, b"middle", 100 << 20).unwrap();
    std::os::unix::fs::FileExt::write_all_at(&file, b"end", 200 << 20).unwrap();
    drop(file);
    let mut dirs = vec![s.0.join("to")];
    let other = OtherDrive::new("sparse");
    dirs.extend(other.as_ref().map(|dir| dir.0.clone()));
    for dir in dirs {
        engine(Choice::Cancel, |e| e.copy_into(&source, &dir))
            .0
            .unwrap();
        let copy = fs::File::open(dir.join("disk.img")).unwrap();
        let meta = copy.metadata().unwrap();
        assert_eq!(meta.len(), 300 << 20);
        assert!(meta.blocks() * 512 < 1 << 20, "{} blocks", meta.blocks());
        let mut found = [0; 6];
        std::os::unix::fs::FileExt::read_exact_at(&copy, &mut found, 100 << 20).unwrap();
        assert_eq!(&found, b"middle");
        std::os::unix::fs::FileExt::read_exact_at(&copy, &mut found, 200 << 20).unwrap();
        assert_eq!(&found, b"end\0\0\0");
    }
}

#[test]
fn a_folder_is_not_merged_into_itself_through_a_link() {
    let s = Scratch::new("self-link");
    s.file("a/dir/sub/file", "1");
    fs::create_dir(s.0.join("b")).unwrap();
    fs::create_dir(s.0.join("c")).unwrap();
    fs::create_dir(s.0.join("a/empty")).unwrap();
    symlink(s.0.join("a/dir"), s.0.join("b/dir")).unwrap();
    symlink(s.0.join("a/dir/sub"), s.0.join("c/dir")).unwrap();
    symlink(s.0.join("a/empty"), s.0.join("b/empty")).unwrap();
    let (_, asked) = engine(Choice::Skip, |e| {
        for (from, to) in [("a/dir", "b"), ("a/dir", "c"), ("a/empty", "b")] {
            e.copy_into(&s.0.join(from), &s.0.join(to)).unwrap();
            e.move_into(&s.0.join(from), &s.0.join(to)).unwrap();
        }
    });
    assert_eq!(asked, 6);
    assert_eq!(s.read("a/dir/sub/file"), "1");
    assert_eq!(names_in(&s.0.join("a/dir")), ["sub"]);
    assert_eq!(names_in(&s.0.join("a/dir/sub")), ["file"]);
    assert!(s.0.join("a/empty").is_dir());
}

#[test]
fn a_move_to_another_drive_brings_everything_and_leaves_nothing() {
    let Some(other) = OtherDrive::new("move") else {
        return;
    };
    let s = Scratch::new("move-other");
    let file = s.file("tree/deep/a", "a");
    fs::hard_link(&file, s.0.join("tree/b")).unwrap();
    symlink("deep/a", s.0.join("tree/link")).unwrap();
    s.file("tree/locked/c", "c");
    let locked = s.0.join("tree/locked");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    engine(Choice::Skip, |e| e.move_into(&s.0.join("tree"), &other.0))
        .0
        .unwrap();
    let there = other.0.join("tree");
    assert_eq!(names_in(&there), ["b", "deep", "link", "locked"]);
    let inode = |name: &str| fs::metadata(there.join(name)).unwrap().ino();
    assert_eq!(inode("b"), inode("deep/a"));
    let mode = fs::metadata(there.join("locked")).unwrap().mode();
    assert_eq!(mode & 0o777, 0o555);
    fs::set_permissions(there.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(fs::read_to_string(there.join("locked/c")).unwrap(), "c");
    assert!(!s.0.join("tree").exists());
}

#[test]
fn a_locked_folder_can_be_moved_within_a_drive() {
    let s = Scratch::new("move-locked");
    s.file("from/locked/a", "a");
    fs::create_dir(s.0.join("to")).unwrap();
    let mode = fs::Permissions::from_mode;
    fs::set_permissions(s.0.join("from/locked"), mode(0o555)).unwrap();
    rename_new(&s.0.join("from/locked"), &s.0.join("to/locked")).unwrap();
    let now = fs::metadata(s.0.join("to/locked")).unwrap().mode() & 0o777;
    fs::set_permissions(s.0.join("to/locked"), mode(0o755)).unwrap();
    assert_eq!(now, 0o555);
    assert_eq!(s.read("to/locked/a"), "a");
}

#[test]
fn a_cancelled_copy_leaves_no_half_file_under_the_real_name() {
    let s = Scratch::new("half");
    let source = s.0.join("big");
    fs::write(&source, vec![7u8; 40 << 20]).unwrap();
    fs::create_dir(s.0.join("to")).unwrap();
    let mut dirs = vec![s.0.join("to")];
    let other = OtherDrive::new("half");
    dirs.extend(other.as_ref().map(|dir| dir.0.clone()));
    for dir in dirs {
        let operation = Operation::begin("test".into(), Arc::default());
        let seen = RefCell::new(Vec::new());
        let report = || {
            let done = operation.done_bytes.load(Ordering::Relaxed);
            if done > 0 {
                seen.borrow_mut().extend(names_in(&dir));
                operation.cancel.store(true, Ordering::Relaxed);
            }
        };
        let ask = |_: Question| Answer::once(Choice::Cancel);
        let mut engine = Engine::new(&operation, &ask, &report);
        engine.report_pause = Default::default();
        let result = engine.move_into(&source, &dir);
        engine.finish().unwrap();
        operation.end();
        if dir.starts_with(&s.0) {
            assert!(result.is_ok());
            fs::rename(dir.join("big"), &source).unwrap();
            let operation = Operation::begin("test".into(), Arc::default());
            let report = || {
                if operation.done_bytes.load(Ordering::Relaxed) > 0 {
                    operation.cancel.store(true, Ordering::Relaxed);
                }
            };
            let mut engine = Engine::new(&operation, &ask, &report);
            engine.report_pause = Default::default();
            let result = engine.copy_into(&source, &dir);
            operation.end();
            assert!(result.is_err());
        } else {
            assert!(result.is_err());
            assert!(!seen.borrow().iter().any(|name| name == "big"), "{seen:?}");
        }
        assert_eq!(names_in(&dir), Vec::<String>::new());
        assert_eq!(fs::metadata(&source).unwrap().len(), 40 << 20);
    }
}

#[test]
fn copies_are_private_until_they_are_complete() {
    let s = Scratch::new("private");
    let source = s.0.join("secret");
    fs::write(&source, vec![7u8; 20 << 20]).unwrap();
    fs::set_permissions(&source, fs::Permissions::from_mode(0o600)).unwrap();
    let to = s.0.join("to");
    fs::create_dir(&to).unwrap();
    let operation = Operation::begin("test".into(), Arc::default());
    let open_to_others = Cell::new(false);
    let report = || {
        for entry in fs::read_dir(&to).unwrap().flatten() {
            if let Ok(meta) = entry.metadata() {
                open_to_others.set(open_to_others.get() || meta.mode() & 0o077 != 0);
            }
        }
    };
    let ask = |_: Question| Answer::once(Choice::Cancel);
    let mut engine = Engine::new(&operation, &ask, &report);
    engine.report_pause = Default::default();
    engine.copy_into(&source, &to).unwrap();
    operation.end();
    assert!(!open_to_others.get());
}

fn record(run: impl FnOnce(&mut Engine)) -> UndoOp {
    let ask = |question: Question| match question {
        Question::Conflict { source, .. } if source.ends_with("replaced") => {
            Answer::once(Choice::Replace)
        }
        Question::Conflict { source, .. } if source.ends_with("both") => {
            Answer::once(Choice::KeepBoth)
        }
        _ => Answer::once(Choice::Skip),
    };
    let operation = Operation::begin("test".into(), Arc::default());
    let mut engine = Engine::new(&operation, &ask, &|| {});
    run(&mut engine);
    engine.finish().unwrap();
    operation.end();
    match (engine.created.is_empty(), engine.moved.is_empty()) {
        (false, true) => UndoOp::Created(engine.created),
        _ => UndoOp::Moved(engine.moved),
    }
}

/* What was in the target before is not part of an undo, whatever the user answered. */
#[test]
fn undo_takes_back_only_what_was_done() {
    let mut targets = vec![None];
    targets.extend(OtherDrive::new("undo").map(Some));
    for other in &targets {
        for moves in [true, false] {
            let s = Scratch::new("undo-merge");
            let from = s.0.join("from/dir");
            for name in ["new", "both", "replaced", "skipped", "sub/a", "sub/b"] {
                s.file(&format!("from/dir/{name}"), "from");
            }
            s.file("from/dir/fresh/deep/file", "from");
            let to = other
                .as_ref()
                .map_or(s.0.join("to"), |dir| dir.0.join("to"));
            for name in ["both", "replaced", "skipped", "sub/old", "own"] {
                let path = to.join("dir").join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, "to").unwrap();
            }
            let text = |path: PathBuf| fs::read_to_string(path).unwrap();
            let done = record(|e| {
                let result = if moves {
                    e.move_into(&from, &to)
                } else {
                    e.copy_into(&from, &to)
                };
                result.unwrap();
            });
            assert_eq!(text(to.join("dir/both (2)")), "from");
            assert_eq!(text(to.join("dir/fresh/deep/file")), "from");
            assert_eq!(text(to.join("dir/replaced")), "from");
            assert_eq!(text(to.join("dir/skipped")), "to");
            assert_eq!(from.join("new").exists(), !moves);
            assert_eq!(from.join("fresh").exists(), !moves);
            assert_eq!(text(from.join("skipped")), "from");
            if let UndoOp::Created(paths) = &done {
                let mut names: Vec<_> = paths
                    .iter()
                    .map(|path| path.strip_prefix(to.join("dir")).unwrap())
                    .collect();
                names.sort();
                let expected = ["both (2)", "fresh", "new", "sub/a", "sub/b"];
                assert_eq!(names, expected.map(Path::new));
            }
            record(|e| crate::core::undo::reverse(&done, e).unwrap());
            for name in ["both", "skipped", "sub/old", "own"] {
                assert_eq!(text(to.join("dir").join(name)), "to", "{name}");
            }
            let mut left = names_in(&to.join("dir"));
            left.retain(|name| name != "replaced");
            assert_eq!(left, ["both", "own", "skipped", "sub"]);
            for name in [
                "new",
                "both",
                "skipped",
                "sub/a",
                "sub/b",
                "fresh/deep/file",
            ] {
                assert_eq!(text(from.join(name)), "from", "{name}");
            }
            for item in crate::core::trash::list() {
                if item.original.starts_with(to.parent().unwrap()) {
                    engine(Choice::Skip, |e| e.delete(&item.stored)).0.unwrap();
                }
            }
            fs::remove_dir_all(&to).unwrap();
            common::remove_empty_bin(Path::new("/dev/shm"));
        }
    }
}

#[test]
fn a_file_changed_during_a_move_to_another_drive_is_not_taken_away() {
    let Some(other) = OtherDrive::new("changed") else {
        return;
    };
    let s = Scratch::new("changed");
    let (a, b) = (s.file("dir/a", "1"), s.file("dir/b", "1"));
    let (result, _) = engine(Choice::Skip, |e| {
        let result = e.move_into(&s.0.join("dir"), &other.0);
        fs::write(&a, "1 and more").unwrap();
        result
    });
    result.unwrap();
    assert_eq!(s.read("dir/a"), "1 and more");
    assert!(!b.exists());
    assert_eq!(names_in(&other.0.join("dir")), ["a", "b"]);
}

#[test]
fn a_folder_and_a_file_of_one_name_are_not_mixed_up() {
    let s = Scratch::new("kinds");
    s.file("from/x/inside", "folder");
    s.file("to/x", "file");
    s.file("from/y", "file");
    s.file("to/y/inside", "folder");
    for name in ["x", "y"] {
        for moves in [true, false] {
            let source = s.0.join("from").join(name);
            engine(Choice::Skip, |e| {
                if moves {
                    e.move_into(&source, &s.0.join("to"))
                } else {
                    e.copy_into(&source, &s.0.join("to"))
                }
            })
            .0
            .unwrap();
        }
    }
    assert_eq!(
        (s.read("to/x"), s.read("from/y")),
        ("file".into(), "file".into())
    );
    assert_eq!(s.read("from/x/inside"), "folder");
    assert_eq!(s.read("to/y/inside"), "folder");
}

#[test]
fn a_copy_through_another_way_to_the_same_folder_is_a_copy_beside_it() {
    let s = Scratch::new("alias");
    let file = s.file("real/a.txt", "1");
    symlink("real", s.0.join("alias")).unwrap();
    let (_, asked) = engine(Choice::Cancel, |e| {
        e.copy_into(&file, &s.0.join("alias")).unwrap();
        e.move_into(&file, &s.0.join("alias")).unwrap()
    });
    assert_eq!(asked, 0);
    assert_eq!(names_in(&s.0.join("real")), ["a - Copy.txt", "a.txt"]);
}

#[test]
fn a_deep_tree_is_copied_and_deleted() {
    let s = Scratch::new("deep");
    let mut dir = s.0.join("top");
    /* Close to the longest path the system takes: 4096 bytes on Linux, 1024 on macOS. */
    while dir.as_os_str().len() < libc::PATH_MAX as usize - 196 {
        dir.push("d");
    }
    fs::create_dir_all(&dir).unwrap();
    let (from, to) = (s.0.join("top"), s.0.join("to"));
    fs::create_dir(&to).unwrap();
    let (done, wait) = std::sync::mpsc::channel();
    super::spawn_worker(move || {
        engine(Choice::Cancel, |e| {
            e.copy_into(&from, &to).unwrap();
            e.delete(&from).unwrap();
        });
        done.send(()).unwrap();
    });
    wait.recv().unwrap();
    assert!(!s.0.join("top").exists());
    let copied = s.0.join("to").join(dir.strip_prefix(&s.0).unwrap());
    assert!(copied.is_dir());
}

#[test]
fn items_inside_of_chosen_folders_are_not_handled_twice() {
    let paths = |names: &[&str]| names.iter().map(PathBuf::from).collect::<Vec<_>>();
    assert_eq!(
        super::without_nested(paths(&["/a/b", "/a/b/c", "/a/bc", "/a/b", "/d"])),
        paths(&["/a/b", "/a/bc", "/d"])
    );
}

/* Only the check itself: a test must not depend on it to spare a real drive. */
#[test]
fn a_folder_with_a_drive_mounted_in_it_is_told_apart() {
    let s = Scratch::new("mounted");
    /* A place every system of its kind has a file system mounted on. */
    let kernel = if cfg!(target_os = "macos") {
        "dev"
    } else {
        "proc"
    };
    s.file(&format!("{kernel}/a"), "");
    let (_, _) = engine(Choice::Skip, |e| {
        assert!(e.refuse_mounted(&Path::new("/").join(kernel)).is_err());
        assert!(e.refuse_mounted(&s.0.join(kernel)).is_ok());
    });
}
