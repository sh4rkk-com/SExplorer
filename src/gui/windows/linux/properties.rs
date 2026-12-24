/* The Properties window: what a file is, where it lies, how much it holds, and who may do
what with it. */

use super::file_dialogs::{button, colors, window_frame};
use crate::core::file_dialogs as dialogs;
use crate::core::fs::{DateStyle, filetime_from, filetime_to_string};
use crate::core::icons::IconCache;
use crate::core::utils::files::format_size;
use crate::gui::explorer_style::ExplorerColors;
use eframe::egui;
use egui::{Align, Layout, RichText, vec2};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Totals {
    bytes: AtomicU64,
    on_disk: AtomicU64,
    files: AtomicU64,
    folders: AtomicU64,
    done: AtomicBool,
    stop: AtomicBool,
}

struct Sheet {
    number: u64,
    paths: Vec<PathBuf>,
    kind: String,
    opens_with: String,
    totals: Arc<Totals>,
    /* Of a single item. */
    meta: Option<std::fs::Metadata>,
    link_target: Option<PathBuf>,
    mode: u32,
    owner: String,
    group: String,
}

impl Drop for Sheet {
    fn drop(&mut self) {
        self.totals.stop.store(true, Ordering::Relaxed);
    }
}

static SHEETS: Mutex<(u64, Vec<Sheet>)> = Mutex::new((0, Vec::new()));

pub fn open(paths: &[PathBuf]) {
    let Some(first) = paths.first() else { return };
    let meta = (paths.len() == 1)
        .then(|| std::fs::symlink_metadata(first).ok())
        .flatten();
    if paths.len() == 1 && meta.is_none() {
        dialogs::tell("Properties", format!("{} does not exist.", first.display()));
        return;
    }
    let totals = Arc::new(Totals::default());
    let counting = Arc::clone(&totals);
    let all = paths.to_vec();
    std::thread::spawn(move || {
        /* A folder does not contain itself, but several items do count among themselves. */
        let single = all.len() == 1;
        for path in &all {
            count(path, &counting, single);
        }
        counting.done.store(true, Ordering::Release);
        crate::gui::windows::windowsoverrides::request_repaint();
    });
    let kind = match (&meta, paths.len()) {
        (Some(meta), _) if meta.is_symlink() => "Shortcut (symbolic link)".to_string(),
        (Some(meta), _) if meta.is_dir() => {
            crate::core::utils::files::folder_type_name().to_string()
        }
        (Some(_), _) => {
            let extension = first
                .extension()
                .map(|e| e.to_string_lossy().into_owned())
                .unwrap_or_default();
            let mut names = std::collections::HashMap::new();
            let name =
                crate::core::utils::files::get_file_type_name(&extension, &mut names).to_string();
            if extension.is_empty() {
                name
            } else {
                format!("{name} (.{extension})")
            }
        }
        _ => "Multiple Types".to_string(),
    };
    let opens_with = meta
        .as_ref()
        .filter(|meta| !meta.is_dir())
        .and_then(|_| {
            let kind = crate::core::desktop_entries::type_of(first);
            crate::core::desktop_entries::apps_for_type(&kind)
                .into_iter()
                .next()
        })
        .map(|app| app.name)
        .unwrap_or_default();
    let (owner, group) = meta.as_ref().map_or_else(Default::default, |meta| {
        (
            name_of_id("/etc/passwd", meta.uid()),
            name_of_id("/etc/group", meta.gid()),
        )
    });
    if let Ok(mut sheets) = SHEETS.lock() {
        sheets.0 += 1;
        let number = sheets.0;
        sheets.1.push(Sheet {
            number,
            paths: paths.to_vec(),
            kind,
            opens_with,
            totals,
            mode: meta.as_ref().map_or(0, |meta| meta.permissions().mode()),
            link_target: std::fs::read_link(first).ok(),
            meta,
            owner,
            group,
        });
    }
    crate::gui::windows::windowsoverrides::request_repaint();
}

fn name_of_id(file: &str, id: u32) -> String {
    let id = id.to_string();
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                let mut fields = line.split(':');
                let name = fields.next()?;
                (fields.nth(1)? == id).then(|| name.to_string())
            })
        })
        .unwrap_or(id)
}

/* Links count as themselves, and what other drives hold below is not counted. */
fn count(path: &Path, totals: &Totals, top: bool) {
    let mut waiting = vec![(path.to_path_buf(), top)];
    let device = std::fs::symlink_metadata(path).map(|meta| meta.dev()).ok();
    while let Some((path, top)) = waiting.pop() {
        if totals.stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            if Some(meta.dev()) != device || crate::core::fs::is_kernel_view(&path) {
                continue;
            }
            if !top {
                totals.folders.fetch_add(1, Ordering::Relaxed);
            }
            let entries = std::fs::read_dir(&path).into_iter().flatten().flatten();
            waiting.extend(entries.map(|entry| (entry.path(), false)));
        } else {
            totals.files.fetch_add(1, Ordering::Relaxed);
            totals.bytes.fetch_add(meta.len(), Ordering::Relaxed);
            totals
                .on_disk
                .fetch_add(meta.blocks() * 512, Ordering::Relaxed);
        }
    }
}

fn row(ui: &mut egui::Ui, c: &ExplorerColors, label: &str, value: &str) {
    if value.is_empty() {
        return;
    }
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(vec2(96.0, 18.0), Layout::left_to_right(Align::Min), |ui| {
            ui.set_width(96.0);
            ui.label(RichText::new(label).size(12.5).color(c.text_secondary));
        });
        ui.add(egui::Label::new(RichText::new(value).size(12.5).color(c.text)).wrap());
    });
}

fn line(ui: &mut egui::Ui, c: &ExplorerColors) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), egui::Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        egui::Stroke::new(1.0, c.divider),
    );
}

fn with_bytes(bytes: u64) -> String {
    let digits = bytes.to_string();
    let mut grouped = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{} ({grouped} bytes)", format_size(bytes))
}

pub fn draw(ctx: &egui::Context, icon_cache: Option<&IconCache>) {
    let Ok(mut sheets) = SHEETS.lock() else {
        return;
    };
    if sheets.1.is_empty() {
        return;
    }
    let c = colors(ctx);
    let mut closed = Vec::new();
    for sheet in &mut sheets.1 {
        if !draw_sheet(ctx, &c, sheet, icon_cache) {
            closed.push(sheet.number);
        }
    }
    /* Escape closes the newest one only. */
    if dialogs::current().is_none()
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        && let Some(last) = sheets.1.last()
    {
        closed.push(last.number);
    }
    sheets.1.retain(|sheet| !closed.contains(&sheet.number));
    if sheets
        .1
        .iter()
        .any(|sheet| !sheet.totals.done.load(Ordering::Acquire))
    {
        ctx.request_repaint_after(std::time::Duration::from_millis(150));
    }
}

/* False once it is to be closed. */
fn draw_sheet(
    ctx: &egui::Context,
    c: &ExplorerColors,
    sheet: &mut Sheet,
    icon_cache: Option<&IconCache>,
) -> bool {
    let Some(first) = sheet.paths.first().cloned() else {
        return false;
    };
    let single = sheet.paths.len() == 1;
    let is_dir = sheet.meta.as_ref().is_some_and(|meta| meta.is_dir());
    let name = if single {
        first
            .file_name()
            .map_or_else(|| "/".into(), |name| name.to_string_lossy().into_owned())
    } else {
        format!("{} items", sheet.paths.len())
    };
    let mut open = true;
    let place = 60.0 + (sheet.number % 6) as f32 * 26.0;
    egui::Window::new(format!("{name} Properties"))
        .id(egui::Id::new(("sx_properties", sheet.number)))
        .title_bar(false)
        .resizable(false)
        .default_pos([place * 3.0, place])
        .frame(window_frame(c).inner_margin(18.0))
        .show(ctx, |ui| {
            ui.set_width(380.0);
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.horizontal(|ui| {
                if let Some(icon) = icon_cache.and_then(|cache| cache.get(&first, is_dir)) {
                    ui.add(egui::Image::new(&icon).fit_to_exact_size(vec2(32.0, 32.0)));
                }
                ui.add(egui::Label::new(RichText::new(&name).size(16.0).color(c.text)).truncate());
            });
            line(ui, c);
            row(ui, c, "Type of file:", &sheet.kind);
            row(ui, c, "Opens with:", &sheet.opens_with);
            if let Some(target) = &sheet.link_target {
                row(ui, c, "Target:", &target.to_string_lossy());
            }
            row(
                ui,
                c,
                "Location:",
                &first
                    .parent()
                    .map(|dir| dir.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            );
            let totals = &sheet.totals;
            let get = |value: &AtomicU64| value.load(Ordering::Relaxed);
            row(ui, c, "Size:", &with_bytes(get(&totals.bytes)));
            row(ui, c, "Size on disk:", &with_bytes(get(&totals.on_disk)));
            if is_dir || !single {
                let more = if totals.done.load(Ordering::Acquire) {
                    ""
                } else {
                    " ..."
                };
                row(
                    ui,
                    c,
                    "Contains:",
                    &format!(
                        "{} Files, {} Folders{more}",
                        get(&totals.files),
                        get(&totals.folders)
                    ),
                );
            }
            if let Some(meta) = &sheet.meta {
                line(ui, c);
                for (label, time) in [
                    ("Created:", meta.created()),
                    ("Modified:", meta.modified()),
                    ("Accessed:", meta.accessed()),
                ] {
                    let text = filetime_from(time)
                        .and_then(|raw| filetime_to_string(raw, DateStyle::default(), false))
                        .unwrap_or_default();
                    row(ui, c, label, &text);
                }
                if !meta.is_symlink() {
                    line(ui, c);
                    row(
                        ui,
                        c,
                        "Owner:",
                        &format!("{} : {}", sheet.owner, sheet.group),
                    );
                    draw_permissions(ui, c, &first, &mut sheet.mode, is_dir);
                }
            }
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 34.0),
                Layout::right_to_left(Align::Center),
                |ui| {
                    if button(ui, c, "OK", true) {
                        open = false;
                    }
                    if button(ui, c, "Copy path", false) {
                        let paths: Vec<_> = sheet
                            .paths
                            .iter()
                            .map(|path| path.to_string_lossy())
                            .collect();
                        crate::core::utils::clipboard::copy_text_to_clipboard(
                            None,
                            &paths.join("\n"),
                        );
                    }
                },
            );
        });
    open
}

fn draw_permissions(
    ui: &mut egui::Ui,
    c: &ExplorerColors,
    path: &Path,
    mode: &mut u32,
    is_dir: bool,
) {
    let before = *mode;
    /* Without an edge nobody sees a box that is not ticked. */
    let widgets = &mut ui.visuals_mut().widgets;
    for state in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
    ] {
        state.bg_fill = c.input;
        state.bg_stroke = egui::Stroke::new(1.0, c.text_secondary);
        state.fg_stroke.color = c.text;
    }
    let last = if is_dir { "Enter" } else { "Run" };
    for (who, shift) in [("Owner may:", 6), ("Group may:", 3), ("Others may:", 0)] {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(
                vec2(96.0, 18.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_width(96.0);
                    ui.label(RichText::new(who).size(12.5).color(c.text_secondary));
                },
            );
            for (label, bit) in [("Read", 4), ("Write", 2), (last, 1)] {
                let mask = bit << shift;
                let mut on = *mode & mask != 0;
                if ui
                    .checkbox(&mut on, RichText::new(label).size(12.5).color(c.text))
                    .changed()
                {
                    *mode ^= mask;
                }
            }
        });
    }
    if *mode == before {
        return;
    }
    let permissions = std::fs::Permissions::from_mode(*mode & 0o7777);
    let changed = std::fs::set_permissions(path, permissions);
    /* Drives of other systems accept the change and forget it. */
    let now = std::fs::symlink_metadata(path).map(|meta| meta.permissions().mode());
    let reason = match (&changed, &now) {
        (Err(err), _) => Some(crate::core::utils::files::plain_reason(err)),
        (Ok(()), Ok(now)) if *now != *mode => {
            Some("This drive does not keep permissions.".to_string())
        }
        _ => None,
    };
    *mode = now.unwrap_or(before);
    if let Some(reason) = reason {
        dialogs::tell("Could not change the permissions", reason);
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/linux_properties.rs"]
mod tests;
