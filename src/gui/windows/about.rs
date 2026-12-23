use crate::core::i18n::I18n;
use crate::core::utils::widgets::{
    page_button, page_card, page_heading, page_link, page_row, page_text, show_page,
};
use crate::gui::theme::ThemePalette;
use crate::gui::windows::structs::AboutWindow;
use eframe::egui;

const REPOSITORY: &str = "https://github.com/sh4rkk-com/SExplorer";
const ORIGIN: &str = "https://github.com/mtucciarone/EdenExplorer";
const VALUE_WIDTH: f32 = 270.0;

/* Gives back the address of a link that was clicked. */
pub fn draw_about_window(
    i18n: &I18n,
    ctx: &egui::Context,
    settings: &mut AboutWindow,
    palette: &ThemePalette,
) -> Option<&'static str> {
    if !settings.open {
        return None;
    }
    let mut clicked = None;
    let mut close = false;
    let frame = ("about_page", 460.0, None);
    let closed = show_page(ctx, palette, &i18n.tr("about"), frame, |ui| {
        page_heading(ui, palette, "SExplorer");
        page_text(ui, palette, &i18n.tr("about_description"));
        ui.add_space(4.0);
        page_card(ui, |ui| {
            let mut row = |label: &str, value: &str, link: Option<&'static str>| {
                page_row(ui, palette, (&i18n.tr(label), ""), VALUE_WIDTH, |ui| {
                    let Some(link) = link else {
                        page_text(ui, palette, value);
                        return;
                    };
                    if page_link(ui, palette, value).on_hover_text(link).clicked() {
                        clicked = Some(link);
                    }
                });
            };
            row("about_current_version", env!("CARGO_PKG_VERSION"), None);
            row("about_repo", "sh4rkk-com/SExplorer", Some(REPOSITORY));
            row("about_author", "sh4rkk", None);
            row(
                "about_based_on",
                "EdenExplorer (Matthew Tucciarone)",
                Some(ORIGIN),
            );
            row("about_license", "MIT", None);
        });
        ui.add_space(4.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            close = page_button(ui, palette, &i18n.tr("close"), true).clicked();
        });
    });
    settings.open = !(closed || close);
    clicked
}
