/* The details pane (Alt+Shift+P), like File Explorer's: the selected item's picture, its
name and its facts. Every distance is measured on Explorer, from the pane's top left. */

use crate::core::fs::FileItem;
use crate::core::icons::IconCache;
use crate::core::shell_settings::{PerceivedKind, display_name, perceived_kind};
use crate::core::utils::files::{
    folder_type_name, format_size, get_file_type_name, picture_dimensions,
};
use crate::core::utils::thumbnails::ThumbnailService;
use crate::gui::explorer_style::{self as xs, ExplorerColors, glyph};
use crate::gui::windows::containers::explorer_chrome::{
    elide, paint_command_icon, shell_display_name, shell_path,
};
use crate::gui::windows::containers::structs::TabView;
use eframe::egui::{
    self, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2,
};
use std::collections::HashMap;
use std::path::PathBuf;

pub enum PaneAction {
    Share(PathBuf),
    Properties(PathBuf),
}

const DIVIDER: f32 = 3.0;
const MARGIN: f32 = 21.0;
const HEADER_HEIGHT: f32 = 220.0;
const PICTURE_BOX_HEIGHT: f32 = 200.0;
const HEADER_ICON: f32 = 96.0;
const HEADER_ICON_CENTER: f32 = 110.0;
const NAME_TOP: f32 = 244.0;
const NAME_ICON: f32 = 28.0;
const NAME_AFTER_ICON: f32 = 41.0;
const NAME_LINES: usize = 3;
const BUTTON_HEIGHT: f32 = 29.0;
const ROW_PITCH: f32 = 22.0;
const ROW_VALUE_LEFT: f32 = 90.0;
const HINT: &str = "Select a single file to get more information and share your cloud content.";
const WHOLE_IMAGE: Rect = Rect {
    min: pos2(0.0, 0.0),
    max: pos2(1.0, 1.0),
};

pub fn draw_details_pane(
    ui: &mut egui::Ui,
    rect: Rect,
    view: &TabView,
    pictures: &mut ThumbnailService,
    file_types: &mut HashMap<String, String>,
    c: &ExplorerColors,
    icon_cache: &IconCache,
) -> Option<PaneAction> {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, c.content);
    for (i, tone) in c.pane_split.into_iter().enumerate() {
        let x = rect.left() + i as f32 + 0.5;
        painter.vline(x, rect.y_range(), Stroke::new(1.0, tone));
    }
    pictures.pump_completed(ui.ctx());

    let selected = &view.explorer_state.selected_paths;
    let only = (selected.len() == 1)
        .then(|| view.files.iter().find(|f| selected.contains(&f.path)))
        .flatten();

    let mut action = None;
    let area = Rect::from_min_max(pos2(rect.left() + DIVIDER, rect.top()), rect.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
        ui.set_clip_rect(area);
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        egui::ScrollArea::vertical()
            .id_salt("sx_details_pane")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let top = ui.min_rect().min;
                let pane = Rect::from_min_size(top, vec2(area.width(), 0.0));
                let bottom = if let Some(file) = only {
                    draw_item(
                        ui,
                        pane,
                        file,
                        pictures,
                        file_types,
                        c,
                        icon_cache,
                        &mut action,
                    )
                } else {
                    draw_overview(ui, pane, view, selected.len(), pictures, c)
                };
                ui.allocate_space(vec2(pane.width(), bottom - top.y + 16.0));
            });
    });
    action
}

fn header_rect(pane: Rect) -> Rect {
    Rect::from_min_size(pane.min, vec2(pane.width(), HEADER_HEIGHT))
}

fn header_icon_rect(pane: Rect) -> Rect {
    Rect::from_center_size(
        pos2(pane.center().x, pane.top() + HEADER_ICON_CENTER),
        Vec2::splat(HEADER_ICON),
    )
}

fn draw_header(
    ui: &egui::Ui,
    pane: Rect,
    file: &FileItem,
    pictures: &mut ThumbnailService,
    c: &ExplorerColors,
) {
    let header = header_rect(pane);
    ui.painter().rect_filled(header, 0.0, c.pane_header);
    pictures.request(file);
    let Some(texture) = pictures.texture_for(ui.ctx(), file) else {
        return;
    };
    let size = texture.size_vec2();
    let room = if pictures.is_thumbnail(file) && !file.is_dir {
        Rect::from_center_size(header.center(), vec2(header.width(), PICTURE_BOX_HEIGHT))
    } else {
        header_icon_rect(pane)
    };
    let scale = (room.width() / size.x).min(room.height() / size.y);
    let shown = Rect::from_center_size(room.center(), size * scale);
    ui.painter()
        .image(texture.id(), shown, WHOLE_IMAGE, Color32::WHITE);
}

/* Paints the name in up to three lines and returns where it ends. */
fn draw_name(
    ui: &egui::Ui,
    at: egui::Pos2,
    width: f32,
    height: f32,
    name: &str,
    c: &ExplorerColors,
) -> f32 {
    let font = FontId::new(16.0, xs::semibold_family(ui.ctx()));
    let mut job = egui::text::LayoutJob::simple(name.to_owned(), font, c.text, width);
    job.wrap.max_rows = NAME_LINES;
    let text = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let height = height.max(text.size().y);
    let top = at.y + (height - text.size().y) / 2.0;
    ui.painter().galley(pos2(at.x, top), text, c.text);
    at.y + height
}

fn draw_overview(
    ui: &egui::Ui,
    pane: Rect,
    view: &TabView,
    selected: usize,
    pictures: &mut ThumbnailService,
    c: &ExplorerColors,
) -> f32 {
    let name = if selected == 0 {
        let folder = FileItem {
            path: shell_path(&view.nav.current).into_owned(),
            is_dir: true,
            ..Default::default()
        };
        draw_header(ui, pane, &folder, pictures, c);
        folder_title(&shell_display_name(&view.nav.current), view.files.len())
    } else {
        ui.painter()
            .rect_filled(header_rect(pane), 0.0, c.pane_header);
        paint_stack(ui.painter(), header_icon_rect(pane).min);
        format!("{selected} items selected")
    };
    let left = pane.left() + MARGIN;
    let width = pane.width() - 2.0 * MARGIN;
    let name_at = pos2(left, pane.top() + NAME_TOP);
    let card_top = draw_name(ui, name_at, width, 24.0, &name, c) + 16.0;

    let hint = ui.painter().layout(
        HINT.to_owned(),
        FontId::proportional(14.0),
        c.text,
        width - 54.0,
    );
    let card = Rect::from_min_size(pos2(left, card_top), vec2(width, hint.size().y + 26.0));
    ui.painter().rect_stroke(
        card,
        4.0,
        Stroke::new(1.0, c.pane_button_border[0]),
        StrokeKind::Inside,
    );
    xs::paint_glyph(
        ui.painter(),
        Rect::from_center_size(pos2(left + 20.5, card.center().y), Vec2::splat(16.0)),
        glyph::INFO_FILLED,
        16.0,
        c.text_detail,
    );
    let hint_at = pos2(
        left + NAME_AFTER_ICON,
        card.center().y - hint.size().y / 2.0,
    );
    ui.painter().galley(hint_at, hint, c.text);
    card.bottom()
}

#[allow(clippy::too_many_arguments)]
fn draw_item(
    ui: &mut egui::Ui,
    pane: Rect,
    file: &FileItem,
    pictures: &mut ThumbnailService,
    file_types: &mut HashMap<String, String>,
    c: &ExplorerColors,
    icon_cache: &IconCache,
    action: &mut Option<PaneAction>,
) -> f32 {
    draw_header(ui, pane, file, pictures, c);
    let left = pane.left() + MARGIN;
    let right = pane.right() - MARGIN;
    let name = display_name(&file.name, &file.path, file.is_dir);
    let in_recycle_bin = file.recycle_bin_pidl.is_some();

    let mut y = pane.top() + NAME_TOP;
    if file.is_dir {
        y = draw_name(ui, pos2(left, y), right - left, 24.0, &name, c) + 16.0;
    } else {
        let icon = Rect::from_min_size(pos2(left, y), Vec2::splat(NAME_ICON));
        let pixels = (NAME_ICON * ui.ctx().pixels_per_point()).round() as u32;
        let texture = (perceived_kind(&file.path) == PerceivedKind::Image)
            .then(|| icon_cache.picture_icon(&file.path, pixels))
            .flatten()
            .or_else(|| icon_cache.get(&file.path, false));
        if let Some(texture) = texture {
            ui.painter()
                .image((&texture).into(), icon, WHOLE_IMAGE, Color32::WHITE);
        }
        let name_at = pos2(left + NAME_AFTER_ICON, y);
        y = draw_name(ui, name_at, right - name_at.x, NAME_ICON, &name, c) + 16.0;
        if !in_recycle_bin {
            if pane_button(ui, pos2(left, y), 78.0, glyph::SHARE, "Share", c) {
                *action = Some(PaneAction::Share(file.path.clone()));
            }
            y += BUTTON_HEIGHT + 32.0;
        }
    }

    ui.painter().text(
        pos2(left, y + 8.0),
        Align2::LEFT_CENTER,
        "Details",
        FontId::new(xs::TEXT_SIZE, xs::semibold_family(ui.ctx())),
        c.text,
    );
    y += 28.0;
    for (label, value) in facts(ui.ctx(), file, file_types) {
        let middle = y + 9.0;
        let write = |x: f32, align: Align2, text: &str| {
            ui.painter()
                .text(pos2(x, middle), align, text, xs::text_font(), c.text_detail)
        };
        write(left, Align2::LEFT_CENTER, label);
        let shown = elide(ui, &value, right - left - ROW_VALUE_LEFT);
        let drawn = write(right, Align2::RIGHT_CENTER, &shown);
        if shown != value {
            ui.interact(drawn, ui.id().with(("sx_fact", label)), Sense::hover())
                .on_hover_text(value);
        }
        y += ROW_PITCH;
    }
    y += 13.0;
    if !in_recycle_bin {
        if pane_button(ui, pos2(left, y), 102.0, glyph::WRENCH, "Properties", c) {
            *action = Some(PaneAction::Properties(file.path.clone()));
        }
        y += BUTTON_HEIGHT;
    }
    y
}

fn facts(
    ctx: &egui::Context,
    file: &FileItem,
    file_types: &mut HashMap<String, String>,
) -> Vec<(&'static str, String)> {
    if let Some(total) = file.total_space {
        return vec![
            ("Space free", format_size(file.free_space.unwrap_or(0))),
            ("Total size", format_size(total)),
        ];
    }
    let mut facts = Vec::new();
    if file.is_dir {
        facts.push(("Type", folder_type_name().to_owned()));
    } else {
        let extension = file
            .path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let kind = get_file_type_name(&extension, file_types).to_owned();
        facts.push(("Type", kind));
        if let Some(size) = file.file_size {
            facts.push(("Size", format_size(size)));
        }
    }
    let folder = file
        .original_directory
        .clone()
        .or_else(|| Some(file.path.parent()?.display().to_string()));
    if let Some(folder) = folder {
        facts.push(("File location", folder));
    }
    if let Some(modified) = &file.modified_time {
        facts.push(("Date modified", modified.clone()));
    }
    if !file.is_dir
        && perceived_kind(&file.path) == PerceivedKind::Image
        && let Some(dimensions) = picture_dimensions(ctx, &file.path, file.modified_time_raw)
    {
        facts.push(("Dimensions", dimensions));
    }
    facts
}

fn pane_button(
    ui: &mut egui::Ui,
    at: egui::Pos2,
    width: f32,
    icon: char,
    label: &str,
    c: &ExplorerColors,
) -> bool {
    let rect = Rect::from_min_size(at, vec2(width, BUTTON_HEIGHT));
    let response = ui.interact(
        rect,
        ui.id().with(("sx_pane_button", label)),
        Sense::click(),
    );
    let fill = if response.hovered() {
        c.hover_on(c.pane_button)
    } else {
        c.pane_button
    };
    let [edge, bottom] = c.pane_button_border;
    let painter = ui.painter();
    painter.rect(rect, 4.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    painter.hline(
        rect.left() + 3.0..=rect.right() - 3.0,
        rect.bottom() - 0.5,
        Stroke::new(1.0, bottom),
    );
    let icon_rect = Rect::from_min_size(rect.min + vec2(12.0, 6.0), Vec2::splat(16.0));
    paint_command_icon(painter, icon_rect, icon, c.command_tones(true), fill);
    painter.text(
        pos2(rect.left() + 36.0, rect.center().y - 0.5),
        Align2::LEFT_CENTER,
        label,
        xs::text_font(),
        c.text,
    );
    response.clicked()
}

/* Explorer's picture for several selected items: three blue sheets. */
fn paint_stack(painter: &egui::Painter, at: egui::Pos2) {
    for offset in [vec2(21.0, 0.0), vec2(15.0, 6.0), vec2(9.0, 12.0)] {
        paint_sheet(painter, Rect::from_min_size(at + offset, vec2(66.0, 84.0)));
    }
}

fn paint_sheet(painter: &egui::Painter, sheet: Rect) {
    const CORNER: f32 = 3.0;
    let (light, dark) = xs::SHEET_COLORS;
    let shadow = Stroke::new(1.0, Color32::from_black_alpha(0x28));
    painter.vline(
        sheet.right() + 0.5,
        sheet.top() + CORNER..=sheet.bottom() - CORNER,
        shadow,
    );

    let tone = |p: egui::Pos2| {
        let along = (p - sheet.min).dot(sheet.size()) / sheet.size().length_sq();
        light.lerp_to_gamma(dark, along.clamp(0.0, 1.0))
    };
    let inner = sheet.shrink(CORNER);
    let corners = [
        inner.right_bottom(),
        inner.left_bottom(),
        inner.left_top(),
        inner.right_top(),
    ];
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(sheet.center(), tone(sheet.center()));
    const STEPS: usize = 4;
    for (quarter, corner) in corners.into_iter().enumerate() {
        for step in 0..=STEPS {
            let turn = (quarter as f32 + step as f32 / STEPS as f32) * std::f32::consts::FRAC_PI_2;
            let point = corner + CORNER * Vec2::angled(turn);
            mesh.colored_vertex(point, tone(point));
        }
    }
    let count = mesh.vertices.len() as u32 - 1;
    for i in 0..count {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % count);
    }
    painter.add(mesh);
    let shine = Stroke::new(1.0, Color32::from_white_alpha(0x40));
    painter.hline(inner.left()..=inner.right(), sheet.top() + 0.5, shine);
}

fn folder_title(name: &str, items: usize) -> String {
    let unit = if items == 1 { "item" } else { "items" };
    format!("{name} ({items} {unit})")
}

#[cfg(test)]
#[path = "../../../../tests/unit/explorer_details.rs"]
mod tests;
