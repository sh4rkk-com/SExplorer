/* File Explorer's icon views (Extra large, Large, Medium and Small icons, List,
Tiles, Content). Items are laid out in rows, broken into Group-by groups, and
only the rows in view are drawn. Interaction (selection, drag, rename, menus)
uses the same helpers as the Details view. */

use crate::core::drives::is_raw_physical_drive_path;
use crate::core::fs::FileItem;
use crate::core::i18n::I18n;
use crate::core::icons::IconCache;
use crate::core::utils::files::{folder_type_name, format_size, get_file_type_name};
use crate::core::utils::thumbnails::ThumbnailService;
use crate::core::window_handle::HWND;
use crate::gui::explorer_style::{self as xs, ExplorerColors};
use crate::gui::theme::ThemePalette;
use crate::gui::windows::containers::box_select;
use crate::gui::windows::containers::enums::ItemViewerAction;
use crate::gui::windows::containers::explorer_chrome::draw_group_header;
use crate::gui::windows::containers::grouping::GroupSpan;
use crate::gui::windows::containers::itemviewer_helper::{
    double_click_action, draw_background_context_menu, draw_empty_item_viewer_area,
    handle_context_menu_actions, handle_editing_file_name, handle_keyboard_navigation,
    handle_row_click, note_name_click, scroll_to_show, take_wanted_selection,
};
use crate::gui::windows::containers::structs::{
    DragState, ExplorerState, GalleryState, GalleryThumbnailSize, RenameState,
};
use crate::gui::windows::structs::{SettingsWindow, ThemeCustomizer};
use eframe::egui;
use egui::containers::{Popup, PopupCloseBehavior};
use egui::{Color32, FontFamily, FontId, Pos2, Rect, Vec2, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

const LINE_HEIGHT: f32 = 16.0;
const LEFT_MARGIN: f32 = 10.0;
const TOP_MARGIN: f32 = 2.0;
const MAX_LABEL_LINES: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Flow {
    /* Icon above a centered label (Extra large, Large, Medium icons). */
    Grid,
    /* Icon beside the label, rows of fixed-width cells (Small icons, Tiles). */
    Cells,
    /* Small icons filling columns top to bottom (List). */
    Columns,
    /* One full-width row per item with details at the right (Content). */
    Rows,
}

#[derive(Clone, Copy, Debug)]
struct Metrics {
    flow: Flow,
    icon: f32,
    tile_w: f32,
    pitch_x: f32,
    base_h: f32,
    gap_y: f32,
}

fn metrics(size: GalleryThumbnailSize, avail_w: f32) -> Metrics {
    use GalleryThumbnailSize as S;
    match size {
        S::ExtraLarge => Metrics {
            flow: Flow::Grid,
            icon: 256.0,
            tile_w: 265.0,
            pitch_x: 272.0,
            base_h: 0.0,
            gap_y: 2.0,
        },
        S::Medium | S::Large => Metrics {
            flow: Flow::Grid,
            icon: 96.0,
            tile_w: 105.0,
            pitch_x: 112.0,
            base_h: 0.0,
            gap_y: 2.0,
        },
        S::Small => Metrics {
            flow: Flow::Grid,
            icon: 48.0,
            tile_w: 76.0,
            pitch_x: 83.0,
            base_h: 0.0,
            gap_y: 2.0,
        },
        S::ExtraSmall => Metrics {
            flow: Flow::Cells,
            icon: 16.0,
            tile_w: 220.0,
            pitch_x: 222.0,
            base_h: 22.0,
            gap_y: 0.0,
        },
        S::List => Metrics {
            flow: Flow::Columns,
            icon: 16.0,
            tile_w: 220.0,
            pitch_x: 222.0,
            base_h: 22.0,
            gap_y: 0.0,
        },
        S::Tiles => Metrics {
            flow: Flow::Cells,
            icon: 48.0,
            tile_w: 254.0,
            pitch_x: 262.0,
            base_h: 58.0,
            gap_y: 4.0,
        },
        S::Content => {
            let w = (avail_w - LEFT_MARGIN * 2.0).max(300.0);
            Metrics {
                flow: Flow::Rows,
                icon: 32.0,
                tile_w: w,
                pitch_x: w,
                base_h: 56.0,
                gap_y: 0.0,
            }
        }
    }
}

/* One laid-out band of the view: a group header, or a row of items. */
#[derive(Clone, Debug)]
enum Band {
    Header { group: usize },
    Items { start: usize, count: usize },
}

#[derive(Clone, Debug, Default)]
struct Layout {
    signature: u64,
    bands: Vec<(f32, f32, Band)>,
    height: f32,
    columns: usize,
    /* Per visible position: (band index, column). */
    position_band: Vec<(usize, usize)>,
}

/* How many lines each name takes under its icon. Laying out every name of a big folder takes
long, so names that surely fit on one line are only added up, and the counts are kept while
the window is resized, which changes the rows but not the width of a name. */
#[derive(Default)]
struct LabelLines {
    list: u64,
    width: f32,
    font_size: f32,
    lines: Vec<u8>,
}

fn label_lines(
    ctx: &egui::Context,
    files: &[FileItem],
    indices: &[usize],
    width: f32,
    font: &FontId,
) -> Vec<u8> {
    /* Below this share of the width a name surely fits, whatever rounding adds to it. */
    const SURELY_FITS: f32 = 0.95;
    ctx.fonts_mut(|fonts| {
        indices
            .iter()
            .map(|&i| {
                let name = shown_name(&files[i]);
                let along: f32 = name.chars().map(|c| fonts.glyph_width(font, c)).sum();
                if along < width * SURELY_FITS {
                    return 1;
                }
                let job = label_job(name, font, Color32::WHITE, width);
                fonts.layout_job(job).rows.len().max(1) as u8
            })
            .collect()
    })
}

fn shown_name(file: &FileItem) -> String {
    crate::core::shell_settings::display_name(&file.name, &file.path, file.is_dir)
}

fn label_job(name: String, font: &FontId, color: Color32, width: f32) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::simple(name, font.clone(), color, width);
    job.halign = egui::Align::Center;
    job.wrap.max_rows = MAX_LABEL_LINES;
    job
}

fn build_layout(
    count: usize,
    lines: &[u8],
    groups: &[GroupSpan],
    m: &Metrics,
    avail_w: f32,
    viewport_h: f32,
    signature: u64,
) -> Layout {
    let columns = match m.flow {
        Flow::Rows => 1,
        Flow::Columns if groups.is_empty() => {
            ((viewport_h - TOP_MARGIN) / m.base_h).floor().max(1.0) as usize
        }
        /* Grouped List: groups stack vertically, each a block of short columns. */
        Flow::Columns => 8,
        _ => (((avail_w - LEFT_MARGIN * 2.0) + (m.pitch_x - m.tile_w)) / m.pitch_x)
            .floor()
            .max(1.0) as usize,
    };
    let mut layout = Layout {
        signature,
        columns,
        position_band: vec![(0, 0); count],
        ..Default::default()
    };
    let mut y = TOP_MARGIN;

    let push_items = |layout: &mut Layout, y: &mut f32, start: usize, len: usize| {
        if m.flow == Flow::Columns {
            /* List: a single band; items run down the columns. */
            if len == 0 {
                return;
            }
            let band = layout.bands.len();
            for p in start..start + len {
                layout.position_band[p] = (band, (p - start) / columns);
            }
            /* A group shorter than the view takes only the rows it fills. */
            let h = len.min(columns) as f32 * m.base_h;
            layout
                .bands
                .push((*y, h, Band::Items { start, count: len }));
            *y += h;
            return;
        }
        let mut row_start = start;
        while row_start < start + len {
            let count = columns.min(start + len - row_start);
            let h = match m.flow {
                Flow::Grid => {
                    let lines = lines
                        .iter()
                        .skip(row_start)
                        .take(count)
                        .max()
                        .copied()
                        .unwrap_or(1);
                    4.0 + m.icon + 2.0 + lines as f32 * LINE_HEIGHT
                }
                _ => m.base_h,
            };
            let band = layout.bands.len();
            for (col, p) in (row_start..row_start + count).enumerate() {
                layout.position_band[p] = (band, col);
            }
            layout.bands.push((
                *y,
                h,
                Band::Items {
                    start: row_start,
                    count,
                },
            ));
            *y += h + m.gap_y;
            row_start += count;
        }
    };

    if groups.is_empty() {
        push_items(&mut layout, &mut y, 0, count);
    } else {
        for (g, span) in groups.iter().enumerate() {
            layout
                .bands
                .push((y, xs::GROUP_HEADER_HEIGHT, Band::Header { group: g }));
            y += xs::GROUP_HEADER_HEIGHT;
            push_items(&mut layout, &mut y, span.start, span.len);
            y += 4.0;
        }
    }
    layout.height = y + 8.0;
    layout
}

fn item_rect(layout: &Layout, m: &Metrics, origin: Pos2, pos: usize) -> Rect {
    let (band, col) = layout.position_band[pos];
    let (y, h, ref kind) = layout.bands[band];
    match (m.flow, kind) {
        (Flow::Columns, Band::Items { start, .. }) => {
            let row = (pos - start) % layout.columns;
            Rect::from_min_size(
                origin
                    + vec2(
                        LEFT_MARGIN + col as f32 * m.pitch_x,
                        y + row as f32 * m.base_h,
                    ),
                vec2(m.tile_w, m.base_h),
            )
        }
        _ => Rect::from_min_size(
            origin + vec2(LEFT_MARGIN + col as f32 * m.pitch_x, y),
            vec2(m.tile_w, h),
        ),
    }
}

/* The first row of a group, or of the whole view, brings along what stands above it. */
fn with_header_above(layout: &Layout, pos: usize, span: egui::Rangef) -> egui::Rangef {
    let above = layout.position_band[pos].0.checked_sub(1);
    match above.and_then(|band| layout.bands.get(band)) {
        None => egui::Rangef::new(0.0, span.max),
        Some((y, _, Band::Header { .. })) => egui::Rangef::new(*y, span.max),
        _ => span,
    }
}

/* Where a key leads from the item at `from`: sideways by one item, up and down to the row
above or below, also across a group's header. The List view runs down its columns instead. */
fn grid_step(layout: &Layout, flow: Flow, page: f32, key: egui::Key, from: usize) -> Option<usize> {
    use egui::Key;
    let last = layout.position_band.len().checked_sub(1)?;
    let &(band, column) = layout.position_band.get(from)?;
    let &(top, _, Band::Items { start, count }) = layout.bands.get(band)? else {
        return None;
    };
    let row = |band: usize| match layout.bands.get(band) {
        Some(&(y, _, Band::Items { start, count })) => Some((y, start, count)),
        _ => None,
    };
    let above = || (0..band).rev().find_map(row);
    let below = || (band + 1..layout.bands.len()).find_map(row);
    let beside = |(_, start, count): (f32, usize, usize)| start + column.min(count - 1);
    match key {
        Key::Home => Some(0),
        Key::End => Some(last),
        Key::ArrowUp if flow == Flow::Columns => Some(from.saturating_sub(1)),
        Key::ArrowDown if flow == Flow::Columns => Some((from + 1).min(last)),
        Key::ArrowLeft if flow == Flow::Columns => Some(
            from.checked_sub(layout.columns)
                .filter(|&to| to >= start)
                .unwrap_or(from),
        ),
        Key::ArrowRight if flow == Flow::Columns => {
            let end = start + count - 1;
            let last_column = (count - 1) / layout.columns;
            Some(if column < last_column {
                (from + layout.columns).min(end)
            } else {
                from
            })
        }
        Key::ArrowLeft if flow != Flow::Rows => Some(from.saturating_sub(1)),
        Key::ArrowRight if flow != Flow::Rows => Some((from + 1).min(last)),
        Key::ArrowUp => Some(above().map_or(from, beside)),
        Key::ArrowDown => Some(below().map_or(from, beside)),
        /* The List's pages lie beside each other, as many columns as the view shows. */
        Key::PageUp if flow == Flow::Columns => {
            Some(from.saturating_sub(layout.columns * (page as usize).max(1)))
        }
        Key::PageDown if flow == Flow::Columns => {
            Some((from + layout.columns * (page as usize).max(1)).min(last))
        }
        Key::PageUp => {
            let furthest = (0..band).filter_map(row).find(|(y, ..)| *y >= top - page);
            Some(furthest.or_else(above).map_or(from, beside))
        }
        Key::PageDown => {
            let furthest = (band + 1..layout.bands.len())
                .rev()
                .filter_map(row)
                .find(|(y, ..)| *y <= top + page);
            Some(furthest.or_else(below).map_or(from, beside))
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn draw_gallery_view(
    ui: &mut egui::Ui,
    i18n: &I18n,
    files: &[FileItem],
    filtered_indices: &[usize],
    groups: &[GroupSpan],
    generation: u64,
    toggle_group: &mut Option<String>,
    explorer_state: &mut ExplorerState,
    rename_state: &mut Option<RenameState>,
    drag_state: &mut DragState,
    thumbnail_service: &mut ThumbnailService,
    gallery_state: &mut GalleryState,
    file_type_cache: &mut HashMap<String, String>,
    paste_enabled: bool,
    clipboard_set: &HashSet<PathBuf>,
    is_cut_mode: bool,
    icon_cache: &IconCache,
    palette: &ThemePalette,
    external_drag_to_internal_hover: &mut bool,
    drag_active: bool,
    native_drag_active: bool,
    drag_hover_target: Option<PathBuf>,
    hovered_drop_target_out: &mut Option<PathBuf>,
    hovered_drop_target_rect_out: &mut Option<egui::Rect>,
    _theme_customizer_window: &mut ThemeCustomizer,
    settings_window: &mut SettingsWindow,
    hwnd: Option<HWND>,
    sort: Option<(crate::gui::utils::SortColumn, bool)>,
    loading: Option<bool>,
    modal_input_blocked: bool,
    is_focused: bool,
    takes_keys: bool,
    active_tab_id: u64,
    current_dir: PathBuf,
) -> Option<ItemViewerAction> {
    thumbnail_service.pump_completed(ui.ctx());
    let mut action: Option<ItemViewerAction> = None;

    if filtered_indices.is_empty() && groups.is_empty() {
        return draw_empty_item_viewer_area(
            ui,
            i18n,
            palette,
            paste_enabled,
            false,
            false,
            &current_dir,
            drag_state,
            modal_input_blocked,
            loading,
        );
    }

    let dark = ui.visuals().dark_mode;
    let c = xs::colors(dark);
    let font = FontId::new(palette.text_size, FontFamily::Proportional);
    let modifiers = ui.ctx().input(|i| i.modifiers);
    let drag_hover_active = ui.ctx().input(|i| {
        drag_active
            || native_drag_active
            || i.raw.hovered_files.iter().any(|file| file.path.is_some())
    });
    let external_file_hover = ui
        .ctx()
        .input(|i| i.raw.hovered_files.iter().any(|file| file.path.is_some()));
    let pointer_pos = ui
        .ctx()
        .input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()));
    let pointer_released = ui.ctx().input(|i| i.pointer.primary_released());

    let view_rect = ui.available_rect_before_wrap();
    let m = metrics(gallery_state.thumbnail_size, view_rect.width());

    let hash_of = |what: &dyn Fn(&mut std::collections::hash_map::DefaultHasher)| {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        what(&mut hasher);
        hasher.finish()
    };
    let list = hash_of(&|h| (&current_dir, generation).hash(h));
    let signature = hash_of(&|h| {
        (
            list,
            gallery_state.thumbnail_size as u8,
            view_rect.width().to_bits(),
            view_rect.height().to_bits(),
            font.size.to_bits(),
        )
            .hash(h)
    });
    let layout_id = egui::Id::new(("sx_icon_layout", active_tab_id));
    let known = ui
        .ctx()
        .data(|d| d.get_temp::<Arc<Layout>>(layout_id))
        .filter(|l| l.signature == signature && l.position_band.len() == filtered_indices.len());
    let layout = known.unwrap_or_else(|| {
        let width = m.tile_w - 6.0;
        let lines = if m.flow == Flow::Grid {
            let id = layout_id.with("lines");
            ui.ctx()
                .data(|d| d.get_temp::<Arc<LabelLines>>(id))
                .filter(|l| (l.list, l.width, l.font_size) == (list, width, font.size))
                .unwrap_or_else(|| {
                    let lines = Arc::new(LabelLines {
                        list,
                        width,
                        font_size: font.size,
                        lines: label_lines(ui.ctx(), files, filtered_indices, width, &font),
                    });
                    ui.ctx().data_mut(|d| d.insert_temp(id, lines.clone()));
                    lines
                })
        } else {
            Arc::default()
        };
        let layout = Arc::new(build_layout(
            filtered_indices.len(),
            &lines.lines,
            groups,
            &m,
            view_rect.width(),
            view_rect.height(),
            signature,
        ));
        ui.ctx()
            .data_mut(|d| d.insert_temp(layout_id, layout.clone()));
        layout
    });

    let mut box_began: Option<Pos2> = None;
    let mut reveal = None;
    if takes_keys {
        /* A page is what the view shows less one row, or for the List its columns. */
        let page = if m.flow == Flow::Columns {
            (view_rect.width() / m.pitch_x).floor()
        } else {
            let row = layout.bands.iter().map(|(_, h, _)| *h).fold(0.0, f32::max);
            view_rect.height() - row
        };
        let moved = handle_keyboard_navigation(
            ui.ctx(),
            filtered_indices,
            files,
            false,
            |key, from| grid_step(&layout, m.flow, page, key, from),
            explorer_state,
        );
        action = moved.action.or(action);
        reveal = moved.reveal.map(|row| (row, false));
    }
    let was_wanted = explorer_state.navigation_selection.is_some();
    if let Some(row) =
        take_wanted_selection(explorer_state, files, filtered_indices, loading.is_some())
    {
        reveal = Some((row, was_wanted));
    }

    let mut current_hovered_drop_target: Option<PathBuf> = None;
    let mut current_hovered_drop_target_rect: Option<Rect> = None;
    let hovered_target_ref = drag_hover_target.as_ref();

    /* Only an ungrouped List runs sideways; groups always stack downward. */
    let horizontal = m.flow == Flow::Columns && groups.is_empty();
    let scroll_salt =
        egui::IdSalt::new(("item_viewer_gallery_scroll", active_tab_id, &current_dir));
    let mut scroll = if horizontal {
        egui::ScrollArea::horizontal()
    } else {
        egui::ScrollArea::vertical()
    }
    .id_salt(scroll_salt)
    .auto_shrink([false, false]);
    if let Some((row, in_the_middle)) = reveal
        && row < layout.position_band.len()
    {
        /* Offsets are relative to the content, so scroll by the item's own position. */
        let item = item_rect(&layout, &m, Pos2::ZERO, row);
        let offset = egui::scroll_area::State::load(ui.ctx(), ui.make_persistent_id(scroll_salt))
            .map(|state| state.offset)
            .unwrap_or_default();
        if horizontal {
            let span = item.x_range().expand(LEFT_MARGIN);
            if let Some(to) = scroll_to_show(span, offset.x, view_rect.width(), in_the_middle) {
                scroll = scroll.horizontal_scroll_offset(to);
            }
        } else {
            let span = with_header_above(&layout, row, item.y_range());
            if let Some(to) = scroll_to_show(span, offset.y, view_rect.height(), in_the_middle) {
                scroll = scroll.vertical_scroll_offset(to);
            }
        }
    }

    if let Some(offset) = explorer_state.box_select.as_ref().and_then(|b| b.scroll_to) {
        scroll = if horizontal {
            scroll.horizontal_scroll_offset(offset)
        } else {
            scroll.vertical_scroll_offset(offset)
        };
    }

    scroll.show_viewport(ui, |ui, viewport| {
        let content_w = if horizontal {
            let used_cols = layout
                .position_band
                .iter()
                .map(|&(_, col)| col + 1)
                .max()
                .unwrap_or(1);
            (LEFT_MARGIN * 2.0 + used_cols as f32 * m.pitch_x).max(view_rect.width())
        } else {
            view_rect.width()
        };
        let content_h = if horizontal {
            view_rect.height()
        } else {
            layout.height.max(view_rect.height())
        };
        ui.set_min_size(vec2(content_w, content_h));
        let origin = ui.min_rect().min;

        let bg_rect = Rect::from_min_size(origin, vec2(content_w, content_h));
        let bg_response = ui.interact(
            bg_rect,
            ui.id().with(("gallery_background", active_tab_id)),
            egui::Sense::click_and_drag(),
        );
        if !modal_input_blocked {
            box_began = box_select::drag_began(&bg_response);
        }

        let visible_band = |y: f32, h: f32| -> bool {
            if horizontal {
                true
            } else {
                y + h >= viewport.top() - 200.0 && y <= viewport.bottom() + 200.0
            }
        };

        let mut best_hovered_tile: Option<(bool, PathBuf, Rect)> = None;
        for (band_y, band_h, band) in layout.bands.iter() {
            if !visible_band(*band_y, *band_h) {
                continue;
            }
            match band {
                Band::Header { group } => {
                    let span = &groups[*group];
                    let rect = Rect::from_min_size(
                        origin + vec2(4.0, *band_y),
                        vec2(content_w - 12.0, *band_h),
                    );
                    if draw_group_header(ui, rect, &span.label, span.collapsed, &c) {
                        *toggle_group = Some(span.label.clone());
                    }
                }
                Band::Items { start, count } => {
                    for pos in *start..*start + *count {
                        let rect = item_rect(&layout, &m, origin, pos);
                        if horizontal
                            && (rect.right() < viewport.left() + origin.x - 50.0
                                || rect.left() > viewport.right() + origin.x + 50.0)
                        {
                            continue;
                        }
                        let file = &files[filtered_indices[pos]];
                        thumbnail_service.request(file);
                        let (response, tile_action) = draw_tile(
                            ui,
                            i18n,
                            file,
                            pos,
                            rect,
                            &m,
                            &c,
                            icon_cache,
                            thumbnail_service,
                            explorer_state,
                            rename_state,
                            clipboard_set,
                            is_cut_mode,
                            palette,
                            &font,
                            file_type_cache,
                            is_focused,
                        );
                        if let Some(a) = tile_action {
                            action = Some(a);
                        }

                        if drag_hover_active {
                            if let Some(target) = hovered_target_ref {
                                if &file.path == target && file.is_dir {
                                    current_hovered_drop_target = Some(file.path.clone());
                                    current_hovered_drop_target_rect = Some(response.rect);
                                }
                            } else if let Some(pointer) = pointer_pos
                                && response.rect.contains(pointer)
                            {
                                best_hovered_tile =
                                    Some((file.is_dir, file.path.clone(), response.rect));
                            }
                        }

                        if response.drag_started() && !is_raw_physical_drive_path(&file.path) {
                            drag_state.start_pos = response.interact_pointer_pos();
                            drag_state.active = false;
                            drag_state.source_items.clear();
                            if explorer_state.selected_paths.contains(&file.path) {
                                drag_state.source_items =
                                    explorer_state.selected_paths.iter().cloned().collect();
                            } else {
                                explorer_state.selected_paths.clear();
                                explorer_state.selected_paths.insert(file.path.clone());
                                explorer_state.selection_anchor = Some(pos);
                                explorer_state.selection_focus = Some(pos);
                                drag_state.source_items = vec![file.path.clone()];
                            }
                        }
                        if !drag_state.active && !response.ctx.input(|i| i.pointer.primary_down()) {
                            drag_state.start_pos = None;
                            drag_state.source_items.clear();
                        }
                        if let (Some(start_pos), Some(current)) = (
                            drag_state.start_pos,
                            response.ctx.input(|i| i.pointer.hover_pos()),
                        ) && !drag_state.active
                            && !drag_state.source_items.is_empty()
                            && start_pos.distance(current) > 4.0
                        {
                            drag_state.active = true;
                        }

                        if response.clicked() && !drag_state.active && !modal_input_blocked {
                            if is_focused {
                                let (_, name) = tile_parts(rect, &m);
                                note_name_click(&response.ctx, file, name, explorer_state);
                            }
                            if let Some(a) = handle_row_click(
                                pos,
                                file,
                                modifiers,
                                filtered_indices,
                                files,
                                drag_state,
                                explorer_state,
                            ) {
                                action = Some(a);
                            }
                        }
                        if crate::gui::explorer_style::double_clicked(&response)
                            && !drag_state.active
                            && !modal_input_blocked
                        {
                            if let Some(a) = double_click_action(file, modifiers, false) {
                                action = Some(a);
                            }
                        }
                        if response.middle_clicked() && file.is_dir {
                            action = Some(ItemViewerAction::OpenInBackgroundTab(file.path.clone()));
                        }

                        Popup::context_menu(&response)
                            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                            .show(|ui| {
                                egui::ScrollArea::vertical()
                                    .max_height(ui.ctx().viewport_rect().height() * 0.75)
                                    .show(ui, |ui| {
                                        handle_context_menu_actions(
                                            ui,
                                            i18n,
                                            file,
                                            explorer_state.selected_paths.contains(&file.path),
                                            paste_enabled,
                                            false,
                                            false,
                                            is_cut_mode && clipboard_set.contains(&file.path),
                                            &mut action,
                                            palette,
                                            explorer_state,
                                            settings_window,
                                            hwnd,
                                        );
                                    });
                            });
                    }
                }
            }
        }

        box_select::update(
            ui,
            explorer_state,
            box_began,
            &box_select::ListArea {
                origin,
                view: view_rect.intersect(ui.clip_rect()),
                horizontal,
            },
            |area| {
                layout
                    .bands
                    .iter()
                    .filter_map(|(_, _, band)| match band {
                        Band::Items { start, count } => Some(*start..*start + *count),
                        Band::Header { .. } => None,
                    })
                    .flatten()
                    .filter(|&pos| item_rect(&layout, &m, Pos2::ZERO, pos).intersects(area))
                    .map(|pos| (pos, files[filtered_indices[pos]].path.clone()))
                    .collect()
            },
        );

        if let Some((is_dir, path, rect)) = best_hovered_tile
            && is_dir
        {
            current_hovered_drop_target = Some(path);
            current_hovered_drop_target_rect = Some(rect);
        }

        if drag_state.active && pointer_released {
            let target_dir = current_hovered_drop_target
                .clone()
                .or_else(|| bg_response.hovered().then(|| current_dir.clone()));
            if let Some(target_dir) = target_dir {
                action = Some(ItemViewerAction::MoveItems {
                    sources: drag_state.source_items.clone(),
                    target_dir,
                });
            }
        }

        if !modal_input_blocked {
            if bg_response.clicked() {
                action = Some(ItemViewerAction::DeselectAll);
            }
            Popup::context_menu(&bg_response)
                .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    draw_background_context_menu(
                        ui,
                        i18n,
                        palette,
                        paste_enabled,
                        &current_dir,
                        Some(gallery_state.thumbnail_size),
                        sort,
                        Some(icon_cache),
                        hwnd,
                        &mut action,
                    );
                });
        }
    });

    if let Some(rect) = current_hovered_drop_target_rect {
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new(("gallery_drop_highlight", active_tab_id)),
        ));
        painter.rect_filled(rect, 4.0, c.hover_on(c.content).gamma_multiply(0.6));
        painter.rect_stroke(
            rect,
            4.0,
            egui::Stroke::new(1.0, c.input_focus_line),
            egui::StrokeKind::Inside,
        );
    }

    *hovered_drop_target_out = current_hovered_drop_target;
    *hovered_drop_target_rect_out = current_hovered_drop_target_rect;
    *external_drag_to_internal_hover = native_drag_active || external_file_hover;
    action
}

/* The picture for one item: its shell thumbnail or jumbo icon once loaded, the
small shell icon until then. */
fn paint_picture(
    ui: &egui::Ui,
    painter: &egui::Painter,
    file: &FileItem,
    bounds: Rect,
    icon_cache: &IconCache,
    thumbnail_service: &mut ThumbnailService,
    dim: bool,
) {
    use crate::core::shell_settings::{PerceivedKind, perceived_kind};
    let tint = if dim {
        Color32::WHITE.gamma_multiply(0.5)
    } else {
        Color32::WHITE
    };
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    /* Until its picture is there, or when it has none, an image shows Windows' own
    picture icon rather than the badge of whichever app opens it. */
    if bounds.width() > 20.0
        && !file.is_dir
        && !thumbnail_service.is_thumbnail(file)
        && perceived_kind(&file.path) == PerceivedKind::Image
        && let Some(icon) = icon_cache.picture_icon(
            &file.path,
            (bounds.width() * ui.ctx().pixels_per_point()).round() as u32,
        )
    {
        painter.image((&icon).into(), bounds, uv, tint);
        return;
    }
    if bounds.width() > 20.0
        && let Some(texture) = thumbnail_service.texture_for(ui.ctx(), file)
    {
        let is_thumbnail = thumbnail_service.is_thumbnail(file);
        let kind = if is_thumbnail {
            perceived_kind(&file.path)
        } else {
            PerceivedKind::Other
        };
        if kind == PerceivedKind::Video {
            paint_video_frame(
                painter,
                file,
                bounds,
                texture.id(),
                texture.size_vec2(),
                icon_cache,
                tint,
            );
        } else {
            /* Explorer sits pictures on the bottom of the icon box, and puts a faint
            backdrop behind images so transparent ones stay readable. */
            let rect = fit_rect_bottom(texture.size_vec2(), bounds);
            if kind == PerceivedKind::Image {
                painter.rect_filled(rect, 0.0, thumbnail_backdrop(ui.visuals().dark_mode));
            }
            painter.image(texture.id(), rect, uv, tint);
        }
        if !file.is_dir && crate::core::shell_settings::never_shows_extension(&file.path) {
            paint_shortcut_overlay(painter, bounds, icon_cache, tint);
        }
        return;
    }
    let small = bounds.width() <= 20.0;
    let icon = if small {
        icon_cache.get_small(&file.path, file.is_dir)
    } else {
        icon_cache.get(&file.path, file.is_dir)
    };
    if let Some(icon) = icon {
        let side = if small {
            16.0
        } else {
            bounds.width().min(48.0)
        };
        let rect = if small {
            Rect::from_center_size(bounds.center(), Vec2::splat(side))
        } else {
            Rect::from_center_size(
                pos2(
                    bounds.center().x,
                    bounds.bottom() - side / 2.0 - bounds.height() * 0.15,
                ),
                Vec2::splat(side),
            )
        };
        painter.image((&icon).into(), rect, uv, tint);
        if !file.is_dir && crate::core::shell_settings::never_shows_extension(&file.path) {
            paint_shortcut_overlay(painter, rect, icon_cache, tint);
        }
    }
}

fn thumbnail_backdrop(dark: bool) -> Color32 {
    if dark {
        Color32::from_white_alpha(10)
    } else {
        Color32::from_black_alpha(8)
    }
}

/* A video thumbnail in Explorer: the frame inside a film strip with sprocket
holes down both sides, and the app that opens it as a badge at the corner. */
fn paint_video_frame(
    painter: &egui::Painter,
    file: &FileItem,
    bounds: Rect,
    texture: egui::TextureId,
    size: Vec2,
    icon_cache: &IconCache,
    tint: Color32,
) {
    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    let strip = (bounds.width() * 0.09).round().max(6.0);
    let inner = Rect::from_min_max(
        pos2(bounds.left() + strip, bounds.top()),
        pos2(bounds.right() - strip, bounds.bottom()),
    );
    let picture = fit_rect_bottom(size, inner);
    let film = Rect::from_min_max(
        pos2(picture.left() - strip, picture.top() - strip * 0.25),
        pos2(picture.right() + strip, picture.bottom() + strip * 0.25),
    );
    painter.rect_filled(film, strip * 0.35, Color32::from_rgb(0x2B, 0x2B, 0x2B));
    let hole = strip * 0.55;
    let rows = ((film.height() - strip * 0.4) / (hole * 1.7))
        .floor()
        .max(1.0) as usize;
    let pitch = (film.height() - strip * 0.4) / rows as f32;
    for row in 0..rows {
        let cy = film.top() + strip * 0.2 + pitch * (row as f32 + 0.5);
        for cx in [film.left() + strip / 2.0, film.right() - strip / 2.0] {
            painter.rect_filled(
                Rect::from_center_size(pos2(cx, cy), Vec2::splat(hole)),
                hole * 0.25,
                Color32::from_rgb(0xF2, 0xF2, 0xF2),
            );
        }
    }
    painter.image(texture, picture, uv, tint);
    if let Some(icon) = icon_cache.get(&file.path, false) {
        let side = (bounds.width() * 0.33).clamp(16.0, 48.0);
        let badge = Rect::from_min_size(
            pos2(film.right() - side * 0.75, film.bottom() - side * 0.9),
            Vec2::splat(side),
        );
        painter.image((&icon).into(), badge, uv, tint);
    }
}

/* The shell's shortcut arrow over the icon box. The stock overlay is an icon
with the arrow in its lower-left corner, so it is drawn over the box's lower
half the way Explorer scales it. */
fn paint_shortcut_overlay(
    painter: &egui::Painter,
    bounds: Rect,
    icon_cache: &IconCache,
    tint: Color32,
) {
    if let Some(arrow) = icon_cache.shortcut_overlay() {
        let side = (bounds.width() * 0.6).max(16.0);
        let rect = Rect::from_min_size(
            pos2(bounds.left(), bounds.bottom() - side),
            Vec2::splat(side),
        );
        painter.image(
            (&arrow).into(),
            rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            tint,
        );
    }
}

fn fit_rect_bottom(image_size: Vec2, bounds: Rect) -> Rect {
    let fitted = fit_rect(image_size, bounds);
    Rect::from_min_size(
        pos2(fitted.left(), bounds.bottom() - fitted.height()),
        fitted.size(),
    )
}

/* Where a tile's picture and its text go. */
fn tile_parts(rect: Rect, m: &Metrics) -> (Rect, Rect) {
    match m.flow {
        Flow::Grid => {
            let picture = Rect::from_min_size(
                pos2(rect.center().x - m.icon / 2.0, rect.top() + 4.0),
                Vec2::splat(m.icon),
            );
            let text = Rect::from_min_max(
                pos2(rect.left() + 3.0, picture.bottom() + 2.0),
                pos2(rect.right() - 3.0, rect.bottom()),
            );
            (picture, text)
        }
        Flow::Cells | Flow::Columns | Flow::Rows => {
            let picture = Rect::from_min_size(
                pos2(rect.left() + 4.0, rect.center().y - m.icon / 2.0),
                Vec2::splat(m.icon),
            );
            let text = Rect::from_min_max(
                pos2(picture.right() + 6.0, rect.top()),
                pos2(rect.right() - 4.0, rect.bottom()),
            );
            (picture, text)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_tile(
    ui: &mut egui::Ui,
    i18n: &I18n,
    file: &FileItem,
    pos: usize,
    rect: Rect,
    m: &Metrics,
    c: &ExplorerColors,
    icon_cache: &IconCache,
    thumbnail_service: &mut ThumbnailService,
    explorer_state: &ExplorerState,
    rename_state: &mut Option<RenameState>,
    clipboard_set: &HashSet<PathBuf>,
    is_cut_mode: bool,
    palette: &ThemePalette,
    font: &FontId,
    file_type_cache: &mut HashMap<String, String>,
    is_focused: bool,
) -> (egui::Response, Option<ItemViewerAction>) {
    let response = ui.interact(
        rect,
        ui.id().with(("gallery_tile", &file.path)),
        egui::Sense::click_and_drag(),
    );
    let is_selected = explorer_state.selected_paths.contains(&file.path);
    let is_focus = explorer_state.selection_focus == Some(pos);
    let is_cut = is_cut_mode && clipboard_set.contains(&file.path);
    let painter = ui
        .painter()
        .with_clip_rect(rect.expand(1.0).intersect(ui.clip_rect()));

    /* Explorer's icon-view states: a light fill on hover, a brighter one when
    selected, and the accent outline on the focused selected item. */
    let fill = match (is_selected, response.hovered()) {
        (true, true) => Some(c.row_selected_hover.gamma_multiply(1.0)),
        (true, false) => Some(if is_focused {
            c.row_selected_hover
        } else {
            c.row_selected
        }),
        (false, true) => Some(c.hover),
        _ => None,
    };
    if let Some(fill) = fill {
        painter.rect_filled(rect, 4.0, fill);
    }
    if is_focus && is_focused && (is_selected || explorer_state.focus_ring) {
        painter.rect_stroke(
            rect,
            4.0,
            egui::Stroke::new(1.0, c.input_focus_line),
            egui::StrokeKind::Inside,
        );
    }

    let text_color = c.text;
    let mut type_text = || -> String {
        if file.is_dir {
            folder_type_name().to_string()
        } else {
            let ext = file.path.extension().and_then(|e| e.to_str()).unwrap_or("");
            get_file_type_name(ext, file_type_cache).to_string()
        }
    };

    let (picture, text_rect) = tile_parts(rect, m);
    let size_text = match file.file_size {
        Some(size) if !file.is_dir => format_size(size),
        _ => String::new(),
    };
    /* Tiles and Content have more lines than the name; the block is centered on the icon. */
    let lines = match m.flow {
        Flow::Cells if m.icon > 20.0 => 2 + usize::from(!size_text.is_empty()),
        Flow::Rows => 2,
        _ => 1,
    };
    let line_y =
        |line: usize| text_rect.center().y + LINE_HEIGHT * (line as f32 - (lines - 1) as f32 / 2.0);
    let name_width = match m.flow {
        Flow::Rows => text_rect.width() * 0.55,
        _ => text_rect.width(),
    };
    paint_picture(
        ui,
        &painter,
        file,
        picture,
        icon_cache,
        thumbnail_service,
        is_cut,
    );

    if rename_state.as_ref().is_some_and(|rs| rs.path == file.path) {
        let edit_rect = match m.flow {
            Flow::Grid => {
                Rect::from_min_size(text_rect.min, vec2(text_rect.width(), LINE_HEIGHT + 4.0))
            }
            _ => Rect::from_min_size(
                pos2(text_rect.left(), line_y(0) - (LINE_HEIGHT + 4.0) / 2.0),
                vec2(name_width, LINE_HEIGHT + 4.0),
            ),
        };
        let a = handle_editing_file_name(
            ui,
            i18n,
            file,
            is_selected,
            palette,
            edit_rect,
            rename_state,
            m.flow == Flow::Grid,
        );
        return (response, a);
    }

    match m.flow {
        Flow::Grid => {
            let job = label_job(shown_name(file), font, text_color, text_rect.width());
            let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
            painter.galley(
                pos2(text_rect.center().x, text_rect.top()),
                galley,
                text_color,
            );
        }
        Flow::Cells if m.icon > 20.0 => {
            /* Tiles: name, type, size. */
            let texts = [
                (shown_name(file), text_color),
                (type_text(), c.text_secondary),
                (size_text, c.text_secondary),
            ];
            for (line, (text, color)) in texts.into_iter().take(lines).enumerate() {
                paint_clipped_line(
                    &painter,
                    ui,
                    pos2(text_rect.left(), line_y(line)),
                    &text,
                    name_width,
                    font,
                    color,
                );
            }
        }
        Flow::Rows => {
            /* Content: name and type on the left, date and size on the right. */
            painter.hline(
                rect.x_range(),
                rect.bottom() - 0.5,
                egui::Stroke::new(1.0, c.divider),
            );
            paint_clipped_line(
                &painter,
                ui,
                pos2(text_rect.left(), line_y(0)),
                &shown_name(file),
                name_width,
                font,
                text_color,
            );
            paint_clipped_line(
                &painter,
                ui,
                pos2(text_rect.left(), line_y(1)),
                &format!("Type: {}", type_text()),
                name_width,
                font,
                c.text_secondary,
            );
            let right = text_rect.left() + name_width + 16.0;
            let rw = text_rect.right() - right;
            if let Some(date) = &file.modified_time {
                paint_clipped_line(
                    &painter,
                    ui,
                    pos2(right, line_y(0)),
                    &format!("Date modified: {date}"),
                    rw,
                    font,
                    c.text_secondary,
                );
            }
            if !size_text.is_empty() {
                paint_clipped_line(
                    &painter,
                    ui,
                    pos2(right, line_y(1)),
                    &format!("Size: {size_text}"),
                    rw,
                    font,
                    c.text_secondary,
                );
            }
        }
        _ => {
            paint_clipped_line(
                &painter,
                ui,
                pos2(text_rect.left(), text_rect.center().y),
                &shown_name(file),
                text_rect.width(),
                font,
                text_color,
            );
        }
    }

    if file.total_space.is_none() {
        crate::gui::windows::containers::item_tooltip::show_item_tooltip(
            &response,
            file,
            Some(&file.name),
            i18n,
        );
    }
    (response, None)
}

/* One line of text, cut with an ellipsis to `width`, vertically centered on `at`. */
fn paint_clipped_line(
    painter: &egui::Painter,
    ui: &egui::Ui,
    at: Pos2,
    text: &str,
    width: f32,
    font: &FontId,
    color: Color32,
) {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font.clone(), color);
    job.wrap.max_width = width.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
    painter.galley(pos2(at.x, at.y - galley.size().y / 2.0), galley, color);
}

fn fit_rect(image_size: egui::Vec2, bounds: egui::Rect) -> egui::Rect {
    if image_size.x <= 0.0 || image_size.y <= 0.0 {
        return bounds;
    }
    let scale = (bounds.width() / image_size.x)
        .min(bounds.height() / image_size.y)
        .min(1.0);
    egui::Rect::from_center_size(bounds.center(), image_size * scale)
}

#[cfg(test)]
#[path = "../../../../tests/unit/itemviewer_gallery.rs"]
mod tests;
