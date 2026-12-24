use super::{Totals, count};
use std::sync::atomic::Ordering;

#[test]
fn several_items_count_the_folders_among_them() {
    let root = std::env::temp_dir().join(format!("sexplorer-count-{}", std::process::id()));
    std::fs::create_dir_all(root.join("a/inner")).unwrap();
    std::fs::write(root.join("a/inner/file"), "12345").unwrap();
    let counted = |single| {
        let totals = Totals::default();
        count(&root.join("a"), &totals, single);
        (
            totals.files.load(Ordering::Relaxed),
            totals.folders.load(Ordering::Relaxed),
            totals.bytes.load(Ordering::Relaxed),
        )
    };
    let (alone, among_others) = (counted(true), counted(false));
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(alone, (1, 1, 5));
    assert_eq!(among_others, (1, 2, 5));
}
