/* Phones and cameras: Linux mounts them as ordinary folders, so the special paths that
Windows needs never occur here. */

use crate::core::fs::FileItem;
use crossbeam_channel::Sender;
use std::path::PathBuf;

pub fn is_portable_path(_path: &PathBuf) -> bool {
    false
}

pub fn build_breadcrumb_segments(_path: &PathBuf) -> Option<Vec<(String, PathBuf)>> {
    None
}

pub fn scan_portable_async(_path: PathBuf, _tx: Sender<FileItem>) {}
