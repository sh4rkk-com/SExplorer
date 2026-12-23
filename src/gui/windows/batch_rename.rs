/* The window that renames several items at once. The list below the fields always shows the
names the items would get, so nothing is a surprise. */

use crate::core::batch_rename::{Change, Item, LetterCase, Problem, Recipe, plan};
use crate::core::i18n::I18n;
use crate::core::utils::files::name_taken;
use crate::core::utils::widgets::{
    apply_eden_visual_overrides, draw_checkbox, eden_button, eden_text_label, eden_toggle_button,
};
use crate::gui::explorer_style::{colors, glyph, paint_glyph};
use crate::gui::theme::{ThemePalette, error_color};
use crate::gui::windows::native_ops;
use crate::gui::windows::windowsoverrides::clamp_dialog_size;
use eframe::egui;
use egui::{Align, Align2, Id, Key, Layout, RichText, vec2};
use std::path::{Path, PathBuf};

const WINDOW_SIZE: [f32; 2] = [640.0, 520.0];
const LABEL_WIDTH: f32 = 110.0;
const FIELD_HEIGHT: f32 = 26.0;
const ROW_HEIGHT: f32 = 22.0;
const ARROW_WIDTH: f32 = 28.0;
const FOOTER_HEIGHT: f32 = 36.0;
const GAP: f32 = 8.0;
const MARGIN: i8 = 14;
const CHECKBOX_WIDTH: f32 = 14.0;
const BUTTON_MIN_WIDTH: f32 = 88.0;

pub struct BatchRename {
    items: Vec<Item>,
    recipe: Recipe,
    changes: Vec<Change>,
    not_understood: Option<String>,
    focus: bool,
}

pub enum BatchRenameAction {
    Rename(Vec<Change>),
    Cancel,
}

impl BatchRename {
    pub fn new(paths: &[PathBuf]) -> Self {
        let items = paths.iter().map(|path| item_at(path)).collect();
        let mut window = Self {
            items,
            recipe: Recipe::default(),
            changes: Vec::new(),
            not_understood: None,
            focus: true,
        };
        window.update();
        window
    }

    fn update(&mut self) {
        match plan(
            &self.items,
            &self.recipe,
            native_ops::is_valid_name,
            name_taken,
        ) {
            Ok(changes) => {
                self.changes = changes;
                self.not_understood = None;
            }
            Err(reason) => self.not_understood = Some(reason),
        }
    }

    fn counts(&self) -> (usize, usize) {
        let new = self.changes.iter().filter(|change| change.is_new()).count();
        let problems = self
            .changes
            .iter()
            .filter(|change| change.problem.is_some())
            .count();
        (new, problems)
    }

    fn ready(&self) -> bool {
        let (new, problems) = self.counts();
        self.not_understood.is_none() && new > 0 && problems == 0
    }
}

fn item_at(path: &Path) -> Item {
    let meta = std::fs::symlink_metadata(path).ok();
    let date = meta
        .as_ref()
        .and_then(|meta| meta.modified().ok())
        .map(|time| {
            chrono::DateTime::<chrono::Local>::from(time)
                .format("%Y-%m-%d")
                .to_string()
        })
        .unwrap_or_default();
    Item {
        path: path.to_path_buf(),
        is_dir: meta.is_some_and(|meta| meta.is_dir()),
        date,
    }
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn row(ui: &mut egui::Ui, palette: &ThemePalette, label: &str, fields: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(FIELD_HEIGHT);
        ui.allocate_ui_with_layout(
            vec2(LABEL_WIDTH, FIELD_HEIGHT),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(LABEL_WIDTH);
                eden_text_label(ui, palette, label);
            },
        );
        fields(ui);
    });
}

fn text_field(ui: &mut egui::Ui, text: &mut String, width: f32, hint: &str) -> egui::Response {
    ui.add_sized(
        vec2(width, FIELD_HEIGHT),
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .margin(egui::Margin::symmetric(8, 4))
            .vertical_align(Align::Center),
    )
}

fn button(ui: &mut egui::Ui, palette: &ThemePalette, text: &str) -> egui::Response {
    ui.scope(|ui| {
        apply_eden_visual_overrides(ui, palette);
        ui.spacing_mut().button_padding.x = GAP;
        let text = RichText::new(text)
            .size(palette.text_size)
            .color(palette.text_normal);
        ui.add(egui::Button::new(text).min_size(vec2(BUTTON_MIN_WIDTH, FIELD_HEIGHT)))
    })
    .inner
}

fn option(ui: &mut egui::Ui, palette: &ThemePalette, on: &mut bool, label: &str) -> bool {
    let before = *on;
    ui.allocate_ui_with_layout(
        vec2(CHECKBOX_WIDTH, FIELD_HEIGHT),
        Layout::centered_and_justified(egui::Direction::LeftToRight),
        |ui| {
            ui.set_min_width(CHECKBOX_WIDTH);
            draw_checkbox(ui, palette, on, label)
        },
    );
    let text = RichText::new(label)
        .size(palette.text_size)
        .color(palette.text_normal);
    if ui
        .add(egui::Label::new(text).sense(egui::Sense::click()))
        .clicked()
    {
        *on = !*on;
    }
    ui.add_space(GAP);
    *on != before
}

pub fn draw_batch_rename(
    ctx: &egui::Context,
    window: &mut BatchRename,
    i18n: &I18n,
    palette: &ThemePalette,
    dark: bool,
) -> Option<BatchRenameAction> {
    let mut action = None;
    egui::Area::new(Id::new("batch_rename_back"))
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            let rect = ctx.content_rect();
            ui.painter()
                .rect_filled(rect, 0.0, palette.modal_background_effect_color);
            ui.interact(rect, ui.id().with("back"), egui::Sense::click_and_drag());
        });
    if ctx.input(|input| input.key_pressed(Key::Escape)) && !egui::Popup::is_any_open(ctx) {
        action = Some(BatchRenameAction::Cancel);
    }

    let mut open = true;
    egui::Window::new(i18n.tr("batch_rename"))
        .collapsible(false)
        .resizable(false)
        .fixed_size(clamp_dialog_size(WINDOW_SIZE, ctx.content_rect().size()))
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .open(&mut open)
        .frame(
            egui::Frame::popup(&ctx.style_of(ctx.theme()))
                .inner_margin(egui::Margin::same(MARGIN))
                .corner_radius(egui::CornerRadius::same(palette.large_radius)),
        )
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            let font = egui::FontId::proportional(palette.text_size);
            /* A field must stand out from the window, whatever the theme. */
            let edge = egui::Stroke::new(1.0, palette.text_normal.gamma_multiply(0.25));
            ui.visuals_mut().widgets.inactive.bg_stroke = edge;
            ui.visuals_mut().selection.stroke = egui::Stroke::new(1.5, palette.primary);
            for style in [egui::TextStyle::Body, egui::TextStyle::Button] {
                ui.style_mut().text_styles.insert(style, font.clone());
            }
            if draw_fields(ui, window, i18n, palette) {
                window.update();
            }
            ui.separator();
            let list_height = (ui.available_height() - FOOTER_HEIGHT).max(ROW_HEIGHT);
            ui.allocate_ui(vec2(ui.available_width(), list_height), |ui| {
                draw_names(ui, window, i18n, palette, dark);
            });
            if let Some(chosen) = draw_footer(ui, window, i18n, palette, dark) {
                action = Some(chosen);
            }
        });
    if !open {
        action = Some(BatchRenameAction::Cancel);
    }
    action
}

fn draw_fields(
    ui: &mut egui::Ui,
    window: &mut BatchRename,
    i18n: &I18n,
    palette: &ThemePalette,
) -> bool {
    let mut changed = false;
    let recipe = &mut window.recipe;
    row(ui, palette, &i18n.tr("batch_rename_new_name"), |ui| {
        let width = ui.available_width();
        let field = text_field(ui, &mut recipe.pattern, width, "");
        if std::mem::take(&mut window.focus) {
            field.request_focus();
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(recipe.pattern.chars().count()),
            );
            let mut state = egui::TextEdit::load_state(ui.ctx(), field.id).unwrap_or_default();
            state.cursor.set_char_range(Some(all));
            state.store(ui.ctx(), field.id);
        }
        changed |= field.changed();
    });
    row(ui, palette, &i18n.tr("batch_rename_insert"), |ui| {
        for (label, tag) in [
            ("batch_rename_old_name", "{name}"),
            ("batch_rename_number", "{nn}"),
            ("batch_rename_date", "{date}"),
        ] {
            if eden_button(ui, palette, &i18n.tr(label))
                .on_hover_text(tag)
                .clicked()
            {
                recipe.pattern.push_str(tag);
                changed = true;
            }
        }
        ui.add_space(GAP * 2.0);
        eden_text_label(ui, palette, &i18n.tr("batch_rename_start"));
        changed |= ui
            .add(egui::DragValue::new(&mut recipe.start).range(0..=999_999_999))
            .changed();
    });
    row(ui, palette, &i18n.tr("batch_rename_find"), |ui| {
        let width = (ui.available_width() - GAP) / 2.0;
        changed |= text_field(ui, &mut recipe.find, width, "").changed();
        let hint = i18n.tr("batch_rename_replace");
        changed |= text_field(ui, &mut recipe.replace, width, &hint).changed();
    });
    row(ui, palette, "", |ui| {
        for (label, on) in [
            ("batch_rename_match_case", &mut recipe.match_case),
            ("batch_rename_regex", &mut recipe.regex),
            ("batch_rename_extension", &mut recipe.with_extension),
        ] {
            changed |= option(ui, palette, on, &i18n.tr(label));
        }
    });
    row(ui, palette, &i18n.tr("batch_rename_letters"), |ui| {
        for (label, case) in [
            ("batch_rename_case_keep", LetterCase::Keep),
            ("batch_rename_case_lower", LetterCase::Lower),
            ("batch_rename_case_upper", LetterCase::Upper),
            ("batch_rename_case_title", LetterCase::Title),
        ] {
            if eden_toggle_button(ui, palette, recipe.case == case, &i18n.tr(label)).clicked() {
                recipe.case = case;
                changed = true;
            }
        }
    });
    changed
}

fn draw_names(
    ui: &mut egui::Ui,
    window: &BatchRename,
    i18n: &I18n,
    palette: &ThemePalette,
    dark: bool,
) {
    let colors = colors(dark);
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show_rows(ui, ROW_HEIGHT, window.changes.len(), |ui, rows| {
            for change in &window.changes[rows] {
                let (rect, _) = ui.allocate_exact_size(
                    vec2(ui.available_width(), ROW_HEIGHT),
                    egui::Sense::hover(),
                );
                let half = (rect.width() - ARROW_WIDTH) / 2.0;
                let old = rect.with_max_x(rect.left() + half);
                let new = rect.with_min_x(rect.right() - half);
                let color = match (change.problem, change.is_new()) {
                    (Some(_), _) => error_color(dark),
                    (None, true) => palette.text_normal,
                    (None, false) => colors.text_secondary,
                };
                name_cell(
                    ui,
                    old,
                    &name_of(&change.from),
                    colors.text_secondary,
                    palette,
                );
                let cell = name_cell(ui, new, &name_of(&change.to), color, palette);
                if let Some(problem) = change.problem {
                    cell.on_hover_text(i18n.tr(problem_key(problem)));
                }
                if change.is_new() {
                    let middle =
                        egui::Rect::from_center_size(rect.center(), vec2(ARROW_WIDTH, ROW_HEIGHT));
                    paint_glyph(
                        ui.painter(),
                        middle,
                        glyph::FORWARD,
                        palette.text_size,
                        colors.text_secondary,
                    );
                }
            }
        });
}

fn name_cell(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    text: &str,
    color: egui::Color32,
    palette: &ThemePalette,
) -> egui::Response {
    let builder = egui::UiBuilder::new()
        .max_rect(rect)
        .layout(Layout::left_to_right(Align::Center));
    ui.scope_builder(builder, |ui| {
        let text = RichText::new(text).size(palette.text_size).color(color);
        ui.add(egui::Label::new(text).truncate().selectable(false))
    })
    .inner
}

fn problem_key(problem: Problem) -> &'static str {
    match problem {
        Problem::NotAllowed => "batch_rename_not_allowed",
        Problem::Twice => "batch_rename_twice",
        Problem::Taken => "batch_rename_taken",
    }
}

fn draw_footer(
    ui: &mut egui::Ui,
    window: &BatchRename,
    i18n: &I18n,
    palette: &ThemePalette,
    dark: bool,
) -> Option<BatchRenameAction> {
    let mut action = None;
    let ready = window.ready();
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.set_min_height(FOOTER_HEIGHT);
        if button(ui, palette, &i18n.tr("cancel")).clicked() {
            action = Some(BatchRenameAction::Cancel);
        }
        let go = ui.add_enabled_ui(ready, |ui| button(ui, palette, &i18n.tr("batch_rename_go")));
        let entered = ready && ui.input(|input| input.key_pressed(Key::Enter));
        if go.inner.clicked() || entered {
            let changes = window.changes.iter().filter(|change| change.is_new());
            action = Some(BatchRenameAction::Rename(changes.cloned().collect()));
        }
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let (new, _) = window.counts();
            let problem = window.changes.iter().find_map(|change| change.problem);
            let (text, color) = match (&window.not_understood, problem) {
                (Some(_), _) => (i18n.tr("batch_rename_bad_regex"), error_color(dark)),
                (None, Some(problem)) => (i18n.tr(problem_key(problem)), error_color(dark)),
                (None, None) => (
                    format!(
                        "{} {new} / {}",
                        i18n.tr("batch_rename_count"),
                        window.changes.len()
                    ),
                    palette.text_normal,
                ),
            };
            let text = RichText::new(text).size(palette.text_size).color(color);
            ui.add(egui::Label::new(text).truncate());
        });
    });
    action
}
