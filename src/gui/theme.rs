use crate::core::utils::fonts::{apply_custom_font_definitions, load_font_data};
use eframe::egui::{Color32, CornerRadius};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::{LazyLock, RwLock};

pub const THEME_VERSION: u32 = 12;
/* Before 12 the tab outline was saved as on, while nothing drew one. The rest is the same. */
pub const THEME_VERSION_WITHOUT_OUTLINE: u32 = 11;

fn default_itemviewer_row_height() -> f32 {
    16.0
}

fn default_sidebar_icon_size() -> f32 {
    18.0
}

fn default_tab_icon_size() -> f32 {
    16.0
}

fn default_text_size() -> f32 {
    // SExplorer: Segoe UI 9 pt, as in File Explorer.
    12.0
}

fn default_font_name() -> String {
    "Segoe UI".to_string()
}

fn default_active_tab_outline() -> bool {
    false
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum ThemeMode {
    Light,
    Dark,
}

impl Default for ThemeMode {
    fn default() -> Self {
        ThemeMode::Dark
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ThemePalette {
    // 🔤 Typography
    #[serde(default = "default_text_size")]
    pub text_size: f32,
    pub tooltip_text_size: f32,
    #[serde(default = "default_sidebar_icon_size")]
    pub sidebar_icon_size: f32,
    #[serde(default = "default_tab_icon_size")]
    pub tab_icon_size: f32,
    #[serde(default = "default_font_name")]
    pub font_name: String,

    // 🎯 Brand / primary colors
    pub primary: Color32,
    pub primary_hover: Color32,
    pub primary_active: Color32,
    pub text_normal: Color32,
    pub text_header_section: Color32,

    // 🧱 Application surfaces
    pub application_bg_color: Color32,
    pub modal_background_effect_color: Color32,

    // 🎯 Icons & text
    pub icon_color: Color32,
    pub icon_windows: Color32,
    pub icon_colored_hover: Color32,
    pub item_viewer_row_text_selected: Color32,
    pub tooltip_text_color: Color32,
    pub tab_text_selected: Color32,

    // 🎯 Rows / list items
    pub row_selected_bg: Color32,
    pub row_bg: Color32,
    #[serde(default = "default_itemviewer_row_height")]
    pub row_height: f32,
    pub sidebar_item_spacing_y: f32,

    // 🎯 Handles / borders
    pub resize_handle: Color32,
    pub borders_default: Color32,
    pub borders_active: Color32,

    // 🎯 Tab button colors
    pub tab_close_hover: Color32,
    pub tab_close_active: Color32,
    pub tab_close_normal: Color32,
    pub tab_add_hover: Color32,
    pub pinned_tab_color: Color32,
    #[serde(default = "default_active_tab_outline")]
    pub active_tab_outline: bool,

    // 🎯 Drive usage colors
    pub drive_usage_critical: Color32,
    pub drive_usage_warning: Color32,
    pub drive_usage_normal: Color32,
    pub drive_usage_background: Color32,
    pub drive_usage_text: Color32,

    // ☑️ Checkbox
    pub checkbox_bg_default: Color32,
    pub checkbox_checkmark_color: Color32,
    pub checkbox_bg_hover: Color32,
    pub checkbox_bg_active: Color32,

    // 🔘 Buttons
    pub button_background: Color32,
    pub button_stroke: Color32,
    pub button_favorite_fill: Color32,
    pub button_seperator_handle_fill: Color32,

    // 🎯 Corner radius values
    pub small_radius: u8,
    pub medium_radius: u8,
    pub large_radius: u8,
    pub tab_active_radius: CornerRadius,
    pub tab_inactive_radius: CornerRadius,
    pub tab_button_radius: CornerRadius,
}

fn base_color() -> Color32 {
    // SExplorer: the Windows accent color (falls back to Windows blue).
    crate::gui::explorer_style::system_accent()
}

pub fn error_color(dark_mode: bool) -> Color32 {
    if dark_mode {
        Color32::from_rgb(240, 96, 96)
    } else {
        Color32::from_rgb(190, 40, 40)
    }
}

pub fn readable_on(surface: Color32) -> Color32 {
    let [r, g, b, _] = surface.to_array().map(f32::from);
    if 0.299 * r + 0.587 * g + 0.114 * b > 150.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

/* The WCAG contrast of two opaque colours, from 1 to 21. */
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let luminance = |color: Color32| {
        let linear = |channel: u8| {
            let value = f32::from(channel) / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/* What the user chose in place of the default look. The chrome has measured colours and sizes
of its own, which only these replace. */
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OwnLook {
    pub text_size: Option<f32>,
    pub tooltip_text_size: Option<f32>,
    pub sidebar_icon_size: Option<f32>,
    pub tab_icon_size: Option<f32>,
    pub more_row_height: f32,
    pub more_sidebar_spacing: f32,
    pub primary: Option<Color32>,
    pub hover: Option<Color32>,
    pub selected: Option<Color32>,
    pub border: Option<Color32>,
    pub active_border: Option<Color32>,
    pub background: Option<Color32>,
    pub tab_outline: Option<Color32>,
}

impl OwnLook {
    pub fn of(palette: &ThemePalette, default: &ThemePalette) -> Self {
        fn changed<T: Copy + PartialEq>(value: T, default: T) -> Option<T> {
            (value != default).then_some(value)
        }
        Self {
            text_size: changed(palette.text_size, default.text_size),
            tooltip_text_size: changed(palette.tooltip_text_size, default.tooltip_text_size),
            sidebar_icon_size: changed(palette.sidebar_icon_size, default.sidebar_icon_size),
            tab_icon_size: changed(palette.tab_icon_size, default.tab_icon_size),
            more_row_height: palette.row_height - default.row_height,
            more_sidebar_spacing: palette.sidebar_item_spacing_y - default.sidebar_item_spacing_y,
            primary: changed(palette.primary, default.primary),
            hover: changed(palette.primary_hover, default.primary_hover),
            selected: changed(palette.primary_active, default.primary_active),
            border: changed(palette.borders_default, default.borders_default),
            active_border: changed(palette.borders_active, default.borders_active),
            background: changed(palette.application_bg_color, default.application_bg_color),
            tab_outline: palette.active_tab_outline.then_some(palette.borders_active),
        }
    }
}

/* Light, then dark. */
static OWN_LOOKS: RwLock<[Option<OwnLook>; 2]> = RwLock::new([None; 2]);
static DARK_IN_USE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn own_look(dark: bool) -> OwnLook {
    OWN_LOOKS
        .read()
        .ok()
        .and_then(|looks| looks[usize::from(dark)])
        .unwrap_or_default()
}

pub fn own_look_in_use() -> OwnLook {
    own_look(DARK_IN_USE.load(std::sync::atomic::Ordering::Relaxed))
}

pub fn active_tab_text_color(palette: &ThemePalette, dark_mode: bool) -> Color32 {
    if dark_mode {
        palette.tab_text_selected
    } else {
        palette.text_header_section
    }
}

pub fn active_tab_text_outline_color(palette: &ThemePalette, dark_mode: bool) -> Color32 {
    let label = active_tab_text_color(palette, dark_mode);
    let background = palette.primary_active;
    let luminance = |color: Color32| {
        let linear = |channel: u8| {
            let value = channel as f32 / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r()) + 0.7152 * linear(color.g()) + 0.0722 * linear(color.b())
    };
    let background_luminance = luminance(background);
    let preferred = if background_luminance > 0.5 {
        Color32::BLACK
    } else {
        Color32::WHITE
    };
    if preferred != label {
        preferred
    } else if preferred == Color32::BLACK {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}
// 🌙 Dark theme palette (defaults)
pub static DEFAULT_PALETTE_DARK: LazyLock<ThemePalette> = LazyLock::new(|| {
    let base = base_color();
    ThemePalette {
        // 🔤 Typography
        text_size: 12.0,
        tooltip_text_size: 13.0,
        sidebar_icon_size: default_sidebar_icon_size(),
        tab_icon_size: default_tab_icon_size(),
        font_name: default_font_name(),

        // 🎯 Brand / primary colors (SExplorer: File Explorer dark grays)
        primary: base,
        primary_hover: Color32::from_rgb(45, 45, 45),
        primary_active: Color32::from_rgb(65, 65, 65),
        text_normal: Color32::WHITE,
        text_header_section: Color32::WHITE,

        // 🧱 Application surfaces
        application_bg_color: Color32::from_rgb(25, 25, 25),
        modal_background_effect_color: Color32::from_black_alpha(180),

        // 🎯 Icons & text
        icon_color: Color32::WHITE,
        icon_windows: Color32::WHITE,
        icon_colored_hover: Color32::WHITE,
        item_viewer_row_text_selected: Color32::WHITE,
        tooltip_text_color: Color32::from_rgb(160, 170, 180),
        tab_text_selected: Color32::WHITE,

        // 🎯 Rows / list items
        row_selected_bg: Color32::from_rgb(65, 65, 65),
        row_bg: Color32::from_rgb(25, 25, 25),
        row_height: default_itemviewer_row_height(),
        sidebar_item_spacing_y: 0.5,

        // 🎯 Handles / borders
        resize_handle: Color32::from_rgb(160, 170, 180),
        borders_default: Color32::from_rgb(58, 58, 58),
        borders_active: base,

        // 🎯 Tab button colors
        tab_close_hover: Color32::from_rgb(200, 52, 52),
        tab_close_active: Color32::WHITE,
        tab_close_normal: Color32::from_rgb(160, 170, 180),
        tab_add_hover: Color32::from_rgb(54, 168, 82),
        pinned_tab_color: Color32::from_rgb(242, 201, 76),
        active_tab_outline: false,

        // 🎯 Drive usage colors
        drive_usage_critical: Color32::from_rgb(220, 60, 60),
        drive_usage_warning: Color32::from_rgb(245, 170, 60),
        drive_usage_normal: Color32::from_rgb(60, 190, 110),
        drive_usage_background: Color32::from_rgba_unmultiplied(160, 170, 180, 20),
        drive_usage_text: Color32::WHITE,

        // ☑️ Checkbox
        checkbox_bg_default: Color32::from_rgba_unmultiplied(160, 170, 180, 20),
        checkbox_checkmark_color: Color32::WHITE,
        checkbox_bg_hover: base,
        checkbox_bg_active: base,

        // 🔘 Buttons
        button_background: Color32::from_rgba_unmultiplied(160, 170, 180, 20),
        button_stroke: Color32::from_rgba_unmultiplied(160, 170, 180, 60),
        button_favorite_fill: Color32::from_rgb(242, 201, 76),
        button_seperator_handle_fill: Color32::from_gray(120),

        // 🎯 Corner radius values
        small_radius: 2,
        medium_radius: 4,
        large_radius: 6,
        tab_active_radius: CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        },
        tab_inactive_radius: CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        },
        tab_button_radius: CornerRadius::same(4),
    }
});

// ☀️ Light theme palette (defaults)
pub static DEFAULT_PALETTE_LIGHT: LazyLock<ThemePalette> = LazyLock::new(|| {
    let base = base_color();
    ThemePalette {
        // 🔤 Typography
        text_size: 12.0,
        tooltip_text_size: 13.0,
        sidebar_icon_size: default_sidebar_icon_size(),
        tab_icon_size: default_tab_icon_size(),
        font_name: default_font_name(),

        // 🎯 Brand / primary colors
        primary: base,
        primary_hover: Color32::from_rgb(234, 234, 234),
        primary_active: Color32::from_rgb(220, 220, 220),
        text_normal: Color32::from_rgb(26, 26, 26),
        text_header_section: Color32::BLACK,

        // 🧱 Application surfaces
        application_bg_color: Color32::WHITE,
        modal_background_effect_color: Color32::from_black_alpha(180),

        // 🎯 Icons & text
        icon_color: Color32::from_rgb(40, 40, 40),
        icon_windows: Color32::WHITE,
        icon_colored_hover: Color32::WHITE,
        item_viewer_row_text_selected: Color32::BLACK,
        tooltip_text_color: Color32::from_rgb(40, 40, 40),
        tab_text_selected: Color32::WHITE,

        // 🎯 Rows / list items
        // Light tint matching the selected-row fill (primary at 40/255 over row_bg),
        // so the black rename text stays readable inside a selected row.
        row_selected_bg: Color32::from_rgb(220, 220, 236),
        row_bg: Color32::from_rgb(240, 245, 250),
        row_height: default_itemviewer_row_height(),
        sidebar_item_spacing_y: 0.5,

        // 🎯 Handles / borders
        resize_handle: Color32::from_rgb(160, 170, 180),
        borders_default: Color32::from_rgba_unmultiplied(110, 85, 160, 40),
        borders_active: base,

        // 🎯 Tab button colors
        tab_close_hover: Color32::from_rgb(200, 52, 52),
        tab_close_active: Color32::WHITE,
        tab_close_normal: Color32::from_rgb(40, 40, 40),
        tab_add_hover: Color32::from_rgb(54, 168, 82),
        pinned_tab_color: Color32::from_rgb(242, 201, 76),
        active_tab_outline: false,

        // 🎯 Drive usage colors
        drive_usage_critical: Color32::from_rgb(200, 52, 52),
        drive_usage_warning: Color32::from_rgb(235, 155, 60),
        drive_usage_normal: Color32::from_rgb(54, 168, 82),
        drive_usage_background: Color32::from_rgba_unmultiplied(200, 210, 220, 120),
        drive_usage_text: Color32::from_rgb(70, 78, 86),

        // ☑️ Checkbox
        checkbox_bg_default: Color32::from_rgba_unmultiplied(160, 170, 180, 95),
        checkbox_checkmark_color: Color32::WHITE,
        checkbox_bg_hover: base,
        checkbox_bg_active: base,

        // 🔘 Buttons
        button_background: Color32::from_rgba_unmultiplied(160, 170, 180, 95),
        button_stroke: Color32::from_rgba_unmultiplied(160, 170, 180, 60),
        button_favorite_fill: Color32::from_rgb(242, 201, 76),
        button_seperator_handle_fill: Color32::from_gray(180),

        // 🎯 Corner radius values
        small_radius: 2,
        medium_radius: 4,
        large_radius: 6,
        tab_active_radius: CornerRadius {
            nw: 8,
            ne: 8,
            sw: 0,
            se: 0,
        },
        tab_inactive_radius: CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        },
        tab_button_radius: CornerRadius::same(4),
    }
});

// 🎯 Runtime-editable palettes
static PALETTE_DARK: LazyLock<RwLock<ThemePalette>> =
    LazyLock::new(|| RwLock::new(DEFAULT_PALETTE_DARK.clone()));
static PALETTE_LIGHT: LazyLock<RwLock<ThemePalette>> =
    LazyLock::new(|| RwLock::new(DEFAULT_PALETTE_LIGHT.clone()));

// Usage:
pub fn get_palette(mode: ThemeMode) -> ThemePalette {
    match mode {
        ThemeMode::Dark => PALETTE_DARK
            .read()
            .map(|p| p.clone())
            .unwrap_or_else(|_| DEFAULT_PALETTE_DARK.clone()),
        ThemeMode::Light => PALETTE_LIGHT
            .read()
            .map(|p| p.clone())
            .unwrap_or_else(|_| DEFAULT_PALETTE_LIGHT.clone()),
    }
}

pub fn get_default_palette(mode: ThemeMode) -> ThemePalette {
    match mode {
        ThemeMode::Dark => DEFAULT_PALETTE_DARK.clone(),
        ThemeMode::Light => DEFAULT_PALETTE_LIGHT.clone(),
    }
}

pub fn set_palette(mode: ThemeMode, palette: ThemePalette) {
    if let Ok(mut looks) = OWN_LOOKS.write() {
        let look = OwnLook::of(&palette, &get_default_palette(mode));
        looks[usize::from(mode == ThemeMode::Dark)] = Some(look);
    }
    let target = match mode {
        ThemeMode::Dark => &PALETTE_DARK,
        ThemeMode::Light => &PALETTE_LIGHT,
    };

    if let Ok(mut guard) = target.write() {
        *guard = palette;
    }
}

pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode) {
    DARK_IN_USE.store(
        mode == ThemeMode::Dark,
        std::sync::atomic::Ordering::Relaxed,
    );
    let theme = match mode {
        ThemeMode::Dark => egui::Theme::Dark,
        ThemeMode::Light => egui::Theme::Light,
    };

    let mut style = (*ctx.style_of(theme)).clone();
    let palette = get_palette(mode);

    style.visuals = match mode {
        ThemeMode::Dark => egui::Visuals::dark(),
        ThemeMode::Light => egui::Visuals::light(),
    };

    // 📐 Layout / spacing
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    style.spacing.window_margin = egui::Margin::same(10);

    /* The handle takes the colour of the text, which is too strong for so large a shape. */
    style.spacing.scroll.active_handle_opacity = 0.4;
    style.spacing.scroll.interact_handle_opacity = 0.55;

    // 🔤 Typography
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::proportional(palette.text_size + 4.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(palette.text_size),
    );

    // 🔲 Shape
    style.visuals.window_corner_radius = CornerRadius::same(palette.large_radius.saturating_add(4));
    style.visuals.widgets.inactive.corner_radius = CornerRadius::same(palette.medium_radius);
    style.visuals.widgets.hovered.corner_radius = CornerRadius::same(palette.medium_radius);
    style.visuals.widgets.active.corner_radius = CornerRadius::same(palette.medium_radius);

    match mode {
        ThemeMode::Dark => {
            style.visuals.panel_fill = palette.application_bg_color;
            style.visuals.faint_bg_color = Color32::from_rgb(29, 29, 29);
            // SExplorer: menus and popups use Explorer's flyout gray.
            style.visuals.window_fill = Color32::from_rgb(44, 44, 44);
            style.visuals.window_stroke = egui::Stroke::new(1.0, Color32::from_rgb(64, 64, 64));
            style.visuals.extreme_bg_color = Color32::from_rgb(56, 56, 56);

            style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(45, 45, 45);

            // 🎯 PRIMARY SYSTEM
            style.visuals.widgets.hovered.bg_fill = palette.primary_hover;
            style.visuals.widgets.hovered.weak_bg_fill = palette.primary_hover;
            style.visuals.widgets.hovered.bg_stroke.color = palette.primary_hover;

            style.visuals.widgets.active.bg_fill = palette.primary_active;

            /* Text selection: white text on the Windows accent, as in every Windows
            text box. List rows paint their own gray selection. */
            style.visuals.selection.bg_fill = palette.primary;
            style.visuals.selection.stroke.color = readable_on(palette.primary);

            // 🔤 Text
            style.visuals.widgets.inactive.fg_stroke.color = Color32::WHITE;
            style.visuals.widgets.hovered.fg_stroke.color = Color32::WHITE;
            style.visuals.widgets.active.fg_stroke.color = Color32::WHITE;

            style.visuals.widgets.noninteractive.fg_stroke.color = Color32::WHITE;
        }

        ThemeMode::Light => {
            style.visuals.panel_fill = palette.application_bg_color;
            style.visuals.faint_bg_color = Color32::from_rgb(244, 246, 249);

            style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(247, 248, 250);

            // 🎯 SAME SYSTEM (just lighter)
            style.visuals.widgets.hovered.bg_fill = palette.primary_hover;
            style.visuals.widgets.hovered.weak_bg_fill = palette.primary_hover;
            style.visuals.widgets.hovered.bg_stroke.color = palette.primary_hover;

            style.visuals.widgets.active.bg_fill = palette.primary_active;

            style.visuals.selection.bg_fill = palette.primary;
            style.visuals.selection.stroke.color = readable_on(palette.primary);

            // 🔤 Text
            style.visuals.widgets.inactive.fg_stroke.color = Color32::from_rgb(35, 41, 47);
            style.visuals.widgets.hovered.fg_stroke.color = Color32::from_rgb(25, 29, 33);
            style.visuals.widgets.active.fg_stroke.color = Color32::from_rgb(15, 18, 22);

            style.visuals.widgets.noninteractive.fg_stroke.color = Color32::from_rgb(70, 78, 86);
        }
    }

    /* Debug builds would outline in red, for one frame, whatever takes the place of something
    else. The bars do that on purpose whenever another tab comes to the front. */
    #[cfg(debug_assertions)]
    {
        style.debug.warn_if_rect_changes_id = false;
    }

    ctx.set_style_of(theme, style);
    ctx.set_theme(theme);
}

pub fn apply_checkbox_colors(ui: &mut egui::Ui, palette: &ThemePalette, checked: bool) {
    let visuals = &mut ui.visuals_mut().widgets;

    // Determine the background color depending on checked state
    let bg_fill = if checked {
        palette.checkbox_bg_active // "base" color when checked
    } else {
        palette.checkbox_bg_default
    };

    // Background fill
    visuals.inactive.bg_fill = bg_fill;
    visuals.hovered.bg_fill = if checked {
        palette.checkbox_bg_active
    } else {
        palette.checkbox_bg_hover
    };
    visuals.active.bg_fill = palette.checkbox_bg_active;

    // Border / stroke
    visuals.inactive.bg_stroke.color = bg_fill;
    visuals.hovered.bg_stroke.color = if checked {
        palette.checkbox_bg_active
    } else {
        palette.checkbox_bg_hover
    };
    visuals.active.bg_stroke.color = palette.checkbox_bg_active;

    // Checkmark color
    visuals.inactive.fg_stroke.color = palette.checkbox_checkmark_color;
    visuals.hovered.fg_stroke.color = palette.checkbox_checkmark_color;
    visuals.active.fg_stroke.color = palette.checkbox_checkmark_color;
}

pub fn regenerate_base_derived_colors(palette: &mut ThemePalette, is_dark: bool) {
    let base = palette.primary;
    let surface = palette.application_bg_color;
    let tint = |amount: f32| surface.lerp_to_gamma(base, amount);

    /* Rows are filled with these, so their text has to stay readable on them. */
    let (hover, active, border) = if is_dark {
        (0.18, 0.42, 60)
    } else {
        (0.10, 0.25, 40)
    };
    palette.primary_hover = tint(hover);
    palette.primary_active = tint(active);
    palette.borders_default = Color32::from_rgba_unmultiplied(base.r(), base.g(), base.b(), border);
    palette.borders_active = base;
    palette.checkbox_bg_hover = base;
    palette.checkbox_bg_active = base;
}

pub fn apply_font_to_context(ctx: &egui::Context, palette: &ThemePalette) {
    let mut fonts = egui::FontDefinitions::default();

    // Load proportional font
    if let Some(font_data) = load_font_data(&palette.font_name) {
        fonts.font_data.insert(
            "custom_proportional".to_string(),
            Arc::new(egui::FontData::from_owned(font_data)),
        );

        fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .insert(0, "custom_proportional".to_string());
    }

    apply_custom_font_definitions(&mut fonts);
    // SExplorer: Segoe Fluent Icons for the Explorer chrome glyphs.
    crate::gui::explorer_style::register_fluent_icons(&mut fonts);
    crate::gui::explorer_style::register_semibold(&mut fonts);

    ctx.set_fonts(fonts);
    ctx.request_repaint();
}

#[cfg(test)]
#[path = "../../tests/unit/theme.rs"]
mod tests;
