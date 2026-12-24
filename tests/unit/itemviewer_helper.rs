use super::*;
use std::collections::HashSet;

fn item(path: &str, is_dir: bool) -> FileItem {
    FileItem::new(
        path.to_string(),
        PathBuf::from(path),
        is_dir,
        false,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    )
}

fn files(n: usize) -> Vec<FileItem> {
    (0..n).map(|i| item(&format!("f{i}"), false)).collect()
}

fn run_keys(
    keys: &[egui::Key],
    shift: bool,
    indices: &[usize],
    files: &Vec<FileItem>,
    state: &mut ExplorerState,
) -> Option<ItemViewerAction> {
    let modifiers = egui::Modifiers {
        shift,
        ..Default::default()
    };
    press(keys, modifiers, indices, files, state).action
}

fn press(
    keys: &[egui::Key],
    modifiers: egui::Modifiers,
    indices: &[usize],
    files: &[FileItem],
    state: &mut ExplorerState,
) -> KeyMove {
    let ctx = egui::Context::default();
    let mut raw = egui::RawInput {
        modifiers,
        ..Default::default()
    };
    for &key in keys {
        raw.events.push(egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: raw.modifiers,
        });
    }
    ctx.begin_pass(raw);
    let step = |key, from| list_step(key, from, indices.len(), 3);
    let out = handle_keyboard_navigation(&ctx, indices, files, false, step, state);
    let _ = ctx.end_pass();
    out
}

fn selected(paths: &[&str]) -> ExplorerState {
    let mut st = ExplorerState::default();
    st.selected_paths = paths.iter().map(PathBuf::from).collect::<HashSet<_>>();
    st
}

#[test]
fn shift_held_without_nav_key_emits_nothing() {
    let f = files(4);
    let mut st = selected(&["f1"]);
    st.selection_anchor = Some(0);
    st.selection_focus = Some(1);
    assert!(run_keys(&[], true, &[0, 1, 2, 3], &f, &mut st).is_none());
}

#[test]
fn shift_arrow_down_extends_range() {
    let f = files(4);
    let mut st = selected(&["f1"]);
    st.selection_anchor = Some(1);
    st.selection_focus = Some(1);
    match run_keys(&[egui::Key::ArrowDown], true, &[0, 1, 2, 3], &f, &mut st) {
        Some(ItemViewerAction::RangeSelect(paths)) => {
            assert_eq!(paths, vec![PathBuf::from("f1"), PathBuf::from("f2")])
        }
        _ => panic!("expected RangeSelect"),
    }
    assert_eq!(st.selection_focus, Some(2));
}

#[test]
fn plain_arrow_down_replaces_selection() {
    let f = files(3);
    let mut st = selected(&["f0"]);
    assert!(
        matches!(run_keys(&[egui::Key::ArrowDown], false, &[0, 1, 2], &f, &mut st), Some(ItemViewerAction::ReplaceSelection(ref p)) if p == &PathBuf::from("f1"))
    );
    assert_eq!(st.selection_anchor, Some(1));
}

#[test]
fn no_keys_no_action() {
    let f = files(3);
    let mut st = selected(&["f0"]);
    assert!(run_keys(&[], false, &[0, 1, 2], &f, &mut st).is_none());
}

#[test]
fn row_index_uses_filtered_list_when_hidden_files_are_excluded() {
    let f = files(4);
    let cached = [1usize, 2, 3];
    assert_eq!(
        filtered_row_index(&f, &cached, std::path::Path::new("f2")),
        Some(1)
    );
    assert_eq!(
        filtered_row_index(&f, &cached, std::path::Path::new("f0")),
        None
    );
}

#[test]
fn row_index_falls_back_to_files_when_cache_empty() {
    let f = files(3);
    assert_eq!(
        filtered_row_index(&f, &[], std::path::Path::new("f2")),
        Some(2)
    );
}

fn click(
    file: &FileItem,
    modifiers: egui::Modifiers,
    state: &mut ExplorerState,
) -> Option<ItemViewerAction> {
    let files = vec![file.clone()];
    handle_row_click(
        0,
        file,
        modifiers,
        &[0],
        &files,
        &DragState::default(),
        state,
    )
}

fn ctrl() -> egui::Modifiers {
    egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    }
}

#[test]
fn ctrl_click_toggles_selection() {
    let file = item("C:/a.txt", false);
    let mut state = ExplorerState::default();
    assert!(matches!(
        click(&file, ctrl(), &mut state),
        Some(ItemViewerAction::Select(_))
    ));
    state.selected_paths.insert(file.path.clone());
    assert!(matches!(
        click(&file, ctrl(), &mut state),
        Some(ItemViewerAction::Deselect(_))
    ));
}

#[test]
fn plain_click_on_sole_selected_item_does_not_open() {
    let file = item("C:/a.txt", false);
    let mut state = ExplorerState::default();
    state.selected_paths.insert(file.path.clone());
    assert!(matches!(
        click(&file, egui::Modifiers::NONE, &mut state),
        Some(ItemViewerAction::ReplaceSelection(_))
    ));
}

#[test]
fn double_click_opens_by_kind() {
    let m = egui::Modifiers::NONE;
    assert!(matches!(
        double_click_action(&item("C:/d", true), m, false),
        Some(ItemViewerAction::Open(_))
    ));
    assert!(matches!(
        double_click_action(&item("C:/a.txt", false), m, false),
        Some(ItemViewerAction::OpenWithDefault(_))
    ));
    assert!(double_click_action(&item("C:/a.txt", false), m, true).is_none());
    assert!(double_click_action(&item("C:/a.txt", false), ctrl(), false).is_none());
}

#[test]
fn enter_prefers_files_in_view_order() {
    let files = vec![
        item("C:/d1", true),
        item("C:/a.txt", false),
        item("C:/d2", true),
        item("C:/b.txt", false),
    ];
    let sel: HashSet<PathBuf> = files.iter().map(|f| f.path.clone()).collect();
    match enter_action(&files, &sel) {
        Some(ItemViewerAction::OpenWithDefault(paths)) => assert_eq!(
            paths,
            vec![PathBuf::from("C:/a.txt"), PathBuf::from("C:/b.txt")]
        ),
        _ => panic!("expected OpenWithDefault"),
    }
}

#[test]
fn enter_with_only_dirs_opens_first_in_view_order() {
    let files = vec![item("C:/d1", true), item("C:/d2", true)];
    let sel: HashSet<PathBuf> = files.iter().map(|f| f.path.clone()).collect();
    for _ in 0..5 {
        match enter_action(&files, &sel) {
            Some(ItemViewerAction::Open(path)) => assert_eq!(path, PathBuf::from("C:/d1")),
            _ => panic!("expected Open"),
        }
    }
    assert!(enter_action(&files, &HashSet::new()).is_none());
}

#[test]
fn ctrl_wheel_walks_the_views_and_stops_at_both_ends() {
    use crate::gui::windows::containers::structs::{GalleryThumbnailSize as S, view_after_steps};
    assert_eq!(view_after_steps(None, 1), Some(S::List));
    assert_eq!(view_after_steps(None, -1), Some(S::Tiles));
    assert_eq!(view_after_steps(Some(S::List), -1), None);
    assert_eq!(view_after_steps(Some(S::Content), -3), Some(S::Content));
    assert_eq!(view_after_steps(None, 20), Some(S::ExtraLarge));
}

#[test]
fn pasted_text_also_counts_as_the_paste_key() {
    let mut input = eframe::egui::RawInput::default();
    super::add_paste_press(&mut input);
    assert!(input.events.is_empty());
    input
        .events
        .push(eframe::egui::Event::Paste("file:///a".into()));
    super::add_paste_press(&mut input);
    assert!(input.events.contains(&super::paste_event()));
}

#[test]
fn the_rename_box_fits_a_column_of_any_width() {
    assert_eq!(rename_box_width(100.0, 200.0), 112.0);
    assert_eq!(rename_box_width(5.0, 200.0), 40.0);
    assert_eq!(rename_box_width(100.0, 20.0), 20.0);
    assert_eq!(rename_box_width(100.0, -3.0), 0.0);
}

fn relist(state: &mut ExplorerState, before: &[FileItem], after: &[FileItem]) {
    let rows = |files: &[FileItem]| (0..files.len()).collect::<Vec<_>>();
    remember_rows(state, before, &rows(before));
    keep_visible_selection(state, after, &rows(after));
    restore_rows(state, after, &rows(after));
}

#[test]
fn the_rows_in_use_follow_their_items_when_the_list_changes() {
    let before = files(6);
    let mut state = selected(&["f1", "f4"]);
    state.selection_anchor = Some(1);
    state.selection_focus = Some(4);
    let mut after = before.clone();
    after.remove(3);
    after.insert(0, item("a", false));
    relist(&mut state, &before, &after);
    assert_eq!(state.selection_anchor, Some(2));
    assert_eq!(state.selection_focus, Some(4));
    assert_eq!(state.selected_paths.len(), 2);
}

#[test]
fn a_list_that_shrank_leaves_no_row_beyond_its_end() {
    let before = files(6);
    let mut state = selected(&["f0", "f5"]);
    state.selection_anchor = Some(5);
    state.selection_focus = Some(5);
    relist(&mut state, &before, &before[..2]);
    assert_eq!(state.selection_anchor, Some(1));
    assert_eq!(state.selection_focus, Some(1));
    assert_eq!(state.selected_paths, selected(&["f0"]).selected_paths);

    relist(&mut state, &before[..2], &[]);
    assert_eq!(state.selection_anchor, None);
    assert_eq!(state.selection_focus, None);
    assert!(state.selected_paths.is_empty());
}

#[test]
fn a_row_answers_only_for_its_own_height() {
    const ROW: f32 = 28.0;
    let ctx = egui::Context::default();
    let mut rows = Vec::new();
    /* A row knows its size from the frame before. */
    for _ in 0..2 {
        rows.clear();
        let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui_extras::TableBuilder::new(ui)
                .sense(egui::Sense::click())
                .columns(egui_extras::Column::initial(120.0), 2)
                .body(|body| {
                    body.rows(ROW, 3, |mut row| {
                        row_cell(&mut row, |ui| {
                            ui.allocate_exact_size(ui.available_size(), egui::Sense::hover());
                        });
                        let cell = row_cell(&mut row, |ui| {
                            ui.label("text");
                        });
                        rows.push((row.response().rect, cell));
                    });
                });
        });
    }
    assert_eq!(rows.len(), 3);
    for (row, cell) in &rows {
        assert_eq!(row.height(), ROW);
        assert_eq!(cell.size(), egui::vec2(120.0, ROW));
    }
    assert!(
        rows.windows(2)
            .all(|two| two[0].0.bottom() <= two[1].0.top())
    );
}

fn chosen(action: Option<ItemViewerAction>) -> Vec<PathBuf> {
    match action {
        Some(ItemViewerAction::RangeSelect(paths)) => paths,
        Some(ItemViewerAction::ReplaceSelection(path)) => vec![path],
        _ => panic!("expected a selection"),
    }
}

#[test]
fn every_press_of_one_slow_frame_counts() {
    let f = files(9);
    let rows: Vec<usize> = (0..9).collect();
    let mut state = selected(&["f0"]);
    state.selection_focus = Some(0);
    let down = [egui::Key::ArrowDown; 4];
    assert_eq!(
        chosen(run_keys(&down, false, &rows, &f, &mut state)),
        vec![PathBuf::from("f4")]
    );
}

#[test]
fn shift_with_a_page_key_stretches_the_selection() {
    let f = files(9);
    let rows: Vec<usize> = (0..9).collect();
    let mut state = selected(&["f1"]);
    state.selection_anchor = Some(1);
    state.selection_focus = Some(1);
    let paths = chosen(run_keys(
        &[egui::Key::PageDown],
        true,
        &rows,
        &f,
        &mut state,
    ));
    assert_eq!(paths.len(), 4);
    let paths = chosen(run_keys(&[egui::Key::PageUp], true, &rows, &f, &mut state));
    assert_eq!(paths, vec![PathBuf::from("f1")]);
}

#[test]
fn ctrl_moves_only_the_focus_and_space_picks() {
    let f = files(4);
    let rows = [0, 1, 2, 3];
    let mut state = selected(&["f0"]);
    state.selection_focus = Some(0);
    let moved = press(&[egui::Key::ArrowDown], ctrl(), &rows, &f, &mut state);
    assert!(moved.action.is_none());
    assert_eq!(moved.reveal, Some(1));
    assert_eq!(state.selection_focus, Some(1));
    assert!(state.focus_ring);
    let picked = press(&[egui::Key::Space], ctrl(), &rows, &f, &mut state);
    assert!(matches!(picked.action, Some(ItemViewerAction::Select(p)) if p == f[1].path));
}

#[test]
fn arrows_with_alt_belong_to_the_history() {
    let f = files(4);
    let mut state = selected(&["f1"]);
    state.selection_focus = Some(1);
    let moved = press(
        &[egui::Key::ArrowUp],
        egui::Modifiers::ALT,
        &[0, 1, 2, 3],
        &f,
        &mut state,
    );
    assert!(moved.action.is_none() && moved.reveal.is_none());
    assert_eq!(state.selection_focus, Some(1));
}

#[test]
fn the_first_key_starts_at_an_end_of_the_list() {
    let f = files(4);
    let mut state = ExplorerState::default();
    let first = run_keys(
        &[egui::Key::ArrowDown],
        false,
        &[0, 1, 2, 3],
        &f,
        &mut state,
    );
    assert_eq!(chosen(first), vec![PathBuf::from("f0")]);
    let mut state = ExplorerState::default();
    let last = run_keys(&[egui::Key::End], false, &[0, 1, 2, 3], &f, &mut state);
    assert_eq!(chosen(last), vec![PathBuf::from("f3")]);
}

#[test]
fn shift_click_without_a_click_before_selects_from_the_top() {
    let f = files(5);
    let rows = [0, 1, 2, 3, 4];
    let click = |row: usize, modifiers, state: &mut ExplorerState| {
        let drag = DragState::default();
        chosen(handle_row_click(
            row, &f[row], modifiers, &rows, &f, &drag, state,
        ))
    };
    let mut state = ExplorerState::default();
    assert_eq!(click(2, egui::Modifiers::SHIFT, &mut state).len(), 3);

    /* With Ctrl as well, what was selected stays. */
    let mut state = selected(&["f0"]);
    state.selection_anchor = Some(3);
    let both = egui::Modifiers {
        shift: true,
        ..ctrl()
    };
    let mut paths = click(4, both, &mut state);
    paths.sort();
    assert_eq!(paths, ["f0", "f3", "f4"].map(PathBuf::from).to_vec());
}

#[test]
fn typing_finds_names_and_one_letter_walks_through_them() {
    let names = ["Apple", "banana", "Avocado", "aaa", "cherry"];
    assert_eq!(type_ahead_target("a", &names, None), Some(0));
    assert_eq!(type_ahead_target("a", &names, Some(0)), Some(2));
    assert_eq!(type_ahead_target("av", &names, Some(0)), Some(2));
    assert_eq!(type_ahead_target("a", &names, Some(3)), Some(0));
    assert_eq!(type_ahead_target("cc", &names, Some(1)), Some(4));
    assert_eq!(type_ahead_target("aa", &names, Some(0)), Some(3));
    assert_eq!(type_ahead_target("x", &names, Some(1)), None);
    assert_eq!(type_ahead_target("a", &[], None), None);
}

#[test]
fn the_list_scrolls_no_further_than_it_must() {
    let row = |top: f32| egui::Rangef::new(top, top + 20.0);
    assert_eq!(scroll_to_show(row(40.0), 0.0, 100.0, false), None);
    assert_eq!(scroll_to_show(row(90.0), 0.0, 100.0, false), Some(10.0));
    assert_eq!(scroll_to_show(row(30.0), 50.0, 100.0, false), Some(30.0));
    assert_eq!(scroll_to_show(row(500.0), 0.0, 100.0, true), Some(460.0));
    assert_eq!(scroll_to_show(row(5.0), 50.0, 100.0, true), Some(0.0));
}

#[test]
fn an_item_asked_for_is_selected_once_it_is_listed() {
    let f = files(4);
    let rows = [0, 1, 2, 3];
    let mut state = ExplorerState::default();
    state.pending_selection_paths = Some(vec!["f2".into(), "gone".into()]);
    assert_eq!(take_wanted_selection(&mut state, &f, &rows, true), None);
    assert!(state.pending_selection_paths.is_some());
    assert_eq!(take_wanted_selection(&mut state, &f, &rows, false), Some(2));
    assert!(state.pending_selection_paths.is_none());
    assert_eq!(state.selected_paths, selected(&["f2"]).selected_paths);
}

#[test]
fn shortened_text_stays_inside_any_width() {
    let ctx = egui::Context::default();
    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
        let font = FontId::proportional(12.0);
        let name = "a very long file name that will certainly not fit.txt";
        for width in 60..90 {
            let width = width as f32 + 0.4;
            let (text, cut) = truncate_item_text(ui, name, width, &font, egui::Color32::BLACK);
            assert!(cut);
            let taken = measure_text_width(ui, &text, &font, egui::Color32::BLACK);
            assert!(taken <= width, "{taken} in {width}");
        }
    });
}

#[test]
fn a_rename_ends_when_its_item_is_gone() {
    let rename = |path: &std::path::Path| {
        Some(RenameState {
            path: path.to_path_buf(),
            new_name: "name".into(),
            should_focus: false,
            validation_error_show: false,
        })
    };
    let mut listed = rename("f1".as_ref());
    end_rename_of_missing(&mut listed, &files(3));
    assert!(listed.is_some());
    let mut just_made = rename(&std::env::temp_dir());
    end_rename_of_missing(&mut just_made, &files(3));
    assert!(just_made.is_some());
    let mut gone = rename("no such item".as_ref());
    end_rename_of_missing(&mut gone, &files(3));
    assert!(gone.is_none());
}

#[test]
fn shift_delete_deletes_for_good_however_the_system_sends_it() {
    let asked = |event: egui::Event, modifiers: egui::Modifiers| {
        let ctx = egui::Context::default();
        let mut answer = None;
        let input = egui::RawInput {
            modifiers,
            events: vec![event],
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| answer = ui.input(super::asked_to_delete));
        answer
    };
    let delete = |modifiers| egui::Event::Key {
        key: egui::Key::Delete,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let (none, shift) = (egui::Modifiers::NONE, egui::Modifiers::SHIFT);

    assert_eq!(asked(delete(none), none), Some(false));
    assert_eq!(asked(delete(shift), shift), Some(true));
    assert_eq!(asked(egui::Event::Cut, shift), Some(true));
    assert_eq!(asked(egui::Event::Cut, egui::Modifiers::COMMAND), None);
}
