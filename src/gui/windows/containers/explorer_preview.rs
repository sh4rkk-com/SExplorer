/* SExplorer: the preview pane (Alt+P), like File Explorer's.

Images, videos, PDFs and anything else Windows can thumbnail use the same
shell thumbnails Explorer uses. Text and code files show their first lines.
Folders and files without a preview show their large icon. */

use crate::core::fs::FileItem;
use crate::core::icons::IconCache;
use crate::core::utils::thumbnails::ThumbnailPriority;
use crate::gui::explorer_style::{self as xs, ExplorerColors};
use crate::gui::windows::containers::structs::TabView;
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Rect, Stroke, pos2, vec2};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

const TEXT_EXTENSIONS: &[&str] = &[
    "txt",
    "md",
    "markdown",
    "json",
    "csv",
    "tsv",
    "log",
    "ini",
    "cfg",
    "conf",
    "toml",
    "yaml",
    "yml",
    "xml",
    "html",
    "htm",
    "css",
    "scss",
    "js",
    "mjs",
    "cjs",
    "ts",
    "tsx",
    "jsx",
    "py",
    "rs",
    "c",
    "h",
    "cpp",
    "hpp",
    "cs",
    "java",
    "kt",
    "go",
    "rb",
    "php",
    "lua",
    "sh",
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "sql",
    "srt",
    "vtt",
    "fuse",
    "setting",
    "glsl",
    "hlsl",
    "dctl",
    "gitignore",
    "env",
    "reg",
    "nfo",
];

const MAX_TEXT_BYTES: usize = 16 * 1024;

struct TextCache {
    path: PathBuf,
    modified: Option<i64>,
    text: Option<String>,
}

static TEXT_CACHE: LazyLock<Mutex<Option<TextCache>>> = LazyLock::new(|| Mutex::new(None));

fn is_text_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| TEXT_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/* First bytes of a text file, decoded leniently. Cached for the selected file. */
fn text_preview(file: &FileItem) -> Option<String> {
    let mut guard = TEXT_CACHE.lock().ok()?;
    if let Some(cache) = guard.as_ref() {
        if cache.path == file.path && cache.modified == file.modified_time_raw {
            return cache.text.clone();
        }
    }
    let text = read_text_head(&file.path);
    *guard = Some(TextCache {
        path: file.path.clone(),
        modified: file.modified_time_raw,
        text: text.clone(),
    });
    text
}

fn read_text_head(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path).ok()?;
    let mut buf = vec![0u8; MAX_TEXT_BYTES];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    // UTF-16 LE with BOM (common for .reg / PowerShell output).
    if buf.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = buf[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&units));
    }
    let start = if buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
        3
    } else {
        0
    };
    // Binary files: give up if there are NUL bytes in the head.
    if buf[start..].iter().take(4096).any(|&b| b == 0) {
        return None;
    }
    Some(String::from_utf8_lossy(&buf[start..]).replace('\t', "    "))
}

pub fn draw_preview_pane(
    ui: &mut egui::Ui,
    rect: Rect,
    view: &mut TabView,
    c: &ExplorerColors,
    icon_cache: &IconCache,
) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, c.content);
    painter.vline(
        rect.left() + 0.5,
        rect.y_range(),
        Stroke::new(1.0, c.divider),
    );
    let inner = rect.shrink2(vec2(16.0, 16.0));

    view.thumbnail_service.pump_completed(ui.ctx());

    let selected: Vec<&PathBuf> = view.explorer_state.selected_paths.iter().collect();
    if selected.len() != 1 {
        let msg = if selected.is_empty() {
            "Select a file to preview."
        } else {
            "Select a single file to preview."
        };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            msg,
            xs::text_font(),
            c.text_secondary,
        );
        return;
    }
    let Some(file) = view.files.iter().find(|f| &f.path == selected[0]).cloned() else {
        return;
    };

    // Text preview
    if !file.is_dir && is_text_file(&file.path) {
        if let Some(text) = text_preview(&file) {
            ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                ui.set_clip_rect(inner);
                egui::ScrollArea::vertical()
                    .id_salt(("sx_preview_text", &file.path))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(text)
                                    .font(FontId::new(12.0, FontFamily::Monospace))
                                    .color(c.text),
                            )
                            .wrap(),
                        );
                    });
            });
            return;
        }
    }

    // Shell thumbnail (images, video, PDF, PSD, ...)
    if !file.is_dir {
        view.thumbnail_service
            .request(&file, ThumbnailPriority::Visible);
        if let Some(tex) = view.thumbnail_service.texture_for(ui.ctx(), &file) {
            let size = tex.size_vec2();
            let scale = (inner.width() / size.x)
                .min(inner.height() / size.y)
                .min(2.0);
            let shown = size * scale.max(0.01);
            let img_rect = Rect::from_center_size(
                pos2(inner.center().x, inner.top() + shown.y * 0.5 + 8.0),
                shown,
            );
            painter.image(
                tex.id(),
                img_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            return;
        }
    }

    // Fallback: large icon and "No preview available."
    let icon_rect = Rect::from_center_size(
        pos2(inner.center().x, inner.center().y - 24.0),
        vec2(48.0, 48.0),
    );
    if let Some(tex) = icon_cache.get(&file.path, file.is_dir) {
        painter.image(
            (&tex).into(),
            icon_rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    let msg = if file.is_dir {
        file.name.as_str()
    } else {
        "No preview available."
    };
    painter.text(
        pos2(inner.center().x, icon_rect.bottom() + 18.0),
        Align2::CENTER_CENTER,
        msg,
        xs::text_font(),
        c.text_secondary,
    );
}
