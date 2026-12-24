pub mod containers; // small reusable components

pub mod about;
pub mod batch_rename;
pub mod customizetheme;
#[cfg_attr(target_os = "linux", path = "linux/dragdrop.rs")]
#[cfg_attr(target_os = "macos", path = "macos/dragdrop.rs")]
pub mod dragdrop;
pub mod enums;
pub mod go_to;
pub mod mainwindow;
pub mod mainwindow_imp;
#[cfg_attr(windows, path = "windows/native_ops.rs")]
#[cfg_attr(not(windows), path = "linux/native_ops.rs")]
pub mod native_ops;
pub mod navigation;
pub mod settings;
#[cfg_attr(not(windows), path = "linux/shell_context_menu.rs")]
pub mod shell_context_menu;
pub mod structs;
pub mod tab_moves;
pub mod updates;
#[cfg_attr(target_os = "linux", path = "linux/windowsoverrides.rs")]
#[cfg_attr(target_os = "macos", path = "macos/windowsoverrides.rs")]
pub mod windowsoverrides;

#[cfg(not(windows))]
#[path = "linux/everything.rs"]
pub mod everything;
#[cfg(not(windows))]
#[path = "linux/file_dialogs.rs"]
pub mod file_dialogs;
#[cfg(not(windows))]
#[path = "linux/properties.rs"]
pub mod properties;
