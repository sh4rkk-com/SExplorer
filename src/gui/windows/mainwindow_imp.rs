use crate::core::drives::{get_drive_infos, is_raw_physical_drive_path};
use crate::core::fs::FileItem;
use crate::core::fs::{MY_RECYCLE_BIN_PATH, parallel_directory_scan, scan_dir_async};
use crate::core::i18n::I18n;
use crate::core::indexer::{
    DirectorySettingsSnapshot, WindowSizeMode, load_directory_settings, load_tags,
    save_app_settings, save_favorites, save_tags, save_theme_settings,
};
use crate::core::utils::files::resolve_shortcut_target;
use crate::core::utils::paths::same_path;
use crate::gui::MainWindow;
use crate::gui::explorer_style as xs;
use crate::gui::theme::{ThemeMode, ThemePalette, get_default_palette, set_palette};
use crate::gui::utils::{
    ClipboardFileRead, FileOpKind, SortColumn, SortKey, directory_child_paths, file_op_async,
    is_clipboard_cut, read_clipboard_files, restore_paths_native, selection_paths_after_paste,
    set_clipboard_files, show_copy_move_dialog, sort_files_by_keys,
};
use crate::gui::windows::about::draw_about_window;
use crate::gui::windows::containers::enums::{
    ItemViewerAction, ItemViewerContextAction, ItemViewerHeaderColumn, ItemViewerNavAction,
};
use crate::gui::windows::containers::itemviewer_navbar::open_default_terminal;
use crate::gui::windows::containers::structs::{
    Arrivals, FavoriteItem, FileOpCompletion, FileOpState, FilterState, GalleryThumbnailSize,
    ItemViewerColumnFitRequest, ItemViewerColumnState, ItemViewerDisplayMode,
    ItemViewerFolderSizeState, ItemViewerNavBarAction, RenameState, SidebarAction, SplitSide,
    TabState, TabView, TabsAction, TopbarAction,
};
use crate::gui::windows::customizetheme::draw_theme_customizer;
use crate::gui::windows::enums::{SettingsAction, ThemeCustomizerAction};
use crate::gui::windows::native_ops;
use crate::gui::windows::settings::{HOTKEYS, draw_settings_window, hotkey_pressed};
use crate::gui::windows::structs::{AppSettings, Navigation, ThemeCustomizer};
use crate::gui::windows::tab_moves::{hand_off_tab, received_tab};
use crate::gui::windows::updates::{draw_update_window, start_update_check};
use crate::gui::windows::windowsoverrides::toggle_full_screen;
use crate::gui::windows::windowsoverrides::{mark_clipboard_dirty, save_manual_window_size};
use crossbeam_channel::Receiver;
use crossbeam_channel::{Sender, unbounded};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/* How long opening a folder waits for all of it, how long one frame may spend on items
that keep coming, and how often a list still being read is looked at. */
const LISTING_PATIENCE: Duration = Duration::from_millis(40);
const LISTING_SLICE: Duration = Duration::from_millis(4);
const LISTING_POLL: Duration = Duration::from_millis(16);

pub(crate) fn default_column_state(settings: &AppSettings) -> ItemViewerColumnState {
    ItemViewerColumnState::from_saved_orders(
        settings.item_viewer_file_column_order.clone(),
        settings.item_viewer_drive_column_order.clone(),
        settings.recycle_bin_column_order.clone(),
        settings.item_viewer_file_column_sizes.clone(),
        settings.item_viewer_drive_column_sizes.clone(),
        settings.recycle_bin_column_sizes.clone(),
    )
}

/* What a folder looks like before the user changes anything: the global column
layout and sort, except where Explorer has its own folder default (Downloads opens
grouped by date, newest first). A saved snapshot equal to this is dropped. */
pub(crate) fn default_directory_settings_snapshot(
    directory: PathBuf,
    settings: &AppSettings,
) -> DirectorySettingsSnapshot {
    let group_by = crate::gui::windows::containers::grouping::folder_default_group_by(&directory);
    let (sort_column, sort_ascending) =
        if group_by == crate::gui::windows::containers::grouping::GroupBy::DateModified {
            (SortColumn::Modified, false)
        } else {
            (settings.sort_column, settings.sort_ascending)
        };
    /* Read back through the column state so the comparison sees the same
    normalized orders a loaded folder ends up with. */
    let columns = default_column_state(settings);

    DirectorySettingsSnapshot {
        directory,
        item_viewer_file_column_order: columns.file_column_order,
        item_viewer_drive_column_order: columns.drive_column_order,
        recycle_bin_column_order: columns.recycle_bin_column_order,
        item_viewer_file_column_sizes: columns.file_column_sizes,
        item_viewer_drive_column_sizes: columns.drive_column_sizes,
        recycle_bin_column_sizes: columns.recycle_bin_column_sizes,
        filter_query: String::new(),
        display_mode: ItemViewerDisplayMode::Details,
        gallery_thumbnail_size: GalleryThumbnailSize::Medium,
        sort_column,
        sort_ascending,
        sort_keys: vec![SortKey {
            column: sort_column,
            ascending: sort_ascending,
        }],
    }
}

pub(crate) fn directory_settings_snapshot_for_view(view: &TabView) -> DirectorySettingsSnapshot {
    DirectorySettingsSnapshot {
        directory: view.nav.current.clone(),
        item_viewer_file_column_order: view.column_state.file_column_order.clone(),
        item_viewer_drive_column_order: view.column_state.drive_column_order.clone(),
        recycle_bin_column_order: view.column_state.recycle_bin_column_order.clone(),
        item_viewer_file_column_sizes: view.column_state.file_column_sizes.clone(),
        item_viewer_drive_column_sizes: view.column_state.drive_column_sizes.clone(),
        recycle_bin_column_sizes: view.column_state.recycle_bin_column_sizes.clone(),
        /* A search belongs to the tab it was typed in; Explorer never reopens a
        folder with one. */
        filter_query: String::new(),
        display_mode: view.display_mode,
        gallery_thumbnail_size: view.gallery_state.thumbnail_size,
        sort_column: view.sort_column,
        sort_ascending: view.sort_ascending,
        sort_keys: view.sort_keys.clone(),
    }
}

/* Between copied paths. */
const LINE_END: &str = if cfg!(windows) { "\r\n" } else { "\n" };

pub(crate) fn apply_directory_settings_to_view(view: &mut TabView, settings: &AppSettings) {
    let snapshot = settings
        .directory_settings
        .iter()
        .find(|entry| same_path(&entry.directory, &view.nav.current))
        .cloned()
        .unwrap_or_else(|| default_directory_settings_snapshot(view.nav.current.clone(), settings));
    apply_directory_snapshot(view, snapshot);
}

pub(crate) fn apply_directory_snapshot(view: &mut TabView, snapshot: DirectorySettingsSnapshot) {
    view.column_state = ItemViewerColumnState::from_saved_orders(
        snapshot.item_viewer_file_column_order,
        snapshot.item_viewer_drive_column_order,
        snapshot.recycle_bin_column_order,
        snapshot.item_viewer_file_column_sizes,
        snapshot.item_viewer_drive_column_sizes,
        snapshot.recycle_bin_column_sizes,
    );
    view.item_viewer_filter_state = FilterState::default();
    view.display_mode = snapshot.display_mode;
    view.gallery_state = Default::default();
    view.gallery_state
        .set_thumbnail_size(snapshot.gallery_thumbnail_size);
    view.sort_keys = if snapshot.sort_keys.is_empty() {
        vec![SortKey {
            column: snapshot.sort_column,
            ascending: snapshot.sort_ascending,
        }]
    } else {
        snapshot.sort_keys
    };
    let primary = view.sort_keys[0];
    view.sort_column = primary.column;
    view.sort_ascending = primary.ascending;
}

/* Shows an already open folder the way it was just set elsewhere, keeping this
view's own search. */
pub(crate) fn adopt_directory_settings(
    view: &mut TabView,
    settings: &AppSettings,
    tag_counts: &std::collections::HashMap<PathBuf, usize>,
) {
    let search = std::mem::take(&mut view.item_viewer_filter_state);
    apply_directory_settings_to_view(view, settings);
    view.item_viewer_filter_state = search;
    view.item_viewer_filter_state.dirty = true;
    sort_files_by_keys(&mut view.files, &view.sort_keys, tag_counts);
}

pub(crate) fn persist_directory_settings_snapshot(
    settings: &mut AppSettings,
    snapshot: DirectorySettingsSnapshot,
) -> bool {
    let default_snapshot =
        default_directory_settings_snapshot(snapshot.directory.clone(), settings);
    let entries = &mut settings.directory_settings;
    let existing = entries
        .iter()
        .position(|entry| same_path(&entry.directory, &snapshot.directory));

    if snapshot == default_snapshot {
        return match existing {
            Some(pos) => {
                entries.remove(pos);
                true
            }
            None => false,
        };
    }

    match existing {
        Some(pos) if entries[pos] == snapshot => false,
        Some(pos) => {
            entries[pos] = snapshot;
            true
        }
        None => {
            entries.push(snapshot);
            true
        }
    }
}

/* Several SExplorer windows share one settings file. A folder this window changed
since it last read the file keeps this window's view; every other folder takes
what is on disk, so no window undoes what another one saved. */
pub(crate) fn merge_directory_settings(
    last_read: &[DirectorySettingsSnapshot],
    ours: &[DirectorySettingsSnapshot],
    on_disk: &[DirectorySettingsSnapshot],
) -> Vec<DirectorySettingsSnapshot> {
    let find = |entries: &[DirectorySettingsSnapshot], directory: &Path| {
        entries
            .iter()
            .find(|entry| same_path(&entry.directory, directory))
            .cloned()
    };
    let mut merged: Vec<DirectorySettingsSnapshot> = Vec::new();
    for entry in on_disk.iter().chain(ours) {
        let directory = &entry.directory;
        if find(&merged, directory).is_some() {
            continue;
        }
        let our_view = find(ours, directory);
        let chosen = if our_view != find(last_read, directory) {
            our_view
        } else {
            find(on_disk, directory)
        };
        merged.extend(chosen);
    }
    merged
}

/* Puts a finished re-listing of the same folder in place of the old one. Items
that are gone leave the selection; the view finds the rows in use again when it is drawn. */
pub(crate) fn swap_in_relisted_files(view: &mut TabView, files: Vec<FileItem>) {
    let present: std::collections::HashSet<&Path> =
        files.iter().map(|f| f.path.as_path()).collect();
    view.explorer_state
        .selected_paths
        .retain(|path| present.contains(path.as_path()));
    drop(present);
    view.files = files;
    forget_positions(view);
}

/* Positions in a list mean nothing in the next one, which may be shorter. */
fn forget_positions(view: &mut TabView) {
    view.item_viewer_filter_state.cached_indices.clear();
    view.item_viewer_filter_state.dirty = true;
}

/* Keeps what is selected in the folder a view shows, for when the view comes back to it. */
fn remember_selection(view: &mut TabView) {
    /* Finding a selection again takes time with every item in it. */
    const MOST: usize = 200;
    let state = &mut view.explorer_state;
    /* Left again before the list was there to select anything. */
    if state.pending_selection_paths.is_some() && state.selected_paths.is_empty() {
        return;
    }
    let Some(folder) = view.loaded_path.clone() else {
        return;
    };
    if state.selected_paths.is_empty() || state.selected_paths.len() > MOST {
        state.left_selections.remove(&folder);
    } else {
        let selected = state.selected_paths.iter().cloned().collect();
        state.left_selections.insert(folder, selected);
    }
}

/* Going up selects the folder one comes from; going back what was selected there before. */
fn selection_on_return(view: &TabView, going_up: bool) -> Option<Vec<PathBuf>> {
    let state = &view.explorer_state;
    let folder = &view.nav.current;
    let come_from = state
        .navigation_history
        .get(folder)
        .map(|child| vec![child.clone()]);
    if going_up {
        return come_from;
    }
    state.left_selections.get(folder).cloned().or(come_from)
}

/* The part of a selection to come that a finished list can still fulfil. */
fn settle_pending_selection(view: &mut TabView) {
    if !view.is_settled() {
        return;
    }
    let Some(mut pending) = view.explorer_state.pending_selection_paths.take() else {
        return;
    };
    let present: std::collections::HashSet<&Path> =
        view.shown_files().map(|file| file.path.as_path()).collect();
    pending.retain(|path| present.contains(path.as_path()));
    view.explorer_state.pending_selection_paths = Some(pending).filter(|paths| !paths.is_empty());
}

impl Drop for MainWindow {
    fn drop(&mut self) {
        self.cleanup_resources();
        #[cfg(not(windows))]
        {
            if let Some(page) = &self.everything {
                page.finish();
            }
            crate::core::file_dialogs::set_has_window(false);
            crate::core::window_family::unregister_window();
            crate::core::utils::clipboard::hand_over_clipboard();
        }
    }
}

impl MainWindow {
    const COLUMN_SETTINGS_SAVE_DEBOUNCE: Duration = Duration::from_secs(1);

    fn is_submitted_filename_valid(name: &str) -> bool {
        native_ops::is_valid_name(name)
    }

    /* Shows a place in the view that was used last. */
    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) fn go_to_place(&mut self, path: PathBuf) {
        if self.current_nav().current != path {
            open_path_in_explorer(self, path);
        }
    }

    pub fn current_nav(&self) -> &Navigation {
        &self.active_tab().view(self.focused_split).nav
    }

    pub fn current_nav_mut(&mut self) -> &mut Navigation {
        let side = self.focused_split;
        &mut self.active_tab_mut().view_mut(side).nav
    }

    pub fn open_new_tab(&mut self, path: PathBuf) {
        self.settings_window
            .current_settings
            .unremembered_tabs
            .retain(|excluded| excluded != &path);
        let nav = Navigation::new(path);
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let (sort_column, sort_ascending) = {
            let view = self.active_tab().view(self.focused_split);
            (view.sort_column, view.sort_ascending)
        };
        self.tabs
            .push(TabState::new(id, nav, sort_column, sort_ascending));
        let current_settings = self.settings_window.current_settings.clone();
        apply_directory_settings_to_view(
            &mut self.tabs.last_mut().unwrap().primary_view,
            &current_settings,
        );
        self.active_tab = self.tabs.len() - 1;
        self.focused_split = SplitSide::Primary;
        self.mark_tab_infos_dirty();
    }

    pub fn open_new_tab_in_background(&mut self, path: PathBuf) {
        let (active_tab, focused_split) = (self.active_tab, self.focused_split);
        self.open_new_tab(path);
        self.active_tab = active_tab;
        self.focused_split = focused_split;
    }

    pub fn open_startup_paths(&mut self, paths: &[PathBuf]) {
        let Some(first_path) = paths.first() else {
            return;
        };

        let pinned_count = self.settings_window.current_settings.pinned_tabs.len();
        if pinned_count == 0 {
            self.tabs[0].primary_view.nav = Navigation::new(first_path.clone());
            self.active_tab = 0;
            self.focused_split = SplitSide::Primary;
            self.load_path();
        } else {
            self.open_new_tab(first_path.clone());
            self.load_path();
        }

        for path in paths.iter().skip(1) {
            self.open_new_tab(path.clone());
        }

        if pinned_count > 0 {
            self.active_tab = pinned_count;
            self.focused_split = SplitSide::Primary;
            self.pending_tab_scroll_id = self.tabs.get(self.active_tab).map(|tab| tab.id);
            self.load_path();
        } else {
            self.active_tab = 0;
            self.focused_split = SplitSide::Primary;
            self.pending_tab_scroll_id = self.tabs.first().map(|tab| tab.id);
        }
        self.mark_tab_infos_dirty();
    }

    pub fn default_favorites(&self) -> Vec<FavoriteItem> {
        let mut favorites = Vec::new();
        if let Some(home) = dirs::home_dir() {
            let desktop = home.join("Desktop");
            favorites.push(FavoriteItem {
                path: desktop,
                label: "Desktop".to_string(),
            });
            let documents = home.join("Documents");
            favorites.push(FavoriteItem {
                path: documents,
                label: "Documents".to_string(),
            });
            let downloads = home.join("Downloads");
            favorites.push(FavoriteItem {
                path: downloads,
                label: "Downloads".to_string(),
            });
            let pictures = home.join("Pictures");
            favorites.push(FavoriteItem {
                path: pictures,
                label: "Pictures".to_string(),
            });
        }
        favorites
    }

    pub fn toggle_sort(&mut self, col: SortColumn, additive: bool, remove: bool) {
        let side = self.focused_split;
        let sort_keys = {
            let view = self.active_tab_mut().view_mut(side);
            if remove {
                view.sort_keys.retain(|key| key.column != col);
                if view.sort_keys.is_empty() {
                    view.sort_keys.push(SortKey {
                        column: SortColumn::Name,
                        ascending: true,
                    });
                }
            } else if additive {
                if let Some(key) = view.sort_keys.iter_mut().find(|key| key.column == col) {
                    key.ascending = !key.ascending;
                } else {
                    view.sort_keys.push(SortKey {
                        column: col,
                        ascending: true,
                    });
                }
            } else {
                let ascending = view
                    .sort_keys
                    .first()
                    .filter(|key| key.column == col)
                    .map(|key| !key.ascending)
                    .unwrap_or(true);
                view.sort_keys = vec![SortKey {
                    column: col,
                    ascending,
                }];
            }
            let primary = view.sort_keys[0];
            view.sort_column = primary.column;
            view.sort_ascending = primary.ascending;
            view.sort_keys.clone()
        };

        let tag_counts = self.tag_counts_for_sort_keys(&sort_keys);
        sort_files_by_keys(
            &mut self.active_tab_mut().view_mut(side).files,
            &sort_keys,
            &tag_counts,
        );
        /* The visible indices point into `files`, so they follow the new order. */
        self.active_tab_mut()
            .view_mut(side)
            .item_viewer_filter_state
            .dirty = true;

        self.remember_view_settings(side);
        self.save_app_settings_to_disk();
    }

    /* Stores how the active tab shows its folder. The view belongs to the folder,
    so every other tab and split showing it takes the change at once; left alone
    they would store their old view over it as soon as they are drawn. */
    pub(crate) fn remember_view_settings(&mut self, side: SplitSide) -> bool {
        let source = (self.active_tab, side);
        let view = self.active_tab().view(side);
        let directory = view.nav.current.clone();
        let snapshot = directory_settings_snapshot_for_view(view);
        if !persist_directory_settings_snapshot(
            &mut self.settings_window.current_settings,
            snapshot,
        ) {
            return false;
        }

        let sort_keys = self.active_tab().view(side).sort_keys.clone();
        let tag_counts = self.tag_counts_for_sort_keys(&sort_keys);
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let views = std::iter::once((SplitSide::Primary, &mut tab.primary_view)).chain(
                tab.split_view
                    .as_mut()
                    .map(|view| (SplitSide::Secondary, view)),
            );
            for (view_side, view) in views {
                if (index, view_side) != source && same_path(&view.nav.current, &directory) {
                    adopt_directory_settings(
                        view,
                        &self.settings_window.current_settings,
                        &tag_counts,
                    );
                }
            }
        }
        true
    }

    /* Takes over folder views that other SExplorer windows saved meanwhile. */
    pub(crate) fn sync_directory_settings(&mut self) {
        let Some(on_disk) = load_directory_settings() else {
            return;
        };
        let settings = &mut self.settings_window.current_settings;
        settings.directory_settings = merge_directory_settings(
            &self.saved_directory_settings,
            &settings.directory_settings,
            &on_disk,
        );
        self.saved_directory_settings = on_disk;
        crate::gui::windows::containers::grouping::reload_group_choices();
        if let Some(tags) = load_tags() {
            self.tags_state.adopt(tags);
        }
    }

    pub(crate) fn save_app_settings_to_disk(&mut self) {
        self.sync_directory_settings();
        let tabs_to_save = if self.settings_window.current_settings.remember_open_tabs {
            self.tabs
                .iter()
                .map(|tab| tab.primary_view.nav.current.clone())
                .filter(|path| {
                    !self
                        .settings_window
                        .current_settings
                        .unremembered_tabs
                        .iter()
                        .any(|excluded| excluded == path)
                })
                .collect::<Vec<_>>()
        } else {
            self.settings_window.current_settings.pinned_tabs.clone()
        };
        let remembered_active_tab = if self.settings_window.current_settings.remember_open_tabs {
            self.tabs
                .get(self.active_tab)
                .map(|tab| tab.primary_view.nav.current.clone())
        } else {
            None
        };
        save_app_settings(
            self.settings_window
                .current_settings
                .folder_scanning_enabled,
            self.settings_window
                .current_settings
                .show_hidden_files_folders,
            self.settings_window.current_settings.show_item_viewer_icons,
            self.settings_window
                .current_settings
                .windows_context_menu_enabled,
            self.settings_window.current_settings.extra_actions_bar,
            &self.settings_window.current_settings.window_size_mode,
            &self.settings_window.current_settings.start_path,
            Some(match self.theme {
                ThemeMode::Dark => "dark",
                ThemeMode::Light => "light",
            }),
            &tabs_to_save,
            self.settings_window.current_settings.remember_open_tabs,
            &self.settings_window.current_settings.unremembered_tabs,
            remembered_active_tab.as_ref(),
            self.settings_window.current_settings.time_format_24h,
            self.settings_window.current_settings.sort_column,
            self.settings_window.current_settings.sort_ascending,
            &self.settings_window.current_settings.language,
            self.settings_window.current_settings.date_style,
            &self
                .settings_window
                .current_settings
                .item_viewer_file_column_order,
            &self
                .settings_window
                .current_settings
                .item_viewer_drive_column_order,
            &self
                .settings_window
                .current_settings
                .recycle_bin_column_order,
            &self
                .settings_window
                .current_settings
                .item_viewer_file_column_sizes,
            &self
                .settings_window
                .current_settings
                .item_viewer_drive_column_sizes,
            &self
                .settings_window
                .current_settings
                .recycle_bin_column_sizes,
            &self.settings_window.current_settings.directory_settings,
            &self.settings_window.current_settings.hotkey_values,
        );
        self.saved_directory_settings = self
            .settings_window
            .current_settings
            .directory_settings
            .clone();
    }

    pub fn save_remembered_tabs_if_enabled(&mut self) {
        if self.settings_window.current_settings.remember_open_tabs {
            self.save_app_settings_to_disk();
        }
    }

    pub(crate) fn save_or_defer_column_settings_to_disk(&mut self, finished: bool) {
        if finished {
            self.column_settings_save_due = None;
            self.save_app_settings_to_disk();
        } else {
            self.column_settings_save_due =
                Some(Instant::now() + Self::COLUMN_SETTINGS_SAVE_DEBOUNCE);
        }
    }

    pub(crate) fn flush_pending_column_settings_save(&mut self, ctx: &egui::Context) {
        let Some(due) = self.column_settings_save_due else {
            return;
        };

        let now = Instant::now();
        if now >= due {
            self.column_settings_save_due = None;
            self.save_app_settings_to_disk();
        } else {
            ctx.request_repaint_after(due - now);
        }
    }

    pub(crate) fn tag_counts_for_sort_keys(
        &self,
        keys: &[SortKey],
    ) -> std::collections::HashMap<PathBuf, usize> {
        if keys.iter().any(|key| key.column == SortColumn::Tags) {
            self.tags_state.tag_count_map()
        } else {
            std::collections::HashMap::new()
        }
    }

    // Polls the background file-operation workers and, once one is over, runs its
    // post-step and reloads.
    pub fn handle_file_op_progress(&mut self, ctx: &egui::Context) {
        let mut ended = Vec::new();
        let mut running = std::mem::take(&mut self.earlier_file_ops);
        running.extend(self.file_op.take());
        for mut state in running {
            match state.poll() {
                Some(result) => ended.push((state, result)),
                None => self.start_file_op(state),
            }
        }
        for (state, (cancelled, error)) in ended {
            if let Some(e) = error {
                if cancelled {
                    eprintln!("File operation cancelled: {}", e);
                } else {
                    eprintln!("File operation failed: {}", e);
                    /* On Windows the shell has already told. */
                    #[cfg(not(windows))]
                    native_ops::tell("The operation could not be completed", &e);
                }
            }
            self.run_file_op_completion(state.completion, state.did);
            ctx.request_repaint();
        }
    }

    /* As in Explorer, an operation does not wait for the one before it. */
    fn start_file_op(&mut self, state: FileOpState) {
        self.earlier_file_ops.extend(self.file_op.replace(state));
    }

    // Post-processing after a background file operation completes (UI thread).
    // Tag bookkeeping differs per operation; the view is always reloaded.
    fn run_file_op_completion(
        &mut self,
        completion: FileOpCompletion,
        did: Option<crate::core::undo::UndoOp>,
    ) {
        use crate::core::undo::UndoOp;
        match completion {
            FileOpCompletion::Delete { paths, recycled } => {
                if recycled {
                    let record = did.unwrap_or_else(|| {
                        UndoOp::Recycled(crate::core::undo::recycled_paths(&paths, &|p: &Path| {
                            p.exists()
                        }))
                    });
                    self.undo_history.record(record);
                }
                // Prune tags only for paths that are actually gone, so a partial
                // delete or cancellation doesn't drop tags for surviving files.
                let mut tags_changed = false;
                for path in &paths {
                    if std::fs::symlink_metadata(path).is_err() {
                        tags_changed |= self.tags_state.remove_path_prefix(path);
                    }
                }
                if tags_changed {
                    self.persist_tags();
                }
            }
            FileOpCompletion::RenameAll { changes, steps } => {
                let happened = steps
                    .first()
                    .is_some_and(|(from, to)| !from.exists() || to.exists());
                if happened {
                    self.undo_history
                        .record(crate::core::undo::UndoOp::RenamedAll(steps));
                    let mut tags_changed = false;
                    for change in &changes {
                        tags_changed |= self.tags_state.remap_path_prefix(&change.from, &change.to);
                    }
                    if tags_changed {
                        self.persist_tags();
                    }
                    let side = self.focused_split;
                    self.active_tab_mut()
                        .view_mut(side)
                        .explorer_state
                        .pending_selection_paths =
                        Some(changes.into_iter().map(|change| change.to).collect());
                }
            }
            FileOpCompletion::Rename { original, current } => {
                if did.is_some() {
                    self.finish_rename(original, current);
                }
            }
            FileOpCompletion::Undo { op, redo } => {
                let reversal =
                    did.unwrap_or_else(|| crate::core::undo::reversal_of(&op, |p| p.exists()));
                self.undo_history.finish(reversal, redo);
            }
            FileOpCompletion::Paste {
                sources,
                target_dir,
                before_entries,
                is_cut,
            } => {
                let record = did.unwrap_or_else(|| {
                    if is_cut {
                        UndoOp::Moved(crate::core::undo::moved_pairs(&sources, &target_dir, |p| {
                            p.exists()
                        }))
                    } else {
                        UndoOp::Created(crate::core::undo::created_entries(
                            &directory_child_paths(&target_dir),
                            &before_entries,
                        ))
                    }
                });
                let mut arrived: Vec<PathBuf> = Vec::new();
                match &record {
                    UndoOp::Moved(pairs) => {
                        let mut tags_changed = false;
                        for (from, to) in pairs {
                            tags_changed |= self.tags_state.remap_path_prefix(from, to);
                            arrived.push(to.clone());
                        }
                        if tags_changed {
                            self.persist_tags();
                        }
                        /* What was cut is used up once it has been pasted. */
                        if self.clipboard_is_cut
                            && pairs
                                .iter()
                                .any(|(from, _)| self.clipboard_paths.contains(from))
                        {
                            crate::gui::utils::clear_clipboard_files(self.hwnd);
                            mark_clipboard_dirty();
                        }
                    }
                    UndoOp::Created(paths) => arrived.extend(paths.iter().cloned()),
                    _ => {}
                }
                self.undo_history.record(record);
                arrived.retain(|path| path.parent().is_some_and(|dir| same_path(dir, &target_dir)));
                let pasted = if arrived.is_empty() {
                    selection_paths_after_paste(&target_dir, &before_entries, &sources)
                } else {
                    arrived
                };
                let into_current_folder = same_path(
                    &self.active_tab().view(self.focused_split).nav.current,
                    &target_dir,
                );
                if into_current_folder && !pasted.is_empty() {
                    let side = self.focused_split;
                    self.active_tab_mut()
                        .view_mut(side)
                        .explorer_state
                        .pending_selection_paths = Some(pasted);
                }
            }
        }
        self.load_path();
    }

    fn apply_item_viewer_column_order(
        &mut self,
        side: SplitSide,
        is_drive_view: bool,
        is_recycle_bin_view: bool,
        order: &[ItemViewerHeaderColumn],
    ) {
        let view = self.active_tab_mut().view_mut(side);
        let current_order = view
            .column_state
            .order_mut(is_drive_view, is_recycle_bin_view);
        current_order.clear();
        current_order.extend_from_slice(order);
        view.column_state.layout_generation = view.column_state.layout_generation.wrapping_add(1);
    }

    pub fn load_path(&mut self) {
        self.load_view(self.focused_split);
    }

    /* Follows the search box: typing searches everything below the folder, clearing it
    brings the folder's own list back. */
    pub(crate) fn update_searches(&mut self, ctx: &egui::Context) {
        const TYPING_PAUSE: f64 = 0.25;
        for side in [SplitSide::Primary, SplitSide::Secondary] {
            if side == SplitSide::Secondary && self.active_tab().split_view.is_none() {
                continue;
            }
            let view = self.active_tab().view(side);
            let wanted = self.wanted_search(view);
            let running = view.search.as_ref().map(|search| &search.request);
            if wanted.as_ref() == running {
                continue;
            }
            let Some(request) = wanted else {
                self.active_tab_mut().view_mut(side).search = None;
                self.load_view(side);
                continue;
            };
            let typed = ctx.input(|i| i.time) - view.item_viewer_filter_state.last_input_time;
            if typed < TYPING_PAUSE {
                ctx.request_repaint_after(Duration::from_secs_f64(TYPING_PAUSE - typed));
                continue;
            }
            self.search_view(side, request);
        }
    }

    fn wanted_search(&self, view: &TabView) -> Option<crate::core::search::SearchRequest> {
        let query = view.item_viewer_filter_state.query.trim();
        let folder = &view.nav.current;
        let searchable = !view.nav.is_root()
            && !crate::core::launch::is_virtual_path(folder)
            && !crate::core::portable::is_portable_path(folder)
            && !is_raw_physical_drive_path(folder);
        (searchable && !query.is_empty()).then(|| crate::core::search::SearchRequest {
            folder: folder.clone(),
            query: query.to_string(),
            include_hidden: self
                .settings_window
                .current_settings
                .show_hidden_files_folders,
        })
    }

    /* What already matches stays on screen; the rest joins as it is found. Repeating the
    same search, after a change on disk, swaps its results in once complete. */
    fn search_view(&mut self, side: SplitSide, request: crate::core::search::SearchRequest) {
        let settings = &self.settings_window.current_settings;
        let (search, rx) = crate::core::search::start_search(
            request,
            settings.date_style,
            settings.time_format_24h,
            crate::gui::windows::windowsoverrides::request_repaint,
        );
        let view = self.active_tab_mut().view_mut(side);
        let again = view
            .search
            .as_ref()
            .is_some_and(|running| running.request == search.request);
        view.arrivals = Arrivals::begin(again);
        if !again {
            let query = crate::core::search::NameQuery::new(&search.request.query);
            view.files.retain(|file| query.matches(&file.name));
            forget_positions(view);
        }
        view.search = Some(search);
        view.rx = Some(rx);
        view.is_loading = true;
    }

    pub(crate) fn load_view(&mut self, side: SplitSide) {
        let (current_path, is_root) = {
            let view = self.active_tab().view(side);
            (view.nav.current.clone(), view.nav.is_root())
        };

        let running = self.active_tab().view(side).search.as_ref();
        if let Some(request) = running.map(|search| search.request.clone()) {
            if request.folder == current_path {
                self.search_view(side, request);
                return;
            }
            self.active_tab_mut().view_mut(side).search = None;
        }

        let in_place = !is_root
            && current_path.to_string_lossy() != MY_RECYCLE_BIN_PATH
            && !is_raw_physical_drive_path(&current_path)
            && self.active_tab().view(side).loaded_path.as_deref() == Some(current_path.as_path());
        if !in_place {
            self.sync_directory_settings();
            remember_selection(self.active_tab_mut().view_mut(side));
        }
        let current_settings = self.settings_window.current_settings.clone();

        {
            let view = self.active_tab_mut().view_mut(side);
            view.loaded_path = Some(current_path.clone());
            view.rx = None;
            view.directory_change_rx = None;
            view.directory_watcher = None;
            view.directory_change_debounce = Default::default();
            view.size_req_tx = None;
            view.size_rx = None;
            view.pending_size_queue.clear();
            view.pending_size_set.clear();
            view.is_loading = false;
            view.arrivals = Arrivals::begin(in_place);
            if !in_place {
                apply_directory_settings_to_view(view, &current_settings);
                view.files.clear();
                view.explorer_state.selected_paths.clear();
                view.explorer_state.selection_anchor = None;
                view.explorer_state.selection_focus = None;
                forget_positions(view);
            }
        }
        if !in_place {
            /* The other half of a split view keeps the sizes it shows. */
            let tab = &self.tabs[self.active_tab];
            let other = match side {
                SplitSide::Primary => tab.split_view.as_ref().map(|view| &view.nav.current),
                SplitSide::Secondary => Some(&tab.primary_view.nav.current),
            };
            self.folder_sizes.retain(|path, _| {
                other.is_some_and(|shown| path.parent() == Some(shown.as_path()))
            });
            self.file_size_text_cache.clear();
            self.folder_size_text_cache.clear();
            self.drive_size_text_cache.clear();
        }

        if is_raw_physical_drive_path(&current_path) {
            self.active_tab_mut()
                .view_mut(side)
                .explorer_state
                .non_ntfs_popup_path = Some(current_path.clone());
            return;
        }

        if current_path.to_string_lossy() == MY_RECYCLE_BIN_PATH {
            self.load_recycle_bin_view(side);
            return;
        }

        if is_root {
            let sort_keys = self.active_tab().view(side).sort_keys.clone();
            let tag_counts = self.tag_counts_for_sort_keys(&sort_keys);
            let view = self.active_tab_mut().view_mut(side);
            for d in get_drive_infos() {
                let label = d.display;
                let path = d.path;
                if let (Some(total), Some(free)) = (d.total_space, d.free_space) {
                    view.files.push(FileItem::with_drive_info(
                        label, path, true, false, None, None, None, None, None, None, None, None,
                        None, total, free,
                    ));
                } else {
                    view.files.push(FileItem::new(
                        label, path, true, false, None, None, None, None, None, None, None, None,
                        None,
                    ));
                }
            }

            sort_files_by_keys(&mut view.files, &sort_keys, &tag_counts);
            return;
        }

        let folder_scanning_enabled = self
            .settings_window
            .current_settings
            .folder_scanning_enabled;
        let shutdown = Arc::clone(&self.shutdown);
        let (date_style, time_format_24h) = {
            let settings = &self.settings_window.current_settings;
            (settings.date_style, settings.time_format_24h)
        };
        let view = self.active_tab_mut().view_mut(side);
        let (directory_change_tx, directory_change_rx) = unbounded();
        view.directory_watcher = match crate::core::fs::watch_directory(
            &current_path,
            directory_change_tx,
            crate::gui::windows::windowsoverrides::request_animation_frame,
        ) {
            Ok(watcher) => Some(watcher),
            /* Home and the like are no folders. */
            Err(_) if crate::core::launch::is_virtual_path(&current_path) => None,
            Err(error) => {
                eprintln!(
                    "Failed to watch directory {}: {error}",
                    current_path.display()
                );
                None
            }
        };
        view.directory_change_rx = Some(directory_change_rx);
        /* Listed only once it is watched, or a change in between would go unnoticed. */
        let (tx, rx) = unbounded();
        scan_dir_async(current_path, tx, date_style, time_format_24h);
        view.rx = Some(rx);
        view.is_loading = true;

        // Setup folder size calculation channels only if folder scanning is enabled
        if folder_scanning_enabled {
            let (size_req_tx, size_req_rx) = unbounded::<PathBuf>();
            let (size_done_tx, size_done_rx) = unbounded::<(PathBuf, u64, bool)>();
            view.size_req_tx = Some(size_req_tx);
            view.size_rx = Some(size_done_rx);

            // Spawn a thread pool to handle folder size requests in parallel
            let num_threads = num_cpus::get().clamp(2, 8); // more only wait for the same drive
            view.size_threads =
                calculate_folder_sizes_parallel(size_req_rx, size_done_tx, shutdown, num_threads);
        }

        /* Nearly every folder is read in less time than one frame takes, so it replaces the
        old one at once instead of flashing an empty list first. */
        if !in_place {
            self.take_in_listing(side, LISTING_PATIENCE);
        }
    }

    // Reload visible directory views when an external process changes them.
    // Events are coalesced because a single operation commonly produces
    // several filesystem notifications.
    pub(crate) fn refresh_changed_directories(&mut self, ctx: &egui::Context) {
        let now = std::time::Instant::now();
        let mut changed_sides = Vec::new();
        /* A drive that comes or goes covers or uncovers folders without another word. */
        let drives_changed = crate::core::drives::consume_drive_list_dirty();
        for side in [SplitSide::Primary, SplitSide::Secondary] {
            if side == SplitSide::Secondary && self.active_tab().split_view.is_none() {
                continue;
            }
            let view = self.active_tab_mut().view_mut(side);
            let is_place = crate::core::launch::is_virtual_path(&view.nav.current);
            if drives_changed && view.loaded_path.is_some() && (view.nav.is_root() || !is_place) {
                changed_sides.push(side);
                continue;
            }
            if let Some(rx) = view.directory_change_rx.as_ref() {
                // Drain the whole burst; each event only restarts the quiet period.
                if rx.try_iter().count() > 0 {
                    view.directory_change_debounce.record_event(now);
                }
            }
            if view.directory_change_debounce.take_due(now) {
                changed_sides.push(side);
            } else if let Some(wait) = view.directory_change_debounce.time_until_due(now) {
                ctx.request_repaint_after(wait);
            }
        }

        for side in changed_sides {
            let view = self.active_tab_mut().view_mut(side);
            if let Some(place) = crate::core::fs::way_out(&view.nav.current) {
                while view.nav.back.last() == Some(&place) {
                    view.nav.back.pop();
                }
                view.nav.current = place;
                view.search = None;
                view.item_viewer_filter_state.query.clear();
                self.mark_tab_infos_dirty();
            }
            self.load_view(side);
        }
    }

    pub fn load_recycle_bin_view(&mut self, side: SplitSide) {
        let settings = &self.settings_window.current_settings;
        let recycle_items =
            native_ops::recycle_bin_items(settings.date_style, settings.time_format_24h);

        let sort_keys = self.active_tab().view(side).sort_keys.clone();
        let tag_counts = self.tag_counts_for_sort_keys(&sort_keys);
        let view = self.active_tab_mut().view_mut(side);
        view.files = recycle_items;
        sort_files_by_keys(&mut view.files, &sort_keys, &tag_counts);
    }

    pub fn create_new_folder(&mut self) {
        if crate::core::launch::is_virtual_path(&self.current_nav().current) {
            return;
        }

        let base = self.current_nav().current.clone();
        let mut name = "New folder".to_string();
        let mut counter = 1;
        let mut path = base.join(&name);

        // Find a valid, non-existent name
        while path.exists() {
            counter += 1;
            name = format!("New folder ({})", counter);
            path = base.join(&name);
        }

        // Validate the final name before creating
        if Self::is_submitted_filename_valid(&name) {
            if std::fs::create_dir(&path).is_ok() {
                self.undo_history
                    .record(crate::core::undo::UndoOp::Created(vec![path.clone()]));
                let path_for_selection = path.clone();
                self.load_path();
                // Immediately start renaming the new folder
                self.rename_state = Some(RenameState {
                    path: path.clone(),
                    new_name: name,
                    should_focus: true,
                    validation_error_show: false,
                });
                let side = self.focused_split;
                self.active_tab_mut()
                    .view_mut(side)
                    .explorer_state
                    .pending_selection_paths = Some(vec![path_for_selection]);
            }
        } else {
            // Don't create the folder, just start rename with invalid name so user can fix it
            self.rename_state = Some(RenameState {
                path: base.clone(), // Use parent directory as the path since we're not creating yet
                new_name: name,
                should_focus: true,
                validation_error_show: true, // Show error immediately
            });
        }
    }

    pub fn create_new_file(&mut self) {
        /* Explorer's "Text Document": the registered .txt ShellNew entry. */
        let entry = crate::core::shell_settings::shell_new_entries()
            .into_iter()
            .find(|e| e.extension == ".txt")
            .unwrap_or(crate::core::shell_settings::ShellNewEntry {
                extension: ".txt".into(),
                type_name: "Text Document".into(),
                template: crate::core::shell_settings::ShellNewTemplate::Empty,
            });
        self.create_shell_new_item(&entry);
    }

    pub fn create_shell_new_item(&mut self, entry: &crate::core::shell_settings::ShellNewEntry) {
        if crate::core::launch::is_virtual_path(&self.current_nav().current) {
            return;
        }
        let dir = self.current_nav().current.clone();
        let created = crate::core::shell_settings::create_shell_new(&dir, entry);
        self.finish_new_item(created, &entry.type_name);
    }

    pub fn create_new_of_type(&mut self, type_name: &str) {
        if crate::core::launch::is_virtual_path(&self.current_nav().current) {
            return;
        }
        let dir = self.current_nav().current.clone();
        let created = crate::core::shell_settings::create_new_of_type(&dir, type_name);
        self.finish_new_item(created, type_name);
    }

    /* Selects the new item and opens its rename box, as Explorer does. */
    pub fn run_context_command(
        &mut self,
        command: crate::gui::windows::containers::explorer_chrome::ContextCommand,
    ) {
        use crate::core::utils::files::{empty_recycle_bin, invoke_shell_verb};
        use crate::gui::windows::containers::explorer_chrome::ContextCommand;
        let owner = self.hwnd.map(|h| h.0 as isize).unwrap_or(0);
        let result = match &command {
            ContextCommand::ExtractAll(zip) => invoke_shell_verb(zip, "extract", owner),
            ContextCommand::SetBackground(image) => {
                invoke_shell_verb(image, "setdesktopwallpaper", owner)
            }
            ContextCommand::RotateLeft(image) => invoke_shell_verb(image, "rotate270", owner),
            ContextCommand::RotateRight(image) => invoke_shell_verb(image, "rotate90", owner),
            ContextCommand::EmptyRecycleBin => empty_recycle_bin(owner),
            ContextCommand::RestoreAll | ContextCommand::RestoreSelected => Ok(()),
        };
        if let Err(e) = result {
            eprintln!("Command bar action failed: {e}");
            return;
        }
        match command {
            /* A rotated image needs its thumbnail read again. */
            ContextCommand::RotateLeft(_) | ContextCommand::RotateRight(_) => {
                self.icon_cache_needs_invalidation = true;
                self.load_path();
            }
            ContextCommand::EmptyRecycleBin => self.load_path(),
            _ => {}
        }
    }

    pub fn undo_last(&mut self) {
        self.reverse_last(false);
    }

    pub fn redo_last(&mut self) {
        self.reverse_last(true);
    }

    fn reverse_last(&mut self, redo: bool) {
        let op = if redo {
            self.undo_history.take_redo()
        } else {
            self.undo_history.take_undo()
        };
        let Some(op) = op else {
            return;
        };
        let (tx, rx) = unbounded();
        let owner_hwnd = self.hwnd.map(|h| h.0 as isize).unwrap_or(0);
        let notify: Arc<dyn Fn() + Send + Sync> =
            Arc::new(crate::gui::windows::windowsoverrides::request_animation_frame);
        crate::core::undo::undo_async(op.clone(), owner_hwnd, tx, notify);
        self.start_file_op(FileOpState::new(rx, FileOpCompletion::Undo { op, redo }));
    }

    fn finish_new_item(&mut self, created: std::io::Result<Option<PathBuf>>, type_name: &str) {
        match created {
            Ok(Some(path)) => {
                self.undo_history
                    .record(crate::core::undo::UndoOp::Created(vec![path.clone()]));
                self.load_path();
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                self.rename_state = Some(RenameState {
                    path: path.clone(),
                    new_name: name,
                    should_focus: true,
                    validation_error_show: false,
                });
                let side = self.focused_split;
                self.active_tab_mut()
                    .view_mut(side)
                    .explorer_state
                    .pending_selection_paths = Some(vec![path]);
            }
            /* A command template creates the file itself; the watcher shows it. */
            Ok(None) => self.load_path(),
            Err(err) => eprintln!("New {} failed: {}", type_name, err),
        }
    }

    pub fn add_favorite(&mut self) {
        if crate::core::launch::is_virtual_path(&self.current_nav().current) {
            return;
        }

        let path = self.current_nav().current.clone();
        if self
            .sidebar_state
            .favorites
            .iter()
            .any(|fav| fav.path == path)
        {
            return;
        }

        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());

        self.sidebar_state
            .favorites
            .push(FavoriteItem { path, label });
        self.persist_favorites();
    }

    pub fn remove_favorite(&mut self, path: &PathBuf) {
        self.sidebar_state.favorites.retain(|fav| &fav.path != path);
        self.persist_favorites();
        if self
            .sidebar_state
            .item_clicked
            .as_ref()
            .map(|p| p == path)
            .unwrap_or(false)
        {
            self.sidebar_state.item_clicked = None;
        }
    }

    pub fn persist_favorites(&self) {
        let items: Vec<String> = self
            .sidebar_state
            .favorites
            .iter()
            .map(|fav| fav.path.display().to_string())
            .collect();
        save_favorites('C', &items);
    }

    pub fn persist_tags(&mut self) {
        let saved = save_tags(self.tags_state.to_snapshot());
        self.tags_state.adopt(saved);
    }

    fn finish_rename(&mut self, original: PathBuf, current: PathBuf) {
        // Queue the renamed file for auto-selection after refresh
        let side = self.focused_split;
        self.active_tab_mut()
            .view_mut(side)
            .explorer_state
            .pending_selection_paths = Some(vec![current.clone()]);
        if self.tags_state.remap_path_prefix(&original, &current) {
            self.persist_tags();
        }
        self.undo_history
            .record(crate::core::undo::UndoOp::Renamed { original, current });
    }

    pub fn handle_context_action(&mut self, action: ItemViewerContextAction) {
        if changes_a_network_place(&action) {
            return;
        }
        match action {
            ItemViewerContextAction::Cut(paths) => {
                if set_clipboard_files(self.hwnd, &paths, true) {
                    mark_clipboard_dirty();
                    if let Some(first) = paths.first() {
                        let side = self.focused_split;
                        let explorer_state =
                            &mut self.active_tab_mut().view_mut(side).explorer_state;
                        explorer_state.selected_paths.clear();
                        explorer_state.selected_paths.insert(first.clone());
                    }
                }
            }
            ItemViewerContextAction::Copy(paths) => {
                if set_clipboard_files(self.hwnd, &paths, false) {
                    mark_clipboard_dirty();
                }
            }
            ItemViewerContextAction::CopyPath(paths) => {
                use crate::gui::utils::copy_text_to_clipboard;

                // Convert paths to strings and join with newlines
                let path_strings: Vec<String> =
                    paths.iter().map(|p| p.display().to_string()).collect();

                let text = path_strings.join(LINE_END);
                let _ = copy_text_to_clipboard(self.hwnd, &text);
            }
            ItemViewerContextAction::CopyName(paths) => {
                let names: Vec<String> = paths
                    .iter()
                    .map(|path| {
                        path.file_name()
                            .unwrap_or(path.as_os_str())
                            .to_string_lossy()
                            .into_owned()
                    })
                    .collect();
                crate::gui::utils::copy_text_to_clipboard(self.hwnd, &names.join(LINE_END));
            }
            ItemViewerContextAction::Paste => {
                self.paste_clipboard_native();
            }
            ItemViewerContextAction::Restore(paths) => {
                let recycle_bin_pidls: Vec<Vec<u8>> = {
                    let view = self.active_tab().view(self.focused_split);
                    paths
                        .iter()
                        .filter_map(|path| {
                            view.files
                                .iter()
                                .find(|item| &item.path == path)
                                .and_then(|item| item.recycle_bin_pidl.clone())
                        })
                        .collect()
                };

                if let Err(e) = restore_paths_native(recycle_bin_pidls) {
                    eprintln!("Recycle bin restore failed: {:?}", e);
                }

                self.load_path();
            }
            ItemViewerContextAction::ManageTags(paths) => {
                self.tags_state.open_picker(paths);
            }
            ItemViewerContextAction::RenameRequest(path, new_name) => {
                /* Not touched: neither a space at the end nor letters that could only be
                shown as question marks are a reason to change the name. */
                if path
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy() == new_name)
                {
                    self.rename_state = None;
                    return;
                }
                let trimmed = new_name.trim();

                if trimmed.is_empty() {
                    self.rename_state = None;
                    return;
                }

                // Validate the new name for Windows filename rules
                if !Self::is_submitted_filename_valid(trimmed) {
                    // Don't cancel the rename, keep user in input state with error shown
                    if let Some(rename_state) = &mut self.rename_state {
                        rename_state.new_name = trimmed.to_string();
                        rename_state.should_focus = true;
                        rename_state.validation_error_show = true;
                    }
                    return;
                }

                if let Some(parent) = path.parent() {
                    let target = parent.join(trimmed);

                    // Avoid no-op rename
                    #[cfg(not(windows))]
                    if path != target && native_ops::changes_type(&path, &target) {
                        self.rename_state = None;
                        let (tx, rx) = unbounded();
                        native_ops::rename_when_agreed(path.clone(), target.clone(), tx);
                        self.start_file_op(FileOpState::new(
                            rx,
                            FileOpCompletion::Rename {
                                original: path,
                                current: target,
                            },
                        ));
                        return;
                    }
                    if path != target {
                        match native_ops::rename_item(&path, trimmed) {
                            Ok(()) => self.finish_rename(path.clone(), target),
                            // Source vanished or shell refused: skip, the refresh below
                            // drops the stale entry.
                            Err(err) => eprintln!("Rename failed: {err}"),
                        }
                    }
                }

                self.rename_state = None;
                self.load_path();
            }

            ItemViewerContextAction::RenameCancel => {
                self.rename_state = None;
            }
            ItemViewerContextAction::Delete { paths, permanent } => {
                let allow_undo = !permanent && !self.current_nav().is_recycle_bin();
                let (tx, rx) = unbounded();
                let cancel = Arc::new(AtomicBool::new(false));
                let owner_hwnd = self.hwnd.map(|h| h.0 as isize).unwrap_or(0);
                let notify: Arc<dyn Fn() + Send + Sync> =
                    Arc::new(crate::gui::windows::windowsoverrides::request_animation_frame);

                file_op_async(
                    FileOpKind::Delete { allow_undo },
                    paths.clone(),
                    owner_hwnd,
                    tx,
                    cancel,
                    notify,
                );

                self.start_file_op(FileOpState::new(
                    rx,
                    FileOpCompletion::Delete {
                        paths,
                        recycled: allow_undo,
                    },
                ));
            }
            ItemViewerContextAction::Properties(paths) => {
                self.open_properties_multi(&paths);
            }
            ItemViewerContextAction::SetPinned(paths, pinned) => {
                for path in paths.iter().filter(|p| p.is_dir()) {
                    if let Err(err) = crate::core::quick_access::set_pinned(path, pinned) {
                        eprintln!("Quick access change failed for {}: {}", path.display(), err);
                    }
                }
            }
        }
    }

    /* The drag image and its label while a drag started here is still inside the window. */
    pub(crate) fn draw_internal_drag_image(
        &self,
        ctx: &egui::Context,
        icon_cache: &crate::core::icons::IconCache,
        drop_targets: &crate::gui::dragdrop::DropTargets,
        sidebar_action: Option<&SidebarAction>,
    ) {
        use crate::gui::windows::containers::explorer_chrome::{
            DragLabel, NavDropHover, draw_file_drag_image, shell_display_name,
        };
        let tab = self.active_tab();
        let Some(sources) = std::iter::once(&tab.primary_view)
            .chain(tab.split_view.as_ref())
            .find(|view| view.drag_state.active && !view.drag_state.source_items.is_empty())
            .map(|view| view.drag_state.source_items.clone())
            .or_else(|| self.dragdrop.as_ref()?.returned_files())
        else {
            return;
        };
        let pointer = ctx.pointer_hover_pos();
        let region_at = |region: &crate::gui::dragdrop::DropTargetRegion| {
            pointer
                .zip(region.rect)
                .is_some_and(|(p, rect)| rect.contains(p))
                .then(|| region.target.clone())
                .flatten()
        };
        let nav_hover = sidebar_action.and_then(|a| a.drop_hover.clone());
        let label = if matches!(nav_hover, Some(NavDropHover::Pin)) {
            Some(DragLabel::Pin)
        } else {
            let target = match nav_hover {
                Some(NavDropHover::Folder(path)) => Some(path),
                _ => drop_targets
                    .item_target
                    .target
                    .clone()
                    .filter(|_| region_at(&drop_targets.item_target).is_some())
                    .or_else(|| {
                        drop_targets
                            .item_background_targets
                            .iter()
                            .find_map(region_at)
                    }),
            };
            target
                .filter(|t| !crate::core::launch::is_virtual_path(t) && t.is_dir())
                .and_then(|target| {
                    let modifiers = ctx.input(|i| i.modifiers);
                    let effect = crate::core::utils::files::drop_effect(
                        &sources,
                        &target,
                        modifiers.ctrl,
                        modifiers.shift,
                    )?;
                    let place = shell_display_name(&target);
                    Some(match effect {
                        crate::core::utils::files::DropEffect::Move => DragLabel::Move(place),
                        crate::core::utils::files::DropEffect::Copy => DragLabel::Copy(place),
                    })
                })
        };
        let c = crate::gui::explorer_style::colors(self.theme == ThemeMode::Dark);
        draw_file_drag_image(ctx, &c, icon_cache, &sources, label);
    }

    pub fn paste_clipboard_native(&mut self) {
        let paths = match read_clipboard_files() {
            ClipboardFileRead::Files(paths) if !paths.is_empty() => paths,
            _ => return,
        };

        if self.current_nav().is_recycle_bin() {
            return;
        }

        let is_cut = is_clipboard_cut();
        let target_dir = self.current_nav().current.clone();
        /* Cut and pasted back into the same folder: nothing to do, as in Explorer. */
        let paths = if is_cut {
            crate::core::utils::files::sources_outside(&paths, &target_dir)
        } else {
            paths
        };
        self.start_transfer(paths, target_dir, is_cut);
    }

    /* Drag and drop uses File Explorer's rule for move or copy, then runs through the
    same shell operation as paste: Windows' progress and conflict dialogs, and Ctrl+Z. */
    pub fn drop_items(&mut self, sources: &[PathBuf], target_dir: PathBuf) {
        if crate::core::launch::is_virtual_path(&target_dir) || !target_dir.is_dir() {
            return;
        }
        let (ctrl, shift) = crate::gui::windows::windowsoverrides::drop_modifier_keys();
        let Some(effect) =
            crate::core::utils::files::drop_effect(sources, &target_dir, ctrl, shift)
        else {
            return;
        };
        self.transfer_items(sources, target_dir, effect);
    }

    pub fn transfer_items(
        &mut self,
        sources: &[PathBuf],
        target_dir: PathBuf,
        effect: crate::core::utils::files::DropEffect,
    ) {
        let is_cut = effect == crate::core::utils::files::DropEffect::Move;
        let paths = if is_cut {
            crate::core::utils::files::sources_outside(sources, &target_dir)
        } else {
            sources.to_vec()
        };
        self.start_transfer(paths, target_dir, is_cut);
    }

    fn start_transfer(&mut self, paths: Vec<PathBuf>, target_dir: PathBuf, is_cut: bool) {
        if paths.is_empty() {
            return;
        }
        let before_entries = directory_child_paths(&target_dir);

        let (tx, rx) = unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let owner_hwnd = self.hwnd.map(|h| h.0 as isize).unwrap_or(0);
        let notify: Arc<dyn Fn() + Send + Sync> =
            Arc::new(crate::gui::windows::windowsoverrides::request_animation_frame);

        // Progress and collision dialogs are the shell's own, as in Explorer.
        let kind = if is_cut {
            FileOpKind::Move {
                dest: target_dir.clone(),
            }
        } else {
            FileOpKind::Copy {
                dest: target_dir.clone(),
            }
        };
        file_op_async(kind, paths.clone(), owner_hwnd, tx, cancel, notify);

        self.start_file_op(FileOpState::new(
            rx,
            FileOpCompletion::Paste {
                sources: paths,
                target_dir,
                before_entries,
                is_cut,
            },
        ));
    }

    pub fn open_properties_multi(&self, paths: &[PathBuf]) {
        if !paths.is_empty() {
            native_ops::show_properties(paths);
        }
    }

    pub fn open_properties(&self, path: &Path) {
        native_ops::show_properties(&[path.to_path_buf()]);
    }

    pub(crate) fn cleanup_resources(&mut self) {
        if self.column_settings_save_due.take().is_some()
            || self.settings_window.current_settings.remember_open_tabs
        {
            self.save_app_settings_to_disk();
        }

        // UI cleanup may have written the in-memory settings after WM_CLOSE
        // already captured the native window size. Persist the native geometry
        // last so that stale in-memory defaults cannot overwrite it.
        if let Some(hwnd) = self.hwnd {
            save_manual_window_size(hwnd);
        }

        // Tell background workers to exit.
        self.shutdown.store(true, Ordering::Relaxed);

        for tab in &mut self.tabs {
            for view in std::iter::once(&mut tab.primary_view).chain(tab.split_view.iter_mut()) {
                // Dropping the senders/receivers wakes any blocked workers.
                view.size_req_tx.take();
                view.size_rx.take();
                view.rx.take();

                // Wait for all workers to terminate.
                for handle in view.size_threads.drain(..) {
                    let _ = handle.join();
                }
            }
        }
    }

    fn reload_shown_views(&mut self) {
        self.load_view(SplitSide::Primary);
        if self.active_tab().split_view.is_some() {
            self.load_view(SplitSide::Secondary);
        }
    }

    /* Folders with a view of their own keep it. */
    fn use_default_columns(&mut self) {
        let settings = &self.settings_window.current_settings;
        for tab in &mut self.tabs {
            for view in std::iter::once(&mut tab.primary_view).chain(tab.split_view.iter_mut()) {
                let own = settings
                    .directory_settings
                    .iter()
                    .any(|entry| same_path(&entry.directory, &view.nav.current));
                if !own {
                    view.column_state = default_column_state(settings);
                }
            }
        }
    }

    fn save_full_path_choice(&self) {
        let options = crate::core::indexer::ViewOptions {
            full_path: xs::full_path_shown(),
            ..crate::core::indexer::load_view_options().unwrap_or_else(|| {
                crate::core::indexer::ViewOptions {
                    compact: xs::compact_view(),
                    ..Default::default()
                }
            })
        };
        if let Err(err) = crate::core::indexer::save_view_options(options) {
            eprintln!("Could not save view options: {err}");
        }
    }

    pub fn handle_draw_settings_window(&mut self, ctx: &egui::Context, palette: &ThemePalette) {
        if !self.global_shortcuts_disabled(ctx)
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Comma))
        {
            self.settings_window.open = true;
        }
        if !self.settings_window.open {
            return;
        }
        let shown_with = |settings: &AppSettings| {
            (
                settings.show_hidden_files_folders,
                settings.folder_scanning_enabled,
                settings.date_style,
                settings.time_format_24h,
            )
        };
        let before = &self.settings_window.current_settings;
        let (list_before, size_before) = (shown_with(before), before.window_size_mode.clone());
        if let Some(action) =
            draw_settings_window(ctx, &mut self.settings_window, &mut self.i18n, palette)
        {
            match action {
                SettingsAction::ApplySettings => {
                    self.save_app_settings_to_disk();
                    self.mark_tab_infos_dirty();

                    self.use_default_columns();
                    let settings = self.settings_window.current_settings.clone();

                    if shown_with(&settings) != list_before {
                        self.reload_shown_views();
                    }

                    /* Only when it was changed here: the user may have sized the window by
                    hand since. */
                    if let Some(hwnd) = self
                        .hwnd
                        .filter(|_| settings.window_size_mode != size_before)
                    {
                        match &self.settings_window.current_settings.window_size_mode {
                            WindowSizeMode::Custom { width, height } => {
                                crate::gui::windows::windowsoverrides::set_window_size_keep_origin(
                                    hwnd, *width, *height,
                                );

                                crate::gui::windows::windowsoverrides::clamp_window_to_monitor_work_area(hwnd);
                            }
                            WindowSizeMode::FullScreen => {
                                crate::gui::windows::windowsoverrides::set_window_mode(
                                    hwnd,
                                    &self.settings_window.current_settings.window_size_mode,
                                );
                            }
                        }
                    }
                }
                SettingsAction::ResetToDefaults => {
                    self.settings_window.current_settings = Default::default();
                    let language = self.settings_window.current_settings.language.clone();
                    self.i18n.set_locale(&language);
                    self.save_app_settings_to_disk();
                    xs::set_full_path_shown(false);
                    self.save_full_path_choice();
                    self.mark_tab_infos_dirty();
                    self.use_default_columns();
                    self.reload_shown_views();
                    if let Some(hwnd) = self.hwnd {
                        crate::gui::windows::windowsoverrides::set_window_mode(
                            hwnd,
                            &self.settings_window.current_settings.window_size_mode,
                        );
                    }
                }
                SettingsAction::SaveViewOptions => self.save_full_path_choice(),
                SettingsAction::CustomizeTheme => {
                    self.settings_window.close();
                    self.theme_customizer.open_on(self.theme);
                }
                SettingsAction::CheckForUpdates => {
                    self.settings_window.close();
                    start_update_check(&mut self.update_window);
                }
                SettingsAction::ShowAbout => {
                    self.settings_window.close();
                    self.about_window.open = true;
                }
                SettingsAction::ResetFavourites => {
                    self.sidebar_state.favorites = self.default_favorites();
                    self.persist_favorites();
                }
                SettingsAction::ClearDirectoryCache => {
                    self.settings_window
                        .current_settings
                        .directory_settings
                        .clear();
                    self.save_app_settings_to_disk();
                    crate::gui::windows::containers::grouping::forget_all_group_choices();

                    let settings = self.settings_window.current_settings.clone();
                    for tab in &mut self.tabs {
                        for view in
                            std::iter::once(&mut tab.primary_view).chain(tab.split_view.iter_mut())
                        {
                            apply_directory_settings_to_view(view, &settings);
                        }
                    }
                }
            }
        }
    }

    pub fn handle_draw_about_window(&mut self, ctx: &egui::Context, palette: &ThemePalette) {
        if let Some(url) = draw_about_window(&self.i18n, ctx, &mut self.about_window, palette) {
            native_ops::open_url(url);
        }
    }

    pub fn handle_draw_batch_rename(&mut self, ctx: &egui::Context, palette: &ThemePalette) {
        use crate::gui::windows::batch_rename::{BatchRenameAction, draw_batch_rename};
        let dark = self.theme == ThemeMode::Dark;
        let Some(window) = self.batch_rename.as_mut() else {
            return;
        };
        let action = draw_batch_rename(ctx, window, &self.i18n, palette, dark);
        if let Some(action) = action {
            self.batch_rename = None;
            if let BatchRenameAction::Rename(changes) = action {
                self.rename_all(changes);
            }
        }
    }

    fn rename_all(&mut self, changes: Vec<crate::core::batch_rename::Change>) {
        use crate::core::batch_rename::{perform, steps_for};
        let steps = steps_for(&changes);
        let (tx, rx) = unbounded();
        let work = steps.clone();
        std::thread::spawn(move || {
            let error = perform(&work).err().map(|err| err.to_string());
            let _ = tx.send(crate::gui::utils::FileOpProgress::Finished {
                cancelled: false,
                error,
            });
            crate::gui::windows::windowsoverrides::request_animation_frame();
        });
        self.start_file_op(FileOpState::new(
            rx,
            FileOpCompletion::RenameAll { changes, steps },
        ));
    }

    pub fn handle_draw_update_window(&mut self, ctx: &egui::Context, palette: &ThemePalette) {
        if let Some(url) = draw_update_window(&self.i18n, ctx, &mut self.update_window, palette) {
            native_ops::open_url(&url);
        }
    }

    pub fn handle_tabbar_action(
        &mut self,
        tabbar_action: Option<ItemViewerNavBarAction>,
        drag_sources: Option<&[PathBuf]>,
    ) {
        if let Some(action) = tabbar_action.as_ref().and_then(|t| t.nav.as_ref()) {
            match action {
                ItemViewerNavAction::Back => {
                    let snapshot = directory_settings_snapshot_for_view(
                        self.active_tab().view(self.focused_split),
                    );
                    let _ = persist_directory_settings_snapshot(
                        &mut self.settings_window.current_settings,
                        snapshot,
                    );
                    // Store current path in navigation history before going back
                    if let Some(parent) = self.current_nav().get_parent() {
                        let current = self.current_nav().current.clone();
                        let side = self.focused_split;
                        self.active_tab_mut()
                            .view_mut(side)
                            .explorer_state
                            .navigation_history
                            .insert(parent, current);
                    }
                    self.current_nav_mut().go_back();
                }
                ItemViewerNavAction::Forward => {
                    let snapshot = directory_settings_snapshot_for_view(
                        self.active_tab().view(self.focused_split),
                    );
                    let _ = persist_directory_settings_snapshot(
                        &mut self.settings_window.current_settings,
                        snapshot,
                    );
                    self.current_nav_mut().go_forward();
                }
                ItemViewerNavAction::Up => {
                    let snapshot = directory_settings_snapshot_for_view(
                        self.active_tab().view(self.focused_split),
                    );
                    let _ = persist_directory_settings_snapshot(
                        &mut self.settings_window.current_settings,
                        snapshot,
                    );
                    // Store current path in navigation history before going up
                    if let Some(parent) = self.current_nav().get_parent() {
                        let current = self.current_nav().current.clone();
                        let side = self.focused_split;
                        self.active_tab_mut()
                            .view_mut(side)
                            .explorer_state
                            .navigation_history
                            .insert(parent, current);
                    }
                    self.current_nav_mut().go_up();
                }
            }
            self.mark_tab_infos_dirty();
            let side = self.focused_split;
            let view = self.active_tab_mut().view_mut(side);
            let selection = selection_on_return(view, matches!(action, ItemViewerNavAction::Up));
            view.explorer_state.pending_selection_paths = selection;
            self.load_path();

            /* The tiles of This PC are there at once; lists select when they are complete. */
            let view = self.active_tab_mut().view_mut(side);
            if view.nav.is_root() {
                let selection = view.explorer_state.pending_selection_paths.take();
                view.explorer_state.selected_paths = selection.into_iter().flatten().collect();
            }
        } else {
            if let Some(path) = tabbar_action.as_ref().and_then(|t| t.nav_to.as_ref()) {
                let snapshot = directory_settings_snapshot_for_view(
                    self.active_tab().view(self.focused_split),
                );
                let _ = persist_directory_settings_snapshot(
                    &mut self.settings_window.current_settings,
                    snapshot,
                );
                // Store current path in navigation history before navigating
                if let Some(parent) = self.current_nav().get_parent() {
                    let current = self.current_nav().current.clone();
                    let side = self.focused_split;
                    self.active_tab_mut()
                        .view_mut(side)
                        .explorer_state
                        .navigation_history
                        .insert(parent, current);
                }

                self.current_nav_mut().go_to(path.clone());
                self.mark_tab_infos_dirty();
                self.load_path();
            }
            if tabbar_action
                .as_ref()
                .map(|t| t.refresh_current_directory)
                .unwrap_or(false)
            {
                /* Only an explicit refresh re-reads icons, as in Explorer. */
                self.icon_cache_needs_invalidation = true;
                #[cfg(not(windows))]
                if let Some(page) = &self.everything
                    && crate::core::fs::is_everything(&self.current_nav().current)
                {
                    page.rebuild();
                }
                self.load_path();
            }
            if let Some(target_dir) = tabbar_action
                .as_ref()
                .and_then(|t| t.move_files_to_breadcrumb_dir.as_ref())
            {
                if let Some(sources) = drag_sources {
                    self.move_selected_paths_to_dir(sources, target_dir.clone());
                }
            }
            if tabbar_action
                .as_ref()
                .map(|t| t.create_folder)
                .unwrap_or(false)
            {
                self.create_new_folder();
            }
            if tabbar_action
                .as_ref()
                .map(|t| t.create_file)
                .unwrap_or(false)
            {
                self.create_new_file();
            }
            if tabbar_action
                .as_ref()
                .map(|t| t.add_favorite)
                .unwrap_or(false)
            {
                self.add_favorite();
            }
            if tabbar_action
                .as_ref()
                .map(|t| t.remove_favorite)
                .unwrap_or(false)
            {
                let path = self.current_nav().current.clone();
                self.remove_favorite(&path);
            }
            if let Some(context_action) = tabbar_action
                .as_ref()
                .and_then(|t| t.context_action.clone())
            {
                self.handle_context_action(context_action);
            }
            if let Some(path) = tabbar_action.as_ref().and_then(|t| t.rename_path.clone()) {
                let name = path
                    .file_name()
                    .map(|value| value.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.rename_state = Some(RenameState {
                    path,
                    new_name: name,
                    should_focus: true,
                    validation_error_show: false,
                });
            }
        }
    }

    pub(crate) fn request_window_close(&self) {
        if let Some(hwnd) = self.hwnd {
            crate::gui::windows::windowsoverrides::close_window(hwnd);
        }
    }

    pub fn handle_tabs_action(
        &mut self,
        tabs_action: Option<TabsAction>,
        drag_sources: Option<&[PathBuf]>,
    ) {
        if let Some(action) = tabs_action {
            if let Some(id) = action.activate
                && let Some(index) = tab_index_for_id(self.tabs.iter().map(|t| t.id), id)
            {
                /* A drag that switched tabs by hovering keeps going in the new tab. */
                let carried_drag = {
                    let old = self.active_tab_mut();
                    let views =
                        std::iter::once(&mut old.primary_view).chain(old.split_view.as_mut());
                    views.into_iter().find(|v| v.drag_state.active).map(|v| {
                        v.drag_state.active = false;
                        (
                            std::mem::take(&mut v.drag_state.source_items),
                            v.drag_state.start_pos.take(),
                        )
                    })
                };
                self.active_tab = index;
                self.focused_split = SplitSide::Primary;
                if let Some((source_items, start_pos)) = carried_drag {
                    let drag = &mut self.active_tab_mut().primary_view.drag_state;
                    drag.active = true;
                    drag.source_items = source_items;
                    drag.start_pos = start_pos;
                }
                let has_split = {
                    let tab = self.active_tab_mut();
                    tab.primary_view.item_viewer_filter_state.dirty = true;
                    if let Some(split) = tab.split_view.as_mut() {
                        split.item_viewer_filter_state.dirty = true;
                    }
                    tab.split_view.is_some()
                };
                self.pending_tab_scroll_id = Some(id);
                self.load_view(SplitSide::Primary);
                if has_split {
                    self.load_view(SplitSide::Secondary);
                }
            }
            if action.open_new {
                /* Like Explorer, a new tab opens at the start folder, not a copy of this one. */
                let start = self
                    .settings_window
                    .current_settings
                    .start_path
                    .clone()
                    .unwrap_or_else(|| PathBuf::from(crate::core::fs::MY_PC_PATH));
                let cloned_nav =
                    Navigation::new(crate::core::shell_settings::resolve_start_path(&start));
                let (sort_column, sort_ascending) = {
                    let view = self.active_tab().view(self.focused_split);
                    (view.sort_column, view.sort_ascending)
                };
                let id = self.next_tab_id;
                self.next_tab_id += 1;
                self.tabs
                    .push(TabState::new(id, cloned_nav, sort_column, sort_ascending));
                let current_settings = self.settings_window.current_settings.clone();
                apply_directory_settings_to_view(
                    &mut self.tabs.last_mut().unwrap().primary_view,
                    &current_settings,
                );
                self.active_tab = self.tabs.len() - 1;
                self.focused_split = SplitSide::Primary;
                self.pending_tab_scroll_id = Some(id);
                self.mark_tab_infos_dirty();
                self.load_path();
                self.save_remembered_tabs_if_enabled();
            }
            if let Some(id) = action.close {
                if self.tabs.len() > 1 {
                    self.close_tab(id);
                } else {
                    /* The last tab takes the window with it, like the window's own X. */
                    self.request_window_close();
                }
            }
            for id in action.close_many {
                self.close_tab(id);
            }
            if let Some(id) = action.duplicate
                && let Some(index) = self.tabs.iter().position(|t| t.id == id)
            {
                let copy = hand_off_tab(&self.tabs[index]);
                let id = self.new_tab_id();
                self.insert_tab(index + 1, received_tab(id, copy));
            }
            if let Some(id) = action.to_new_window
                && self.tabs.len() > 1
                && let Some(index) = self.tabs.iter().position(|t| t.id == id)
            {
                let tab = self.remove_tab(index);
                crate::gui::windows::tab_moves::open_in_new_window(tab.primary_view.nav.current);
            }
            if action.reopen_closed
                && let Some(closed) = self.closed_tabs.pop()
            {
                let id = self.new_tab_id();
                self.insert_tab(self.active_tab + 1, received_tab(id, closed));
            }
            if let Some(path) = action.toggle_pin {
                if self.settings_window.current_settings.remember_open_tabs {
                    let excluded = self
                        .settings_window
                        .current_settings
                        .unremembered_tabs
                        .iter()
                        .any(|p| p == &path);
                    if excluded {
                        self.settings_window
                            .current_settings
                            .unremembered_tabs
                            .retain(|p| p != &path);
                    } else {
                        self.settings_window
                            .current_settings
                            .unremembered_tabs
                            .push(path.clone());
                        self.settings_window
                            .current_settings
                            .pinned_tabs
                            .retain(|p| p != &path);
                    }
                } else {
                    if self
                        .settings_window
                        .current_settings
                        .pinned_tabs
                        .iter()
                        .any(|p| p == &path)
                    {
                        self.settings_window
                            .current_settings
                            .pinned_tabs
                            .retain(|p| p != &path);
                    } else {
                        self.settings_window.current_settings.pinned_tabs.push(path);
                    }
                }

                self.save_app_settings_to_disk();

                self.mark_tab_infos_dirty();
            }
            if action.pull_out.is_some() {
                self.tab_pull = action.pull_out;
            }
            if let Some((tab_id, insertion)) = action.reorder {
                if let Some(from) = self.tabs.iter().position(|t| t.id == tab_id) {
                    let to = if insertion > from {
                        insertion - 1
                    } else {
                        insertion
                    };
                    if to != from && to < self.tabs.len() {
                        let active_id = self.tabs[self.active_tab].id;
                        let tab = self.tabs.remove(from);
                        self.tabs.insert(to, tab);
                        self.active_tab = self
                            .tabs
                            .iter()
                            .position(|t| t.id == active_id)
                            .unwrap_or(0);
                        self.mark_tab_infos_dirty();
                        self.save_remembered_tabs_if_enabled();
                    }
                }
            }
            if let Some(target_dir) = action.move_files_to_tab_dir.as_ref() {
                if let Some(sources) = drag_sources {
                    self.move_selected_paths_to_dir(sources, target_dir.clone());
                }
            }
            if action.scroll_left {
                self.tab_scroll_offset = (self.tab_scroll_offset - 180.0).max(0.0);
            }

            if action.scroll_right {
                self.tab_scroll_offset =
                    (self.tab_scroll_offset + 180.0).min(action.max_scroll_offset);
            }
        }
    }

    /* Closes one of several tabs and remembers it; the last one stays. */
    fn close_tab(&mut self, id: u64) {
        const REMEMBERED: usize = 25;
        if self.tabs.len() < 2 {
            return;
        }
        if let Some(index) = self.tabs.iter().position(|t| t.id == id) {
            let tab = self.remove_tab(index);
            self.closed_tabs.push(hand_off_tab(&tab));
            if self.closed_tabs.len() > REMEMBERED {
                self.closed_tabs.remove(0);
            }
        }
    }

    // Toggles the active tab's split view: creates a second view (duplicating
    // the primary view's directory+sort, with its own selection/filter/listing)
    // if none exists, or clears it if one does.
    pub(crate) fn toggle_split_for_active_tab(&mut self) {
        let has_split = self.active_tab().split_view.is_some();
        if has_split {
            self.active_tab_mut().split_view = None;
            if self.focused_split == SplitSide::Secondary {
                self.focused_split = SplitSide::Primary;
            }
        } else {
            let tab = self.active_tab_mut();
            tab.split_view = Some(tab.primary_view.duplicate_as_new());
            self.focused_split = SplitSide::Secondary;
            self.load_view(SplitSide::Secondary);
        }
    }

    // Opens `path` as the active tab's split view, creating the split if none
    // exists yet, or replacing the current split target if one does.
    pub(crate) fn open_path_in_split(&mut self, path: PathBuf) {
        let mut new_view = self
            .active_tab()
            .view(SplitSide::Primary)
            .duplicate_as_new();
        new_view.nav = Navigation::new(path);
        let current_settings = self.settings_window.current_settings.clone();
        apply_directory_settings_to_view(&mut new_view, &current_settings);
        let tab = self.active_tab_mut();
        tab.split_view = Some(new_view);
        self.focused_split = SplitSide::Secondary;
        self.load_view(SplitSide::Secondary);
    }

    fn move_selected_paths_to_dir(&mut self, sources: &[PathBuf], target_dir: PathBuf) {
        let sources = sources.to_vec();
        clear_drag_states(self);
        self.drop_items(&sources, target_dir);
    }

    pub fn handle_sidebar_action(
        &mut self,
        sidebar_action: Option<SidebarAction>,
        drag_sources: Option<&[PathBuf]>,
    ) {
        if let Some(action) = sidebar_action {
            if let Some((from, to)) = action.reorder {
                let len = self.sidebar_state.favorites.len();

                if from < len {
                    let item = self.sidebar_state.favorites.remove(from);

                    // Clamp target index AFTER removal
                    let mut target = to;

                    if to > from {
                        target -= 1;
                    }

                    target = target.min(self.sidebar_state.favorites.len());

                    self.sidebar_state.favorites.insert(target, item);
                }

                self.persist_favorites();
            }
            let nav_to = match action.nav_to.map(crate::core::launch::destination) {
                Some(crate::core::launch::Destination::Open(file)) => {
                    handle_pending_actions(
                        Some(ItemViewerAction::OpenWithDefault(vec![file])),
                        self,
                    );
                    None
                }
                Some(crate::core::launch::Destination::Browse(path)) => Some(path),
                None => None,
            };
            if let Some(path) = nav_to {
                // Store current path in navigation history before navigating
                if let Some(parent) = self.current_nav().get_parent() {
                    let current = self.current_nav().current.clone();
                    let side = self.focused_split;
                    self.active_tab_mut()
                        .view_mut(side)
                        .explorer_state
                        .navigation_history
                        .insert(parent, current);
                }

                self.current_nav_mut().go_to(path);
                self.mark_tab_infos_dirty();
                self.load_path();
                self.save_remembered_tabs_if_enabled();
            }
            if let Some(path) = action.open_new_tab {
                self.open_new_tab(path);
                self.load_path();
                self.save_remembered_tabs_if_enabled();
            }
            if let Some(path) = action.open_background_tab {
                self.open_new_tab_in_background(path);
                self.save_remembered_tabs_if_enabled();
            }
            if let Some(path) = action.select_favorite {
                self.sidebar_state.item_clicked = Some(path);
            }
            if let Some(context) = action.context {
                self.handle_context_action(context);
            }
            if action.open_settings {
                self.settings_window.open = true;
            }
            if action.empty_recycle_bin {
                self.run_context_command(
                    crate::gui::windows::containers::explorer_chrome::ContextCommand::EmptyRecycleBin,
                );
            }
            if let Some(path) = action.open_new_window {
                crate::gui::windows::tab_moves::open_in_new_window(path);
            }
            if let Some(path) = action.show_more_options
                && let Some(hwnd) = self.hwnd
                && let Ok(menu) =
                    crate::gui::windows::shell_context_menu::ShellContextMenu::for_paths(
                        &[path],
                        hwnd,
                    )
            {
                let _ = menu.show_native(hwnd);
            }
            if let Some(path) = action.remove_favorite {
                self.remove_favorite(&path);
            }
            if let Some(target_dir) = action.move_files_to_sidebar_dir.as_ref() {
                if let Some(sources) = drag_sources {
                    self.move_selected_paths_to_dir(sources, target_dir.clone());
                }
            }
        }
    }

    pub fn handle_topbar_action(&mut self, topbar_action: Option<TopbarAction>) {
        if let Some(action) = topbar_action {
            if action.toggle_theme {
                self.theme = match self.theme {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                self.theme_dirty = true;

                // Save the theme setting
                self.save_app_settings_to_disk();
            }

            if action.customize_theme {
                self.theme_customizer.open_on(self.theme);
            }

            if action.open_settings {
                self.settings_window.open = true;
            }

            if action.about {
                self.about_window.open = true;
            }

            if action.check_for_updates {
                start_update_check(&mut self.update_window);
            }

            if action.exit {
                self.request_window_close();
            }
            if let Some(explorer_mode) =
                action.file_explorer_mode_change(self.display_file_explorer)
            {
                self.display_file_explorer = explorer_mode;
                let tab = self.active_tab_mut();
                tab.primary_view.drag_state.active = false;
                tab.primary_view.drag_state.start_pos = None;
                tab.primary_view.drag_state.source_items.clear();
                if let Some(split) = tab.split_view.as_mut() {
                    split.drag_state.active = false;
                    split.drag_state.start_pos = None;
                    split.drag_state.source_items.clear();
                }
                self.tags_state.drag_state = None;
            }
            if action.toggle_sidebar {
                self.sidebar_collapsed = !self.sidebar_collapsed;
            }
            if action.toggle_active_tab_split {
                self.toggle_split_for_active_tab();
            }
        }
    }

    fn dialog_is_open(&self) -> bool {
        #[cfg(not(windows))]
        if crate::core::file_dialogs::current().is_some() {
            return true;
        }
        self.theme_customizer.open
            || self.settings_window.open
            || self.about_window.open
            || self.update_window.open
            || self.batch_rename.is_some()
            || self.go_to.is_some()
            || self.tags_state.picker.is_some()
    }

    pub(crate) fn key_owner(&self, ctx: &egui::Context) -> KeyOwner {
        if self.dialog_is_open() {
            KeyOwner::Dialog
        } else if egui::Popup::is_any_open(ctx) || self.tags_state.delete_confirmation.is_some() {
            /* Drawn together with the list, like the menus. */
            KeyOwner::Menu
        } else {
            KeyOwner::Window
        }
    }

    /* What waited for the list just drawn and did not come with it. */
    pub(crate) fn forget_lost_waits(&mut self) {
        let tab = self.active_tab_mut();
        for view in std::iter::once(&mut tab.primary_view).chain(tab.split_view.as_mut()) {
            settle_pending_selection(view);
        }
        self.forget_lost_rename();
    }

    /* A name being typed belongs to an item on screen. When the item is gone, because the
    folder was left or something else removed it, so is the typing. */
    fn forget_lost_rename(&mut self) {
        let Some(path) = self.rename_state.as_ref().map(|state| &state.path) else {
            return;
        };
        let tab = self.active_tab();
        let mut views = std::iter::once(&tab.primary_view).chain(tab.split_view.as_ref());
        let lost = views.all(|view| {
            if crate::core::launch::is_virtual_path(&view.nav.current) {
                /* Nothing on a page can be given another name. */
                return true;
            }
            view.is_settled() && !view.shown_files().any(|file| &file.path == path)
        });
        if lost {
            self.rename_state = None;
        }
    }

    pub(crate) fn global_shortcuts_disabled(&self, ctx: &egui::Context) -> bool {
        let topbar_menu_open = ctx.memory(|mem| {
            mem.data
                .get_temp::<bool>(egui::Id::new("topbar_hamburger_menu"))
                .unwrap_or(false)
        });

        let active_tab = self.active_tab();
        self.key_owner(ctx) != KeyOwner::Window
            || self
                .rename_state
                .as_ref()
                .map(|state| state.validation_error_show)
                .unwrap_or(false)
            || self.rename_state.is_some()
            || self.sidebar_state.non_ntfs_popup_path.is_some()
            || active_tab
                .primary_view
                .explorer_state
                .non_ntfs_popup_path
                .is_some()
            || active_tab
                .split_view
                .as_ref()
                .map(|view| view.explorer_state.non_ntfs_popup_path.is_some())
                .unwrap_or(false)
            || topbar_menu_open
            || !self.display_file_explorer
    }

    /* No text is being typed, and no menu or question lies over the window. */
    pub(crate) fn takes_shortcuts(&self, ctx: &egui::Context) -> bool {
        #[cfg(not(windows))]
        if crate::core::file_dialogs::current().is_some() {
            return false;
        }
        !(self.global_shortcuts_disabled(ctx)
            || ctx.egui_wants_keyboard_input()
            || egui::Popup::is_any_open(ctx))
    }

    fn enter_address_bar_edit_mode(&mut self) {
        let current_path = self.current_nav().current.clone();
        let side = self.focused_split;
        let view = self.active_tab_mut().view_mut(side);

        view.breadcrumb_path_editing = true;
        view.breadcrumb_path_buffer =
            crate::gui::windows::containers::explorer_chrome::editable_path(&current_path);
        view.breadcrumb_just_started_editing = false;
        view.breadcrumb_select_all_on_focus = true;
        view.breadcrumb_path_error = false;
        view.breadcrumb_path_error_animation_time = 0.0;
    }

    /* What is selected together with `path`, in the order the list shows it. */
    fn selection_with(&self, path: &Path) -> Vec<PathBuf> {
        let view = self.active_tab().view(self.focused_split);
        let selected = &view.explorer_state.selected_paths;
        if !selected.contains(path) {
            return vec![path.to_path_buf()];
        }
        view.item_viewer_filter_state
            .cached_indices
            .iter()
            .filter_map(|index| view.files.get(*index))
            .filter(|item| selected.contains(&item.path))
            .map(|item| item.path.clone())
            .collect()
    }

    fn selected_path_for_rename(&self) -> Option<PathBuf> {
        let view = self.active_tab().view(self.focused_split);

        if let Some(focus_idx) = view.explorer_state.selection_focus
            && focus_idx < view.item_viewer_filter_state.cached_indices.len()
        {
            let file_idx = view.item_viewer_filter_state.cached_indices[focus_idx];
            let focused_path = view.files.get(file_idx)?.path.clone();
            if view.explorer_state.selected_paths.contains(&focused_path) {
                return Some(focused_path);
            }
        }

        let mut selected_paths: Vec<PathBuf> =
            view.explorer_state.selected_paths.iter().cloned().collect();
        selected_paths.sort();
        selected_paths.into_iter().next()
    }

    fn selected_paths_for_properties(&self) -> Option<Vec<PathBuf>> {
        let view = self.active_tab().view(self.focused_split);
        if view.explorer_state.selected_paths.is_empty() {
            return None;
        }

        let mut paths: Vec<PathBuf> = view.explorer_state.selected_paths.iter().cloned().collect();
        paths.sort();
        paths.dedup();
        Some(paths)
    }

    fn shortcut_pressed(&self, ctx: &egui::Context, index: usize) -> bool {
        let binding = self
            .settings_window
            .current_settings
            .hotkey_values
            .get(index)
            .map_or(HOTKEYS[index].0, String::as_str);
        ctx.input(|input| hotkey_pressed(input, binding))
    }

    /* These work while something is typed too, such as in the search box. */
    fn handle_tab_shortcuts(&mut self, ctx: &egui::Context) -> bool {
        const TABS: [usize; 7] = [5, 4, 23, 3, 2, 18, 19];
        if let Some(index) = TABS.into_iter().find(|i| self.shortcut_pressed(ctx, *i)) {
            self.run_command(ctx, index);
            return true;
        }
        let Some(index) = tab_by_number(ctx, self.tabs.len()) else {
            return false;
        };
        let action = TabsAction {
            activate: Some(self.tabs[index].id),
            ..Default::default()
        };
        self.handle_tabs_action(Some(action), None);
        true
    }

    pub fn handle_global_shortcuts(&mut self, ctx: &egui::Context) {
        const GO_TO: usize = 26;
        const OTHERS: [usize; 9] = [20, 21, 22, 6, 7, 0, 8, 9, 10];
        if self.go_to.is_some() && self.shortcut_pressed(ctx, GO_TO) {
            self.toggle_go_to(ctx);
            return;
        }
        if self.global_shortcuts_disabled(ctx) {
            return;
        }
        if self.shortcut_pressed(ctx, GO_TO) {
            self.toggle_go_to(ctx);
            return;
        }
        if self.handle_tab_shortcuts(ctx) || ctx.egui_wants_keyboard_input() {
            return;
        }
        if let Some(index) = OTHERS.into_iter().find(|i| self.shortcut_pressed(ctx, *i)) {
            self.run_command(ctx, index);
        }
    }

    /* Does what the shortcut at this place in the list stands for. */
    pub(crate) fn run_command(&mut self, ctx: &egui::Context, index: usize) {
        let active = self.active_tab().id;
        let typing_a_path = self
            .active_tab()
            .view(self.focused_split)
            .breadcrumb_path_editing;
        let mut tabs = TabsAction::default();
        match index {
            0 => self.toggle_fullscreen(),
            1 => {
                let paths = self
                    .selected_paths_for_properties()
                    .unwrap_or_else(|| vec![self.current_nav().current.clone()]);
                self.handle_context_action(ItemViewerContextAction::CopyPath(paths));
            }
            2 => tabs.close = Some(active),
            3 => tabs.open_new = true,
            4 => self.activate_tab_relative(1),
            5 => self.activate_tab_relative(-1),
            6 => self.create_new_folder(),
            7 => self.load_path(),
            8 => self.enter_address_bar_edit_mode(),
            9 => {
                if self.rename_state.is_none()
                    && !typing_a_path
                    && let Some(path) = self.selected_path_for_rename()
                {
                    handle_pending_actions(Some(ItemViewerAction::StartEdit(path)), self);
                }
            }
            10 => {
                if !typing_a_path && let Some(paths) = self.selected_paths_for_properties() {
                    self.open_properties_multi(&paths);
                }
            }
            18 => tabs.reopen_closed = true,
            19 => tabs.duplicate = Some(active),
            20 => {
                let folder = self.current_nav().current.clone();
                crate::gui::windows::tab_moves::open_in_new_window(folder);
            }
            21 => {
                let folder = self.current_nav().current.clone();
                crate::gui::windows::containers::itemviewer_navbar::open_default_terminal(&folder);
            }
            22 => {
                let settings = &mut self.settings_window.current_settings;
                settings.show_hidden_files_folders = !settings.show_hidden_files_folders;
                self.save_app_settings_to_disk();
                self.reload_shown_views();
            }
            23 => self.toggle_split_for_active_tab(),
            25 => self.settings_window.open = true,
            26 => self.toggle_go_to(ctx),
            _ => {}
        }
        if matches!(index, 2 | 3 | 18 | 19) {
            self.handle_tabs_action(Some(tabs), None);
        }
    }

    fn activate_tab_relative(&mut self, delta: isize) {
        if self.tabs.is_empty() {
            return;
        }

        let len = self.tabs.len() as isize;
        let next = (self.active_tab as isize + delta).rem_euclid(len) as usize;
        let id = self.tabs[next].id;
        let action = TabsAction {
            activate: Some(id),
            ..Default::default()
        };
        self.handle_tabs_action(Some(action), None);
    }

    fn toggle_fullscreen(&mut self) {
        if let Some(hwnd) = self.hwnd {
            toggle_full_screen(hwnd);
        }
    }

    pub fn handle_throttle_size_requests(&mut self, ctx: &egui::Context) {
        // Throttle size requests to keep UI responsive
        let should_pause =
            ctx.input(|i| i.pointer.any_down() || i.smooth_scroll_delta.y.abs() > 0.0);
        if should_pause {
            return;
        }
        self.handle_throttle_size_requests_for(SplitSide::Primary);
        if self.active_tab().split_view.is_some() {
            self.handle_throttle_size_requests_for(SplitSide::Secondary);
        }
    }

    fn handle_throttle_size_requests_for(&mut self, side: SplitSide) {
        let view = self.active_tab_mut().view_mut(side);
        if view.size_req_tx.is_none() {
            return;
        }
        for _ in 0..6 {
            match view.pending_size_queue.pop_front() {
                Some(path) => {
                    let _ = view.size_req_tx.as_ref().unwrap().send(path);
                }
                None => break,
            }
        }
    }

    pub fn handle_directory_size_updates(&mut self, ctx: &egui::Context) {
        let mut any_updated = self.handle_directory_size_updates_for(SplitSide::Primary);
        if self.active_tab().split_view.is_some() {
            any_updated |= self.handle_directory_size_updates_for(SplitSide::Secondary);
        }
        if any_updated {
            ctx.request_repaint();
        }
    }

    fn handle_directory_size_updates_for(&mut self, side: SplitSide) -> bool {
        if self.active_tab().view(side).size_rx.is_none() {
            return false;
        }

        let mut updated = false;
        for _ in 0..128 {
            let received = self
                .active_tab()
                .view(side)
                .size_rx
                .as_ref()
                .unwrap()
                .try_recv();
            match received {
                Ok((path, size, done)) => {
                    if done {
                        self.active_tab_mut()
                            .view_mut(side)
                            .pending_size_set
                            .remove(&path);
                    }
                    self.folder_sizes.insert(
                        path.clone(),
                        ItemViewerFolderSizeState { bytes: size, done },
                    );
                    let view = self.active_tab_mut().view_mut(side);
                    if let Some(item) = view.files.iter_mut().find(|f| f.path == path) {
                        item.file_size = Some(size);
                        updated = true;
                    }
                }
                Err(_) => break,
            }
        }

        let sort_keys = self.active_tab().view(side).sort_keys.clone();
        if updated && sort_keys.iter().any(|key| key.column == SortColumn::Size) {
            let tag_counts = self.tag_counts_for_sort_keys(&sort_keys);
            let view = self.active_tab_mut().view_mut(side);
            sort_files_by_keys(&mut view.files, &sort_keys, &tag_counts);
            view.item_viewer_filter_state.dirty = true;
        }
        updated
    }

    pub fn handle_directory_batch_recieve(&mut self, ctx: &egui::Context) {
        let mut any_updated = self.take_in_listing(SplitSide::Primary, Duration::ZERO);
        if self.active_tab().split_view.is_some() {
            any_updated |= self.take_in_listing(SplitSide::Secondary, Duration::ZERO);
        }
        if any_updated {
            ctx.request_repaint();
        }
        let tab = self.active_tab();
        let still_reading = tab.primary_view.rx.is_some()
            || tab.split_view.as_ref().is_some_and(|v| v.rx.is_some());
        if still_reading {
            /* A folder's reader does not wake the window itself. */
            ctx.request_repaint_after(LISTING_POLL);
        }
    }

    /* Collects what the folder's reader has found, waiting up to `patience` for the rest,
    and puts it on screen when it is due. True when the list changed. */
    fn take_in_listing(&mut self, side: SplitSide, patience: Duration) -> bool {
        let begun = Instant::now();
        let view = self.active_tab().view(side);
        let Some(rx) = view.rx.as_ref() else {
            return false;
        };
        let mut batch = Vec::new();
        let mut finished = false;
        while begun.elapsed() < patience.max(LISTING_SLICE) {
            let left = patience.saturating_sub(begun.elapsed());
            match rx.recv_timeout(left) {
                Ok(item) => batch.push(item),
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => break,
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                    finished = true;
                    break;
                }
            }
        }

        /* The places on the Network page are whole drives of other computers. */
        let folder_scanning_enabled = self
            .settings_window
            .current_settings
            .folder_scanning_enabled
            && !crate::core::launch::is_virtual_path(&self.active_tab().view(side).nav.current);
        if folder_scanning_enabled {
            for item in batch.iter_mut().filter(|item| item.is_dir) {
                let known = self.folder_sizes.entry(item.path.clone()).or_insert(
                    ItemViewerFolderSizeState {
                        bytes: 0,
                        done: false,
                    },
                );
                /* Listed again: it keeps its place in a list sorted by size. */
                item.file_size = (known.bytes > 0).then_some(known.bytes);
                let view = self.active_tab_mut().view_mut(side);
                if view.pending_size_set.insert(item.path.clone()) {
                    view.pending_size_queue.push_back(item.path.clone());
                }
            }
        }

        let view = self.active_tab_mut().view_mut(side);
        let due = view.arrivals.take_due(batch, finished, Instant::now());
        if finished {
            view.rx = None;
            view.is_loading = false;
        }
        let Some(mut arrived) = due else {
            return false;
        };
        let sort_keys = view.sort_keys.clone();
        let tag_counts = self.tag_counts_for_sort_keys(&sort_keys);
        let view = self.active_tab_mut().view_mut(side);
        if view.arrivals.replaces() {
            sort_files_by_keys(&mut arrived, &sort_keys, &tag_counts);
            swap_in_relisted_files(view, arrived);
            return true;
        }
        if view.search.is_some() {
            let shown: std::collections::HashSet<&Path> =
                view.files.iter().map(|file| file.path.as_path()).collect();
            arrived.retain(|item| !shown.contains(item.path.as_path()));
        }
        let mut files = std::mem::take(&mut view.files);
        files.extend(arrived);
        sort_files_by_keys(&mut files, &sort_keys, &tag_counts);
        swap_in_relisted_files(view, files);
        true
    }
}

/* Ctrl+1 to Ctrl+8 are the first tabs and Ctrl+9 is the last one, as in browsers. */
pub(crate) fn numbered_tab(number: usize, count: usize) -> Option<usize> {
    match number {
        9 => count.checked_sub(1),
        number => number.checked_sub(1).filter(|index| *index < count),
    }
}

/* Who the keyboard belongs to: whatever lies over the window comes first. */
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum KeyOwner {
    Window,
    Menu,
    Dialog,
}

/* Takes out of a frame's input what the window under a dialog or an open menu must not see.
The caller puts it back before the dialogs are drawn. */
pub(crate) fn hold_back_keys(events: &mut Vec<egui::Event>, owner: KeyOwner) -> Vec<egui::Event> {
    use egui::{Event, Key};
    if owner == KeyOwner::Window {
        return Vec::new();
    }
    let (held, kept) = std::mem::take(events)
        .into_iter()
        .partition(|event| match event {
            Event::Key {
                key: Key::Escape | Key::Enter | Key::Space,
                ..
            } => owner == KeyOwner::Dialog,
            Event::Key { .. }
            | Event::Text(_)
            | Event::Copy
            | Event::Cut
            | Event::Paste(_)
            | Event::Ime(_) => true,
            _ => false,
        });
    *events = kept;
    held
}

fn tab_by_number(ctx: &egui::Context, count: usize) -> Option<usize> {
    use egui::Key;
    let keys = [
        Key::Num1,
        Key::Num2,
        Key::Num3,
        Key::Num4,
        Key::Num5,
        Key::Num6,
        Key::Num7,
        Key::Num8,
        Key::Num9,
    ];
    let number = ctx.input(|i| {
        let only_ctrl = i.modifiers.ctrl && !i.modifiers.shift && !i.modifiers.alt;
        only_ctrl
            .then(|| keys.iter().position(|key| i.key_pressed(*key)))
            .flatten()
    })?;
    numbered_tab(number + 1, count)
}

pub(crate) fn active_tab_after_close(active: usize, closed: usize, remaining: usize) -> usize {
    if closed < active {
        active - 1
    } else {
        active.min(remaining.saturating_sub(1))
    }
}
// Index of the tab with `id`. Ids come from a cached list that can be stale,
// so a miss is returned as `None` for the caller to ignore.
fn tab_index_for_id(mut tab_ids: impl Iterator<Item = u64>, id: u64) -> Option<usize> {
    tab_ids.position(|t| t == id)
}

#[cfg(test)]
#[path = "../../../tests/unit/window_state.rs"]
mod window_state_tests;

#[cfg(test)]
#[path = "../../../tests/unit/tabs_and_shell.rs"]
mod tests;
pub fn calculate_folder_sizes_parallel(
    req_rx: Receiver<PathBuf>,
    done_tx: Sender<(PathBuf, u64, bool)>,
    shutdown: Arc<AtomicBool>,
    num_threads: usize,
) -> Vec<std::thread::JoinHandle<()>> {
    let req_rx = Arc::new(req_rx);
    let mut handles = Vec::with_capacity(num_threads);

    for _ in 0..num_threads {
        let rx = Arc::clone(&req_rx);
        let tx = done_tx.clone();
        let shutdown = Arc::clone(&shutdown);

        let handle = thread::spawn(move || {
            // Loop until channel closes or shutdown is triggered
            while !shutdown.load(Ordering::Relaxed) {
                // Use blocking recv; will wake immediately on a message or channel close
                let path = match rx.recv() {
                    Ok(p) => p,
                    Err(_) => break, // Channel closed
                };

                // Stop on shutdown, or once nobody is listening for results
                // (the view navigated away or was closed). Otherwise the scan
                // keeps walking the whole tree in the background.
                if !parallel_directory_scan(path, tx.clone(), &shutdown) {
                    break;
                }
            }
        });

        handles.push(handle);
    }

    handles
}

pub fn handle_pending_actions(pending_action: Option<ItemViewerAction>, explorer: &mut MainWindow) {
    if let Some(action) = pending_action {
        let side = explorer.focused_split;
        let is_drive_view = explorer.active_tab().view(side).nav.is_root();
        let is_recycle_bin_view = explorer.active_tab().view(side).nav.is_recycle_bin();
        if is_recycle_bin_view {
            match &action {
                ItemViewerAction::CreateFolder
                | ItemViewerAction::CreateFile
                | ItemViewerAction::OpenTerminal
                | ItemViewerAction::Open(_)
                | ItemViewerAction::OpenWithDefault(_)
                | ItemViewerAction::OpenFileLocation(_)
                | ItemViewerAction::OpenInNewTab(_)
                | ItemViewerAction::OpenInBackgroundTab(_)
                | ItemViewerAction::OpenInSplitView(_)
                | ItemViewerAction::StartEdit(_)
                | ItemViewerAction::FilesDropped(_)
                | ItemViewerAction::MoveItems { .. }
                | ItemViewerAction::TransferItems { .. }
                | ItemViewerAction::Context(ItemViewerContextAction::Copy(_))
                | ItemViewerAction::Context(ItemViewerContextAction::CopyPath(_))
                | ItemViewerAction::Context(ItemViewerContextAction::CopyName(_))
                | ItemViewerAction::Context(ItemViewerContextAction::Paste)
                | ItemViewerAction::Context(ItemViewerContextAction::ManageTags(_))
                | ItemViewerAction::Context(ItemViewerContextAction::RenameRequest(_, _))
                | ItemViewerAction::Context(ItemViewerContextAction::RenameCancel) => {
                    return;
                }
                _ => {}
            }
        }

        match action {
            ItemViewerAction::Sort {
                column,
                additive,
                remove,
            } => explorer.toggle_sort(column, additive, remove),
            ItemViewerAction::ToggleColumnVisibility(column) => {
                let (new_order, is_drive_view, is_recycle_bin_view, snapshot) = {
                    let view = explorer.active_tab_mut().view_mut(side);
                    // Derive the view kind from the view that produced the action. The
                    // focused split can differ from the view being processed here, and
                    // using global navigation state can otherwise persist the wrong
                    // column collection for directory views.
                    let is_drive_view = view.nav.is_root();
                    let is_recycle_bin_view = view.nav.is_recycle_bin();

                    let changed = view.column_state.toggle_column_visibility(
                        is_drive_view,
                        is_recycle_bin_view,
                        column,
                    );
                    let new_order = changed.then(|| {
                        view.column_state
                            .order(is_drive_view, is_recycle_bin_view)
                            .to_vec()
                    });
                    let snapshot = changed.then(|| directory_settings_snapshot_for_view(view));
                    (new_order, is_drive_view, is_recycle_bin_view, snapshot)
                };

                if let (Some(order), Some(snapshot)) = (new_order, snapshot) {
                    explorer.apply_item_viewer_column_order(
                        side,
                        is_drive_view,
                        is_recycle_bin_view,
                        &order,
                    );
                    let _ = persist_directory_settings_snapshot(
                        &mut explorer.settings_window.current_settings,
                        snapshot,
                    );
                    explorer.save_app_settings_to_disk();
                }
            }
            ItemViewerAction::FitColumn(column) => {
                let view = explorer.active_tab_mut().view_mut(side);

                view.column_state.pending_fit_request =
                    Some(ItemViewerColumnFitRequest::Column(column));

                view.column_state.layout_generation =
                    view.column_state.layout_generation.wrapping_add(1);
            }

            ItemViewerAction::FitAllColumns => {
                let view = explorer.active_tab_mut().view_mut(side);

                view.column_state.pending_fit_request = Some(ItemViewerColumnFitRequest::All);

                view.column_state.layout_generation =
                    view.column_state.layout_generation.wrapping_add(1);
            }
            ItemViewerAction::CreateFolder => explorer.create_new_folder(),
            ItemViewerAction::CreateFile => explorer.create_new_file(),
            ItemViewerAction::CreateShellNew(entry) => explorer.create_shell_new_item(&entry),
            ItemViewerAction::CreateNewOfType(name) => explorer.create_new_of_type(&name),
            ItemViewerAction::CreateShortcut => {
                let dir = explorer.current_nav().current.clone();
                if let Err(err) = crate::core::shell_settings::start_shortcut_wizard(&dir) {
                    eprintln!("New shortcut failed: {}", err);
                }
            }
            ItemViewerAction::RefreshCurrentDirectory => explorer.load_path(),
            ItemViewerAction::OpenTerminal => {
                let current_dir = explorer.current_nav().current.clone();
                open_default_terminal(&current_dir);
            }
            ItemViewerAction::SetDisplayMode(mode) => {
                explorer.active_tab_mut().view_mut(side).display_mode = mode;
            }
            ItemViewerAction::SetIconSize(size) => {
                let view = explorer.active_tab_mut().view_mut(side);
                view.display_mode =
                    crate::gui::windows::containers::structs::ItemViewerDisplayMode::Gallery;
                view.gallery_state.set_thumbnail_size(size);
            }
            ItemViewerAction::SetGroupBy(by) => {
                let view = explorer.active_tab_mut().view_mut(side);
                crate::gui::windows::containers::grouping::set_group_by_for(&view.nav.current, by);
                view.item_viewer_filter_state.dirty = true;
            }
            ItemViewerAction::ShowFolderShellMenu(dir) => {
                if let Some(hwnd) = explorer.hwnd
                    && let Ok(menu) =
                        crate::gui::windows::shell_context_menu::ShellContextMenu::for_background(
                            &dir, hwnd,
                        )
                {
                    let _ = menu.show_native(hwnd);
                }
            }
            ItemViewerAction::ShowShellMenu(path) => {
                if let Some(hwnd) = explorer.hwnd
                    && let Ok(menu) =
                        crate::gui::windows::shell_context_menu::ShellContextMenu::for_paths(
                            &[path],
                            hwnd,
                        )
                {
                    let _ = menu.show_native(hwnd);
                }
            }
            ItemViewerAction::MoveColumnLeft(column) => {
                let moved = {
                    let view = explorer.active_tab_mut().view_mut(side);
                    view.column_state
                        .move_column(is_drive_view, is_recycle_bin_view, column, -1)
                };
                if moved {
                    let order = explorer
                        .active_tab()
                        .view(side)
                        .column_state
                        .order(is_drive_view, is_recycle_bin_view)
                        .to_vec();
                    explorer.apply_item_viewer_column_order(
                        side,
                        is_drive_view,
                        is_recycle_bin_view,
                        &order,
                    );
                    let snapshot =
                        directory_settings_snapshot_for_view(explorer.active_tab().view(side));
                    let _ = persist_directory_settings_snapshot(
                        &mut explorer.settings_window.current_settings,
                        snapshot,
                    );
                    explorer.save_app_settings_to_disk();
                }
            }
            ItemViewerAction::MoveColumnRight(column) => {
                let moved = {
                    let view = explorer.active_tab_mut().view_mut(side);
                    view.column_state
                        .move_column(is_drive_view, is_recycle_bin_view, column, 1)
                };
                if moved {
                    let order = explorer
                        .active_tab()
                        .view(side)
                        .column_state
                        .order(is_drive_view, is_recycle_bin_view)
                        .to_vec();
                    explorer.apply_item_viewer_column_order(
                        side,
                        is_drive_view,
                        is_recycle_bin_view,
                        &order,
                    );
                    let snapshot =
                        directory_settings_snapshot_for_view(explorer.active_tab().view(side));
                    let _ = persist_directory_settings_snapshot(
                        &mut explorer.settings_window.current_settings,
                        snapshot,
                    );
                    explorer.save_app_settings_to_disk();
                }
            }
            ItemViewerAction::MoveColumnToStart(column) => {
                let moved = {
                    let view = explorer.active_tab_mut().view_mut(side);
                    view.column_state.move_column_to_edge(
                        is_drive_view,
                        is_recycle_bin_view,
                        column,
                        true,
                    )
                };
                if moved {
                    let order = explorer
                        .active_tab()
                        .view(side)
                        .column_state
                        .order(is_drive_view, is_recycle_bin_view)
                        .to_vec();
                    explorer.apply_item_viewer_column_order(
                        side,
                        is_drive_view,
                        is_recycle_bin_view,
                        &order,
                    );
                    let snapshot =
                        directory_settings_snapshot_for_view(explorer.active_tab().view(side));
                    let _ = persist_directory_settings_snapshot(
                        &mut explorer.settings_window.current_settings,
                        snapshot,
                    );
                    explorer.save_app_settings_to_disk();
                }
            }
            ItemViewerAction::MoveColumnToEnd(column) => {
                let moved = {
                    let view = explorer.active_tab_mut().view_mut(side);
                    view.column_state.move_column_to_edge(
                        is_drive_view,
                        is_recycle_bin_view,
                        column,
                        false,
                    )
                };
                if moved {
                    let order = explorer
                        .active_tab()
                        .view(side)
                        .column_state
                        .order(is_drive_view, is_recycle_bin_view)
                        .to_vec();
                    explorer.apply_item_viewer_column_order(
                        side,
                        is_drive_view,
                        is_recycle_bin_view,
                        &order,
                    );
                    let snapshot =
                        directory_settings_snapshot_for_view(explorer.active_tab().view(side));
                    let _ = persist_directory_settings_snapshot(
                        &mut explorer.settings_window.current_settings,
                        snapshot,
                    );
                    explorer.save_app_settings_to_disk();
                }
            }
            ItemViewerAction::Select(path) => {
                let idx = {
                    let view = explorer.active_tab().view(explorer.focused_split);
                    view.shown_files()
                        .position(|file| file.path == path)
                        .or_else(|| view.files.iter().position(|f| f.path == path))
                };

                let side = explorer.focused_split;
                let view = explorer.active_tab_mut().view_mut(side);
                view.explorer_state.selected_paths.insert(path.clone());
                if let Some(idx) = idx {
                    view.explorer_state.selection_anchor = Some(idx);
                    view.explorer_state.selection_focus = Some(idx);
                }
            }
            ItemViewerAction::Deselect(path) => {
                let side = explorer.focused_split;
                explorer
                    .active_tab_mut()
                    .view_mut(side)
                    .explorer_state
                    .selected_paths
                    .remove(&path);
            }
            ItemViewerAction::SelectAll => {
                let selected: Vec<PathBuf> = {
                    let view = explorer.active_tab().view(explorer.focused_split);
                    view.shown_files().map(|file| file.path.clone()).collect()
                };
                let side = explorer.focused_split;
                let view = explorer.active_tab_mut().view_mut(side);
                view.explorer_state.selected_paths.clear();
                view.explorer_state.selected_paths.extend(selected);
            }
            ItemViewerAction::Undo => explorer.undo_last(),
            ItemViewerAction::Redo => explorer.redo_last(),
            ItemViewerAction::InvertSelection => {
                let side = explorer.focused_split;
                let view = explorer.active_tab_mut().view_mut(side);
                let visible: Vec<PathBuf> =
                    view.shown_files().map(|file| file.path.clone()).collect();
                let selected = &mut view.explorer_state.selected_paths;
                for path in visible {
                    if !selected.remove(&path) {
                        selected.insert(path);
                    }
                }
            }
            ItemViewerAction::DeselectAll => {
                let side = explorer.focused_split;
                explorer
                    .active_tab_mut()
                    .view_mut(side)
                    .explorer_state
                    .selected_paths
                    .clear();
            }
            ItemViewerAction::RangeSelect(paths) => {
                // Clear current selection and add all range-selected files
                let side = explorer.focused_split;
                let view = explorer.active_tab_mut().view_mut(side);
                view.explorer_state.selected_paths.clear();
                for path in &paths {
                    view.explorer_state.selected_paths.insert(path.clone());
                }
            }
            ItemViewerAction::Open(path) => {
                open_path_in_explorer(explorer, path);
            }
            ItemViewerAction::OpenWithDefault(paths) => {
                for path in paths {
                    let path = resolve_shortcut_target(&path).unwrap_or(path);

                    if path.is_dir() {
                        open_path_in_explorer(explorer, path);
                        continue;
                    }

                    native_ops::open_file(&path);
                }
            }
            ItemViewerAction::OpenFileLocation(paths) => {
                open_file_locations_in_explorer(explorer, paths);
            }
            ItemViewerAction::OpenInNewTab(path) => {
                explorer.open_new_tab(path);
                explorer.load_path();
            }
            ItemViewerAction::OpenInBackgroundTab(path) => {
                explorer.open_new_tab_in_background(path);
            }
            ItemViewerAction::OpenInSplitView(path) => {
                explorer.open_path_in_split(path);
            }
            ItemViewerAction::Context(action) => {
                explorer.handle_context_action(action);
            }
            ItemViewerAction::StartEdit(path)
                if crate::core::launch::own_place_above(&path).is_some() => {}
            ItemViewerAction::StartEdit(path) if explorer.selection_with(&path).len() > 1 => {
                explorer.batch_rename = Some(crate::gui::windows::batch_rename::BatchRename::new(
                    &explorer.selection_with(&path),
                ));
            }
            ItemViewerAction::StartEdit(path) => {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                explorer.rename_state = Some(RenameState {
                    path,
                    new_name: name,
                    should_focus: true,
                    validation_error_show: false,
                });
            }
            ItemViewerAction::ReplaceSelection(path) => {
                let idx = {
                    let view = explorer.active_tab().view(explorer.focused_split);
                    // Row indices (anchor/focus) always refer to the filtered list.
                    crate::gui::windows::containers::itemviewer_helper::filtered_row_index(
                        &view.files,
                        &view.item_viewer_filter_state.cached_indices,
                        &path,
                    )
                };

                let side = explorer.focused_split;
                let view = explorer.active_tab_mut().view_mut(side);
                view.explorer_state.selected_paths.clear();
                view.explorer_state.selected_paths.insert(path.clone());
                if let Some(idx) = idx {
                    view.explorer_state.selection_anchor = Some(idx);
                    view.explorer_state.selection_focus = Some(idx);
                }
            }
            ItemViewerAction::FilesDropped(dropped_files) => {
                let valid_files: Vec<PathBuf> =
                    dropped_files.into_iter().filter(|p| p.exists()).collect();

                let current_path = explorer.current_nav().current.clone();
                /* Dropping items onto the folder they already live in cancels the drop. */
                let valid_files =
                    crate::core::utils::files::sources_outside(&valid_files, &current_path);
                if valid_files.is_empty() {
                    return;
                }

                explorer.dropped_files = valid_files.clone();

                if let Err(e) = show_copy_move_dialog(valid_files, &current_path) {
                    eprintln!("Failed to show copy/move dialog: {}", e);
                }

                // ✅ Defer refresh (important)
                explorer.dropped_files_pending_ui_refresh = true;
            }
            ItemViewerAction::MoveItems {
                sources,
                target_dir,
            } => {
                clear_drag_states(explorer);
                explorer.drop_items(&sources, target_dir);
            }
            ItemViewerAction::TransferItems {
                sources,
                target_dir,
                effect,
            } => {
                clear_drag_states(explorer);
                explorer.transfer_items(&sources, target_dir, effect);
            }
            ItemViewerAction::ColumnSizesChanged { finished } => {
                let snapshot =
                    directory_settings_snapshot_for_view(explorer.active_tab().view(side));
                let _ = persist_directory_settings_snapshot(
                    &mut explorer.settings_window.current_settings,
                    snapshot,
                );

                explorer.save_or_defer_column_settings_to_disk(finished);
            }
        }
    }
}

/* Shares and computers on the Network page stand for all that is in them; a slip of the
finger there must not delete or move it. */
pub(crate) fn changes_a_network_place(action: &ItemViewerContextAction) -> bool {
    let paths = match action {
        ItemViewerContextAction::Delete { paths, .. } | ItemViewerContextAction::Cut(paths) => {
            paths.as_slice()
        }
        ItemViewerContextAction::RenameRequest(path, _) => std::slice::from_ref(path),
        _ => return false,
    };
    paths
        .iter()
        .any(|path| crate::core::launch::own_place_above(path).is_some())
}

/* The dragged rows can disappear as soon as the drop runs, so every view's drag state
is cleared first: a stale release must not queue the same paths twice. */
fn clear_drag_states(explorer: &mut MainWindow) {
    let tab = explorer.active_tab_mut();
    for view in std::iter::once(&mut tab.primary_view).chain(tab.split_view.as_mut()) {
        view.drag_state.active = false;
        view.drag_state.start_pos = None;
        view.drag_state.source_items.clear();
    }
}

fn open_path_in_explorer(explorer: &mut MainWindow, path: PathBuf) {
    {
        let side = explorer.focused_split;
        let view = explorer.active_tab_mut().view_mut(side);
        view.explorer_state.selected_paths.clear();
        view.explorer_state.selected_paths.insert(path.clone());
        view.item_viewer_filter_state.dirty = true;
        view.item_viewer_filter_state.cached_indices.clear();
    }
    let snapshot =
        directory_settings_snapshot_for_view(explorer.active_tab().view(explorer.focused_split));
    let _ = persist_directory_settings_snapshot(
        &mut explorer.settings_window.current_settings,
        snapshot,
    );

    // Store current path in navigation history before navigating.
    if let Some(parent) = explorer.current_nav().get_parent() {
        let current = explorer.current_nav().current.clone();
        let side = explorer.focused_split;
        explorer
            .active_tab_mut()
            .view_mut(side)
            .explorer_state
            .navigation_history
            .insert(parent, current);
    }

    explorer.current_nav_mut().go_to(path);
    explorer.mark_tab_infos_dirty();
    explorer.load_path();
}

fn open_file_locations_in_explorer(explorer: &mut MainWindow, paths: Vec<PathBuf>) {
    /* In the order the items are given, so the tabs come in an order one expects. */
    let mut locations: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();

    for path in paths {
        let Some(target) = resolve_shortcut_target(&path) else {
            continue;
        };
        let Some(parent) = target
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        else {
            continue;
        };

        let parent = parent.to_path_buf();
        match locations.iter_mut().find(|(folder, _)| *folder == parent) {
            Some((_, targets)) => targets.push(target),
            None => locations.push((parent, vec![target])),
        }
    }

    for (index, (folder, targets)) in locations.into_iter().enumerate() {
        if index > 0 {
            explorer.open_new_tab(folder.clone());
        }

        prepare_file_location_navigation(explorer, folder, targets);
        explorer.load_path();
    }
}

fn prepare_file_location_navigation(
    explorer: &mut MainWindow,
    folder: PathBuf,
    targets: Vec<PathBuf>,
) {
    let side = explorer.focused_split;
    explorer
        .active_tab_mut()
        .view_mut(side)
        .explorer_state
        .pending_selection_paths = Some(targets);
    explorer.current_nav_mut().go_to(folder);
    explorer.mark_tab_infos_dirty();
}

// True (and clears `pending`) when a deferred theme save should be written
// now: something changed and no pointer button is held (drag finished).
fn take_theme_save(pending: &mut bool, pointer_down: bool) -> bool {
    if *pending && !pointer_down {
        *pending = false;
        true
    } else {
        false
    }
}

// True when the font family must be rebuilt for `font_name`, recording it.
// Colors and sizes never need a font reload.
pub(crate) fn font_needs_reload(applied: &mut Option<String>, font_name: &str) -> bool {
    if applied.as_deref() == Some(font_name) {
        false
    } else {
        *applied = Some(font_name.to_string());
        true
    }
}

pub fn handle_draw_customizetheme_window(
    i18n: &I18n,
    ctx: &egui::Context,
    theme_customizer: &mut ThemeCustomizer,
    palette: &ThemePalette,
    current_mode: ThemeMode,
    theme_dirty: &mut bool,
    theme_save_pending: &mut bool,
) {
    if let Some(action) = draw_theme_customizer(&i18n, ctx, theme_customizer, palette) {
        match action {
            ThemeCustomizerAction::ThemeUpdated(mode) => {
                let updated = match mode {
                    ThemeMode::Dark => theme_customizer.dark_palette.clone(),
                    ThemeMode::Light => theme_customizer.light_palette.clone(),
                };
                set_palette(mode, updated);
                // Persist once the drag ends instead of on every dragged frame.
                *theme_save_pending = true;

                if mode == current_mode {
                    *theme_dirty = true;
                }
            }
            ThemeCustomizerAction::ResetToDefaults(mode) => {
                let default = get_default_palette(mode);
                match mode {
                    ThemeMode::Dark => theme_customizer.dark_palette = default.clone(),
                    ThemeMode::Light => theme_customizer.light_palette = default.clone(),
                }
                set_palette(mode, default);
                save_theme_settings(
                    &theme_customizer.light_palette,
                    &theme_customizer.dark_palette,
                );

                if mode == current_mode {
                    *theme_dirty = true;
                }
            }
        }
    }

    let pointer_down = ctx.input(|i| i.pointer.any_down());
    if take_theme_save(theme_save_pending, pointer_down) {
        save_theme_settings(
            &theme_customizer.light_palette,
            &theme_customizer.dark_palette,
        );
    }
}

#[cfg(test)]
mod performance_tests {
    use super::*;

    #[test]
    fn theme_save_waits_for_pointer_release() {
        let mut pending = false;
        assert!(!take_theme_save(&mut pending, false));
        pending = true;
        assert!(!take_theme_save(&mut pending, true));
        assert!(pending);
        assert!(take_theme_save(&mut pending, false));
        assert!(!pending);
        assert!(!take_theme_save(&mut pending, false));
    }

    #[test]
    fn font_reloads_only_when_the_family_changes() {
        let mut applied = None;
        assert!(font_needs_reload(&mut applied, "Segoe UI"));
        assert!(!font_needs_reload(&mut applied, "Segoe UI"));
        assert!(font_needs_reload(&mut applied, "Arial"));
        assert!(!font_needs_reload(&mut applied, "Arial"));
    }

    fn init_com() {
        // Shell calls need COM on the test thread; the app does this in main.rs.
        #[cfg(windows)]
        unsafe {
            use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
    }

    fn missing_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("eden-test-missing-{}-{name}", std::process::id()))
    }

    #[test]
    fn tab_index_for_id_finds_known_and_ignores_stale_ids() {
        let ids = [3u64, 7, 9];
        assert_eq!(tab_index_for_id(ids.into_iter(), 7), Some(1));
        assert_eq!(tab_index_for_id(ids.into_iter(), 8), None);
        assert_eq!(tab_index_for_id(std::iter::empty(), 1), None);
    }

    #[test]
    fn rename_missing_source_returns_error_instead_of_panicking() {
        init_com();
        let source = missing_path("rename.txt");
        assert!(native_ops::rename_item(&source, "renamed.txt").is_err());
    }
}
