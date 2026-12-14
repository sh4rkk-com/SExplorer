use super::*;

fn set(paths: &[&str]) -> HashSet<PathBuf> {
    paths.iter().map(PathBuf::from).collect()
}

#[test]
fn created_entries_are_only_new_paths() {
    let before = set(&["C:/d/a.txt", "C:/d/b.txt"]);
    let after = set(&["C:/d/a.txt", "C:/d/b.txt", "C:/d/a - Copy.txt"]);
    assert_eq!(
        created_entries(&after, &before),
        vec![PathBuf::from("C:/d/a - Copy.txt")]
    );
}

#[test]
fn replaced_or_skipped_files_are_never_recorded_as_created() {
    let before = set(&["C:/d/a.txt"]);
    let after = set(&["C:/d/a.txt"]);
    assert!(created_entries(&after, &before).is_empty());
}

#[test]
fn moved_pairs_need_source_gone_and_target_present() {
    let sources = vec![PathBuf::from("C:/src/a.txt"), PathBuf::from("C:/src/b.txt")];
    let present = set(&["C:/dst/a.txt", "C:/src/b.txt", "C:/dst/b.txt"]);
    let pairs = moved_pairs(&sources, Path::new("C:/dst"), |p| present.contains(p));
    assert_eq!(
        pairs,
        vec![(PathBuf::from("C:/src/a.txt"), PathBuf::from("C:/dst/a.txt"))]
    );
}

#[test]
fn recycled_paths_skip_items_that_survived() {
    let paths = vec![PathBuf::from("C:/d/a.txt"), PathBuf::from("C:/d/b.txt")];
    let present = set(&["C:/d/b.txt"]);
    assert_eq!(
        recycled_paths(&paths, &|p: &Path| present.contains(p)),
        vec![PathBuf::from("C:/d/a.txt")]
    );
}

#[test]
fn push_ignores_empty_records_and_caps_history() {
    let mut stack = Vec::new();
    push(&mut stack, UndoOp::Created(Vec::new()));
    push(
        &mut stack,
        UndoOp::Renamed {
            original: PathBuf::from("C:/a"),
            current: PathBuf::from("C:/a"),
        },
    );
    assert!(stack.is_empty());
    for i in 0..MAX_UNDO + 5 {
        push(
            &mut stack,
            UndoOp::Created(vec![PathBuf::from(format!("C:/{i}"))]),
        );
    }
    assert_eq!(stack.len(), MAX_UNDO);
    assert_eq!(stack[0], UndoOp::Created(vec![PathBuf::from("C:/5")]));
}

fn p(path: &str) -> PathBuf {
    PathBuf::from(path)
}

#[test]
fn undo_moves_the_step_to_redo_and_redo_moves_it_back() {
    let mut history = UndoHistory::default();
    history.record(UndoOp::Renamed {
        original: p("C:/d/a.txt"),
        current: p("C:/d/b.txt"),
    });
    let op = history.take_undo().unwrap();
    assert!(history.take_undo().is_none());
    /* The undo renamed b.txt back to a.txt. */
    let on_disk = set(&["C:/d/a.txt"]);
    history.finish(reversal_of(&op, |x| on_disk.contains(x)), false);
    let redo = history.take_redo().unwrap();
    assert_eq!(
        redo,
        UndoOp::Renamed {
            original: p("C:/d/b.txt"),
            current: p("C:/d/a.txt"),
        }
    );
    let on_disk = set(&["C:/d/b.txt"]);
    history.finish(reversal_of(&redo, |x| on_disk.contains(x)), true);
    assert_eq!(history.take_undo(), Some(op));
}

#[test]
fn a_new_operation_drops_the_redo_steps() {
    let mut history = UndoHistory::default();
    history.finish(UndoOp::Created(vec![p("C:/d/a.txt")]), false);
    history.record(UndoOp::Created(vec![p("C:/d/b.txt")]));
    assert!(history.take_redo().is_none());
}

#[test]
fn reversals_hold_only_what_actually_changed() {
    /* Undoing a copy recycled one of two copies: redo restores just that one. */
    let copies = UndoOp::Created(vec![p("C:/d/x.txt"), p("C:/d/y.txt")]);
    let on_disk = set(&["C:/d/y.txt"]);
    assert_eq!(
        reversal_of(&copies, |x| on_disk.contains(x)),
        UndoOp::Recycled(vec![p("C:/d/x.txt")])
    );
    /* Undoing a delete restored one item: redo recycles just that one. */
    let deleted = UndoOp::Recycled(vec![p("C:/d/x.txt"), p("C:/d/y.txt")]);
    let on_disk = set(&["C:/d/x.txt"]);
    assert_eq!(
        reversal_of(&deleted, |x| on_disk.contains(x)),
        UndoOp::Created(vec![p("C:/d/x.txt")])
    );
    /* Undoing a move brought back only a.txt: redo moves only a.txt again. */
    let moved = UndoOp::Moved(vec![
        (p("C:/src/a.txt"), p("C:/dst/a.txt")),
        (p("C:/src/b.txt"), p("C:/dst/b.txt")),
    ]);
    let on_disk = set(&["C:/src/a.txt", "C:/dst/b.txt"]);
    assert_eq!(
        reversal_of(&moved, |x| on_disk.contains(x)),
        UndoOp::Moved(vec![(p("C:/dst/a.txt"), p("C:/src/a.txt"))])
    );
}
