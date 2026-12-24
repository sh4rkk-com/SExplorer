/* Everything: a search box over a list of every file and folder there is. The list can hold
millions of rows, so only those in sight are ever laid out.

`EverythingPage` is a page of the main window like Home. `EverythingWindow` shows the same page
on its own, for the application menu and `sexplorer --everything`. */

use super::file_dialogs::{self, colors};
use super::windowsoverrides as native;
use crate::core::everything::query::Filter;
use crate::core::everything::{self, Engine, Options, Request, Results, SortBy, scan};
use crate::core::file_dialogs as dialogs;
use crate::core::fs::{DateStyle, filetime_from_unix, filetime_to_string};
use crate::core::icons::IconCache;
use crate::core::utils::clipboard;
use crate::core::utils::files::{FileOpKind, FileOpProgress, file_op_async, format_size};
use crate::core::window_family;
use crate::core::window_handle::HWND;
use crate::gui::dragdrop::DragDropBackend;
use crate::gui::explorer_style::{self as xs, ExplorerColors, glyph, paint_glyph};
use crate::gui::theme::{ThemeMode, apply_font_to_context, apply_theme, get_palette};
use crate::gui::windows::containers::explorer_chrome as chrome;
use crate::gui::windows::dragdrop::NativeDragDropBackend;
use eframe::egui;
use egui::{Align2, Color32, CursorIcon, Key, Modifiers, Rect, Sense, Stroke, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const TITLE_HEIGHT: f32 = 40.0;
const SEARCH_HEIGHT: f32 = 48.0;
const HEADER_HEIGHT: f32 = 28.0;
const STATUS_HEIGHT: f32 = 24.0;
const SCROLLBAR_WIDTH: f32 = 12.0;
const SMALLEST_COLUMN: f32 = 60.0;

/* What the disk says now about the rows in sight; None once a file is gone. */
type Fresh = HashMap<u32, Option<(u64, i64)>>;

struct FileList {
    top: f64,
    /* Rows by position; `cursor` is where the keyboard is, `anchor` where Shift began. */
    selected: HashSet<u32>,
    cursor: Option<usize>,
    anchor: usize,
    /* Keys go to the list rather than to the search box. */
    active: bool,
    widths: [f32; 4],
}

/* What the page wants done; how depends on the window it is in. */
pub enum Wish {
    OpenFolder(PathBuf),
    /* Open the folder an item lies in, with the item selected. */
    Show(PathBuf),
    Drag(Vec<PathBuf>),
    Close,
}

pub struct EverythingPage {
    engine: Arc<Engine>,
    request: Request,
    results: Arc<Results>,
    list: FileList,
    fresh: Arc<Mutex<Fresh>>,
    reading_fresh: Arc<AtomicBool>,
    fresh_for: Option<(usize, usize, *const Results)>,
    hwnd: Option<HWND>,
    pressed_row: Option<usize>,
    focus_search: bool,
    search_id: Option<egui::Id>,
    last_pass: u64,
    date_style: DateStyle,
    clock_24h: bool,
    operations: Vec<crossbeam_channel::Receiver<FileOpProgress>>,
    wishes: Vec<Wish>,
}

struct EverythingWindow {
    page: EverythingPage,
    asked: Arc<Mutex<Option<String>>>,
    icons: Option<IconCache>,
    hwnd: Option<HWND>,
    drag: Option<NativeDragDropBackend>,
    theme: Option<ThemeMode>,
    shown: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Command {
    Open,
    OpenPath,
    Copy,
    Cut,
    CopyPath,
    CopyName,
    Properties,
    Delete { for_good: bool },
}

pub fn run(wgpu_options: eframe::egui_wgpu::WgpuConfiguration, text: String) -> eframe::Result<()> {
    if everything::show_running(&text) {
        return Ok(());
    }
    let (width, height) = native::screen_size().unwrap_or((1280.0, 800.0));
    let icon = crate::core::icon_art::rgba(crate::core::icon_art::Art::Everything, 128)
        .map(|rgba| egui::IconData {
            rgba,
            width: 128,
            height: 128,
        })
        .unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Everything")
            .with_app_id("SExplorer-Everything")
            .with_decorations(false)
            .with_min_inner_size(native::MIN_SIZE)
            .with_inner_size([(width * 0.62).max(760.0), (height * 0.7).max(480.0)])
            .with_icon(icon),
        wgpu_options,
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "SExplorer-Everything",
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            native::set_egui_ctx(&cc.egui_ctx);
            dialogs::set_has_window(true);
            Ok(Box::new(EverythingWindow::new(&cc.egui_ctx, text)))
        }),
    )
}

/* Never longer than its track, which is next to nothing in a very low window. */
fn scroll_handle_length(rows: f64, count: f64, track: f32) -> f32 {
    const SHORTEST: f32 = 28.0;
    ((rows / count) as f32 * track)
        .max(SHORTEST)
        .min(track.max(0.0))
}

/* Where a row of one list is in the next. Another index has other ids for the same files. */
fn moved_row(old: &Results, new: &Results, row: usize) -> Option<usize> {
    let mut id = *old.ids.get(row)?;
    if !Arc::ptr_eq(&old.index, &new.index) {
        let path = old.index.read().ok()?.path(id);
        id = new.index.read().ok()?.find_path(&path)?;
    }
    new.ids.iter().position(|other| *other == id)
}

/* The path column takes up what a resized window has more or less. Once it has nothing left
to give, the others make room in turn, the name first. */
fn fitted_columns(mut widths: [f32; 4], room: f32) -> [f32; 4] {
    widths[1] = SMALLEST_COLUMN;
    for column in [0, 3, 2] {
        let missing = (widths.iter().sum::<f32>() - room).max(0.0);
        widths[column] = (widths[column] - missing).max(SMALLEST_COLUMN.min(widths[column]));
    }
    let others = widths[0] + widths[2] + widths[3];
    widths[1] = (room - others).max(SMALLEST_COLUMN);
    widths
}

/* Files that are gone from the list are no longer selected. */
fn still_listed(selected: &HashSet<u32>, ids: &[u32]) -> HashSet<u32> {
    let listed = ids.iter().copied().filter(|id| selected.contains(id));
    listed.take(selected.len()).collect()
}

/* The same files in another index, unless there are too many of them to look up. */
fn moved_selection(selected: &HashSet<u32>, old: &Results, new: &Results) -> HashSet<u32> {
    const MOST: usize = 2_000;
    let (Ok(before), Ok(now)) = (old.index.read(), new.index.read()) else {
        return HashSet::new();
    };
    let ids = selected.iter().take(MOST);
    ids.filter_map(|id| now.find_path(&before.path(*id)))
        .collect()
}

impl EverythingPage {
    pub fn new(ctx: &egui::Context, text: String) -> Self {
        let waker = ctx.clone();
        Self {
            engine: Engine::start(move || waker.request_repaint()),
            request: Request {
                text,
                options: Options::default(),
                filter: Filter::Everything,
                sort: SortBy::Name,
                ascending: true,
            },
            results: Arc::default(),
            list: FileList {
                top: 0.0,
                selected: HashSet::new(),
                cursor: None,
                anchor: 0,
                active: false,
                widths: [0.0; 4],
            },
            fresh: Arc::default(),
            reading_fresh: Arc::default(),
            fresh_for: None,
            hwnd: None,
            pressed_row: None,
            focus_search: true,
            search_id: None,
            last_pass: 0,
            date_style: DateStyle::default(),
            clock_24h: false,
            operations: Vec::new(),
            wishes: Vec::new(),
        }
    }

    pub fn set_dates(&mut self, style: DateStyle, clock_24h: bool) {
        self.date_style = style;
        self.clock_24h = clock_24h;
    }

    pub fn rebuild(&self) {
        self.engine.request_rebuild();
    }

    pub fn set_in_view(&self, in_view: bool) {
        self.engine.set_in_view(in_view);
    }

    pub fn focus_search(&mut self) {
        self.focus_search = true;
    }

    /* Ends the work on the index and keeps it for the next time. */
    pub fn finish(&self) {
        if !self.engine.stop.swap(true, Ordering::AcqRel) {
            scan::save(&self.engine);
        }
    }

    /* `takes_keys`: nothing lies over the page, and it is the side that was used last. */
    pub fn draw(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        c: &ExplorerColors,
        icons: &IconCache,
        hwnd: Option<HWND>,
        takes_keys: bool,
    ) -> Vec<Wish> {
        let ctx = ui.ctx().clone();
        self.hwnd = hwnd;
        /* Coming to the page is for typing what to look for. */
        let pass = ctx.cumulative_pass_nr();
        if pass > self.last_pass + 1 {
            self.focus_search |= takes_keys;
            self.engine.request_recheck();
        }
        self.last_pass = pass;
        let came_back = ctx.input(|i| {
            i.events
                .iter()
                .any(|event| matches!(event, egui::Event::WindowFocused(true)))
        });
        if came_back {
            self.engine.request_recheck();
            self.fresh_for = None;
        }
        self.follow_operations();
        self.take_results();
        let search = Rect::from_min_size(rect.min, vec2(rect.width(), SEARCH_HEIGHT));
        let list = Rect::from_min_max(search.left_bottom(), rect.max);
        /* The list first: it takes the arrow keys the search box would swallow. */
        self.draw_list(ui, list, c, icons, takes_keys);
        self.draw_search(ui, search, c);
        self.engine.search(self.request.clone());
        std::mem::take(&mut self.wishes)
    }

    fn take_results(&mut self) {
        let new = self.engine.results();
        if Arc::ptr_eq(&new, &self.results) {
            return;
        }
        let keep = |row: usize| moved_row(&self.results, &new, row);
        /* What is being looked at stays where it is, whatever came or went above it. */
        if self.list.top >= 1.0
            && let Some(row) = keep(self.list.top as usize)
        {
            self.list.top = row as f64 + self.list.top.fract();
        }
        self.list.cursor = self.list.cursor.and_then(keep);
        self.list.anchor = keep(self.list.anchor).or(self.list.cursor).unwrap_or(0);
        if !Arc::ptr_eq(&new.index, &self.results.index) {
            let moved = moved_selection(&self.list.selected, &self.results, &new);
            self.list.selected = still_listed(&moved, &new.ids);
            if let Ok(mut fresh) = self.fresh.lock() {
                fresh.clear();
            }
        } else if !self.list.selected.is_empty() {
            self.list.selected = still_listed(&self.list.selected, &new.ids);
        }
        self.results = new;
    }

    /* After the user changed what is looked for: the list starts over. */
    fn search_again(&mut self) {
        self.list.top = 0.0;
        self.list.selected.clear();
        self.list.cursor = None;
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        let Ok(index) = self.results.index.read() else {
            return Vec::new();
        };
        /* In the order of the list. */
        self.results
            .ids
            .iter()
            .filter(|id| self.list.selected.contains(id))
            .map(|id| index.path(*id))
            .collect()
    }

    fn run_command(&mut self, command: Command) {
        let paths = self.selected_paths();
        let Some(first) = paths.first() else { return };
        let joined = |part: &dyn Fn(&Path) -> String| {
            paths.iter().map(|p| part(p)).collect::<Vec<_>>().join("\n")
        };
        match command {
            Command::Open | Command::OpenPath if paths.len() > 30 => dialogs::tell(
                "Everything",
                format!("{} items are too many to open at once.", paths.len()),
            ),
            Command::Open => {
                for path in &paths {
                    if path.is_dir() {
                        self.wishes.push(Wish::OpenFolder(path.clone()));
                    } else {
                        crate::gui::windows::native_ops::open_file(path);
                    }
                }
            }
            Command::OpenPath => self.wishes.push(Wish::Show(first.clone())),
            Command::Copy | Command::Cut => {
                clipboard::set_clipboard_files(self.hwnd, &paths, command == Command::Cut);
            }
            Command::CopyPath => {
                let text = joined(&|path| path.to_string_lossy().into_owned());
                clipboard::copy_text_to_clipboard(self.hwnd, &text);
            }
            Command::CopyName => {
                let text = joined(&|path| {
                    path.file_name()
                        .unwrap_or(path.as_os_str())
                        .to_string_lossy()
                        .into_owned()
                });
                clipboard::copy_text_to_clipboard(self.hwnd, &text);
            }
            Command::Properties => crate::gui::windows::properties::open(&paths),
            Command::Delete { for_good } => {
                let (sender, receiver) = crossbeam_channel::unbounded();
                let engine = Arc::clone(&self.engine);
                file_op_async(
                    FileOpKind::Delete {
                        allow_undo: !for_good,
                    },
                    paths,
                    0,
                    sender,
                    Arc::default(),
                    Arc::new(move || engine.repaint()),
                );
                self.operations.push(receiver);
            }
        }
    }

    /* A finished deletion has changed folders that may not be watched. */
    fn follow_operations(&mut self) {
        let before = self.operations.len();
        self.operations.retain(|operation| {
            !operation
                .try_iter()
                .any(|step| matches!(step, FileOpProgress::Finished { .. }))
        });
        if self.operations.len() != before {
            self.fresh_for = None;
            self.engine.request_recheck_now();
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context, rows_in_sight: usize) {
        let elsewhere = ctx
            .memory(|m| m.focused())
            .is_some_and(|focused| Some(focused) != self.search_id);
        if elsewhere || dialogs::current().is_some() || egui::Popup::is_any_open(ctx) {
            return;
        }
        let count = self.results.ids.len();
        let mut commands = Vec::new();
        let active = self.list.active;
        let mut to_row = None;
        let mut extend = false;
        ctx.input_mut(|i| {
            let row = self.list.cursor;
            let page = rows_in_sight.saturating_sub(1).max(1);
            for shift in [Modifiers::NONE, Modifiers::SHIFT] {
                let mut step = |key: Key, target: usize| {
                    if i.consume_key(shift, key) {
                        to_row = Some(target);
                        extend = shift.shift;
                    }
                };
                step(Key::ArrowDown, row.map_or(0, |row| row + 1));
                step(Key::ArrowUp, row.unwrap_or(0).saturating_sub(1));
                step(Key::PageDown, row.unwrap_or(0) + page);
                step(Key::PageUp, row.unwrap_or(0).saturating_sub(page));
                if active {
                    step(Key::Home, 0);
                    step(Key::End, count.saturating_sub(1));
                }
            }
            if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::C) {
                commands.push(Command::CopyPath);
            }
            if i.consume_key(Modifiers::COMMAND, Key::Enter) {
                commands.push(Command::OpenPath);
            }
            if i.consume_key(Modifiers::ALT, Key::Enter) {
                commands.push(Command::Properties);
            }
            if i.consume_key(Modifiers::NONE, Key::Enter) {
                commands.push(Command::Open);
            }
            if i.consume_key(Modifiers::NONE, Key::F5) {
                self.engine.request_rebuild();
            }
            if i.consume_key(Modifiers::COMMAND, Key::F) || i.consume_key(Modifiers::NONE, Key::F3)
            {
                self.focus_search = true;
            }
            if !active {
                return;
            }
            if i.consume_key(Modifiers::SHIFT, Key::Delete) {
                commands.push(Command::Delete { for_good: true });
            }
            if i.consume_key(Modifiers::NONE, Key::Delete) {
                commands.push(Command::Delete { for_good: false });
            }
            if i.consume_key(Modifiers::COMMAND, Key::A) {
                self.list.selected = self.results.ids.iter().copied().collect();
            }
            let mut typed = String::new();
            i.events.retain(|event| match event {
                /* With Shift it arrives as a copy as well. */
                egui::Event::Copy => {
                    commands.push(if i.modifiers.shift {
                        Command::CopyPath
                    } else {
                        Command::Copy
                    });
                    false
                }
                egui::Event::Cut => {
                    commands.push(Command::Cut);
                    false
                }
                egui::Event::Text(text) => {
                    typed.push_str(text);
                    false
                }
                _ => true,
            });
            /* Typing goes on searching, wherever the keyboard was. */
            if !typed.is_empty() {
                self.request.text.push_str(&typed);
                self.focus_search = true;
            }
        });
        if let Some(row) = to_row
            && count > 0
        {
            self.list.active = true;
            self.select(row.min(count - 1), extend, false);
            self.show_row(row.min(count - 1), rows_in_sight);
        }
        /* Enter from the search box opens the first find when nothing is selected. */
        if self.list.selected.is_empty()
            && matches!(commands.first(), Some(Command::Open | Command::OpenPath))
            && count > 0
            && !self.request.text.is_empty()
        {
            self.select(0, false, false);
        }
        for command in commands {
            self.run_command(command);
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.request.text.is_empty() {
                self.wishes.push(Wish::Close);
            } else {
                self.request.text.clear();
                self.search_again();
                self.focus_search = true;
            }
        }
    }

    fn select(&mut self, row: usize, extend: bool, toggle: bool) {
        let ids = &self.results.ids;
        let Some(id) = ids.get(row).copied() else {
            return;
        };
        let list = &mut self.list;
        if toggle {
            if !list.selected.remove(&id) {
                list.selected.insert(id);
            }
            list.anchor = row;
        } else if extend {
            let (from, to) = (list.anchor.min(row), list.anchor.max(row));
            list.selected = ids[from.min(ids.len() - 1)..=to.min(ids.len() - 1)]
                .iter()
                .copied()
                .collect();
        } else {
            list.selected = HashSet::from([id]);
            list.anchor = row;
        }
        list.cursor = Some(row);
    }

    fn show_row(&mut self, row: usize, rows_in_sight: usize) {
        let row = row as f64;
        let last = self.list.top + rows_in_sight as f64 - 1.0;
        if row < self.list.top {
            self.list.top = row;
        } else if row > last {
            self.list.top = row - rows_in_sight as f64 + 1.0;
        }
    }

    /* Sizes and dates on record can be older than the files; those in sight are looked up. */
    fn look_up_visible(&mut self, first: usize, last: usize) {
        let seen = (first, last, Arc::as_ptr(&self.results));
        if self.fresh_for == Some(seen) || self.reading_fresh.swap(true, Ordering::AcqRel) {
            return;
        }
        self.fresh_for = Some(seen);
        let shared = Arc::clone(&self.results.index);
        let ids: Vec<u32> = self.results.ids[first..last].to_vec();
        let (engine, fresh) = (Arc::clone(&self.engine), Arc::clone(&self.fresh));
        let reading = Arc::clone(&self.reading_fresh);
        std::thread::spawn(move || {
            let paths: Vec<(u32, PathBuf)> = shared.read().map_or(Vec::new(), |index| {
                ids.iter().map(|id| (*id, index.path(*id))).collect()
            });
            let now: Fresh = paths
                .into_iter()
                .map(|(id, path)| {
                    let meta = std::fs::symlink_metadata(&path).ok();
                    (id, meta.map(|meta| (meta.len(), meta.mtime())))
                })
                .collect();
            if let Ok(mut fresh) = fresh.lock() {
                *fresh = now;
            }
            reading.store(false, Ordering::Release);
            engine.repaint();
        });
    }

    fn draw_search(&mut self, ui: &mut egui::Ui, rect: Rect, c: &ExplorerColors) {
        ui.painter().rect_filled(rect, 0.0, c.nav_row);
        let before = self.request.clone();
        let toggles: [(&str, &str); 4] = [
            ("Aa", "Match case"),
            ("ab|", "Match whole word"),
            ("/", "Match path"),
            (".*", "Use regular expressions"),
        ];
        const TOGGLE: f32 = 34.0;
        const FILTER: f32 = 128.0;
        let mut right = rect.right() - 12.0;
        for at in (0..toggles.len()).rev() {
            let (label, hint) = toggles[at];
            let spot = Rect::from_min_max(
                pos2(right - TOGGLE + 4.0, rect.top() + 9.0),
                pos2(right, rect.bottom() - 9.0),
            );
            right -= TOGGLE;
            let resp = ui
                .interact(spot, ui.id().with(("option", at)), Sense::click())
                .on_hover_text(hint);
            let options = &mut self.request.options;
            let on = match at {
                0 => &mut options.match_case,
                1 => &mut options.whole_word,
                2 => &mut options.match_path,
                _ => &mut options.regex,
            };
            if resp.clicked() {
                *on = !*on;
            }
            if *on {
                ui.painter().rect_filled(spot, 4.0, c.row_selected);
                ui.painter().rect_stroke(
                    spot,
                    4.0,
                    Stroke::new(1.0, c.accent),
                    egui::StrokeKind::Inside,
                );
            } else if resp.hovered() {
                ui.painter().rect_filled(spot, 4.0, c.hover_on(c.nav_row));
            }
            chrome::paint_text(
                ui.painter(),
                spot.center(),
                Align2::CENTER_CENTER,
                label,
                c.text,
            );
        }
        let filter = Rect::from_min_max(
            pos2(right - FILTER, rect.top() + 8.0),
            pos2(right - 6.0, rect.bottom() - 8.0),
        );
        self.draw_filter(ui, filter, c);
        let field = Rect::from_min_max(
            pos2(rect.left() + 12.0, rect.top() + 8.0),
            pos2(filter.left() - 8.0, rect.bottom() - 8.0),
        );
        let id = ui.id().with("everything_search");
        self.search_id = Some(id);
        let focused = ui.memory(|m| m.has_focus(id));
        chrome::input_fill(
            ui.painter(),
            field,
            c,
            ui.rect_contains_pointer(field),
            focused,
        );
        let magnifier = Rect::from_center_size(
            pos2(field.left() + 18.0, field.center().y),
            vec2(16.0, 16.0),
        );
        paint_glyph(ui.painter(), magnifier, glyph::SEARCH, 14.0, c.icon);
        let clear = Rect::from_min_max(pos2(field.right() - 32.0, field.top()), field.max);
        let edit = Rect::from_min_max(
            pos2(field.left() + 34.0, field.top()),
            pos2(clear.left(), field.bottom()),
        );
        let resp = ui.put(
            edit,
            egui::TextEdit::singleline(&mut self.request.text)
                .id(id)
                .frame(egui::Frame::NONE)
                .font(xs::address_font())
                .vertical_align(egui::Align::Center)
                .text_color(c.text)
                .hint_text(
                    egui::RichText::new("Search every file on this computer")
                        .color(c.text_secondary),
                ),
        );
        if std::mem::take(&mut self.focus_search) {
            resp.request_focus();
            self.list.active = false;
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
                let end = egui::text::CCursor::new(self.request.text.chars().count());
                state
                    .cursor
                    .set_char_range(Some(egui::text::CCursorRange::one(end)));
                state.store(ui.ctx(), id);
            }
        }
        if resp.gained_focus() || resp.clicked() {
            self.list.active = false;
        }
        if !self.request.text.is_empty() {
            let resp = ui.interact(clear, ui.id().with("clear"), Sense::click());
            let color = if resp.hovered() {
                c.text
            } else {
                c.text_secondary
            };
            paint_glyph(ui.painter(), clear, glyph::CLOSE, 9.0, color);
            if resp.clicked() {
                self.request.text.clear();
                self.focus_search = true;
            }
        }
        if self.request != before {
            self.search_again();
        }
    }

    fn draw_filter(&mut self, ui: &mut egui::Ui, rect: Rect, c: &ExplorerColors) {
        let resp = ui.interact(rect, ui.id().with("filter"), Sense::click());
        chrome::input_fill(ui.painter(), rect, c, resp.hovered(), false);
        chrome::paint_text(
            ui.painter(),
            pos2(rect.left() + 12.0, rect.center().y),
            Align2::LEFT_CENTER,
            self.request.filter.label(),
            c.text,
        );
        let arrow =
            Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(12.0, 12.0));
        paint_glyph(ui.painter(), arrow, glyph::CHEVRON_DOWN, 9.0, c.icon);
        egui::Popup::menu(&resp)
            .frame(chrome::menu_frame(c))
            .show(|ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                for filter in Filter::ALL {
                    let on = self.request.filter == filter;
                    if chrome::menu_item(ui, c, None, filter.label(), on, true) {
                        self.request.filter = filter;
                        ui.close();
                    }
                }
            });
    }

    fn column_widths(&mut self, width: f32) -> [f32; 4] {
        let set = &mut self.list.widths;
        if set[0] == 0.0 {
            let rest = (width - 100.0 - 150.0).max(300.0);
            *set = [rest * 0.42, rest * 0.58, 100.0, 150.0];
        }
        fitted_columns(*set, width)
    }

    fn draw_header(&mut self, ui: &mut egui::Ui, rect: Rect, widths: [f32; 4], c: &ExplorerColors) {
        const COLUMNS: [(&str, SortBy); 4] = [
            ("Name", SortBy::Name),
            ("Path", SortBy::Path),
            ("Size", SortBy::Size),
            ("Date modified", SortBy::Modified),
        ];
        ui.painter().rect_filled(rect, 0.0, c.content);
        let mut left = rect.left();
        for (at, (label, sort)) in COLUMNS.into_iter().enumerate() {
            let cell = Rect::from_min_size(pos2(left, rect.top()), vec2(widths[at], rect.height()));
            left += widths[at];
            let resp = ui.interact(cell, ui.id().with(("header", at)), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(cell, 0.0, c.hover_on(c.content));
            }
            let right_aligned = sort == SortBy::Size;
            let (x, align) = if right_aligned {
                (cell.right() - 12.0, Align2::RIGHT_CENTER)
            } else {
                (cell.left() + 12.0, Align2::LEFT_CENTER)
            };
            ui.painter_at(cell).text(
                pos2(x, cell.center().y),
                align,
                label,
                xs::text_font(),
                c.text_detail,
            );
            if self.request.sort == sort {
                let arrow =
                    Rect::from_center_size(pos2(cell.center().x, cell.top() + 5.0), vec2(8.0, 8.0));
                let g = if self.request.ascending {
                    glyph::SORT_UP
                } else {
                    glyph::SORT_DOWN
                };
                paint_glyph(ui.painter(), arrow, g, 7.0, c.text_secondary);
            }
            if resp.clicked() {
                if self.request.sort == sort {
                    self.request.ascending = !self.request.ascending;
                } else {
                    self.request.sort = sort;
                    /* The largest and the latest are what one looks for. */
                    self.request.ascending = matches!(sort, SortBy::Name | SortBy::Path);
                }
                self.list.top = 0.0;
                self.list.cursor = None;
            }
            ui.painter().vline(
                cell.right() - 0.5,
                rect.top() + 4.0..=rect.bottom() - 4.0,
                Stroke::new(1.0, c.header_divider),
            );
            let edge = Rect::from_center_size(
                pos2(cell.right(), cell.center().y),
                vec2(8.0, cell.height()),
            );
            if at < 3 {
                let resp = ui
                    .interact(edge, ui.id().with(("edge", at)), Sense::drag())
                    .on_hover_and_drag_cursor(CursorIcon::ResizeHorizontal);
                let moved = resp.drag_delta().x;
                if moved != 0.0 {
                    /* The path column gives way, so an edge right of it moves the other way. */
                    let (column, moved) = if at == 0 {
                        (0, moved)
                    } else {
                        (at + 1, -moved)
                    };
                    let most = (rect.width() * 0.8).max(SMALLEST_COLUMN);
                    let width = &mut self.list.widths[column];
                    *width = (*width + moved).clamp(SMALLEST_COLUMN, most);
                }
            }
        }
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - 0.5,
            Stroke::new(1.0, c.divider),
        );
    }

    fn draw_scrollbar(&mut self, ui: &mut egui::Ui, rect: Rect, rows: f64, c: &ExplorerColors) {
        let count = self.results.ids.len() as f64;
        if count <= rows {
            return;
        }
        let most = count - rows;
        let length = scroll_handle_length(rows, count, rect.height());
        let room = rect.height() - length;
        let resp = ui.interact(rect, ui.id().with("scrollbar"), Sense::click_and_drag());
        if let Some(at) = resp.interact_pointer_pos() {
            let part = ((at.y - rect.top() - length / 2.0) / room.max(1.0)).clamp(0.0, 1.0);
            self.list.top = f64::from(part) * most;
        }
        let top = rect.top() + (self.list.top / most) as f32 * room;
        let wide = resp.hovered() || resp.dragged();
        let width = if wide { 6.0 } else { 3.0 };
        let handle = Rect::from_min_size(
            pos2(rect.center().x - width / 2.0, top),
            vec2(width, length),
        );
        ui.painter().rect_filled(handle, 3.0, c.text_disabled);
    }

    fn draw_list(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        c: &ExplorerColors,
        icons: &IconCache,
        takes_keys: bool,
    ) {
        ui.painter().rect_filled(rect, 0.0, c.content);
        let header = Rect::from_min_size(rect.min, vec2(rect.width(), HEADER_HEIGHT));
        let widths = self.column_widths(rect.width() - SCROLLBAR_WIDTH);
        let body = Rect::from_min_max(
            pos2(rect.left(), header.bottom()),
            pos2(rect.right() - SCROLLBAR_WIDTH, rect.bottom()),
        );
        let row_height = xs::density().details_row;
        let rows = f64::from(body.height() / row_height);
        /* The first look through the drives finds names in no order, so a list of all of them
        would never hold still. A search is short enough to show as it grows. */
        let waits = self.engine.progress.first_scan.load(Ordering::Relaxed)
            && self.request.text.trim().is_empty();
        let count = if waits { 0 } else { self.results.ids.len() };
        if takes_keys {
            self.handle_keys(ui.ctx(), rows.floor() as usize);
        }
        if ui.rect_contains_pointer(rect) && !egui::Popup::is_any_open(ui.ctx()) {
            let turned = ui.input(|i| i.smooth_scroll_delta.y);
            let step = ui
                .ctx()
                .options(|o| o.input_options.line_scroll_speed)
                .max(1.0);
            self.list.top -= f64::from(turned / step * xs::wheel_scroll_lines());
        }
        self.list.top = self.list.top.clamp(0.0, (count as f64 - rows).max(0.0));

        let whole = ui.interact(body, ui.id().with("rows"), Sense::click_and_drag());
        let first = self.list.top as usize;
        let last = (first + rows.ceil() as usize + 1).min(count);
        let shift = (self.list.top.fract() as f32) * row_height;
        let row_at = |at: egui::Pos2| {
            let row = first + ((at.y - body.top() + shift) / row_height).max(0.0) as usize;
            (row < count).then_some(row)
        };
        self.handle_pointer(ui, &whole, row_at);
        if first < last {
            self.look_up_visible(first, last);
        }
        self.draw_rows(ui, body, widths, (first, last, shift), &whole, (c, icons));
        if count == 0 {
            let text = match &self.results.error {
                Some(error) => error.as_str(),
                None if waits => {
                    "Looking through your drives for the first time. You can already search."
                }
                None if self.engine.progress.scanning.load(Ordering::Relaxed) => {
                    "Looking through your drives..."
                }
                /* The names saved the last time are still being read. */
                None if self
                    .results
                    .index
                    .read()
                    .is_ok_and(|index| index.len() == 0) =>
                {
                    ""
                }
                None => "No items match your search.",
            };
            chrome::paint_text(
                ui.painter(),
                pos2(body.center().x, body.top() + 40.0),
                Align2::CENTER_CENTER,
                text,
                c.text_secondary,
            );
        }
        self.draw_header(ui, header, widths, c);
        let bar = Rect::from_min_max(pos2(body.right(), body.top()), rect.max);
        if count > 0 {
            self.draw_scrollbar(ui, bar, rows, c);
        }
        egui::Popup::context_menu(&whole)
            .frame(chrome::menu_frame(c))
            .show(|ui| self.draw_menu(ui, c));
    }

    fn handle_pointer(
        &mut self,
        ui: &egui::Ui,
        whole: &egui::Response,
        row_at: impl Fn(egui::Pos2) -> Option<usize>,
    ) {
        let (pressed, secondary, at, modifiers) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.secondary_pressed(),
                i.pointer.interact_pos(),
                i.modifiers,
            )
        });
        let row = at.filter(|_| whole.contains_pointer()).and_then(row_at);
        if (pressed || secondary) && whole.contains_pointer() {
            self.list.active = true;
            ui.memory_mut(|m| {
                if let Some(focused) = m.focused() {
                    m.surrender_focus(focused);
                }
            });
            let chosen = row
                .and_then(|row| self.results.ids.get(row))
                .is_some_and(|id| self.list.selected.contains(id));
            match row {
                None => self.list.selected.clear(),
                /* A press on one of several selected files may begin a drag of them all. */
                Some(_) if chosen && !modifiers.command && !modifiers.shift => {}
                Some(row) => self.select(row, modifiers.shift, modifiers.command && !secondary),
            }
            self.pressed_row = row.filter(|_| pressed);
        }
        if whole.clicked()
            && let Some(row) = row
            && !modifiers.command
            && !modifiers.shift
        {
            self.select(row, false, false);
        }
        if crate::gui::explorer_style::double_clicked(whole) && row.is_some() {
            self.run_command(if modifiers.command {
                Command::OpenPath
            } else {
                Command::Open
            });
        }
        if whole.drag_started_by(egui::PointerButton::Primary) && self.pressed_row.take().is_some()
        {
            self.wishes.push(Wish::Drag(self.selected_paths()));
        }
    }

    fn draw_rows(
        &self,
        ui: &egui::Ui,
        body: Rect,
        widths: [f32; 4],
        (first, last, shift): (usize, usize, f32),
        whole: &egui::Response,
        (c, icons): (&ExplorerColors, &IconCache),
    ) {
        let Ok(index) = self.results.index.read() else {
            return;
        };
        let fresh = self.fresh.lock().map(|f| f.clone()).unwrap_or_default();
        let painter = ui.painter_at(body);
        let row_height = xs::density().details_row;
        let hover = whole.hover_pos();
        for row in first..last {
            let id = self.results.ids[row];
            let entry = index.entry(id);
            let top = body.top() - shift + (row - first) as f32 * row_height;
            let rect = Rect::from_min_size(pos2(body.left(), top), vec2(body.width(), row_height));
            let selected = self.list.selected.contains(&id);
            let hovered = hover.is_some_and(|at| rect.contains(at));
            let fill = match (selected, hovered) {
                (true, true) => Some(c.row_selected_hover),
                (true, false) => Some(c.row_selected),
                (false, true) => Some(c.hover_on(c.content)),
                _ => None,
            };
            if let Some(fill) = fill {
                painter.rect_filled(rect.shrink2(vec2(4.0, 0.5)), 4.0, fill);
            }
            if self.list.active && self.list.cursor == Some(row) {
                painter.rect_stroke(
                    rect.shrink2(vec2(4.0, 0.5)),
                    4.0,
                    Stroke::new(1.0, c.accent),
                    egui::StrokeKind::Inside,
                );
            }
            let now = fresh.get(&id);
            let gone = entry.is_gone() || now.is_some_and(Option::is_none);
            let color = if gone { c.text_disabled } else { c.text };
            let detail = if gone { c.text_disabled } else { c.text_detail };
            let path = index.path(id);
            let icon =
                Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(16.0, 16.0));
            if let Some(texture) = icons.get_small(&path, entry.is_folder()) {
                chrome::paint_texture(&painter, &texture, icon);
            }
            let name = String::from_utf8_lossy(entry.name());
            let folder = path
                .parent()
                .map(|dir| dir.to_string_lossy())
                .unwrap_or_default();
            let (size, time) = match now {
                Some(Some((size, time))) if !entry.is_folder() => (Some(*size), Some(*time)),
                Some(Some((_, time))) => (None, Some(*time)),
                _ => (entry.size(), entry.modified()),
            };
            let date = time
                .and_then(|seconds| filetime_from_unix(seconds, 0))
                .and_then(|raw| filetime_to_string(raw, self.date_style, self.clock_24h))
                .unwrap_or_default();
            let mut left = rect.left();
            for (at, text) in [
                name.as_ref(),
                folder.as_ref(),
                &size.map(format_size).unwrap_or_default(),
                &date,
            ]
            .into_iter()
            .enumerate()
            {
                let cell = Rect::from_min_size(pos2(left, top), vec2(widths[at], row_height));
                left += widths[at];
                let indent = if at == 0 { 38.0 } else { 12.0 };
                let text = chrome::elide(ui, text, cell.width() - indent - 8.0);
                let (x, align) = if at == 2 {
                    (cell.right() - 12.0, Align2::RIGHT_CENTER)
                } else {
                    (cell.left() + indent, Align2::LEFT_CENTER)
                };
                painter.text(
                    pos2(x, cell.center().y),
                    align,
                    text,
                    xs::text_font(),
                    if at == 0 { color } else { detail },
                );
            }
        }
    }

    fn draw_menu(&mut self, ui: &mut egui::Ui, c: &ExplorerColors) {
        ui.set_max_width(200.0);
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        let any = !self.list.selected.is_empty();
        let rows: [Option<(char, &str, Command)>; 11] = [
            Some((glyph::OPEN, "Open", Command::Open)),
            Some((glyph::FOLDER_OPEN, "Open path", Command::OpenPath)),
            None,
            Some((glyph::CUT, "Cut", Command::Cut)),
            Some((glyph::COPY, "Copy", Command::Copy)),
            Some((glyph::COPY_PATH, "Copy full path", Command::CopyPath)),
            Some((glyph::RENAME, "Copy name", Command::CopyName)),
            None,
            Some((glyph::DELETE, "Delete", Command::Delete { for_good: false })),
            None,
            Some((glyph::PROPERTIES, "Properties", Command::Properties)),
        ];
        let mut chosen = None;
        for row in rows {
            let Some((g, label, command)) = row else {
                chrome::menu_separator(ui, c);
                continue;
            };
            if chrome::menu_item(ui, c, Some(g), label, false, any) {
                chosen = Some(command);
                ui.close();
            }
        }
        if let Some(command) = chosen {
            self.run_command(command);
        }
    }

    pub fn draw_status(&self, ui: &egui::Ui, rect: Rect, c: &ExplorerColors) {
        ui.painter().rect_filled(rect, 0.0, c.status_bar);
        let count = self.results.ids.len();
        let mut text = format!(
            "{} object{}",
            grouped(count),
            if count == 1 { "" } else { "s" }
        );
        let selected = &self.list.selected;
        if !selected.is_empty()
            && let Ok(index) = self.results.index.read()
        {
            text += &format!("    {} selected", grouped(selected.len()));
            let size: u64 = selected
                .iter()
                .filter_map(|id| index.entry(*id).size())
                .sum();
            if size > 0 {
                text += &format!("  {}", format_size(size));
            }
        } else if self.results.total_size > 0 {
            text += &format!("    {}", format_size(self.results.total_size));
        }
        chrome::paint_text(
            ui.painter(),
            pos2(rect.left() + 12.0, rect.center().y),
            Align2::LEFT_CENTER,
            &text,
            c.text_detail,
        );
        let progress = &self.engine.progress;
        let right = if progress.scanning.load(Ordering::Acquire) {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(250));
            match progress.found.load(Ordering::Relaxed) {
                0 => "Checking for changes...".to_string(),
                found => format!("Indexing: {} found", grouped(found)),
            }
        } else {
            let living = self.results.index.read().map_or(0, |index| index.living());
            format!("{} indexed", grouped(living))
        };
        chrome::paint_text(
            ui.painter(),
            pos2(rect.right() - 12.0, rect.center().y),
            Align2::RIGHT_CENTER,
            &right,
            c.text_secondary,
        );
    }
}

impl EverythingWindow {
    fn new(ctx: &egui::Context, text: String) -> Self {
        let asked = Arc::new(Mutex::new(None));
        let ask = Arc::clone(&asked);
        let waker = ctx.clone();
        everything::listen(move |text| {
            if let Ok(mut asked) = ask.lock() {
                *asked = Some(text);
            }
            waker.request_repaint();
        });
        let settings = crate::core::indexer::load_app_settings();
        let mut page = EverythingPage::new(ctx, text);
        page.set_dates(settings.16, settings.12);
        Self {
            page,
            asked,
            icons: None,
            hwnd: None,
            drag: None,
            theme: None,
            shown: false,
        }
    }

    fn grant(&self, ctx: &egui::Context, wish: Wish) {
        match wish {
            Wish::OpenFolder(path) => window_family::open_window(vec![path]),
            Wish::Show(path) => window_family::open_window_at(&path),
            Wish::Drag(paths) => {
                if let Some(drag) = &self.drag {
                    native::set_moving_only_tab(false);
                    drag.begin_file_drag(&paths);
                }
            }
            Wish::Close => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
        }
    }

    fn draw_title(&mut self, ui: &mut egui::Ui, rect: Rect, c: &ExplorerColors) {
        ui.painter().rect_filled(rect, 0.0, c.tab_strip);
        let buttons = Rect::from_min_max(
            pos2(rect.right() - native::CAPTION_CONTROLS_WIDTH, rect.top()),
            rect.max,
        );
        let grip = Rect::from_min_max(rect.min, pos2(buttons.left(), rect.bottom()));
        let grip = ui.interact(grip, ui.id().with("title"), Sense::click_and_drag());
        if crate::gui::explorer_style::double_clicked(&grip)
            && let Some(hwnd) = self.hwnd
        {
            native::toggle_window_fullscreen(hwnd);
        } else if grip.drag_started_by(egui::PointerButton::Primary) {
            native::set_moving_only_tab(false);
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        let icon =
            Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(18.0, 18.0));
        if let Some(art) = self
            .icons
            .as_ref()
            .and_then(|icons| icons.art(crate::core::icon_art::Art::Everything, 18.0))
        {
            chrome::paint_texture(ui.painter(), &art, icon);
        }
        let title = if self.page.request.text.is_empty() {
            "Everything".to_string()
        } else {
            format!("{} - Everything", self.page.request.text)
        };
        let title = chrome::elide(ui, &title, buttons.left() - icon.right() - 24.0);
        chrome::paint_text(
            ui.painter(),
            pos2(icon.right() + 10.0, rect.center().y),
            Align2::LEFT_CENTER,
            &title,
            c.text,
        );
        chrome::draw_caption_buttons(ui, buttons, c, self.hwnd);
    }

    fn follow_theme(&mut self, ctx: &egui::Context) {
        let changed = native::consume_system_theme_changed();
        if self.theme.is_some() && !changed {
            return;
        }
        let theme = crate::gui::windows::mainwindow::system_theme_mode();
        if self.theme != Some(theme) {
            apply_theme(ctx, theme);
            if self.theme.is_none() {
                apply_font_to_context(ctx, &get_palette(theme));
            }
            self.theme = Some(theme);
        }
    }
}

fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

impl eframe::App for EverythingWindow {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        native::filter_input(ctx, input);
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        Color32::from_gray(if self.theme == Some(ThemeMode::Light) {
            243
        } else {
            32
        })
        .to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.follow_theme(&ctx);
        if self.hwnd.is_none()
            && let Some(hwnd) = native::get_hwnd_from_frame(frame)
        {
            self.hwnd = Some(hwnd);
            native::attach_alone(hwnd);
            self.drag = Some(NativeDragDropBackend::new(Some(hwnd)));
        }
        let icons = self
            .icons
            .take()
            .unwrap_or_else(|| IconCache::new(ctx.clone()));
        if !std::mem::replace(&mut self.shown, true) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        let asked = self.asked.lock().ok().and_then(|mut asked| asked.take());
        if let Some(text) = asked {
            if !text.is_empty() {
                self.page.request.text = text;
                self.page.search_again();
            }
            self.page.focus_search();
            if let Some(hwnd) = self.hwnd {
                native::activate(hwnd);
            }
        }

        let c = colors(&ctx);
        let all = ctx.content_rect();
        let title = Rect::from_min_size(all.min, vec2(all.width(), TITLE_HEIGHT));
        let status = Rect::from_min_max(pos2(all.left(), all.bottom() - STATUS_HEIGHT), all.max);
        let page = Rect::from_min_max(title.left_bottom(), status.right_top());
        let wishes = self.page.draw(ui, page, &c, &icons, self.hwnd, true);
        self.page.draw_status(ui, status, &c);
        self.icons = Some(icons);
        self.draw_title(ui, title, &c);
        for wish in wishes {
            self.grant(&ctx, wish);
        }

        file_dialogs::draw(&ctx);
        crate::gui::windows::properties::draw(&ctx, self.icons.as_ref());
        native::show_resize_cursor(&ctx);
    }

    fn on_exit(&mut self) {
        everything::stop_listening();
        dialogs::set_has_window(false);
        clipboard::hand_over_clipboard();
        self.page.finish();
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/linux_everything_page.rs"]
mod tests;
