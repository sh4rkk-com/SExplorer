#[path = "../common/mod.rs"]
mod common;

use super::{
    MainWindow, active_tab_after_close, adopt_directory_settings, apply_directory_settings_to_view,
    directory_settings_snapshot_for_view, merge_directory_settings,
    persist_directory_settings_snapshot, prepare_file_location_navigation, swap_in_relisted_files,
    tab_index_for_id,
};
use crate::core::utils::tabs::update_tab_infos_cache;
use crate::gui::utils::{SortColumn, SortKey};
use crate::gui::windows::containers::grouping::{self, GroupBy};
use crate::gui::windows::containers::structs::SplitSide;
use crate::gui::windows::containers::structs::{
    GalleryThumbnailSize, ItemViewerDisplayMode, TabView,
};
use crate::gui::windows::native_ops::rename_item;
use crate::gui::windows::structs::{AppSettings, Navigation};
use std::path::PathBuf;

#[test]
fn closing_tabs_preserves_the_active_tab_or_selects_a_neighbor() {
    for (active, closed, expected) in [
        (2, 0, 'C'),
        (2, 1, 'C'),
        (2, 3, 'C'),
        (2, 2, 'D'),
        (3, 3, 'C'),
        (0, 0, 'B'),
    ] {
        let mut tabs = vec!['A', 'B', 'C', 'D'];
        tabs.remove(closed);
        let next_active = active_tab_after_close(active, closed, tabs.len());
        assert_eq!(tabs[next_active], expected);
    }

    assert_eq!(active_tab_after_close(0, 0, 1), 0);
    assert_eq!(active_tab_after_close(1, 0, 1), 0);
}

#[test]
fn tab_index_for_id_finds_known_and_ignores_stale_ids() {
    let ids = [3u64, 7, 9];
    assert_eq!(tab_index_for_id(ids.into_iter(), 7), Some(1));
    assert_eq!(tab_index_for_id(ids.into_iter(), 8), None);
    assert_eq!(tab_index_for_id(std::iter::empty(), 1), None);
}

#[test]
fn file_location_navigation_marks_tab_metadata_dirty() {
    let mut explorer = MainWindow::default();
    explorer.tab_infos_dirty = false;
    update_tab_infos_cache(
        &explorer.tabs,
        &mut explorer.tab_infos_cache,
        &mut explorer.tab_infos_dirty,
        &explorer.settings_window,
        &explorer.i18n,
    );

    let folder = PathBuf::from(r"C:\eden-test-location");
    let target = folder.join("target.txt");
    prepare_file_location_navigation(&mut explorer, folder.clone(), vec![target.clone()]);

    assert!(explorer.tab_infos_dirty);
    assert_eq!(explorer.current_nav().current, folder);
    assert_eq!(
        explorer
            .active_tab()
            .view(SplitSide::Primary)
            .explorer_state
            .pending_selection_paths,
        Some(vec![target])
    );

    update_tab_infos_cache(
        &explorer.tabs,
        &mut explorer.tab_infos_cache,
        &mut explorer.tab_infos_dirty,
        &explorer.settings_window,
        &explorer.i18n,
    );
    assert_eq!(explorer.tab_infos_cache[0].full_path, folder);
}

#[test]
fn rename_missing_source_returns_error() {
    common::init_com();
    assert!(rename_item(&common::missing_path("rename.txt"), "renamed.txt").is_err());
}

fn view_for(dir: &str) -> TabView {
    TabView::new(Navigation::new(PathBuf::from(dir)), SortColumn::Name, true)
}

fn remember(settings: &mut AppSettings, view: &TabView) -> bool {
    persist_directory_settings_snapshot(settings, directory_settings_snapshot_for_view(view))
}

#[test]
fn each_folder_reopens_with_its_own_sort_view_and_grouping() {
    let mut settings = AppSettings::default();
    let mut photos = view_for(&common::local_path(r"C:\sx-folder-memory\Photos").to_string_lossy());
    photos.sort_keys = vec![SortKey {
        column: SortColumn::Size,
        ascending: false,
    }];
    photos.sort_column = SortColumn::Size;
    photos.sort_ascending = false;
    photos.display_mode = ItemViewerDisplayMode::Gallery;
    photos
        .gallery_state
        .set_thumbnail_size(GalleryThumbnailSize::Large);
    grouping::set_group_by_for(&photos.nav.current, GroupBy::Type);
    assert!(remember(&mut settings, &photos));

    let mut other = view_for(&common::local_path(r"C:\sx-folder-memory\Music").to_string_lossy());
    apply_directory_settings_to_view(&mut other, &settings);
    assert_eq!(other.sort_column, SortColumn::Name);
    assert_eq!(other.display_mode, ItemViewerDisplayMode::Details);
    assert_eq!(grouping::group_by_for(&other.nav.current), GroupBy::None);

    let mut reopened = view_for(&common::retyped(r"C:\sx-folder-memory\Photos").to_string_lossy());
    apply_directory_settings_to_view(&mut reopened, &settings);
    assert_eq!(reopened.sort_column, SortColumn::Size);
    assert!(!reopened.sort_ascending);
    assert_eq!(reopened.display_mode, ItemViewerDisplayMode::Gallery);
    assert_eq!(
        reopened.gallery_state.thumbnail_size,
        GalleryThumbnailSize::Large
    );
    assert_eq!(grouping::group_by_for(&reopened.nav.current), GroupBy::Type);
}

#[test]
fn another_tab_on_the_folder_takes_the_new_view_and_does_not_undo_it() {
    let mut settings = AppSettings::default();
    let dir = r"C:\sx-folder-memory\Shared";
    let mut changed = view_for(dir);
    let mut other_tab = view_for(dir);
    apply_directory_settings_to_view(&mut other_tab, &settings);
    other_tab.item_viewer_filter_state.query = "invoice".to_string();
    changed.display_mode = ItemViewerDisplayMode::Gallery;
    assert!(remember(&mut settings, &changed));

    adopt_directory_settings(&mut other_tab, &settings, &Default::default());
    assert_eq!(other_tab.display_mode, ItemViewerDisplayMode::Gallery);
    assert_eq!(other_tab.item_viewer_filter_state.query, "invoice");
    assert!(!remember(&mut settings, &other_tab));
    assert_eq!(
        settings.directory_settings[0].display_mode,
        ItemViewerDisplayMode::Gallery
    );
}

#[test]
fn two_windows_keep_each_others_folder_views() {
    let entry = |dir: &str, column: SortColumn| {
        let mut view = view_for(dir);
        view.sort_column = column;
        directory_settings_snapshot_for_view(&view)
    };
    let old = vec![
        entry(r"C:\A", SortColumn::Size),
        entry(r"C:\B", SortColumn::Size),
    ];
    let ours = vec![
        entry(r"C:\A", SortColumn::Modified),
        entry(r"C:\B", SortColumn::Size),
    ];
    let theirs = vec![
        entry(r"C:\A", SortColumn::Size),
        entry(r"C:\B", SortColumn::Name),
        entry(r"C:\C", SortColumn::Size),
    ];
    let merged = merge_directory_settings(&old, &ours, &theirs);
    assert_eq!(merged.len(), 3);
    assert!(merged.contains(&ours[0]));
    assert!(merged.contains(&theirs[1]));
    assert!(merged.contains(&theirs[2]));

    /* A folder put back to its default look here stays gone. */
    assert_eq!(
        merge_directory_settings(&old, &old[1..], &old),
        old[1..].to_vec()
    );
}

#[test]
fn a_folder_left_at_its_default_look_is_not_stored() {
    let mut settings = AppSettings::default();
    let mut view = view_for(r"C:\sx-folder-memory\Untouched");
    apply_directory_settings_to_view(&mut view, &settings);
    assert!(!remember(&mut settings, &view));
    assert!(settings.directory_settings.is_empty());
}

#[test]
fn resetting_downloads_to_name_order_is_remembered_over_its_date_default() {
    let Some(downloads) = dirs::download_dir() else {
        return;
    };
    let mut settings = AppSettings::default();
    let mut view = TabView::new(Navigation::new(downloads.clone()), SortColumn::Name, true);
    apply_directory_settings_to_view(&mut view, &settings);
    assert_eq!(view.sort_column, SortColumn::Modified);
    assert_eq!(grouping::group_by_for(&downloads), GroupBy::DateModified);

    view.sort_keys = vec![SortKey {
        column: SortColumn::Name,
        ascending: true,
    }];
    view.sort_column = SortColumn::Name;
    view.sort_ascending = true;
    grouping::set_group_by_for(&downloads, GroupBy::None);
    assert!(remember(&mut settings, &view));

    let mut reopened = TabView::new(
        Navigation::new(downloads.clone()),
        SortColumn::Modified,
        false,
    );
    apply_directory_settings_to_view(&mut reopened, &settings);
    assert_eq!(reopened.sort_column, SortColumn::Name);
    assert!(reopened.sort_ascending);
    assert_eq!(grouping::group_by_for(&downloads), GroupBy::None);
}

fn listed(dir: &str, names: &[&str]) -> Vec<crate::core::fs::FileItem> {
    names
        .iter()
        .map(|name| {
            crate::core::fs::FileItem::new(
                name.to_string(),
                PathBuf::from(dir).join(name),
                false,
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
        })
        .collect()
}

#[test]
fn relisting_a_folder_keeps_the_selection_that_still_exists() {
    let dir = r"C:\sx-relist";
    let mut view = view_for(dir);
    view.files = listed(dir, &["a.txt", "b.txt", "c.txt"]);
    view.item_viewer_filter_state.dirty = false;
    let a = PathBuf::from(dir).join("a.txt");
    let b = PathBuf::from(dir).join("b.txt");
    view.explorer_state.selected_paths.insert(a.clone());
    view.explorer_state.selected_paths.insert(b.clone());

    swap_in_relisted_files(&mut view, listed(dir, &["a.txt", "c.txt", "d.txt"]));

    assert_eq!(view.files.len(), 3);
    assert!(view.explorer_state.selected_paths.contains(&a));
    assert!(!view.explorer_state.selected_paths.contains(&b));
    assert!(view.item_viewer_filter_state.dirty);
}

#[test]
fn ctrl_and_a_number_reach_the_tab_and_nine_the_last() {
    use super::numbered_tab;
    assert_eq!(numbered_tab(1, 3), Some(0));
    assert_eq!(numbered_tab(3, 3), Some(2));
    assert_eq!(numbered_tab(4, 3), None);
    assert_eq!(numbered_tab(9, 3), Some(2));
    assert_eq!(numbered_tab(9, 12), Some(11));
}
