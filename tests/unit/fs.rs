#[path = "../common/mod.rs"]
mod common;

use super::*;
use common::Scratch;
use std::time::{Duration, Instant};

/* Waits for the first word of a change; None when all stays quiet for this long. */
fn hears(events: &crossbeam_channel::Receiver<()>, wait: u64) -> Option<()> {
    events.recv_timeout(Duration::from_millis(wait)).ok()
}

#[test]
fn reading_a_watched_folder_is_no_change() {
    let s = Scratch::new("watch-reading");
    s.file("sub/file.txt", "x");
    s.file("file.txt", "x");
    let (sender, events) = crossbeam_channel::unbounded();
    let _watcher = watch_directory(&s.0, sender, || {}).unwrap();
    for _ in 0..3 {
        assert_eq!(std::fs::read_dir(&s.0).unwrap().count(), 2);
        assert_eq!(std::fs::read_dir(s.0.join("sub")).unwrap().count(), 1);
        assert_eq!(s.read("file.txt"), "x");
    }
    assert_eq!(hears(&events, 400), None);
}

#[test]
fn a_change_in_a_watched_folder_is_told_once_until_it_is_read() {
    let s = Scratch::new("watch-changes");
    let old = s.file("old.txt", "x");
    let (sender, events) = crossbeam_channel::unbounded();
    let _watcher = watch_directory(&s.0, sender, || {}).unwrap();
    type Change<'a> = &'a dyn Fn();
    let changes: [Change; 4] = [
        &|| drop(s.file("new.txt", "x")),
        &|| drop(s.file("new.txt", "longer")),
        &|| std::fs::rename(&old, s.0.join("other.txt")).unwrap(),
        &|| std::fs::remove_file(s.0.join("other.txt")).unwrap(),
    ];
    for change in changes {
        change();
        assert_eq!(hears(&events, 5000), Some(()));
        std::thread::sleep(Duration::from_millis(100));
        while events.try_recv().is_ok() {}
    }
    for number in 0..500 {
        s.file(&format!("{number}.txt"), "x");
    }
    assert_eq!(hears(&events, 5000), Some(()));
    assert!(events.len() <= 1);
}

#[test]
fn debouncer_is_idle_without_events() {
    let mut d = ChangeDebouncer::default();
    let t0 = Instant::now();
    assert!(!d.is_pending());
    assert_eq!(d.time_until_due(t0), None);
    assert!(!d.take_due(t0 + Duration::from_secs(10)));
}

#[test]
fn debouncer_waits_for_quiet_period_then_fires_once() {
    let mut d = ChangeDebouncer::default();
    let t0 = Instant::now();
    d.record_event(t0);
    assert!(!d.take_due(t0 + Duration::from_millis(100)));
    assert!(d.take_due(t0 + WATCH_DEBOUNCE));
    assert!(!d.is_pending());
    assert!(!d.take_due(t0 + Duration::from_secs(5)));
}

#[test]
fn debouncer_burst_coalesces_into_one_rescan() {
    let mut d = ChangeDebouncer::default();
    let t0 = Instant::now();
    for i in 0..10 {
        d.record_event(t0 + Duration::from_millis(i * 100));
    }
    // Last event at +900ms; not due until 300ms after it.
    assert!(!d.take_due(t0 + Duration::from_millis(1100)));
    assert!(d.take_due(t0 + Duration::from_millis(1200)));
    assert!(!d.take_due(t0 + Duration::from_millis(1300)));
}

#[test]
fn debouncer_continuous_burst_is_capped_by_max_wait() {
    let mut d = ChangeDebouncer::default();
    let t0 = Instant::now();
    for i in 0..30 {
        d.record_event(t0 + Duration::from_millis(i * 100));
    }
    assert!(d.take_due(t0 + WATCH_MAX_WAIT));
}

#[test]
fn debouncer_reports_remaining_time() {
    let mut d = ChangeDebouncer::default();
    let t0 = Instant::now();
    d.record_event(t0);
    assert_eq!(
        d.time_until_due(t0 + Duration::from_millis(100)),
        Some(WATCH_DEBOUNCE - Duration::from_millis(100))
    );
}

#[test]
fn a_folder_that_cannot_be_listed_says_why_until_it_can() {
    let s = Scratch::new("listing-failure");
    let folder = s.0.join("folder");
    let list = || {
        let (sender, items) = crossbeam_channel::unbounded();
        scan_dir_async(folder.clone(), sender, DateStyle::Iso, true);
        items.iter().count()
    };
    let settled = |wanted: Option<std::io::ErrorKind>| {
        let begun = Instant::now();
        while listing_failure(&folder) != wanted {
            assert!(begun.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    assert_eq!(list(), 0);
    settled(Some(std::io::ErrorKind::NotFound));
    s.file("folder/item.txt", "x");
    assert_eq!(list(), 1);
    settled(None);
}

#[test]
fn a_vanished_folder_leads_to_the_nearest_one_above() {
    let s = Scratch::new("way-out");
    s.file("kept/item.txt", "x");
    assert_eq!(way_out(&s.0.join("kept")), None);
    assert_eq!(
        way_out(&s.0.join("kept/gone/deeper")),
        Some(s.0.join("kept"))
    );
    assert_eq!(way_out(Path::new(MY_PC_PATH)), None);
}

#[cfg(not(windows))]
#[test]
fn an_unplugged_drive_leads_to_this_pc() {
    for place in [
        "/media/nobody-here/Stick",
        "/media/nobody-here/Stick/a/b",
        "/run/media/nobody-here/Stick",
    ] {
        assert_eq!(way_out(Path::new(place)), Some(PathBuf::from(MY_PC_PATH)));
    }
    assert!(!holds_only_drives(Path::new("/media/me/Stick")));
    assert!(!holds_only_drives(Path::new("/mediathek")));
}
