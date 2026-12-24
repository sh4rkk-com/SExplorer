/* The frameless window, as far as it is the same on Linux and macOS: the edges that resize
it, where a new window goes, and a tab held over another window's strip. What each system
does to a window lives in windowsoverrides.rs of its own folder, which this calls through
`super`. */

use super::{announce_tab_over_strip, client_origin, is_maximized, mouse_held_at, tab_strip_at};
use crate::core::i18n::I18n;
use crate::core::window_family::{self, Bounds};
use crate::core::window_handle::HWND;
use crate::gui::theme::ThemePalette;
use eframe::egui;
use egui::{Context, CursorIcon, ResizeDirection, ViewportCommand};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::Duration;

pub const CAPTION_BUTTON_WIDTH: f32 = 46.0;
pub const CAPTION_BUTTON_HEIGHT: f32 = crate::gui::explorer_style::TAB_STRIP_HEIGHT;
pub const CAPTION_BUTTON_COUNT: f32 = 3.0;
pub const CAPTION_CONTROLS_WIDTH: f32 = CAPTION_BUTTON_WIDTH * CAPTION_BUTTON_COUNT;
pub const TITLE_BAR_HEIGHT: f32 = 32.0;
pub const MIN_SIZE: [f32; 2] = [600.0, 400.0];

pub(super) const DIALOG_WINDOW_MARGIN: f32 = 40.0;
/* The window has no frame, so its own outermost points resize it. */
pub(super) const RESIZE_BAND: f32 = 5.0;
pub(super) const RESIZE_CORNER: f32 = 12.0;
pub(super) const NO_TAB: i32 = i32::MIN;

pub(super) static EGUI_CTX: RwLock<Option<Context>> = RwLock::new(None);
pub(super) static CLIPBOARD_DIRTY: AtomicBool = AtomicBool::new(true);
pub(super) static SYSTEM_THEME_CHANGED: AtomicBool = AtomicBool::new(false);
pub(super) static TAB_OVER_X: AtomicI32 = AtomicI32::new(NO_TAB);
pub(super) static DROPPED_ON_STRIP: Mutex<Option<(u32, i32)>> = Mutex::new(None);
pub(super) static MOVED_BY_SYSTEM: AtomicBool = AtomicBool::new(false);
/* As the window manager last said, whoever asked for it. */
pub(super) static FULL_SCREEN: AtomicBool = AtomicBool::new(false);
pub(super) static OWN: AtomicU32 = AtomicU32::new(0);
pub(super) static FLOATING: Mutex<Option<Bounds>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub(super) fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }

    pub(super) fn width(&self) -> i32 {
        self.right - self.left
    }

    pub(super) fn height(&self) -> i32 {
        self.bottom - self.top
    }

    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub(super) fn overlap(&self, other: &Rect) -> Rect {
        Rect {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        }
    }
}

pub fn clamp_dialog_size(size: [f32; 2], available: egui::Vec2) -> [f32; 2] {
    [
        size[0].min((available.x - DIALOG_WINDOW_MARGIN).max(0.0)),
        size[1].min((available.y - DIALOG_WINDOW_MARGIN).max(0.0)),
    ]
}

pub fn set_resident(_resident: bool, _start_hidden: bool) {}

pub fn starts_hidden() -> bool {
    false
}

pub fn take_park_request() -> bool {
    false
}

pub fn allow_close() {}

pub fn take_paste_press() -> bool {
    false
}

pub fn context() -> Option<Context> {
    EGUI_CTX.read().ok()?.clone()
}

pub fn request_repaint() {
    if let Some(ctx) = context() {
        ctx.request_repaint();
    }
}

pub fn request_animation_frame() {
    if let Some(ctx) = context() {
        crate::core::utils::widgets::request_animation_frame(&ctx);
    }
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) fn pixels_per_point() -> f32 {
    context().map_or(1.0, |ctx| ctx.pixels_per_point())
}

pub fn consume_clipboard_dirty() -> bool {
    CLIPBOARD_DIRTY.swap(false, Ordering::AcqRel)
}

pub fn mark_clipboard_dirty() {
    CLIPBOARD_DIRTY.store(true, Ordering::Release);
}

pub fn consume_system_theme_changed() -> bool {
    SYSTEM_THEME_CHANGED.swap(false, Ordering::AcqRel)
}

pub fn tab_held_over_strip() -> Option<i32> {
    let x = TAB_OVER_X.load(Ordering::Acquire);
    (x != NO_TAB).then_some(x)
}

pub fn forget_tab_over_strip() {
    TAB_OVER_X.store(NO_TAB, Ordering::Release);
    announce_tab_over_strip(HWND::from_x11(OWN.load(Ordering::Acquire)), None);
}

/* The place given to a window that opens for a tab still being dragged. */
pub fn set_floating(bounds: Bounds) {
    if let Ok(mut floating) = FLOATING.lock() {
        *floating = Some(bounds);
    }
}

pub fn floating_bounds() -> Option<Bounds> {
    FLOATING.lock().ok().and_then(|bounds| *bounds)
}

/* Dragging a window's only tab moves the window itself. Let go over the tab strip of
another window, it goes in there. The window manager does the moving, so a thread watches
the mouse until it is let go. */
pub fn set_moving_only_tab(moving: bool) {
    MOVED_BY_SYSTEM.store(true, Ordering::Release);
    if let Some(ctx) = context() {
        ctx.request_repaint_after(Duration::from_millis(30));
    }
    if !moving {
        return;
    }
    std::thread::spawn(|| {
        let own = HWND::from_x11(OWN.load(Ordering::Acquire));
        let mut over: Option<HWND> = None;
        let mut last = 0;
        while let Some((x, y)) = mouse_held_at() {
            let now = tab_strip_at(x, y, Some(own));
            if let Some(before) = over.filter(|before| Some(*before) != now) {
                announce_tab_over_strip(before, None);
            }
            if let Some(target) = now {
                announce_tab_over_strip(target, Some(x));
            }
            (over, last) = (now, x);
            std::thread::sleep(Duration::from_millis(16));
        }
        if let Some(target) = over {
            announce_tab_over_strip(target, None);
            if let Ok(mut dropped) = DROPPED_ON_STRIP.lock() {
                *dropped = Some((target.x11(), last));
            }
            request_repaint();
        }
    });
}

pub fn take_drop_on_strip() -> Option<(HWND, i32)> {
    let (window, x) = DROPPED_ON_STRIP.lock().ok()?.take()?;
    Some((HWND::from_x11(window), x))
}

pub(super) const CASCADE_STEP: f32 = 26.0;

pub(super) fn window_places() -> Vec<(i32, i32)> {
    window_family::other_windows_in_use()
        .into_iter()
        .filter(|other| !is_maximized(*other))
        .filter_map(client_origin)
        .collect()
}

pub(super) fn free_spot(bounds: Bounds, step: i32, taken: &[(i32, i32)], work: Rect) -> (i32, i32) {
    let close = |a: i32, b: i32| (a - b).abs() < step / 2;
    let (mut x, mut y) = (bounds.x, bounds.y);
    for _ in 0..=taken.len() {
        if !taken
            .iter()
            .any(|spot| close(spot.0, x) && close(spot.1, y))
        {
            break;
        }
        (x, y) = (x + step, y + step);
        if x + bounds.width > work.right && bounds.width < work.width() {
            x = work.left;
        }
        if y + bounds.height > work.bottom && bounds.height < work.height() {
            y = work.top;
        }
    }
    (x, y)
}

pub(super) fn start_bounds(size: (f32, f32), position: Option<(i32, i32)>, work: Rect) -> Bounds {
    let width = (size.0.round() as i32).min(work.width()).max(1);
    let height = (size.1.round() as i32).min(work.height()).max(1);
    let (x, y) = position.unwrap_or((
        work.left + (work.width() - width) / 2,
        work.top + (work.height() - height) / 2,
    ));
    Bounds {
        x: x.clamp(work.left, (work.right - width).max(work.left)),
        y: y.clamp(work.top, (work.bottom - height).max(work.top)),
        width,
        height,
    }
}

pub fn apply_window_theme(_hwnd: HWND, _palette: &ThemePalette) {}

pub fn apply_window_override(_hwnd: HWND, _palette: &ThemePalette) {}

/* Mica is Windows' own; the tab strip is painted in a plain colour here. */
pub fn apply_system_backdrop(_hwnd: HWND, _dark: bool) -> bool {
    false
}

/* Only the old caption row draws these; the tab strip has its own buttons. */
pub fn handle_draw_windows_buttons(
    _i18n: &I18n,
    _ui: &mut egui::Ui,
    _hwnd: Option<HWND>,
    _palette: &ThemePalette,
) {
}

pub fn resize_direction(size: egui::Vec2, at: egui::Pos2) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    let near = |distance: f32| {
        let (left, right) = (at.x < distance, at.x >= size.x - distance);
        let (top, bottom) = (at.y < distance, at.y >= size.y - distance);
        (left, right, top, bottom)
    };
    let (left, right, top, bottom) = near(RESIZE_BAND);
    if !(left || right || top || bottom) {
        return None;
    }
    let (near_left, near_right, near_top, near_bottom) = near(RESIZE_CORNER);
    /* The caption buttons reach into the corner, as on Windows. */
    let over_buttons = at.x > size.x - CAPTION_CONTROLS_WIDTH && at.y < CAPTION_BUTTON_HEIGHT;
    if over_buttons && at.x < size.x - 1.0 && at.y >= 1.0 {
        return None;
    }
    Some(match (near_left, near_right, near_top, near_bottom) {
        (true, _, true, _) => NorthWest,
        (_, true, true, _) => NorthEast,
        (true, _, _, true) => SouthWest,
        (_, true, _, true) => SouthEast,
        _ if left => West,
        _ if right => East,
        _ if top => North,
        _ => South,
    })
}

/* A window that fills the screen cannot be resized by its edges. */
pub(super) fn has_edges(window: &egui::ViewportInfo) -> bool {
    !window.maximized.unwrap_or(false) && !FULL_SCREEN.load(Ordering::Acquire)
}

/* Runs before egui sees the input. A press on the edge resizes the window and is kept from
whatever is drawn there. */
pub fn filter_input(ctx: &Context, input: &mut egui::RawInput) {
    /* The window manager keeps the release of a move or resize to itself; without it the
    button would seem to be held for good. */
    if MOVED_BY_SYSTEM.load(Ordering::Acquire) {
        let presses = |event: &egui::Event| {
            matches!(
                event,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    ..
                }
            )
        };
        let next = input.events.iter().position(presses);
        let is_press = |at: usize| {
            matches!(
                input.events[at],
                egui::Event::PointerButton { pressed: true, .. }
            )
        };
        if next.is_none() && mouse_held_at().is_some() {
            ctx.request_repaint_after(Duration::from_millis(30));
        } else {
            MOVED_BY_SYSTEM.store(false, Ordering::Release);
            if next.is_none_or(is_press) && ctx.input(|i| i.pointer.primary_down()) {
                let release = egui::Event::PointerButton {
                    pos: ctx.input(|i| i.pointer.latest_pos()).unwrap_or_default(),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: input.modifiers,
                };
                input.events.insert(next.unwrap_or(0), release);
            }
        }
    }
    let size = input
        .screen_rect
        .unwrap_or_else(|| ctx.content_rect())
        .size();
    if !has_edges(input.viewport()) {
        return;
    }
    input.events.retain(|event| {
        let egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: true,
            ..
        } = event
        else {
            return true;
        };
        match resize_direction(size, *pos) {
            Some(direction) => {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
                false
            }
            None => true,
        }
    });
}

/* Runs at the end of a frame, so the edge's cursor wins over what lies below. */
pub fn show_resize_cursor(ctx: &Context) {
    let (edges, down, at) = ctx.input(|i| {
        (
            has_edges(i.viewport()),
            i.pointer.any_down(),
            i.pointer.hover_pos(),
        )
    });
    if !edges || down {
        return;
    }
    if let Some(direction) = at.and_then(|at| resize_direction(ctx.content_rect().size(), at)) {
        ctx.set_cursor_icon(match direction {
            ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
            ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
            ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
            ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
        });
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/linux_windows.rs"]
mod tests;
