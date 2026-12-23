use super::*;

fn found(names: &[&str]) -> Vec<FileItem> {
    names
        .iter()
        .map(|name| FileItem {
            name: name.to_string(),
            path: PathBuf::from(name),
            ..Default::default()
        })
        .collect()
}

fn count(due: Option<Vec<FileItem>>) -> Option<usize> {
    due.map(|items| items.len())
}

#[test]
fn a_quickly_read_folder_is_shown_once_and_whole() {
    let mut arrivals = Arrivals::begin(false);
    let start = Instant::now();
    assert_eq!(
        count(arrivals.take_due(found(&["a", "b"]), false, start)),
        None
    );
    assert_eq!(
        count(arrivals.take_due(found(&["c"]), true, start)),
        Some(3)
    );
}

#[test]
fn a_slow_folder_grows_in_steps_rather_than_with_every_item() {
    let mut arrivals = Arrivals::begin(false);
    let start = Instant::now();
    let later = |ms: u64| start + Duration::from_millis(ms);
    assert_eq!(
        count(arrivals.take_due(found(&["a"]), false, later(50))),
        None
    );
    assert_eq!(
        count(arrivals.take_due(found(&["b"]), false, later(200))),
        Some(2)
    );
    assert_eq!(
        count(arrivals.take_due(found(&["c"]), false, later(220))),
        None
    );
    assert_eq!(
        count(arrivals.take_due(found(&["d"]), false, later(600))),
        Some(2)
    );
    assert_eq!(
        count(arrivals.take_due(Vec::new(), false, later(1200))),
        None
    );
    assert!(!arrivals.is_slow(start));
    assert!(arrivals.is_slow(later(1000)));
}

#[test]
fn a_list_that_replaces_another_waits_until_it_is_complete() {
    let mut arrivals = Arrivals::begin(true);
    let late = Instant::now() + Duration::from_secs(10);
    assert_eq!(
        count(arrivals.take_due(found(&["a", "b"]), false, late)),
        None
    );
    assert_eq!(count(arrivals.take_due(found(&["c"]), true, late)), Some(3));
}
