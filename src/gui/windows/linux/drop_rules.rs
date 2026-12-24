/* Where a drop goes and whether it copies or moves: the same on Linux and macOS. */

use crate::core::utils::files::{DropEffect, drop_effect};
use crate::gui::dragdrop::DropTargets;
use eframe::egui;
use std::path::PathBuf;

/* What a drop does at this place, if anything. A program that only lends its files keeps
them: they are copied where Explorer's rule would move. */
pub(crate) fn effect_at(
    targets: &DropTargets,
    at: egui::Pos2,
    files: &[PathBuf],
    may_move: bool,
    (ctrl, shift): (bool, bool),
) -> Option<(PathBuf, DropEffect)> {
    let dir = targets.at(at)?;
    if crate::core::launch::is_virtual_path(&dir) || !dir.is_dir() {
        return None;
    }
    let effect = drop_effect(files, &dir, ctrl, shift)?;
    Some((dir, if may_move { effect } else { DropEffect::Copy }))
}

#[cfg(test)]
#[path = "../../../../tests/unit/linux_dragdrop.rs"]
mod tests;
