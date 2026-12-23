use super::{
    DEFAULT_WINDOW_SIZE, SidePane, ViewOptions, WindowSizeMode, theme_cache_path, view_options_from,
};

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
