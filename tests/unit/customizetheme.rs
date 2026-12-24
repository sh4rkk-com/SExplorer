use super::*;

fn file(name: &str) -> std::path::PathBuf {
    let name = format!("sexplorer-theme-{}-{name}.json", std::process::id());
    std::env::temp_dir().join(name)
}

#[test]
fn an_exported_theme_is_read_back_as_it_was() {
    let path = file("round-trip");
    let mut palette = get_default_palette(ThemeMode::Dark);
    palette.text_size = 15.5;
    palette.primary = egui::Color32::from_rgb(200, 40, 90);
    palette.font_name = "Noto Sans".to_string();
    write_theme(&path, &palette).unwrap();
    let read = read_theme(&path);
    std::fs::remove_file(&path).unwrap();
    assert_eq!(format!("{:?}", read.unwrap()), format!("{palette:?}"));
}

#[test]
fn a_theme_file_that_cannot_be_used_says_why() {
    assert!(read_theme(&file("missing")).is_err());
    let path = file("broken");
    std::fs::write(&path, "{ \"text_size\": 12").unwrap();
    let read = read_theme(&path);
    std::fs::remove_file(&path).unwrap();
    assert!(read.is_err());
    assert!(
        write_theme(
            Path::new("/nowhere/theme.json"),
            &get_default_palette(ThemeMode::Dark)
        )
        .is_err()
    );
}

#[test]
fn sizes_from_a_file_stay_within_what_can_be_chosen() {
    let mut palette = get_default_palette(ThemeMode::Light);
    palette.text_size = 4000.0;
    palette.row_height = -50.0;
    palette.tab_icon_size = f32::NAN;
    let palette = within_limits(palette);
    assert_eq!(palette.text_size, 24.0);
    assert_eq!(palette.row_height, 8.0);
    assert_eq!(
        palette.tab_icon_size,
        get_default_palette(ThemeMode::Light).tab_icon_size
    );
}

#[test]
fn the_default_sizes_can_be_chosen() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let mut palette = get_default_palette(mode);
        for (label, range, size) in SIZES {
            assert!(range.contains(size(&mut palette)), "{label}");
        }
    }
}
