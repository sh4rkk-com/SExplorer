#[path = "../common/mod.rs"]
mod common;

use super::effect_at;
use crate::core::utils::files::DropEffect;
use crate::gui::dragdrop::{DropTargetRegion, DropTargets};
use common::Scratch;
use eframe::egui::{Rect, pos2};

#[test]
fn files_that_are_only_lent_are_copied() {
    let dir = Scratch::new("drop-lent");
    let file = vec![dir.file("from/a", "")];
    dir.file("to/b", "");
    let region = |name: &str, right: f32| DropTargetRegion {
        target: Some(dir.0.join(name)),
        rect: Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(right, 10.0))),
    };
    let targets = DropTargets {
        item_target: region("to", 10.0),
        item_background_targets: vec![region("from", 20.0)],
        ..DropTargets::default()
    };
    let at = |x, may_move, keys| effect_at(&targets, pos2(x, 5.0), &file, may_move, keys);
    let to = dir.0.join("to");
    let none = (false, false);
    assert_eq!(at(5.0, true, none), Some((to.clone(), DropEffect::Move)));
    assert_eq!(at(5.0, false, none), Some((to.clone(), DropEffect::Copy)));
    assert_eq!(at(5.0, true, (true, false)), Some((to, DropEffect::Copy)));
    /* Into the folder where the file is already, and beside every target. */
    assert_eq!(at(15.0, true, none), None);
    assert_eq!(at(25.0, true, none), None);
}
