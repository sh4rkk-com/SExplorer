use crate::core::drives::is_raw_physical_drive_path;
use crate::core::fs::FileItem;
use crate::core::i18n::I18n;
use crate::core::icons::IconCache;
use crate::core::utils::files::filename_has_valid_characters_realtime;
use crate::core::utils::text::apply_eden_text_overrides;
use crate::core::utils::widgets::{
    apply_eden_visual_overrides, clickable_icon, draw_checkbox, loading_spinner,
};
use crate::core::window_handle::HWND;
use crate::gui::icon_system::{AppIcon, paint_icon};
use crate::gui::theme::{ThemePalette, apply_checkbox_colors, error_color};
use crate::gui::utils::{
    SortColumn, SortKey, clear_clipboard_files, drive_usage_bar, format_size, get_file_type_name,
    truncate_item_text,
};
use crate::gui::windows::containers::enums::{
    ItemViewerAction, ItemViewerContextAction, ItemViewerHeaderColumn, ItemViewerNavAction,
};
use crate::gui::windows::containers::structs::{
    DragState, ExplorerState, FilterState, ItemViewerColumnFitRequest, ItemViewerColumnLayout,
    ItemViewerColumnState, ItemViewerColumnWidths, ItemViewerFolderSizeState, ItemViewerLayout,
    ItemViewerNavBarAction, RenameState,
};
use crate::gui::windows::shell_context_menu::ShellContextMenu;
use crate::gui::windows::structs::{SettingsWindow, ThemeCustomizer};
use eframe::egui;
use egui::containers::{Popup, PopupCloseBehavior};
use egui::text::{CCursor, CCursorRange};
use egui::{FontFamily, FontId};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub fn draw_external_to_internal_drag_overlay(
    ui: &mut egui::Ui,
    i18n: &I18n,
    external_drag_to_internal_hover: bool,
    palette: &ThemePalette,
) {
    if external_drag_to_internal_hover {
        let rect = ui.max_rect();

        ui.painter().rect_filled(
            rect,
            egui::CornerRadius::same(palette.large_radius),
            ui.visuals().selection.bg_fill.linear_multiply(0.15),
        );

        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            i18n.tr("move_to_this_folder"),
            egui::TextStyle::Heading.resolve(ui.style()),
            ui.visuals().text_color(),
        );
    }
}

pub fn compute_layout(
    _ui: &egui::Ui,
    is_drive_view: bool,
    is_recycle_bin_view: bool,
    palette: &ThemePalette,
) -> ItemViewerLayout {
    let _ = palette;
    let row_height = crate::gui::explorer_style::density().details_row;

    ItemViewerLayout {
        row_height,
        icon_size: 16.0,
        header_height: crate::gui::explorer_style::HEADER_HEIGHT,
        is_drive_view,
        is_recycle_bin_view,
    }
}

pub fn handle_context_menu_actions(
    ui: &mut egui::Ui,
    i18n: &I18n,
    file: &FileItem,
    is_selected: bool,
    paste_enabled: bool,
    is_drive_view: bool,
    is_recycle_bin_view: bool,
    is_cut: bool,
    action: &mut Option<ItemViewerAction>,
    _palette: &ThemePalette,
    explorer_state: &mut ExplorerState,
    settings_window: &SettingsWindow,
    hwnd: Option<HWND>,
) {
    // Apply context-menu-specific typography
    apply_eden_visual_overrides(ui, _palette);
    apply_eden_text_overrides(ui, _palette);

    // Match Explorer behavior: right-click selects if not already selected
    if !is_selected {
        *action = Some(ItemViewerAction::ReplaceSelection(file.path.clone()));
    }

    let mut context_paths: Vec<PathBuf> = if is_selected {
        explorer_state.selected_paths.iter().cloned().collect()
    } else {
        vec![file.path.clone()]
    };
    context_paths.sort();
    context_paths.dedup();

    if is_drive_view {
        if ui.button(i18n.tr("properties")).clicked() {
            *action = Some(ItemViewerAction::Context(
                ItemViewerContextAction::Properties(context_paths.clone()),
            ));
            ui.close();
        }

        return;
    }

    if is_recycle_bin_view {
        if ui
            .add_enabled(!is_cut, egui::Button::new(i18n.tr("inputs_cut")))
            .clicked()
        {
            *action = Some(ItemViewerAction::Context(ItemViewerContextAction::Cut(
                context_paths.clone(),
            )));
            ui.close();
        }

        if ui.button(i18n.tr("recycle_bin_restore")).clicked() {
            *action = Some(ItemViewerAction::Context(ItemViewerContextAction::Restore(
                context_paths.clone(),
            )));
            ui.close();
        }

        if ui
            .button(i18n.tr("recycle_bin_delete_permanently"))
            .clicked()
        {
            *action = Some(ItemViewerAction::Context(ItemViewerContextAction::Delete {
                paths: context_paths.clone(),
                permanent: false,
            }));
            ui.close();
        }

        if ui.button(i18n.tr("properties")).clicked() {
            *action = Some(ItemViewerAction::Context(
                ItemViewerContextAction::Properties(context_paths.clone()),
            ));
            ui.close();
        }

        return;
    }

    // --- NORMAL FILE VIEW (SExplorer: Windows 11 layout) ---
    let all_shortcuts = context_paths.iter().all(|path| {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("lnk"))
            || (cfg!(not(windows)) && path.is_symlink())
    });

    // Load the shell menu once per selection (used for "Open with" and "Show more options").
    let selected_paths = context_paths.clone();
    let cache_miss = explorer_state
        .windows_context_menu_cache
        .as_ref()
        .map(|cache| cache.selection != selected_paths)
        .unwrap_or(true);
    if cache_miss {
        explorer_state.windows_context_menu_cache = hwnd.and_then(|hwnd| {
            ShellContextMenu::for_paths(&selected_paths, hwnd)
                .map(
                    |menu| crate::gui::windows::containers::structs::WindowsContextMenuCache {
                        selection: selected_paths.clone(),
                        menu,
                    },
                )
                .map_err(|err| eprintln!("Windows menu load failed: {}", err))
                .ok()
        });
    }

    if settings_window
        .current_settings
        .windows_context_menu_enabled
        && !all_shortcuts
    {
        if let (Some(hwnd), Some(cache)) =
            (hwnd, explorer_state.windows_context_menu_cache.as_ref())
        {
            if let Err(err) = cache.menu.show_native(hwnd) {
                eprintln!("Windows native menu failed: {}", err);
            }
        }
        ui.close();
        return;
    }

    use crate::gui::explorer_style::{self as xs, glyph};
    let xc = xs::colors(ui.visuals().dark_mode);
    ui.set_min_width(260.0);
    ui.set_max_width(260.0);
    ui.spacing_mut().item_spacing.y = 0.0;

    // Icon row: Cut, Copy, Rename, Share, Delete.
    {
        let (row, _) = ui.allocate_exact_size(egui::vec2(260.0, 40.0), egui::Sense::hover());
        let icons: [(char, &str, bool); 5] = [
            (glyph::CUT, "Cut", !is_cut),
            (glyph::COPY, "Copy", true),
            (glyph::RENAME, "Rename", context_paths.len() == 1),
            (glyph::SHARE, "Share", false),
            (glyph::DELETE, "Delete", true),
        ];
        for (i, (g, tip, enabled)) in icons.iter().enumerate() {
            let r = egui::Rect::from_min_size(
                egui::pos2(row.left() + i as f32 * 40.0, row.top() + 2.0),
                egui::vec2(36.0, 36.0),
            );
            let resp = ui
                .interact(
                    r,
                    ui.id().with(("sx_ctx_icon", i)),
                    if *enabled {
                        egui::Sense::click()
                    } else {
                        egui::Sense::hover()
                    },
                )
                .on_hover_text(*tip);
            if *enabled && resp.hovered() {
                ui.painter().rect_filled(r, 4.0, xc.hover_on(xc.nav_row));
            }
            xs::paint_glyph(
                ui.painter(),
                r,
                *g,
                16.0,
                if *enabled { xc.text } else { xc.text_disabled },
            );
            if *enabled && resp.clicked() {
                *action = Some(match i {
                    0 => ItemViewerAction::Context(ItemViewerContextAction::Cut(
                        context_paths.clone(),
                    )),
                    1 => ItemViewerAction::Context(ItemViewerContextAction::Copy(
                        context_paths.clone(),
                    )),
                    2 => ItemViewerAction::StartEdit(file.path.clone()),
                    _ => ItemViewerAction::Context(ItemViewerContextAction::Delete {
                        paths: context_paths.clone(),
                        permanent: false,
                    }),
                });
                ui.close();
            }
        }
        ui.painter().hline(
            row.left() + 4.0..=row.right() - 4.0,
            row.bottom() - 0.5,
            egui::Stroke::new(1.0, xc.divider),
        );
        ui.add_space(4.0);
    }

    let single = context_paths.len() == 1;
    let is_dir = context_paths.first().is_some_and(|p| p.is_dir());

    if win11_menu_item(ui, &xc, Some(glyph::OPEN), "Open", Some("Enter"), true) {
        *action = Some(if single && is_dir {
            ItemViewerAction::Open(file.path.clone())
        } else {
            ItemViewerAction::OpenWithDefault(context_paths.clone())
        });
        ui.close();
    }
    if is_dir {
        if win11_menu_item(
            ui,
            &xc,
            Some(glyph::NEW_TAB),
            "Open in new tab",
            None,
            single,
        ) {
            *action = Some(ItemViewerAction::OpenInNewTab(file.path.clone()));
            ui.close();
        }
        if win11_menu_item(
            ui,
            &xc,
            Some(glyph::SPLIT),
            "Open in split view",
            None,
            single,
        ) {
            *action = Some(ItemViewerAction::OpenInSplitView(file.path.clone()));
            ui.close();
        }
    }
    if all_shortcuts
        && win11_menu_item(
            ui,
            &xc,
            Some(glyph::FOLDER_OPEN),
            "Open file location",
            None,
            true,
        )
    {
        *action = Some(ItemViewerAction::OpenFileLocation(context_paths.clone()));
        ui.close();
    }

    // "Open with" straight from the shell menu, keeping its submenu.
    if let Some(cache) = explorer_state.windows_context_menu_cache.as_ref() {
        if let Some(open_with) = cache.menu.items().iter().find(|item| {
            item.label
                .replace('&', "")
                .to_lowercase()
                .starts_with("open with")
        }) {
            if open_with.children.is_empty() {
                if win11_menu_item(
                    ui,
                    &xc,
                    Some(glyph::OPEN_WITH),
                    "Open with...",
                    None,
                    !open_with.disabled,
                ) {
                    invoke_shell_menu_item(&cache.menu, hwnd, open_with);
                    ui.close();
                }
            } else {
                let enabled = !open_with.disabled;
                let icon = Some(glyph::OPEN_WITH);
                let row = win11_menu_row(ui, &xc, icon, "Open with", None, enabled);
                crate::gui::explorer_style::paint_glyph(
                    ui.painter(),
                    egui::Rect::from_center_size(
                        egui::pos2(row.rect.right() - 16.0, row.rect.center().y),
                        egui::Vec2::splat(12.0),
                    ),
                    glyph::CHEVRON_RIGHT,
                    10.0,
                    if enabled { xc.text } else { xc.text_disabled },
                );
                if enabled {
                    crate::gui::windows::containers::explorer_chrome::submenu(
                        ui,
                        &row,
                        &xc,
                        "sx_open_with",
                        |ui| {
                            draw_open_with_items(ui, &xc, &open_with.children, &cache.menu, hwnd);
                        },
                    );
                }
            }
        }
    }

    win11_menu_separator(ui, &xc);
    if win11_menu_item(ui, &xc, Some(glyph::TAG), "Manage tags", None, true) {
        *action = Some(ItemViewerAction::Context(
            ItemViewerContextAction::ManageTags(context_paths.clone()),
        ));
        ui.close();
    }
    if paste_enabled && win11_menu_item(ui, &xc, Some(glyph::PASTE), "Paste", Some("Ctrl+V"), true)
    {
        *action = Some(ItemViewerAction::Context(ItemViewerContextAction::Paste));
        ui.close();
    }
    if win11_menu_item(
        ui,
        &xc,
        Some(glyph::COPY_PATH),
        "Copy as path",
        Some("Ctrl+Shift+C"),
        true,
    ) {
        *action = Some(ItemViewerAction::Context(
            ItemViewerContextAction::CopyPath(context_paths.clone()),
        ));
        ui.close();
    }
    if win11_menu_item(ui, &xc, Some(glyph::RENAME), "Copy name", None, true) {
        *action = Some(ItemViewerAction::Context(
            ItemViewerContextAction::CopyName(context_paths.clone()),
        ));
        ui.close();
    }
    if win11_menu_item(
        ui,
        &xc,
        Some(glyph::PROPERTIES),
        "Properties",
        Some("Alt+Enter"),
        true,
    ) {
        *action = Some(ItemViewerAction::Context(
            ItemViewerContextAction::Properties(context_paths.clone()),
        ));
        ui.close();
    }
    crate::gui::windows::containers::explorer_chrome::draw_app_commands(
        ui,
        &xc,
        &context_paths,
        crate::core::app_commands::Place::Items,
    );
    if cfg!(not(windows)) {
        return;
    }
    win11_menu_separator(ui, &xc);
    let has_native = hwnd.is_some() && explorer_state.windows_context_menu_cache.is_some();
    if win11_menu_item(
        ui,
        &xc,
        Some(glyph::MORE_OPTIONS),
        "Show more options",
        None,
        has_native,
    ) {
        if let (Some(hwnd), Some(cache)) =
            (hwnd, explorer_state.windows_context_menu_cache.as_ref())
        {
            if let Err(err) = cache.menu.show_native(hwnd) {
                eprintln!("Windows native menu failed: {}", err);
            }
        }
        ui.close();
    }
    let _ = i18n;
}

/// SExplorer: one Windows 11 context menu row (glyph, label, optional shortcut).
/* Shift+Delete. On Windows egui reports it as the old shortcut for Cut. */
fn deletes_for_good(input: &egui::InputState) -> bool {
    let pressed = input.key_pressed(egui::Key::Delete) || input.events.contains(&egui::Event::Cut);
    pressed && input.modifiers.shift && !input.modifiers.command
}

fn win11_menu_item(
    ui: &mut egui::Ui,
    c: &crate::gui::explorer_style::ExplorerColors,
    g: Option<char>,
    label: &str,
    shortcut: Option<&str>,
    enabled: bool,
) -> bool {
    win11_menu_row(ui, c, g, label, shortcut, enabled).clicked() && enabled
}

/* On the same grid as the rows of apps below it, which `draw_app_commands` draws. */
fn win11_menu_row(
    ui: &mut egui::Ui,
    c: &crate::gui::explorer_style::ExplorerColors,
    g: Option<char>,
    label: &str,
    shortcut: Option<&str>,
    enabled: bool,
) -> egui::Response {
    use crate::gui::explorer_style as xs;
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(260.0_f32.min(ui.available_width()), 32.0),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    if enabled && (resp.hovered() || resp.has_focus()) {
        ui.painter().rect_filled(rect, 4.0, c.hover_on(c.nav_row));
    }
    let color = if enabled { c.text } else { c.text_disabled };
    if let Some(g) = g {
        xs::paint_glyph(
            ui.painter(),
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + 18.0, rect.center().y),
                egui::vec2(16.0, 16.0),
            ),
            g,
            16.0,
            color,
        );
    }
    let label = xs::fitted_text(ui, label, xs::text_font(), color, rect.width() - 52.0);
    let at = egui::pos2(rect.left() + 40.0, rect.center().y - label.size().y / 2.0);
    ui.painter().galley(at, label, color);
    if let Some(sc) = shortcut {
        ui.painter().text(
            egui::pos2(rect.right() - 12.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            sc,
            xs::text_font(),
            c.text_secondary,
        );
    }
    resp
}

fn win11_menu_separator(ui: &mut egui::Ui, c: &crate::gui::explorer_style::ExplorerColors) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(260.0, 9.0), egui::Sense::hover());
    ui.painter().hline(
        rect.left() + 4.0..=rect.right() - 4.0,
        rect.center().y,
        egui::Stroke::new(1.0, c.divider),
    );
}

fn draw_open_with_items(
    ui: &mut egui::Ui,
    c: &crate::gui::explorer_style::ExplorerColors,
    items: &[crate::gui::windows::shell_context_menu::ShellContextMenuItem],
    menu: &ShellContextMenu,
    hwnd: Option<HWND>,
) {
    let room = (ui.ctx().content_rect().height() - 48.0).max(64.0);
    egui::ScrollArea::vertical()
        .max_height(room)
        .show(ui, |ui| {
            for item in items.iter().filter(|item| !item.label.trim().is_empty()) {
                let label = item.label.replace('&', "");
                if win11_menu_item(ui, c, None, &label, None, !item.disabled) {
                    invoke_shell_menu_item(menu, hwnd, item);
                    ui.close();
                }
            }
        });
}

fn draw_shell_menu_items(
    ui: &mut egui::Ui,
    items: &[crate::gui::windows::shell_context_menu::ShellContextMenuItem],
    menu: &ShellContextMenu,
    hwnd: Option<HWND>,
    suppress_open_file_location: bool,
) {
    for item in items {
        if suppress_open_file_location
            && item
                .label
                .replace('&', "")
                .trim()
                .eq_ignore_ascii_case("Open file location")
        {
            continue;
        }

        if item.children.is_empty() {
            if ui
                .add_enabled(!item.disabled, egui::Button::new(&item.label))
                .clicked()
            {
                invoke_shell_menu_item(menu, hwnd, item);
                ui.close();
            }
        } else {
            ui.add_enabled_ui(!item.disabled, |ui| {
                ui.menu_button(&item.label, |ui| {
                    draw_shell_menu_items(
                        ui,
                        &item.children,
                        menu,
                        hwnd,
                        suppress_open_file_location,
                    );
                });
            });
        }
    }
}

fn invoke_shell_menu_item(
    menu: &ShellContextMenu,
    hwnd: Option<HWND>,
    item: &crate::gui::windows::shell_context_menu::ShellContextMenuItem,
) {
    if let Some(hwnd) = hwnd {
        if let Err(err) = menu.invoke_item(hwnd, item) {
            eprintln!("Windows menu invoke failed: {}", err);
        }
    }
}

/* Between the edge of a column and its text, the same for headers and rows. */
const CELL_PADDING: f32 = 7.0;
const TEXT_LEFT_PADDING: f32 = 2.0;
const ICON_HORIZONTAL_PADDING: f32 = 2.0;
// SExplorer: Explorer puts the icon 8 px into the Name column and the text at 27 px.
const NAME_LEFT_INSET: f32 = 6.0;

fn name_text_offset(layout: &ItemViewerLayout, show_icon: bool) -> f32 {
    if show_icon {
        NAME_LEFT_INSET + layout.icon_size + ICON_HORIZONTAL_PADDING * 2.0 + 1.0
    } else {
        TEXT_LEFT_PADDING + NAME_LEFT_INSET
    }
}

/* The part of a Name cell its text fills. The icon lies to its left. */
/* Adds a cell of exactly its own size. A table cell also counts what its content takes up,
so a cell that is filled gets twice the height and the row answers for the one below it. */
pub fn row_cell(
    row: &mut egui_extras::TableRow<'_, '_>,
    add_content: impl FnOnce(&mut egui::Ui),
) -> egui::Rect {
    let mut cell = egui::Rect::NOTHING;
    row.col(|ui| {
        cell = ui.max_rect();
        let content = egui::UiBuilder::new().max_rect(cell).layout(*ui.layout());
        add_content(&mut ui.new_child(content));
    });
    cell
}

pub fn name_text_rect(
    ctx: &egui::Context,
    cell: egui::Rect,
    file: &FileItem,
    layout: &ItemViewerLayout,
    show_icon: bool,
    font_id: &egui::FontId,
) -> egui::Rect {
    let name = crate::core::shell_settings::display_name(&file.name, &file.path, file.is_dir);
    let width = ctx.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(name, font_id.clone(), egui::Color32::WHITE)
            .size()
            .x
    });
    let left = cell.left() + name_text_offset(layout, show_icon);
    egui::Rect::from_min_max(
        egui::pos2(left, cell.top()),
        egui::pos2((left + width).min(cell.right()).max(left), cell.bottom()),
    )
}

/* Explorer renames an item when the name of the only selected one is clicked again. Call
with the click, before it changes the selection. */
pub fn note_name_click(
    ctx: &egui::Context,
    file: &FileItem,
    name: egui::Rect,
    explorer_state: &mut ExplorerState,
) {
    /* The second click of a double-click opens the item. */
    if ctx.input(|i| {
        i.pointer
            .button_double_clicked(egui::PointerButton::Primary)
    }) {
        explorer_state.name_click = None;
        return;
    }
    let (time, pressed_at, pointer, modified) = ctx.input(|i| {
        (
            i.time,
            i.pointer.press_start_time(),
            i.pointer.interact_pos(),
            i.modifiers.any(),
        )
    });
    /* The click that brings the window to the front only does that. */
    let focused_at: f64 = ctx
        .data(|d| d.get_temp(egui::Id::new(FOCUSED_AT_KEY)))
        .unwrap_or(f64::NEG_INFINITY);
    let window_was_in_front = pressed_at.unwrap_or(time) - focused_at > 0.3;
    let only_selected = explorer_state.selected_paths.len() == 1
        && explorer_state.selected_paths.contains(&file.path);
    explorer_state.name_click = (only_selected
        && !modified
        && window_was_in_front
        && pointer.is_some_and(|p| name.contains(p)))
    .then(|| (file.path.clone(), time));
}

const FOCUSED_AT_KEY: &str = "sx_window_focused_at";

/* The rename a click on a selected name asked for, once no double-click can follow. */
pub fn due_name_click(
    ctx: &egui::Context,
    explorer_state: &mut ExplorerState,
) -> Option<ItemViewerAction> {
    let (time, interrupted, gained_focus) = ctx.input(|i| {
        (
            i.time,
            i.pointer.any_pressed()
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Key { pressed: true, .. })),
            i.events.contains(&egui::Event::WindowFocused(true)),
        )
    });
    if gained_focus {
        ctx.data_mut(|d| d.insert_temp(egui::Id::new(FOCUSED_AT_KEY), time));
    }
    let (path, clicked) = explorer_state.name_click.take()?;
    let still_selected =
        explorer_state.selected_paths.len() == 1 && explorer_state.selected_paths.contains(&path);
    if interrupted || !still_selected || !ctx.input(|i| i.focused) {
        return None;
    }
    let wait = crate::gui::windows::windowsoverrides::double_click_seconds();
    if time - clicked >= wait {
        /* Nothing else wakes the window to draw the name box. */
        ctx.request_repaint();
        return Some(ItemViewerAction::StartEdit(path));
    }
    let left = (wait - (time - clicked)).max(0.0);
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
    explorer_state.name_click = Some((path, clicked));
    None
}

/* The view Ctrl + mouse wheel over the list asks for. */
pub fn wheel_view_change(
    ui: &egui::Ui,
    mode: crate::gui::windows::containers::structs::ItemViewerDisplayMode,
    size: crate::gui::windows::containers::structs::GalleryThumbnailSize,
) -> Option<ItemViewerAction> {
    use crate::gui::windows::containers::structs::{ItemViewerDisplayMode, view_after_steps};
    if !ui.rect_contains_pointer(ui.max_rect()) {
        return None;
    }
    const POINTS_PER_NOTCH: f32 = 50.0;
    let turned: f32 = ui.input(|i| {
        i.events
            .iter()
            .map(|event| match event {
                egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if modifiers.ctrl => match unit {
                    egui::MouseWheelUnit::Point => delta.y / POINTS_PER_NOTCH,
                    _ => delta.y,
                },
                _ => 0.0,
            })
            .sum()
    });
    if turned == 0.0 {
        return None;
    }
    /* Touchpads send small parts of a notch. */
    let id = egui::Id::new("sx_ctrl_wheel");
    let total = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) + turned;
    let steps = total.trunc();
    ui.data_mut(|d| d.insert_temp(id, total - steps));
    let current = (mode == ItemViewerDisplayMode::Gallery).then_some(size);
    let next = view_after_steps(current, steps as i32);
    (next != current).then(|| match next {
        Some(size) => ItemViewerAction::SetIconSize(size),
        None => ItemViewerAction::SetDisplayMode(ItemViewerDisplayMode::Details),
    })
}

pub fn handle_draw_col_name(
    ui: &mut egui::Ui,
    i18n: &I18n,
    file: &FileItem,
    layout: &ItemViewerLayout,
    icon_cache: &IconCache,
    is_selected: bool,
    is_cut: bool,
    palette: &ThemePalette,
    font_id: &egui::FontId,
    rename_state: &mut Option<RenameState>,
    show_item_viewer_icons: bool,
) -> Option<ItemViewerAction> {
    let available_width = ui.available_width();

    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(available_width, layout.row_height),
        egui::Sense::hover(),
    );

    // Reserve a fixed area for the icon.
    let icon_size = egui::vec2(layout.icon_size, layout.icon_size);
    let icon_area_width = icon_size.x + ICON_HORIZONTAL_PADDING * 2.0;

    let text_offset_x = if show_item_viewer_icons {
        let icon_area = egui::Rect::from_min_size(
            rect.min + egui::vec2(NAME_LEFT_INSET, 0.0),
            egui::vec2(icon_area_width, layout.row_height),
        );

        let icon_color = if is_cut {
            palette.icon_colored_hover.linear_multiply(0.5)
        } else {
            palette.icon_colored_hover
        };

        // Use a custom application icon for recognized folder names.
        if let Some(glyph) = icon_cache.get_custom_folder_icon(&file.path, file.is_dir) {
            paint_icon(ui, icon_area, glyph.regular(), icon_size.x, icon_color);
        } else if let Some(icon) = if icon_size.x <= 20.0 {
            icon_cache.get_small(&file.path, file.is_dir)
        } else {
            icon_cache.get(&file.path, file.is_dir)
        } {
            let icon_pos = egui::pos2(
                icon_area.center().x - icon_size.x * 0.5,
                icon_area.center().y - icon_size.y * 0.5,
            );

            ui.painter().image(
                (&icon).into(),
                egui::Rect::from_min_size(icon_pos, icon_size),
                egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1.0, 1.0)),
                icon_color,
            );
            if !file.is_dir
                && crate::core::shell_settings::never_shows_extension(&file.path)
                && let Some(arrow) = icon_cache.shortcut_overlay()
            {
                ui.painter().image(
                    (&arrow).into(),
                    egui::Rect::from_min_size(icon_pos, icon_size),
                    egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1.0, 1.0)),
                    icon_color,
                );
            }
        }

        name_text_offset(layout, true)
    } else {
        name_text_offset(layout, false)
    };

    let text_rect =
        egui::Rect::from_min_max(egui::pos2(rect.min.x + text_offset_x, rect.min.y), rect.max);

    let editing_path = rename_state.as_ref().map(|rs| rs.path.clone());

    if let Some(path) = editing_path {
        if path == file.path {
            return handle_editing_file_name(
                ui,
                i18n,
                file,
                is_selected,
                palette,
                text_rect,
                rename_state,
                false,
            );
        }
    }

    let text_width = available_width - text_offset_x - CELL_PADDING;
    let color = get_text_color(is_selected, is_cut, palette);
    let text_rect = egui::Rect::from_min_max(
        egui::pos2(rect.min.x + text_offset_x, rect.min.y),
        egui::pos2(rect.min.x + text_offset_x + text_width.max(0.0), rect.max.y),
    );

    let shown_name = crate::core::shell_settings::display_name(&file.name, &file.path, file.is_dir);
    let (display_name, _) = truncate_item_text(ui, &shown_name, text_width, font_id, color);
    ui.painter().text(
        egui::pos2(text_rect.left(), text_rect.center().y),
        egui::Align2::LEFT_CENTER,
        display_name,
        font_id.clone(),
        color,
    );

    None
}

pub fn handle_draw_col_type(
    ui: &mut egui::Ui,
    file: &FileItem,
    layout: &ItemViewerLayout,
    is_cut: bool,
    font_id: &egui::FontId,
    file_type_cache: &mut HashMap<String, String>,
) {
    let color = get_detail_text_color(ui.visuals().dark_mode, is_cut);

    let type_text = if file.is_dir {
        crate::core::utils::files::folder_type_name()
    } else if let Some(ext) = file.path.extension().and_then(|ext| ext.to_str()) {
        get_file_type_name(ext, file_type_cache)
    } else {
        get_file_type_name("", file_type_cache)
    };

    draw_table_text(ui, layout, type_text, font_id, color);
}

const SEXPLORER_BLANK_FOLDER_SIZES: bool = true;

pub fn handle_draw_col_size(
    ui: &mut egui::Ui,
    file: &FileItem,
    layout: &ItemViewerLayout,
    folder_sizes: &HashMap<PathBuf, ItemViewerFolderSizeState>,
    is_cut: bool,
    font_id: &egui::FontId,
    file_size_text_cache: &mut HashMap<PathBuf, (u64, String)>,
    folder_size_text_cache: &mut HashMap<PathBuf, (u64, bool, String)>,
    drive_size_text_cache: &mut HashMap<PathBuf, (u64, u64, String)>,
) {
    let text_color = get_detail_text_color(ui.visuals().dark_mode, is_cut);

    if let (Some(total), Some(free)) = (file.total_space, file.free_space) {
        let key = &file.path;
        let text = if let Some((cached_total, cached_free, cached_text)) =
            drive_size_text_cache.get(key)
        {
            if *cached_total == total && *cached_free == free {
                cached_text.as_str()
            } else {
                ""
            }
        } else {
            ""
        };

        let display_text = if text.is_empty() {
            let formatted = format!("{} / {}", format_size(free), format_size(total));
            drive_size_text_cache.insert(file.path.clone(), (total, free, formatted));
            drive_size_text_cache
                .get(key)
                .map(|(_, _, t)| t.as_str())
                .unwrap_or("")
        } else {
            text
        };

        draw_table_text(ui, layout, display_text, font_id, text_color);

        return;
    }

    if file.is_dir && SEXPLORER_BLANK_FOLDER_SIZES {
        // SExplorer: File Explorer leaves the Size cell of folders empty.
        let _ = (folder_sizes, folder_size_text_cache);
        return;
    }

    if file.is_dir {
        if let Some(state) = folder_sizes.get(&file.path) {
            let cached = folder_size_text_cache.get(&file.path);
            let text = match cached {
                Some((bytes, done, value)) if *bytes == state.bytes && *done == state.done => {
                    value.as_str()
                }
                _ => {
                    let label = format_size(state.bytes);
                    let value = if state.done {
                        label
                    } else {
                        format!("⏳ {}", label)
                    };
                    folder_size_text_cache
                        .insert(file.path.clone(), (state.bytes, state.done, value));
                    folder_size_text_cache
                        .get(&file.path)
                        .map(|(_, _, v)| v.as_str())
                        .unwrap_or("")
                }
            };

            draw_table_text(ui, layout, text, font_id, text_color);
        } else {
            draw_table_text(ui, layout, "—", font_id, text_color);
        }

        return;
    }

    if let Some(size) = file.file_size {
        let cached = file_size_text_cache.get(&file.path);
        let text = match cached {
            Some((cached_size, value)) if *cached_size == size => value.as_str(),
            _ => {
                let value = format_size(size);
                file_size_text_cache.insert(file.path.clone(), (size, value));
                file_size_text_cache
                    .get(&file.path)
                    .map(|(_, v)| v.as_str())
                    .unwrap_or("")
            }
        };
        draw_table_text_right(ui, layout, text, font_id, text_color);
    } else {
        draw_table_text(ui, layout, "", font_id, text_color);
    }
}

pub fn handle_draw_col_modified(
    ui: &mut egui::Ui,
    file: &FileItem,
    layout: &ItemViewerLayout,
    is_cut: bool,
    palette: &ThemePalette,
    font_id: &egui::FontId,
) {
    if layout.is_drive_view {
        if let (Some(total), Some(free)) = (file.total_space, file.free_space) {
            let bar_height = layout.row_height * 0.85;
            let vertical_padding = (layout.row_height - bar_height) * 0.5;
            ui.add_space(vertical_padding);
            drive_usage_bar(ui, total, free, bar_height, palette);
        } else {
            draw_table_text(
                ui,
                layout,
                "—",
                font_id,
                get_detail_text_color(ui.visuals().dark_mode, is_cut),
            );
        }
    } else {
        let color = get_detail_text_color(ui.visuals().dark_mode, is_cut);

        if let Some(m) = &file.modified_time {
            draw_table_text(ui, layout, m, font_id, color);
        } else {
            draw_table_text(ui, layout, "—", font_id, color);
        }
    }
}

pub fn handle_draw_col_created(
    ui: &mut egui::Ui,
    file: &FileItem,
    layout: &ItemViewerLayout,
    is_cut: bool,
    font_id: &egui::FontId,
) {
    let color = get_detail_text_color(ui.visuals().dark_mode, is_cut);

    draw_table_text(
        ui,
        layout,
        file.created_time.as_deref().unwrap_or("—"),
        font_id,
        color,
    );
}

pub fn handle_draw_col_deleted(
    ui: &mut egui::Ui,
    file: &FileItem,
    layout: &ItemViewerLayout,
    is_cut: bool,
    font_id: &egui::FontId,
) {
    let color = get_detail_text_color(ui.visuals().dark_mode, is_cut);

    draw_table_text(
        ui,
        layout,
        file.deleted_time.as_deref().unwrap_or("—"),
        font_id,
        color,
    );
}

pub fn handle_draw_col_original_directory(
    ui: &mut egui::Ui,
    file: &FileItem,
    layout: &ItemViewerLayout,
    is_cut: bool,
    font_id: &egui::FontId,
) {
    let color = get_detail_text_color(ui.visuals().dark_mode, is_cut);

    draw_table_text(
        ui,
        layout,
        file.original_directory.as_deref().unwrap_or("—"),
        font_id,
        color,
    );
}

/* Explorer draws every column after Name in a softer gray than the name. */
pub fn get_detail_text_color(dark: bool, is_cut: bool) -> egui::Color32 {
    let color = crate::gui::explorer_style::colors(dark).text_detail;
    if is_cut {
        color.linear_multiply(0.5)
    } else {
        color
    }
}

pub fn get_text_color(is_selected: bool, is_cut: bool, palette: &ThemePalette) -> egui::Color32 {
    let base_color = get_row_color(is_selected, palette);
    if is_cut {
        base_color.linear_multiply(0.5)
    } else {
        base_color
    }
}

fn get_row_color(
    is_multi_selected: bool,
    palette: &crate::gui::theme::ThemePalette,
) -> egui::Color32 {
    if is_multi_selected {
        palette.item_viewer_row_text_selected
    } else {
        palette.text_normal
    }
}

pub(crate) fn rename_box_width(text: f32, room: f32) -> f32 {
    const PADDING: f32 = 12.0;
    const NARROWEST: f32 = 40.0;
    (text + PADDING).max(NARROWEST).min(room.max(0.0))
}

pub fn handle_editing_file_name(
    ui: &mut egui::Ui,
    i18n: &I18n,
    file: &FileItem,
    is_selected: bool,
    palette: &ThemePalette,
    text_rect: egui::Rect,
    rename_state: &mut Option<RenameState>,
    centered: bool,
) -> Option<ItemViewerAction> {
    let Some(rename_state) = rename_state else {
        return None;
    };

    if rename_state.path != file.path {
        return None;
    }

    /* The box hugs the name as Explorer's does: centered under the icon in icon
    views, starting at the name in Details. */
    let text_rect = {
        let font = FontId::new(palette.text_size, FontFamily::Proportional);
        let text_w = measure_text_width(ui, &rename_state.new_name, &font, palette.text_normal);
        let width = rename_box_width(text_w, text_rect.width());
        /* As high as the field will be, so that its text stays where the name was. */
        /* egui's own margin above and below the text of a field. */
        const FIELD_MARGIN: f32 = 2.0;
        let height = ui.fonts_mut(|fonts| fonts.row_height(&font)) + FIELD_MARGIN * 2.0;
        let left = if centered {
            text_rect.center().x - width / 2.0
        } else {
            text_rect.left()
        };
        egui::Rect::from_min_size(
            egui::pos2(left, text_rect.center().y - height / 2.0),
            egui::vec2(width, height),
        )
    };

    let mut action: Option<ItemViewerAction> = None;
    let mut child_ui = ui.new_child(egui::UiBuilder::new().max_rect(text_rect));

    child_ui.scope(|ui| {
        let _ = (is_selected, palette.row_bg);
        /* Explorer's rename box: an input-colored field with a thin outline, and the
        usual Windows text selection (white on the accent) inside it. */
        let dark = ui.visuals().dark_mode;
        let xc = crate::gui::explorer_style::colors(dark);
        let visuals = ui.visuals_mut();
        let bg = if dark {
            egui::Color32::from_rgb(0x1F, 0x1F, 0x1F)
        } else {
            egui::Color32::WHITE
        };
        let outline = egui::Stroke::new(1.0, xc.text);
        for w in [
            &mut visuals.widgets.inactive,
            &mut visuals.widgets.hovered,
            &mut visuals.widgets.active,
        ] {
            w.bg_fill = bg;
            w.weak_bg_fill = bg;
            w.bg_stroke = outline;
            w.corner_radius = egui::CornerRadius::ZERO;
        }
        visuals.extreme_bg_color = bg;
        visuals.selection.bg_fill = xc.accent;
        visuals.selection.stroke = egui::Stroke::new(1.0, egui::Color32::WHITE);
        visuals.override_text_color = Some(xc.text);

        let edit_id = ui.id().with("rename_input").with(&file.path);

        // Store original length to detect changes
        let original_len = rename_state.new_name.len();

        let edit_response = ui.add(
            egui::TextEdit::singleline(&mut rename_state.new_name)
                .id(edit_id)
                .desired_width(f32::INFINITY)
                .horizontal_align(if centered {
                    egui::Align::Center
                } else {
                    egui::Align::Min
                })
                .font(FontId::new(palette.text_size, FontFamily::Proportional)),
        );

        // ✅ Focus once
        if rename_state.should_focus {
            ui.memory_mut(|mem| mem.request_focus(edit_id));
            edit_response.request_focus();
            // SExplorer: like Explorer, select the whole folder name, or a file
            // name without its extension, so typing replaces it.
            let total = rename_state.new_name.chars().count();
            let end = if file.is_dir {
                total
            } else {
                rename_state
                    .new_name
                    .rfind('.')
                    .filter(|&i| i > 0)
                    .map(|i| rename_state.new_name[..i].chars().count())
                    .unwrap_or(total)
            };
            let mut st = egui::widgets::text_edit::TextEditState::load(ui.ctx(), edit_id)
                .unwrap_or_default();
            st.cursor
                .set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(end))));
            st.store(ui.ctx(), edit_id);
            if edit_response.has_focus() {
                rename_state.should_focus = false;
            }
        }

        // Real-time character validation
        if rename_state.new_name.len() != original_len {
            // Use the real-time validation function for each character typed
            if !filename_has_valid_characters_realtime(&rename_state.new_name) {
                // Remove invalid characters by keeping only valid ones
                let invalid_chars = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
                let mut cleaned_name = String::new();

                for ch in rename_state.new_name.chars() {
                    if !invalid_chars.contains(&ch) {
                        cleaned_name.push(ch);
                    }
                }

                // Check for reserved names
                let reserved_names = [
                    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6",
                    "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7",
                    "LPT8", "LPT9",
                ];

                let name_upper = cleaned_name.to_uppercase();
                for reserved in &reserved_names {
                    if name_upper == *reserved {
                        cleaned_name.clear(); // Clear the invalid reserved name
                    }
                }

                rename_state.new_name = cleaned_name;
                rename_state.validation_error_show = true; // Show error popup
            } else {
                // If valid, clear any existing error
                if rename_state.validation_error_show {
                    rename_state.validation_error_show = false;
                }
            }
        }

        // Show validation tooltip if error flag is set
        if rename_state.validation_error_show {
            let mut lines = vec![i18n.tr("tooltip_rename_invalid_text1")];
            if cfg!(windows) {
                lines.push(i18n.tr("tooltip_rename_invalid_text2"));
                lines.push(i18n.tr("tooltip_rename_invalid_text3"));
            } else {
                /* The same words with the one character Linux forbids. */
                let rule = i18n.tr("tooltip_rename_invalid_text2");
                if let Some((words, _)) = rule.split_once('<') {
                    lines.push(format!("{words}/"));
                }
            }
            lines.push(i18n.tr("tooltip_rename_invalid_text4"));
            let tooltip_text = lines.join("\n");

            // Calculate position above the input field
            let popup_pos = egui::pos2(edit_response.rect.left(), edit_response.rect.top() - 60.0);

            // Show error message positioned above the input field
            egui::Area::new(ui.id().with("error_popup"))
                .pivot(egui::Align2::LEFT_BOTTOM)
                .current_pos(popup_pos)
                .show(ui.ctx(), |ui| {
                    ui.set_min_width(350.0);
                    let error = error_color(ui.visuals().dark_mode);
                    egui::Frame::popup(ui.style())
                        .stroke(egui::Stroke::new(1.0, error))
                        .show(ui, |ui| {
                            ui.add_space(8.0);
                            ui.vertical_centered(|ui| {
                                ui.colored_label(error, tooltip_text);
                            });
                            ui.add_space(8.0);
                        });
                });

            // TODO: Add Windows alert sound when API compatibility is resolved
        }

        // ✅ Input handling (same pattern as tabs)
        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));

        if enter {
            let new_name = rename_state.new_name.trim().to_string();

            // Clear validation error on successful action
            rename_state.validation_error_show = false;

            action = Some(ItemViewerAction::Context(
                ItemViewerContextAction::RenameRequest(file.path.clone(), new_name),
            ));
        } else if escape {
            // Clear validation error on cancel
            rename_state.validation_error_show = false;

            action = Some(ItemViewerAction::Context(
                ItemViewerContextAction::RenameCancel,
            ));
        } else if edit_response.lost_focus() {
            // Clear validation error on focus loss
            rename_state.validation_error_show = false;

            // Matches Windows Explorer: clicking away commits the rename
            let new_name = rename_state.new_name.trim().to_string();
            action = Some(ItemViewerAction::Context(
                ItemViewerContextAction::RenameRequest(file.path.clone(), new_name),
            ));
        }
    });

    action
}

pub fn draw_filter_popup(
    ui: &mut egui::Ui,
    i18n: &I18n,
    palette: &ThemePalette,
    filter_state: &mut FilterState,
) {
    // SExplorer: the search box in the navigation row replaces Eden's filter popup.
    if crate::gui::explorer_style::EXPLORER_SEARCH_BOX {
        let _ = (i18n, palette, filter_state);
        return;
    }
    let text_edit_id = ui.id().with("filter_input");
    let popup_pos = egui::pos2(ui.clip_rect().left() + 8.0, ui.clip_rect().bottom() - 44.0);

    egui::Area::new(ui.id().with("filter_popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(popup_pos)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let (close_button, response) = ui
                    .with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        let close_button = clickable_icon(ui, AppIcon::X.regular(), palette)
                            .on_hover_text(
                                egui::RichText::new(i18n.tr("close"))
                                    .size(palette.tooltip_text_size)
                                    .color(palette.tooltip_text_color),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked();
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut filter_state.query)
                                .id(text_edit_id)
                                .desired_width(200.0)
                                .font(FontId::new(
                                    palette.text_size,
                                    egui::FontFamily::Proportional,
                                )),
                        );
                        (close_button, response)
                    })
                    .inner;

                if close_button {
                    ui.memory_mut(|mem| {
                        mem.data
                            .remove::<egui::text_edit::TextEditState>(text_edit_id)
                    });
                    *filter_state = FilterState::default();
                    return;
                }

                if !filter_state.focus_requested {
                    response.request_focus();

                    // The first typed character can seed the filter before this
                    // TextEdit exists. Initialize the cursor after that seed so the
                    // next characters continue at the end instead of being inserted
                    // before it (e.g. "windows" becoming "indowsw").
                    let mut state =
                        egui::widgets::text_edit::TextEditState::load(ui.ctx(), text_edit_id)
                            .unwrap_or_default();
                    let cursor_end = CCursor::new(filter_state.query.chars().count());
                    state
                        .cursor
                        .set_char_range(Some(CCursorRange::two(cursor_end, cursor_end)));
                    state.store(ui.ctx(), text_edit_id);

                    filter_state.focus_requested = true;
                }
            });
        });
}

pub fn paste_event() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::V,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
    }
}

/* On Linux Ctrl+V arrives as the clipboard's text, which a file list has no use for. */
#[cfg_attr(windows, allow(dead_code))]
pub fn add_paste_press(input: &mut egui::RawInput) {
    let pasted = |event: &egui::Event| matches!(event, egui::Event::Paste(_));
    if input.events.iter().any(pasted) {
        input.events.push(paste_event());
    }
}

fn is_paste_event(event: &egui::Event) -> bool {
    *event == paste_event()
}

pub fn handle_global_actions(
    ui: &mut egui::Ui,
    files: &[FileItem],
    tabbar_action: &mut Option<ItemViewerNavBarAction>,
    rename_state: &mut Option<RenameState>,
    filter_state: &mut FilterState,
    drag_state: &mut DragState,
    explorer_state: &mut ExplorerState,
    is_cut_mode: bool,
    is_drive_view: bool,
    is_recycle_bin_view: bool,
    theme_customizer_window: &mut ThemeCustomizer,
    settings_windows: &mut SettingsWindow,
    hwnd: Option<HWND>,
) -> Option<ItemViewerAction> {
    let mut action: Option<ItemViewerAction> = None;

    let is_text_edit_active = tabbar_action
        .as_ref()
        .is_some_and(|t| t.is_breadcrumb_path_edit_active);

    if theme_customizer_window.open || settings_windows.open {
        return None;
    }

    // SExplorer: any focused text box (address bar, search box) owns the keyboard.
    if rename_state.is_some() || is_text_edit_active || ui.ctx().text_edit_focused() {
        return None;
    }

    if is_cut_mode {
        let cancel_called = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if cancel_called {
            clear_clipboard_files(hwnd);
        }
    }

    if drag_state.active && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        drag_state.active = false;
        drag_state.source_items.clear();
        drag_state.start_pos = None;
    }

    let mut set_nav_action = |nav: ItemViewerNavAction| {
        if let Some(existing) = tabbar_action.as_mut() {
            existing.nav = Some(nav);
        } else {
            *tabbar_action = Some(ItemViewerNavBarAction {
                nav: Some(nav),
                ..Default::default()
            });
        }
    };

    /* With the search box, results are a normal list: every shortcut works on them. */
    if filter_state.active && !crate::gui::explorer_style::EXPLORER_SEARCH_BOX {
        let open_selected_items = || {
            if is_recycle_bin_view {
                return None;
            }

            let selected_files: Vec<PathBuf> = explorer_state
                .selected_paths
                .iter()
                .filter_map(|path| {
                    files
                        .iter()
                        .find(|file| &file.path == path && !file.is_dir)
                        .map(|_| path.clone())
                })
                .collect();

            let mut action = (!selected_files.is_empty())
                .then(|| ItemViewerAction::OpenWithDefault(selected_files));

            for directory in explorer_state
                .selected_paths
                .iter()
                .filter(|path| files.iter().any(|file| &file.path == *path && file.is_dir))
            {
                action = Some(ItemViewerAction::Open(directory.clone()));
            }

            action
        };

        let cancel = ui.input(|i| i.key_pressed(egui::Key::Escape));

        if cancel {
            let text_edit_id = ui.id().with("filter_input");
            ui.memory_mut(|mem| {
                mem.data
                    .remove::<egui::text_edit::TextEditState>(text_edit_id)
            });
            *filter_state = FilterState::default();
            return None;
        }

        let enter = ui.input(|input| !input.modifiers.alt && input.key_pressed(egui::Key::Enter));
        if enter {
            return open_selected_items();
        }

        let cut = ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::X));
        if cut && !is_drive_view && !explorer_state.selected_paths.is_empty() {
            return Some(ItemViewerAction::Context(ItemViewerContextAction::Cut(
                explorer_state.selected_paths.iter().cloned().collect(),
            )));
        }

        let (delete, permanent) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::Delete),
                deletes_for_good(input),
            )
        });
        if (delete || permanent) && !is_drive_view {
            let paths: Vec<PathBuf> = explorer_state.selected_paths.iter().cloned().collect();

            if !paths.is_empty() {
                return Some(ItemViewerAction::Context(ItemViewerContextAction::Delete {
                    paths,
                    permanent,
                }));
            }
        }

        return None;
    }

    ui.input(|i| {
        for event in &i.events {
            match event {
                egui::Event::Copy => {
                    if !is_recycle_bin_view
                        && !is_drive_view
                        && !explorer_state.selected_paths.is_empty()
                    {
                        action = Some(ItemViewerAction::Context(ItemViewerContextAction::Copy(
                            explorer_state.selected_paths.iter().cloned().collect(),
                        )));
                    }
                }
                /* egui reads Shift+Delete as the old shortcut for Cut. On files it deletes
                them for good, after Windows has asked. */
                egui::Event::Cut if i.modifiers.shift && !i.modifiers.command => {
                    if !is_drive_view && !explorer_state.selected_paths.is_empty() {
                        action = Some(ItemViewerAction::Context(ItemViewerContextAction::Delete {
                            paths: explorer_state.selected_paths.iter().cloned().collect(),
                            permanent: true,
                        }));
                    }
                }
                egui::Event::Cut => {
                    if !is_drive_view && !explorer_state.selected_paths.is_empty() {
                        action = Some(ItemViewerAction::Context(ItemViewerContextAction::Cut(
                            explorer_state.selected_paths.iter().cloned().collect(),
                        )));
                    }
                }
                _ => {}
            }
        }
    });
    ui.input(|i| {
        let alt = i.modifiers.alt;

        if i.pointer.button_pressed(egui::PointerButton::Extra1)
            || (alt && i.key_pressed(egui::Key::ArrowLeft))
            || i.key_pressed(egui::Key::Backspace)
        {
            set_nav_action(ItemViewerNavAction::Back);
        }
        if i.pointer.button_pressed(egui::PointerButton::Extra2)
            || (alt && i.key_pressed(egui::Key::ArrowRight))
        {
            set_nav_action(ItemViewerNavAction::Forward);
        }
        if alt && i.key_pressed(egui::Key::ArrowUp) {
            set_nav_action(ItemViewerNavAction::Up);
        }

        if !alt && i.key_pressed(egui::Key::Enter) {
            if is_recycle_bin_view {
                return;
            }
            if let Some(a) = enter_action(files, &explorer_state.selected_paths) {
                action = Some(a);
            }
        }
        if i.modifiers.command && i.key_pressed(egui::Key::A) {
            action = Some(ItemViewerAction::SelectAll);
        }
        if i.modifiers.command && !i.modifiers.shift && i.key_pressed(egui::Key::Z) {
            action = Some(ItemViewerAction::Undo);
        }
        /* Explorer redoes with Ctrl+Y, and also accepts Ctrl+Shift+Z. */
        if i.modifiers.command
            && (i.key_pressed(egui::Key::Y) || (i.modifiers.shift && i.key_pressed(egui::Key::Z)))
        {
            action = Some(ItemViewerAction::Redo);
        }
        if i.events.iter().any(is_paste_event) && !is_recycle_bin_view && !is_drive_view {
            action = Some(ItemViewerAction::Context(ItemViewerContextAction::Paste));
        }
        if i.modifiers.command && i.modifiers.shift && i.key_pressed(egui::Key::C) {
            if is_recycle_bin_view || is_drive_view {
                return;
            }
            let mut paths: Vec<PathBuf> = explorer_state.selected_paths.iter().cloned().collect();
            if !paths.is_empty() {
                paths.sort();
                action = Some(ItemViewerAction::Context(
                    ItemViewerContextAction::CopyPath(paths),
                ));
            }
        }
        if i.key_pressed(egui::Key::Delete) {
            if is_drive_view {
                return;
            }
            let paths: Vec<PathBuf> = explorer_state.selected_paths.iter().cloned().collect();

            if paths.is_empty() {
                return;
            }

            action = Some(ItemViewerAction::Context(ItemViewerContextAction::Delete {
                paths,
                permanent: deletes_for_good(i),
            }));
        }
    });

    let mut start_filter = String::new();

    ui.input(|i| {
        if i.modifiers.command || i.modifiers.ctrl || i.modifiers.alt {
            return;
        }

        // IME integrations may emit both a regular Text event and an IME Commit
        // event for the same input. Prefer the commit event so the first filter
        // frame cannot append the same text twice or in a different order.
        let mut has_ime_commit = false;
        for event in &i.events {
            if let egui::Event::Ime(egui::ImeEvent::Commit(text)) = event {
                if text.chars().all(|c| !c.is_control()) {
                    start_filter.push_str(text);
                }
                has_ime_commit = true;
            }
        }

        if !has_ime_commit {
            for event in &i.events {
                if let egui::Event::Text(text) = event {
                    if text.chars().all(|c| !c.is_control()) {
                        start_filter.push_str(text);
                    }
                }
            }
        }
    });

    if !start_filter.is_empty() {
        if crate::gui::explorer_style::EXPLORER_SEARCH_BOX {
            /* What was typed less than a second ago still counts. */
            let now = ui.input(|i| i.time);
            let id = egui::Id::new("sx_type_ahead");
            let (mut typed, last): (String, f64) =
                ui.ctx().data_mut(|d| d.get_temp(id)).unwrap_or_default();
            if now - last > 1.0 {
                typed.clear();
            }
            let visible = &filter_state.cached_indices;
            let focus = explorer_state.selection_focus;
            /* A space that begins nothing selects what has the focus. */
            if typed.is_empty() && start_filter == " " {
                return match focus.and_then(|row| files.get(*visible.get(row)?)) {
                    Some(file) if !explorer_state.selected_paths.contains(&file.path) => {
                        Some(ItemViewerAction::Select(file.path.clone()))
                    }
                    _ => action,
                };
            }
            typed.push_str(&start_filter);
            ui.ctx()
                .data_mut(|d| d.insert_temp(id, (typed.clone(), now)));
            let names: Vec<&str> = visible
                .iter()
                .filter_map(|&i| files.get(i))
                .map(|file| file.name.as_str())
                .collect();
            let current = focus.filter(|&row| {
                visible
                    .get(row)
                    .and_then(|&i| files.get(i))
                    .is_some_and(|file| explorer_state.selected_paths.contains(&file.path))
            });
            if let Some(row) = type_ahead_target(&typed, &names, current)
                && let Some(file) = visible.get(row).and_then(|&i| files.get(i))
            {
                explorer_state.pending_selection_paths = Some(vec![file.path.clone()]);
            }
            return action;
        }
        filter_state.active = true;
        filter_state.query.push_str(&start_filter);
        filter_state.last_input_time = ui.input(|i| i.time);
        return None;
    }

    action
}

pub fn draw_item_viewer_header(
    i18n: &I18n,
    header: &mut egui_extras::TableRow<'_, '_>,
    is_drive_view: bool,
    is_recycle_bin_view: bool,
    ordered_columns: &[ItemViewerHeaderColumn],
    filtered_indices: &[usize],
    files: &[FileItem],
    sort_keys: &[SortKey],
    palette: &crate::gui::theme::ThemePalette,
    explorer_state: &mut ExplorerState,
    column_state: &ItemViewerColumnState,
) -> Option<ItemViewerAction> {
    let font_id = FontId::new(palette.text_size, FontFamily::Proportional);
    let mut action: Option<ItemViewerAction> = None;

    if !is_drive_view && crate::gui::explorer_style::SHOW_CHECKBOX_COLUMN {
        header.col(|ui| {
            let mut all_selected = !filtered_indices.is_empty()
                && filtered_indices
                    .iter()
                    .all(|&i| explorer_state.selected_paths.contains(&files[i].path));

            ui.scope(|ui| {
                apply_checkbox_colors(ui, palette, all_selected);
                if draw_checkbox(ui, palette, &mut all_selected, "select_all").clicked() {
                    action = Some(if all_selected {
                        ItemViewerAction::SelectAll
                    } else {
                        ItemViewerAction::DeselectAll
                    });
                }
            });
        });
    }

    for &column in ordered_columns {
        let label = match column {
            ItemViewerHeaderColumn::Name => i18n.tr("explorer_cols_name"),
            ItemViewerHeaderColumn::OriginalDirectory => {
                i18n.tr("explorer_cols_original_directory")
            }
            ItemViewerHeaderColumn::Type => i18n.tr("explorer_cols_type"),
            ItemViewerHeaderColumn::Size => i18n.tr("explorer_cols_size"),
            ItemViewerHeaderColumn::Modified => i18n.tr("explorer_cols_modified"),
            ItemViewerHeaderColumn::Created => i18n.tr("explorer_cols_created"),
            ItemViewerHeaderColumn::Usage => i18n.tr("explorer_cols_usage"),
            ItemViewerHeaderColumn::Deleted => i18n.tr("explorer_cols_deleted"),
            ItemViewerHeaderColumn::Tags => i18n.tr("explorer_cols_tags"),
        };
        draw_header_cell(
            header,
            i18n,
            palette,
            &font_id,
            sort_keys,
            column,
            label,
            &mut action,
            column_state,
            is_drive_view,
            is_recycle_bin_view,
        );
    }

    action
}

fn draw_header_cell(
    header: &mut egui_extras::TableRow<'_, '_>,
    i18n: &I18n,
    palette: &crate::gui::theme::ThemePalette,
    font_id: &FontId,
    sort_keys: &[SortKey],
    column: ItemViewerHeaderColumn,
    label: String,
    action: &mut Option<ItemViewerAction>,
    column_state: &ItemViewerColumnState,
    is_drive_view: bool,
    is_recycle_bin_view: bool,
) {
    let column_action = match column {
        ItemViewerHeaderColumn::Name => Some(SortColumn::Name),
        ItemViewerHeaderColumn::OriginalDirectory if is_recycle_bin_view => {
            Some(SortColumn::OriginalDirectory)
        }
        ItemViewerHeaderColumn::Type => Some(SortColumn::Type),
        ItemViewerHeaderColumn::Size => Some(SortColumn::Size),
        ItemViewerHeaderColumn::Modified if !is_drive_view => Some(SortColumn::Modified),
        ItemViewerHeaderColumn::Created if !is_drive_view => Some(SortColumn::Created),
        ItemViewerHeaderColumn::Deleted if is_recycle_bin_view => Some(SortColumn::Deleted),
        ItemViewerHeaderColumn::Tags if !is_drive_view && !is_recycle_bin_view => {
            Some(SortColumn::Tags)
        }
        _ => None,
    };

    header.col(|ui| {
        let cell_id = ui.id().with(("itemviewer_header_cell", column));
        let cell_resp = ui.interact(ui.max_rect(), cell_id, egui::Sense::click());
        // SExplorer: File Explorer header cell. Label on the left, a hairline on
        // the right, and the sort chevron centered along the top edge.
        let xc = crate::gui::explorer_style::colors(ui.visuals().dark_mode);
        let cell = ui.max_rect();
        let sort_key =
            column_action.and_then(|column| sort_keys.iter().find(|key| key.column == column));
        if cell_resp.hovered() {
            ui.painter().rect_filled(cell, 0.0, xc.hover);
        }
        // Explorer keeps every header label left-aligned, Size included.
        let right_aligned = false;
        let _ = font_id;
        if right_aligned {
            ui.painter().text(
                egui::pos2(cell.right() - 8.0, cell.center().y + 1.0),
                egui::Align2::RIGHT_CENTER,
                &label,
                crate::gui::explorer_style::text_font(),
                xc.text_detail,
            );
        } else {
            let inset = match column {
                ItemViewerHeaderColumn::Name => {
                    crate::gui::explorer_style::density().name_header_inset
                }
                _ => 0.0,
            };
            ui.painter().text(
                egui::pos2(cell.left() + CELL_PADDING + inset, cell.top() + 12.0),
                egui::Align2::LEFT_CENTER,
                &label,
                crate::gui::explorer_style::text_font(),
                xc.text_detail,
            );
        }
        ui.painter().vline(
            cell.right().round() - 0.5,
            cell.top()..=(cell.top() + 25.0),
            egui::Stroke::new(1.0, xc.header_divider),
        );
        if let Some(key) = sort_key {
            let g = if key.ascending {
                crate::gui::explorer_style::glyph::SORT_UP
            } else {
                crate::gui::explorer_style::glyph::SORT_DOWN
            };
            crate::gui::explorer_style::paint_glyph(
                ui.painter(),
                egui::Rect::from_center_size(
                    egui::pos2(cell.center().x, cell.top() + 3.0),
                    egui::vec2(10.0, 6.0),
                ),
                g,
                7.0,
                xc.text_secondary,
            );
        }
        let _ = palette;

        if cell_resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
        }
        if cell_resp.clicked()
            && let Some(col) = column_action
        {
            let modifiers = ui.input(|input| input.modifiers);
            *action = Some(ItemViewerAction::Sort {
                column: col,
                additive: modifiers.shift,
                remove: modifiers.ctrl,
            });
        }
        Popup::context_menu(&cell_resp)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                draw_header_context_menu(
                    ui,
                    i18n,
                    Some(column),
                    column_state,
                    action,
                    is_drive_view,
                    is_recycle_bin_view,
                );
            });
    });
}

/* Explorer's column header menu: fit commands, then every column it can show with a
check on the visible ones, then the ways to move the clicked column. */
pub(crate) fn draw_header_context_menu(
    ui: &mut egui::Ui,
    i18n: &I18n,
    clicked_column: Option<ItemViewerHeaderColumn>,
    column_state: &ItemViewerColumnState,
    action: &mut Option<ItemViewerAction>,
    is_drive_view: bool,
    is_recycle_bin_view: bool,
) {
    use crate::gui::explorer_style::{self as xs, glyph};
    let xc = xs::colors(ui.visuals().dark_mode);
    ui.set_min_width(260.0);
    ui.set_max_width(260.0);
    ui.spacing_mut().item_spacing.y = 0.0;

    if let Some(column) = clicked_column
        && win11_menu_item(
            ui,
            &xc,
            None,
            &i18n.tr("itemviewer_size_column_to_fit"),
            None,
            true,
        )
    {
        *action = Some(ItemViewerAction::FitColumn(column));
        ui.close();
    }
    if win11_menu_item(
        ui,
        &xc,
        None,
        &i18n.tr("itemviewer_size_all_columns_to_fit"),
        None,
        true,
    ) {
        *action = Some(ItemViewerAction::FitAllColumns);
        ui.close();
    }
    win11_menu_separator(ui, &xc);

    use ItemViewerHeaderColumn as Col;
    let columns: &[(Col, &str, bool)] = if is_drive_view {
        &[
            (Col::Name, "explorer_cols_name", false),
            (Col::Type, "explorer_cols_type", true),
            (Col::Size, "explorer_cols_size", true),
            (Col::Usage, "explorer_cols_usage", false),
        ]
    } else if is_recycle_bin_view {
        &[
            (Col::Name, "explorer_cols_name", false),
            (
                Col::OriginalDirectory,
                "explorer_cols_original_directory",
                false,
            ),
            (Col::Deleted, "explorer_cols_deleted", false),
            (Col::Size, "explorer_cols_size", true),
            (Col::Type, "explorer_cols_type", true),
            (Col::Created, "explorer_cols_created", true),
        ]
    } else {
        &[
            (Col::Name, "explorer_cols_name", false),
            (Col::Modified, "explorer_cols_modified", true),
            (Col::Type, "explorer_cols_type", true),
            (Col::Size, "explorer_cols_size", true),
            (Col::Created, "explorer_cols_created", true),
            (Col::Tags, "explorer_cols_tags", true),
        ]
    };
    for &(column, key, toggleable) in columns {
        let visible = !toggleable
            || column_state.is_column_visible(is_drive_view, is_recycle_bin_view, column);
        let mark = visible.then_some(glyph::CHECK);
        if win11_menu_item(ui, &xc, mark, &i18n.tr(key), None, toggleable) {
            *action = Some(ItemViewerAction::ToggleColumnVisibility(column));
            ui.close();
        }
    }

    let Some(column) = clicked_column.filter(|c| *c != Col::Name) else {
        return;
    };
    let order = column_state.order(is_drive_view, is_recycle_bin_view);
    let index = order.iter().position(|c| *c == column);
    let can_left = index.is_some_and(|i| i > 0);
    let can_right = index.is_some_and(|i| i + 1 < order.len());
    win11_menu_separator(ui, &xc);
    let moves = [
        (
            "itemviewer_column_move_left",
            can_left,
            ItemViewerAction::MoveColumnLeft(column),
        ),
        (
            "itemviewer_column_move_right",
            can_right,
            ItemViewerAction::MoveColumnRight(column),
        ),
        (
            "itemviewer_column_move_to_start",
            can_left,
            ItemViewerAction::MoveColumnToStart(column),
        ),
        (
            "itemviewer_column_move_to_end",
            can_right,
            ItemViewerAction::MoveColumnToEnd(column),
        ),
    ];
    for (key, enabled, move_action) in moves {
        if win11_menu_item(ui, &xc, None, &i18n.tr(key), None, enabled) {
            *action = Some(move_action);
            ui.close();
        }
    }
}

/* What is hidden, filtered out or gone must not stay selected, or Delete would reach it. */
pub fn keep_visible_selection(state: &mut ExplorerState, files: &[FileItem], visible: &[usize]) {
    if state.selected_paths.is_empty() {
        return;
    }
    let mut left = std::mem::take(&mut state.selected_paths);
    for file in visible.iter().filter_map(|&i| files.get(i)) {
        if left.is_empty() {
            break;
        }
        if let Some(path) = left.take(&file.path) {
            state.selected_paths.insert(path);
        }
    }
}

/* An open rename box keeps the keys to itself, also when its item is gone and nothing shows
it any more. An item that was just made may exist before it is listed. */
pub fn end_rename_of_missing(rename_state: &mut Option<RenameState>, files: &[FileItem]) {
    if rename_state.as_ref().is_some_and(|rename| {
        !files.iter().any(|file| file.path == rename.path)
            && rename.path.symlink_metadata().is_err()
    }) {
        *rename_state = None;
    }
}

/* The rows Shift and the arrow keys go on from are kept as positions. Before the visible
items change, these remember what stood there; afterwards they find it again. */
pub fn remember_rows(state: &mut ExplorerState, files: &[FileItem], visible: &[usize]) {
    let known = |row: Option<usize>, old: Option<(usize, PathBuf)>| {
        let row = row?;
        match old {
            Some(old) if old.0 == row => Some(old),
            _ => Some((row, files.get(*visible.get(row)?)?.path.clone())),
        }
    };
    state.anchor_item = known(state.selection_anchor, state.anchor_item.take());
    state.focus_item = known(state.selection_focus, state.focus_item.take());
}

/* An item that is gone leaves its place to the one that follows, as in Explorer. */
pub fn restore_rows(state: &mut ExplorerState, files: &[FileItem], visible: &[usize]) {
    let anchor = state.anchor_item.take();
    let focus = state.focus_item.take();
    let mut found = [None, None];
    if anchor.is_some() || focus.is_some() {
        for (row, file) in visible.iter().filter_map(|&i| files.get(i)).enumerate() {
            for (item, slot) in [&anchor, &focus].into_iter().zip(&mut found) {
                if slot.is_none() && item.as_ref().is_some_and(|(_, path)| *path == file.path) {
                    *slot = Some(row);
                }
            }
            if found.iter().all(Option::is_some) {
                break;
            }
        }
    }
    let settled = |row: Option<usize>, item: Option<(usize, PathBuf)>, now: Option<usize>| {
        let row = row?;
        let same = item.is_some_and(|(old, _)| old == row);
        let row = now.filter(|_| same).unwrap_or(row);
        Some(row.min(visible.len().checked_sub(1)?))
    };
    state.selection_anchor = settled(state.selection_anchor, anchor, found[0]);
    state.selection_focus = settled(state.selection_focus, focus, found[1]);
}

// Row index of `path` within the displayed (filtered) list. Falls back to the
// position in `files` only when the filtered index list has not been built yet.
pub fn filtered_row_index(
    files: &[FileItem],
    cached_indices: &[usize],
    path: &std::path::Path,
) -> Option<usize> {
    if cached_indices.is_empty() {
        return files.iter().position(|f| f.path == path);
    }
    cached_indices.iter().position(|&i| files[i].path == path)
}

/* What pressing keys did: the selection it asks for, and the row to bring into view. */
#[derive(Default)]
pub struct KeyMove {
    pub action: Option<ItemViewerAction>,
    pub reveal: Option<usize>,
}

/* Where a key leads in a list with one item per row. */
pub fn list_step(key: egui::Key, from: usize, count: usize, page: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let to = match key {
        egui::Key::ArrowUp => from.saturating_sub(1),
        egui::Key::ArrowDown => from + 1,
        egui::Key::PageUp => from.saturating_sub(page.max(1)),
        egui::Key::PageDown => from.saturating_add(page.max(1)),
        egui::Key::Home => 0,
        egui::Key::End => last,
        _ => return None,
    };
    Some(to.min(last))
}

/* Moves through a list as Explorer does: alone a key takes the selection along, Shift
stretches it from where it began, Ctrl moves only the focus, and Ctrl with Space selects or
deselects what has the focus. `step` knows how the view is laid out. */
pub fn handle_keyboard_navigation(
    ctx: &egui::Context,
    visible: &[usize],
    files: &[FileItem],
    is_drive_view: bool,
    step: impl Fn(egui::Key, usize) -> Option<usize>,
    state: &mut ExplorerState,
) -> KeyMove {
    let mut result = KeyMove::default();
    let item = |row: usize| visible.get(row).and_then(|&i| files.get(i));
    let selectable = |row: usize| {
        item(row).is_some_and(|f| !is_drive_view || !is_raw_physical_drive_path(&f.path))
    };
    /* Every press counts: a slow frame can hold several of a key that repeats. */
    let presses: Vec<(egui::Key, egui::Modifiers)> = ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } if !modifiers.alt => Some((*key, *modifiers)),
                _ => None,
            })
            .collect()
    });
    if presses.is_empty() || visible.is_empty() {
        return result;
    }

    let mut focus = state
        .selection_focus
        .filter(|&row| item(row).is_some())
        .or_else(|| {
            let selected = &state.selected_paths;
            (0..visible.len()).find(|&r| item(r).is_some_and(|f| selected.contains(&f.path)))
        });
    for (key, modifiers) in presses {
        let command = modifiers.ctrl || modifiers.command;
        if key == egui::Key::Space && command {
            let Some(file) = focus.and_then(item) else {
                continue;
            };
            result.action = Some(if state.selected_paths.contains(&file.path) {
                ItemViewerAction::Deselect(file.path.clone())
            } else {
                ItemViewerAction::Select(file.path.clone())
            });
            state.selection_anchor = focus;
            state.selection_focus = focus;
            state.focus_ring = true;
            continue;
        }
        let backwards = matches!(
            key,
            egui::Key::ArrowUp | egui::Key::ArrowLeft | egui::Key::PageUp | egui::Key::Home
        );
        let from_end = matches!(key, egui::Key::ArrowUp | egui::Key::End);
        let target = match focus {
            Some(row) => step(key, row),
            None => step(key, 0).map(|_| if from_end { visible.len() - 1 } else { 0 }),
        };
        let Some(target) = target else {
            continue;
        };
        let ahead = || (target..visible.len()).find(|&row| selectable(row));
        let behind = || (0..=target).rev().find(|&row| selectable(row));
        let target = if backwards {
            behind().or_else(ahead)
        } else {
            ahead().or_else(behind)
        };
        let Some(target) = target else {
            continue;
        };

        if modifiers.shift {
            let anchor = state
                .selection_anchor
                .filter(|&row| item(row).is_some())
                .or(focus)
                .unwrap_or(target);
            let mut paths = paths_between(visible, files, anchor, target);
            if is_drive_view {
                paths.retain(|path| !is_raw_physical_drive_path(path));
            }
            if command {
                paths.extend(state.selected_paths.iter().cloned());
            }
            result.action = Some(ItemViewerAction::RangeSelect(paths));
            state.selection_anchor = Some(anchor);
        } else if !command {
            result.action =
                item(target).map(|file| ItemViewerAction::ReplaceSelection(file.path.clone()));
            state.selection_anchor = Some(target);
        }
        state.focus_ring = command;
        state.selection_focus = Some(target);
        focus = Some(target);
        result.reveal = Some(target);
    }
    result
}

fn paths_between(visible: &[usize], files: &[FileItem], a: usize, b: usize) -> Vec<PathBuf> {
    let (first, last) = (a.min(b), a.max(b));
    visible
        .iter()
        .skip(first)
        .take(last - first + 1)
        .filter_map(|&i| files.get(i))
        .map(|file| file.path.clone())
        .collect()
}

/* Where to scroll so that `row` shows, or nothing when it already does. The list moves no
further than it must, except for an item it was asked to show, which it puts in the middle. */
pub fn scroll_to_show(
    row: egui::Rangef,
    offset: f32,
    view: f32,
    in_the_middle: bool,
) -> Option<f32> {
    if row.min >= offset && row.max <= offset + view {
        return None;
    }
    Some(if in_the_middle {
        (row.center() - view / 2.0).max(0.0)
    } else if row.min < offset || row.span() > view {
        row.min.max(0.0)
    } else {
        row.max - view
    })
}

/* Selects what the app asked for: a new, renamed or pasted item, or the folder that was
just left. Returns its row once it is there. */
pub fn take_wanted_selection(
    state: &mut ExplorerState,
    files: &[FileItem],
    visible: &[usize],
    is_loading: bool,
) -> Option<usize> {
    let rows_of = |wanted: &[PathBuf]| -> Vec<(usize, PathBuf)> {
        let wanted: std::collections::HashSet<&Path> =
            wanted.iter().map(PathBuf::as_path).collect();
        visible
            .iter()
            .filter_map(|&i| files.get(i))
            .enumerate()
            .filter(|(_, file)| wanted.contains(file.path.as_path()))
            .map(|(row, file)| (row, file.path.clone()))
            .collect()
    };
    if let Some(wanted) = &state.pending_selection_paths {
        let found = rows_of(wanted);
        let complete = found.len() >= wanted.len() || !is_loading;
        if let (true, Some(first), Some(last)) = (complete, found.first(), found.last()) {
            let (first, last) = (first.0, last.0);
            state.selected_paths = found.into_iter().map(|(_, path)| path).collect();
            state.selection_anchor = Some(first);
            state.selection_focus = Some(last);
            state.focus_ring = false;
            state.pending_selection_paths = None;
            return Some(first);
        }
    }
    let wanted = state.navigation_selection.clone()?;
    let chosen_meanwhile = state.selected_paths.iter().any(|path| *path != wanted);
    if !is_loading || chosen_meanwhile {
        state.navigation_selection = None;
    }
    if chosen_meanwhile {
        return None;
    }
    let (row, path) = rows_of(&[wanted]).pop()?;
    let is_new = state.selected_paths.insert(path) || state.selection_focus != Some(row);
    state.selection_anchor = Some(row);
    state.selection_focus = Some(row);
    is_new.then_some(row)
}

pub fn handle_row_click(
    row: usize,
    file: &FileItem,
    modifiers: egui::Modifiers,
    visible: &[usize],
    files: &[FileItem],
    drag_state: &DragState,
    state: &mut ExplorerState,
) -> Option<ItemViewerAction> {
    if drag_state.active {
        return None;
    }
    state.focus_ring = false;
    if modifiers.shift {
        /* Without a click before it, Shift starts at the top, as in Explorer. */
        let anchor = state
            .selection_anchor
            .or(state.selection_focus)
            .filter(|&anchor| anchor < visible.len())
            .unwrap_or(0);
        let mut paths = paths_between(visible, files, anchor, row);
        if modifiers.ctrl {
            paths.extend(state.selected_paths.iter().cloned());
        }
        state.selection_anchor = Some(anchor);
        state.selection_focus = Some(row);
        return Some(ItemViewerAction::RangeSelect(paths));
    }
    state.selection_anchor = Some(row);
    state.selection_focus = Some(row);
    let path = file.path.clone();
    Some(if !modifiers.ctrl {
        ItemViewerAction::ReplaceSelection(path)
    } else if state.selected_paths.contains(&path) {
        ItemViewerAction::Deselect(path)
    } else {
        ItemViewerAction::Select(path)
    })
}

/* The next item whose name begins with what was typed, starting below the one in use.
Pressing one letter again and again walks through everything that begins with it. */
pub fn type_ahead_target(typed: &str, names: &[&str], current: Option<usize>) -> Option<usize> {
    let typed = typed.to_lowercase();
    let first = typed.chars().next()?;
    let starts = |wanted: &str, row: usize| names[row].to_lowercase().starts_with(wanted);
    let from = |start: usize| (0..names.len()).map(move |k| (start + k) % names.len());
    let next = current.map_or(0, |row| row + 1);
    let one_letter = typed.chars().count() == 1;
    let start = if one_letter {
        next
    } else {
        current.unwrap_or(0)
    };
    from(start).find(|&row| starts(&typed, row)).or_else(|| {
        let repeated = typed.chars().all(|c| c == first);
        repeated
            .then(|| from(next).find(|&row| starts(&first.to_string(), row)))
            .flatten()
    })
}

// Action for a plain (unmodified) double-click on a row. Opening requires a
// real double-click; a single click only selects.
pub fn double_click_action(
    file: &FileItem,
    modifiers: egui::Modifiers,
    is_recycle_bin_view: bool,
) -> Option<ItemViewerAction> {
    if is_recycle_bin_view || modifiers.shift || modifiers.ctrl || modifiers.command {
        return None;
    }
    Some(if file.is_dir {
        ItemViewerAction::Open(file.path.clone())
    } else {
        ItemViewerAction::OpenWithDefault(vec![file.path.clone()])
    })
}

// Action for Enter with the current selection. Deterministic rule: if any
// selected file exists, open all selected files with their default program;
// otherwise open the first selected folder in view order.
pub fn enter_action(
    files: &[FileItem],
    selected_paths: &std::collections::HashSet<PathBuf>,
) -> Option<ItemViewerAction> {
    let selected: Vec<&FileItem> = files
        .iter()
        .filter(|f| selected_paths.contains(&f.path))
        .collect();
    let file_paths: Vec<PathBuf> = selected
        .iter()
        .filter(|f| !f.is_dir)
        .map(|f| f.path.clone())
        .collect();
    if !file_paths.is_empty() {
        return Some(ItemViewerAction::OpenWithDefault(file_paths));
    }
    selected
        .iter()
        .find(|f| f.is_dir)
        .map(|f| ItemViewerAction::Open(f.path.clone()))
}

pub fn draw_table_text(
    ui: &mut egui::Ui,
    layout: &ItemViewerLayout,
    text: &str,
    font_id: &egui::FontId,
    color: egui::Color32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), layout.row_height),
        egui::Sense::hover(),
    );

    // Size is right-aligned, everything else starts at the left.
    let right = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(egui::Id::new(TABLE_TEXT_RIGHT_KEY)))
        .unwrap_or(false);
    let (display_text, _) = truncate_item_text(
        ui,
        text,
        (rect.width() - CELL_PADDING * 2.0).max(0.0),
        font_id,
        color,
    );
    if right {
        ui.painter().text(
            egui::pos2(rect.right() - CELL_PADDING, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            display_text,
            font_id.clone(),
            color,
        );
    } else {
        ui.painter().text(
            egui::pos2(rect.left() + CELL_PADDING, rect.center().y),
            egui::Align2::LEFT_CENTER,
            display_text,
            font_id.clone(),
            color,
        );
    }

    response.on_hover_cursor(egui::CursorIcon::Default)
}

const TABLE_TEXT_RIGHT_KEY: &str = "sexplorer_table_text_right";

fn draw_table_text_right(
    ui: &mut egui::Ui,
    layout: &ItemViewerLayout,
    text: &str,
    font_id: &egui::FontId,
    color: egui::Color32,
) -> egui::Response {
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(TABLE_TEXT_RIGHT_KEY), true));
    let r = draw_table_text(ui, layout, text, font_id, color);
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new(TABLE_TEXT_RIGHT_KEY), false));
    r
}

#[allow(clippy::too_many_arguments)]
pub fn compute_item_viewer_column_layout(
    ui: &mut egui::Ui,
    i18n: &I18n,
    column_state: &mut ItemViewerColumnState,
    filter_state: &FilterState,
    files: &[FileItem],
    folder_sizes: &HashMap<PathBuf, ItemViewerFolderSizeState>,
    is_drive_view: bool,
    is_recycle_bin_view: bool,
    show_item_viewer_icons: bool,
    palette: &ThemePalette,
    font_id: &FontId,
    file_type_cache: &mut HashMap<String, String>,
    file_size_text_cache: &mut HashMap<PathBuf, (u64, String)>,
    folder_size_text_cache: &mut HashMap<PathBuf, (u64, bool, String)>,
    drive_size_text_cache: &mut HashMap<PathBuf, (u64, u64, String)>,
    viewport_width: f32,
) -> ItemViewerColumnLayout {
    let fit_request = column_state.pending_fit_request.take();
    let ordered_columns = column_state.visible_order(is_drive_view, is_recycle_bin_view);

    let mut column_sizes_changed = false;
    let current_width = viewport_width.max(1.0);

    // Handle any pending auto-fit request. The calculated widths are stored
    // back into column_state so they persist across frames and column reordering.
    if let Some(fit_request) = fit_request {
        let widths = compute_item_viewer_column_widths(
            ui,
            i18n,
            files,
            &filter_state.cached_indices,
            folder_sizes,
            is_drive_view,
            show_item_viewer_icons,
            palette,
            font_id,
            file_type_cache,
            file_size_text_cache,
            folder_size_text_cache,
            drive_size_text_cache,
        );

        match fit_request {
            ItemViewerColumnFitRequest::All => {
                column_state.set_all_column_widths(is_drive_view, is_recycle_bin_view, &widths);

                column_sizes_changed = true;
            }

            ItemViewerColumnFitRequest::Column(column) => {
                let width = match column {
                    ItemViewerHeaderColumn::Name => widths.name,
                    ItemViewerHeaderColumn::OriginalDirectory => widths.original_directory_width,
                    ItemViewerHeaderColumn::Type => widths.type_width,
                    ItemViewerHeaderColumn::Size => widths.size_width,
                    ItemViewerHeaderColumn::Tags => widths.tags_width,
                    ItemViewerHeaderColumn::Modified => widths.modified_width,
                    ItemViewerHeaderColumn::Created => widths.created_width,
                    ItemViewerHeaderColumn::Deleted => widths.deleted_width,
                    ItemViewerHeaderColumn::Usage => widths.usage_width,
                };

                column_state.set_column_width(is_drive_view, is_recycle_bin_view, column, width);

                column_sizes_changed = true;
            }
        }

        column_state.layout_generation = column_state.layout_generation.wrapping_add(1);
    }

    // Default widths are only used when a column has never been explicitly
    // sized or fitted.
    let _ = current_width;
    let default_name_width = 260.0;
    let default_type_width = 120.0;

    let default_size_width = if is_drive_view { 150.0 } else { 80.0 };

    let default_modified_width = 144.0;
    let default_created_width = 144.0;
    let default_deleted_width = (current_width * 0.20).max(100.0);
    let default_usage_width = (current_width * 0.20).max(150.0);
    let default_original_directory_width = (current_width * 0.20).max(200.0);
    let default_tags_width = (current_width * 0.035).max(35.0);

    let name_width = column_state
        .column_width(
            is_drive_view,
            is_recycle_bin_view,
            ItemViewerHeaderColumn::Name,
        )
        .unwrap_or(default_name_width);

    let original_directory_width =
        if ordered_columns.contains(&ItemViewerHeaderColumn::OriginalDirectory) {
            column_state
                .column_width(
                    is_drive_view,
                    is_recycle_bin_view,
                    ItemViewerHeaderColumn::OriginalDirectory,
                )
                .unwrap_or(default_original_directory_width)
        } else {
            0.0
        };

    let type_width = if ordered_columns.contains(&ItemViewerHeaderColumn::Type) {
        column_state
            .column_width(
                is_drive_view,
                is_recycle_bin_view,
                ItemViewerHeaderColumn::Type,
            )
            .unwrap_or(default_type_width)
    } else {
        0.0
    };

    let size_width = if ordered_columns.contains(&ItemViewerHeaderColumn::Size) {
        column_state
            .column_width(
                is_drive_view,
                is_recycle_bin_view,
                ItemViewerHeaderColumn::Size,
            )
            .unwrap_or(default_size_width)
    } else {
        0.0
    };

    let tags_width = if ordered_columns.contains(&ItemViewerHeaderColumn::Tags) {
        column_state
            .column_width(
                is_drive_view,
                is_recycle_bin_view,
                ItemViewerHeaderColumn::Tags,
            )
            .unwrap_or(default_tags_width)
    } else {
        0.0
    };

    let usage_width = if ordered_columns.contains(&ItemViewerHeaderColumn::Usage) {
        column_state
            .column_width(
                is_drive_view,
                is_recycle_bin_view,
                ItemViewerHeaderColumn::Usage,
            )
            .unwrap_or(default_usage_width)
    } else {
        0.0
    };

    let modified_width = if ordered_columns.contains(&ItemViewerHeaderColumn::Modified) {
        column_state
            .column_width(
                is_drive_view,
                is_recycle_bin_view,
                ItemViewerHeaderColumn::Modified,
            )
            .unwrap_or(default_modified_width)
    } else {
        0.0
    };

    let created_width = if ordered_columns.contains(&ItemViewerHeaderColumn::Created) {
        column_state
            .column_width(
                is_drive_view,
                is_recycle_bin_view,
                ItemViewerHeaderColumn::Created,
            )
            .unwrap_or(default_created_width)
    } else {
        0.0
    };

    let deleted_width = if ordered_columns.contains(&ItemViewerHeaderColumn::Deleted) {
        column_state
            .column_width(
                is_drive_view,
                is_recycle_bin_view,
                ItemViewerHeaderColumn::Deleted,
            )
            .unwrap_or(default_deleted_width)
    } else {
        0.0
    };

    ItemViewerColumnLayout {
        ordered_columns,
        name_width,
        type_width,
        size_width,
        tags_width,
        usage_width,
        modified_width,
        created_width,
        deleted_width,
        original_directory_width,
        column_sizes_changed,
    }
}

fn compute_item_viewer_column_widths(
    ui: &mut egui::Ui,
    i18n: &I18n,
    files: &[FileItem],
    filtered_indices: &[usize],
    folder_sizes: &HashMap<PathBuf, ItemViewerFolderSizeState>,
    is_drive_view: bool,
    show_item_viewer_icons: bool,
    palette: &ThemePalette,
    font_id: &FontId,
    file_type_cache: &mut HashMap<String, String>,
    file_size_text_cache: &mut HashMap<PathBuf, (u64, String)>,
    folder_size_text_cache: &mut HashMap<PathBuf, (u64, bool, String)>,
    drive_size_text_cache: &mut HashMap<PathBuf, (u64, u64, String)>,
) -> ItemViewerColumnWidths {
    let mut widths = ItemViewerColumnWidths {
        name: measure_text_width(
            ui,
            &i18n.tr("explorer_cols_name"),
            font_id,
            palette.text_header_section,
        ),
        original_directory_width: measure_text_width(
            ui,
            &i18n.tr("explorer_cols_original_directory"),
            font_id,
            palette.text_header_section,
        ),
        type_width: measure_text_width(
            ui,
            &i18n.tr("explorer_cols_type"),
            font_id,
            palette.text_header_section,
        ),
        size_width: measure_text_width(
            ui,
            &i18n.tr("explorer_cols_size"),
            font_id,
            palette.text_header_section,
        ),
        tags_width: measure_text_width(
            ui,
            &i18n.tr("explorer_cols_tags"),
            font_id,
            palette.text_header_section,
        ),
        modified_width: measure_text_width(
            ui,
            &i18n.tr("explorer_cols_modified"),
            font_id,
            palette.text_header_section,
        ),
        created_width: measure_text_width(
            ui,
            &i18n.tr("explorer_cols_created"),
            font_id,
            palette.text_header_section,
        ),
        usage_width: measure_text_width(
            ui,
            &i18n.tr("explorer_cols_usage"),
            font_id,
            palette.text_header_section,
        ),
        deleted_width: measure_text_width(
            ui,
            &i18n.tr("explorer_cols_deleted"),
            font_id,
            palette.text_header_section,
        ),
    };

    let name_offset = name_text_offset(
        &compute_layout(ui, false, false, palette),
        show_item_viewer_icons,
    );

    for &idx in filtered_indices {
        let file = &files[idx];

        let name = crate::core::shell_settings::display_name(&file.name, &file.path, file.is_dir);
        widths.name = widths.name.max(
            measure_text_width(ui, &name, font_id, palette.text_normal) + name_offset
                - CELL_PADDING,
        );

        let type_text = if file.is_dir {
            crate::core::utils::files::folder_type_name().to_string()
        } else if let Some(ext) = file.path.extension().and_then(|ext| ext.to_str()) {
            get_file_type_name(ext, file_type_cache).to_string()
        } else {
            get_file_type_name("", file_type_cache).to_string()
        };
        widths.type_width = widths.type_width.max(measure_text_width(
            ui,
            &type_text,
            font_id,
            palette.text_normal,
        ));

        let size_text = resolve_size_text(
            file,
            folder_sizes,
            file_size_text_cache,
            folder_size_text_cache,
            drive_size_text_cache,
        );
        widths.size_width = widths.size_width.max(measure_text_width(
            ui,
            &size_text,
            font_id,
            palette.text_normal,
        ));

        if is_drive_view {
            widths.usage_width = widths.usage_width.max(
                measure_text_width(
                    ui,
                    &i18n.tr("explorer_cols_usage"),
                    font_id,
                    palette.text_normal,
                ) + 60.0,
            );
        } else {
            widths.modified_width = widths.modified_width.max(measure_text_width(
                ui,
                file.modified_time.as_deref().unwrap_or("—"),
                font_id,
                palette.text_normal,
            ));
            for (width, text) in [
                (&mut widths.deleted_width, &file.deleted_time),
                (
                    &mut widths.original_directory_width,
                    &file.original_directory,
                ),
            ] {
                let text = text.as_deref().unwrap_or_default();
                *width = width.max(measure_text_width(ui, text, font_id, palette.text_normal));
            }
            widths.created_width = widths.created_width.max(measure_text_width(
                ui,
                file.created_time.as_deref().unwrap_or("—"),
                font_id,
                palette.text_normal,
            ));
        }
    }

    /* Rounding must not cut the longest text after all. */
    let padding = CELL_PADDING * 2.0 + 1.0;
    for width in [
        &mut widths.name,
        &mut widths.original_directory_width,
        &mut widths.type_width,
        &mut widths.size_width,
        &mut widths.tags_width,
        &mut widths.modified_width,
        &mut widths.created_width,
        &mut widths.usage_width,
        &mut widths.deleted_width,
    ] {
        *width = (*width + padding).ceil();
    }
    widths.type_width = widths.type_width.max(60.0);
    widths.size_width = widths.size_width.max(75.0);
    widths.tags_width = widths.tags_width.max(35.0);
    widths.usage_width = widths.usage_width.max(150.0);

    widths
}

fn measure_text_width(
    ui: &mut egui::Ui,
    text: &str,
    font_id: &FontId,
    color: egui::Color32,
) -> f32 {
    ui.fonts_mut(|fonts| {
        fonts
            .layout_no_wrap(text.to_owned(), font_id.clone(), color)
            .size()
            .x
    })
}

fn resolve_size_text(
    file: &FileItem,
    folder_sizes: &HashMap<PathBuf, ItemViewerFolderSizeState>,
    file_size_text_cache: &mut HashMap<PathBuf, (u64, String)>,
    folder_size_text_cache: &mut HashMap<PathBuf, (u64, bool, String)>,
    drive_size_text_cache: &mut HashMap<PathBuf, (u64, u64, String)>,
) -> String {
    if let (Some(total), Some(free)) = (file.total_space, file.free_space) {
        let key = &file.path;
        if let Some((cached_total, cached_free, cached_text)) = drive_size_text_cache.get(key) {
            if *cached_total == total && *cached_free == free {
                return cached_text.clone();
            }
        }

        let formatted = format!("{} / {}", format_size(free), format_size(total));
        drive_size_text_cache.insert(file.path.clone(), (total, free, formatted.clone()));
        return formatted;
    }

    if file.is_dir && SEXPLORER_BLANK_FOLDER_SIZES {
        // SExplorer: File Explorer leaves the Size cell of folders empty.
        let _ = (folder_sizes, folder_size_text_cache);
        return String::new();
    }

    if file.is_dir {
        if let Some(state) = folder_sizes.get(&file.path) {
            if let Some((bytes, done, value)) = folder_size_text_cache.get(&file.path) {
                if *bytes == state.bytes && *done == state.done {
                    return value.clone();
                }
            }

            let label = format_size(state.bytes);
            let value = if state.done {
                label
            } else {
                format!("⏳ {}", label)
            };
            folder_size_text_cache
                .insert(file.path.clone(), (state.bytes, state.done, value.clone()));
            return value;
        }

        return "—".to_string();
    }

    if let Some(size) = file.file_size {
        if let Some((cached_size, value)) = file_size_text_cache.get(&file.path) {
            if *cached_size == size {
                return value.clone();
            }
        }

        let value = format_size(size);
        file_size_text_cache.insert(file.path.clone(), (size, value.clone()));
        return value;
    }

    "—".to_string()
}

pub fn table_background_response(ui: &mut egui::Ui) -> egui::Response {
    let mut rect = ui.available_rect_before_wrap();

    rect.max.x -= ui.spacing().scroll.allocated_width();

    ui.interact(
        rect,
        ui.id().with("item_viewer_background"),
        egui::Sense::click_and_drag(),
    )
}

// Background menu for a directory listing (list view, gallery and empty area share it).
#[allow(clippy::too_many_arguments)]
pub fn draw_background_context_menu(
    ui: &mut egui::Ui,
    _i18n: &I18n,
    _palette: &ThemePalette,
    paste_enabled: bool,
    current_dir: &Path,
    icon_size: Option<crate::gui::windows::containers::structs::GalleryThumbnailSize>,
    sort: Option<(crate::gui::utils::SortColumn, bool)>,
    icon_cache: Option<&IconCache>,
    hwnd: Option<HWND>,
    action: &mut Option<ItemViewerAction>,
) {
    crate::gui::windows::containers::explorer_chrome::draw_background_menu(
        ui,
        paste_enabled,
        current_dir,
        icon_size,
        sort,
        icon_cache,
        hwnd,
        action,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn empty_text(dir: &Path, i18n: &I18n) -> String {
    let is_network = dir.to_str() == Some(crate::core::fs::NETWORK_PATH);
    i18n.tr(if is_network && cfg!(not(windows)) {
        "network_is_empty"
    } else if std::fs::read_dir(dir)
        .is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied)
    {
        "folder_not_readable"
    } else {
        "folder_is_empty"
    })
}

pub fn draw_empty_item_viewer_area(
    ui: &mut egui::Ui,
    i18n: &I18n,
    palette: &ThemePalette,
    paste_enabled: bool,
    is_drive_view: bool,
    is_recycle_bin_view: bool,
    current_dir: &PathBuf,
    drag_state: &DragState,
    modal_input_blocked: bool,
    /* Still being read: whether that takes long enough to say so. */
    loading: Option<bool>,
) -> Option<ItemViewerAction> {
    let empty_rect = ui.available_rect_before_wrap();

    ui.scope_builder(egui::UiBuilder::new().max_rect(empty_rect), |ui| {
        ui.centered_and_justified(|ui| match loading {
            Some(true) => {
                loading_spinner(ui, 28.0);
            }
            Some(false) => {}
            None => {
                ui.label(empty_text(current_dir, i18n));
            }
        });
    });

    // Register the interaction after rendering the empty-state container so the complete
    // container, not just its label, receives the standard ItemViewer background actions.
    let response = ui
        .interact(
            empty_rect,
            ui.id().with("item_viewer_empty_background"),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::Default);

    let mut action = None;

    if drag_state.active && ui.input(|input| input.pointer.primary_released()) && response.hovered()
    {
        action = Some(ItemViewerAction::MoveItems {
            sources: drag_state.source_items.clone(),
            target_dir: current_dir.clone(),
        });
    }

    if modal_input_blocked {
        return action;
    }

    if !is_drive_view && !is_recycle_bin_view {
        Popup::context_menu(&response)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Default);
                draw_background_context_menu(
                    ui,
                    i18n,
                    palette,
                    paste_enabled,
                    current_dir,
                    None,
                    None,
                    None,
                    None,
                    &mut action,
                );
            });
    } else if is_recycle_bin_view {
        Popup::context_menu(&response)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Default);
                apply_eden_text_overrides(ui, palette);
                if ui.button(i18n.tr("tooltip_refresh")).clicked() {
                    action = Some(ItemViewerAction::RefreshCurrentDirectory);
                    ui.close();
                }
            });
    }

    action
}

#[cfg(test)]
#[path = "../../../../tests/unit/itemviewer_helper.rs"]
mod tests;
