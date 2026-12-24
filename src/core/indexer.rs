use crate::core::fs::{DateStyle, MY_PC_PATH};
use crate::gui::theme::{
    THEME_VERSION, THEME_VERSION_WITHOUT_OUTLINE, ThemePalette, get_default_palette,
};
use crate::gui::utils::SortKey;
use crate::gui::windows::containers::enums::ItemViewerHeaderColumn;
use crate::gui::windows::containers::structs::{GalleryThumbnailSize, ItemViewerDisplayMode};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Serialize, Deserialize)]
struct FavoritesSnapshot {
    favorites: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TagGroupSnapshot {
    pub id: u64,
    pub name: String,
    pub color: [u8; 4],
    pub items: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TagsSnapshot {
    #[serde(default = "default_tags_version")]
    pub version: u32,
    #[serde(default = "default_next_tag_group_id")]
    pub next_group_id: u64,
    #[serde(default)]
    pub groups: Vec<TagGroupSnapshot>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct AppSettingsSnapshot {
    folder_scanning_enabled: bool,
    #[serde(default = "default_show_hidden_files_folders")]
    show_hidden_files_folders: bool,
    #[serde(default = "default_show_item_viewer_icons")]
    show_item_viewer_icons: bool,
    #[serde(default)]
    windows_context_menu_enabled: bool,
    #[serde(default)]
    extra_actions_bar: bool,
    window_size_mode: WindowSizeMode,
    pub start_path: Option<PathBuf>,
    theme: Option<String>,
    #[serde(default)]
    pinned_tabs: Vec<PathBuf>,
    #[serde(default)]
    remember_open_tabs: bool,
    #[serde(default)]
    unremembered_tabs: Vec<PathBuf>,
    #[serde(default)]
    remembered_active_tab: Option<PathBuf>,
    #[serde(default)]
    time_format_24h: bool,
    #[serde(default = "default_date_style")]
    date_style: DateStyle,
    #[serde(default = "default_sort_column")]
    sort_column: crate::gui::utils::SortColumn,
    #[serde(default)]
    sort_ascending: bool,
    #[serde(default = "default_language")]
    language: String,
    #[serde(default = "default_item_viewer_file_column_order")]
    item_viewer_file_column_order: Vec<ItemViewerHeaderColumn>,
    #[serde(default = "default_item_viewer_drive_column_order")]
    item_viewer_drive_column_order: Vec<ItemViewerHeaderColumn>,
    #[serde(default = "default_recycle_bin_column_order")]
    recycle_bin_column_order: Vec<ItemViewerHeaderColumn>,
    #[serde(default = "default_item_viewer_file_column_size")]
    item_viewer_file_column_sizes: Vec<f32>,
    #[serde(default = "default_item_viewer_drive_column_size")]
    item_viewer_drive_column_sizes: Vec<f32>,
    #[serde(default = "default_recycle_bin_column_size")]
    recycle_bin_column_sizes: Vec<f32>,
    #[serde(default)]
    directory_settings: Vec<DirectorySettingsSnapshot>,
    #[serde(default)]
    hotkey_values: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DirectorySettingsSnapshot {
    pub directory: PathBuf,
    #[serde(default = "default_item_viewer_file_column_order")]
    pub item_viewer_file_column_order: Vec<ItemViewerHeaderColumn>,
    #[serde(default = "default_item_viewer_drive_column_order")]
    pub item_viewer_drive_column_order: Vec<ItemViewerHeaderColumn>,
    #[serde(default = "default_recycle_bin_column_order")]
    pub recycle_bin_column_order: Vec<ItemViewerHeaderColumn>,
    #[serde(default = "default_item_viewer_file_column_size")]
    pub item_viewer_file_column_sizes: Vec<f32>,
    #[serde(default = "default_item_viewer_drive_column_size")]
    pub item_viewer_drive_column_sizes: Vec<f32>,
    #[serde(default = "default_recycle_bin_column_size")]
    pub recycle_bin_column_sizes: Vec<f32>,
    #[serde(default)]
    pub filter_query: String,
    #[serde(default)]
    pub display_mode: ItemViewerDisplayMode,
    #[serde(default = "default_gallery_thumbnail_size")]
    pub gallery_thumbnail_size: GalleryThumbnailSize,
    #[serde(default = "default_sort_column")]
    pub sort_column: crate::gui::utils::SortColumn,
    #[serde(default)]
    pub sort_ascending: bool,
    #[serde(default)]
    pub sort_keys: Vec<SortKey>,
}

fn default_gallery_thumbnail_size() -> GalleryThumbnailSize {
    GalleryThumbnailSize::Medium
}

// Legacy snapshot struct for deserializing old settings with HalfScreen
#[derive(Serialize, Deserialize)]
struct LegacyAppSettingsSnapshot {
    folder_scanning_enabled: bool,
    #[serde(default)]
    windows_context_menu_enabled: bool,
    window_size_mode: LegacyWindowSizeMode,
    pub start_path: Option<PathBuf>,
    theme: Option<String>,
    #[serde(default)]
    pinned_tabs: Vec<PathBuf>,
    #[serde(default)]
    time_format_24h: bool,
    #[serde(default = "default_sort_column")]
    sort_column: crate::gui::utils::SortColumn,
    #[serde(default)]
    sort_ascending: bool,
}

impl From<LegacyAppSettingsSnapshot> for AppSettingsSnapshot {
    fn from(legacy: LegacyAppSettingsSnapshot) -> Self {
        Self {
            folder_scanning_enabled: legacy.folder_scanning_enabled,
            show_hidden_files_folders: default_show_hidden_files_folders(),
            show_item_viewer_icons: true,
            windows_context_menu_enabled: legacy.windows_context_menu_enabled,
            extra_actions_bar: false,
            window_size_mode: legacy.window_size_mode.into(),
            start_path: legacy.start_path,
            theme: legacy.theme,
            pinned_tabs: legacy.pinned_tabs,
            remember_open_tabs: false,
            unremembered_tabs: Vec::new(),
            remembered_active_tab: None,
            time_format_24h: legacy.time_format_24h,
            date_style: default_date_style(),
            sort_column: legacy.sort_column,
            sort_ascending: legacy.sort_ascending,
            language: default_language(),
            item_viewer_file_column_order: default_item_viewer_file_column_order(),
            item_viewer_drive_column_order: default_item_viewer_drive_column_order(),
            recycle_bin_column_order: default_recycle_bin_column_order(),
            item_viewer_file_column_sizes: default_item_viewer_file_column_size(),
            item_viewer_drive_column_sizes: default_item_viewer_drive_column_size(),
            recycle_bin_column_sizes: default_recycle_bin_column_size(),
            directory_settings: Vec::new(),
            hotkey_values: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct ThemeSettingsSnapshot {
    version: u32,
    light: ThemePalette,
    dark: ThemePalette,
}

#[derive(Serialize, Deserialize)]
struct WindowPositionSnapshot {
    x: i32,
    y: i32,
}

#[derive(Serialize, Deserialize)]
struct WindowStateSnapshot {
    was_maximized: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum WindowSizeMode {
    FullScreen,
    Custom { width: f32, height: f32 },
}

// Temporary enum for deserializing old settings with HalfScreen
#[derive(Clone, Debug, Serialize, Deserialize)]
enum LegacyWindowSizeMode {
    FullScreen,
    HalfScreen,
    Custom { width: f32, height: f32 },
}

impl From<LegacyWindowSizeMode> for WindowSizeMode {
    fn from(legacy: LegacyWindowSizeMode) -> Self {
        match legacy {
            LegacyWindowSizeMode::FullScreen => WindowSizeMode::FullScreen,
            LegacyWindowSizeMode::HalfScreen => WindowSizeMode::Custom {
                width: 960.0,
                height: 540.0,
            },
            LegacyWindowSizeMode::Custom { width, height } => {
                WindowSizeMode::Custom { width, height }
            }
        }
    }
}

/* SExplorer opens at a File Explorer-like 1050 x 620 unless the user picked a size.
Settings saved while an older default was in force still hold that value, so it
is read as "no choice made" and follows the current default. */
pub const DEFAULT_WINDOW_SIZE: (f32, f32) = (1050.0, 620.0);
const PREVIOUS_DEFAULT_WINDOW_SIZES: [(f32, f32); 2] = [(1200.0, 800.0), (1134.0, 616.0)];

impl Default for WindowSizeMode {
    fn default() -> Self {
        Self::Custom {
            width: DEFAULT_WINDOW_SIZE.0,
            height: DEFAULT_WINDOW_SIZE.1,
        }
    }
}

impl WindowSizeMode {
    pub fn migrated(self) -> Self {
        match self {
            Self::Custom { width, height }
                if PREVIOUS_DEFAULT_WINDOW_SIZES.contains(&(width, height)) =>
            {
                Self::default()
            }
            other => other,
        }
    }
}

/* Several windows share these files and any of them can end at any moment, so a file is
replaced in one step and never seen half written. */
pub(crate) fn write_atomically(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temporary = path.with_extension(format!("{}-{number}.tmp", std::process::id()));
    std::fs::write(&temporary, data)
        .and_then(|()| {
            /* What only its owner may read stays that way. */
            #[cfg(unix)]
            if let Ok(replaced) = std::fs::metadata(path) {
                std::fs::set_permissions(&temporary, replaced.permissions())?;
            }
            std::fs::rename(&temporary, path)
        })
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&temporary);
        })
}

fn store<T: Serialize>(path: &std::path::Path, value: &T) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let written = postcard::to_allocvec(value)
        .map_err(std::io::Error::other)
        .and_then(|data| write_atomically(path, &data));
    if let Err(err) = written {
        eprintln!("{} could not be saved: {err}", path.display());
    }
}

fn load_or_migrate_bincode_to_postcard<T>(path: &std::path::Path) -> Option<T>
where
    T: serde::de::DeserializeOwned + serde::Serialize,
{
    let data = std::fs::read(path).ok()?;

    /* The current format first: old bincode data could otherwise be made out of it. It has
    to use up the whole file, which old data read this way practically never does. */
    if let Ok((value, [])) = postcard::take_from_bytes::<T>(&data) {
        return Some(value);
    }

    let value = bincode::deserialize::<T>(&data).ok()?;
    if let Ok(bytes) = postcard::to_allocvec(&value) {
        let _ = write_atomically(path, &bytes);
    }
    Some(value)
}

fn default_sort_column() -> crate::gui::utils::SortColumn {
    crate::gui::utils::SortColumn::Name
}

fn default_language() -> String {
    "en-US".to_string()
}

fn default_item_viewer_file_column_order() -> Vec<ItemViewerHeaderColumn> {
    // SExplorer: File Explorer's Details columns.
    vec![
        ItemViewerHeaderColumn::Modified,
        ItemViewerHeaderColumn::Type,
        ItemViewerHeaderColumn::Size,
    ]
}

fn default_item_viewer_drive_column_order() -> Vec<ItemViewerHeaderColumn> {
    vec![
        ItemViewerHeaderColumn::Type,
        ItemViewerHeaderColumn::Size,
        ItemViewerHeaderColumn::Usage,
    ]
}

fn default_recycle_bin_column_order() -> Vec<ItemViewerHeaderColumn> {
    vec![
        ItemViewerHeaderColumn::OriginalDirectory,
        ItemViewerHeaderColumn::Type,
        ItemViewerHeaderColumn::Size,
        ItemViewerHeaderColumn::Deleted,
        ItemViewerHeaderColumn::Created,
    ]
}

pub fn default_item_viewer_file_column_size() -> Vec<f32> {
    // SExplorer: Explorer's widths. Index order: Name, Type, Size, Tags, Modified, Created.
    vec![260.0, 120.0, 80.0, 100.0, 144.0, 144.0]
}

pub fn default_item_viewer_drive_column_size() -> Vec<f32> {
    vec![260.0, 150.0, 150.0]
}

pub fn default_recycle_bin_column_size() -> Vec<f32> {
    vec![180.0, 200.0, 60.0, 120.0, 100.0, 100.0]
}

fn default_date_style() -> DateStyle {
    DateStyle::UsShort
}

/* A Linux home folder is full of hidden settings that nobody wants to see by default. */
fn default_show_hidden_files_folders() -> bool {
    cfg!(windows)
}

fn default_show_item_viewer_icons() -> bool {
    true
}

fn default_tags_version() -> u32 {
    1
}

fn default_next_tag_group_id() -> u64 {
    1
}

/* Where everything SExplorer remembers is kept. Tests get a folder of their own: a window
saves its tabs when it is dropped, over those of whoever runs the tests. */
pub(crate) fn app_data_dir() -> Option<PathBuf> {
    if cfg!(test) {
        let name = format!("sexplorer-tests-{}", std::process::id());
        return Some(std::env::temp_dir().join(name));
    }
    Some(dirs::data_local_dir()?.join("SExplorer"))
}

fn favorites_cache_path(drive: char) -> Option<PathBuf> {
    let base = app_data_dir()?;
    Some(base.join("favorites").join(format!("drive_{}.bin", drive)))
}

fn settings_cache_path() -> Option<PathBuf> {
    let base = app_data_dir()?;
    Some(base.join("settings.bin"))
}

fn window_position_cache_path() -> Option<PathBuf> {
    let base = app_data_dir()?;
    Some(base.join("window_position.bin"))
}

fn window_state_cache_path() -> Option<PathBuf> {
    let base = app_data_dir()?;
    Some(base.join("window_state.bin"))
}

pub fn load_window_position_on_start() -> Option<(i32, i32)> {
    let path = window_position_cache_path()?;
    load_or_migrate_bincode_to_postcard::<WindowPositionSnapshot>(&path)
        .map(|snapshot| (snapshot.x, snapshot.y))
}

pub fn save_window_position(x: i32, y: i32) {
    let Some(path) = window_position_cache_path() else {
        return;
    };
    store(&path, &WindowPositionSnapshot { x, y });
}

pub fn load_window_was_maximized_on_start() -> bool {
    let Some(path) = window_state_cache_path() else {
        return false;
    };
    load_or_migrate_bincode_to_postcard::<WindowStateSnapshot>(&path)
        .map(|snapshot| snapshot.was_maximized)
        .unwrap_or(false)
}

pub fn save_window_was_maximized(was_maximized: bool) {
    let Some(path) = window_state_cache_path() else {
        return;
    };
    store(&path, &WindowStateSnapshot { was_maximized });
}

fn theme_cache_path() -> Option<PathBuf> {
    let base = app_data_dir()?;
    Some(base.join("theme.bin"))
}

/* Group by choices live in their own file: settings.bin is postcard, which is
positional, so a new field in its folder snapshots would make older files unreadable. */
fn folder_groups_cache_path() -> Option<PathBuf> {
    let base = app_data_dir()?;
    Some(base.join("folder_groups.bin"))
}

#[derive(Serialize, Deserialize)]
struct FolderGroupsSnapshot {
    choices: Vec<(String, crate::gui::windows::containers::grouping::GroupBy)>,
}

pub fn load_folder_groups() -> Vec<(String, crate::gui::windows::containers::grouping::GroupBy)> {
    folder_groups_cache_path()
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|data| postcard::from_bytes::<FolderGroupsSnapshot>(&data).ok())
        .map(|snapshot| snapshot.choices)
        .unwrap_or_default()
}

pub fn save_folder_groups(
    choices: Vec<(String, crate::gui::windows::containers::grouping::GroupBy)>,
) -> std::io::Result<()> {
    let path = folder_groups_cache_path()
        .ok_or_else(|| std::io::Error::other("no local app data folder"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let data =
        postcard::to_allocvec(&FolderGroupsSnapshot { choices }).map_err(std::io::Error::other)?;
    write_atomically(&path, &data)
}

/* The pane at the right. The order is the saved form: older versions stored only whether
the preview pane was open, as 0 or 1. */
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SidePane {
    #[default]
    Closed,
    Preview,
    Details,
    /* Closed, with the button still offering the preview pane. */
    ClosedPreview,
}

impl SidePane {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Preview | Self::Details)
    }

    /* Which of the two the command bar's button opens and closes. */
    pub fn button_is_preview(self) -> bool {
        matches!(self, Self::Preview | Self::ClosedPreview)
    }

    pub fn toggled(self, pane: SidePane) -> SidePane {
        match (self == pane, pane) {
            (false, _) => pane,
            (true, Self::Preview) => Self::ClosedPreview,
            (true, _) => Self::Closed,
        }
    }
}

/* Compact view and the side pane apply to every folder; Explorer keeps them
from one start to the next. */
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ViewOptions {
    pub compact: bool,
    pub side_pane: SidePane,
    /* The address bar spells out the path instead of showing breadcrumbs. */
    pub full_path: bool,
}

/* What versions before the full path option saved. */
#[derive(Deserialize)]
struct ViewOptionsV1 {
    compact: bool,
    side_pane: SidePane,
}

pub(crate) fn view_options_from(data: &[u8]) -> Option<ViewOptions> {
    postcard::from_bytes(data).ok().or_else(|| {
        let old: ViewOptionsV1 = postcard::from_bytes(data).ok()?;
        Some(ViewOptions {
            compact: old.compact,
            side_pane: old.side_pane,
            full_path: false,
        })
    })
}

fn view_options_cache_path() -> Option<PathBuf> {
    let base = app_data_dir()?;
    Some(base.join("view_options.bin"))
}

pub fn load_view_options() -> Option<ViewOptions> {
    view_options_from(&std::fs::read(view_options_cache_path()?).ok()?)
}

pub fn save_view_options(options: ViewOptions) -> std::io::Result<()> {
    let path = view_options_cache_path()
        .ok_or_else(|| std::io::Error::other("no local app data folder"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let data = postcard::to_allocvec(&options).map_err(std::io::Error::other)?;
    write_atomically(&path, &data)
}

fn tags_cache_path() -> Option<PathBuf> {
    let base = app_data_dir()?;
    Some(base.join("tags.bin"))
}

pub fn load_favorites(drive: char) -> Vec<String> {
    let path = match favorites_cache_path(drive) {
        Some(path) => path,
        None => return Vec::new(),
    };

    load_or_migrate_bincode_to_postcard::<FavoritesSnapshot>(&path)
        .map(|s| s.favorites)
        .unwrap_or_default()
}

pub fn save_favorites(drive: char, favorites: &[String]) {
    let path = match favorites_cache_path(drive) {
        Some(path) => path,
        None => return,
    };
    let snapshot = FavoritesSnapshot {
        favorites: favorites.to_vec(),
    };
    store(&path, &snapshot);
}

/* The tags as this window last read or wrote them. */
static KNOWN_TAGS: Mutex<Option<TagsSnapshot>> = Mutex::new(None);

pub fn load_tags() -> Option<TagsSnapshot> {
    let path = tags_cache_path()?;
    let tags = load_or_migrate_bincode_to_postcard::<TagsSnapshot>(&path)?;
    if let Ok(mut known) = KNOWN_TAGS.lock() {
        *known = Some(tags.clone());
    }
    Some(tags)
}

/* Returns what was written: the tags of this window together with what other windows changed
since it last read them. */
pub fn save_tags(ours: TagsSnapshot) -> TagsSnapshot {
    let Some(path) = tags_cache_path() else {
        return ours;
    };
    let Ok(mut known) = KNOWN_TAGS.lock() else {
        return ours;
    };
    let on_disk = load_or_migrate_bincode_to_postcard::<TagsSnapshot>(&path);
    let merged = match (known.as_ref(), on_disk) {
        (Some(known), Some(on_disk)) => merged_tags(known, ours, on_disk),
        (None, Some(on_disk)) => merged_tags(&TagsSnapshot::default(), ours, on_disk),
        (_, None) => ours,
    };
    store(&path, &merged);
    *known = Some(merged.clone());
    merged
}

impl Default for TagsSnapshot {
    fn default() -> Self {
        Self {
            version: default_tags_version(),
            next_group_id: default_next_tag_group_id(),
            groups: Vec::new(),
        }
    }
}

/* Does to the tags on disk what this window did to those it knew. */
fn merged_tags(known: &TagsSnapshot, ours: TagsSnapshot, on_disk: TagsSnapshot) -> TagsSnapshot {
    let mut merged = on_disk;
    merged.next_group_id = merged.next_group_id.max(ours.next_group_id);
    merged.groups.retain(|group| {
        let was_known = known.groups.iter().any(|other| other.id == group.id);
        !was_known || ours.groups.iter().any(|other| other.id == group.id)
    });
    for mut group in ours.groups {
        let before = known.groups.iter().find(|other| other.id == group.id);
        let there = merged.groups.iter().position(|other| match before {
            Some(_) => other.id == group.id,
            None => other.name == group.name,
        });
        match (before, there) {
            (Some(before), Some(at)) => {
                let target = &mut merged.groups[at];
                if group.name != before.name {
                    target.name = group.name;
                }
                if group.color != before.color {
                    target.color = group.color;
                }
                /* The order of the items can be ours as well. */
                if target.items == before.items {
                    target.items = group.items;
                    continue;
                }
                target
                    .items
                    .retain(|item| group.items.contains(item) || !before.items.contains(item));
                group.items.retain(|item| !before.items.contains(item));
                add_missing(&mut target.items, group.items);
            }
            (None, Some(at)) => add_missing(&mut merged.groups[at].items, group.items),
            /* Removed in another window, and nothing was added to it here since. */
            (Some(before), None) if *before == group => {}
            (_, None) => {
                if merged.groups.iter().any(|other| other.id == group.id) {
                    group.id = merged.next_group_id;
                    merged.next_group_id += 1;
                }
                merged.groups.push(group);
            }
        }
    }
    merged
}

fn add_missing(items: &mut Vec<PathBuf>, new: Vec<PathBuf>) {
    for item in new {
        if !items.contains(&item) {
            items.push(item);
        }
    }
}

pub fn load_windows_size_mode_on_start() -> WindowSizeMode {
    load_settings_snapshot()
        .map(|snapshot| snapshot.window_size_mode.migrated())
        .unwrap_or_default()
}

fn load_settings_snapshot() -> Option<AppSettingsSnapshot> {
    let path = settings_cache_path()?;
    load_or_migrate_bincode_to_postcard::<AppSettingsSnapshot>(&path).or_else(|| {
        load_or_migrate_bincode_to_postcard::<LegacyAppSettingsSnapshot>(&path).map(Into::into)
    })
}

/* The folder views on disk, or None when the file is missing or unreadable (for
instance while another window is writing it). */
pub fn load_directory_settings() -> Option<Vec<DirectorySettingsSnapshot>> {
    load_settings_snapshot().map(|snapshot| snapshot.directory_settings)
}

pub fn load_app_settings() -> (
    bool,
    bool,
    bool,
    bool,
    bool,
    WindowSizeMode,
    PathBuf,
    Option<String>,
    Vec<PathBuf>,
    bool,
    Vec<PathBuf>,
    Option<PathBuf>,
    bool,
    crate::gui::utils::SortColumn,
    bool,
    String,
    DateStyle,
    Vec<ItemViewerHeaderColumn>,
    Vec<ItemViewerHeaderColumn>,
    Vec<ItemViewerHeaderColumn>,
    Vec<f32>,
    Vec<f32>,
    Vec<f32>,
    Vec<DirectorySettingsSnapshot>,
    Vec<String>,
) {
    let snapshot = load_settings_snapshot().unwrap_or_default();
    if let Ok(mut known) = KNOWN_SETTINGS.lock() {
        known.get_or_insert_with(|| snapshot.clone());
    }

    (
        snapshot.folder_scanning_enabled,
        snapshot.show_hidden_files_folders,
        snapshot.show_item_viewer_icons,
        snapshot.windows_context_menu_enabled,
        snapshot.extra_actions_bar,
        snapshot.window_size_mode.migrated(),
        snapshot
            .start_path
            .unwrap_or_else(|| PathBuf::from(MY_PC_PATH)),
        snapshot.theme,
        snapshot.pinned_tabs,
        snapshot.remember_open_tabs,
        snapshot.unremembered_tabs,
        snapshot.remembered_active_tab,
        snapshot.time_format_24h,
        snapshot.sort_column,
        snapshot.sort_ascending,
        snapshot.language,
        snapshot.date_style,
        snapshot.item_viewer_file_column_order,
        snapshot.item_viewer_drive_column_order,
        snapshot.recycle_bin_column_order,
        snapshot.item_viewer_file_column_sizes,
        snapshot.item_viewer_drive_column_sizes,
        snapshot.recycle_bin_column_sizes,
        snapshot.directory_settings,
        snapshot.hotkey_values,
    )
}

impl Default for AppSettingsSnapshot {
    fn default() -> Self {
        Self {
            folder_scanning_enabled: true,
            show_hidden_files_folders: default_show_hidden_files_folders(),
            show_item_viewer_icons: default_show_item_viewer_icons(),
            windows_context_menu_enabled: false,
            extra_actions_bar: false,
            window_size_mode: WindowSizeMode::default(),
            start_path: Some(PathBuf::from(MY_PC_PATH)),
            theme: None,
            pinned_tabs: Vec::new(),
            remember_open_tabs: false,
            unremembered_tabs: Vec::new(),
            remembered_active_tab: None,
            time_format_24h: false,
            date_style: DateStyle::default(),
            sort_column: default_sort_column(),
            sort_ascending: true,
            language: default_language(),
            item_viewer_file_column_order: default_item_viewer_file_column_order(),
            item_viewer_drive_column_order: default_item_viewer_drive_column_order(),
            recycle_bin_column_order: default_recycle_bin_column_order(),
            item_viewer_file_column_sizes: default_item_viewer_file_column_size(),
            item_viewer_drive_column_sizes: default_item_viewer_drive_column_size(),
            recycle_bin_column_sizes: default_recycle_bin_column_size(),
            directory_settings: Vec::new(),
            hotkey_values: crate::gui::windows::settings::default_hotkey_values(),
        }
    }
}

/* The settings as this window last read or wrote them. */
static KNOWN_SETTINGS: Mutex<Option<AppSettingsSnapshot>> = Mutex::new(None);

/* Several windows share the file. What this window did not change since it last read or wrote
it is taken from the disk, so that no window undoes what was set in another one. */
fn merged_settings(
    known: &AppSettingsSnapshot,
    ours: AppSettingsSnapshot,
    mut on_disk: AppSettingsSnapshot,
) -> AppSettingsSnapshot {
    macro_rules! take_changed {
        ($($field:ident),* $(,)?) => {
            $(if ours.$field != known.$field {
                on_disk.$field = ours.$field;
            })*
        };
    }
    /* The tabs to come back to are those of the window that was used last. */
    if ours.remember_open_tabs {
        on_disk.pinned_tabs = ours.pinned_tabs;
        on_disk.remembered_active_tab = ours.remembered_active_tab;
    } else {
        take_changed!(pinned_tabs, remembered_active_tab);
    }
    take_changed!(
        folder_scanning_enabled,
        show_hidden_files_folders,
        show_item_viewer_icons,
        windows_context_menu_enabled,
        extra_actions_bar,
        window_size_mode,
        start_path,
        theme,
        remember_open_tabs,
        unremembered_tabs,
        time_format_24h,
        date_style,
        sort_column,
        sort_ascending,
        language,
        item_viewer_file_column_order,
        item_viewer_drive_column_order,
        recycle_bin_column_order,
        item_viewer_file_column_sizes,
        item_viewer_drive_column_sizes,
        recycle_bin_column_sizes,
        hotkey_values,
    );
    /* The caller has done the same for the views, folder by folder. */
    on_disk.directory_settings = ours.directory_settings;
    on_disk
}

fn store_settings(snapshot: &AppSettingsSnapshot) {
    if let Some(path) = settings_cache_path() {
        store(&path, snapshot);
    }
}

pub fn save_app_settings(
    folder_scanning_enabled: bool,
    show_hidden_files_folders: bool,
    show_item_viewer_icons: bool,
    windows_context_menu_enabled: bool,
    extra_actions_bar: bool,
    window_size_mode: &WindowSizeMode,
    start_path: &Option<PathBuf>,
    theme: Option<&str>,
    pinned_tabs: &[PathBuf],
    remember_open_tabs: bool,
    unremembered_tabs: &[PathBuf],
    remembered_active_tab: Option<&PathBuf>,
    time_format_24h: bool,
    sort_column: crate::gui::utils::SortColumn,
    sort_ascending: bool,
    language: &str,
    date_style: DateStyle,
    item_viewer_file_column_order: &[ItemViewerHeaderColumn],
    item_viewer_drive_column_order: &[ItemViewerHeaderColumn],
    recycle_bin_column_order: &[ItemViewerHeaderColumn],
    item_viewer_file_column_sizes: &[f32],
    item_viewer_drive_column_sizes: &[f32],
    recycle_bin_column_sizes: &[f32],
    directory_settings: &[DirectorySettingsSnapshot],
    hotkey_values: &[String],
) {
    let snapshot = AppSettingsSnapshot {
        folder_scanning_enabled,
        show_hidden_files_folders,
        show_item_viewer_icons,
        windows_context_menu_enabled,
        extra_actions_bar,
        window_size_mode: window_size_mode.clone(),
        start_path: start_path.clone(),
        theme: theme.map(|s| s.to_string()),
        pinned_tabs: pinned_tabs.to_vec(),
        remember_open_tabs,
        unremembered_tabs: unremembered_tabs.to_vec(),
        remembered_active_tab: remembered_active_tab.cloned(),
        time_format_24h,
        date_style,
        sort_column,
        sort_ascending,
        language: language.to_string(),
        item_viewer_file_column_order: item_viewer_file_column_order.to_vec(),
        item_viewer_drive_column_order: item_viewer_drive_column_order.to_vec(),
        recycle_bin_column_order: recycle_bin_column_order.to_vec(),
        item_viewer_file_column_sizes: item_viewer_file_column_sizes.to_vec(),
        item_viewer_drive_column_sizes: item_viewer_drive_column_sizes.to_vec(),
        recycle_bin_column_sizes: recycle_bin_column_sizes.to_vec(),
        directory_settings: directory_settings.to_vec(),
        hotkey_values: hotkey_values.to_vec(),
    };
    let Ok(mut known) = KNOWN_SETTINGS.lock() else {
        return;
    };
    let merged = match (known.as_ref(), load_settings_snapshot()) {
        (Some(known), Some(on_disk)) => merged_settings(known, snapshot.clone(), on_disk),
        _ => snapshot.clone(),
    };
    *known = Some(snapshot);
    store_settings(&merged);
}

/* The size a window had when it was last closed, among the other settings on disk. */
pub fn save_window_size(width: f32, height: f32) {
    store_settings(&AppSettingsSnapshot {
        window_size_mode: WindowSizeMode::Custom { width, height },
        ..load_settings_snapshot().unwrap_or_default()
    });
}

pub fn load_theme_settings() -> Option<(ThemePalette, ThemePalette)> {
    let path = theme_cache_path()?;
    /* A file that is not there, or cannot be read just now, is no reason to replace it. */
    std::fs::read(&path).ok()?;

    match load_or_migrate_bincode_to_postcard::<ThemeSettingsSnapshot>(&path) {
        Some(snapshot) if snapshot.version == THEME_VERSION => {
            Some((snapshot.light, snapshot.dark))
        }
        Some(mut snapshot) if snapshot.version == THEME_VERSION_WITHOUT_OUTLINE => {
            snapshot.light.active_tab_outline = false;
            snapshot.dark.active_tab_outline = false;
            Some((snapshot.light, snapshot.dark))
        }
        _ => {
            eprintln!("Theme version mismatch or corruption. Resetting.");
            reset_theme_to_defaults();
            None
        }
    }
}

pub fn save_theme_settings(light: &ThemePalette, dark: &ThemePalette) {
    let path = match theme_cache_path() {
        Some(path) => path,
        None => return,
    };
    let snapshot = ThemeSettingsSnapshot {
        version: THEME_VERSION,
        light: light.clone(),
        dark: dark.clone(),
    };
    store(&path, &snapshot);
}

// Resets theme settings to defaults by deleting the corrupted theme file
fn reset_theme_to_defaults() {
    if let Some(path) = theme_cache_path() {
        // Remove the corrupted theme file
        if let Err(e) = std::fs::remove_file(&path) {
            eprintln!("Failed to remove corrupted theme file: {}", e);
        } else {
            eprintln!("Corrupted theme file removed. Will use defaults on next startup.");
        }

        // Save fresh default themes
        let light_default = get_default_palette(crate::gui::theme::ThemeMode::Light);
        let dark_default = get_default_palette(crate::gui::theme::ThemeMode::Dark);
        save_theme_settings(&light_default, &dark_default);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/indexer.rs"]
mod tests;
