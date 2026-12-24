/* SExplorer: the Windows 11 File Explorer chrome.

Tab strip, navigation row (back / forward / up / refresh, breadcrumb
address bar, search box), command bar, navigation pane and status bar.
Each part only draws and returns the same action structs the rest of the
app already handles, so file logic stays in one place. */

use crate::core::drives::DriveInfo;
#[cfg(not(windows))]
use crate::core::fs::EVERYTHING_PATH;
use crate::core::fs::{MY_HOME_PATH, MY_PC_PATH, MY_RECYCLE_BIN_PATH, NETWORK_PATH};
use crate::core::icons::IconCache;
use crate::core::indexer::SidePane;
use crate::core::quick_access::QuickAccessItem;
use crate::core::utils::paths::same_path;
use crate::core::window_handle::HWND;
use crate::gui::explorer_style::{
    self as xs, ExplorerColors, glyph, paint_glyph, paint_glyph_two_tone,
};
use crate::gui::utils::SortColumn;
use crate::gui::utils::expand_environment_variables;
use crate::gui::windows::containers::enums::{
    ItemViewerAction, ItemViewerContextAction, ItemViewerNavAction,
};
use crate::gui::windows::containers::structs::{
    ItemViewerDisplayMode, ItemViewerNavBarAction, SidebarAction, TabInfo, TabView, TabsAction,
    TopbarAction,
};
use crate::gui::windows::native_ops;
use crate::gui::windows::tab_moves::TabPull;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Vec2, pos2, vec2,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/* Shell paths for the virtual folders Explorer shows in its navigation pane. */
pub const SHELL_HOME: &str = "::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}";
pub const SHELL_GALLERY: &str = "::{e88865ea-0e1c-4e20-9aa6-edcd0212c87c}";
pub const SHELL_THIS_PC: &str = "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}";
pub const SHELL_RECYCLE_BIN: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

// ------------------------------------------------------------------
// Shell display names ("Local Disk (C:)", localized known folders)
// ------------------------------------------------------------------

static DISPLAY_NAMES: LazyLock<Mutex<HashMap<PathBuf, String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

const FALLBACK_ROOT: &str = if cfg!(windows) { "C:\\" } else { "/" };

/* The name Explorer shows for a path (drive labels, localized folder names). */
pub fn shell_display_name(path: &Path) -> String {
    let s = path.to_string_lossy();
    if s == MY_PC_PATH {
        return "This PC".to_string();
    }
    if s == MY_RECYCLE_BIN_PATH {
        return "Recycle Bin".to_string();
    }
    if s == MY_HOME_PATH {
        return "Home".to_string();
    }
    if let Ok(cache) = DISPLAY_NAMES.lock() {
        if let Some(name) = cache.get(path) {
            return name.clone();
        }
    }
    let name = native_ops::display_name(path).unwrap_or_else(|| {
        path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| s.trim_end_matches(std::path::MAIN_SEPARATOR).to_string())
    });
    if let Ok(mut cache) = DISPLAY_NAMES.lock() {
        cache.insert(path.to_path_buf(), name.clone());
    }
    name
}

// ------------------------------------------------------------------
// Small drawing helpers
// ------------------------------------------------------------------

fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    width_in(ui, text, xs::text_font())
}

fn width_in(ui: &egui::Ui, text: &str, font: egui::FontId) -> f32 {
    ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_string(), font, Color32::WHITE)
            .size()
            .x
    })
}

pub(crate) fn paint_text(
    painter: &egui::Painter,
    pos: Pos2,
    align: Align2,
    text: &str,
    color: Color32,
) {
    painter.text(pos, align, text, xs::text_font(), color);
}

/* Hover / pressed background for a flat button on `surface`. */
fn button_fill(
    ui: &egui::Ui,
    resp: &egui::Response,
    rect: Rect,
    c: &ExplorerColors,
    surface: Color32,
) -> Color32 {
    let fill = if resp.is_pointer_button_down_on() {
        c.hover_on(c.hover_on(surface))
    } else if resp.hovered() {
        c.hover_on(surface)
    } else {
        surface
    };
    if fill != surface {
        ui.painter().rect_filled(rect, 4.0, fill);
    }
    focus_ring(ui, resp, rect, c);
    fill
}

/* Around the control the Tab key has reached, as Windows draws it. */
fn focus_ring(ui: &egui::Ui, resp: &egui::Response, rect: Rect, c: &ExplorerColors) {
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect,
            4.0,
            Stroke::new(2.0, c.text),
            egui::StrokeKind::Inside,
        );
    }
}

/* The shell's own name for Eden's virtual locations, so it can give their icons. */
pub(crate) fn shell_path(path: &Path) -> std::borrow::Cow<'_, Path> {
    let place = match path.to_string_lossy().as_ref() {
        p if p == MY_PC_PATH => SHELL_THIS_PC,
        p if p == MY_HOME_PATH => SHELL_HOME,
        p if p == MY_RECYCLE_BIN_PATH => SHELL_RECYCLE_BIN,
        _ => return path.into(),
    };
    PathBuf::from(place).into()
}

fn icon_image(
    painter: &egui::Painter,
    icon_cache: &IconCache,
    path: &Path,
    is_dir: bool,
    rect: Rect,
) {
    if let Some(tex) = icon_cache.get_small(&shell_path(path), is_dir) {
        paint_texture(painter, &tex, rect);
    }
}

pub(crate) fn paint_texture(painter: &egui::Painter, texture: &egui::TextureHandle, rect: Rect) {
    painter.image(
        texture.id(),
        rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
}

fn tooltip(resp: egui::Response, text: &str) -> egui::Response {
    resp.on_hover_text(xs::tooltip_text(text))
}

/* Explorer-style popup menu frame. */
pub(crate) fn menu_frame(c: &ExplorerColors) -> egui::Frame {
    egui::Frame::new()
        .fill(c.nav_row)
        .stroke(Stroke::new(1.0, c.divider))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::same(4))
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 16,
            spread: 0,
            color: Color32::from_black_alpha(90),
        })
}

/* What every menu of the chrome is drawn in: rows without gaps, and a scroll bar once the
menu is taller than the window. */
fn menu_body(ui: &mut egui::Ui, width: f32, rows: impl FnOnce(&mut egui::Ui)) {
    let tallest = ui.ctx().content_rect().height() - 2.0 * xs::MENU_WINDOW_MARGIN - 8.0;
    menu_body_within(ui, width, tallest, rows);
}

fn menu_body_within(ui: &mut egui::Ui, width: f32, tallest: f32, rows: impl FnOnce(&mut egui::Ui)) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.set_min_width(width);
    ui.set_max_width(width);
    /* A popup keeps the size it last had; the window may have grown since. */
    ui.set_max_height(tallest);
    egui::ScrollArea::vertical()
        .max_height(tallest)
        .show(ui, rows);
}

fn menu_icon_rect(row: Rect, x: f32) -> Rect {
    Rect::from_center_size(pos2(row.left() + x, row.center().y), Vec2::splat(16.0))
}

/* Windows 11 menus are as wide as their longest row. Every row reports the width its
label needs; rows read the widest of the previous frame, so a long entry further down
also widens the rows drawn before it. */
fn menu_row_width(ui: &egui::Ui, label: &str, text_left: f32, trailing: f32) -> f32 {
    let label_width = ui
        .painter()
        .layout_no_wrap(label.to_owned(), xs::text_font(), Color32::WHITE)
        .size()
        .x;
    let needed = (text_left + label_width + trailing).ceil();
    let id = ui.id().with("sx_menu_row_width");
    let frame = ui.ctx().cumulative_frame_nr();
    let (stored_frame, current, previous) = ui
        .ctx()
        .data(|d| d.get_temp::<(u64, f32, f32)>(id))
        .unwrap_or((frame, 0.0, 0.0));
    let (current, previous) = if stored_frame == frame {
        (current, previous)
    } else if stored_frame + 1 == frame {
        (0.0, current)
    } else {
        (0.0, 0.0)
    };
    let current = current.max(needed);
    ui.ctx()
        .data_mut(|d| d.insert_temp(id, (frame, current, previous)));
    ui.available_width().max(200.0).max(current).max(previous)
}

/* A menu row whose icon is a shell icon texture rather than a glyph. */
fn menu_icon_item(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    icon: Option<egui::TextureHandle>,
    fallback: char,
    label: &str,
) -> bool {
    let text_x = xs::MENU_ICON_X + xs::MENU_LABEL_GAP;
    let width = menu_row_width(ui, label, text_x, 16.0);
    let size = vec2(width, xs::MENU_ROW_HEIGHT);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, 4.0, c.hover_on(c.nav_row));
    }
    let icon_rect = menu_icon_rect(rect, xs::MENU_ICON_X);
    let color = if ui.is_enabled() {
        c.text
    } else {
        c.text_disabled
    };
    match icon {
        Some(tex) => paint_texture(ui.painter(), &tex, icon_rect),
        None => paint_glyph(ui.painter(), icon_rect, fallback, 16.0, color),
    }
    paint_text(
        ui.painter(),
        pos2(rect.left() + text_x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        color,
    );
    resp.clicked()
}

/* Explorer's New menu: Folder, Shortcut, then every registered ShellNew type. */
pub(crate) fn new_menu_items(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    icon_cache: Option<&IconCache>,
    dir: &Path,
    hwnd: Option<crate::core::window_handle::HWND>,
    action: &mut Option<ItemViewerAction>,
) {
    /* Windows' own New handler gives Explorer's exact list and icons. */
    let entries = hwnd
        .map(|h| crate::gui::windows::shell_context_menu::new_menu_entries_for(dir, h))
        .unwrap_or_default();
    if !entries.is_empty() {
        for (i, entry) in entries.iter().enumerate() {
            if i == 2 {
                menu_separator(ui, c);
            }
            let icon = entry.icon_rgba.as_ref().map(|(w, h, px)| {
                let key = egui::Id::new(("sx_new_icon", dir, entry.id, &entry.label));
                ui.ctx()
                    .data_mut(|d| d.get_temp::<egui::TextureHandle>(key))
                    .unwrap_or_else(|| {
                        let tex = ui.ctx().load_texture(
                            format!("sx_new_icon_{}", entry.id),
                            egui::ColorImage::from_rgba_premultiplied([*w, *h], px),
                            egui::TextureOptions::LINEAR,
                        );
                        ui.ctx().data_mut(|d| d.insert_temp(key, tex.clone()));
                        tex
                    })
            });
            if menu_icon_item(ui, c, icon, '\u{E8A5}', &entry.label) {
                *action = Some(match i {
                    0 => ItemViewerAction::CreateFolder,
                    1 => ItemViewerAction::CreateShortcut,
                    _ => ItemViewerAction::CreateNewOfType(entry.label.clone()),
                });
                ui.close();
            }
        }
        return;
    }
    let icon = |p: PathBuf, is_dir: bool| icon_cache.and_then(|ic| ic.get_small(&p, is_dir));
    if menu_icon_item(
        ui,
        c,
        icon(dir.to_path_buf(), true),
        glyph::FOLDER_NEW,
        "Folder",
    ) {
        *action = Some(ItemViewerAction::CreateFolder);
        ui.close();
    }
    if menu_icon_item(
        ui,
        c,
        icon(dir.join("x.lnk"), false),
        '\u{E71B}',
        "Shortcut",
    ) {
        *action = Some(ItemViewerAction::CreateShortcut);
        ui.close();
    }
    menu_separator(ui, c);
    for entry in crate::core::shell_settings::shell_new_entries() {
        let sample = dir.join(format!("x{}", entry.extension));
        if menu_icon_item(ui, c, icon(sample, false), '\u{E8A5}', &entry.type_name) {
            *action = Some(ItemViewerAction::CreateShellNew(entry.clone()));
            ui.close();
        }
    }
}

/* The rows installed apps add to Windows 11's menu, after a separator of their own. They
appear as each app answers. */
pub(crate) fn draw_app_commands(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    paths: &[PathBuf],
    place: crate::core::app_commands::Place,
) {
    let ctx = ui.ctx().clone();
    let commands =
        crate::core::app_commands::commands_for(paths, place, move || ctx.request_repaint());
    /* The folder background menu already has a Terminal row of its own. */
    let has_own_row = |label: &str| {
        place == crate::core::app_commands::Place::FolderBackground && label == "Open in Terminal"
    };
    let rows: Vec<_> = commands
        .iter()
        .filter(|command| !has_own_row(&command.label))
        .collect();
    if rows.is_empty() {
        return;
    }
    menu_separator(ui, c);
    for command in rows {
        let id = egui::Id::new(("sx_app_command", &command.label));
        draw_app_command(ui, c, command, id);
    }
}

fn draw_app_command(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    command: &crate::core::app_commands::AppCommand,
    id: egui::Id,
) {
    const FALLBACK: char = '\u{E74C}';
    let icon = command.icon_rgba.as_ref().map(|(w, h, pixels)| {
        ui.ctx()
            .data_mut(|d| d.get_temp::<egui::TextureHandle>(id))
            .unwrap_or_else(|| {
                let texture = ui.ctx().load_texture(
                    format!("sx_app_command_{}", command.label),
                    egui::ColorImage::from_rgba_unmultiplied([*w, *h], pixels),
                    egui::TextureOptions::LINEAR,
                );
                ui.ctx().data_mut(|d| d.insert_temp(id, texture.clone()));
                texture
            })
    });
    if command.children.is_empty() {
        ui.add_enabled_ui(command.enabled, |ui| {
            if menu_icon_item(ui, c, icon, FALLBACK, &command.label) && command.enabled {
                crate::core::app_commands::run(command);
                ui.close();
            }
        });
        return;
    }
    let glyph = icon.is_none().then_some(FALLBACK);
    let row = menu_submenu_item(ui, c, glyph, &command.label);
    if let Some(icon) = icon {
        let place = menu_icon_rect(row.rect, xs::MENU_ICON_X);
        paint_texture(ui.painter(), &icon, place);
    }
    let key = format!("sx_app_submenu_{}", command.label);
    submenu(ui, &row, c, &key, |ui| {
        for child in &command.children {
            draw_app_command(ui, c, child, id.with(&child.label));
        }
    });
}

/* Explorer's pin: the outline glyph carries the needle, the filled one the head. */
fn paint_pin(painter: &egui::Painter, rect: Rect, size: f32, color: Color32) {
    paint_glyph(painter, rect, glyph::PIN_OUTLINE, size, color);
    paint_glyph(painter, rect, glyph::PIN, size, color);
}

pub(crate) fn menu_item(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    g: Option<char>,
    label: &str,
    checked: bool,
    enabled: bool,
) -> bool {
    let text_x = xs::MENU_ICON_X + xs::MENU_LABEL_GAP;
    let width = menu_row_width(ui, label, text_x, 16.0);
    let (rect, resp) = ui.allocate_exact_size(
        vec2(width, xs::MENU_ROW_HEIGHT),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled && (resp.hovered() || resp.has_focus()) {
        ui.painter().rect_filled(rect, 4.0, c.hover_on(c.nav_row));
    }
    let color = if enabled { c.text } else { c.text_disabled };
    let painter = ui.painter();
    let mark = if checked { Some(glyph::CHECK) } else { g };
    if let Some(mark) = mark {
        paint_menu_glyph(painter, menu_icon_rect(rect, xs::MENU_ICON_X), mark, color);
    }
    paint_text(
        painter,
        pos2(rect.left() + text_x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        color,
    );
    enabled && resp.clicked()
}

/* The check and the cross fill their whole square; at the size of the other icons they would
stand out from them. */
fn paint_menu_glyph(painter: &egui::Painter, rect: Rect, g: char, color: Color32) {
    let size = match g {
        glyph::CHECK | glyph::CLOSE => 12.0,
        _ => 16.0,
    };
    paint_glyph(painter, rect, g, size, color);
}

pub(crate) fn menu_separator(ui: &mut egui::Ui, c: &ExplorerColors) {
    let width = menu_row_width(ui, "", 0.0, 0.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, 9.0), Sense::hover());
    ui.painter().hline(
        rect.left() + 4.0..=rect.right() - 4.0,
        rect.center().y,
        Stroke::new(1.0, c.divider),
    );
}

/* A choice in the View and Sort menus: a dot marks the current one. In a menu whose choices
have icons too the dots get a column of their own before them. */
fn menu_radio_item(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    g: Option<char>,
    label: &str,
    selected: bool,
) -> bool {
    let icon_x = xs::MENU_ICON_X + g.map_or(0.0, |_| xs::MENU_MARK_COLUMN);
    let text_x = icon_x + xs::MENU_LABEL_GAP;
    let width = menu_row_width(ui, label, text_x, 16.0);
    let size = vec2(width, xs::MENU_ROW_HEIGHT);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, 4.0, c.hover_on(c.nav_row));
    }
    let painter = ui.painter();
    if selected {
        let dot = pos2(rect.left() + icon_x, rect.center().y);
        let column = g.map_or(0.0, |_| xs::MENU_MARK_COLUMN);
        painter.circle_filled(dot - vec2(column, 0.0), 2.5, c.text);
    }
    if let Some(g) = g {
        paint_menu_glyph(painter, menu_icon_rect(rect, icon_x), g, c.text);
    }
    paint_text(
        painter,
        pos2(rect.left() + text_x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        c.text,
    );
    resp.clicked()
}

/* A menu row that opens a submenu to its right when hovered. */
fn menu_submenu_item(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    g: Option<char>,
    label: &str,
) -> egui::Response {
    submenu_row(ui, c, g, label, xs::MENU_ICON_X)
}

/* The same row in a menu that also has a column for marks. */
fn menu_submenu_item_marked(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    g: Option<char>,
    label: &str,
) -> egui::Response {
    submenu_row(ui, c, g, label, xs::MENU_ICON_X + xs::MENU_MARK_COLUMN)
}

fn submenu_row(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    g: Option<char>,
    label: &str,
    icon_x: f32,
) -> egui::Response {
    let text_x = icon_x + xs::MENU_LABEL_GAP;
    let width = menu_row_width(ui, label, text_x, 40.0);
    let size = vec2(width, xs::MENU_ROW_HEIGHT);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() || resp.has_focus() || submenu_open(ui, resp.id) {
        ui.painter().rect_filled(rect, 4.0, c.hover_on(c.nav_row));
    }
    let painter = ui.painter();
    if let Some(g) = g {
        paint_menu_glyph(painter, menu_icon_rect(rect, icon_x), g, c.text);
    }
    paint_text(
        painter,
        pos2(rect.left() + text_x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        c.text,
    );
    paint_glyph(
        painter,
        menu_icon_rect(rect, rect.width() - 16.0),
        glyph::CHEVRON_RIGHT,
        10.0,
        c.text,
    );
    resp
}

/* Whether the submenu of this row was open in the frame before. A menu that is opened anew
starts with all of them closed. */
fn submenu_open(ui: &egui::Ui, row: egui::Id) -> bool {
    let frame = ui.ctx().cumulative_frame_nr();
    let last: Option<u64> = ui.ctx().data(|d| d.get_temp(row.with("sx_submenu_open")));
    last.is_some_and(|last| last + 1 >= frame)
}

/* Shows `content` beside `row` while the row or the submenu itself is hovered. */
pub(crate) fn submenu(
    ui: &mut egui::Ui,
    row: &egui::Response,
    c: &ExplorerColors,
    key: &str,
    content: impl FnOnce(&mut egui::Ui),
) {
    let id = egui::Id::new(key);
    let last_rect: Option<Rect> = ui.ctx().data(|d| d.get_temp(id.with("rect")));
    let pointer = ui.ctx().pointer_hover_pos();
    let over_sub = pointer
        .zip(last_rect)
        .is_some_and(|(p, r)| r.expand(4.0).contains(p));
    let parent = ui.min_rect();
    let over_other_row = pointer.is_some_and(|p| parent.contains(p) && !row.rect.contains(p));
    let mut open = submenu_open(ui, row.id);
    if row.hovered() || row.clicked() {
        open = true;
    } else if over_other_row && !over_sub {
        open = false;
    }
    if !open {
        return;
    }
    let frame = ui.ctx().cumulative_frame_nr();
    ui.ctx()
        .data_mut(|d| d.insert_temp(row.id.with("sx_submenu_open"), frame));
    let shown = egui::Popup::from_response(row)
        .id(id.with("popup"))
        .open(true)
        .align(egui::RectAlign::RIGHT_START)
        .gap(6.0)
        .frame(menu_frame(c))
        .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
        .show(|ui| menu_body(ui, 200.0, content));
    if let Some(r) = shown {
        ui.ctx()
            .data_mut(|d| d.insert_temp(id.with("rect"), r.response.rect));
    }
}

// ------------------------------------------------------------------
// Tab strip
// ------------------------------------------------------------------

pub const TAB_RECTS: &str = "sx_tab_rects";
pub type TabRects = Vec<(u64, Rect)>;

/* The place among the tabs that a tab dropped at `x` takes. */
pub fn tab_insertion(tabs: &[(u64, Rect)], x: f32) -> usize {
    tabs.iter().filter(|(_, r)| x > r.center().x).count()
}

fn insertion_line(
    painter: &egui::Painter,
    strip: Rect,
    tabs: &[(u64, Rect)],
    at: usize,
    c: &ExplorerColors,
) {
    let x = match (tabs.get(at), tabs.last()) {
        (Some((_, r)), _) => r.left(),
        (None, Some((_, r))) => r.right(),
        (None, None) => return,
    };
    painter.vline(
        x,
        strip.top() + 10.0..=strip.bottom() - 6.0,
        Stroke::new(2.0, c.accent),
    );
}

/* Draws the tab strip plus the caption buttons. Returns tab actions. */
#[allow(clippy::too_many_arguments)]
pub fn draw_tab_strip(
    ui: &mut egui::Ui,
    rect: Rect,
    tabs: &[TabInfo],
    active_id: u64,
    c: &ExplorerColors,
    icon_cache: &IconCache,
    hwnd: Option<HWND>,
    drag_pointer: Option<Pos2>,
    incoming_tab_x: Option<f32>,
    can_reopen: bool,
) -> TabsAction {
    let mut action = TabsAction::default();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, c.tab_strip);
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, c.tab_strip_line),
    );

    let caption_w = xs::CAPTION_BUTTON_WIDTH * 3.0;
    let plus_w = 40.0;
    let min_drag = 46.0;
    let left = rect.left() + xs::TAB_STRIP_LEFT;
    let avail = (rect.width() - xs::TAB_STRIP_LEFT - caption_w - plus_w - min_drag).max(0.0);
    let n = tabs.len().max(1) as f32;
    let tab_w = (avail / n)
        .clamp(xs::TAB_MIN_WIDTH, xs::TAB_MAX_WIDTH)
        .floor();
    let visible = ((avail / tab_w).floor() as usize).max(1).min(tabs.len());

    /* Tabs that do not fit are reached with the wheel; the open one is always in sight. */
    let all_tabs = tabs;
    let scroll_id = egui::Id::new("sx_tab_scroll");
    let layout = (active_id, all_tabs.len(), visible);
    let (first, shown_layout): (usize, (u64, usize, usize)) =
        ui.ctx().data(|d| d.get_temp(scroll_id)).unwrap_or_default();
    let kept_in_sight = (layout != shown_layout)
        .then(|| all_tabs.iter().position(|t| t.id == active_id))
        .flatten();
    let notches = if ui.rect_contains_pointer(rect) {
        ui.input(|i| wheel_notches(&i.events))
    } else {
        0
    };
    let first = first_shown_tab(first, notches, visible, all_tabs.len(), kept_in_sight);
    ui.ctx()
        .data_mut(|d| d.insert_temp(scroll_id, (first, layout)));
    let tabs = &all_tabs[first..first + visible];

    let reorder_key = egui::Id::new("sx_tab_reorder");
    let mut tab_rects: TabRects = Vec::with_capacity(visible);
    let active_index = tabs.iter().position(|t| t.id == active_id);
    let mut hovered_index: Option<usize> = None;

    // First pass: interaction, so hover state is known before painting separators.
    let mut responses = Vec::with_capacity(visible);
    for (i, tab) in tabs.iter().take(visible).enumerate() {
        let r = Rect::from_min_size(
            pos2(left + i as f32 * tab_w, rect.top() + xs::TAB_TOP),
            vec2(tab_w, xs::TAB_HEIGHT),
        );
        let resp = ui.interact(r, ui.id().with(("sx_tab", tab.id)), Sense::click_and_drag());
        /* The close button lies on top of its tab; pointing at it is still on the tab. */
        if ui.rect_contains_pointer(r) {
            hovered_index = Some(i);
        }
        tab_rects.push((tab.id, r));
        responses.push(resp);
    }

    let center_y = rect.top() + xs::TAB_CENTER_Y;
    let pill = |x: egui::Rangef| {
        Rect::from_x_y_ranges(
            x,
            egui::Rangef::point(center_y).expand(xs::TAB_PILL_HEIGHT * 0.5),
        )
    };

    /* A dragged item over another tab switches to it at once, so the item can be
    dropped into that tab's folder. */
    if let Some(p) = drag_pointer
        && let Some((id, _)) = tab_rects
            .iter()
            .find(|(id, r)| *id != active_id && r.contains(p))
    {
        action.activate = Some(*id);
    }

    for (i, tab) in tabs.iter().take(visible).enumerate() {
        let r = tab_rects[i].1;
        let resp = &responses[i];
        let is_active = Some(i) == active_index;
        let is_hovered = Some(i) == hovered_index;

        if is_active {
            let radius = xs::TAB_RADIUS as f32;
            painter.rect_filled(
                r,
                CornerRadius {
                    nw: xs::TAB_RADIUS,
                    ne: xs::TAB_RADIUS,
                    sw: 0,
                    se: 0,
                },
                c.nav_row_surface,
            );
            // Concave "feet" joining the tab to the navigation row.
            for (corner_x, sign) in [(r.left(), -1.0f32), (r.right(), 1.0f32)] {
                /* The square under the corner minus a quarter circle, as a fan from the
                tab's bottom corner, so the strip behind (possibly Mica) shows through. */
                let center = pos2(corner_x + sign * radius, r.bottom() - radius);
                let mut mesh = egui::epaint::Mesh::default();
                mesh.colored_vertex(pos2(corner_x, r.bottom()), c.nav_row_surface);
                const STEPS: usize = 8;
                for step in 0..=STEPS {
                    let t = step as f32 / STEPS as f32 * std::f32::consts::FRAC_PI_2;
                    /* From the tab edge (angle 0) down to the row (angle 90 degrees). */
                    let p = pos2(
                        center.x - sign * radius * t.cos(),
                        center.y + radius * t.sin(),
                    );
                    mesh.colored_vertex(p, c.nav_row_surface);
                }
                for step in 0..STEPS as u32 {
                    mesh.add_triangle(0, step + 1, step + 2);
                }
                painter.add(egui::Shape::mesh(mesh));
            }
        } else if is_hovered {
            painter.rect_filled(pill(r.x_range().shrink(2.0)), 6.0, c.tab_hover);
        } else {
            // Separator between two resting inactive tabs.
            let next = i + 1;
            let next_is_active = Some(next) == active_index;
            let next_is_hovered = Some(next) == hovered_index;
            if next < visible && !next_is_active && !next_is_hovered {
                painter.vline(
                    r.right(),
                    center_y - 8.0..=center_y + 8.0,
                    Stroke::new(1.0, c.divider),
                );
            }
        }

        // Icon
        if is_active {
            xs::paint_tab_outline(&painter, r);
        }
        let icon_size = xs::tab_icon_size(&crate::gui::theme::own_look_in_use());
        let icon_rect =
            Rect::from_center_size(pos2(r.left() + 20.0, center_y), Vec2::splat(icon_size));
        icon_image(&painter, icon_cache, &tab.full_path, true, icon_rect);

        // Close button (active or hovered tab)
        let close_rect = Rect::from_center_size(
            pos2(r.right() - 17.0, icon_rect.center().y),
            vec2(24.0, 20.0),
        );
        let show_close = is_active || is_hovered;
        let close_resp = if show_close {
            Some(ui.interact(
                close_rect,
                ui.id().with(("sx_tab_close", tab.id)),
                Sense::click(),
            ))
        } else {
            None
        };

        // Title
        let text_left = icon_rect.right() + 12.0;
        let text_right = if show_close {
            close_rect.left() - 2.0
        } else {
            r.right() - 12.0
        };
        let max_w = (text_right - text_left).max(0.0);
        let title = elide(ui, &tab.title, max_w);
        paint_text(
            &painter,
            pos2(text_left, icon_rect.center().y),
            Align2::LEFT_CENTER,
            &title,
            c.text,
        );

        if let Some(close_resp) = close_resp {
            let surface = if is_active {
                c.nav_row_surface
            } else {
                c.tab_hover
            };
            button_fill(ui, &close_resp, close_rect, c, surface);
            paint_glyph(&painter, close_rect, glyph::CLOSE, 10.0, c.text);
            if close_resp.clicked() {
                action.close = Some(tab.id);
                continue;
            }
        }

        focus_ring(ui, resp, r.shrink(2.0), c);
        egui::Popup::context_menu(resp)
            .frame(menu_frame(c))
            .show(|ui| {
                menu_body(ui, 240.0, |ui| {
                    draw_tab_menu(ui, c, all_tabs, first + i, can_reopen, &mut action)
                })
            });

        if resp.middle_clicked() {
            action.close = Some(tab.id);
        } else if resp.clicked() || resp.drag_started() {
            action.activate = Some(tab.id);
        }
        if resp.drag_started() {
            if all_tabs.len() == 1 {
                /* The only tab takes its window along. */
                crate::gui::windows::windowsoverrides::set_moving_only_tab(true);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
            } else {
                let held = ui.input(|i| i.pointer.press_origin()).unwrap_or(r.min);
                ui.ctx()
                    .data_mut(|d| d.insert_temp(reorder_key, (tab.id, held - r.min)));
            }
        }
        if resp.hovered()
            && !crate::core::launch::is_virtual_path(&tab.full_path)
            && tab.full_path.to_string_lossy() != tab.title
        {
            // Explorer shows the folder path as the tab tooltip.
            let _ = resp.clone().on_hover_text(tab.full_path.to_string_lossy());
        }
    }

    /* A dragged tab moves within the strip, or leaves it for a window of its own. */
    let dragged: Option<(u64, Vec2)> = ui.ctx().data(|d| d.get_temp(reorder_key));
    if let Some((dragged_id, grab)) = dragged {
        let mut released = ui.input(|i| i.pointer.any_released() || !i.pointer.any_down());
        if let Some(pointer) = ui.input(|i| i.pointer.latest_pos()) {
            let from = tab_rects.iter().position(|(id, _)| *id == dragged_id);
            let insertion = tab_insertion(&tab_rects, pointer.x);
            if !rect.expand(xs::TAB_PULL_DISTANCE).contains(pointer) {
                action.pull_out = Some(TabPull {
                    id: dragged_id,
                    grab,
                });
                released = true;
            } else if let Some(from) = from
                && insertion != from
                && insertion != from + 1
            {
                insertion_line(&painter, rect, &tab_rects, insertion, c);
                if released {
                    action.reorder = Some((dragged_id, first + insertion));
                }
            }
        }
        if released {
            ui.ctx().data_mut(|d| d.remove::<(u64, Vec2)>(reorder_key));
        }
    }
    if let Some(x) = incoming_tab_x {
        insertion_line(&painter, rect, &tab_rects, tab_insertion(&tab_rects, x), c);
    }
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(TAB_RECTS), tab_rects));

    // "+" new tab
    let plus_left = left + visible as f32 * tab_w + 4.0;
    let plus_rect = pill(egui::Rangef::new(plus_left, plus_left + plus_w));
    let plus_resp = ui.interact(plus_rect, ui.id().with("sx_tab_plus"), Sense::click());
    button_fill(ui, &plus_resp, plus_rect, c, c.tab_strip);
    paint_glyph(&painter, plus_rect, glyph::ADD, 12.0, c.text);
    if tooltip(plus_resp, "Add new tab").clicked() {
        action.open_new = true;
    }

    // Window drag area
    let caption_left = rect.right() - caption_w;
    let drag_rect = Rect::from_min_max(
        pos2(plus_rect.right() + 2.0, rect.top()),
        pos2(caption_left, rect.bottom()),
    );
    if drag_rect.width() > 2.0 {
        let drag_resp = ui.interact(
            drag_rect,
            ui.id().with("sx_tab_drag"),
            /* Nothing for the Tab key to stop at. */
            Sense::CLICK | Sense::DRAG,
        );
        if crate::gui::explorer_style::double_clicked(&drag_resp) {
            if let Some(hwnd) = hwnd {
                crate::gui::windows::windowsoverrides::toggle_window_fullscreen(hwnd);
            }
        } else if drag_resp.drag_started() {
            crate::gui::windows::windowsoverrides::set_moving_only_tab(false);
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
    }

    draw_caption_buttons(
        ui,
        Rect::from_min_max(pos2(caption_left, rect.top()), rect.right_bottom()),
        c,
        hwnd,
    );
    action
}

fn wheel_notches(events: &[egui::Event]) -> isize {
    events
        .iter()
        .map(|event| match event {
            egui::Event::MouseWheel { delta, .. } if delta.x + delta.y > 0.0 => -1,
            egui::Event::MouseWheel { delta, .. } if delta.x + delta.y < 0.0 => 1,
            _ => 0,
        })
        .sum()
}

fn first_shown_tab(
    first: usize,
    notches: isize,
    visible: usize,
    count: usize,
    kept_in_sight: Option<usize>,
) -> usize {
    let first = first.saturating_add_signed(notches);
    let first = match kept_in_sight {
        Some(index) => first.max((index + 1).saturating_sub(visible)).min(index),
        None => first,
    };
    first.min(count.saturating_sub(visible))
}

fn draw_tab_menu(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    tabs: &[TabInfo],
    index: usize,
    can_reopen: bool,
    action: &mut TabsAction,
) {
    let tab = &tabs[index];
    let ids = |tabs: &[TabInfo]| tabs.iter().map(|tab| tab.id).collect::<Vec<_>>();
    let mut chosen = true;
    if menu_item(ui, c, Some(glyph::NEW_TAB), "Duplicate tab", false, true) {
        action.duplicate = Some(tab.id);
    } else if menu_item(
        ui,
        c,
        Some(glyph::OPEN),
        "Move tab to new window",
        false,
        tabs.len() > 1,
    ) {
        action.to_new_window = Some(tab.id);
    } else if menu_item(
        ui,
        c,
        Some(glyph::COPY_PATH),
        "Copy as path",
        false,
        !crate::core::launch::is_virtual_path(&tab.full_path),
    ) {
        ui.ctx()
            .copy_text(tab.full_path.to_string_lossy().into_owned());
    } else {
        chosen = false;
    }
    menu_separator(ui, c);
    if menu_item(ui, c, Some(glyph::CLOSE), "Close tab", false, true) {
        action.close = Some(tab.id);
        chosen = true;
    }
    if menu_item(ui, c, None, "Close other tabs", false, tabs.len() > 1) {
        action.close_many = [ids(&tabs[..index]), ids(&tabs[index + 1..])].concat();
        chosen = true;
    }
    let right = ids(&tabs[index + 1..]);
    if menu_item(
        ui,
        c,
        None,
        "Close tabs to the right",
        false,
        !right.is_empty(),
    ) {
        action.close_many = right;
        chosen = true;
    }
    if menu_item(ui, c, None, "Reopen closed tab", false, can_reopen) {
        action.reopen_closed = true;
        chosen = true;
    }
    if chosen {
        ui.close();
    }
}

pub(crate) fn elide(ui: &egui::Ui, text: &str, max_w: f32) -> String {
    shortened(text, max_w, |text| text_width(ui, text))
}

/* The longest beginning of `text` that fits with dots after it. */
fn shortened(text: &str, max_w: f32, width: impl Fn(&str) -> f32) -> String {
    if width(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let kept = most(chars.len(), |kept| {
        let candidate: String = chars[..kept].iter().collect::<String>() + "...";
        width(&candidate) <= max_w
    });
    chars[..kept].iter().collect::<String>() + "..."
}

/* The longest end of `text` that fits. */
fn end_that_fits(text: &str, max_w: f32, width: impl Fn(&str) -> f32) -> String {
    let chars: Vec<char> = text.chars().collect();
    let end = |kept: usize| chars[chars.len() - kept..].iter().collect::<String>();
    end(most(chars.len(), |kept| width(&end(kept)) <= max_w))
}

/* The largest number up to `limit` that fits, when every smaller one does too. */
fn most(limit: usize, fits: impl Fn(usize) -> bool) -> usize {
    let (mut lo, mut hi) = (0, limit);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(mid) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

/* Minimize / maximize / close, 46 px wide like Windows 11 and as tall as the title bar. */
pub(crate) fn draw_caption_buttons(
    ui: &mut egui::Ui,
    rect: Rect,
    c: &ExplorerColors,
    hwnd: Option<HWND>,
) {
    use crate::gui::windows::windowsoverrides as native;
    let Some(hwnd) = hwnd else { return };
    let maximized = native::is_maximized(hwnd);
    let painter = ui.painter_at(rect);
    let (size_glyph, size_tip) = if maximized {
        (glyph::RESTORE, "Restore Down")
    } else {
        (glyph::MAXIMIZE, "Maximize")
    };
    for (i, (g, kind, tip)) in [
        (glyph::MINIMIZE, 0, "Minimize"),
        (size_glyph, 1, size_tip),
        (glyph::CLOSE, 2, "Close"),
    ]
    .into_iter()
    .enumerate()
    {
        let r = Rect::from_min_size(
            pos2(
                rect.left() + i as f32 * xs::CAPTION_BUTTON_WIDTH,
                rect.top(),
            ),
            vec2(xs::CAPTION_BUTTON_WIDTH, rect.height()),
        );
        let resp = ui.interact(r, ui.id().with(("sx_caption", i)), Sense::click());
        let mut glyph_color = c.text;
        if resp.hovered() || resp.is_pointer_button_down_on() {
            if kind == 2 {
                let fill = if resp.is_pointer_button_down_on() {
                    Color32::from_rgb(0x94, 0x1F, 0x13)
                } else {
                    c.close_hover
                };
                painter.rect_filled(r, 0.0, fill);
                glyph_color = Color32::WHITE;
            } else {
                painter.rect_filled(r, 0.0, c.hover_on(c.tab_strip));
            }
        }
        paint_glyph(&painter, r, g, 10.0, glyph_color);
        focus_ring(ui, &resp, r, c);
        if tooltip(resp, tip).clicked() {
            match kind {
                0 => native::minimize_window(hwnd),
                1 => native::toggle_window_fullscreen(hwnd),
                _ => native::close_window(hwnd),
            }
        }
    }
}

// ------------------------------------------------------------------
// Navigation row: back / forward / up / refresh, address bar, search
// ------------------------------------------------------------------

#[derive(Clone)]
struct Crumb {
    label: String,
    path: PathBuf,
}

fn build_crumbs(current: &Path) -> Vec<Crumb> {
    let s = current.to_string_lossy();
    if s == MY_PC_PATH {
        return vec![Crumb {
            label: "This PC".into(),
            path: PathBuf::from(MY_PC_PATH),
        }];
    }
    if s == MY_RECYCLE_BIN_PATH {
        return vec![Crumb {
            label: "Recycle Bin".into(),
            path: PathBuf::from(MY_RECYCLE_BIN_PATH),
        }];
    }
    if s == MY_HOME_PATH {
        return vec![Crumb {
            label: "Home".into(),
            path: PathBuf::from(MY_HOME_PATH),
        }];
    }
    let above = crate::core::launch::own_place_above(current);
    if crate::core::launch::is_virtual_path(current) {
        return above
            .into_iter()
            .chain([current.to_path_buf()])
            .map(|path| Crumb {
                label: shell_display_name(&path),
                path,
            })
            .collect();
    }
    /* Explorer roots known folders (Downloads, Documents, the profile...) at the
    folder itself instead of spelling out This PC > Local Disk > Users > ... */
    let share = current
        .ancestors()
        .find(|p| crate::core::launch::own_place_above(p).is_some())
        .map(Path::to_path_buf);
    let known_root = known_folder_roots()
        .into_iter()
        .chain(share.clone())
        .filter(|root| current.starts_with(root))
        .max_by_key(|root| root.components().count());
    let mut chain: Vec<PathBuf> = current
        .ancestors()
        .take_while(|p| known_root.as_ref().is_none_or(|root| p.starts_with(root)))
        .map(|p| p.to_path_buf())
        .collect();
    chain.reverse();
    let network = share.and_then(|root| crate::core::launch::own_place_above(&root));
    let mut crumbs = if let Some(path) = network {
        vec![Crumb {
            label: shell_display_name(&path),
            path,
        }]
    } else if known_root.is_some() {
        Vec::new()
    } else {
        vec![Crumb {
            label: "This PC".into(),
            path: PathBuf::from(MY_PC_PATH),
        }]
    };
    for p in chain {
        if p.as_os_str().is_empty() {
            continue;
        }
        crumbs.push(Crumb {
            label: shell_display_name(&p),
            path: p,
        });
    }
    crumbs
}

/* Paths typed into the address bar this session, newest first. Explorer's own
TypedPaths follow them; SExplorer reads that list but never writes it. */
static TYPED_THIS_SESSION: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn remember_address(path: &str) {
    if let Ok(mut list) = TYPED_THIS_SESSION.lock() {
        list.retain(|p| !p.eq_ignore_ascii_case(path));
        list.insert(0, path.to_string());
        list.truncate(25);
    }
}

fn address_history() -> Vec<String> {
    let mut out: Vec<String> = TYPED_THIS_SESSION
        .lock()
        .map(|l| l.clone())
        .unwrap_or_default();
    for path in crate::core::shell_settings::typed_paths() {
        if !out.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
            out.push(path);
        }
    }
    out
}

/* Takes "." and ".." out of a typed path. */
fn clean_path(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                clean.pop();
            }
            part => clean.push(part),
        }
    }
    clean
}

fn known_folder_roots() -> Vec<PathBuf> {
    [
        dirs::home_dir(),
        dirs::desktop_dir(),
        dirs::document_dir(),
        dirs::download_dir(),
        dirs::audio_dir(),
        dirs::picture_dir(),
        dirs::video_dir(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn is_everything_page(_path: &Path) -> bool {
    #[cfg(not(windows))]
    return crate::core::fs::is_everything(_path);
    #[cfg(windows)]
    false
}

fn message_is_open() -> bool {
    #[cfg(not(windows))]
    return crate::core::file_dialogs::current().is_some();
    #[cfg(windows)]
    false
}

/* Persistent per-window state for the navigation row. */
#[derive(Default, Clone)]
pub struct NavRowState {
    pub focus_search: bool,
    pub focus_address: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_nav_row(
    ui: &mut egui::Ui,
    rect: Rect,
    view: &mut TabView,
    tab_id: u64,
    c: &ExplorerColors,
    icon_cache: &IconCache,
    state: &mut NavRowState,
) -> ItemViewerNavBarAction {
    let mut action = ItemViewerNavBarAction::default();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, c.nav_row_surface);

    let can_go_up = view.nav.get_parent().is_some();
    let cy = rect.top() + 24.0;
    let buttons: [(char, bool, &str); 4] = [
        (
            glyph::BACK,
            view.nav.can_go_back(),
            "Back (Alt + Left Arrow)",
        ),
        (
            glyph::FORWARD,
            view.nav.can_go_forward(),
            "Forward (Alt + Right Arrow)",
        ),
        (glyph::UP, can_go_up, "Up to parent folder (Alt + Up Arrow)"),
        (glyph::REFRESH, true, "Refresh (F5)"),
    ];
    for (i, (g, enabled, tip)) in buttons.into_iter().enumerate() {
        let center = pos2(rect.left() + 27.0 + i as f32 * 48.0, cy);
        let r = Rect::from_center_size(center, xs::ICON_BUTTON);
        let resp = ui.interact(
            r,
            ui.id().with(("sx_nav_btn", i)),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        if enabled {
            button_fill(ui, &resp, r, c, c.nav_row_surface);
        }
        paint_glyph(
            &painter,
            r,
            g,
            12.0,
            if enabled { c.icon } else { c.text_disabled },
        );
        let resp = tooltip(resp, tip);
        if enabled && resp.clicked() {
            match i {
                0 => action.nav = Some(ItemViewerNavAction::Back),
                1 => action.nav = Some(ItemViewerNavAction::Forward),
                2 => action.nav = Some(ItemViewerNavAction::Up),
                _ => action.refresh_current_directory = true,
            }
        }
    }

    // Keyboard shortcuts owned by the navigation row.
    let (alt_left, alt_right, alt_up, f5, focus_addr, focus_search) = ui.input(|i| {
        let alt = i.modifiers.alt;
        (
            alt && i.key_pressed(egui::Key::ArrowLeft),
            alt && i.key_pressed(egui::Key::ArrowRight),
            alt && i.key_pressed(egui::Key::ArrowUp),
            i.key_pressed(egui::Key::F5),
            (i.modifiers.ctrl && i.key_pressed(egui::Key::L))
                || (alt && i.key_pressed(egui::Key::D))
                || i.key_pressed(egui::Key::F4),
            (i.modifiers.ctrl && i.key_pressed(egui::Key::E))
                || (i.modifiers.ctrl && i.key_pressed(egui::Key::F))
                || i.key_pressed(egui::Key::F3),
        )
    });
    if action.nav.is_none() {
        if alt_left && view.nav.can_go_back() {
            action.nav = Some(ItemViewerNavAction::Back);
        } else if alt_right && view.nav.can_go_forward() {
            action.nav = Some(ItemViewerNavAction::Forward);
        } else if alt_up && can_go_up {
            action.nav = Some(ItemViewerNavAction::Up);
        }
    }
    if f5 {
        action.refresh_current_directory = true;
    }
    if focus_addr {
        state.focus_address = true;
    }
    if focus_search {
        state.focus_search = true;
    }

    // Layout: address bar fills the space between the buttons and the search box.
    let search_w = (rect.width() * 0.2386).clamp(140.0, 302.0).floor();
    let input_top = rect.top() + 8.0;
    let search_rect = Rect::from_min_size(
        pos2(rect.right() - 12.0 - search_w, input_top),
        vec2(search_w, xs::INPUT_HEIGHT),
    );
    /* The Everything page has a search box of its own. */
    let has_search_box = !is_everything_page(&view.nav.current);
    let addr_right = if has_search_box {
        search_rect.left() - 8.0
    } else {
        search_rect.right()
    };
    let addr_rect = Rect::from_min_max(
        pos2(rect.left() + 202.0, input_top),
        pos2(addr_right, input_top + xs::INPUT_HEIGHT),
    );

    draw_address_bar(
        ui,
        addr_rect,
        view,
        tab_id,
        c,
        icon_cache,
        state,
        &mut action,
    );
    if has_search_box {
        draw_search_box(ui, search_rect, view, tab_id, c, state);
    } else {
        state.focus_search = false;
    }

    // Mouse back/forward buttons work anywhere in the window.
    if action.nav.is_none() {
        let (b, f) = ui.input(|i| {
            (
                i.pointer.button_pressed(egui::PointerButton::Extra1),
                i.pointer.button_pressed(egui::PointerButton::Extra2),
            )
        });
        if b && view.nav.can_go_back() {
            action.nav = Some(ItemViewerNavAction::Back);
        } else if f && view.nav.can_go_forward() {
            action.nav = Some(ItemViewerNavAction::Forward);
        }
    }
    action
}

pub(crate) fn input_fill(
    painter: &egui::Painter,
    rect: Rect,
    c: &ExplorerColors,
    hovered: bool,
    focused: bool,
) {
    let fill = if focused {
        c.content
    } else if hovered {
        c.input_hover_surface
    } else {
        c.input_surface
    };
    painter.rect_filled(rect, xs::INPUT_RADIUS as f32, fill);
    if focused {
        painter.rect_stroke(
            rect,
            xs::INPUT_RADIUS as f32,
            Stroke::new(1.0, c.divider),
            egui::StrokeKind::Inside,
        );
        let line = Rect::from_min_max(
            pos2(rect.left() + 1.0, rect.bottom() - 2.0),
            pos2(rect.right() - 1.0, rect.bottom()),
        );
        painter.rect_filled(
            line,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: xs::INPUT_RADIUS,
                se: xs::INPUT_RADIUS,
            },
            c.input_focus_line,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_address_bar(
    ui: &mut egui::Ui,
    rect: Rect,
    view: &mut TabView,
    tab_id: u64,
    c: &ExplorerColors,
    icon_cache: &IconCache,
    state: &mut NavRowState,
    action: &mut ItemViewerNavBarAction,
) {
    let edit_id = egui::Id::new(("sx_address_edit", tab_id));
    if state.focus_address && !view.breadcrumb_path_editing {
        view.breadcrumb_path_editing = true;
        view.breadcrumb_path_buffer = editable_path(&view.nav.current);
        view.breadcrumb_select_all_on_focus = true;
        view.breadcrumb_just_started_editing = false;
    }
    state.focus_address = false;

    let hovered = ui.rect_contains_pointer(rect);
    let painter = ui.painter_at(rect.expand(1.0));

    if view.breadcrumb_path_editing {
        input_fill(&painter, rect, c, hovered, true);
        if view.breadcrumb_select_all_on_focus {
            let mut st = egui::widgets::text_edit::TextEditState::load(ui.ctx(), edit_id)
                .unwrap_or_default();
            let end = egui::text::CCursor::new(view.breadcrumb_path_buffer.chars().count());
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                end,
            )));
            st.store(ui.ctx(), edit_id);
            view.breadcrumb_select_all_on_focus = false;
        }
        let inner = Rect::from_min_max(
            pos2(rect.left() + 10.0, rect.top() + 1.0),
            pos2(rect.right() - 10.0, rect.bottom() - 2.0),
        );
        let resp = ui.put(
            inner,
            egui::TextEdit::singleline(&mut view.breadcrumb_path_buffer)
                .id(edit_id)
                .frame(egui::Frame::NONE)
                .font(xs::address_font())
                .text_color(c.text)
                .vertical_align(egui::Align::Center)
                .desired_width(inner.width()),
        );
        if !view.breadcrumb_just_started_editing {
            resp.request_focus();
            view.breadcrumb_just_started_editing = true;
        } else if view.breadcrumb_path_error
            && !resp.has_focus()
            && !resp.lost_focus()
            && !message_is_open()
        {
            /* Back from the message about what was typed, to correct it. */
            resp.request_focus();
        }
        if resp.changed() {
            view.breadcrumb_path_error = false;
        }
        action.is_breadcrumb_path_edit_active = resp.has_focus();
        /* Taken away from the file list, which would open what is selected. */
        let (enter, escape) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
            )
        });
        let mut exit = false;
        let mut picked: Option<String> = None;
        /* Explorer's history dropdown: typed paths, filtered once the text changes. */
        let typed = view.breadcrumb_path_buffer.trim().to_string();
        let unchanged = typed.eq_ignore_ascii_case(&editable_path(&view.nav.current));
        let history: Vec<String> = address_history()
            .into_iter()
            .filter(|p| unchanged || p.to_lowercase().starts_with(&typed.to_lowercase()))
            .take(12)
            .collect();
        if !history.is_empty() {
            let row_h = 30.0;
            let list_rect = Rect::from_min_size(
                pos2(rect.left(), rect.bottom() + 2.0),
                vec2(rect.width(), history.len() as f32 * row_h + 8.0),
            );
            let pressed = ui.input(|i| i.pointer.primary_pressed());
            let pointer = ui.input(|i| i.pointer.interact_pos());
            egui::Area::new(egui::Id::new(("sx_address_history", tab_id)))
                .order(egui::Order::Foreground)
                .fixed_pos(list_rect.min)
                .show(ui.ctx(), |ui| {
                    let painter = ui.painter().clone();
                    painter.rect_filled(list_rect, 8.0, c.hover_on(c.nav_row));
                    painter.rect_stroke(
                        list_rect,
                        8.0,
                        Stroke::new(1.0, c.divider),
                        egui::StrokeKind::Inside,
                    );
                    ui.allocate_rect(list_rect, Sense::hover());
                    for (i, path) in history.iter().enumerate() {
                        let row = Rect::from_min_size(
                            pos2(
                                list_rect.left() + 4.0,
                                list_rect.top() + 4.0 + i as f32 * row_h,
                            ),
                            vec2(list_rect.width() - 8.0, row_h),
                        );
                        let over = pointer.is_some_and(|p| row.contains(p));
                        if over {
                            painter.rect_filled(row, 4.0, c.hover_on(c.hover_on(c.nav_row)));
                        }
                        paint_text(
                            &painter,
                            pos2(row.left() + 12.0, row.center().y),
                            Align2::LEFT_CENTER,
                            &elide(ui, path, row.width() - 24.0),
                            c.text,
                        );
                        /* Picked on press: the text box loses focus on the same click. */
                        if over && pressed {
                            picked = Some(path.clone());
                        }
                    }
                });
        }
        let enter = enter || picked.is_some();
        if let Some(path) = picked {
            view.breadcrumb_path_buffer = path;
        }
        if enter {
            let input = view
                .breadcrumb_path_buffer
                .trim()
                .trim_matches('"')
                .to_string();
            let lower = input.to_lowercase();
            if lower == "this pc" || lower == "computer" {
                action.nav_to = Some(PathBuf::from(MY_PC_PATH));
                exit = true;
            } else if lower == "home" && !view.nav.current.join(&input).exists() {
                action.nav_to = Some(PathBuf::from(MY_HOME_PATH));
                exit = true;
            } else if lower == "recycle bin" || lower == "shell:recyclebinfolder" {
                action.nav_to = Some(PathBuf::from(MY_RECYCLE_BIN_PATH));
                exit = true;
            } else {
                /* A relative path starts at the open folder, as in Explorer. */
                let url = crate::core::launch::path_of_url(&input);
                let is_file_url = url.is_some();
                let expanded =
                    url.unwrap_or_else(|| PathBuf::from(expand_environment_variables(&input)));
                let base = &view.nav.current;
                let expanded = if crate::core::launch::is_virtual_path(base) {
                    expanded
                } else {
                    clean_path(&base.join(expanded))
                };
                let command_dir = if crate::core::launch::is_virtual_path(base) {
                    dirs::home_dir().unwrap_or_else(|| PathBuf::from(FALLBACK_ROOT))
                } else {
                    base.clone()
                };
                let own_place = crate::core::launch::own_place_named(&input);
                if expanded.is_absolute() && expanded.exists() {
                    remember_address(&input);
                    if expanded.is_dir() {
                        action.nav_to = Some(expanded);
                    } else {
                        native_ops::open_file(&expanded);
                    }
                    exit = true;
                } else if let Some(place) = own_place {
                    remember_address(&input);
                    action.nav_to = Some(place);
                    exit = true;
                } else if !is_file_url && (input.contains("://") || input.starts_with("shell:")) {
                    // URLs and shell: commands go to Windows, like Explorer does.
                    native_ops::open_shell_place(&input);
                    exit = true;
                } else if native_ops::run_typed_command(&input, &command_dir) {
                    remember_address(&input);
                    exit = true;
                } else {
                    /* Enter took the focus away; without it editing would end unexplained. */
                    ui.memory_mut(|m| m.request_focus(edit_id));
                    view.breadcrumb_path_error = true;
                    view.breadcrumb_path_error_animation_time = ui.input(|i| i.time);
                    #[cfg(not(windows))]
                    crate::core::file_dialogs::tell(
                        "SExplorer",
                        format!(
                            "Can't find '{input}'. Check the spelling and try again. It is neither \
                             a file or folder nor a command that is installed."
                        ),
                    );
                }
            }
        } else if escape || (resp.lost_focus() && !message_is_open()) {
            exit = true;
        }
        if exit {
            view.breadcrumb_path_editing = false;
            view.breadcrumb_just_started_editing = false;
            view.breadcrumb_path_error = false;
            view.breadcrumb_path_buffer = editable_path(&view.nav.current);
            ui.memory_mut(|m| m.surrender_focus(edit_id));
        }
        if view.breadcrumb_path_error {
            painter.rect_stroke(
                rect,
                xs::INPUT_RADIUS as f32,
                Stroke::new(1.0, crate::gui::theme::error_color(ui.visuals().dark_mode)),
                egui::StrokeKind::Inside,
            );
        }
        return;
    }

    input_fill(&painter, rect, c, hovered, false);

    // Leading location icon.
    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.center().y - 8.0),
        vec2(16.0, 16.0),
    );
    let mut crumbs = build_crumbs(&view.nav.current);
    let is_home = view.nav.current == Path::new(MY_HOME_PATH);
    if view.nav.is_recycle_bin() {
        icon_image(
            &painter,
            icon_cache,
            &PathBuf::from(SHELL_RECYCLE_BIN),
            true,
            icon_rect,
        );
    } else if is_everything_page(&view.nav.current) {
        icon_image(&painter, icon_cache, &view.nav.current, true, icon_rect);
    } else {
        // Explorer draws a monochrome "This PC" or house glyph here.
        let place = if is_home { '\u{E80F}' } else { '\u{E7F4}' };
        paint_glyph(&painter, icon_rect, place, 16.0, c.command_icon);
    }

    if xs::full_path_shown() {
        let line = Rect::from_min_max(
            pos2(icon_rect.right() + 8.0, rect.top() + 4.0),
            pos2(rect.right() - ADDRESS_EDIT_ROOM, rect.bottom() - 4.0),
        );
        let end = draw_full_path(ui, line, &view.nav.current, tab_id, c, action);
        address_edit_area(ui, rect, end, view, tab_id);
        return;
    }

    // Fit crumbs: drop leading ones until they fit.
    /* Explorer's crumb chevrons are 20 px cells; the label between two sits in the middle
    of its own, which is what lights up under the pointer. */
    const CHEVRON_W: f32 = 20.0;
    const PAD: f32 = 11.0;
    let crumb_width = |label: &str| width_in(ui, label, xs::address_font());
    let mut widths: Vec<f32> = crumbs
        .iter()
        .map(|cr| crumb_width(&cr.label) + 2.0 * PAD)
        .collect();
    let avail = rect.right() - ADDRESS_EDIT_ROOM - (icon_rect.right() + 11.0);
    let mut first = 0usize;
    let total = |widths: &[f32]| widths.iter().map(|w| w + CHEVRON_W).sum::<f32>() + CHEVRON_W;
    while first + 1 < crumbs.len() && total(&widths[first..]) > avail {
        first += 1;
    }
    /* The open folder alone can be too long as well. */
    let last = crumbs.len().saturating_sub(1);
    let cut = first == last && !widths.is_empty() && total(&widths[last..]) > avail;
    if cut {
        let room = avail - 2.0 * CHEVRON_W - 2.0 * PAD;
        crumbs[last].label = shortened(&crumbs[last].label, room, crumb_width);
        widths[last] = crumb_width(&crumbs[last].label) + 2.0 * PAD;
    }

    let mut x = icon_rect.right() + 11.0;
    // Leading chevron: lists the hidden levels (or This PC's drives).
    let lead_chev = Rect::from_min_size(
        pos2(x, rect.top() + 4.0),
        vec2(CHEVRON_W, rect.height() - 8.0),
    );
    let lead_target = if first > 0 {
        crumbs[first - 1].path.clone()
    } else {
        PathBuf::from(MY_PC_PATH)
    };
    let lead_glyph = if first > 0 {
        '\u{E76B}'
    } else {
        glyph::CHEVRON_RIGHT
    };
    chevron_with_menu(
        ui,
        lead_chev,
        &lead_target,
        ("sx_crumb_lead", tab_id),
        lead_glyph,
        c,
        icon_cache,
        action,
        if first > 0 {
            Some(&crumbs[..first])
        } else {
            None
        },
    );
    x += CHEVRON_W;

    for i in first..crumbs.len() {
        let cr = &crumbs[i];
        let r = Rect::from_min_size(
            pos2(x, rect.top() + 4.0),
            vec2(widths[i], rect.height() - 8.0),
        );
        let resp = ui.interact(r, ui.id().with(("sx_crumb", tab_id, i)), Sense::click());
        button_fill(ui, &resp, r, c, c.input_surface);
        painter.text(
            pos2(r.left() + PAD, r.center().y - 1.0),
            Align2::LEFT_CENTER,
            &cr.label,
            xs::address_font(),
            c.text,
        );
        let resp = if cut {
            tooltip(resp, &cr.path.to_string_lossy())
        } else {
            resp
        };
        if resp.clicked() {
            action.nav_to = Some(cr.path.clone());
        }
        x += widths[i];
        /* Nothing lies below these, so there is nothing to list. */
        if is_home || is_everything_page(&cr.path) {
            continue;
        }
        let chev = Rect::from_min_size(
            pos2(x, rect.top() + 4.0),
            vec2(CHEVRON_W, rect.height() - 8.0),
        );
        chevron_with_menu(
            ui,
            chev,
            &cr.path,
            ("sx_crumb_chev", tab_id, i),
            glyph::CHEVRON_RIGHT,
            c,
            icon_cache,
            action,
            None,
        );
        x += CHEVRON_W;
    }

    address_edit_area(ui, rect, x, view, tab_id);
}

/* The path cut into its folders. Put together again the labels are the path itself. */
fn path_pieces(path: &Path) -> Vec<Crumb> {
    /* Everything or Home are no folders: their name is all there is to show. */
    if crate::core::launch::is_virtual_path(path) {
        return vec![Crumb {
            label: editable_path(path),
            path: path.to_path_buf(),
        }];
    }
    let mut levels: Vec<&Path> = path
        .ancestors()
        .filter(|level| !level.as_os_str().is_empty())
        .collect();
    levels.reverse();
    let texts: Vec<String> = levels
        .iter()
        .map(|level| {
            let text = level.to_string_lossy().into_owned();
            if *level == path || text.ends_with(std::path::is_separator) {
                text
            } else {
                format!("{text}{}", std::path::MAIN_SEPARATOR)
            }
        })
        .collect();
    levels
        .iter()
        .enumerate()
        .map(|(i, level)| Crumb {
            label: match i.checked_sub(1).map(|before| &texts[before]) {
                Some(before) => texts[i].strip_prefix(before).unwrap_or(&texts[i]).into(),
                None => texts[i].clone(),
            },
            path: level.to_path_buf(),
        })
        .collect()
}

/* The path as it is written, each folder in it a link. Returns where it ends. */
fn draw_full_path(
    ui: &egui::Ui,
    rect: Rect,
    path: &Path,
    tab_id: u64,
    c: &ExplorerColors,
    action: &mut ItemViewerNavBarAction,
) -> f32 {
    const CUT: &str = "\u{2026}";
    let width = |text: &str| width_in(ui, text, xs::address_font());
    let mut pieces = path_pieces(path);
    let mut widths: Vec<f32> = pieces.iter().map(|p| width(&p.label)).collect();
    /* The folder that is open matters most, so a path too long loses its start. */
    let cut = width(CUT);
    let mut first = 0;
    let shortened = widths.iter().sum::<f32>() > rect.width();
    if shortened {
        let mut room = rect.width() - cut;
        first = pieces.len() - 1;
        while first > 0 && widths[first] <= room {
            room -= widths[first];
            first -= 1;
        }
        pieces[first].label = end_that_fits(&pieces[first].label, room, width);
        widths[first] = width(&pieces[first].label);
    }
    let painter = ui.painter_at(rect);
    let mut x = rect.left();
    if shortened {
        let mark = pos2(x, rect.center().y - 1.0);
        painter.text(
            mark,
            Align2::LEFT_CENTER,
            CUT,
            xs::address_font(),
            c.text_secondary,
        );
        x += cut;
    }
    for (i, piece) in pieces.iter().enumerate().skip(first) {
        let r = Rect::from_min_max(
            pos2(x, rect.top()),
            pos2((x + widths[i]).min(rect.right()), rect.bottom()),
        );
        let resp = ui.interact(
            r,
            ui.id().with(("sx_path_piece", tab_id, i)),
            Sense::click(),
        );
        button_fill(ui, &resp, r, c, c.input_surface);
        painter.text(
            pos2(x, r.center().y - 1.0),
            Align2::LEFT_CENTER,
            &piece.label,
            xs::address_font(),
            c.text,
        );
        let resp = if shortened {
            tooltip(resp, &path.to_string_lossy())
        } else {
            resp
        };
        if resp.clicked() {
            action.nav_to = Some(piece.path.clone());
        }
        x = r.right();
    }
    x
}

/* What is left of the address bar after the path: a click there is for typing one. However
long the path is, this much is. */
const ADDRESS_EDIT_ROOM: f32 = 32.0;

fn address_edit_area(ui: &egui::Ui, rect: Rect, x: f32, view: &mut TabView, tab_id: u64) {
    let empty = Rect::from_min_max(pos2(x, rect.top()), rect.right_bottom());
    if empty.width() > 4.0 {
        let resp = ui.interact(
            empty,
            ui.id().with(("sx_addr_empty", tab_id)),
            Sense::click(),
        );
        if resp.clicked() {
            view.breadcrumb_path_editing = true;
            view.breadcrumb_path_buffer = editable_path(&view.nav.current);
            view.breadcrumb_select_all_on_focus = true;
            view.breadcrumb_just_started_editing = false;
        }
    }
}

pub(crate) fn editable_path(path: &Path) -> String {
    let s = path.to_string_lossy();
    if s == MY_PC_PATH {
        "This PC".to_string()
    } else if s == MY_RECYCLE_BIN_PATH {
        "Recycle Bin".to_string()
    } else if s == MY_HOME_PATH {
        "Home".to_string()
    } else if crate::core::launch::is_virtual_path(path) {
        shell_display_name(path)
    } else {
        s.to_string()
    }
}

/* A breadcrumb chevron; clicking it lists the subfolders of `parent`. */
#[allow(clippy::too_many_arguments)]
fn chevron_with_menu(
    ui: &mut egui::Ui,
    rect: Rect,
    parent: &Path,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    g: char,
    c: &ExplorerColors,
    icon_cache: &IconCache,
    action: &mut ItemViewerNavBarAction,
    hidden_levels: Option<&[Crumb]>,
) {
    let resp = ui.interact(rect, ui.id().with(id_salt), Sense::click());
    let popup_open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    button_fill(ui, &resp, rect, c, c.input_surface);
    let shown = if popup_open && g == glyph::CHEVRON_RIGHT {
        glyph::CHEVRON_DOWN
    } else {
        g
    };
    paint_glyph(ui.painter(), rect, shown, 10.0, c.text);

    egui::Popup::menu(&resp)
        .frame(menu_frame(c))
        .gap(4.0)
        .show(|ui| {
            let rows = match hidden_levels {
                Some(levels) => levels.iter().rev().cloned().collect(),
                None => while_open(ui, resp.id, || list_child_folders(parent)),
            };
            menu_body_within(ui, 220.0, 420.0, |ui| {
                for row in &rows {
                    let icon = icon_cache.get_small(&shell_path(&row.path), true);
                    if menu_icon_item(ui, c, icon, glyph::FOLDER_OPEN, &row.label) {
                        action.nav_to = Some(row.path.clone());
                        ui.close();
                    }
                }
            });
        });
}

/* What a menu lists, read when it opens and not again for every frame it is drawn in. */
fn while_open<T: Clone + Send + Sync + 'static>(
    ui: &egui::Ui,
    menu: egui::Id,
    read: impl FnOnce() -> Vec<T>,
) -> Vec<T> {
    let id = menu.with("sx_menu_list");
    let frame = ui.ctx().cumulative_frame_nr();
    let known = ui.ctx().data(|d| d.get_temp::<(u64, Vec<T>)>(id));
    let list = match known {
        Some((last, list)) if last + 1 >= frame => list,
        _ => read(),
    };
    ui.ctx()
        .data_mut(|d| d.insert_temp(id, (frame, list.clone())));
    list
}

/* A link to a folder counts as one, as it does in the file list. */
fn is_folder_entry(entry: &std::fs::DirEntry) -> bool {
    entry
        .file_type()
        .is_ok_and(|kind| kind.is_dir() || (kind.is_symlink() && entry.path().is_dir()))
}

/* Subfolders of a folder for the breadcrumb dropdown (drives for This PC). */
fn list_child_folders(parent: &Path) -> Vec<Crumb> {
    if parent.to_string_lossy() == MY_PC_PATH {
        return crate::core::drives::get_drive_infos()
            .into_iter()
            .map(|d| Crumb {
                label: shell_display_name(&d.path),
                path: d.path,
            })
            .collect();
    }
    let mut out: Vec<Crumb> = std::fs::read_dir(parent)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(is_folder_entry)
                .filter(|e| !native_ops::is_hidden_or_system(&e.path()))
                .map(|e| Crumb {
                    label: e.file_name().to_string_lossy().to_string(),
                    path: e.path(),
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_cached_key(|row| crate::core::utils::sorting::name_sort_key(&row.label));
    out.truncate(500);
    out
}

fn draw_search_box(
    ui: &mut egui::Ui,
    rect: Rect,
    view: &mut TabView,
    tab_id: u64,
    c: &ExplorerColors,
    state: &mut NavRowState,
) {
    let id = egui::Id::new(("sx_search", tab_id));
    let focused = ui.memory(|m| m.has_focus(id));
    let hovered = ui.rect_contains_pointer(rect);
    let painter = ui.painter_at(rect.expand(1.0));
    input_fill(&painter, rect, c, hovered, focused);

    let folder_name = shell_display_name(&view.nav.current);
    let hint = format!("Search {}", folder_name);
    let glyph_rect =
        Rect::from_center_size(pos2(rect.right() - 20.0, rect.center().y), vec2(20.0, 20.0));
    let inner = Rect::from_min_max(
        pos2(rect.left() + 15.0, rect.top() + 1.0),
        pos2(glyph_rect.left() - 4.0, rect.bottom() - 2.0),
    );

    let filter = &mut view.item_viewer_filter_state;
    let before = filter.query.clone();
    let resp = ui.put(
        inner,
        egui::TextEdit::singleline(&mut filter.query)
            .id(id)
            .frame(egui::Frame::NONE)
            .font(xs::address_font())
            .text_color(c.text)
            .hint_text(
                egui::RichText::new(elide(ui, &hint, inner.width() * 0.85))
                    .font(xs::address_font())
                    .color(c.text_secondary),
            )
            .vertical_align(egui::Align::Center)
            .desired_width(inner.width()),
    );
    if state.focus_search {
        resp.request_focus();
        state.focus_search = false;
    }
    if resp.lost_focus() {
        ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
    }
    if resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        filter.query.clear();
        filter.active = false;
        filter.dirty = true;
        ui.memory_mut(|m| m.surrender_focus(id));
    }
    if filter.query != before {
        filter.active = !filter.query.is_empty();
        filter.dirty = true;
        filter.last_input_time = ui.input(|i| i.time);
    }

    if !filter.query.is_empty() {
        // Clear button replaces the magnifier while searching.
        let resp = ui.interact(
            glyph_rect,
            ui.id().with(("sx_search_clear", tab_id)),
            Sense::click(),
        );
        button_fill(ui, &resp, glyph_rect, c, c.input_surface);
        paint_glyph(&painter, glyph_rect, glyph::CLOSE, 9.0, c.text_secondary);
        if resp.clicked() {
            filter.query.clear();
            filter.active = false;
            filter.dirty = true;
        }
    } else {
        paint_glyph(&painter, glyph_rect, glyph::SEARCH, 12.0, c.text);
    }
}

// ------------------------------------------------------------------
// Command bar
// ------------------------------------------------------------------

#[derive(Default)]
pub struct CommandBarOut {
    pub nav: ItemViewerNavBarAction,
    pub topbar: TopbarAction,
    pub item: Option<ItemViewerAction>,
    pub toggle_hidden: bool,
    pub toggle_pane: Option<SidePane>,
    pub toggle_compact: bool,
    pub set_display_mode: Option<ItemViewerDisplayMode>,
    pub set_icon_size: Option<crate::gui::windows::containers::structs::GalleryThumbnailSize>,
    pub set_group_by: Option<crate::gui::windows::containers::grouping::GroupBy>,
    pub open_terminal: bool,
    pub context_command: Option<ContextCommand>,
    pub share: Option<Vec<PathBuf>>,
}

/* The extra command bar buttons Explorer shows for what is selected or open. */
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextCommand {
    ExtractAll(PathBuf),
    SetBackground(PathBuf),
    RotateLeft(PathBuf),
    RotateRight(PathBuf),
    EmptyRecycleBin,
    RestoreAll,
    RestoreSelected,
}

impl ContextCommand {
    fn label(&self) -> &'static str {
        match self {
            ContextCommand::ExtractAll(_) => "Extract all",
            ContextCommand::SetBackground(_) => "Set as background",
            ContextCommand::RotateLeft(_) => "Rotate left",
            ContextCommand::RotateRight(_) => "Rotate right",
            ContextCommand::EmptyRecycleBin => "Empty Recycle Bin",
            ContextCommand::RestoreAll => "Restore all items",
            ContextCommand::RestoreSelected => "Restore the selected items",
        }
    }

    fn glyph(&self) -> char {
        match self {
            ContextCommand::ExtractAll(_) => glyph::EXTRACT_ALL,
            ContextCommand::SetBackground(_) => glyph::SET_BACKGROUND,
            ContextCommand::RotateLeft(_) => glyph::ROTATE_LEFT,
            ContextCommand::RotateRight(_) => glyph::ROTATE_RIGHT,
            ContextCommand::EmptyRecycleBin => glyph::DELETE,
            ContextCommand::RestoreAll | ContextCommand::RestoreSelected => glyph::RESTORE_ITEMS,
        }
    }
}

const WALLPAPER_IMAGE_EXTENSIONS: [&str; 8] =
    ["jpg", "jpeg", "jfif", "png", "bmp", "gif", "tif", "tiff"];

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| extensions.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

pub fn contextual_commands(
    current: &Path,
    is_recycle_bin: bool,
    selected: &[PathBuf],
    is_file: impl Fn(&Path) -> bool,
) -> Vec<ContextCommand> {
    if is_recycle_bin {
        let restore = if selected.is_empty() {
            ContextCommand::RestoreAll
        } else {
            ContextCommand::RestoreSelected
        };
        return vec![ContextCommand::EmptyRecycleBin, restore];
    }
    if let [only] = selected
        && is_file(only)
    {
        if has_extension(only, &["zip"]) {
            return vec![ContextCommand::ExtractAll(only.clone())];
        }
        if has_extension(only, &WALLPAPER_IMAGE_EXTENSIONS) {
            return vec![
                ContextCommand::SetBackground(only.clone()),
                ContextCommand::RotateLeft(only.clone()),
                ContextCommand::RotateRight(only.clone()),
            ];
        }
    }
    /* Inside a compressed folder Explorer offers to extract the whole archive. */
    current
        .ancestors()
        .find(|p| has_extension(p, &["zip"]) && is_file(p))
        .map(|zip| vec![ContextCommand::ExtractAll(zip.to_path_buf())])
        .unwrap_or_default()
}

/* The parts of a command bar button, from its left edge: the middle of the icon, the label,
and what follows it without and with a chevron. */
const BUTTON_ICON_X: f32 = 18.0;
const BUTTON_LABEL_X: f32 = 34.0;
const BUTTON_END: f32 = 14.0;
const BUTTON_CHEVRON_END: f32 = 23.0;
/* Between two buttons, and between a separator and the button before and after it. */
const BUTTON_GAP: f32 = 8.0;
const SEPARATOR_BEFORE: f32 = 6.0;
const SEPARATOR_AFTER: f32 = 8.0;
const COMMAND_ICONS: usize = 6;

/* Where everything in the command bar goes, measured from the bar's left edge. */
#[derive(Clone, Debug, PartialEq)]
struct CommandBarLayout {
    /* New, Sort and View show their names. */
    labels: bool,
    pane_label: bool,
    new: egui::Rangef,
    icons: [egui::Rangef; COMMAND_ICONS],
    sort: egui::Rangef,
    view: egui::Rangef,
    /* The extra buttons that fit; the others are rows in See more. */
    context: Vec<egui::Rangef>,
    more: egui::Rangef,
    pane: egui::Rangef,
    separators: Vec<f32>,
}

impl CommandBarLayout {
    fn place(
        width: f32,
        names: Option<[f32; 3]>,
        pane_name: Option<f32>,
        context: &[f32],
    ) -> CommandBarLayout {
        let icon = xs::ICON_BUTTON.x;
        let mut x = 9.0;
        let mut separators = Vec::new();
        let mut take = |width: f32, gap: f32| {
            let place = egui::Rangef::new(x, x + width);
            x += width + gap;
            place
        };
        let mut separator = |after: egui::Rangef| {
            separators.push(after.max + SEPARATOR_BEFORE);
            SEPARATOR_BEFORE + SEPARATOR_AFTER
        };
        let drop_down = |i: usize| match names {
            Some(names) => (BUTTON_LABEL_X + names[i] + BUTTON_CHEVRON_END).round(),
            None => BUTTON_LABEL_X + BUTTON_CHEVRON_END - 4.0,
        };
        let new = take(drop_down(0), 0.0);
        take(separator(new), 0.0);
        let icons = std::array::from_fn(|i| {
            let last = i + 1 == COMMAND_ICONS;
            take(icon, if last { 0.0 } else { 12.0 })
        });
        take(separator(icons[COMMAND_ICONS - 1]), 0.0);
        let sort = take(drop_down(1), BUTTON_GAP);
        let view = take(drop_down(2), 0.0);
        take(separator(view), 0.0);
        let context: Vec<egui::Rangef> = context
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let last = i + 1 == context.len();
                let width = (BUTTON_LABEL_X + name + BUTTON_END).round();
                take(width, if last { 0.0 } else { BUTTON_GAP })
            })
            .collect();
        if let Some(last) = context.last() {
            take(separator(*last), 0.0);
        }
        let more = take(icon, 0.0);
        let pane_width =
            pane_name.map_or(icon, |name| (BUTTON_LABEL_X + name + BUTTON_END).round());
        let right = width - 12.0;
        CommandBarLayout {
            labels: names.is_some(),
            pane_label: pane_name.is_some(),
            new,
            icons,
            sort,
            view,
            context,
            more,
            pane: egui::Rangef::new(right - pane_width, right),
            separators,
        }
    }

    /* In a narrower window the extra buttons move into See more one by one, then the pane
    button loses its name, and at last New, Sort and View do. */
    fn fit(width: f32, names: [f32; 3], pane_name: f32, context: &[f32]) -> CommandBarLayout {
        for (names, pane_name) in [
            (Some(names), Some(pane_name)),
            (Some(names), None),
            (None, None),
        ] {
            for shown in (0..=context.len()).rev() {
                let layout = Self::place(width, names, pane_name, &context[..shown]);
                if layout.more.max + BUTTON_GAP <= layout.pane.min {
                    return layout;
                }
            }
        }
        Self::place(width, None, None, &[])
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_command_bar(
    ui: &mut egui::Ui,
    rect: Rect,
    view: &TabView,
    c: &ExplorerColors,
    clipboard_has_files: bool,
    show_hidden: bool,
    side_pane: SidePane,
    compact: bool,
    dark_mode: bool,
    has_split: bool,
    icon_cache: Option<&IconCache>,
    hwnd: Option<crate::core::window_handle::HWND>,
) -> CommandBarOut {
    let mut out = CommandBarOut::default();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, c.content);
    painter.hline(
        rect.x_range(),
        rect.top() + 0.5,
        Stroke::new(1.0, c.divider),
    );
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, c.divider),
    );

    let is_recycle = view.nav.is_recycle_bin();
    let is_root = view.nav.is_root();
    let mut selected: Vec<PathBuf> = view.explorer_state.selected_paths.iter().cloned().collect();
    selected.sort();
    let has_sel = !selected.is_empty();
    let can_edit = has_sel && !is_recycle && !is_root;
    let can_paste = clipboard_has_files && !crate::core::launch::is_virtual_path(&view.nav.current);
    let can_share = can_edit
        && view
            .files
            .iter()
            .all(|f| !f.is_dir || !view.explorer_state.selected_paths.contains(&f.path));
    let cy = rect.center().y;
    /* The button at the right belongs to whichever pane was used last. */
    let (pane, pane_glyph, pane_label, pane_tip) = if side_pane.button_is_preview() {
        (
            SidePane::Preview,
            glyph::PREVIEW,
            "Preview",
            "Show or hide the preview pane (Alt+P)",
        )
    } else {
        (
            SidePane::Details,
            glyph::DETAILS_PANE,
            "Details",
            "Show or hide the details pane (Alt+Shift+P)",
        )
    };
    let commands = contextual_commands(&view.nav.current, is_recycle, &selected, |p| p.is_file());
    let context_names: Vec<f32> = commands
        .iter()
        .map(|command| text_width(ui, command.label()))
        .collect();
    let layout = CommandBarLayout::fit(
        rect.width(),
        ["New", "Sort", "View"].map(|name| text_width(ui, name)),
        text_width(ui, pane_label),
        &context_names,
    );
    let button = |x: egui::Rangef| {
        let half = xs::ICON_BUTTON.y * 0.5;
        Rect::from_x_y_ranges(
            egui::Rangef::new(rect.left() + x.min, rect.left() + x.max),
            egui::Rangef::new(cy - half, cy + half),
        )
    };
    for x in &layout.separators {
        vsep(&painter, rect.left() + x, cy, c);
    }

    // "New" dropdown
    let new_rect = button(layout.new);
    let new_enabled = !crate::core::launch::is_virtual_path(&view.nav.current);
    let new_resp = labeled_button(
        ui,
        new_rect,
        c,
        glyph::NEW,
        "New",
        layout.labels,
        true,
        new_enabled,
        ("sx_cmd_new",),
    );
    if new_enabled {
        egui::Popup::menu(&new_resp)
            .frame(menu_frame(c))
            .gap(4.0)
            .show(|ui| {
                menu_body(ui, 280.0, |ui| {
                    new_menu_items(ui, c, icon_cache, &view.nav.current, hwnd, &mut out.item);
                });
            });
    }

    // Cut / copy / paste / rename / share / delete
    let icons: [(char, bool, &str); COMMAND_ICONS] = [
        (glyph::CUT, can_edit, "Cut (Ctrl+X)"),
        (glyph::COPY, has_sel && !is_recycle, "Copy (Ctrl+C)"),
        (glyph::PASTE, can_paste, "Paste (Ctrl+V)"),
        (glyph::RENAME, can_edit, "Rename (F2)"),
        (glyph::SHARE, can_share, "Share"),
        (glyph::DELETE, has_sel && !is_root, "Delete (Delete)"),
    ];
    for (i, (g, enabled, tip)) in icons.into_iter().enumerate() {
        let r = button(layout.icons[i]);
        let resp = ui.interact(
            r,
            ui.id().with(("sx_cmd_icon", i)),
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let surface = if enabled {
            button_fill(ui, &resp, r, c, c.content)
        } else {
            c.content
        };
        paint_command_icon(&painter, r, g, c.command_tones(enabled), surface);
        let resp = tooltip(resp, tip);
        if enabled && resp.clicked() {
            match i {
                0 => out.nav.context_action = Some(ItemViewerContextAction::Cut(selected.clone())),
                1 => out.nav.context_action = Some(ItemViewerContextAction::Copy(selected.clone())),
                2 => out.nav.context_action = Some(ItemViewerContextAction::Paste),
                3 => out.item = selected.first().cloned().map(ItemViewerAction::StartEdit),
                4 => out.share = Some(selected.clone()),
                _ => {
                    let permanent = is_recycle || ui.input(|i| i.modifiers.shift);
                    out.nav.context_action = Some(ItemViewerContextAction::Delete {
                        paths: selected.clone(),
                        permanent,
                    });
                }
            }
        }
    }

    // Sort
    let sort_rect = button(layout.sort);
    let sort_resp = labeled_button(
        ui,
        sort_rect,
        c,
        glyph::SORT,
        "Sort",
        layout.labels,
        true,
        view.nav.current != Path::new(MY_HOME_PATH) && !is_everything_page(&view.nav.current),
        ("sx_cmd_sort",),
    );
    let group_by = crate::gui::windows::containers::grouping::group_by_for(&view.nav.current);
    egui::Popup::menu(&sort_resp)
        .frame(menu_frame(c))
        .gap(4.0)
        .show(|ui| {
            menu_body(ui, 220.0, |ui| {
                let current = view.sort_keys.first().map(|k| (k.column, k.ascending));
                /* Explorer lists the folder's main columns and moves the rest under More. */
                let mut sort_choice = |ui: &mut egui::Ui, label: &str, col: SortColumn| {
                    let selected = current.map(|(c0, _)| c0 == col).unwrap_or(false);
                    if menu_radio_item(ui, c, None, label, selected) && !selected {
                        out.item = Some(ItemViewerAction::Sort {
                            column: col,
                            additive: false,
                            remove: false,
                        });
                        ui.close();
                    }
                };
                sort_choice(ui, "Name", SortColumn::Name);
                sort_choice(ui, "Date modified", SortColumn::Modified);
                sort_choice(ui, "Type", SortColumn::Type);
                let more = menu_submenu_item(ui, c, None, "More");
                submenu(ui, &more, c, "sx_sort_more", |ui| {
                    sort_choice(ui, "Size", SortColumn::Size);
                    sort_choice(ui, "Date created", SortColumn::Created);
                });
                menu_separator(ui, c);
                let asc = current.map(|(_, a)| a).unwrap_or(true);
                for (label, want_asc) in [("Ascending", true), ("Descending", false)] {
                    if menu_radio_item(ui, c, None, label, asc == want_asc) {
                        if asc != want_asc
                            && let Some((col, _)) = current
                        {
                            out.item = Some(ItemViewerAction::Sort {
                                column: col,
                                additive: false,
                                remove: false,
                            });
                        }
                        ui.close();
                    }
                }
                menu_separator(ui, c);
                let sub = menu_submenu_item(ui, c, Some('\u{E8C4}'), "Group by");
                submenu(ui, &sub, c, "sx_sort_group_by", |ui| {
                    for (by, label) in crate::gui::windows::containers::grouping::GroupBy::MENU {
                        if by == crate::gui::windows::containers::grouping::GroupBy::None {
                            menu_separator(ui, c);
                        }
                        if menu_radio_item(ui, c, None, label, group_by == by) {
                            out.set_group_by = Some(by);
                            ui.close();
                        }
                    }
                });
            })
        });

    // View
    let view_rect = button(layout.view);
    let view_resp = labeled_button(
        ui,
        view_rect,
        c,
        glyph::VIEW_LINES,
        "View",
        layout.labels,
        true,
        true,
        ("sx_cmd_view",),
    );
    egui::Popup::menu(&view_resp)
        .frame(menu_frame(c))
        .gap(4.0)
        .show(|ui| {
            menu_body(ui, 240.0, |ui| {
                use crate::gui::windows::containers::structs::GalleryThumbnailSize as S;
                let is_details = view.display_mode == ItemViewerDisplayMode::Details;
                let size = view.gallery_state.thumbnail_size;
                let modes: [(Option<S>, char, &str); 8] = [
                    (Some(S::ExtraLarge), '\u{E739}', "Extra large icons"),
                    (Some(S::Medium), '\u{E739}', "Large icons"),
                    (Some(S::Small), '\u{E739}', "Medium icons"),
                    (Some(S::ExtraSmall), '\u{F0E2}', "Small icons"),
                    (Some(S::List), '\u{E8FD}', "List"),
                    (None, '\u{E292}', "Details"),
                    (Some(S::Tiles), '\u{E71D}', "Tiles"),
                    (Some(S::Content), '\u{E15C}', "Content"),
                ];
                for (mode, g, label) in modes {
                    let selected = match mode {
                        None => is_details,
                        Some(S::Medium) => !is_details && matches!(size, S::Medium | S::Large),
                        Some(m) => !is_details && size == m,
                    };
                    if menu_radio_item(ui, c, Some(g), label, selected) {
                        match mode {
                            None => out.set_display_mode = Some(ItemViewerDisplayMode::Details),
                            Some(m) => out.set_icon_size = Some(m),
                        }
                        ui.close();
                    }
                }
                menu_separator(ui, c);
                for (pane, g, label) in [
                    (SidePane::Details, glyph::DETAILS_PANE, "Details pane"),
                    (SidePane::Preview, glyph::PREVIEW, "Preview pane"),
                ] {
                    if menu_radio_item(ui, c, Some(g), label, side_pane == pane) {
                        out.toggle_pane = Some(pane);
                        ui.close();
                    }
                }
                menu_separator(ui, c);
                let sub = menu_submenu_item_marked(ui, c, Some('\u{E7B3}'), "Show");
                submenu(ui, &sub, c, "sx_view_show", |ui| {
                    if menu_item(ui, c, Some('\u{E73F}'), "Compact view", compact, true) {
                        out.toggle_compact = true;
                        ui.close();
                    }
                    if menu_item(ui, c, Some('\u{E7B3}'), "Hidden items", show_hidden, true) {
                        out.toggle_hidden = true;
                        ui.close();
                    }
                });
            })
        });

    /* The buttons for what is selected follow View; those without room are in See more. */
    let (shown, overflow) = commands.split_at(layout.context.len());
    for (i, (command, x)) in shown.iter().zip(&layout.context).enumerate() {
        let resp = labeled_button(
            ui,
            button(*x),
            c,
            command.glyph(),
            command.label(),
            true,
            false,
            true,
            ("sx_cmd_context", i),
        );
        if resp.clicked() {
            run_context_button(command, view, &selected, &mut out);
        }
    }

    // "..." See more
    let more_rect = button(layout.more);
    let more_resp = ui.interact(more_rect, ui.id().with("sx_cmd_more"), Sense::click());
    button_fill(ui, &more_resp, more_rect, c, c.content);
    /* Explorer's "See more" is three 4 px dots, 6 px apart. */
    for k in -1..=1 {
        painter.circle_filled(
            pos2(
                more_rect.center().x + k as f32 * 6.0,
                more_rect.center().y + 0.5,
            ),
            1.5,
            c.icon,
        );
    }
    let more_resp = tooltip(more_resp, "See more");
    egui::Popup::menu(&more_resp)
        .frame(menu_frame(c))
        .gap(4.0)
        .show(|ui| {
            menu_body(ui, 260.0, |ui| {
                for command in overflow {
                    if menu_item(ui, c, Some(command.glyph()), command.label(), false, true) {
                        run_context_button(command, view, &selected, &mut out);
                        ui.close();
                    }
                }
                if !overflow.is_empty() {
                    menu_separator(ui, c);
                }
                /* Explorer's See more: pin, then the selection commands. */
                let pin_targets: Vec<PathBuf> = if has_sel {
                    selected.iter().filter(|p| p.is_dir()).cloned().collect()
                } else if !is_root && !is_recycle {
                    vec![view.nav.current.clone()]
                } else {
                    Vec::new()
                };
                let all_pinned = !pin_targets.is_empty()
                    && pin_targets
                        .iter()
                        .all(|p| crate::core::quick_access::is_pinned(p));
                if menu_item(
                    ui,
                    c,
                    Some(glyph::PIN),
                    if all_pinned {
                        "Unpin from Quick access"
                    } else {
                        "Pin to Quick access"
                    },
                    false,
                    !pin_targets.is_empty(),
                ) {
                    out.nav.context_action = Some(ItemViewerContextAction::SetPinned(
                        pin_targets.clone(),
                        !all_pinned,
                    ));
                    ui.close();
                }
                menu_separator(ui, c);
                if menu_item(ui, c, Some('\u{E8B3}'), "Select all", false, !is_root) {
                    out.item = Some(ItemViewerAction::SelectAll);
                    ui.close();
                }
                if menu_item(ui, c, Some('\u{E8E6}'), "Select none", false, has_sel) {
                    out.item = Some(ItemViewerAction::DeselectAll);
                    ui.close();
                }
                if menu_item(ui, c, Some('\u{E746}'), "Invert selection", false, !is_root) {
                    out.item = Some(ItemViewerAction::InvertSelection);
                    ui.close();
                }
                menu_separator(ui, c);
                if menu_item(ui, c, Some('\u{E8C8}'), "Copy as path", false, has_sel) {
                    out.nav.context_action =
                        Some(ItemViewerContextAction::CopyPath(selected.clone()));
                    ui.close();
                }
                if menu_item(
                    ui,
                    c,
                    Some(glyph::TERMINAL),
                    "Open in Terminal",
                    false,
                    !is_recycle && !is_root,
                ) {
                    out.open_terminal = true;
                    ui.close();
                }
                #[cfg(not(windows))]
                if menu_item(ui, c, Some(glyph::SEARCH), "Search Everything", false, true) {
                    out.nav.nav_to = Some(PathBuf::from(EVERYTHING_PATH));
                    ui.close();
                }
                // The switch back to Windows: opens this location in the real File Explorer
                // (handy for screen recordings).
                if menu_item(
                    ui,
                    c,
                    Some('\u{EC50}'),
                    if cfg!(windows) {
                        "Open in File Explorer"
                    } else {
                        "Open in the default file manager"
                    },
                    false,
                    true,
                ) {
                    let target = if is_recycle {
                        format!("shell:{}", SHELL_RECYCLE_BIN)
                    } else if is_root {
                        format!("shell:{}", SHELL_THIS_PC)
                    } else {
                        view.nav.current.to_string_lossy().to_string()
                    };
                    native_ops::open_shell_place(&target);
                    ui.close();
                }
                if menu_item(ui, c, Some('\u{E8A9}'), "Split view", has_split, true) {
                    out.topbar.toggle_active_tab_split = true;
                    ui.close();
                }
                menu_separator(ui, c);
                if menu_item(ui, c, Some(glyph::PROPERTIES), "Properties", false, has_sel) {
                    out.nav.context_action =
                        Some(ItemViewerContextAction::Properties(selected.clone()));
                    ui.close();
                }
                if menu_item(
                    ui,
                    c,
                    Some('\u{E793}'),
                    if dark_mode { "Light mode" } else { "Dark mode" },
                    false,
                    true,
                ) {
                    out.topbar.toggle_theme = true;
                    ui.close();
                }
                if menu_item(ui, c, Some(glyph::SETTINGS), "Options", false, true) {
                    out.topbar.open_settings = true;
                    ui.close();
                }
                if menu_item(ui, c, Some('\u{E946}'), "About SExplorer", false, true) {
                    out.topbar.about = true;
                    ui.close();
                }
            })
        });

    let prev_resp = labeled_button(
        ui,
        button(layout.pane),
        c,
        pane_glyph,
        pane_label,
        layout.pane_label,
        false,
        true,
        ("sx_cmd_preview",),
    );
    if tooltip(prev_resp, pane_tip).clicked() {
        out.toggle_pane = Some(pane);
    }
    if ui.input(|i| i.modifiers.alt && i.key_pressed(egui::Key::P)) {
        out.toggle_pane = Some(if ui.input(|i| i.modifiers.shift) {
            SidePane::Details
        } else {
            SidePane::Preview
        });
    }
    use crate::gui::windows::containers::structs::GalleryThumbnailSize as S;
    let view_keys = [
        (egui::Key::Num1, Some(S::ExtraLarge)),
        (egui::Key::Num2, Some(S::Medium)),
        (egui::Key::Num3, Some(S::Small)),
        (egui::Key::Num4, Some(S::ExtraSmall)),
        (egui::Key::Num5, Some(S::List)),
        (egui::Key::Num6, None),
        (egui::Key::Num7, Some(S::Tiles)),
        (egui::Key::Num8, Some(S::Content)),
    ];
    let pressed = ui.input(|i| {
        if !(i.modifiers.ctrl && i.modifiers.shift) {
            return None;
        }
        view_keys
            .iter()
            .find(|(key, _)| i.events.iter().any(|event| is_digit_press(event, *key)))
            .map(|(_, size)| *size)
    });
    match pressed {
        Some(None) => out.set_display_mode = Some(ItemViewerDisplayMode::Details),
        Some(size) => out.set_icon_size = size,
        None => {}
    }
    out
}

/* With Shift held a digit key types a symbol on most keyboards, so the key's place counts. */
fn is_digit_press(event: &egui::Event, digit: egui::Key) -> bool {
    matches!(
        event,
        egui::Event::Key { key, physical_key, pressed: true, .. }
            if *key == digit || *physical_key == Some(digit)
    )
}

fn vsep(painter: &egui::Painter, x: f32, cy: f32, c: &ExplorerColors) {
    painter.vline(
        x.round() + 0.5,
        cy - 16.0..=cy + 16.0,
        Stroke::new(1.0, c.command_separator),
    );
}

fn run_context_button(
    command: &ContextCommand,
    view: &TabView,
    selected: &[PathBuf],
    out: &mut CommandBarOut,
) {
    match command {
        ContextCommand::RestoreAll => {
            let all = view.files.iter().map(|f| f.path.clone()).collect();
            out.nav.context_action = Some(ItemViewerContextAction::Restore(all));
        }
        ContextCommand::RestoreSelected => {
            out.nav.context_action = Some(ItemViewerContextAction::Restore(selected.to_vec()));
        }
        other => out.context_command = Some(other.clone()),
    }
}

/* The blue parts of Explorer's command bar icons, as fractions of the glyph square:
the plus of New, scissor handles, the front sheet, the pasted sheet, the "A" and its text
cursor, the share arrow and the reading pane. */
fn command_icon_accent(g: char) -> Vec<Rect> {
    let part =
        |x0: f32, y0: f32, x1: f32, y1: f32| vec![Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))];
    /* The bundled icons of the Linux version have shapes of their own. */
    if cfg!(not(windows)) {
        match g {
            glyph::COPY => return part(0.36, 0.0, 1.0, 0.7),
            glyph::RENAME => return part(0.36, 0.0, 0.64, 1.0),
            glyph::SHARE => {
                let (head, tail) = (part(0.38, 0.0, 1.0, 0.56), part(0.2, 0.2, 0.38, 0.72));
                return [head, tail].concat();
            }
            glyph::PREVIEW | glyph::DETAILS_PANE => return part(0.5, 0.0, 1.0, 1.0),
            _ => {}
        }
    }
    match g {
        glyph::NEW => part(0.24, 0.24, 0.76, 0.76),
        glyph::CUT => part(0.0, 0.56, 1.0, 1.0),
        glyph::COPY => part(0.34, 0.0, 1.0, 0.79),
        glyph::PASTE => part(0.42, 0.33, 1.0, 1.0),
        glyph::RENAME => [part(0.14, 0.24, 0.5, 0.76), part(0.48, 0.0, 0.81, 1.0)].concat(),
        glyph::PREVIEW | glyph::DETAILS_PANE => part(0.56, 0.0, 1.0, 1.0),
        glyph::SHARE => part(0.4, 0.0, 1.0, 0.6),
        glyph::SORT => part(0.5, 0.0, 1.0, 1.0),
        glyph::EXTRACT_ALL => part(0.45, 0.4, 1.0, 1.0),
        glyph::SET_BACKGROUND => part(0.1, 0.1, 0.62, 0.6),
        glyph::ROTATE_LEFT | glyph::ROTATE_RIGHT | glyph::RESTORE_ITEMS => part(0.0, 0.0, 1.0, 1.0),
        _ => Vec::new(),
    }
}

pub(crate) fn paint_command_icon(
    painter: &egui::Painter,
    rect: Rect,
    g: char,
    [base, accent]: [Color32; 2],
    surface: Color32,
) {
    let parts = command_icon_accent(g);
    paint_glyph_two_tone(painter, rect, g, 16.0, base, accent, surface, &parts);
}

#[allow(clippy::too_many_arguments)]
fn labeled_button(
    ui: &mut egui::Ui,
    rect: Rect,
    c: &ExplorerColors,
    g: char,
    label: &str,
    show_label: bool,
    dropdown: bool,
    enabled: bool,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
) -> egui::Response {
    let resp = ui.interact(
        rect,
        ui.id().with(id_salt),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let surface = if enabled {
        button_fill(ui, &resp, rect, c, c.content)
    } else {
        c.content
    };
    let color = if enabled { c.text } else { c.text_disabled };
    let painter = ui.painter();
    let cy = rect.center().y;
    let icon = pos2(rect.left() + BUTTON_ICON_X, cy);
    let icon_rect = Rect::from_center_size(icon, Vec2::splat(16.0));
    let tones = c.command_tones(enabled);
    if g == glyph::VIEW_LINES {
        /* Explorer's View button shows four plain lines, not a bulleted list. */
        for i in 0..4 {
            let y = (icon_rect.top() + 2.5 + i as f32 * 3.0).round() + 0.5;
            painter.hline(
                icon_rect.left() + 0.5..=icon_rect.right() - 0.5,
                y,
                Stroke::new(1.0, tones[0]),
            );
        }
    } else {
        paint_command_icon(painter, icon_rect, g, tones, surface);
    }
    if show_label {
        let at = pos2(rect.left() + BUTTON_LABEL_X, cy);
        paint_text(painter, at, Align2::LEFT_CENTER, label, color);
    }
    if dropdown {
        paint_glyph(
            painter,
            Rect::from_center_size(pos2(rect.right() - 14.0, cy), Vec2::splat(12.0)),
            glyph::CHEVRON_DOWN,
            8.0,
            color,
        );
    }
    if show_label {
        resp
    } else {
        tooltip(resp, label)
    }
}

// ------------------------------------------------------------------
// Navigation pane
// ------------------------------------------------------------------

#[derive(Default, Clone)]
pub struct NavPaneState {
    pub this_pc_expanded: bool,
    /* Drives and folders opened in the tree, with their subfolders read when opened. */
    pub expanded: std::collections::HashMap<PathBuf, Vec<(PathBuf, String)>>,
}

#[derive(Clone)]
enum NavToggle {
    ThisPc,
    Folder(PathBuf),
}

/* A folder's visible subfolders, sorted by name as Explorer's tree shows them. */
fn nav_subfolders(path: &Path) -> Vec<(PathBuf, String)> {
    let mut folders: Vec<(PathBuf, String)> = std::fs::read_dir(path)
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| {
                    is_folder_entry(entry) && !native_ops::is_hidden_or_system(&entry.path())
                })
                .map(|entry| {
                    (
                        entry.path(),
                        entry.file_name().to_string_lossy().to_string(),
                    )
                })
                .collect()
        })
        .unwrap_or_default();
    folders.sort_by_cached_key(|(_, name)| crate::core::utils::sorting::name_sort_key(name));
    folders
}

fn nav_expand_state(state: &NavPaneState, path: &Path) -> Option<bool> {
    match state.expanded.get(path) {
        Some(children) if children.is_empty() => None,
        Some(_) => Some(true),
        None => Some(false),
    }
}

fn push_nav_children(
    entries: &mut Vec<NavEntry<'_>>,
    state: &NavPaneState,
    parent: &Path,
    indent: u8,
) {
    let Some(children) = state.expanded.get(parent) else {
        return;
    };
    for (path, name) in children {
        entries.push(NavEntry::Item {
            label: name.clone(),
            path: path.clone(),
            icon_path: path.clone(),
            pinned: false,
            indent,
            expandable: nav_expand_state(state, path),
            toggle: Some(NavToggle::Folder(path.clone())),
            external: None,
        });
        if state.expanded.contains_key(path) && indent < 32 {
            push_nav_children(entries, state, path, indent + 1);
        }
    }
}

/* A drag in progress over the navigation pane: `sources` for a drag that started in
SExplorer, `hover_target` for one coming from another program. */
#[derive(Default)]
pub struct NavPaneDrag<'a> {
    pub sources: Option<&'a [PathBuf]>,
    pub hover_target: Option<&'a Path>,
}

/* What a drag inside SExplorer is over in the navigation pane, for its drag label. */
#[derive(Clone, Debug)]
pub enum NavDropHover {
    Folder(PathBuf),
    Pin,
}

/* Explorer accepts drops on real folders and drives, and pins folders dropped on Home. */
fn nav_drop_target(path: &Path, external: Option<&str>) -> bool {
    external.is_none() && !crate::core::launch::is_virtual_path(path) && path.is_dir()
}

/* Always in sight below the navigation pane, however long its list is, and laid out like
the rows of that list. */
fn draw_settings_button(ui: &mut egui::Ui, rect: Rect, c: &ExplorerColors) -> bool {
    ui.painter().hline(
        rect.left() + 11.0..=rect.right() - 9.0,
        rect.top() + 0.5,
        Stroke::new(1.0, c.nav_divider),
    );
    let density = xs::density();
    let row = Rect::from_min_max(pos2(rect.left(), rect.bottom() - density.nav_row), rect.max);
    let resp = ui.interact(row, ui.id().with("sx_nav_settings"), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(row, 0.0, c.hover);
    }
    let icon = nav_icon_rect(row, 0.0);
    paint_glyph(ui.painter(), icon, glyph::SETTINGS, 16.0, c.icon);
    let left = icon.right() + xs::NAV_LABEL_GAP;
    paint_text(
        ui.painter(),
        pos2(left, row.center().y),
        Align2::LEFT_CENTER,
        &elide(ui, "Settings", (row.right() - left - 4.0).max(0.0)),
        c.text,
    );
    focus_ring(ui, &resp, row, c);
    tooltip(resp, "Settings (Ctrl+,)").clicked()
}

fn nav_icon_rect(row: Rect, indent: f32) -> Rect {
    let left = row.left() + xs::density().nav_icon_x + indent;
    let size = xs::nav_icon_size(&crate::gui::theme::own_look_in_use());
    Rect::from_min_size(pos2(left, row.center().y - size / 2.0), Vec2::splat(size))
}

enum NavEntry<'a> {
    Item {
        label: String,
        path: PathBuf,
        icon_path: PathBuf,
        pinned: bool,
        indent: u8,
        expandable: Option<bool>,
        toggle: Option<NavToggle>,
        external: Option<&'a str>,
    },
    Divider,
}

#[allow(clippy::too_many_arguments)]
pub fn draw_nav_pane(
    ui: &mut egui::Ui,
    rect: Rect,
    c: &ExplorerColors,
    icon_cache: &IconCache,
    current: &Path,
    quick_access: &[QuickAccessItem],
    drives: &[DriveInfo],
    state: &mut NavPaneState,
    drag: NavPaneDrag,
    drop_targets: &mut crate::gui::dragdrop::DropTargets,
) -> SidebarAction {
    let mut action = SidebarAction::default();
    let density = xs::density();
    /* Explorer ends the pane with a 4 px divider; the rows and their scrollbar stay
    left of it. */
    let full = rect;
    let rect = Rect::from_min_max(full.min, pos2(full.right() - 4.0, full.bottom()));
    ui.painter_at(rect).rect_filled(rect, 0.0, c.content);
    let footer = Rect::from_min_max(
        pos2(
            rect.left(),
            rect.bottom() - density.nav_row - xs::NAV_FOOTER_GAP,
        ),
        rect.max,
    );
    action.open_settings = draw_settings_button(ui, footer, c);
    let rect = Rect::from_min_max(rect.min, footer.right_top());
    for (i, color) in c.nav_split.iter().enumerate() {
        let x = rect.right() + i as f32;
        ui.painter_at(full).rect_filled(
            Rect::from_min_max(pos2(x, full.top()), pos2(x + 1.0, full.bottom())),
            0.0,
            *color,
        );
    }
    let pointer = ui.ctx().pointer_hover_pos();
    let released = ui.input(|i| i.pointer.primary_released());
    let dragged_folders: Vec<PathBuf> = drag
        .sources
        .unwrap_or_default()
        .iter()
        .filter(|p| p.is_dir())
        .cloned()
        .collect();

    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from(FALLBACK_ROOT));
    let pictures = dirs::picture_dir().unwrap_or_else(|| home.join("Pictures"));
    let system_drive = if cfg!(windows) {
        std::env::var("SystemDrive")
            .unwrap_or_else(|_| "C:".into())
            .to_uppercase()
    } else {
        "/".to_string()
    };

    let mut entries: Vec<NavEntry> = vec![
        NavEntry::Item {
            label: "Home".into(),
            path: PathBuf::from(MY_HOME_PATH),
            icon_path: PathBuf::from(SHELL_HOME),
            pinned: false,
            indent: 0,
            expandable: None,
            toggle: None,
            external: None,
        },
        NavEntry::Item {
            label: "Gallery".into(),
            path: pictures,
            icon_path: PathBuf::from(SHELL_GALLERY),
            pinned: false,
            indent: 0,
            expandable: None,
            toggle: None,
            external: None,
        },
    ];
    #[cfg(not(windows))]
    entries.push(NavEntry::Item {
        label: "Everything".into(),
        path: PathBuf::from(EVERYTHING_PATH),
        icon_path: PathBuf::from(EVERYTHING_PATH),
        pinned: false,
        indent: 0,
        expandable: None,
        toggle: None,
        external: None,
    });
    entries.push(NavEntry::Divider);
    for qa in quick_access {
        let is_recycle = qa
            .path
            .to_string_lossy()
            .eq_ignore_ascii_case(SHELL_RECYCLE_BIN);
        let path = if is_recycle {
            PathBuf::from(MY_RECYCLE_BIN_PATH)
        } else {
            qa.path.clone()
        };
        entries.push(NavEntry::Item {
            label: qa.name.clone(),
            path,
            icon_path: qa.path.clone(),
            pinned: qa.pinned,
            indent: 0,
            expandable: None,
            toggle: None,
            external: None,
        });
    }
    if !quick_access.is_empty() {
        entries.push(NavEntry::Divider);
    }
    entries.push(NavEntry::Item {
        label: "This PC".into(),
        path: PathBuf::from(MY_PC_PATH),
        icon_path: PathBuf::from(SHELL_THIS_PC),
        pinned: false,
        indent: 0,
        expandable: Some(state.this_pc_expanded),
        toggle: Some(NavToggle::ThisPc),
        external: None,
    });
    for d in drives {
        let is_system = d
            .path
            .to_string_lossy()
            .to_uppercase()
            .starts_with(&system_drive);
        // Explorer lists the system drive only inside This PC; other drives also sit at the top level.
        if state.this_pc_expanded || !is_system {
            entries.push(NavEntry::Item {
                label: shell_display_name(&d.path),
                path: d.path.clone(),
                icon_path: d.path.clone(),
                pinned: false,
                indent: if state.this_pc_expanded { 1 } else { 0 },
                expandable: nav_expand_state(state, &d.path),
                toggle: Some(NavToggle::Folder(d.path.clone())),
                external: None,
            });
            push_nav_children(
                &mut entries,
                state,
                &d.path,
                if state.this_pc_expanded { 2 } else { 1 },
            );
        }
    }
    entries.push(NavEntry::Item {
        label: "Network".into(),
        path: PathBuf::from(NETWORK_PATH),
        icon_path: PathBuf::from(NETWORK_PATH),
        pinned: false,
        indent: 0,
        expandable: None,
        toggle: None,
        /* Windows shows it in its own File Explorer. */
        external: cfg!(windows).then_some(NETWORK_PATH),
    });

    let rows_height = density.nav_top + 8.0 + entries.len() as f32 * density.nav_row;
    let track = if rows_height > rect.height() {
        xs::NAV_SCROLLBAR_WIDTH
    } else {
        0.0
    };
    if track > 0.0 {
        ui.painter_at(full).rect_filled(
            Rect::from_min_max(pos2(rect.right() - track, full.top()), rect.right_bottom()),
            0.0,
            c.nav_track,
        );
    }

    let pane_hovered = ui.rect_contains_pointer(rect);
    let mut pending_toggle: Option<NavToggle> = None;
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect);
        egui::ScrollArea::vertical()
            .id_salt("sx_nav_pane")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(density.nav_top);
                ui.spacing_mut().item_spacing.y = 0.0;
                for (idx, entry) in entries.iter().enumerate() {
                    match entry {
                        NavEntry::Divider => {
                            /* A gap one row high; its line runs from 11 px in to 9 px before
                            the scrollbar strip or the pane divider. */
                            let (r, _) = ui.allocate_exact_size(
                                vec2(rect.width(), density.nav_row),
                                Sense::hover(),
                            );
                            ui.painter().hline(
                                rect.left() + 11.0..=rect.right() - track - 9.0,
                                r.top().round() + density.nav_divider_line,
                                Stroke::new(1.0, c.nav_divider),
                            );
                        }
                        NavEntry::Item {
                            label,
                            path,
                            icon_path,
                            pinned,
                            indent,
                            expandable,
                            toggle,
                            external,
                        } => {
                            let (r, resp) = ui.allocate_exact_size(
                                vec2(rect.width(), density.nav_row),
                                Sense::click(),
                            );
                            /* Explorer's tree highlights the whole row, edge to edge,
                            with square corners. */
                            let row = r;
                            let is_current = !path.as_os_str().is_empty()
                                && external.is_none()
                                && same_path(path, current)
                                && label.as_str() != "Gallery";
                            let accepts_drop = nav_drop_target(path, *external);
                            let pins_on_drop = same_path(path, Path::new(MY_HOME_PATH));
                            if accepts_drop {
                                drop_targets.nav_targets.push(
                                    crate::gui::dragdrop::DropTargetRegion {
                                        target: Some(path.clone()),
                                        rect: Some(row.intersect(rect)),
                                    },
                                );
                            }
                            let under_pointer =
                                pointer.is_some_and(|p| row.contains(p) && rect.contains(p));
                            let drop_hover = match drag.sources {
                                Some(_) => {
                                    under_pointer
                                        && (accepts_drop
                                            || (pins_on_drop && !dragged_folders.is_empty()))
                                }
                                None => drag
                                    .hover_target
                                    .is_some_and(|target| accepts_drop && same_path(target, path)),
                            };
                            if drop_hover && released {
                                if drag.sources.is_some() {
                                    if pins_on_drop {
                                        action.context = Some(ItemViewerContextAction::SetPinned(
                                            dragged_folders.clone(),
                                            true,
                                        ));
                                    } else {
                                        action.move_files_to_sidebar_dir = Some(path.clone());
                                    }
                                }
                            }
                            if drop_hover && drag.sources.is_some() {
                                action.drop_hover = Some(if pins_on_drop {
                                    NavDropHover::Pin
                                } else {
                                    NavDropHover::Folder(path.clone())
                                });
                            }
                            let painter = ui.painter();
                            if drop_hover {
                                painter.rect_filled(row, 0.0, c.nav_selected);
                            } else if is_current {
                                painter.rect_filled(
                                    row,
                                    0.0,
                                    if resp.hovered() {
                                        c.hover_on(c.nav_selected)
                                    } else {
                                        c.nav_selected
                                    },
                                );
                            } else if resp.hovered() {
                                painter.rect_filled(row, 0.0, c.hover);
                            }
                            focus_ring(ui, &resp, row.with_max_x(row.right() - track), c);
                            let indent_x = *indent as f32 * density.nav_indent;
                            if let Some(expanded) = expandable {
                                if pane_hovered || *expanded || density.nav_chevrons_always {
                                    let chev = Rect::from_center_size(
                                        pos2(
                                            r.left() + density.nav_chevron_x + indent_x,
                                            r.center().y,
                                        ),
                                        vec2(16.0, 16.0),
                                    );
                                    paint_glyph(
                                        painter,
                                        chev,
                                        if *expanded {
                                            glyph::CHEVRON_DOWN
                                        } else {
                                            glyph::CHEVRON_RIGHT
                                        },
                                        10.0,
                                        c.text_secondary,
                                    );
                                    let chev_resp = ui.interact(
                                        chev.expand(2.0),
                                        ui.id().with(("sx_nav_chev", idx)),
                                        Sense::click(),
                                    );
                                    if chev_resp.clicked() {
                                        pending_toggle = toggle.clone();
                                    }
                                }
                            }
                            let icon_rect = nav_icon_rect(row, indent_x);
                            icon_image(painter, icon_cache, icon_path, true, icon_rect);
                            let text_left = icon_rect.right() + xs::NAV_LABEL_GAP;
                            /* Explorer's pin is centred 8 px from the end of the row's free
                            width and labels run to 10 px before it. */
                            let text_right = if *pinned {
                                r.right() - track - 18.0
                            } else {
                                row.right() - track - 4.0
                            };
                            let text = elide(ui, label, (text_right - text_left).max(0.0));
                            paint_text(
                                painter,
                                pos2(text_left, r.center().y),
                                Align2::LEFT_CENTER,
                                &text,
                                c.text,
                            );
                            if *pinned {
                                let pin = Rect::from_center_size(
                                    pos2(r.right() - track - 8.0, r.center().y + 1.0),
                                    vec2(14.0, 14.0),
                                );
                                paint_pin(painter, pin, 10.0, c.nav_pin);
                            }

                            if resp.clicked() {
                                if let Some(target) = external {
                                    native_ops::open_shell_place(&format!("shell:{}", target));
                                } else {
                                    action.nav_to = Some(path.clone());
                                }
                            }
                            if resp.middle_clicked() && external.is_none() {
                                action.open_background_tab = Some(path.clone());
                            }
                            let resp =
                                resp.on_hover_text(if crate::core::launch::is_virtual_path(path) {
                                    shell_display_name(path)
                                } else {
                                    path.to_string_lossy().to_string()
                                });
                            if external.is_none() {
                                egui::Popup::context_menu(&resp)
                                    .frame(menu_frame(c))
                                    .show(|ui| {
                                        menu_body(ui, 260.0, |ui| {
                                            nav_context_menu(ui, c, path, *pinned, &mut action);
                                        });
                                    });
                            }
                        }
                    }
                }
                ui.add_space(8.0);
            });
    });

    match pending_toggle {
        Some(NavToggle::ThisPc) => state.this_pc_expanded = !state.this_pc_expanded,
        Some(NavToggle::Folder(path)) => {
            if state.expanded.remove(&path).is_none() {
                let children = nav_subfolders(&path);
                state.expanded.insert(path, children);
            }
        }
        None => {}
    }
    action
}

/* What a drop at the pointer would do, shown under Explorer's drag image. */
pub enum DragLabel {
    Move(String),
    Copy(String),
    Pin,
}

/* Explorer's drag image while a drag stays inside SExplorer: the first item's large icon,
the item count for several items, and the "Move to" / "Copy to" label under it. Once the
pointer leaves the window, the shell draws the same image itself. */
pub fn draw_file_drag_image(
    ctx: &egui::Context,
    c: &ExplorerColors,
    icon_cache: &IconCache,
    sources: &[PathBuf],
    label: Option<DragLabel>,
) {
    let (Some(pointer), Some(first)) = (ctx.pointer_hover_pos(), sources.first()) else {
        return;
    };
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("sx_drag_image"),
    ));
    let image = Rect::from_center_size(pointer - vec2(0.0, 24.0), vec2(96.0, 96.0));
    let icon_rect = Rect::from_center_size(image.center(), vec2(64.0, 64.0));
    let texture = icon_cache
        .get(first, first.is_dir())
        .or_else(|| icon_cache.get_small(first, first.is_dir()));
    if let Some(texture) = texture {
        painter.image(
            (&texture).into(),
            icon_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::from_white_alpha(200),
        );
    }
    if sources.len() > 1 {
        let count = sources.len().to_string();
        let galley = painter.layout_no_wrap(count, xs::text_font(), Color32::WHITE);
        let badge = Rect::from_min_size(
            pos2(icon_rect.right() - 8.0, icon_rect.top() - 6.0),
            vec2((galley.size().x + 10.0).max(20.0), 20.0),
        );
        painter.rect_filled(badge, 3.0, c.accent);
        painter.galley(badge.center() - galley.size() / 2.0, galley, Color32::WHITE);
    }
    let Some(label) = label else {
        ctx.set_cursor_icon(egui::CursorIcon::NoDrop);
        return;
    };
    let (icon, verb, place) = match label {
        DragLabel::Move(place) => (glyph::FORWARD, "Move to ", place),
        DragLabel::Copy(place) => (glyph::ADD, "Copy to ", place),
        DragLabel::Pin => (glyph::PIN, "Pin to ", "Quick access".to_string()),
    };
    let verb_galley = painter.layout_no_wrap(verb.to_string(), xs::text_font(), c.text);
    let place_galley = painter.layout_no_wrap(place, xs::text_font(), c.input_focus_line);
    let height = 24.0;
    let width = 8.0 + 16.0 + 6.0 + verb_galley.size().x + place_galley.size().x + 10.0;
    let tip = Rect::from_min_size(pointer + vec2(12.0, 20.0), vec2(width, height));
    painter.rect(
        tip,
        4.0,
        c.nav_row,
        Stroke::new(1.0, c.divider),
        egui::StrokeKind::Inside,
    );
    let glyph_rect = Rect::from_min_size(
        pos2(tip.left() + 8.0, tip.center().y - 8.0),
        vec2(16.0, 16.0),
    );
    paint_glyph(&painter, glyph_rect, icon, 12.0, c.input_focus_line);
    let text_x = glyph_rect.right() + 6.0;
    let verb_width = verb_galley.size().x;
    painter.galley(
        pos2(text_x, tip.center().y - verb_galley.size().y / 2.0),
        verb_galley,
        c.text,
    );
    painter.galley(
        pos2(
            text_x + verb_width,
            tip.center().y - place_galley.size().y / 2.0,
        ),
        place_galley,
        c.input_focus_line,
    );
}

fn open_elsewhere_items(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    path: &Path,
    action: &mut SidebarAction,
) {
    if menu_item(ui, c, Some(glyph::NEW_TAB), "Open in new tab", false, true) {
        action.open_new_tab = Some(path.to_path_buf());
        ui.close();
    }
    if menu_item(ui, c, Some('\u{E8A7}'), "Open in new window", false, true) {
        action.open_new_window = Some(path.to_path_buf());
        ui.close();
    }
}

/* The navigation pane's right-click menu, in Windows 11 Explorer's order. */
fn nav_context_menu(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    path: &Path,
    pinned: bool,
    action: &mut SidebarAction,
) {
    /* Home, This PC and the like are places without a folder behind them. */
    if crate::core::launch::is_virtual_path(path) {
        open_elsewhere_items(ui, c, path, action);
        if path == Path::new(MY_RECYCLE_BIN_PATH) {
            menu_separator(ui, c);
            let label = ContextCommand::EmptyRecycleBin.label();
            if menu_item(ui, c, Some(glyph::DELETE), label, false, true) {
                action.empty_recycle_bin = true;
                ui.close();
            }
        }
        return;
    }
    let is_folder = path.is_dir();
    let quick_row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 40.0));
    let copy_rect = Rect::from_min_size(quick_row.min + vec2(4.0, 4.0), vec2(32.0, 32.0));
    let copy_resp = ui.interact(copy_rect, ui.id().with("sx_nav_copy"), Sense::click());
    button_fill(ui, &copy_resp, copy_rect, c, c.content);
    paint_glyph(ui.painter(), copy_rect, glyph::COPY, 16.0, c.icon);
    ui.allocate_rect(quick_row, Sense::hover());
    if tooltip(copy_resp, "Copy (Ctrl+C)").clicked() {
        action.context = Some(ItemViewerContextAction::Copy(vec![path.to_path_buf()]));
        ui.close();
    }
    menu_separator(ui, c);
    open_elsewhere_items(ui, c, path, action);
    if menu_item(
        ui,
        c,
        Some(glyph::PIN),
        if pinned {
            "Unpin from Quick access"
        } else {
            "Pin to Quick access"
        },
        false,
        is_folder,
    ) {
        action.context = Some(ItemViewerContextAction::SetPinned(
            vec![path.to_path_buf()],
            !pinned,
        ));
        ui.close();
    }
    menu_separator(ui, c);
    if menu_item(ui, c, Some('\u{E8C8}'), "Copy as path", false, true) {
        action.context = Some(ItemViewerContextAction::CopyPath(vec![path.to_path_buf()]));
        ui.close();
    }
    if menu_item(ui, c, Some(glyph::PROPERTIES), "Properties", false, true) {
        action.context = Some(ItemViewerContextAction::Properties(vec![
            path.to_path_buf(),
        ]));
        ui.close();
    }
    draw_app_commands(
        ui,
        c,
        &[path.to_path_buf()],
        crate::core::app_commands::Place::Items,
    );
    if cfg!(not(windows)) {
        return;
    }
    menu_separator(ui, c);
    if menu_item(ui, c, Some('\u{E712}'), "Show more options", false, true) {
        action.show_more_options = Some(path.to_path_buf());
        ui.close();
    }
}

/* The file list's background menu, in Windows 11 Explorer's order. */
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_background_menu(
    ui: &mut egui::Ui,
    paste_enabled: bool,
    current_dir: &Path,
    icon_size: Option<crate::gui::windows::containers::structs::GalleryThumbnailSize>,
    sort: Option<(SortColumn, bool)>,
    icon_cache: Option<&IconCache>,
    hwnd: Option<crate::core::window_handle::HWND>,
    action: &mut Option<ItemViewerAction>,
) {
    let c = &xs::colors(ui.visuals().dark_mode);
    menu_body(ui, 260.0, |ui| {
        background_menu_rows(
            ui,
            c,
            paste_enabled,
            current_dir,
            icon_size,
            sort,
            icon_cache,
            hwnd,
            action,
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn background_menu_rows(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    paste_enabled: bool,
    current_dir: &Path,
    icon_size: Option<crate::gui::windows::containers::structs::GalleryThumbnailSize>,
    sort: Option<(SortColumn, bool)>,
    icon_cache: Option<&IconCache>,
    hwnd: Option<crate::core::window_handle::HWND>,
    action: &mut Option<ItemViewerAction>,
) {
    use crate::gui::windows::containers::grouping::{GroupBy, group_by_for};
    use crate::gui::windows::containers::structs::GalleryThumbnailSize as S;
    let view = menu_submenu_item(ui, c, Some(glyph::VIEW), "View");
    submenu(ui, &view, c, "sx_bg_view", |ui| {
        let modes: [(Option<S>, char, &str); 8] = [
            (Some(S::ExtraLarge), '\u{E739}', "Extra large icons"),
            (Some(S::Medium), '\u{E739}', "Large icons"),
            (Some(S::Small), '\u{E739}', "Medium icons"),
            (Some(S::ExtraSmall), '\u{F0E2}', "Small icons"),
            (Some(S::List), '\u{E8FD}', "List"),
            (None, '\u{E292}', "Details"),
            (Some(S::Tiles), '\u{E71D}', "Tiles"),
            (Some(S::Content), '\u{E15C}', "Content"),
        ];
        for (mode, g, label) in modes {
            let selected = match (mode, icon_size) {
                (None, None) => true,
                (Some(S::Medium), Some(S::Medium | S::Large)) => true,
                (Some(m), Some(cur)) => m == cur,
                _ => false,
            };
            if menu_radio_item(ui, c, Some(g), label, selected) {
                *action = Some(match mode {
                    None => ItemViewerAction::SetDisplayMode(ItemViewerDisplayMode::Details),
                    Some(m) => ItemViewerAction::SetIconSize(m),
                });
                ui.close();
            }
        }
    });
    let sort_row = menu_submenu_item(ui, c, Some(glyph::SORT), "Sort by");
    submenu(ui, &sort_row, c, "sx_bg_sort", |ui| {
        for (label, col) in [
            ("Name", SortColumn::Name),
            ("Date modified", SortColumn::Modified),
            ("Type", SortColumn::Type),
            ("Size", SortColumn::Size),
            ("Date created", SortColumn::Created),
        ] {
            let selected = sort.is_some_and(|(c0, _)| c0 == col);
            if menu_radio_item(ui, c, None, label, selected) {
                if !selected {
                    *action = Some(ItemViewerAction::Sort {
                        column: col,
                        additive: false,
                        remove: false,
                    });
                }
                ui.close();
            }
        }
        menu_separator(ui, c);
        let asc = sort.map(|(_, a)| a).unwrap_or(true);
        for (label, want_asc) in [("Ascending", true), ("Descending", false)] {
            if menu_radio_item(ui, c, None, label, asc == want_asc) {
                if asc != want_asc
                    && let Some((col, _)) = sort
                {
                    *action = Some(ItemViewerAction::Sort {
                        column: col,
                        additive: false,
                        remove: false,
                    });
                }
                ui.close();
            }
        }
    });
    let group_row = menu_submenu_item(ui, c, Some('\u{E8C4}'), "Group by");
    let current_group = group_by_for(current_dir);
    submenu(ui, &group_row, c, "sx_bg_group", |ui| {
        for (by, label) in GroupBy::MENU {
            if by == GroupBy::None {
                menu_separator(ui, c);
            }
            if menu_radio_item(ui, c, None, label, current_group == by) {
                *action = Some(ItemViewerAction::SetGroupBy(by));
                ui.close();
            }
        }
    });
    if menu_item(ui, c, Some(glyph::REFRESH), "Refresh", false, true) {
        *action = Some(ItemViewerAction::RefreshCurrentDirectory);
        ui.close();
    }
    menu_separator(ui, c);
    if menu_item(ui, c, Some(glyph::PASTE), "Paste", false, paste_enabled) {
        *action = Some(ItemViewerAction::Context(ItemViewerContextAction::Paste));
        ui.close();
    }
    menu_separator(ui, c);
    let new_row = menu_submenu_item(ui, c, Some(glyph::NEW), "New");
    submenu(ui, &new_row, c, "sx_bg_new", |ui| {
        new_menu_items(ui, c, icon_cache, current_dir, hwnd, action);
    });
    menu_separator(ui, c);
    if menu_item(ui, c, Some(glyph::PROPERTIES), "Properties", false, true) {
        *action = Some(ItemViewerAction::Context(
            ItemViewerContextAction::Properties(vec![current_dir.to_path_buf()]),
        ));
        ui.close();
    }
    menu_separator(ui, c);
    if menu_item(
        ui,
        c,
        Some(glyph::TERMINAL),
        "Open in Terminal",
        false,
        true,
    ) {
        *action = Some(ItemViewerAction::OpenTerminal);
        ui.close();
    }
    draw_app_commands(
        ui,
        c,
        &[current_dir.to_path_buf()],
        crate::core::app_commands::Place::FolderBackground,
    );
    if cfg!(not(windows)) {
        return;
    }
    menu_separator(ui, c);
    if menu_item(ui, c, Some('\u{E712}'), "Show more options", false, true) {
        *action = Some(ItemViewerAction::ShowFolderShellMenu(
            current_dir.to_path_buf(),
        ));
        ui.close();
    }
}

// ------------------------------------------------------------------
// Status bar
// ------------------------------------------------------------------

/* Explorer's own artwork, drawn pixel for pixel: a 16 px icon in a square. Explorer
moves it one pixel while its view is the active one; here it stays put on purpose. */
fn paint_view_toggle(
    painter: &egui::Painter,
    r: Rect,
    mode: ItemViewerDisplayMode,
    active: bool,
    hovered: bool,
    t: &xs::ViewToggleColors,
) {
    let frame = |fill: Color32, border: Color32| {
        painter.rect_filled(r, 0.0, border);
        painter.rect_filled(r.shrink(1.0), 0.0, fill);
    };
    if active {
        frame(t.selected_fill, t.selected_border);
    } else if hovered {
        let line = Stroke::new(1.0, t.hover_border);
        painter.rect_stroke(r, 0.0, line, egui::StrokeKind::Inside);
    }
    let origin = r.center() - Vec2::splat(8.0);
    if let Some([selected, plain]) = t.tile {
        let tile = Rect::from_min_size(origin, Vec2::splat(16.0));
        painter.rect_filled(tile, 2.0, if active { selected } else { plain });
    }
    let bar = |x: f32, y: f32, w: f32, h: f32, color: Color32| {
        let min = origin + vec2(x, y);
        painter.rect_filled(Rect::from_min_size(min, vec2(w, h)), 0.0, color);
    };
    if mode == ItemViewerDisplayMode::Details {
        for y in [3.0, 6.0, 9.0, 12.0] {
            bar(2.0, y, 12.0, 1.0, t.line);
        }
    } else {
        bar(2.0, 2.0, 12.0, 10.0, t.line);
        bar(3.0, 3.0, 10.0, 8.0, t.picture);
        bar(2.0, 13.0, 12.0, 1.0, t.line);
    }
}

pub fn draw_status_bar(
    ui: &mut egui::Ui,
    rect: Rect,
    view: &TabView,
    c: &ExplorerColors,
) -> Option<ItemViewerDisplayMode> {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, c.status_bar);
    let cy = rect.center().y;
    let fs = &view.item_viewer_filter_state;
    let is_home = view.nav.current == Path::new(MY_HOME_PATH);
    /* Collapsed groups hide items from the list but not from the count. */
    let count = if is_home {
        crate::core::quick_access::items(ui.ctx()).len()
            + crate::core::quick_access::recent_files(ui.ctx(), HOME_RECENT_LIMIT).len()
    } else if !fs.groups.is_empty() {
        fs.groups.iter().map(|g| g.total).sum()
    } else if fs.cached_indices.is_empty() && !fs.active {
        view.files.len()
    } else {
        fs.cached_indices.len()
    };
    let mut x = rect.left() + 15.0;
    let items = if count == 1 {
        "1 item".to_string()
    } else {
        format!("{} items", count)
    };
    paint_text(
        &painter,
        pos2(x, cy),
        Align2::LEFT_CENTER,
        &items,
        c.text_detail,
    );
    x += text_width(ui, &items) + 8.0;
    painter.vline(
        x.round() + 0.5,
        cy - 7.0..=cy + 7.0,
        Stroke::new(1.0, c.text_secondary),
    );
    x += 9.0;

    let selected = &view.explorer_state.selected_paths;
    if !selected.is_empty() {
        let label = if selected.len() == 1 {
            "1 item selected".to_string()
        } else {
            format!("{} items selected", selected.len())
        };
        paint_text(
            &painter,
            pos2(x, cy),
            Align2::LEFT_CENTER,
            &label,
            c.text_detail,
        );
        x += text_width(ui, &label) + 8.0;
        let files_only: Vec<u64> = view
            .files
            .iter()
            .filter(|f| selected.contains(&f.path))
            .map(|f| if f.is_dir { None } else { f.file_size })
            .collect::<Option<Vec<u64>>>()
            .unwrap_or_default();
        if !files_only.is_empty() {
            let total: u64 = files_only.iter().sum();
            let size = crate::core::utils::files::format_size(total);
            x += 4.0;
            paint_text(&painter, pos2(x, cy), Align2::LEFT_CENTER, &size, c.text);
            x += text_width(ui, &size) + 8.0;
        }
        painter.vline(
            x.round() + 0.5,
            cy - 7.0..=cy + 7.0,
            Stroke::new(1.0, c.text_secondary),
        );
        /* A search result can come from any folder below this one: say which. */
        if let (Some(search), Some(only), 1) =
            (&view.search, selected.iter().next(), selected.len())
            && let Some(below) = crate::core::search::location_below(only, &search.request.folder)
            && !below.as_os_str().is_empty()
        {
            let room = rect.right() - 60.0 - (x + 9.0);
            let place = elide(ui, &format!("In {}", below.display()), room);
            let at = pos2(x + 9.0, cy);
            paint_text(&painter, at, Align2::LEFT_CENTER, &place, c.text_detail);
        }
    }

    if is_home {
        return None;
    }

    // View toggles (right): Details, Large icons.
    let mut out = None;
    for (i, (mode, tip)) in [
        (
            ItemViewerDisplayMode::Details,
            "Display information about each item in the window. (Ctrl+Shift+6)",
        ),
        (
            ItemViewerDisplayMode::Gallery,
            "Display items by using large thumbnails. (Ctrl+Shift+2)",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let from_right = (2 - i) as f32 * (xs::VIEW_TOGGLE_SIZE + xs::VIEW_TOGGLE_GAP);
        let r = Rect::from_min_size(
            pos2(
                rect.right() - 12.0 + xs::VIEW_TOGGLE_GAP - from_right,
                cy - xs::VIEW_TOGGLE_SIZE * 0.5,
            ),
            Vec2::splat(xs::VIEW_TOGGLE_SIZE),
        );
        let resp = ui.interact(r, ui.id().with(("sx_status_view", i)), Sense::click());
        let active = view.display_mode == mode;
        focus_ring(ui, &resp, r.expand(1.0), c);
        paint_view_toggle(
            ui.painter(),
            r,
            mode,
            active,
            resp.hovered(),
            &c.view_toggle,
        );
        if tooltip(resp, tip).clicked() && !active {
            out = Some(mode);
        }
    }
    out
}

// ------------------------------------------------------------------
// This PC: "Devices and drives" tiles
// ------------------------------------------------------------------

/* File Explorer's This PC page: a "Devices and drives" group of drive tiles
(48 px icon, name, usage bar, "X free of Y"). */
/* Explorer's Home page: Quick access folders as tiles (name, location, pin),
then the Recent files list. */
/* Home's fixed layout, measured on Explorer from the content area's top left corner. */
const HOME_RECENT_LIMIT: usize = 20;
const HOME_HEADING_Y: f32 = 25.0;
const HOME_HEADING_X: f32 = 48.0;
const HOME_CHEVRON_X: f32 = 22.0;
const HOME_TILE_PITCH: Vec2 = vec2(284.0, 60.0);
const HOME_TILE_MIN_WIDTH: f32 = 200.0;
const HOME_TILES_LEFT: f32 = 72.0;
const HOME_HEADING_FONT: f32 = 14.0;

fn home_columns(width: f32) -> usize {
    let spare = HOME_TILE_PITCH.x - HOME_TILE_MIN_WIDTH;
    (((width - HOME_TILES_LEFT + spare) / HOME_TILE_PITCH.x).floor() as usize).max(1)
}

fn recent_location(file: &Path) -> String {
    let Some(parent) = file.parent() else {
        return String::new();
    };
    if known_folder_roots().iter().any(|r| parent.starts_with(r)) {
        build_crumbs(parent)
            .iter()
            .map(|crumb| crumb.label.as_str())
            .collect::<Vec<_>>()
            .join("\\")
    } else {
        parent.to_string_lossy().into_owned()
    }
}

pub fn draw_home_page(
    ui: &mut egui::Ui,
    rect: Rect,
    c: &ExplorerColors,
    icon_cache: &IconCache,
) -> Option<crate::gui::windows::containers::enums::ItemViewerAction> {
    ui.painter_at(rect).rect_filled(rect, 0.0, c.content);
    /* Tall enough for every tile and recent row; the scroll area clips it. */
    let density = xs::density();
    let tiles = crate::core::quick_access::items(ui.ctx()).len();
    let recents = crate::core::quick_access::recent_files(ui.ctx(), HOME_RECENT_LIMIT).len();
    let tile_rows = tiles.div_ceil(home_columns(rect.width())).max(1) as f32;
    let height = 78.5
        + tile_rows * HOME_TILE_PITCH.y
        + density.recent_first_row
        + recents as f32 * density.recent_row
        + 24.0;
    let mut action = None;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    egui::ScrollArea::vertical()
        .id_salt("sx_home_scroll")
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            let content = Rect::from_min_size(ui.max_rect().min, vec2(rect.width(), height));
            ui.allocate_rect(content, Sense::hover());
            action = draw_home_contents(ui, content, rect, c, icon_cache);
        });
    action
}

fn home_section_toggle(ui: &mut egui::Ui, heading: Rect, key: &str, c: &ExplorerColors) -> bool {
    let id = egui::Id::new(("sx_home_collapsed", key));
    let mut collapsed: bool = ui.ctx().data_mut(|d| d.get_temp(id)).unwrap_or(false);
    let resp = ui.interact(
        heading,
        ui.id().with(("sx_home_section", key)),
        Sense::click(),
    );
    if resp.clicked() {
        collapsed = !collapsed;
        ui.ctx().data_mut(|d| d.insert_temp(id, collapsed));
    }
    let chevron = Rect::from_center_size(
        pos2(heading.left() - 12.0 + HOME_CHEVRON_X, heading.center().y),
        Vec2::splat(12.0),
    );
    if resp.hovered() {
        ui.painter().rect_filled(heading, 4.0, c.hover);
    }
    paint_glyph(
        ui.painter(),
        chevron,
        if collapsed {
            glyph::CHEVRON_RIGHT
        } else {
            glyph::CHEVRON_DOWN
        },
        12.0,
        c.text,
    );
    collapsed
}

fn draw_home_contents(
    ui: &mut egui::Ui,
    rect: Rect,
    visible: Rect,
    c: &ExplorerColors,
    icon_cache: &IconCache,
) -> Option<crate::gui::windows::containers::enums::ItemViewerAction> {
    use crate::gui::windows::containers::enums::ItemViewerAction;
    let density = xs::density();
    let mut action = None;
    let painter = ui.painter_at(visible);
    let at = |x: f32, y: f32| pos2(rect.left() + x, rect.top() + y);
    let heading_font = egui::FontId::proportional(HOME_HEADING_FONT);
    let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

    let heading = Rect::from_min_size(at(12.0, HOME_HEADING_Y - 19.5), vec2(134.0, 38.0));
    let tiles_collapsed = home_section_toggle(ui, heading, "qa", c);
    /* Explorer's heading is semibold; drawing it twice half a pixel apart gives the
    bundled Segoe UI that weight. */
    for nudge in [0.0, 0.5] {
        painter.text(
            at(HOME_HEADING_X + nudge, HOME_HEADING_Y - 1.5),
            Align2::LEFT_CENTER,
            "Quick access",
            heading_font.clone(),
            c.text,
        );
    }

    let tiles = crate::core::quick_access::items(ui.ctx());
    let recent_y = if tiles_collapsed {
        HOME_HEADING_Y + 42.0
    } else {
        let cols = home_columns(rect.width());
        let onedrive = std::env::var_os("OneDrive").map(PathBuf::from);
        for (i, item) in tiles.iter().enumerate() {
            let origin = at(
                HOME_TILES_LEFT + (i % cols) as f32 * HOME_TILE_PITCH.x,
                (i / cols) as f32 * HOME_TILE_PITCH.y,
            );
            let tile = Rect::from_min_size(origin + vec2(0.0, 48.0), vec2(276.0, 56.0));
            let resp = ui.interact(tile, ui.id().with(("sx_home_tile", i)), Sense::click());
            if resp.hovered() {
                painter.rect_filled(tile, 4.0, c.hover);
            }
            if let Some(tex) = icon_cache.get(&item.path, true) {
                let icon = Rect::from_center_size(origin + vec2(32.0, 76.0), Vec2::splat(48.0));
                painter.image(tex.id(), icon, full_uv, Color32::WHITE);
            }
            let text_x = origin.x + 68.0;
            let text_room = (tile.right().min(rect.right()) - text_x - 8.0).max(0.0);
            paint_text(
                &painter,
                pos2(text_x, origin.y + 62.0),
                Align2::LEFT_CENTER,
                &elide(ui, &item.name, text_room),
                c.text,
            );
            let location = if onedrive
                .as_ref()
                .is_some_and(|root| item.path.starts_with(root))
            {
                item.path
                    .parent()
                    .map(shell_display_name)
                    .unwrap_or_default()
            } else {
                "Stored locally".to_string()
            };
            paint_text(
                &painter,
                pos2(text_x, origin.y + 78.0),
                Align2::LEFT_CENTER,
                &elide(ui, &location, text_room),
                c.text_secondary,
            );
            if item.pinned {
                let pin =
                    Rect::from_center_size(pos2(text_x + 8.5, origin.y + 92.5), Vec2::splat(12.0));
                paint_pin(&painter, pin, 10.0, c.nav_pin);
            }
            let resp = resp.on_hover_text(item.path.to_string_lossy());
            if crate::gui::explorer_style::double_clicked(&resp) {
                action = Some(ItemViewerAction::Open(item.path.clone()));
            }
            if resp.secondary_clicked() {
                action = Some(ItemViewerAction::ShowShellMenu(item.path.clone()));
            }
        }
        let rows = tiles.len().div_ceil(cols).max(1) as f32;
        78.5 + rows * HOME_TILE_PITCH.y
    };

    let heading = Rect::from_min_size(at(12.0, recent_y - 16.0), vec2(28.0, 32.0));
    let recent_collapsed = home_section_toggle(ui, heading, "recent", c);
    let pill = Rect::from_min_size(at(HOME_HEADING_X, recent_y - 15.5), vec2(90.0, 31.0));
    let on_pill = c.on_icon_accent();
    painter.rect_filled(pill, 15.5, c.icon_accent);
    paint_glyph(
        &painter,
        Rect::from_center_size(pos2(pill.left() + 19.0, pill.center().y), Vec2::splat(16.0)),
        '\u{E823}',
        16.0,
        on_pill,
    );
    painter.text(
        pos2(pill.left() + 35.0, pill.center().y - 1.5),
        Align2::LEFT_CENTER,
        "Recent",
        heading_font.clone(),
        on_pill,
    );
    if recent_collapsed {
        return action;
    }

    /* Columns share the width like Explorer's; its compact rows give the location a
    column of its own instead of a second line. */
    const NAME_X: f32 = 80.0;
    let room = (rect.width() - NAME_X).max(0.0);
    let (date_x, location_x) = if density.recent_two_lines {
        (NAME_X + room * 0.452, None)
    } else {
        (NAME_X + room * 0.357, Some(NAME_X + room * 0.564))
    };
    let columns = [
        (NAME_X, Some("Name")),
        (date_x, Some("Date accessed")),
        (
            location_x.unwrap_or_default(),
            location_x.map(|_| "File location"),
        ),
    ];
    for (x, label) in columns {
        if let Some(label) = label {
            painter.text(
                at(x, recent_y + 49.0),
                Align2::LEFT_CENTER,
                label,
                heading_font.clone(),
                c.text,
            );
        }
    }

    let recents = crate::core::quick_access::recent_files(ui.ctx(), HOME_RECENT_LIMIT);
    for (i, recent) in recents.iter().enumerate() {
        let y = recent_y + density.recent_first_row + i as f32 * density.recent_row;
        let row = Rect::from_min_max(
            at(HOME_TILES_LEFT - 4.0, y - density.recent_row * 0.5 + 1.0),
            pos2(
                rect.right() - 16.0,
                rect.top() + y + density.recent_row * 0.5 - 1.0,
            ),
        );
        let resp = ui.interact(row, ui.id().with(("sx_home_recent", i)), Sense::click());
        if resp.hovered() {
            painter.rect_filled(row, 4.0, c.hover);
        }
        if let Some(tex) = icon_cache.get(&recent.path, false) {
            let icon = Rect::from_center_size(
                at(density.recent_icon_x, y),
                Vec2::splat(density.recent_icon),
            );
            painter.image(tex.id(), icon, full_uv, Color32::WHITE);
        }
        let name = recent
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let name = crate::core::shell_settings::display_name(&name, &recent.path, false);
        let location = recent_location(&recent.path);
        let name_room = (date_x - density.recent_text_x - 12.0).max(0.0);
        let name_y = if density.recent_two_lines { y - 7.0 } else { y };
        paint_text(
            &painter,
            at(density.recent_text_x, name_y),
            Align2::LEFT_CENTER,
            &elide(ui, &name, name_room),
            c.text,
        );
        let (x, location_y, location_room) = match location_x {
            Some(x) => (x, y, (rect.width() - x - 24.0).max(0.0)),
            None => (density.recent_text_x, y + 9.0, name_room),
        };
        paint_text(
            &painter,
            at(x, location_y),
            Align2::LEFT_CENTER,
            &elide(ui, &location, location_room),
            c.text_secondary,
        );
        let accessed: chrono::DateTime<chrono::Local> = recent.accessed.into();
        paint_text(
            &painter,
            at(date_x, y),
            Align2::LEFT_CENTER,
            &accessed.format("%-m/%-d/%Y %-I:%M %p").to_string(),
            c.text_secondary,
        );
        let resp = resp.on_hover_text(recent.path.to_string_lossy());
        if crate::gui::explorer_style::double_clicked(&resp) {
            action = Some(ItemViewerAction::OpenWithDefault(vec![recent.path.clone()]));
        }
        if resp.secondary_clicked() {
            action = Some(ItemViewerAction::ShowShellMenu(recent.path.clone()));
        }
    }
    action
}

pub fn draw_this_pc_tiles(
    ui: &mut egui::Ui,
    rect: Rect,
    view: &mut crate::gui::windows::containers::structs::TabView,
    c: &ExplorerColors,
    icon_cache: &IconCache,
    hwnd: Option<HWND>,
) -> Option<crate::gui::windows::containers::enums::ItemViewerAction> {
    use crate::gui::windows::containers::enums::ItemViewerAction;
    let mut action = None;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, c.content);

    // Group header.
    let header_y = rect.top() + 17.0;
    let collapsed_id = egui::Id::new("sx_thispc_drives_collapsed");
    let mut collapsed: bool = ui
        .ctx()
        .data_mut(|d| d.get_temp(collapsed_id))
        .unwrap_or(false);
    let header_rect =
        Rect::from_min_size(pos2(rect.left() - 8.0, header_y - 12.0), vec2(150.0, 24.0));
    let header_resp = ui.interact(
        header_rect,
        ui.id().with("sx_thispc_header"),
        Sense::click(),
    );
    if header_resp.hovered() {
        painter.rect_filled(header_rect, 4.0, c.hover);
    }
    if header_resp.clicked() {
        collapsed = !collapsed;
        ui.ctx()
            .data_mut(|d| d.insert_temp(collapsed_id, collapsed));
    }
    /* Explorer hangs the arrow over the pane's left padding. */
    let mut arrow_painter = ui.painter().clone();
    arrow_painter.set_clip_rect(rect.expand2(vec2(8.0, 0.0)));
    paint_glyph(
        &arrow_painter,
        Rect::from_center_size(pos2(rect.left(), header_y), vec2(12.0, 12.0)),
        if collapsed {
            glyph::CHEVRON_RIGHT
        } else {
            glyph::CHEVRON_DOWN
        },
        12.0,
        c.text_secondary,
    );
    painter.text(
        pos2(rect.left() + 11.0, header_y),
        Align2::LEFT_CENTER,
        "Devices and drives",
        egui::FontId::proportional(15.0),
        c.group_heading,
    );
    if collapsed {
        return None;
    }

    const PITCH_X: f32 = 254.0;
    const TILE_H: f32 = 56.0;
    let cols = (((rect.width() - 20.0) / PITCH_X).floor() as usize).max(1);
    let accent = c.accent;
    let mut drives: Vec<_> = view
        .files
        .iter()
        .filter(|f| f.total_space.is_some() || f.is_dir)
        .cloned()
        .collect();
    drives.sort_by(|a, b| a.path.cmp(&b.path));
    let empty_click = ui.interact(rect, ui.id().with("sx_thispc_bg"), Sense::click());
    let mut any_tile_clicked = false;

    for (i, f) in drives.iter().enumerate() {
        let col = i % cols;
        let row = i / cols;
        let tile = Rect::from_min_size(
            pos2(
                rect.left() + 4.0 + col as f32 * PITCH_X,
                rect.top() + 36.0 + row as f32 * (TILE_H + 6.0),
            ),
            vec2(PITCH_X - 8.0, TILE_H),
        );
        let resp = ui.interact(tile, ui.id().with(("sx_drive_tile", i)), Sense::click());
        let selected = view.explorer_state.selected_paths.contains(&f.path);
        if selected {
            painter.rect_filled(tile, 4.0, c.row_selected);
        } else if resp.hovered() {
            painter.rect_filled(tile, 4.0, c.hover);
        }

        let icon_rect = Rect::from_min_size(
            pos2(tile.left() + 4.0, tile.center().y - 24.0),
            vec2(48.0, 48.0),
        );
        if let Some(tex) = icon_cache.get(&f.path, true) {
            painter.image(
                tex.id(),
                icon_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        let tx = tile.left() + 56.0;
        let name = shell_display_name(&f.path);
        painter.text(
            pos2(tx, tile.top() + 8.0),
            Align2::LEFT_CENTER,
            &name,
            xs::text_font(),
            c.text,
        );

        if let (Some(total), Some(free)) = (f.total_space, f.free_space) {
            let used = if total > 0 {
                1.0 - free as f32 / total as f32
            } else {
                0.0
            };
            let bar = Rect::from_min_size(pos2(tx - 1.0, tile.top() + 17.0), vec2(189.0, 13.0));
            painter.rect_filled(bar, 0.0, Color32::from_rgb(0xBC, 0xBC, 0xBC));
            let inner = bar.shrink(1.0);
            painter.rect_filled(inner, 0.0, Color32::from_rgb(0xE6, 0xE6, 0xE6));
            let fill = if used > 0.9 {
                Color32::from_rgb(0xC4, 0x2B, 0x1C)
            } else {
                accent
            };
            let mut filled = inner;
            filled.set_width((inner.width() * used.clamp(0.0, 1.0)).round());
            painter.rect_filled(filled, 0.0, fill);
            let text = format!(
                "{} free of {}",
                crate::core::utils::files::format_size(free),
                crate::core::utils::files::format_size(total)
            );
            painter.text(
                pos2(tx, tile.top() + 39.0),
                Align2::LEFT_CENTER,
                text,
                xs::text_font(),
                c.text_secondary,
            );
        }

        if resp.clicked() || resp.secondary_clicked() {
            any_tile_clicked = true;
            action = Some(ItemViewerAction::ReplaceSelection(f.path.clone()));
        }
        if crate::gui::explorer_style::double_clicked(&resp) {
            action = Some(ItemViewerAction::Open(f.path.clone()));
        }
        if resp.secondary_clicked() {
            if let Some(hwnd) = hwnd {
                if let Ok(menu) =
                    crate::gui::windows::shell_context_menu::ShellContextMenu::for_paths(
                        &[f.path.clone()],
                        hwnd,
                    )
                {
                    let _ = menu.show_native(hwnd);
                }
            }
        }
    }
    if empty_click.clicked() && !any_tile_clicked {
        view.explorer_state.selected_paths.clear();
    }
    action
}

/* A Group-by header in the file list: chevron and label, the whole row toggles
the group. Returns true when clicked. */
pub fn draw_group_header(
    ui: &mut egui::Ui,
    rect: Rect,
    label: &str,
    collapsed: bool,
    c: &ExplorerColors,
) -> bool {
    /* Explorer's header: a short hover band hugging the text, not the full row. The
    text sits 1 px below the centre of a full-height header, measured from the row's
    bottom so the shorter first header keeps it the same distance from its items. */
    let band = Rect::from_center_size(
        pos2(
            rect.center().x,
            rect.bottom() - xs::GROUP_HEADER_HEIGHT * 0.5 + 1.0,
        ),
        vec2(rect.width() - 4.0, xs::GROUP_HEADER_BAND_HEIGHT),
    );
    let resp = ui.interact(
        band,
        ui.id().with(("sx_group_header", label)),
        Sense::click(),
    );
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if resp.hovered() {
        painter.rect_filled(band, 4.0, c.hover);
    }
    let color = c.group_header_text();
    let chevron = if collapsed {
        glyph::CHEVRON_RIGHT
    } else {
        glyph::CHEVRON_DOWN
    };
    paint_glyph(
        &painter,
        Rect::from_center_size(pos2(band.left() + 8.0, band.center().y), Vec2::splat(12.0)),
        chevron,
        9.0,
        color,
    );
    painter.text(
        pos2(band.left() + 20.0, band.center().y),
        Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(xs::GROUP_HEADER_TEXT_SIZE),
        color,
    );
    resp.clicked()
}

#[cfg(test)]
#[path = "../../../../tests/unit/command_bar.rs"]
mod tests;
