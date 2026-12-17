use super::{hand_off_tab, received_tab};
use crate::gui::utils::{SortColumn, SortKey};
use crate::gui::windows::containers::explorer_chrome::tab_insertion;
use crate::gui::windows::containers::structs::{
    GalleryThumbnailSize, ItemViewerDisplayMode, TabState,
};
use crate::gui::windows::structs::Navigation;
use eframe::egui::{Rect, pos2, vec2};
use std::path::PathBuf;

#[test]
fn a_moved_tab_keeps_its_folder_history_and_view() {
    let mut nav = Navigation::new(PathBuf::from("C:\\"));
    nav.go_to(PathBuf::from("C:\\Windows"));
    let mut tab = TabState::new(3, nav, SortColumn::Size, false);
    let view = &mut tab.primary_view;
    view.sort_keys = vec![
        SortKey {
            column: SortColumn::Size,
            ascending: false,
        },
        SortKey {
            column: SortColumn::Name,
            ascending: true,
        },
    ];
    view.display_mode = ItemViewerDisplayMode::Gallery;
    view.gallery_state
        .set_thumbnail_size(GalleryThumbnailSize::Large);
    view.item_viewer_filter_state.query = "log".into();
    let file = PathBuf::from("C:\\Windows\\notepad.exe");
    view.explorer_state.selected_paths.insert(file.clone());
    tab.split_view = Some(tab.primary_view.duplicate_as_new());

    let moved = received_tab(9, hand_off_tab(&tab));

    assert_eq!(moved.id, 9);
    let view = &moved.primary_view;
    assert_eq!(view.nav.current, PathBuf::from("C:\\Windows"));
    assert_eq!(view.nav.back, vec![PathBuf::from("C:\\")]);
    assert_eq!(view.sort_keys, tab.primary_view.sort_keys);
    assert!(!view.sort_ascending);
    assert_eq!(view.display_mode, ItemViewerDisplayMode::Gallery);
    assert_eq!(
        view.gallery_state.thumbnail_size,
        GalleryThumbnailSize::Large
    );
    assert_eq!(view.item_viewer_filter_state.query, "log");
    assert_eq!(
        view.explorer_state.pending_selection_paths,
        Some(vec![file])
    );
    assert!(moved.split_view.is_some());
}

#[test]
fn a_dropped_tab_goes_between_the_tabs_next_to_it() {
    let tabs: Vec<(u64, Rect)> = (0..3)
        .map(|i| {
            let corner = pos2(8.0 + 100.0 * i as f32, 8.0);
            (i, Rect::from_min_size(corner, vec2(100.0, 32.0)))
        })
        .collect();
    assert_eq!(tab_insertion(&tabs, -50.0), 0);
    assert_eq!(tab_insertion(&tabs, 40.0), 0);
    assert_eq!(tab_insertion(&tabs, 70.0), 1);
    assert_eq!(tab_insertion(&tabs, 900.0), 3);
}
