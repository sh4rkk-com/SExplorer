/* The go-to box: a few letters lead to an open tab, a folder or a command. A path typed
from the root or from ~ is completed folder by folder. */

use crate::core::i18n::I18n;
use crate::core::utils::paths::same_path;
use crate::gui::explorer_style::{ExplorerColors, colors, glyph, paint_glyph, text_font};
use crate::gui::theme::ThemeMode;
use crate::gui::windows::containers::explorer_chrome::shell_display_name;
use crate::gui::windows::containers::structs::TabsAction;
use crate::gui::windows::mainwindow::MainWindow;
use crate::gui::windows::settings::HOTKEYS;
use crossbeam_channel::Receiver;
use eframe::egui;
use egui::{Align, Align2, Id, Key, Modifiers, RichText, vec2};
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

const WIDTH: f32 = 560.0;
const TOP: f32 = 56.0;
const FIELD_HEIGHT: f32 = 36.0;
const ROW_HEIGHT: f32 = 32.0;
const ROWS_SHOWN: usize = 10;
const MARGIN: f32 = 8.0;
const ICON_WIDTH: f32 = 28.0;
const ICON_SIZE: f32 = 16.0;
const MOST_ENTRIES: usize = 60;
/* A folder's own name says more than the path it lies in. */
const PATH_WORTH: i32 = 3;

/* Commands by their place in the list of shortcuts. */
const COMMANDS: &[usize] = &[3, 18, 19, 2, 20, 23, 6, 21, 22, 7, 9, 10, 1, 8, 0, 25];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Tab(u64),
    Folder(PathBuf),
    Command(usize),
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub title: String,
    pub detail: String,
    pub target: Target,
}

pub struct GoTo {
    query: String,
    entries: Vec<Entry>,
    found: Vec<Entry>,
    marked: usize,
    just_opened: bool,
    follow: bool,
    /* The folder whose folders complete a typed path, and what is in it so far. */
    listed: Option<(PathBuf, Vec<PathBuf>)>,
    listing: Option<Receiver<Vec<PathBuf>>>,
}

pub struct Choice {
    pub target: Target,
    pub new_tab: bool,
}

pub fn find(query: &str, entries: &[Entry]) -> Vec<Entry> {
    let mut scored: Vec<(i32, &Entry)> = entries
        .iter()
        .filter_map(|entry| {
            let title = crate::core::fuzzy::score(query, &entry.title);
            let detail = match entry.target {
                Target::Command(_) => None,
                _ => crate::core::fuzzy::score(query, &entry.detail).map(|s| s / PATH_WORTH),
            };
            title.max(detail).map(|score| (score, entry))
        })
        .collect();
    if !query.trim().is_empty() {
        scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    }
    scored
        .into_iter()
        .take(MOST_ENTRIES)
        .map(|(_, entry)| entry.clone())
        .collect()
}

/* "~/Pic" is the folder ~ and the letters "Pic". */
pub fn typed_path(query: &str, home: Option<&Path>) -> Option<(PathBuf, String)> {
    let query = query.trim_start();
    let full = match query.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(MAIN_SEPARATOR) => {
            format!("{}{rest}", home?.display())
        }
        _ => query.to_string(),
    };
    if !Path::new(&full).is_absolute() {
        return None;
    }
    let (folder, letters) = full.rsplit_once(MAIN_SEPARATOR)?;
    let folder = format!("{folder}{MAIN_SEPARATOR}");
    Some((PathBuf::from(folder), letters.to_string()))
}

fn folder_entry(path: PathBuf) -> Entry {
    let title =
        crate::core::launch::own_place_name(&path).unwrap_or_else(|| shell_display_name(&path));
    let detail = if crate::core::launch::is_virtual_path(&path) {
        String::new()
    } else {
        path.display().to_string()
    };
    Entry {
        title,
        detail,
        target: Target::Folder(path),
    }
}

impl GoTo {
    pub fn new(entries: Vec<Entry>) -> Self {
        let mut go_to = Self {
            query: String::new(),
            entries,
            found: Vec::new(),
            marked: 0,
            just_opened: true,
            follow: false,
            listed: None,
            listing: None,
        };
        go_to.update();
        go_to
    }

    fn update(&mut self) {
        self.marked = 0;
        self.follow = true;
        let Some((folder, letters)) = typed_path(&self.query, dirs::home_dir().as_deref()) else {
            self.found = find(&self.query, &self.entries);
            return;
        };
        if self
            .listed
            .as_ref()
            .is_none_or(|(known, _)| *known != folder)
        {
            self.listed = Some((folder.clone(), Vec::new()));
            self.listing = Some(list_folders(folder.clone()));
        }
        let hidden = letters.starts_with('.');
        let children: Vec<Entry> = self
            .listed
            .iter()
            .flat_map(|(_, children)| children)
            .filter(|path| hidden || !is_hidden(path))
            .cloned()
            .map(|path| {
                let mut entry = folder_entry(path);
                entry.detail.clear();
                entry
            })
            .collect();
        self.found = find(&letters, &children);
        if letters.is_empty() {
            self.found.insert(0, folder_entry(folder));
        }
    }

    fn take_listing(&mut self) {
        let Some(folders) = self.listing.as_ref().and_then(|rx| rx.try_recv().ok()) else {
            return;
        };
        self.listing = None;
        if let Some((_, children)) = self.listed.as_mut() {
            *children = folders;
        }
        self.update();
    }

    /* Tab writes the marked folder into the field, so that the next one can be typed. */
    fn complete(&mut self) -> bool {
        let Some(Target::Folder(path)) = self.found.get(self.marked).map(|e| &e.target) else {
            return false;
        };
        if !path.is_absolute() {
            return false;
        }
        let mut text = path.display().to_string();
        if !text.ends_with(MAIN_SEPARATOR) {
            text.push(MAIN_SEPARATOR);
        }
        self.query = text;
        self.update();
        true
    }
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

fn list_folders(folder: PathBuf) -> Receiver<Vec<PathBuf>> {
    let (tx, rx) = crossbeam_channel::bounded(1);
    std::thread::spawn(move || {
        let mut folders: Vec<PathBuf> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        folders.sort_by_key(|path| path.to_string_lossy().to_lowercase());
        let _ = tx.send(folders);
        crate::gui::windows::windowsoverrides::request_repaint();
    });
    rx
}

/* None while it stays open; Some(None) when it was dismissed. */
pub fn draw_go_to(
    ctx: &egui::Context,
    go_to: &mut GoTo,
    i18n: &I18n,
    shortcuts: &[String],
    dark: bool,
) -> Option<Option<Choice>> {
    go_to.take_listing();
    let c = colors(dark);
    let (up, down, page_up, page_down, tab, enter, new_tab, escape) = ctx.input_mut(|input| {
        let mut pressed = |modifiers, key| input.consume_key(modifiers, key);
        (
            pressed(Modifiers::NONE, Key::ArrowUp),
            pressed(Modifiers::NONE, Key::ArrowDown),
            pressed(Modifiers::NONE, Key::PageUp),
            pressed(Modifiers::NONE, Key::PageDown),
            pressed(Modifiers::NONE, Key::Tab),
            pressed(Modifiers::NONE, Key::Enter),
            pressed(Modifiers::COMMAND, Key::Enter),
            pressed(Modifiers::NONE, Key::Escape),
        )
    });
    if escape {
        return Some(None);
    }
    let last = go_to.found.len().saturating_sub(1);
    let before = go_to.marked;
    go_to.marked = match (up, down, page_up, page_down) {
        (true, ..) if before == 0 => last,
        (true, ..) => before - 1,
        (_, true, ..) if before >= last => 0,
        (_, true, ..) => before + 1,
        (_, _, true, _) => before.saturating_sub(ROWS_SHOWN),
        (_, _, _, true) => (before + ROWS_SHOWN).min(last),
        _ => before.min(last),
    };
    go_to.follow |= go_to.marked != before;
    let completed = tab && go_to.complete();

    let mut chosen = (enter || new_tab)
        .then(|| go_to.found.get(go_to.marked))
        .flatten()
        .map(|entry| (entry.target.clone(), new_tab));

    let screen = ctx.content_rect();
    let width = WIDTH.min(screen.width() - 2.0 * MARGIN);
    let shown = egui::Area::new(Id::new("go_to"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_TOP, vec2(0.0, TOP))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style())
                .fill(c.nav_row)
                .stroke(egui::Stroke::new(1.0, c.divider))
                .corner_radius(MARGIN)
                .inner_margin(MARGIN)
                .show(ui, |ui| {
                    ui.set_width(width - 2.0 * MARGIN);
                    ui.spacing_mut().item_spacing.y = MARGIN / 2.0;
                    draw_field(ui, go_to, i18n, &c, completed);
                    if go_to.found.is_empty() {
                        nothing_found(ui, i18n, &c);
                    }
                    if let Some(clicked) = draw_entries(ui, go_to, i18n, shortcuts, &c) {
                        chosen = Some(clicked);
                    }
                });
        });
    if let Some((target, new_tab)) = chosen {
        return Some(Some(Choice { target, new_tab }));
    }
    let opened = std::mem::take(&mut go_to.just_opened);
    let clicked_away = !opened
        && ctx.input(|input| {
            input.pointer.any_pressed()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|at| !shown.response.rect.contains(at))
        });
    clicked_away.then_some(None)
}

fn draw_field(
    ui: &mut egui::Ui,
    go_to: &mut GoTo,
    i18n: &I18n,
    c: &ExplorerColors,
    completed: bool,
) {
    let id = Id::new("go_to_field");
    let field = ui.add_sized(
        vec2(ui.available_width(), FIELD_HEIGHT),
        egui::TextEdit::singleline(&mut go_to.query)
            .id(id)
            .font(crate::gui::explorer_style::address_font())
            .text_color(c.text)
            .hint_text(RichText::new(i18n.tr("go_to_hint")).color(c.text_secondary))
            .margin(egui::Margin::symmetric(MARGIN as i8, 0))
            .vertical_align(Align::Center)
            .lock_focus(true),
    );
    if !field.has_focus() {
        field.request_focus();
    }
    crate::core::utils::widgets::draw_focus_edge(ui, &field);
    if completed {
        let end = egui::text::CCursor::new(go_to.query.chars().count());
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ui.ctx(), id);
    }
    if field.changed() {
        go_to.update();
    }
}

fn nothing_found(ui: &mut egui::Ui, i18n: &I18n, c: &ExplorerColors) {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), egui::Sense::hover());
    ui.painter().text(
        rect.left_center() + vec2(MARGIN, 0.0),
        Align2::LEFT_CENTER,
        i18n.tr("go_to_nothing"),
        text_font(),
        c.text_secondary,
    );
}

fn draw_entries(
    ui: &mut egui::Ui,
    go_to: &mut GoTo,
    i18n: &I18n,
    shortcuts: &[String],
    c: &ExplorerColors,
) -> Option<(Target, bool)> {
    if go_to.found.is_empty() {
        return None;
    }
    let mut chosen = None;
    let height = ROW_HEIGHT * go_to.found.len().min(ROWS_SHOWN) as f32;
    let room =
        (ui.ctx().content_rect().bottom() - ui.cursor().top() - 2.0 * MARGIN).max(ROW_HEIGHT);
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut area = egui::ScrollArea::vertical()
        .max_height(height.min(room))
        .auto_shrink([false, true]);
    if std::mem::take(&mut go_to.follow) {
        let top = go_to.marked as f32 * ROW_HEIGHT;
        let id = ui.make_persistent_id(Id::new("go_to_list"));
        let offset = egui::scroll_area::State::load(ui.ctx(), id).map_or(0.0, |s| s.offset.y);
        let view = height.min(room);
        area = area.vertical_scroll_offset(offset.max(top + ROW_HEIGHT - view).min(top));
    }
    /* The box remembers how high it was, which must not hold back a longer list. */
    let size = vec2(ui.available_width(), height.min(room));
    let place = egui::Rect::from_min_size(ui.cursor().min, size);
    ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
        area.id_salt("go_to_list")
            .show_rows(ui, ROW_HEIGHT, go_to.found.len(), |ui, rows| {
                for at in rows {
                    let entry = &go_to.found[at];
                    let (rect, row) = ui.allocate_exact_size(
                        vec2(ui.available_width(), ROW_HEIGHT),
                        egui::Sense::click(),
                    );
                    if at == go_to.marked {
                        ui.painter().rect_filled(rect, MARGIN / 2.0, c.nav_selected);
                    } else if row.hovered() {
                        ui.painter().rect_filled(rect, MARGIN / 2.0, c.hover);
                    }
                    draw_entry(ui, rect, entry, i18n, shortcuts, c);
                    if row.clicked() || row.middle_clicked() {
                        let new_tab = row.middle_clicked() || ui.input(|i| i.modifiers.command);
                        chosen = Some((entry.target.clone(), new_tab));
                    }
                }
            });
    });
    chosen
}

fn draw_entry(
    ui: &egui::Ui,
    rect: egui::Rect,
    entry: &Entry,
    i18n: &I18n,
    shortcuts: &[String],
    c: &ExplorerColors,
) {
    let (icon, right) = match &entry.target {
        Target::Tab(_) => (glyph::NEW_TAB, i18n.tr("go_to_open_tab")),
        Target::Folder(_) => (glyph::FOLDER_OPEN, String::new()),
        Target::Command(index) => (
            glyph::SETTINGS,
            shortcuts
                .get(*index)
                .cloned()
                .unwrap_or_else(|| HOTKEYS[*index].0.to_string()),
        ),
    };
    let painter = ui.painter().with_clip_rect(rect);
    let place = egui::Rect::from_min_size(rect.min, vec2(ICON_WIDTH + MARGIN, rect.height()));
    paint_glyph(&painter, place, icon, ICON_SIZE, c.text_secondary);
    let right = painter.text(
        rect.right_center() - vec2(MARGIN * 1.5, 0.0),
        Align2::RIGHT_CENTER,
        right,
        text_font(),
        c.text_secondary,
    );
    let mut text = egui::text::LayoutJob::single_section(
        entry.title.clone(),
        egui::TextFormat::simple(text_font(), c.text),
    );
    if !entry.detail.is_empty() {
        text.append(
            &entry.detail,
            MARGIN * 1.5,
            egui::TextFormat::simple(text_font(), c.text_secondary),
        );
    }
    let left = place.right();
    text.wrap =
        egui::text::TextWrapping::truncate_at_width((right.left() - MARGIN - left).max(0.0));
    let text = painter.layout_job(text);
    let at = egui::pos2(left, rect.center().y - text.size().y / 2.0);
    painter.galley(at, text, c.text);
}

impl MainWindow {
    pub(crate) fn toggle_go_to(&mut self, ctx: &egui::Context) {
        self.go_to = match self.go_to {
            Some(_) => None,
            None => Some(GoTo::new(self.go_to_entries(ctx))),
        };
    }

    fn go_to_entries(&self, ctx: &egui::Context) -> Vec<Entry> {
        let mut entries: Vec<Entry> = Vec::new();
        let active = self.active_tab().id;
        for tab in self.tabs.iter().filter(|tab| tab.id != active) {
            let mut entry = folder_entry(tab.primary_view.nav.current.clone());
            entry.target = Target::Tab(tab.id);
            entries.push(entry);
        }
        let here = self.current_nav();
        let mut folders = vec![
            PathBuf::from(crate::core::fs::MY_HOME_PATH),
            PathBuf::from(crate::core::fs::MY_PC_PATH),
            PathBuf::from(crate::core::fs::MY_RECYCLE_BIN_PATH),
        ];
        folders.extend(
            ["Everything", "Network"]
                .into_iter()
                .filter_map(crate::core::launch::own_place_named),
        );
        folders.extend(dirs::home_dir());
        folders.extend(
            crate::core::quick_access::items(ctx)
                .into_iter()
                .map(|item| item.path)
                .filter(|path| path.is_absolute()),
        );
        folders.extend(here.back.iter().rev().cloned());
        folders.extend(here.forward.iter().rev().cloned());
        for tab in self.tabs.iter().filter(|tab| tab.id != active) {
            folders.extend(tab.primary_view.nav.back.iter().rev().cloned());
        }
        folders.extend(here.current.ancestors().skip(1).map(Path::to_path_buf));
        let view = self.active_tab().view(self.focused_split);
        folders.extend(
            view.files
                .iter()
                .filter(|item| item.is_dir)
                .map(|item| item.path.clone()),
        );
        let mut seen: Vec<PathBuf> = vec![here.current.clone()];
        for folder in folders {
            let known =
                folder.as_os_str().is_empty() || seen.iter().any(|other| same_path(other, &folder));
            if !known {
                seen.push(folder.clone());
                entries.push(folder_entry(folder));
            }
        }
        entries.extend(COMMANDS.iter().map(|index| Entry {
            title: self.i18n.tr(HOTKEYS[*index].1),
            detail: String::new(),
            target: Target::Command(*index),
        }));
        entries
    }

    pub(crate) fn handle_draw_go_to(&mut self, ctx: &egui::Context) {
        let dark = self.theme == ThemeMode::Dark;
        let shortcuts = &self.settings_window.current_settings.hotkey_values;
        let Some(go_to) = self.go_to.as_mut() else {
            return;
        };
        let Some(answer) = draw_go_to(ctx, go_to, &self.i18n, shortcuts, dark) else {
            return;
        };
        self.go_to = None;
        ctx.request_repaint();
        let Some(Choice { target, new_tab }) = answer else {
            return;
        };
        match target {
            Target::Tab(id) => {
                let action = TabsAction {
                    activate: Some(id),
                    ..Default::default()
                };
                self.handle_tabs_action(Some(action), None);
            }
            Target::Folder(path) if new_tab => self.open_new_tab(path),
            Target::Folder(path) => self.go_to_place(path),
            Target::Command(index) => self.run_command(ctx, index),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/go_to.rs"]
mod tests;
