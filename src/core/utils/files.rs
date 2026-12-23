use crate::core::utils::paths::{path_within, same_path, same_volume};
use crossbeam_channel::Sender;
use std::collections::HashMap;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs::read_dir;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

#[cfg(windows)]
#[path = "windows/files.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/files.rs"]
mod native;
#[allow(unused_imports)]
pub use native::*;

/* File Explorer's name for a copy pasted into the folder that already holds the
original: "name - Copy.ext", then "name - Copy (2).ext" and so on. Folders and
extensionless files keep their whole name before the suffix. */
pub fn copy_name_in(dir: &Path, source: &Path) -> PathBuf {
    copy_name_with(source, source.is_dir(), |candidate| {
        std::fs::symlink_metadata(dir.join(candidate)).is_ok()
    })
    .map(|name| dir.join(name))
    .unwrap_or_else(|| dir.join(source.file_name().unwrap_or_default()))
}

pub(crate) fn copy_name_with(
    source: &Path,
    is_dir: bool,
    taken: impl Fn(&OsStr) -> bool,
) -> Option<OsString> {
    let file_name = source.file_name()?;
    (1..10_000)
        .map(|n| {
            if n == 1 {
                suffixed(file_name, is_dir, " - Copy", LONGEST_NAME)
            } else {
                suffixed(file_name, is_dir, &format!(" - Copy ({n})"), LONGEST_NAME)
            }
        })
        .find(|candidate| !taken(candidate))
}

/* The most a file system takes where names are counted in bytes. */
pub(crate) const LONGEST_NAME: usize = if cfg!(windows) { usize::MAX } else { 255 };

/* Puts `suffix` before the extension. A name that would grow too long loses its last
letters instead. */
pub(crate) fn suffixed(name: &OsStr, is_dir: bool, suffix: &str, longest: usize) -> OsString {
    const LONGEST_EXTENSION: usize = 100;
    let path = Path::new(name);
    let extension = path
        .extension()
        .filter(|extension| !is_dir && extension.len() < LONGEST_EXTENSION);
    let stem = match extension {
        Some(_) => path.file_stem().unwrap_or(name),
        None => name,
    };
    let rest = suffix.len() + extension.map_or(0, |extension| extension.len() + 1);
    let mut out = if stem.len() + rest <= longest {
        stem.to_os_string()
    } else {
        let mut text = stem.to_string_lossy().into_owned();
        text.truncate(text.floor_char_boundary(longest.saturating_sub(rest)));
        text.into()
    };
    out.push(suffix);
    if let Some(extension) = extension {
        out.push(".");
        out.push(extension);
    }
    out
}

/* Sources that are not already directly inside `dir`. Dropping or moving an item
onto its own folder does nothing in File Explorer, so callers skip these. */
pub fn sources_outside(sources: &[PathBuf], dir: &Path) -> Vec<PathBuf> {
    sources
        .iter()
        .filter(|source| {
            !source.parent().is_some_and(|parent| same_path(parent, dir)) && !same_path(source, dir)
        })
        .cloned()
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropEffect {
    Move,
    Copy,
}

/* File Explorer's choice for a drop: Ctrl copies, Shift moves, and otherwise items
move within one drive and copy to another drive. `None` means the drop does nothing:
a folder dropped onto itself or into its own subfolder, or a move into the folder the
items already live in. */
pub fn drop_effect(
    sources: &[PathBuf],
    target_dir: &Path,
    ctrl: bool,
    shift: bool,
) -> Option<DropEffect> {
    if sources.is_empty()
        || sources
            .iter()
            .any(|source| same_path(source, target_dir) || path_within(target_dir, source))
    {
        return None;
    }
    let effect = if ctrl && !shift {
        DropEffect::Copy
    } else if shift {
        DropEffect::Move
    } else {
        if sources.iter().all(|source| same_volume(source, target_dir)) {
            DropEffect::Move
        } else {
            DropEffect::Copy
        }
    };
    if effect == DropEffect::Move && sources_outside(sources, target_dir).is_empty() {
        return None;
    }
    Some(effect)
}

/* "1600 x 1066" as Windows reads it, once known: asking can mean opening the picture, so a
thread does it and wakes the window. Only the last picture is remembered. */
pub fn picture_dimensions(
    ctx: &eframe::egui::Context,
    path: &Path,
    modified: Option<i64>,
) -> Option<String> {
    use std::sync::Mutex;
    type Picture = (PathBuf, Option<i64>);
    static LAST: Mutex<Option<(Picture, Option<String>)>> = Mutex::new(None);

    let picture = (path.to_path_buf(), modified);
    let mut last = LAST.lock().ok()?;
    if let Some((known, dimensions)) = last.as_ref()
        && *known == picture
    {
        return dimensions.clone();
    }
    *last = Some((picture.clone(), None));
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let dimensions = read_picture_dimensions(&picture.0);
        if let Ok(mut last) = LAST.lock()
            && let Some((known, slot)) = last.as_mut()
            && *known == picture
        {
            *slot = dimensions;
            ctx.request_repaint();
        }
    });
    None
}

// Progress messages streamed from a background shell file-operation worker to
// the UI thread.
#[derive(Clone, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum FileOpProgress {
    // The shell operation began (fires after any confirmation prompt is accepted).
    Started,
    // Overall work counters reported by the shell.
    Progress {
        total: u32,
        done: u32,
    },
    // Absolute path of the item currently being processed.
    Item {
        name: String,
    },
    /* What was really done, for Undo; sent before the end where the platform knows it. */
    Did(crate::core::undo::UndoOp),
    // The operation finished. `cancelled` reflects a user-initiated abort.
    Finished {
        cancelled: bool,
        error: Option<String>,
    },
}

// Which shell operation `file_op_async` should perform on the given sources.
pub enum FileOpKind {
    // Delete to the recycle bin (`allow_undo`) or permanently.
    Delete { allow_undo: bool },
    // Move every source into `dest`.
    Move { dest: PathBuf },
    // Copy every source into `dest`.
    Copy { dest: PathBuf },
}

pub fn directory_child_paths(dir: &Path) -> HashSet<PathBuf> {
    read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn selection_paths_after_paste(
    target_dir: &Path,
    before_entries: &HashSet<PathBuf>,
    sources: &[PathBuf],
) -> Vec<PathBuf> {
    let mut pasted_paths: Vec<PathBuf> = directory_child_paths(target_dir)
        .difference(before_entries)
        .cloned()
        .collect();

    if pasted_paths.is_empty() {
        for source in sources {
            if let Some(name) = source.file_name() {
                let candidate = target_dir.join(name);
                if candidate.exists() {
                    pasted_paths.push(candidate);
                }
            }
        }
    }

    pasted_paths
}

#[cfg(test)]
#[path = "../../../tests/unit/files.rs"]
mod tests;
