use super::{
    KeyOwner, MainWindow, forget_positions, handle_pending_actions, hold_back_keys,
    remember_selection, selection_on_return, settle_pending_selection, swap_in_relisted_files,
};
use crate::core::fs::{FileItem, MY_PC_PATH};
use crate::gui::windows::containers::enums::ItemViewerAction;
use crate::gui::windows::containers::structs::{RenameState, SplitSide, TabView};
use crate::gui::windows::structs::Navigation;
use eframe::egui::{Event, Key, Modifiers};
use std::path::{Path, PathBuf};

fn press(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn items(folder: &Path, names: &[&str]) -> Vec<FileItem> {
    names
        .iter()
        .map(|name| FileItem {
            name: name.to_string(),
            path: folder.join(name),
            ..Default::default()
        })
        .collect()
}

/* What drawing the list leaves behind. */
fn show(view: &mut TabView, folder: &Path, names: &[&str]) {
    view.nav.current = folder.to_path_buf();
    view.loaded_path = Some(folder.to_path_buf());
    view.files = items(folder, names);
    view.item_viewer_filter_state.cached_indices = (0..names.len()).collect();
    view.item_viewer_filter_state.last_files_len = names.len();
    view.item_viewer_filter_state.dirty = false;
}

fn renaming(path: PathBuf) -> Option<RenameState> {
    Some(RenameState {
        path,
        new_name: "new".to_string(),
        should_focus: true,
        validation_error_show: false,
    })
}

#[test]
fn a_dialog_keeps_the_keyboard_from_the_window_below() {
    let typed = vec![
        press(Key::Delete),
        press(Key::Escape),
        press(Key::Enter),
        Event::Text("a".to_string()),
        Event::Copy,
        Event::Paste("text".to_string()),
        Event::PointerGone,
    ];

    let mut events = typed.clone();
    assert!(hold_back_keys(&mut events, KeyOwner::Window).is_empty());
    assert_eq!(events, typed);

    let mut events = typed.clone();
    let held = hold_back_keys(&mut events, KeyOwner::Dialog);
    assert_eq!(events, [press(Key::Escape), Event::PointerGone]);
    assert_eq!(held.len(), typed.len() - events.len());

    let mut events = typed.clone();
    hold_back_keys(&mut events, KeyOwner::Menu);
    assert_eq!(
        events,
        [press(Key::Escape), press(Key::Enter), Event::PointerGone]
    );
}

#[test]
fn going_back_selects_what_was_selected_and_going_up_where_one_was() {
    let folder = PathBuf::from("/files");
    let child = folder.join("child");
    let mut view = TabView::new(
        Navigation::new(folder.clone()),
        crate::gui::utils::SortColumn::Name,
        true,
    );
    show(&mut view, &folder, &["child", "note"]);
    view.explorer_state
        .selected_paths
        .insert(folder.join("note"));
    view.explorer_state
        .navigation_history
        .insert(folder.clone(), child.clone());
    remember_selection(&mut view);

    assert_eq!(
        selection_on_return(&view, false),
        Some(vec![folder.join("note")])
    );
    assert_eq!(selection_on_return(&view, true), Some(vec![child.clone()]));

    view.explorer_state.selected_paths.clear();
    remember_selection(&mut view);
    assert_eq!(selection_on_return(&view, false), Some(vec![child]));
}

#[test]
fn leaving_before_the_list_came_keeps_the_remembered_selection() {
    let folder = PathBuf::from("/files");
    let mut view = TabView::new(
        Navigation::new(folder.clone()),
        crate::gui::utils::SortColumn::Name,
        true,
    );
    show(&mut view, &folder, &["note"]);
    let note = vec![folder.join("note")];
    view.explorer_state.selected_paths.extend(note.clone());
    remember_selection(&mut view);

    view.explorer_state.selected_paths.clear();
    view.explorer_state.pending_selection_paths = Some(note.clone());
    remember_selection(&mut view);
    assert_eq!(selection_on_return(&view, false), Some(note));
}

#[test]
fn a_selection_to_come_does_not_wait_for_items_that_are_gone() {
    let folder = PathBuf::from("/files");
    let mut view = TabView::new(
        Navigation::new(folder.clone()),
        crate::gui::utils::SortColumn::Name,
        true,
    );
    show(&mut view, &folder, &["here"]);
    let (here, gone) = (folder.join("here"), folder.join("gone"));

    view.explorer_state.pending_selection_paths = Some(vec![here.clone(), gone.clone()]);
    view.is_loading = true;
    settle_pending_selection(&mut view);
    let waiting = view.explorer_state.pending_selection_paths.as_ref();
    assert_eq!(waiting.map(Vec::len), Some(2));

    /* Complete, but the rows on screen are still those from before. */
    view.is_loading = false;
    view.item_viewer_filter_state.last_files_len = 0;
    settle_pending_selection(&mut view);
    let waiting = view.explorer_state.pending_selection_paths.as_ref();
    assert_eq!(waiting.map(Vec::len), Some(2));

    view.item_viewer_filter_state.last_files_len = 1;
    settle_pending_selection(&mut view);
    let waiting = view.explorer_state.pending_selection_paths.take();
    assert_eq!(waiting, Some(vec![here]));

    view.explorer_state.pending_selection_paths = Some(vec![gone]);
    settle_pending_selection(&mut view);
    assert_eq!(view.explorer_state.pending_selection_paths, None);
}

#[test]
fn selecting_everything_survives_a_list_that_just_became_shorter() {
    let folder = PathBuf::from("/files");
    let mut window = MainWindow::default();
    let view = window.active_tab_mut().view_mut(SplitSide::Primary);
    show(view, &folder, &["a", "b", "c"]);
    swap_in_relisted_files(view, items(&folder, &["a"]));
    assert_eq!(view.shown_files().count(), 0);

    handle_pending_actions(Some(ItemViewerAction::SelectAll), &mut window);
    handle_pending_actions(Some(ItemViewerAction::InvertSelection), &mut window);
    handle_pending_actions(
        Some(ItemViewerAction::Select(folder.join("c"))),
        &mut window,
    );

    /* Positions that outlived their list are no reason to fall over either. */
    let view = window.active_tab_mut().view_mut(SplitSide::Primary);
    view.item_viewer_filter_state.cached_indices = vec![0, 1, 2];
    assert_eq!(view.shown_files().count(), 1);
    forget_positions(view);
    assert_eq!(view.shown_files().count(), 0);
}

#[test]
fn typing_a_name_ends_when_its_item_is_no_longer_there() {
    let folder = PathBuf::from("/files");
    let mut window = MainWindow::default();
    show(
        window.active_tab_mut().view_mut(SplitSide::Primary),
        &folder,
        &["a"],
    );

    window.rename_state = renaming(folder.join("a"));
    window.forget_lost_waits();
    assert!(window.rename_state.is_some());

    /* A new item is renamed at once, before the list has it. */
    window.rename_state = renaming(folder.join("new"));
    let view = window.active_tab_mut().view_mut(SplitSide::Primary);
    view.is_loading = true;
    window.forget_lost_waits();
    assert!(window.rename_state.is_some());

    window
        .active_tab_mut()
        .view_mut(SplitSide::Primary)
        .is_loading = false;
    window.forget_lost_waits();
    assert!(window.rename_state.is_none());

    window.rename_state = renaming(PathBuf::from("/"));
    window.current_nav_mut().current = PathBuf::from(MY_PC_PATH);
    window.forget_lost_waits();
    assert!(window.rename_state.is_none());
}

#[test]
fn a_tab_opened_from_the_right_pane_has_the_focus_on_its_only_pane() {
    let mut window = MainWindow::default();
    window.focused_split = SplitSide::Secondary;
    window.open_new_tab_in_background(PathBuf::from("/background"));
    assert_eq!(window.focused_split, SplitSide::Secondary);
    window.open_new_tab(PathBuf::from("/front"));
    assert_eq!(window.focused_split, SplitSide::Primary);
    assert_eq!(window.current_nav().current, PathBuf::from("/front"));
}
