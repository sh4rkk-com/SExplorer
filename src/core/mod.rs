#[cfg_attr(not(windows), path = "linux/app_commands.rs")]
pub mod app_commands;
#[cfg(target_os = "macos")]
#[path = "macos/apple.rs"]
pub mod apple;
pub mod batch_rename;
#[cfg_attr(target_os = "linux", path = "linux/default_app.rs")]
#[cfg_attr(target_os = "macos", path = "macos/default_app.rs")]
pub mod default_app;
#[cfg_attr(not(windows), path = "linux/drives.rs")]
pub mod drives;
pub mod fs;
pub mod fuzzy;
pub mod i18n;
#[cfg_attr(not(windows), path = "linux/icons.rs")]
pub mod icons;
pub mod indexer;
pub mod item_info;
pub mod launch;
#[cfg(windows)]
pub mod nvidia_profile;
#[cfg_attr(not(windows), path = "linux/portable.rs")]
pub mod portable;
#[cfg_attr(not(windows), path = "linux/quick_access.rs")]
pub mod quick_access;
pub mod search;
#[cfg_attr(not(windows), path = "linux/share.rs")]
pub mod share;
pub mod shell_settings;
pub mod undo;
pub mod utils;
#[cfg(windows)]
pub mod win_e;
pub mod window_family;
pub mod window_handle;

#[cfg(not(windows))]
#[path = "linux/desktop_entries.rs"]
pub mod desktop_entries;
#[cfg(not(windows))]
#[path = "linux/everything/mod.rs"]
pub mod everything;
#[cfg(not(windows))]
#[path = "linux/file_dialogs.rs"]
pub mod file_dialogs;
#[cfg(not(windows))]
#[path = "linux/icon_art.rs"]
pub mod icon_art;
#[cfg(not(windows))]
#[path = "linux/kept.rs"]
pub mod kept;
#[cfg(not(windows))]
#[path = "linux/network.rs"]
pub mod network;
#[cfg(not(windows))]
#[path = "linux/trash.rs"]
pub mod trash;
