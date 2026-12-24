use super::*;
use std::collections::HashSet;

fn p(path: &str) -> PathBuf {
    PathBuf::from(path)
}

fn files(paths: &[&str]) -> impl Fn(&Path) -> bool {
    let set: HashSet<PathBuf> = paths.iter().map(PathBuf::from).collect();
    move |path: &Path| set.contains(path)
}

#[test]
fn a_selected_zip_offers_extract_all() {
    let zip = p("C:/d/pack.ZIP");
    assert_eq!(
        contextual_commands(
            Path::new("C:/d"),
            false,
            &[zip.clone()],
            files(&["C:/d/pack.ZIP"])
        ),
        vec![ContextCommand::ExtractAll(zip)]
    );
}

#[test]
fn a_selected_image_offers_background_and_rotation() {
    let image = p("C:/d/photo.jpg");
    assert_eq!(
        contextual_commands(
            Path::new("C:/d"),
            false,
            &[image.clone()],
            files(&["C:/d/photo.jpg"])
        ),
        vec![
            ContextCommand::SetBackground(image.clone()),
            ContextCommand::RotateLeft(image.clone()),
            ContextCommand::RotateRight(image),
        ]
    );
}

#[test]
fn browsing_inside_a_zip_offers_extracting_the_archive() {
    let inside = contextual_commands(
        Path::new("C:/d/pack.zip/docs"),
        false,
        &[],
        files(&["C:/d/pack.zip"]),
    );
    assert_eq!(inside, vec![ContextCommand::ExtractAll(p("C:/d/pack.zip"))]);
}

#[test]
fn the_recycle_bin_offers_empty_and_restore() {
    let bin = Path::new("::{645FF040-5081-101B-9F08-00AA002F954E}");
    assert_eq!(
        contextual_commands(bin, true, &[], files(&[])),
        vec![ContextCommand::EmptyRecycleBin, ContextCommand::RestoreAll]
    );
    assert_eq!(
        contextual_commands(bin, true, &[p("C:/x.txt")], files(&[])),
        vec![
            ContextCommand::EmptyRecycleBin,
            ContextCommand::RestoreSelected
        ]
    );
}

#[test]
fn plain_files_folders_and_multi_selections_add_nothing() {
    let none = |current: &str, selected: &[&str], present: &[&str]| {
        let selected: Vec<PathBuf> = selected.iter().map(PathBuf::from).collect();
        contextual_commands(Path::new(current), false, &selected, files(present)).is_empty()
    };
    assert!(none("C:/d", &["C:/d/a.txt"], &["C:/d/a.txt"]));
    assert!(none(
        "C:/d",
        &["C:/d/a.zip", "C:/d/b.zip"],
        &["C:/d/a.zip", "C:/d/b.zip"]
    ));
    /* A folder that is merely named like an archive is not one. */
    assert!(none("C:/d", &["C:/d/old.zip"], &[]));
    assert!(none("C:/d/old.zip", &[], &[]));
}

#[test]
fn menu_rows_widen_to_fit_the_longest_label() {
    let ctx = egui::Context::default();
    let long = "Microsoft Office Access 2007 Database with a very long type name";
    let mut widths = Vec::new();
    for _ in 0..3 {
        widths.clear();
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.scope(|ui| {
                ui.set_max_width(280.0);
                widths.push(menu_row_width(ui, "Folder", 40.0, 16.0));
                widths.push(menu_row_width(ui, long, 40.0, 16.0));
                widths.push(menu_row_width(ui, "", 0.0, 0.0));
            });
        });
    }
    let needed = ctx.fonts_mut(|f| {
        f.layout_no_wrap(long.to_owned(), xs::text_font(), Color32::WHITE)
            .size()
            .x
    }) + 56.0;
    assert!(
        widths[1] >= needed,
        "long row {} < needed {needed}",
        widths[1]
    );
    assert!(widths[1] > 280.0);
    assert_eq!(widths[0], widths[1], "earlier rows match the widest row");
    assert_eq!(widths[2], widths[1], "separators span the widened menu");
}

#[test]
fn short_menus_keep_their_normal_width() {
    let ctx = egui::Context::default();
    let mut width = 0.0;
    for _ in 0..2 {
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.scope(|ui| {
                ui.set_max_width(260.0);
                width = menu_row_width(ui, "Refresh", 40.0, 16.0);
            });
        });
    }
    assert_eq!(width, 260.0);
}

#[test]
fn the_full_path_is_shown_exactly_as_it_is() {
    let separator = std::path::MAIN_SEPARATOR;
    let root = if cfg!(windows) { "C:\\" } else { "/" };
    for path in [
        root.to_string(),
        format!("{root}home"),
        format!("{root}home{separator}my files{separator}2026"),
    ] {
        let pieces = path_pieces(Path::new(&path));
        let shown: String = pieces.iter().map(|piece| piece.label.as_str()).collect();
        assert_eq!(shown, path);
        assert_eq!(pieces.last().unwrap().path, PathBuf::from(&path));
        assert_eq!(pieces[0].path, PathBuf::from(root));
    }
}

#[test]
fn places_that_are_no_folders_show_only_their_name() {
    let pieces = path_pieces(Path::new(MY_HOME_PATH));
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].label, "Home");
}

#[test]
fn the_open_tab_stays_in_sight_among_more_tabs_than_fit() {
    use super::first_shown_tab;
    /* A new tab at the end, the first one again, one that is already in sight. */
    assert_eq!(first_shown_tab(0, 0, 12, 16, Some(15)), 4);
    assert_eq!(first_shown_tab(4, 0, 12, 16, Some(0)), 0);
    assert_eq!(first_shown_tab(4, 0, 12, 16, Some(8)), 4);
    /* The wheel stops at both ends, and closing tabs leaves no gap. */
    assert_eq!(first_shown_tab(0, -1, 12, 16, None), 0);
    assert_eq!(first_shown_tab(3, 5, 12, 16, None), 4);
    assert_eq!(first_shown_tab(4, 0, 12, 13, None), 1);
    assert_eq!(first_shown_tab(4, 0, 3, 3, None), 0);
}
