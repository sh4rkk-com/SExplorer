#[cfg_attr(not(windows), path = "linux/clipboard.rs")]
pub mod clipboard;
pub mod colors;
#[cfg_attr(not(windows), path = "linux/dialogs.rs")]
pub mod dialogs;
pub mod files;
pub mod fonts;
pub mod paths;
pub mod sorting;
pub mod tabs;
pub mod text;
pub mod thumbnails;
pub mod widgets;

pub use clipboard::*;
pub use colors::*;
pub use dialogs::*;
pub use files::*;
pub use sorting::*;
pub use text::*;
pub use widgets::*;
