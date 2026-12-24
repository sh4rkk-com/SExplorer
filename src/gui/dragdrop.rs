use eframe::egui;
use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct DropTargetRegion {
    pub target: Option<PathBuf>,
    pub rect: Option<egui::Rect>,
}

#[derive(Clone, Debug, Default)]
pub struct DropTargets {
    pub item_target: DropTargetRegion,
    pub item_background_targets: Vec<DropTargetRegion>,
    pub tab_target: DropTargetRegion,
    pub breadcrumb_target: DropTargetRegion,
    pub nav_targets: Vec<DropTargetRegion>,
}

impl DropTargets {
    /* The folder a drop at this place goes into. */
    pub fn at(&self, pos: egui::Pos2) -> Option<PathBuf> {
        [&self.breadcrumb_target, &self.tab_target, &self.item_target]
            .into_iter()
            .chain(&self.nav_targets)
            .chain(&self.item_background_targets)
            .find(|region| region.is_at(pos))
            .and_then(|region| region.target.clone())
    }

    /* The same for everything but the lists of files. */
    #[cfg_attr(windows, allow(dead_code))]
    pub fn beside_list(&self, pos: egui::Pos2) -> Option<PathBuf> {
        [&self.breadcrumb_target, &self.tab_target]
            .into_iter()
            .chain(&self.nav_targets)
            .find(|region| region.is_at(pos))
            .and_then(|region| region.target.clone())
    }
}

impl DropTargetRegion {
    fn is_at(&self, pos: egui::Pos2) -> bool {
        self.target.is_some() && self.rect.is_some_and(|rect| rect.contains(pos))
    }
}

#[derive(Clone, Debug)]
pub enum NativeDropCommand {
    TransferFiles {
        sources: Vec<PathBuf>,
        target_dir: PathBuf,
        effect: crate::core::utils::files::DropEffect,
    },
}

pub trait DragDropBackend {
    fn begin_file_drag(&self, paths: &[PathBuf]) -> bool;
    fn is_drag_active(&self) -> bool;
    fn is_inbound_drag_active(&self) -> bool;
    fn hovered_drop_target(&self) -> Option<PathBuf>;
    /* Files that were dragged out of this window and are over it again. The shell draws
    their image on Windows; elsewhere the window does. */
    fn returned_files(&self) -> Option<Vec<PathBuf>> {
        None
    }
    fn set_scale_factor(&self, scale_factor: f32);
    fn update_drop_targets(&self, targets: DropTargets);
    fn poll_command(&self) -> Option<NativeDropCommand>;
}
