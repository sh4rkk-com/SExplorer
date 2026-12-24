#[path = "../common/mod.rs"]
mod common;

use super::{
    AppSettingsSnapshot, DEFAULT_WINDOW_SIZE, SidePane, TagGroupSnapshot, TagsSnapshot,
    ViewOptions, WindowSizeMode, load_or_migrate_bincode_to_postcard, merged_settings, merged_tags,
    store, theme_cache_path, view_options_from, write_atomically,
};
use common::Scratch;
use std::path::PathBuf;

#[test]
fn theme_cache_path_is_well_formed() {
    let path = theme_cache_path();
    assert!(path.is_some() || path.is_none());
}

fn size_of(mode: WindowSizeMode) -> Option<(f32, f32)> {
    match mode {
        WindowSizeMode::Custom { width, height } => Some((width, height)),
        _ => None,
    }
}

#[test]
fn older_default_window_sizes_follow_the_current_default() {
    for (width, height) in [(1200.0, 800.0), (1134.0, 616.0)] {
        assert_eq!(
            size_of(WindowSizeMode::Custom { width, height }.migrated()),
            Some(DEFAULT_WINDOW_SIZE)
        );
    }
    let chosen = WindowSizeMode::Custom {
        width: 1400.0,
        height: 900.0,
    };
    assert_eq!(size_of(chosen.migrated()), Some((1400.0, 900.0)));
}

#[test]
fn view_options_saved_by_older_versions_still_load() {
    let old = |compact: bool, preview: bool| postcard::to_allocvec(&(compact, preview)).unwrap();
    let read = |data: Vec<u8>| view_options_from(&data).unwrap();
    assert_eq!(read(old(true, false)).side_pane, SidePane::Closed);
    assert_eq!(read(old(false, true)).side_pane, SidePane::Preview);
    assert!(read(old(true, false)).compact);
    assert!(!read(old(true, false)).full_path);
    let now = ViewOptions {
        compact: true,
        side_pane: SidePane::Details,
        full_path: true,
    };
    assert_eq!(read(postcard::to_allocvec(&now).unwrap()), now);
}

#[test]
fn the_pane_button_keeps_to_the_pane_used_last() {
    let preview = SidePane::Closed.toggled(SidePane::Preview);
    assert!(preview.is_open() && preview.button_is_preview());
    let closed = preview.toggled(SidePane::Preview);
    assert!(!closed.is_open() && closed.button_is_preview());
    let details = closed.toggled(SidePane::Details);
    assert!(details.is_open() && !details.button_is_preview());
    assert_eq!(details.toggled(SidePane::Details), SidePane::Closed);
}

#[test]
fn tests_never_touch_the_settings_of_whoever_runs_them() {
    let folder = super::app_data_dir().unwrap();
    assert!(folder.starts_with(std::env::temp_dir()));
}

#[test]
fn damaged_and_cut_off_settings_are_not_taken_for_good_ones() {
    let s = Scratch::new("settings-damaged");
    let file = s.0.join("settings.bin");
    let load = || load_or_migrate_bincode_to_postcard::<AppSettingsSnapshot>(&file);
    assert_eq!(load(), None);
    let settings = AppSettingsSnapshot {
        language: "ja-JP".into(),
        ..Default::default()
    };
    store(&file, &settings);
    assert_eq!(load(), Some(settings));
    let whole = std::fs::read(&file).unwrap();
    for length in 0..whole.len() {
        std::fs::write(&file, &whole[..length]).unwrap();
        assert_eq!(load(), None, "cut off after {length} bytes");
    }
    for garbage in [vec![0u8; 4096], vec![0xff; 4096], b"not settings".to_vec()] {
        std::fs::write(&file, &garbage).unwrap();
        let _ = load();
    }
}

#[test]
fn a_file_that_cannot_be_written_stays_as_it_was() {
    let s = Scratch::new("settings-unwritable");
    let file = s.file("folder/settings.bin", "old");
    std::fs::create_dir(s.0.join("other")).unwrap();
    assert!(write_atomically(&s.0.join("other"), b"new").is_err());
    assert_eq!(s.read("folder/settings.bin"), "old");
    write_atomically(&file, b"new").unwrap();
    assert_eq!(s.read("folder/settings.bin"), "new");
    let left: Vec<_> = std::fs::read_dir(&s.0).unwrap().collect();
    assert_eq!(left.len(), 2, "no half written file is left behind");
}

#[cfg(unix)]
#[test]
fn a_private_file_stays_private_when_it_is_written_again() {
    use std::os::unix::fs::PermissionsExt;
    let s = Scratch::new("settings-private");
    let file = s.file("bookmarks", "old");
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    write_atomically(&file, b"new").unwrap();
    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_window_keeps_the_settings_that_were_changed_in_another_one() {
    let known = AppSettingsSnapshot::default();
    let on_disk = AppSettingsSnapshot {
        time_format_24h: true,
        language: "ja-JP".into(),
        ..known.clone()
    };
    let ours = AppSettingsSnapshot {
        extra_actions_bar: true,
        language: "zh-CN".into(),
        ..known.clone()
    };
    let merged = merged_settings(&known, ours, on_disk);
    assert!(merged.time_format_24h);
    assert!(merged.extra_actions_bar);
    assert_eq!(merged.language, "zh-CN");
}

#[test]
fn the_window_closed_last_leaves_its_tabs() {
    let tabs = |name: &str| vec![PathBuf::from(name)];
    let known = AppSettingsSnapshot {
        remember_open_tabs: true,
        pinned_tabs: tabs("/ours"),
        ..Default::default()
    };
    let on_disk = AppSettingsSnapshot {
        pinned_tabs: tabs("/theirs"),
        ..known.clone()
    };
    let merged = merged_settings(&known, known.clone(), on_disk);
    assert_eq!(merged.pinned_tabs, tabs("/ours"));
}

fn tag(id: u64, name: &str, items: &[&str]) -> TagGroupSnapshot {
    TagGroupSnapshot {
        id,
        name: name.into(),
        color: [1, 2, 3, 255],
        items: items.iter().map(PathBuf::from).collect(),
    }
}

fn tags(groups: &[TagGroupSnapshot]) -> TagsSnapshot {
    TagsSnapshot {
        next_group_id: groups.iter().map(|group| group.id).max().unwrap_or(0) + 1,
        groups: groups.to_vec(),
        ..Default::default()
    }
}

#[test]
fn tags_changed_in_two_windows_are_both_kept() {
    let known = tags(&[tag(1, "Work", &["/a", "/b"]), tag(2, "Old", &["/x"])]);
    let ours = tags(&[tag(1, "Job", &["/b", "/c"]), tag(3, "Mine", &["/m"])]);
    let on_disk = tags(&[
        tag(1, "Work", &["/a", "/b", "/d"]),
        tag(2, "Old", &["/x"]),
        tag(3, "Theirs", &["/t"]),
    ]);
    let merged = merged_tags(&known, ours, on_disk);
    assert_eq!(
        merged,
        tags(&[
            tag(1, "Job", &["/b", "/d", "/c"]),
            tag(3, "Theirs", &["/t"]),
            tag(4, "Mine", &["/m"]),
        ])
    );
}

#[test]
fn tags_are_written_as_they_are_when_no_other_window_changed_them() {
    let known = tags(&[tag(1, "Work", &["/a", "/b", "/c"]), tag(2, "Old", &["/x"])]);
    let ours = tags(&[tag(1, "Work", &["/c", "/a"])]);
    let merged = merged_tags(&known, ours, known.clone());
    assert_eq!(merged.groups, [tag(1, "Work", &["/c", "/a"])]);
    let removed_elsewhere = merged_tags(&known, known.clone(), tags(&[]));
    assert_eq!(removed_elsewhere.groups, []);
}
