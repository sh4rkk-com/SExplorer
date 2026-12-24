/* The box that appears when the pointer rests on a file or folder, with what Explorer tells
there: kind, dimensions, size and date, and for a folder what is in it. */

use crate::core::fs::FileItem;
use crate::core::i18n::I18n;
use crate::core::utils::files::{format_size, get_file_type_name, picture_dimensions};
use crate::gui::explorer_style::text_font;
use eframe::egui;
use egui::{RichText, Tooltip};
use std::collections::HashMap;

const WIDEST: f32 = 360.0;

fn is_picture(extension: &str) -> bool {
    image::ImageFormat::from_extension(extension).is_some()
}

fn lines(ctx: &egui::Context, item: &FileItem) -> Option<Vec<(&'static str, String)>> {
    let mut lines = Vec::new();
    if item.is_dir {
        let inside = crate::core::item_info::inside(
            &item.path,
            crate::gui::windows::windowsoverrides::request_repaint,
        )?;
        lines.push(("item_info_created", item.created_time.clone()));
        lines.push(("item_info_modified", item.modified_time.clone()));
        lines.push(("item_info_size", inside.size.map(format_size)));
        lines.push(("item_info_folders", Some(inside.folders.clone())));
        lines.push(("item_info_files", Some(inside.files.clone())));
    } else {
        let extension = item
            .path
            .extension()
            .map(|extension| extension.to_string_lossy().into_owned())
            .unwrap_or_default();
        let kind = get_file_type_name(&extension, &mut HashMap::new()).to_string();
        lines.push(("item_info_type", Some(kind)));
        if is_picture(&extension) {
            let dimensions = picture_dimensions(ctx, &item.path, item.modified_time_raw);
            lines.push(("item_info_dimensions", dimensions));
        }
        lines.push(("item_info_size", item.file_size.map(format_size)));
        lines.push(("item_info_modified", item.modified_time.clone()));
    }
    Some(
        lines
            .into_iter()
            .filter_map(|(key, text)| Some((key, text.filter(|text| !text.is_empty())?)))
            .collect(),
    )
}

/* `whole_name` is shown on top where the list had to cut the name short. */
pub fn show_item_tooltip(
    response: &egui::Response,
    item: &FileItem,
    whole_name: Option<&str>,
    i18n: &I18n,
) {
    /* Only one box is open at a time, so the next item's has to wait for this one to go. */
    if !response.hovered() {
        if response.is_tooltip_open() {
            response.ctx.request_repaint();
        }
        return;
    }
    if !Tooltip::should_show_tooltip(response, false) {
        return;
    }
    let Some(lines) = lines(&response.ctx, item) else {
        return;
    };
    Tooltip::for_widget(response)
        .at_pointer()
        .gap(16.0)
        .width(WIDEST)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            if let Some(name) = whole_name {
                ui.label(RichText::new(name).font(text_font()).strong());
            }
            for (key, text) in lines {
                ui.label(RichText::new(format!("{}: {text}", i18n.tr(key))).font(text_font()));
            }
        });
}
