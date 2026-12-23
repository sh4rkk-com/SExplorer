/* Selecting by dragging a box, in every view. Positions are kept relative to the list's
content, so scrolling while dragging keeps the box's start where it was. */

use crate::gui::explorer_style as xs;
use crate::gui::windows::containers::structs::ExplorerState;
use eframe::egui::{self, Pos2, Rect};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxMode {
    Replace,
    /* Shift: keep what was selected. */
    Add,
    /* Ctrl: flip what the box covers. */
    Toggle,
}

pub struct BoxSelect {
    start: Pos2,
    mode: BoxMode,
    before: HashSet<PathBuf>,
    /* Where the list should be scrolled to on the next frame. */
    pub scroll_to: Option<f32>,
}

/* Where the list is on screen. `origin` is the content's top left corner, which moves as
the list scrolls; `view` is the part that shows. */
pub struct ListArea {
    pub origin: Pos2,
    pub view: Rect,
    pub horizontal: bool,
}

pub fn combine(
    mode: BoxMode,
    before: &HashSet<PathBuf>,
    covered: HashSet<PathBuf>,
) -> HashSet<PathBuf> {
    match mode {
        BoxMode::Replace => covered,
        BoxMode::Add => before.union(&covered).cloned().collect(),
        BoxMode::Toggle => before.symmetric_difference(&covered).cloned().collect(),
    }
}

/* How far to scroll this frame: faster the further the pointer is past the edge. */
pub fn edge_scroll(pointer: f32, start: f32, end: f32, seconds: f32) -> f32 {
    const PER_POINT: f32 = 12.0;
    const FASTEST: f32 = 2400.0;
    let past = if pointer < start {
        pointer - start
    } else if pointer > end {
        pointer - end
    } else {
        0.0
    };
    (past * PER_POINT).clamp(-FASTEST, FASTEST) * seconds
}

/* The rows a box covers, from each row's height. `None` marks a row that cannot be
selected, such as a group's header. */
pub fn rows_in_box(
    rows: impl Iterator<Item = (Option<usize>, f32)>,
    spacing: f32,
    top: f32,
    bottom: f32,
) -> Vec<usize> {
    let mut y = 0.0;
    let mut covered = Vec::new();
    for (item, height) in rows {
        if y > bottom {
            break;
        }
        if let Some(item) = item
            && y + height >= top
        {
            covered.push(item);
        }
        y += height + spacing;
    }
    covered
}

/* Unlike `Rect::clamp` this takes a view squeezed to nothing, whose edges have crossed. */
pub fn nearest_inside(view: Rect, pointer: Pos2) -> Pos2 {
    pointer.min(view.max).max(view.min)
}

/* Runs one frame of a box selection. `begin` is where the mouse went down when a new one
starts; `covered` gives the items, in view order, that a box over the content touches. */
pub fn update(
    ui: &egui::Ui,
    state: &mut ExplorerState,
    begin: Option<Pos2>,
    area: &ListArea,
    covered: impl Fn(Rect) -> Vec<(usize, PathBuf)>,
) {
    let to_content = |p: Pos2| (p - area.origin).to_pos2();
    if let Some(press) = begin {
        let modifiers = ui.input(|i| i.modifiers);
        let mode = if modifiers.ctrl {
            BoxMode::Toggle
        } else if modifiers.shift {
            BoxMode::Add
        } else {
            BoxMode::Replace
        };
        state.box_select = Some(BoxSelect {
            start: to_content(press),
            mode,
            before: state.selected_paths.clone(),
            scroll_to: None,
        });
    }
    let Some(mut active) = state.box_select.take() else {
        return;
    };
    let (down, pointer, seconds) = ui.input(|i| {
        (
            i.pointer.primary_down(),
            i.pointer.latest_pos(),
            i.stable_dt.min(0.1),
        )
    });
    let Some(pointer) = pointer.filter(|_| down) else {
        return;
    };

    let end = to_content(nearest_inside(area.view, pointer));
    let selection = Rect::from_two_pos(active.start, end);
    let items = covered(selection);
    /* Shift+click and the arrow keys carry on from the item nearest the pointer. */
    let backwards = if area.horizontal {
        end.x < active.start.x
    } else {
        end.y < active.start.y
    };
    let first = items.first().map(|(position, _)| *position);
    let last = items.last().map(|(position, _)| *position);
    (state.selection_anchor, state.selection_focus) = if backwards {
        (last, first)
    } else {
        (first, last)
    };
    let selected = combine(
        active.mode,
        &active.before,
        items.into_iter().map(|(_, path)| path).collect(),
    );
    if selected != state.selected_paths {
        state.selected_paths = selected;
        ui.ctx().request_repaint();
    }

    let on_screen = selection.translate(area.origin.to_vec2());
    let painter = ui.painter().with_clip_rect(area.view);
    let (fill, line) = xs::BOX_SELECT_COLORS;
    painter.rect(
        on_screen,
        0.0,
        fill,
        egui::Stroke::new(1.0, line),
        egui::StrokeKind::Inside,
    );

    let (at, from, to, scrolled) = if area.horizontal {
        let view = area.view.x_range();
        (pointer.x, view.min, view.max, view.min - area.origin.x)
    } else {
        let view = area.view.y_range();
        (pointer.y, view.min, view.max, view.min - area.origin.y)
    };
    let step = edge_scroll(at, from, to, seconds);
    active.scroll_to = (step != 0.0).then(|| (scrolled + step).max(0.0));
    if active.scroll_to.is_some() {
        ui.ctx().request_repaint();
    }
    state.box_select = Some(active);
}

/* Where the mouse went down, when a drag on empty space starts a box. */
pub fn drag_began(response: &egui::Response) -> Option<Pos2> {
    if !response.drag_started_by(egui::PointerButton::Primary) {
        return None;
    }
    response.ctx.input(|i| i.pointer.press_origin())
}

#[cfg(test)]
#[path = "../../../../tests/unit/box_select.rs"]
mod tests;
