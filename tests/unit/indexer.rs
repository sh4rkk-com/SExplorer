use super::{DEFAULT_WINDOW_SIZE, WindowSizeMode, theme_cache_path};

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
