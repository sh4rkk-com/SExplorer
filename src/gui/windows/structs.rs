use crate::core::drives::DriveInfo;
use crate::core::indexer::{DirectorySettingsSnapshot, WindowSizeMode};
use crate::gui::theme::{ThemeMode, ThemePalette};
use crate::gui::utils::SortColumn;
use crate::gui::windows::containers::enums::ItemViewerHeaderColumn;
use crate::gui::windows::containers::structs::FavoriteItem;
use crate::gui::windows::customizetheme::ThemeFile;
use crate::gui::windows::settings::HotkeyRefusal;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct AboutWindow {
    pub open: bool,
}

pub struct ThemeCustomizer {
    pub open: bool,
    pub selected_mode: ThemeMode,
    pub light_palette: ThemePalette,
    pub dark_palette: ThemePalette,
    /* A theme file being chosen, read or written by another thread. */
    pub file: Option<std::sync::mpsc::Receiver<ThemeFile>>,
    pub problem: Option<String>,
}

impl ThemeCustomizer {
    pub fn open_on(&mut self, mode: ThemeMode) {
        self.open = true;
        self.selected_mode = mode;
        self.problem = None;
    }

    pub fn palette_mut(&mut self, mode: ThemeMode) -> &mut ThemePalette {
        match mode {
            ThemeMode::Dark => &mut self.dark_palette,
            ThemeMode::Light => &mut self.light_palette,
        }
    }
}

impl Default for ThemeCustomizer {
    fn default() -> Self {
        Self {
            open: false,
            selected_mode: ThemeMode::Dark,
            light_palette: crate::gui::theme::get_palette(ThemeMode::Light),
            dark_palette: crate::gui::theme::get_palette(ThemeMode::Dark),
            file: None,
            problem: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Navigation {
    pub current: PathBuf,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppSettings {
    pub folder_scanning_enabled: bool,
    pub show_hidden_files_folders: bool,
    pub show_item_viewer_icons: bool,
    pub windows_context_menu_enabled: bool,
    #[serde(default)]
    pub extra_actions_bar: bool,
    pub start_path: Option<PathBuf>,
    pub window_size_mode: WindowSizeMode,
    pub pinned_tabs: Vec<PathBuf>,
    pub remember_open_tabs: bool,
    pub unremembered_tabs: Vec<PathBuf>,
    #[serde(default)]
    pub remembered_active_tab: Option<PathBuf>,
    pub time_format_24h: bool,
    pub date_style: crate::core::fs::DateStyle,
    pub sort_column: SortColumn,
    pub sort_ascending: bool,
    pub language: String,
    pub item_viewer_file_column_order: Vec<ItemViewerHeaderColumn>,
    pub item_viewer_drive_column_order: Vec<ItemViewerHeaderColumn>,
    pub recycle_bin_column_order: Vec<ItemViewerHeaderColumn>,
    pub item_viewer_file_column_sizes: Vec<f32>,
    pub item_viewer_drive_column_sizes: Vec<f32>,
    pub recycle_bin_column_sizes: Vec<f32>,
    pub directory_settings: Vec<DirectorySettingsSnapshot>,
    #[serde(default)]
    pub hotkey_values: Vec<String>,
}

#[derive(Default)]
pub struct SettingsWindow {
    pub open: bool,
    pub current_settings: AppSettings,
    pub show_reset_favorites_confirmation: bool,
    pub show_reset_confirmation: bool,
    pub show_reset_hotkeys_confirmation: bool,
    pub show_clear_directory_cache_confirmation: bool,
    pub selected_tab: SettingsTab,
    pub recording_hotkey: Option<usize>,
    /* The row, the keys and the reason of a shortcut that could not be taken. */
    pub refused_hotkey: Option<(usize, String, HotkeyRefusal)>,
    pub folder_choice: Option<std::sync::mpsc::Receiver<Option<PathBuf>>>,
    /* Whether SExplorer opens folders for other programs; asked once each time the window
    opens. */
    #[cfg(not(windows))]
    pub is_folder_app: Option<bool>,
}

impl SettingsWindow {
    pub fn close(&mut self) {
        let current_settings = std::mem::take(&mut self.current_settings);
        /* What was only half done does not wait for the next time. */
        *self = Self {
            current_settings,
            selected_tab: self.selected_tab,
            ..Self::default()
        };
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsTab {
    #[default]
    General,
    ViewDefaults,
    Hotkeys,
}

pub struct SidebarState {
    pub favorites: Vec<FavoriteItem>,
    pub item_clicked: Option<PathBuf>,
    pub dragging_favorite: Option<usize>,
    pub sidebar_default_width: f32,
    pub cached_drives: Vec<DriveInfo>,
    pub last_drive_refresh: Instant,
    pub non_ntfs_popup_path: Option<PathBuf>,
}

impl Default for SidebarState {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            favorites: vec![],
            dragging_favorite: None,
            item_clicked: None,
            sidebar_default_width: crate::core::shell_settings::explorer_nav_pane_sizer()
                .and_then(|sizer| crate::gui::explorer_style::nav_pane_width_from(&sizer))
                .unwrap_or(crate::gui::explorer_style::NAV_PANE_WIDTH),
            cached_drives: Vec::new(),
            last_drive_refresh: now.checked_sub(Duration::from_secs(60)).unwrap_or(now),
            non_ntfs_popup_path: None,
        }
    }
}
