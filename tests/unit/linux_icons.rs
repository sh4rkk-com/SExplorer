use super::{FOLDER_CHECK_AFTER, FolderLooks};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[test]
fn a_refresh_keeps_showing_what_a_folder_looked_like() {
    let (folder, now) = (Path::new("/data"), Instant::now());
    let mut looks = FolderLooks::default();
    looks.see(folder, now);
    looks.learn(PathBuf::from(folder), true, now);
    looks.expire();
    assert_eq!(looks.see(folder, now), (true, true));
    looks.learn(PathBuf::from(folder), false, now);
    looks.expire();
    assert_eq!(looks.see(folder, now), (false, true));
}

#[test]
fn a_folder_is_looked_at_again_only_after_a_while() {
    let (folder, now) = (Path::new("/data"), Instant::now());
    let mut looks = FolderLooks::default();
    assert!(looks.see(folder, now).1);
    assert!(!looks.see(folder, now + Duration::from_millis(16)).1);
    assert!(looks.see(folder, now + FOLDER_CHECK_AFTER).1);
}

#[test]
fn only_a_changed_look_is_drawn_again() {
    let (folder, now) = (PathBuf::from("/data"), Instant::now());
    let mut looks = FolderLooks::default();
    looks.see(&folder, now);
    assert!(!looks.learn(folder.clone(), true, now));
    assert!(looks.learn(folder.clone(), false, now));
    assert!(!looks.learn(folder, false, now));
}
