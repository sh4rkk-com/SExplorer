// gui/mod.rs
pub mod dragdrop;
pub mod explorer_style;
pub mod icon_system;
pub mod theme;
pub mod utils;
pub mod windows; // for your windows folder

// optionally re-export MainWindow
pub use windows::mainwindow::MainWindow;
