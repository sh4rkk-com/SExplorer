/* Explorer-style Undo (Ctrl+Z). File Explorer's own undo stack is private to
explorer.exe, so SExplorer records the operations it performed itself and
reverses them through IFileOperation, keeping the shell's progress and conflict
dialogs. Each record holds only what is proven to have happened (new entries,
sources that left their folder), so an undo never touches a file that was
already there before the operation. */

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::Sender;

use crate::core::batch_rename::{Step, backwards};
use crate::core::utils::files::FileOpProgress;

#[cfg(windows)]
#[path = "windows/undo.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/undo.rs"]
mod native;
#[allow(unused_imports)]
pub use native::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoOp {
    /* Copies or new items: undone by sending them to the Recycle Bin. */
    Created(Vec<PathBuf>),
    /* (original, current) pairs: undone by moving each item back. */
    Moved(Vec<(PathBuf, PathBuf)>),
    Renamed { original: PathBuf, current: PathBuf },
    /* Original paths of recycled items: undone by restoring them. */
    Recycled(Vec<PathBuf>),
    /* The steps of renaming several items: undone by taking them backwards. */
    RenamedAll(Vec<Step>),
}

pub const MAX_UNDO: usize = 50;

fn is_empty(op: &UndoOp) -> bool {
    match op {
        UndoOp::Created(p) | UndoOp::Recycled(p) => p.is_empty(),
        UndoOp::Moved(p) | UndoOp::RenamedAll(p) => p.is_empty(),
        UndoOp::Renamed { original, current } => original == current,
    }
}

fn push(stack: &mut Vec<UndoOp>, op: UndoOp) {
    if is_empty(&op) {
        return;
    }
    stack.push(op);
    if stack.len() > MAX_UNDO {
        stack.remove(0);
    }
}

/* Explorer's Undo (Ctrl+Z) and Redo (Ctrl+Y). Reversing an entry yields the entry
that reverses it back, so redo runs through the same engine as undo. A new
operation drops the redo entries, as Explorer does. */
#[derive(Default)]
pub struct UndoHistory {
    undo: Vec<UndoOp>,
    redo: Vec<UndoOp>,
}

impl UndoHistory {
    pub fn record(&mut self, op: UndoOp) {
        if is_empty(&op) {
            return;
        }
        self.redo.clear();
        push(&mut self.undo, op);
    }

    pub fn take_undo(&mut self) -> Option<UndoOp> {
        self.undo.pop()
    }

    pub fn take_redo(&mut self) -> Option<UndoOp> {
        self.redo.pop()
    }

    /* `reversal` is what an undo (or redo) of `op` proved it did; it lands on the
    opposite stack so the step can be taken again the other way. */
    pub fn finish(&mut self, reversal: UndoOp, was_redo: bool) {
        if was_redo {
            push(&mut self.undo, reversal);
        } else {
            push(&mut self.redo, reversal);
        }
    }
}

/* The entry that takes back the reversal of `op`, holding only the items the
reversal is proven to have changed: recycled copies come back by restoring them,
restored items go back by recycling them, and moves and renames swap ends. */
pub fn reversal_of(op: &UndoOp, exists: impl Fn(&Path) -> bool) -> UndoOp {
    match op {
        UndoOp::Created(paths) => UndoOp::Recycled(recycled_paths(paths, &exists)),
        UndoOp::Recycled(paths) => {
            UndoOp::Created(paths.iter().filter(|p| exists(p)).cloned().collect())
        }
        UndoOp::Moved(pairs) => UndoOp::Moved(
            pairs
                .iter()
                .filter(|(original, current)| exists(original) && !exists(current))
                .map(|(original, current)| (current.clone(), original.clone()))
                .collect(),
        ),
        /* All steps or none were taken back, so the first one tells. */
        UndoOp::RenamedAll(steps) => UndoOp::RenamedAll(match steps.first() {
            Some((from, to)) if exists(from) && !exists(to) => backwards(steps),
            _ => Vec::new(),
        }),
        UndoOp::Renamed { original, current } => {
            if exists(original) && !exists(current) {
                UndoOp::Renamed {
                    original: current.clone(),
                    current: original.clone(),
                }
            } else {
                UndoOp::Renamed {
                    original: original.clone(),
                    current: original.clone(),
                }
            }
        }
    }
}

pub fn created_entries(after: &HashSet<PathBuf>, before: &HashSet<PathBuf>) -> Vec<PathBuf> {
    let mut created: Vec<PathBuf> = after.difference(before).cloned().collect();
    created.sort();
    created
}

pub fn moved_pairs(
    sources: &[PathBuf],
    target_dir: &Path,
    exists: impl Fn(&Path) -> bool,
) -> Vec<(PathBuf, PathBuf)> {
    sources
        .iter()
        .filter_map(|source| {
            let current = target_dir.join(source.file_name()?);
            (current != *source && !exists(source) && exists(&current))
                .then(|| (source.clone(), current))
        })
        .collect()
}

pub fn recycled_paths(paths: &[PathBuf], exists: &impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    paths.iter().filter(|p| !exists(p)).cloned().collect()
}

#[cfg(test)]
#[path = "../../tests/unit/undo.rs"]
mod tests;
