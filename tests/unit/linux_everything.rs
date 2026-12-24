#[path = "../common/mod.rs"]
mod common;

use super::index::{Found, Index, NONE, flag};
use super::query::Filter;
use super::{Engine, Options, Request, Results, SortBy, find_unless, scan};
use common::Scratch;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use std::time::{Duration, Instant};

fn entry(name: &str, folder: bool, size: u64, modified: i64) -> Found {
    Found {
        name: name.as_bytes().to_vec(),
        flags: if folder { flag::FOLDER } else { 0 },
        size,
        modified: Some(modified),
    }
}

fn sample() -> Index {
    let mut index = Index::default();
    let root = index.push(NONE, &entry("/", true, 0, 1)).unwrap();
    let home = index.push(root, &entry("Home", true, 0, 1)).unwrap();
    let music = index.push(home, &entry("Music", true, 0, 1)).unwrap();
    for (parent, name, size, time) in [
        (home, "Report 2024.PDF", 5_000, 1_700_000_000),
        (home, "report.txt", 0, 1_600_000_000),
        (music, "Größe.mp3", 4 << 20, 1_650_000_000),
        (music, "song.mp3", 9 << 20, 1_650_000_001),
        (root, "a:b", 7, 2),
    ] {
        index.push(parent, &entry(name, false, size, time)).unwrap();
    }
    index.complete = true;
    index.arrange();
    index
}

fn find(index: &Index, request: &Request) -> Results {
    find_unless(index, request, &|| false).unwrap()
}

fn ask(text: &str) -> Request {
    Request {
        text: text.into(),
        options: Options::default(),
        filter: Filter::Everything,
        sort: SortBy::Name,
        ascending: true,
    }
}

fn names(index: &Index, request: &Request) -> Vec<String> {
    let results = find(index, request);
    assert_eq!(results.error, None);
    results
        .ids
        .iter()
        .map(|id| String::from_utf8_lossy(index.entry(*id).name()).into_owned())
        .collect()
}

#[test]
fn the_search_language_finds_what_it_says() {
    let index = sample();
    let all = [
        ("report", vec!["Report 2024.PDF", "report.txt"]),
        ("report !pdf", vec!["report.txt"]),
        ("report 2024|txt", vec!["Report 2024.PDF", "report.txt"]),
        ("<song|größe> ext:mp3", vec!["Größe.mp3", "song.mp3"]),
        ("GRÖSSE", vec![]),
        ("GRÖßE", vec!["Größe.mp3"]),
        ("*.txt", vec!["report.txt"]),
        ("\"t 2024\"", vec!["Report 2024.PDF"]),
        ("ext:pdf;txt", vec!["Report 2024.PDF", "report.txt"]),
        ("size:>5mb", vec!["song.mp3"]),
        ("size:empty", vec!["report.txt"]),
        ("folder:mus", vec!["Music"]),
        ("music/", vec!["Größe.mp3", "song.mp3"]),
        ("regex:^r.*t$", vec!["report.txt"]),
        ("case:report", vec!["report.txt"]),
        ("ww:repor", vec![]),
        ("dm:2020", vec!["report.txt"]),
        ("dm:>2023-01-01", vec!["Report 2024.PDF"]),
        ("a:b", vec!["a:b"]),
        ("report !", vec!["Report 2024.PDF", "report.txt"]),
    ];
    for (text, expected) in all {
        assert_eq!(names(&index, &ask(text)), expected, "{text}");
    }
    assert_eq!(find(&index, &ask("")).ids.len(), index.len());
}

#[test]
fn half_typed_searches_never_fail_hard() {
    let index = sample();
    for text in [
        "<", ">", "|", "!", "\"", "size:", "size:>", "regex:(", "a|", "<<!", "dm:x",
    ] {
        let _ = find(&index, &ask(text));
    }
    assert!(find(&index, &ask("regex:(")).error.is_some());
    for text in ["<", "!", "path:", "< !", "case:!"] {
        let _ = find(&index, &ask(&text.repeat(50_000)));
    }
}

#[test]
fn sorts_by_every_column_both_ways() {
    let index = sample();
    let mut request = ask("ext:mp3;pdf");
    request.sort = SortBy::Size;
    request.ascending = false;
    assert_eq!(
        names(&index, &request),
        ["song.mp3", "Größe.mp3", "Report 2024.PDF"]
    );
    request.sort = SortBy::Modified;
    assert_eq!(names(&index, &request)[0], "Report 2024.PDF");
    request.sort = SortBy::Path;
    request.ascending = true;
    assert_eq!(names(&index, &request)[0], "Report 2024.PDF");
}

#[test]
fn removed_folders_take_their_contents_along_and_the_file_format_survives() {
    let mut index = sample();
    let music = index.find_path(Path::new("/Home/Music")).unwrap();
    assert_eq!(index.path(music), PathBuf::from("/Home/Music"));
    let added = index.add(music, &entry("new.mp3", false, 1, 1)).unwrap();
    assert_eq!(index.path(added), PathBuf::from("/Home/Music/new.mp3"));
    index.remove(music);
    assert!(names(&index, &ask("ext:mp3")).is_empty());
    let file = std::env::temp_dir().join(format!("sexplorer-index-{}", std::process::id()));
    index.save(&file).unwrap();
    let read = Index::load(&file).unwrap();
    assert_eq!(read.len(), index.living());
    assert_eq!(names(&read, &ask("report")).len(), 2);
    let bytes = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    assert!(Index::decode(&bytes[..bytes.len() - 1]).is_none());
    let mut broken = bytes;
    broken[60] ^= 0xff;
    let _ = Index::decode(&broken);
}

fn roots_of(dir: &Scratch) -> [scan::Root; 1] {
    [scan::Root {
        path: dir.0.clone(),
        tells_programs: true,
        is_silent: false,
    }]
}

fn scanned(dir: &Scratch) -> Index {
    scan::scan(
        &roots_of(dir),
        &Default::default(),
        &AtomicUsize::new(0),
        &|| false,
        &mut |_| {},
    )
}

/* An engine without its threads, holding what the folder has now. */
fn engine_on(dir: &Scratch) -> Engine {
    let engine = Engine::new(|| {});
    engine.replace_index(scanned(dir));
    engine
}

fn sorted_names(engine: &Engine) -> Vec<String> {
    let shared = engine.index();
    let index = shared.read().unwrap();
    names(&index, &ask("ext:txt"))
}

#[test]
fn a_scan_finds_every_file_once_and_follows_no_links() {
    let dir = Scratch::new("scan");
    dir.file("a/b/c/deep.txt", "123");
    std::os::unix::fs::symlink(&dir.0, dir.0.join("a/loop")).unwrap();
    let index = scanned(&dir);
    assert!(index.complete);
    assert_eq!(index.len(), 6);
    let deep = index.find_path(&dir.0.join("a/b/c/deep.txt")).unwrap();
    assert_eq!(index.entry(deep).size(), Some(3));
}

#[test]
fn names_that_start_alike_are_still_in_order() {
    let mut index = Index::default();
    let root = index.push(NONE, &entry("/", true, 0, 1)).unwrap();
    for name in [
        "Longname-b",
        "longname-A",
        "longname",
        "long",
        "longname-a1",
    ] {
        index.push(root, &entry(name, false, 0, 1)).unwrap();
    }
    let mut request = ask("long");
    let mut order = vec![
        "long",
        "longname",
        "longname-A",
        "longname-a1",
        "Longname-b",
    ];
    assert_eq!(names(&index, &request), order);
    request.ascending = false;
    order.reverse();
    assert_eq!(names(&index, &request), order);
}

#[test]
fn a_search_nobody_waits_for_gives_no_answer() {
    assert!(find_unless(&sample(), &ask("report"), &|| true).is_none());
}

#[test]
fn changes_made_while_it_was_closed_are_found() {
    let dir = Scratch::new("refresh");
    dir.file("keep/a.txt", "1");
    let old = dir.file("old/b.txt", "1");
    let engine = engine_on(&dir);
    {
        /* As if the last look was long ago, whatever the resolution of the clock. */
        let shared = engine.index();
        let mut index = shared.write().unwrap();
        for id in 0..index.len() as u32 {
            index.set_read_at(id, &entry("", true, 0, 1));
        }
    }
    std::fs::remove_file(old).unwrap();
    dir.file("new/deep/c.txt", "1");
    assert!(scan::refresh_all(
        &engine,
        &roots_of(&dir),
        &Default::default(),
        &mut None
    ));
    assert_eq!(sorted_names(&engine), ["a.txt", "c.txt"]);
    assert!(!scan::refresh_all(
        &engine,
        &roots_of(&dir),
        &Default::default(),
        &mut None
    ));
}

#[test]
fn changes_show_up_while_it_runs_also_in_new_folders() {
    let dir = Scratch::new("live");
    dir.file("a.txt", "1");
    let engine = engine_on(&dir);
    let mut watches = scan::watch(&engine);
    let mut wait_for = |expected: &[&str]| {
        let until = Instant::now() + Duration::from_secs(10);
        while sorted_names(&engine) != expected && Instant::now() < until {
            scan::apply_watched(
                &engine,
                &roots_of(&dir),
                &Default::default(),
                &mut watches,
                Duration::from_millis(50),
            );
        }
        assert_eq!(sorted_names(&engine), expected);
    };
    std::fs::create_dir(dir.0.join("sub")).unwrap();
    dir.file("sub/b.txt", "1");
    wait_for(&["a.txt", "b.txt"]);
    dir.file("sub/c.txt", "1");
    wait_for(&["a.txt", "b.txt", "c.txt"]);
    std::fs::rename(dir.0.join("sub/c.txt"), dir.0.join("d.txt")).unwrap();
    std::fs::remove_file(dir.0.join("a.txt")).unwrap();
    wait_for(&["b.txt", "d.txt"]);
}

#[test]
fn a_list_can_still_be_read_after_the_index_was_replaced() {
    let dir = Scratch::new("swap");
    dir.file("a.txt", "1");
    let engine = engine_on(&dir);
    let shared = engine.index();
    let id = shared
        .read()
        .unwrap()
        .find_path(&dir.0.join("a.txt"))
        .unwrap();
    engine.replace_index(Index::default());
    assert_eq!(shared.read().unwrap().path(id), dir.0.join("a.txt"));
    assert_eq!(engine.index().read().unwrap().len(), 0);
}

#[test]
fn typing_is_answered_at_once_and_other_changes_wait() {
    let dir = Scratch::new("calm");
    dir.file("a.txt", "1");
    dir.file("b.txt", "1");
    let engine = std::sync::Arc::new(engine_on(&dir));
    let search = std::sync::Arc::clone(&engine);
    std::thread::spawn(move || search.search_loop());
    let wait_for = |count: usize| {
        let began = Instant::now();
        while engine.results().ids.len() != count && began.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(engine.results().ids.len(), count);
        began.elapsed()
    };
    engine.search(ask("ext:txt"));
    wait_for(2);
    dir.file("c.txt", "1");
    engine.replace_index(scanned(&dir));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(engine.results().ids.len(), 2);
    engine.search(ask("c.txt"));
    assert!(wait_for(1) < super::CALM);
}

#[test]
fn a_change_in_the_same_second_as_the_scan_is_still_found() {
    let dir = Scratch::new("same-second");
    dir.file("sub/a.txt", "1");
    let engine = engine_on(&dir);
    dir.file("sub/b.txt", "1");
    /* The clock of some drives counts in whole seconds. */
    let folder = std::fs::File::open(dir.0.join("sub")).unwrap();
    let shared = engine.index();
    let read_at = {
        let index = shared.read().unwrap();
        let sub = index.find_path(&dir.0.join("sub")).unwrap();
        index.entry(sub).modified().unwrap()
    };
    let time = std::time::UNIX_EPOCH + Duration::from_secs(read_at as u64);
    folder
        .set_times(std::fs::FileTimes::new().set_modified(time))
        .unwrap();
    let check = || scan::refresh_all(&engine, &roots_of(&dir), &Default::default(), &mut None);
    assert!(check());
    assert_eq!(sorted_names(&engine), ["a.txt", "b.txt"]);
    assert!(!check(), "reading a folder again is no change in itself");
}

#[test]
fn moved_and_renamed_trees_are_followed_with_all_they_hold() {
    let dir = Scratch::new("trees");
    dir.file("one/deep/er/a.txt", "1");
    dir.file("two/b.txt", "1");
    let engine = engine_on(&dir);
    let mut watches = scan::watch(&engine);
    let mut settle = |expected: &[&str]| {
        let until = Instant::now() + Duration::from_secs(10);
        let paths = || {
            let shared = engine.index();
            let index = shared.read().unwrap();
            let found = find(&index, &ask("ext:txt"));
            let mut paths: Vec<PathBuf> = found.ids.iter().map(|id| index.path(*id)).collect();
            paths.sort();
            paths
        };
        let expected: Vec<PathBuf> = expected.iter().map(|path| dir.0.join(path)).collect();
        while paths() != expected && Instant::now() < until {
            scan::apply_watched(
                &engine,
                &roots_of(&dir),
                &Default::default(),
                &mut watches,
                Duration::from_millis(50),
            );
        }
        assert_eq!(paths(), expected);
    };
    std::fs::rename(dir.0.join("one/deep"), dir.0.join("two/moved")).unwrap();
    settle(&["two/b.txt", "two/moved/er/a.txt"]);
    /* The watches of a moved tree go on under its new place. */
    dir.file("two/moved/er/c.txt", "1");
    settle(&["two/b.txt", "two/moved/er/a.txt", "two/moved/er/c.txt"]);
    std::fs::rename(dir.0.join("two"), dir.0.join("three")).unwrap();
    dir.file("three/moved/er/d.txt", "1");
    settle(&[
        "three/b.txt",
        "three/moved/er/a.txt",
        "three/moved/er/c.txt",
        "three/moved/er/d.txt",
    ]);
    std::fs::remove_dir_all(dir.0.join("three/moved")).unwrap();
    settle(&["three/b.txt"]);
}

#[test]
fn files_that_come_and_go_do_not_fill_the_memory() {
    let dir = Scratch::new("tidy");
    dir.file("sub/kept.txt", "1");
    let engine = engine_on(&dir);
    let mut watches = scan::watch(&engine);
    {
        let shared = engine.index();
        let mut index = shared.write().unwrap();
        let sub = index.find_path(&dir.0.join("sub")).unwrap();
        for number in 0..30_000 {
            let id = index
                .add(sub, &entry(&format!("{number}.tmp"), false, 1, 1))
                .unwrap();
            index.remove(id);
        }
        assert!(index.is_wasteful());
    }
    scan::tidy_up(&engine, &mut watches);
    assert_eq!(engine.index().read().unwrap().len(), 3);
    /* What is watched has other numbers now. */
    dir.file("sub/new.txt", "1");
    let until = Instant::now() + Duration::from_secs(10);
    while sorted_names(&engine).len() < 2 && Instant::now() < until {
        scan::apply_watched(
            &engine,
            &roots_of(&dir),
            &Default::default(),
            &mut watches,
            Duration::from_millis(50),
        );
    }
    assert_eq!(sorted_names(&engine), ["kept.txt", "new.txt"]);
}

#[test]
fn nothing_is_searched_while_nobody_looks() {
    let engine = std::sync::Arc::new(Engine::new(|| {}));
    engine.replace_index(sample());
    let search = std::sync::Arc::clone(&engine);
    std::thread::spawn(move || search.search_loop());
    engine.set_in_view(false);
    engine.search(ask("ext:mp3"));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(engine.results().ids.len(), 0);
    engine.set_in_view(true);
    let until = Instant::now() + Duration::from_secs(10);
    while engine.results().ids.is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(engine.results().ids.len(), 2);
}

#[test]
fn a_share_that_does_not_answer_keeps_its_files() {
    let dir = Scratch::new("silent");
    dir.file("sub/a.txt", "1");
    let engine = engine_on(&dir);
    std::fs::remove_dir_all(dir.0.join("sub")).unwrap();
    let mut roots = roots_of(&dir);
    roots[0].is_silent = true;
    let check = |roots: &[scan::Root]| {
        scan::refresh_all(&engine, roots, &Default::default(), &mut None);
        sorted_names(&engine).len()
    };
    assert_eq!(check(&roots), 1);
    roots[0].is_silent = false;
    assert_eq!(check(&roots), 0);
}

#[test]
fn a_change_outside_the_list_draws_nothing() {
    use std::sync::Arc;
    use std::sync::atomic::Ordering::SeqCst;
    let told = Arc::new(AtomicUsize::new(0));
    let tell = Arc::clone(&told);
    let engine = Arc::new(Engine::new(move || {
        tell.fetch_add(1, SeqCst);
    }));
    engine.replace_index(sample());
    let search = Arc::clone(&engine);
    std::thread::spawn(move || search.search_loop());
    engine.search(ask("ext:mp3"));
    let settle = |times: usize| {
        let until = Instant::now() + super::CALM * 2;
        while told.load(SeqCst) < times && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(told.load(SeqCst), times);
    };
    settle(1);
    let change = |path: &str, date: i64| {
        let shared = engine.index();
        let mut index = shared.write().unwrap();
        let id = index.find_path(Path::new(path)).unwrap();
        index.update(id, &entry("", false, 9 << 20, date));
        drop(index);
        engine.index_changed();
    };
    change("/Home/report.txt", 5);
    std::thread::sleep(super::CALM + Duration::from_millis(500));
    settle(1);
    change("/Home/Music/song.mp3", 5);
    settle(2);
}
