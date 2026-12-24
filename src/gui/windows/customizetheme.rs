use crate::core::i18n::I18n;
use crate::core::utils::fonts::get_font_list;
use crate::core::utils::widgets::{
    page_button, page_card, page_choice, page_color, page_heading, page_number, page_problem,
    page_row, page_scroll, page_tabs, page_toggle, show_page,
};
use crate::gui::theme::{
    ThemeMode, ThemePalette, get_default_palette, regenerate_base_derived_colors,
};
use crate::gui::windows::enums::ThemeCustomizerAction;
use crate::gui::windows::structs::ThemeCustomizer;
use eframe::egui;
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::mpsc::{TryRecvError, channel};

const CONTROL_WIDTH: f32 = 220.0;
const NUMBER_WIDTH: f32 = 92.0;
const COLOR_WIDTH: f32 = 48.0;
const FOOTER_HEIGHT: f32 = 44.0;

pub enum ThemeFile {
    Imported(ThemeMode, Box<ThemePalette>),
    Failed(String),
    Done,
}

type Size = (
    &'static str,
    RangeInclusive<f32>,
    fn(&mut ThemePalette) -> &mut f32,
);
type Tone = (&'static str, fn(&mut ThemePalette) -> &mut egui::Color32);

const SIZES: [Size; 6] = [
    ("theme_textsize", 8.0..=24.0, |p| &mut p.text_size),
    ("theme_tooltip_textsize", 8.0..=24.0, |p| {
        &mut p.tooltip_text_size
    }),
    ("theme_explorer_rowheight", 8.0..=32.0, |p| {
        &mut p.row_height
    }),
    ("theme_sidebar_iconsize", 8.0..=32.0, |p| {
        &mut p.sidebar_icon_size
    }),
    ("theme_tab_iconsize", 8.0..=32.0, |p| &mut p.tab_icon_size),
    ("theme_sidebar_item_spacing_y", -4.0..=16.0, |p| {
        &mut p.sidebar_item_spacing_y
    }),
];

/* The first one brings the others along. */
const COLORS: [Tone; 6] = [
    ("theme_colors_primary", |p| &mut p.primary),
    ("theme_colors_primary_hover", |p| &mut p.primary_hover),
    ("theme_colors_primary_active", |p| &mut p.primary_active),
    ("theme_colors_borders_default", |p| &mut p.borders_default),
    ("theme_colors_borders_active", |p| &mut p.borders_active),
    ("theme_colors_application_background", |p| {
        &mut p.application_bg_color
    }),
];

/* A file may hold anything; sizes out of range would make the window unusable. */
fn within_limits(mut palette: ThemePalette) -> ThemePalette {
    let mut usual = get_default_palette(ThemeMode::Light);
    for (_, range, size) in SIZES {
        let usual = *size(&mut usual);
        let size = size(&mut palette);
        *size = if size.is_finite() {
            size.clamp(*range.start(), *range.end())
        } else {
            usual
        };
    }
    palette
}

fn read_theme(path: &Path) -> Result<ThemePalette, String> {
    let json = std::fs::read_to_string(path).map_err(|err| err.to_string())?;
    let palette = serde_json::from_str(&json).map_err(|err| err.to_string())?;
    Ok(within_limits(palette))
}

fn write_theme(path: &Path, palette: &ThemePalette) -> Result<(), String> {
    let json = serde_json::to_string_pretty(palette).map_err(|err| err.to_string())?;
    std::fs::write(path, json).map_err(|err| err.to_string())
}

/* The system's file dialogs block whoever opens them, which must not be the window. */
fn with_theme_file(
    ctx: &egui::Context,
    customizer: &mut ThemeCustomizer,
    work: impl FnOnce(rfd::FileDialog) -> ThemeFile + Send + 'static,
) {
    if customizer.file.is_some() {
        return;
    }
    let (sender, receiver) = channel();
    let ctx = ctx.clone();
    customizer.problem = None;
    customizer.file = Some(receiver);
    std::thread::spawn(move || {
        let dialog = rfd::FileDialog::new().add_filter("Theme JSON", &["json"]);
        let _ = sender.send(work(dialog));
        ctx.request_repaint();
    });
}

fn export_theme(ctx: &egui::Context, customizer: &mut ThemeCustomizer, mode: ThemeMode) {
    let palette = customizer.palette_mut(mode).clone();
    let name = match mode {
        ThemeMode::Dark => "sexplorer_theme_dark.json",
        ThemeMode::Light => "sexplorer_theme_light.json",
    };
    with_theme_file(ctx, customizer, move |dialog| {
        match dialog.set_file_name(name).save_file() {
            Some(path) => {
                write_theme(&path, &palette).map_or_else(ThemeFile::Failed, |()| ThemeFile::Done)
            }
            None => ThemeFile::Done,
        }
    });
}

fn import_theme(ctx: &egui::Context, customizer: &mut ThemeCustomizer, mode: ThemeMode) {
    with_theme_file(ctx, customizer, move |dialog| match dialog.pick_file() {
        Some(path) => read_theme(&path).map_or_else(ThemeFile::Failed, |palette| {
            ThemeFile::Imported(mode, Box::new(palette))
        }),
        None => ThemeFile::Done,
    });
}

fn take_theme_file(customizer: &mut ThemeCustomizer) -> Option<ThemeCustomizerAction> {
    let file = match customizer.file.as_ref()?.try_recv() {
        Ok(file) => file,
        Err(TryRecvError::Empty) => return None,
        Err(TryRecvError::Disconnected) => ThemeFile::Done,
    };
    customizer.file = None;
    match file {
        ThemeFile::Imported(mode, palette) => {
            *customizer.palette_mut(mode) = *palette;
            return Some(ThemeCustomizerAction::ThemeUpdated(mode));
        }
        ThemeFile::Failed(problem) => customizer.problem = Some(problem),
        ThemeFile::Done => {}
    }
    None
}

fn draw_typography(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    i18n: &I18n,
    edited: &mut ThemePalette,
) -> bool {
    let mut changed = false;
    page_heading(ui, palette, &i18n.tr("theme_typography"));
    page_card(ui, |ui| {
        let mut fonts: Vec<(String, String)> = get_font_list()
            .iter()
            .map(|name| (name.clone(), name.clone()))
            .collect();
        /* The bundled one is not among those that are installed. */
        if !get_font_list().contains(&edited.font_name) {
            fonts.insert(0, (edited.font_name.clone(), edited.font_name.clone()));
        }
        let label = i18n.tr("theme_font");
        let font = page_row(ui, palette, (&label, ""), CONTROL_WIDTH, |ui| {
            page_choice(ui, "theme_font", &edited.font_name, &fonts)
        });
        if let Some(font) = font {
            edited.font_name = font;
            changed = true;
        }
        for (label, range, size) in SIZES {
            let size = size(edited);
            let new = page_row(ui, palette, (&i18n.tr(label), ""), NUMBER_WIDTH, |ui| {
                page_number(ui, label, *size, range, 0.2)
            });
            if let Some(new) = new {
                *size = new;
                changed = true;
            }
        }
    });
    changed
}

fn draw_colors(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    i18n: &I18n,
    (mode, edited): (ThemeMode, &mut ThemePalette),
) -> bool {
    let mut changed = false;
    page_heading(ui, palette, &i18n.tr("theme_core_colors"));
    page_card(ui, |ui| {
        for (at, (label, color)) in COLORS.into_iter().enumerate() {
            let is_new = page_row(ui, palette, (&i18n.tr(label), ""), COLOR_WIDTH, |ui| {
                page_color(ui, color(edited))
            });
            if is_new && at == 0 {
                regenerate_base_derived_colors(edited, mode == ThemeMode::Dark);
            }
            changed |= is_new;
        }
        let label = i18n.tr("theme_active_tab_outline");
        let outline = &mut edited.active_tab_outline;
        changed |= page_toggle(ui, palette, (&label, ""), outline);
    });
    changed
}

pub fn draw_theme_customizer(
    i18n: &I18n,
    ctx: &egui::Context,
    customizer: &mut ThemeCustomizer,
    palette: &ThemePalette,
) -> Option<ThemeCustomizerAction> {
    let mut action = take_theme_file(customizer);
    if !customizer.open {
        return action;
    }
    let frame = ("theme_page", 560.0, Some(600.0));
    let closed = show_page(ctx, palette, &i18n.tr("theme_title"), frame, |ui| {
        let modes = [
            (ThemeMode::Light, i18n.tr("theme_light")),
            (ThemeMode::Dark, i18n.tr("theme_dark")),
        ];
        if let Some(mode) = page_tabs(ui, palette, customizer.selected_mode, &modes) {
            customizer.selected_mode = mode;
        }
        let mode = customizer.selected_mode;
        let room = egui::vec2(
            ui.available_width(),
            (ui.available_height() - FOOTER_HEIGHT).max(0.0),
        );
        ui.allocate_ui(room, |ui| {
            page_scroll(ui, ("theme", mode == ThemeMode::Dark), |ui| {
                let edited = customizer.palette_mut(mode);
                let mut changed = draw_typography(ui, palette, i18n, edited);
                ui.add_space(4.0);
                changed |= draw_colors(ui, palette, i18n, (mode, edited));
                if changed {
                    action = Some(ThemeCustomizerAction::ThemeUpdated(mode));
                }
            });
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if page_button(ui, palette, &i18n.tr("theme_export"), false).clicked() {
                export_theme(ctx, customizer, mode);
            }
            if page_button(ui, palette, &i18n.tr("theme_import"), false).clicked() {
                import_theme(ctx, customizer, mode);
            }
            if page_button(ui, palette, &i18n.tr("theme_reset"), false).clicked() {
                customizer.problem = None;
                action = Some(ThemeCustomizerAction::ResetToDefaults(mode));
            }
            if let Some(problem) = &customizer.problem {
                page_problem(ui, palette, &i18n.tr("theme_file_failed"), problem);
            }
        });
    });
    if closed {
        customizer.open = false;
        customizer.problem = None;
    }
    action
}

#[cfg(test)]
#[path = "../../../tests/unit/customizetheme.rs"]
mod tests;
