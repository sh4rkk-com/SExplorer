use crate::core::utils::colors::drive_usage_color;
use crate::core::utils::text::apply_eden_text_overrides;
use crate::gui::explorer_style::{self as xs, ExplorerColors};
use crate::gui::icon_system::{AppIcon, StyledIcon, paint_icon};
use crate::gui::theme::{ThemePalette, error_color, readable_on};
use crate::gui::windows::windowsoverrides::{
    CAPTION_BUTTON_WIDTH, TITLE_BAR_HEIGHT, clamp_dialog_size,
};
use eframe::egui::*;
use std::time::Duration;

// How often an animation (spinner, progress window) asks for its next frame.
// Eden presents without vsync, so `request_repaint()` every frame would run as
// fast as the GPU allows.
pub const ANIMATION_FRAME_INTERVAL: Duration = Duration::from_millis(16);

#[cfg(test)]
#[path = "../../../tests/unit/widgets.rs"]
mod tests;

// Ask for the next animation frame ANIMATION_FRAME_INTERVAL from now.
///
// egui subtracts its predicted frame time (`predicted_dt`, 1/60 s unless the
// integration sets it, and eframe doesn't) from every `request_repaint_after`
// delay, so a bare 16 ms request becomes an immediate repaint. Add it back.
pub fn request_animation_frame(ctx: &Context) {
    let predicted_dt = ctx.input(|i| i.predicted_dt);
    let predicted_dt = Duration::try_from_secs_f32(predicted_dt).unwrap_or_default();
    ctx.request_repaint_after(ANIMATION_FRAME_INTERVAL + predicted_dt);
}

// A loading spinner like `egui::Spinner`, which repaints every frame, but
// capped at ANIMATION_FRAME_INTERVAL.
pub fn loading_spinner(ui: &mut Ui, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    // Screen readers announce it as busy, like egui's.
    response.widget_info(|| WidgetInfo::new(WidgetType::ProgressIndicator));
    if ui.is_rect_visible(rect) {
        request_animation_frame(ui.ctx());

        let color = ui.visuals().strong_text_color();
        let radius = (rect.height().min(rect.width()) / 2.0) - 2.0;
        let n_points = (radius.round() as u32).clamp(8, 128);
        let time = ui.input(|i| i.time);
        let start_angle = time * std::f64::consts::TAU;
        let end_angle = start_angle + 240f64.to_radians() * time.sin();
        let points: Vec<Pos2> = (0..n_points)
            .map(|i| {
                let angle = emath::lerp(start_angle..=end_angle, i as f64 / n_points as f64);
                let (sin, cos) = angle.sin_cos();
                rect.center() + radius * vec2(cos as f32, sin as f32)
            })
            .collect();
        ui.painter()
            .add(Shape::line(points, Stroke::new(3.0, color)));
    }
    response
}

pub fn clickable_active_icon(
    ui: &mut Ui,
    icon: StyledIcon,
    default_color: Color32,
    is_active: bool,
    palette: &ThemePalette,
) -> Response {
    let size = palette.text_size + 2.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());

    let color = if is_active {
        palette.primary
    } else {
        if resp.hovered() {
            palette.primary
        } else {
            default_color
        }
    };

    paint_icon(ui, rect, icon, size, color);

    resp
}

pub fn clickable_icon(ui: &mut Ui, icon: StyledIcon, palette: &ThemePalette) -> Response {
    let size = palette.text_size + 2.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());

    let color = if resp.hovered() {
        palette.primary
    } else {
        ui.visuals().text_color()
    };

    paint_icon(ui, rect, icon, size, color);

    resp
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn clickable_windows_icon(
    ui: &mut Ui,
    icon: StyledIcon,
    hover_bg: Color32,
    palette: &ThemePalette,
) -> Response {
    const BUTTON_WIDTH: f32 = CAPTION_BUTTON_WIDTH;
    const BUTTON_HEIGHT: f32 = TITLE_BAR_HEIGHT;
    const ICON_SIZE: f32 = 16.0;

    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(BUTTON_WIDTH, BUTTON_HEIGHT), Sense::click());

    if resp.hovered() {
        ui.painter().rect_filled(rect, 0.0, hover_bg);
    }

    paint_icon(ui, rect, icon, ICON_SIZE, palette.icon_color);

    resp
}

pub fn rgba_color_edit_button(ui: &mut Ui, color: &mut Color32) -> Response {
    let mut rgba = egui::Rgba::from(*color);

    let response = egui::widgets::color_picker::color_edit_button_rgba(
        ui,
        &mut rgba,
        egui::widgets::color_picker::Alpha::OnlyBlend,
    );

    if response.changed() {
        *color = rgba.into();
    }

    response
}

pub fn drive_usage_bar(ui: &mut Ui, total: u64, free: u64, height: f32, palette: &ThemePalette) {
    let used = total.saturating_sub(free);

    let target_ratio = if total == 0 {
        0.0
    } else {
        used as f32 / total as f32
    };

    let id = ui.id().with("drive_usage_anim");
    let animated_ratio = ui.ctx().animate_value_with_time(
        id,
        target_ratio,
        1.5, // animation speed (lower = faster)
    );

    let max_bar_width = 180.0;
    let bar_width = (ui.available_width() - 8.0).min(max_bar_width);
    let (outer_rect, _) = ui.allocate_exact_size(vec2(bar_width, height), Sense::hover());
    let painter = ui.painter();

    let bar_height = outer_rect.height() * 0.65;
    let y_offset = (outer_rect.height() - bar_height) / 2.0;

    let rect = Rect::from_min_size(
        pos2(outer_rect.min.x, outer_rect.min.y + y_offset),
        vec2(outer_rect.width(), bar_height),
    );
    painter.rect_filled(
        rect,
        CornerRadius::same(palette.small_radius),
        palette.drive_usage_background,
    );

    let fill_width = rect.width() * animated_ratio;

    if fill_width > 0.0 {
        let fill_rect = Rect::from_min_size(rect.min, vec2(fill_width, rect.height()));
        let fill_color = drive_usage_color(target_ratio, palette);

        let radius = palette.small_radius;

        let fill_rounding = if animated_ratio >= 0.999 {
            CornerRadius::same(radius)
        } else {
            CornerRadius {
                nw: radius,
                sw: radius,
                ne: 0,
                se: 0,
            }
        };

        painter.rect_filled(fill_rect, fill_rounding, fill_color);
    }

    let percent = format!("{:.0}%", target_ratio * 100.0);

    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        percent,
        TextStyle::Small.resolve(ui.style()),
        palette.drive_usage_text,
    );
}

pub fn draw_object_drag_ghost(
    ui: &mut Ui,
    palette: &ThemePalette,
    label: &str,
    show_reordering_handle: bool,
) {
    if let Some(pos) = ui.ctx().input(|i| i.pointer.hover_pos()) {
        let painter = ui
            .ctx()
            .layer_painter(LayerId::new(Order::Foreground, Id::new("drag_ghost")));

        let ui_rect = ui.min_rect();
        let ghost_width = ui_rect.width();

        let ghost_rect = Rect::from_center_size(pos, vec2(ghost_width, palette.text_size + 8.0));

        painter.rect_filled(
            ghost_rect,
            CornerRadius::same(palette.medium_radius),
            palette.borders_default,
        );

        let font_id = FontId::new(palette.text_size, FontFamily::Proportional);

        painter.text(
            pos2(ghost_rect.left() + 8.0, ghost_rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font_id,
            palette.text_header_section,
        );

        ui.ctx().set_cursor_icon(CursorIcon::Grab);

        if show_reordering_handle {
            let handle_width = 12.0;

            let handle_rect = Rect::from_min_size(
                pos2(ghost_rect.right() - handle_width - 4.0, ghost_rect.top()),
                vec2(handle_width, ghost_rect.height()),
            );

            egui::Area::new(egui::Id::new("drag_ghost_handle_icon"))
                .order(Order::Foreground)
                .fixed_pos(handle_rect.min)
                .show(ui.ctx(), |icon_ui| {
                    icon_ui.set_min_size(handle_rect.size());
                    paint_icon(
                        icon_ui,
                        icon_ui.max_rect(),
                        AppIcon::DotsSixVertical.regular(),
                        16.0,
                        palette.icon_color,
                    );
                });
        }
    }
}

/* egui draws the edge in the colour of selected text, which has no contrast to a page. */
pub fn draw_focus_edge(ui: &Ui, field: &Response) {
    if field.has_focus() {
        ui.painter().rect_stroke(
            field.rect,
            ui.visuals().widgets.active.corner_radius,
            egui::Stroke::new(1.5, ui.visuals().selection.bg_fill),
            egui::StrokeKind::Inside,
        );
    }
}

pub fn draw_checkbox(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    checked: &mut bool,
    id: impl std::hash::Hash + std::fmt::Debug,
) -> egui::Response {
    let size = ui.available_rect_before_wrap().height().min(12.0);

    // The entire table cell
    let cell = ui.available_rect_before_wrap();

    // Center the checkbox inside the cell
    let rect = egui::Rect::from_center_size(cell.center(), egui::vec2(size, size));

    let response = ui.interact(rect, ui.id().with(id), egui::Sense::click());

    if response.clicked() {
        *checked = !*checked;
    }

    let bg = if *checked {
        palette.checkbox_bg_active
    } else if response.hovered() {
        palette.checkbox_bg_hover
    } else {
        palette.checkbox_bg_default
    };

    let border = if response.hovered() {
        palette.checkbox_bg_hover
    } else if *checked {
        bg
    } else {
        ui.visuals().weak_text_color()
    };

    ui.painter().rect(
        rect,
        egui::CornerRadius::same(palette.medium_radius),
        bg,
        egui::Stroke::new(1.0, border),
        egui::StrokeKind::Middle,
    );

    if *checked {
        let p1 = egui::pos2(rect.left() + 3.0, rect.center().y);
        let p2 = egui::pos2(rect.left() + 6.0, rect.bottom() - 3.0);
        let p3 = egui::pos2(rect.right() - 3.0, rect.top() + 3.0);

        let stroke = egui::Stroke::new(2.0, palette.checkbox_checkmark_color);

        ui.painter().line_segment([p1, p2], stroke);
        ui.painter().line_segment([p2, p3], stroke);
    }

    response
}

pub fn draw_dropdown(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    id: impl std::hash::Hash + std::fmt::Debug,
    width: f32,
    selected_text: impl Into<egui::WidgetText>,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    ui.scope(|ui| {
        // Closed combo styling...
        let visuals = ui.visuals_mut();

        visuals.widgets.hovered.bg_fill = palette.primary_hover;
        visuals.widgets.active.bg_fill = palette.primary_active;
        apply_eden_visual_overrides(ui, palette);
        apply_eden_dropdown_visual_color_overrides(ui, palette);
        egui::ComboBox::from_id_salt(id)
            .width(width)
            .selected_text(selected_text)
            .show_ui(ui, |ui| {
                apply_eden_text_overrides(ui, palette);
                apply_eden_visual_overrides(ui, palette);
                // Popup styling
                ui.style_mut().text_styles.insert(
                    egui::TextStyle::Body,
                    egui::FontId::proportional(palette.text_size),
                );

                ui.style_mut().text_styles.insert(
                    egui::TextStyle::Button,
                    egui::FontId::proportional(palette.text_size),
                );

                ui.style_mut().visuals.selection.stroke.color = palette.text_header_section;

                add_contents(ui);
            });
    });
}

pub fn apply_eden_visual_overrides(ui: &mut egui::Ui, palette: &ThemePalette) {
    let style = ui.style_mut();

    style.spacing.button_padding = egui::vec2(4.0, 2.0);
    style.spacing.item_spacing = egui::vec2(6.0, 2.0);
    style.spacing.menu_margin = egui::Margin::same(4);
    style.spacing.interact_size.y = palette.text_size + 6.0;
}

pub fn apply_eden_dropdown_visual_color_overrides(ui: &mut egui::Ui, palette: &ThemePalette) {
    let visuals = &mut ui.style_mut().visuals;

    visuals.widgets.active.bg_fill = egui::Color32::TRANSPARENT;
    visuals.widgets.active.weak_bg_fill = egui::Color32::TRANSPARENT;
    visuals.widgets.inactive.corner_radius = egui::CornerRadius::same(palette.medium_radius);
    visuals.widgets.hovered.corner_radius = egui::CornerRadius::same(palette.medium_radius);
    visuals.widgets.active.corner_radius = egui::CornerRadius::same(palette.medium_radius);
    visuals.widgets.open.corner_radius = egui::CornerRadius::same(palette.medium_radius);
}

pub fn eden_text_label(ui: &mut egui::Ui, palette: &ThemePalette, text: &str) -> egui::Response {
    apply_eden_text_overrides(ui, palette);
    ui.label(
        egui::RichText::new(text)
            .font(FontId::proportional(palette.text_size))
            .color(palette.text_normal),
    )
}

pub fn eden_button(ui: &mut egui::Ui, palette: &ThemePalette, text: &str) -> egui::Response {
    apply_eden_visual_overrides(ui, palette);
    apply_eden_text_overrides(ui, palette);
    ui.button(egui::RichText::new(text).color(palette.text_normal))
}

pub fn eden_icon_button(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    icon: StyledIcon,
) -> egui::Response {
    apply_eden_visual_overrides(ui, palette);
    let size = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());

    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            ui.visuals().widgets.hovered.corner_radius,
            ui.visuals().widgets.hovered.bg_fill,
        );
    }

    paint_icon(
        ui,
        rect,
        icon,
        palette.text_size + 2.0,
        if response.hovered() {
            palette.primary
        } else {
            palette.text_normal
        },
    );
    response
}

pub fn eden_toggle_button(
    ui: &mut egui::Ui,
    palette: &ThemePalette,
    selected: bool,
    text: &str,
) -> egui::Response {
    apply_eden_visual_overrides(ui, palette);
    apply_eden_text_overrides(ui, palette);
    ui.add(
        egui::Button::new(egui::RichText::new(text).color(if selected {
            palette.text_header_section
        } else {
            palette.text_normal
        }))
        .selected(selected),
    )
}

/* Pages over the window, such as Settings or About. They share one frame, one title bar and
one kind of row, so that labels and controls line up on every one of them.

`show_page` is true once the user wants the page closed: by its button, Escape, or a click
beside it. A page with a height keeps it whatever tab is open, and `page_scroll` fills it; one
without is as high as its contents. A row has its name on the left, with a quieter line of
explanation below it if there is one, and room of a given width for its control on the right,
so long texts take more lines and never run under the control. */
pub const PAGE_MARGIN: f32 = 20.0;
const PAGE_TITLE_HEIGHT: f32 = 48.0;
const PAGE_CONTROL_HEIGHT: f32 = 28.0;
/* Room right of the rows, so that the scroll bar never lies on them. */
const PAGE_SCROLL_ROOM: f32 = 14.0;
const CARD_PADDING: Vec2 = vec2(14.0, 9.0);
const CARD_ROW_HEIGHT: f32 = 42.0;
const TOGGLE_SIZE: Vec2 = vec2(40.0, 20.0);

fn page_colors(ctx: &Context) -> ExplorerColors {
    xs::colors(ctx.global_style().visuals.dark_mode)
}

fn page_style(ui: &mut Ui, palette: &ThemePalette, c: &ExplorerColors) {
    apply_eden_text_overrides(ui, palette);
    let style = ui.style_mut();
    style.text_styles.insert(
        TextStyle::Small,
        FontId::proportional((palette.text_size - 0.5).max(8.0)),
    );
    style.spacing.item_spacing = vec2(8.0, 8.0);
    style.spacing.button_padding = vec2(12.0, 4.0);
    style.spacing.interact_size.y = PAGE_CONTROL_HEIGHT.max(palette.text_size + 12.0);
    let widgets = &mut style.visuals.widgets;
    for (state, fill, edge) in [
        (&mut widgets.inactive, c.nav_row, c.divider),
        (&mut widgets.hovered, c.hover_on(c.nav_row), c.divider),
        (&mut widgets.active, c.pressed, palette.primary),
        (&mut widgets.open, c.pressed, c.divider),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, edge);
        state.fg_stroke.color = c.text;
        state.corner_radius = CornerRadius::same(palette.medium_radius);
        state.expansion = 0.0;
    }
    style.visuals.selection.bg_fill = palette.primary;
}

pub fn show_page(
    ctx: &Context,
    palette: &ThemePalette,
    title: &str,
    (id, width, height): (&str, f32, Option<f32>),
    add_contents: impl FnOnce(&mut Ui),
) -> bool {
    let c = page_colors(ctx);
    let [width, tallest] = clamp_dialog_size(
        [width, height.unwrap_or(f32::INFINITY)],
        ctx.content_rect().size(),
    );
    let mut close = false;
    let page = Modal::new(Id::new(id))
        .backdrop_color(palette.modal_background_effect_color)
        .frame(
            Frame::new()
                .fill(c.nav_row)
                .stroke(Stroke::new(1.0, c.divider))
                .corner_radius(8.0)
                .shadow(epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(110),
                }),
        )
        .show(ctx, |ui| {
            page_style(ui, palette, &c);
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.set_width(width);
            let (bar, _) = ui.allocate_exact_size(vec2(width, PAGE_TITLE_HEIGHT), Sense::hover());
            let cross = Rect::from_center_size(
                pos2(bar.right() - PAGE_TITLE_HEIGHT / 2.0, bar.center().y),
                Vec2::splat(PAGE_CONTROL_HEIGHT),
            );
            let title = xs::fitted_text(
                ui,
                title,
                FontId::new(palette.text_size + 4.0, xs::semibold_family(ctx)),
                c.text,
                cross.left() - bar.left() - PAGE_MARGIN,
            );
            ui.painter().galley(
                pos2(
                    bar.left() + PAGE_MARGIN,
                    bar.center().y - title.size().y / 2.0,
                ),
                title,
                c.text,
            );
            let resp = ui.interact(cross, ui.id().with("close"), Sense::click());
            resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Close"));
            if resp.hovered() || resp.has_focus() {
                ui.painter().rect_filled(cross, 4.0, c.hover_on(c.nav_row));
            }
            xs::paint_glyph(ui.painter(), cross, xs::glyph::CLOSE, 10.0, c.icon);
            close = resp.clicked();
            Frame::new()
                .inner_margin(Margin {
                    left: PAGE_MARGIN as i8,
                    right: PAGE_MARGIN as i8,
                    top: 0,
                    bottom: PAGE_MARGIN as i8,
                })
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let room = (tallest - PAGE_TITLE_HEIGHT - PAGE_MARGIN).max(0.0);
                    if height.is_some() {
                        ui.set_height(room);
                    } else {
                        ui.set_max_height(room);
                    }
                    add_contents(ui);
                });
        });
    page.should_close() || close
}

pub fn page_scroll(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    add_contents: impl FnOnce(&mut Ui),
) {
    ScrollArea::vertical()
        .id_salt(id)
        .auto_shrink(false)
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width() - PAGE_SCROLL_ROOM);
            add_contents(ui);
        });
}

pub fn page_tabs<T: Copy + PartialEq>(
    ui: &mut Ui,
    palette: &ThemePalette,
    open: T,
    tabs: &[(T, String)],
) -> Option<T> {
    const TAB_PADDING: f32 = 10.0;
    let c = page_colors(ui.ctx());
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(2.0 * TAB_PADDING + 4.0, 4.0);
        for (tab, label) in tabs {
            let color = if *tab == open {
                c.text
            } else {
                c.text_secondary
            };
            let text = ui.painter().layout_no_wrap(
                label.clone(),
                FontId::proportional(palette.text_size + 1.0),
                color,
            );
            /* The label begins where everything below it does; its frame reaches further. */
            let (rect, _) = ui.allocate_exact_size(vec2(text.size().x, 32.0), Sense::hover());
            let frame = rect.expand2(vec2(TAB_PADDING, 0.0));
            let resp = ui.interact(frame, ui.id().with(("tab", label)), Sense::click());
            resp.widget_info(|| {
                WidgetInfo::selected(WidgetType::SelectableLabel, true, *tab == open, label)
            });
            if resp.hovered() || resp.has_focus() {
                ui.painter().rect_filled(frame, 4.0, c.hover_on(c.nav_row));
            }
            ui.painter()
                .galley(rect.center() - text.size() / 2.0, text, color);
            if *tab == open {
                let line = Rect::from_center_size(
                    pos2(rect.center().x, rect.bottom() - 1.5),
                    vec2(rect.width(), 3.0),
                );
                ui.painter().rect_filled(line, 1.5, palette.primary);
            }
            if resp.clicked() {
                clicked = Some(*tab);
            }
        }
    });
    clicked
}

pub fn page_heading(ui: &mut Ui, palette: &ThemePalette, text: &str) {
    let c = page_colors(ui.ctx());
    let family = xs::semibold_family(ui.ctx());
    ui.add(
        Label::new(
            RichText::new(text)
                .font(FontId::new(palette.text_size + 1.0, family))
                .color(c.text),
        )
        .wrap(),
    );
}

pub fn page_text(ui: &mut Ui, palette: &ThemePalette, text: &str) -> Response {
    let c = page_colors(ui.ctx());
    ui.add(Label::new(RichText::new(text).size(palette.text_size).color(c.text)).wrap())
}

/* Smaller print below a text. */
pub fn page_note(ui: &mut Ui, palette: &ThemePalette, text: &str) {
    let color = page_colors(ui.ctx()).text_secondary;
    let size = (palette.text_size - 0.5).max(8.0);
    ui.add(Label::new(RichText::new(text).size(size).color(color)).wrap());
}

/* One line; the whole story is in its tooltip. */
pub fn page_problem(ui: &mut Ui, palette: &ThemePalette, text: &str, details: &str) {
    let color = error_color(ui.visuals().dark_mode);
    let text = RichText::new(text).size(palette.text_size).color(color);
    ui.add(Label::new(text).truncate()).on_hover_text(details);
}

pub fn page_link(ui: &mut Ui, palette: &ThemePalette, text: &str) -> Response {
    let color = page_colors(ui.ctx()).input_focus_line;
    let text = RichText::new(text).size(palette.text_size).color(color);
    ui.add(Link::new(text))
}

/* The button shows the colour, and opens a picker for it. */
pub fn page_color(ui: &mut Ui, color: &mut Color32) -> bool {
    ui.spacing_mut().interact_size.x = 48.0;
    let mut chosen = *color;
    let changed = rgba_color_edit_button(ui, &mut chosen).changed();
    /* The picker works in other units, which must not alter a colour nobody touched. */
    if changed {
        *color = chosen;
    }
    changed
}

pub fn page_card(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let c = page_colors(ui.ctx());
    Frame::new()
        .fill(c.input)
        .stroke(Stroke::new(1.0, c.divider))
        .corner_radius(6.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            add_contents(ui);
        });
}

fn card_row(
    ui: &mut Ui,
    palette: &ThemePalette,
    (label, detail): (&str, &str),
    control: f32,
) -> (Rect, Rect) {
    let c = page_colors(ui.ctx());
    let first = ui.min_rect().height() < 1.0;
    let width = ui.available_width();
    let room = (width - 2.0 * CARD_PADDING.x - control - 12.0).max(40.0);
    let layout = |text: &str, size: f32, color: Color32| {
        ui.painter()
            .layout(text.to_owned(), FontId::proportional(size), color, room)
    };
    let label = layout(label, palette.text_size, c.text);
    let detail = (!detail.is_empty())
        .then(|| layout(detail, (palette.text_size - 0.5).max(8.0), c.text_secondary));
    let text_height = label.size().y + detail.as_ref().map_or(0.0, |text| text.size().y + 2.0);
    let height = (text_height + 2.0 * CARD_PADDING.y).max(CARD_ROW_HEIGHT);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if !first {
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(1.0, c.divider));
    }
    let mut at = pos2(
        rect.left() + CARD_PADDING.x,
        rect.center().y - text_height / 2.0,
    );
    let below = label.size().y + 2.0;
    ui.painter().galley(at, label, c.text);
    if let Some(detail) = detail {
        at.y += below;
        ui.painter().galley(at, detail, c.text_secondary);
    }
    let control = Rect::from_min_max(
        pos2(rect.right() - CARD_PADDING.x - control, rect.top()),
        pos2(rect.right() - CARD_PADDING.x, rect.bottom()),
    );
    (rect, control)
}

pub fn page_row<R>(
    ui: &mut Ui,
    palette: &ThemePalette,
    text: (&str, &str),
    control: f32,
    add_control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let (_, room) = card_row(ui, palette, text, control);
    let builder = UiBuilder::new()
        .id_salt(text.0)
        .max_rect(room)
        .layout(Layout::right_to_left(Align::Center));
    add_control(&mut ui.new_child(builder))
}

pub fn page_toggle(ui: &mut Ui, palette: &ThemePalette, text: (&str, &str), on: &mut bool) -> bool {
    let c = page_colors(ui.ctx());
    let (row, room) = card_row(ui, palette, text, TOGGLE_SIZE.x);
    let resp = ui.interact(row, ui.id().with(("toggle", text.0)), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, *on, text.0));
    let rect = Align2::RIGHT_CENTER.align_size_within_rect(TOGGLE_SIZE, room);
    let radius = rect.height() / 2.0;
    let (fill, knob) = if *on {
        (palette.primary, readable_on(palette.primary))
    } else if resp.hovered() {
        (c.hover_on(c.input), c.text_secondary)
    } else {
        (Color32::TRANSPARENT, c.text_secondary)
    };
    let edge = if *on { fill } else { c.text_secondary };
    ui.painter().rect(
        rect,
        radius,
        fill,
        Stroke::new(1.0, edge),
        StrokeKind::Inside,
    );
    let at = if *on {
        rect.right() - radius
    } else {
        rect.left() + radius
    };
    let knob_radius = if resp.hovered() { 7.0 } else { 6.0 };
    ui.painter()
        .circle_filled(pos2(at, rect.center().y), knob_radius, knob);
    if resp.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(3.0),
            radius + 3.0,
            Stroke::new(1.0, c.text),
            StrokeKind::Outside,
        );
    }
    resp.clicked()
}

pub fn page_button(ui: &mut Ui, palette: &ThemePalette, text: &str, main: bool) -> Response {
    let mut label = RichText::new(text).size(palette.text_size);
    if main {
        label = label.color(readable_on(palette.primary));
    }
    let mut button = Button::new(label);
    if main {
        button = button.fill(palette.primary);
    }
    ui.add(button)
}

pub fn page_icon_button(ui: &mut Ui, icon: StyledIcon, hint: &str) -> Response {
    let c = page_colors(ui.ctx());
    let size = Vec2::splat(ui.spacing().interact_size.y);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, hint));
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(rect, 4.0, c.hover_on(c.input));
    }
    paint_icon(ui, rect, icon, 16.0, c.icon);
    resp.on_hover_text(hint)
}

pub fn page_number(
    ui: &mut Ui,
    id: &str,
    value: f32,
    range: std::ops::RangeInclusive<f32>,
    speed: f32,
) -> Option<f32> {
    let kept = ui.id().with(("number", id));
    let mut draft = ui.data(|data| data.get_temp::<f32>(kept)).unwrap_or(value);
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
    let number = DragValue::new(&mut draft)
        .range(range)
        .speed(speed)
        .max_decimals(1)
        .update_while_editing(false);
    /* A number counts once the mouse lets go of it, not at every step on the way. */
    if ui.add_sized(size, number).dragged() {
        ui.data_mut(|data| data.insert_temp(kept, draft));
        return None;
    }
    ui.data_mut(|data| data.remove::<f32>(kept));
    (draft != value).then_some(draft)
}

pub fn page_choice<T: Clone + PartialEq>(
    ui: &mut Ui,
    id: &str,
    current: &T,
    choices: &[(T, String)],
) -> Option<T> {
    let c = page_colors(ui.ctx());
    let shown = choices
        .iter()
        .find(|(value, _)| value == current)
        .map(|(_, label)| label.as_str())
        .unwrap_or_default();
    let mut chosen = None;
    ComboBox::from_id_salt(id)
        .width(ui.available_width())
        .height(280.0)
        .truncate()
        .icon(move |ui, rect, _, _| {
            xs::paint_glyph(ui.painter(), rect, xs::glyph::CHEVRON_DOWN, 9.0, c.icon);
        })
        .selected_text(shown)
        .show_ui(ui, |ui| {
            for (value, label) in choices {
                if ui.selectable_label(value == current, label).clicked() && value != current {
                    chosen = Some(value.clone());
                }
            }
        });
    chosen
}
