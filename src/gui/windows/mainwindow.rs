use crate::core::i18n::I18n;
use crate::core::icons::IconCache;
use crate::core::indexer::SidePane;
use crate::core::indexer::{
    load_app_settings, load_favorites, load_tags, load_theme_settings,
    load_window_position_on_start, load_window_was_maximized_on_start,
};
use crate::core::utils::tabs::update_tab_infos_cache;
use crate::core::utils::thumbnails::ThumbnailService;
use crate::core::window_family::{Request, take_requests};
use crate::core::window_handle::HWND;
use crate::gui::dragdrop::{DragDropBackend, DropTargets};
use crate::gui::explorer_style as xs;
use crate::gui::theme::{
    ThemeMode, apply_font_to_context, apply_theme, get_default_palette, get_palette, set_palette,
};
use crate::gui::utils::{SortColumn, sort_files_by_keys};
use crate::gui::windows::containers::enums::ItemViewerAction;
use crate::gui::windows::containers::enums::ItemViewerContextAction;
use crate::gui::windows::containers::enums::ItemViewerNavAction;
use crate::gui::windows::containers::explorer::draw_tab_content;
use crate::gui::windows::containers::explorer_chrome::{
    CommandBarOut, NavPaneDrag, NavPaneState, NavRowState, draw_command_bar, draw_nav_pane,
    draw_nav_row, draw_status_bar, draw_tab_strip,
};
use crate::gui::windows::containers::explorer_details::{self, PaneAction};
use crate::gui::windows::containers::explorer_preview;
use crate::gui::windows::containers::structs::{
    FavoriteItem, FileOpState, ItemViewerColumnState, ItemViewerFolderSizeState,
    ItemViewerNavBarAction, RenameState, SidebarAction, SplitSide, TabInfo, TabState, TabsAction,
    TagsState, UpdateWindow,
};
use crate::gui::windows::containers::tags::{
    draw_delete_confirmation_popup, draw_tag_picker_popup, draw_tags,
};
use crate::gui::windows::mainwindow_imp::{
    apply_directory_settings_to_view, font_needs_reload, handle_draw_customizetheme_window,
    handle_pending_actions, hold_back_keys,
};
use crate::gui::windows::structs::{
    AboutWindow, AppSettings, Navigation, SettingsWindow, SidebarState, ThemeCustomizer,
};
use crate::gui::windows::tab_moves::{FloatingTab, TabPull};
use crate::gui::windows::windowsoverrides as native;
use crate::gui::windows::windowsoverrides::{
    CAPTION_CONTROLS_WIDTH, TITLE_BAR_HEIGHT, apply_window_override, apply_window_theme,
    consume_clipboard_dirty, set_window_position,
};
use eframe::egui;
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reveal {
    Done,
    Draw { focus: bool },
    Drawn { focus: bool },
}

pub struct MainWindow {
    // MainWindow General Variables
    pub(crate) theme: ThemeMode,
    pub(crate) theme_dirty: bool,
    applied_font_name: Option<String>,
    theme_save_pending: bool,
    pub(crate) window_override_set: bool,
    /* Window hidden and state reset, waiting in memory for the next open. */
    pub(crate) parked: bool,
    /* Started with --background: cloaked on the first frame, hidden on the next. */
    background_start: Option<bool>,
    /* A window that waited hidden stays cloaked until its new content is drawn. */
    reveal: Reveal,
    pub(crate) tab_pull: Option<TabPull>,
    pub(crate) floating_tab: Option<FloatingTab>,
    pub(crate) theme_customizer: ThemeCustomizer,
    pub(crate) settings_window: SettingsWindow,
    pub(crate) about_window: AboutWindow,
    pub(crate) go_to: Option<crate::gui::windows::go_to::GoTo>,
    pub(crate) batch_rename: Option<crate::gui::windows::batch_rename::BatchRename>,
    pub(crate) update_window: UpdateWindow,
    pub(crate) dropped_files: Vec<PathBuf>,
    pub(crate) external_drag_to_internal_hover: bool,
    pub(crate) dropped_files_pending_ui_refresh: bool,
    pub(crate) shutdown: Arc<AtomicBool>,
    pub(crate) hwnd: Option<HWND>,
    pub(crate) display_file_explorer: bool,
    pub(crate) sidebar_collapsed: bool,

    // File Explorer Variables (per-tab/per-view state lives on TabState/TabView)
    pub(crate) tabs: Vec<TabState>,
    pub(crate) active_tab: usize,
    pub(crate) tab_infos_cache: Vec<TabInfo>,
    pub(crate) tab_infos_dirty: bool,
    pub(crate) tab_scroll_offset: f32,
    pub(crate) pending_tab_scroll_id: Option<u64>,
    pub(crate) focused_split: SplitSide,
    pub(crate) next_tab_id: u64,
    pub(crate) folder_sizes: HashMap<PathBuf, ItemViewerFolderSizeState>,
    pub(crate) rename_state: Option<RenameState>,
    pub(crate) dragdrop: Option<Box<dyn DragDropBackend>>,
    pub(crate) file_type_cache: HashMap<String, String>,
    pub(crate) pane_pictures: ThumbnailService,
    pub(crate) tags_state: TagsState,
    pub(crate) file_op: Option<FileOpState>,
    /* Those that were still running when `file_op` was started. */
    pub(crate) earlier_file_ops: Vec<FileOpState>,
    pub(crate) undo_history: crate::core::undo::UndoHistory,
    pub(crate) ole_drag_countdown: Option<u8>,
    pub(crate) clipboard_paths: Vec<PathBuf>,
    pub(crate) clipboard_set: HashSet<PathBuf>,
    pub(crate) clipboard_is_cut: bool,
    pub(crate) clipboard_has_files: bool,
    pub(crate) file_size_text_cache: HashMap<PathBuf, (u64, String)>,
    pub(crate) folder_size_text_cache: HashMap<PathBuf, (u64, bool, String)>,
    pub(crate) drive_size_text_cache: HashMap<PathBuf, (u64, u64, String)>,
    pub(crate) column_settings_save_due: Option<Instant>,
    /* The folder views as last read from or written to disk; what differs from
    this in memory is what this window changed. */
    pub(crate) saved_directory_settings: Vec<crate::core::indexer::DirectorySettingsSnapshot>,

    // Sidebar Variables
    pub(crate) sidebar_state: SidebarState,

    // Misc. Variables
    pub(crate) icon_cache: Option<IconCache>,
    pub(crate) icon_cache_needs_invalidation: bool,
    /* Newest last, each with its back and forward history. */
    pub(crate) closed_tabs: Vec<crate::core::window_family::TabHandoff>,
    /* Made when it is first opened: it holds the names of all files in memory. */
    #[cfg(not(windows))]
    pub(crate) everything: Option<crate::gui::windows::everything::EverythingPage>,

    // i18n
    pub(crate) i18n: I18n,
}

// Maps a system locale tag (e.g. `zh-HK`) to a bundled locale.
// Traditional-Chinese regions must be matched before the generic `zh` arm.
fn default_locale_for_system(system_locale: &str) -> &'static str {
    match system_locale {
        l if l.starts_with("ja") => "ja-JP",
        l if l.starts_with("id") => "id-ID",
        l if l.starts_with("zh-HK") => "zh-HK",
        l if l.starts_with("zh-TW") => "zh-TW",
        l if l.starts_with("zh") => "zh-CN",
        _ => "en-US",
    }
}

pub(crate) fn system_theme_mode() -> ThemeMode {
    if crate::core::shell_settings::windows_app_mode_is_light() {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    }
}

impl Default for MainWindow {
    fn default() -> Self {
        // Load saved settings
        let (
            folder_scanning_enabled,
            show_hidden_files_folders,
            show_item_viewer_icons,
            windows_context_menu_enabled,
            extra_actions_bar,
            window_size_mode,
            start_path,
            _saved_theme,
            pinned_tabs,
            remember_open_tabs,
            unremembered_tabs,
            remembered_active_tab,
            time_format_24h,
            sort_column,
            sort_ascending,
            language,
            date_style,
            item_viewer_file_column_order,
            item_viewer_drive_column_order,
            recycle_bin_column_order,
            item_viewer_file_column_sizes,
            item_viewer_drive_column_sizes,
            recycle_bin_column_sizes,
            directory_settings,
            hotkey_values,
        ) = load_app_settings();
        let loaded_settings = AppSettings {
            folder_scanning_enabled,
            show_hidden_files_folders,
            show_item_viewer_icons,
            windows_context_menu_enabled,
            extra_actions_bar,
            window_size_mode: window_size_mode.clone(),
            start_path: Some(start_path.clone()), // important
            pinned_tabs: pinned_tabs.clone(),
            remember_open_tabs,
            unremembered_tabs,
            remembered_active_tab,
            time_format_24h,
            date_style,
            sort_column,
            sort_ascending,
            language,
            item_viewer_file_column_order,
            item_viewer_drive_column_order,
            recycle_bin_column_order,
            item_viewer_file_column_sizes,
            item_viewer_drive_column_sizes,
            recycle_bin_column_sizes,
            directory_settings,
            hotkey_values: crate::gui::windows::settings::complete_hotkey_values(hotkey_values),
        };

        let system_locale = sys_locale::get_locale().unwrap_or_else(|| "en-US".to_string());

        let default_locale = default_locale_for_system(&system_locale);

        let pinned_tabs = pinned_tabs;
        let mut tabs = Vec::new();
        let mut next_tab_id = 1;

        if pinned_tabs.is_empty() {
            tabs.push(TabState::new(
                next_tab_id,
                Navigation::new(crate::core::shell_settings::resolve_start_path(&start_path)),
                loaded_settings.sort_column,
                loaded_settings.sort_ascending,
            ));
            tabs.last_mut().unwrap().primary_view.column_state = ItemViewerColumnState::from_orders(
                loaded_settings.item_viewer_file_column_order.clone(),
                loaded_settings.item_viewer_drive_column_order.clone(),
                loaded_settings.recycle_bin_column_order.clone(),
                loaded_settings.item_viewer_file_column_sizes.clone(),
                loaded_settings.item_viewer_drive_column_sizes.clone(),
                loaded_settings.recycle_bin_column_sizes.clone(),
            );
            next_tab_id += 1;
        } else {
            for path in &pinned_tabs {
                tabs.push(TabState::new(
                    next_tab_id,
                    Navigation::new(path.clone()),
                    loaded_settings.sort_column,
                    loaded_settings.sort_ascending,
                ));
                tabs.last_mut().unwrap().primary_view.column_state =
                    ItemViewerColumnState::from_orders(
                        loaded_settings.item_viewer_file_column_order.clone(),
                        loaded_settings.item_viewer_drive_column_order.clone(),
                        loaded_settings.recycle_bin_column_order.clone(),
                        loaded_settings.item_viewer_file_column_sizes.clone(),
                        loaded_settings.item_viewer_drive_column_sizes.clone(),
                        loaded_settings.recycle_bin_column_sizes.clone(),
                    );
                next_tab_id += 1;
            }
        }

        let active_tab = if loaded_settings.remember_open_tabs {
            loaded_settings
                .remembered_active_tab
                .as_ref()
                .and_then(|path| {
                    tabs.iter()
                        .position(|tab| tab.primary_view.nav.current == *path)
                })
                .unwrap_or(0)
        } else {
            0
        };

        let mut app = Self {
            tabs,
            active_tab,
            tab_infos_cache: Vec::new(),
            tab_infos_dirty: true,

            tab_scroll_offset: 0.0,
            pending_tab_scroll_id: None,
            focused_split: SplitSide::Primary,
            next_tab_id,
            folder_sizes: HashMap::new(),

            sidebar_state: SidebarState::default(),

            rename_state: None,
            theme: system_theme_mode(),
            display_file_explorer: true,
            sidebar_collapsed: false,
            theme_dirty: true,
            applied_font_name: None,
            parked: false,
            background_start: None,
            reveal: Reveal::Done,
            tab_pull: None,
            floating_tab: None,
            theme_save_pending: false,
            window_override_set: false,
            dragdrop: None,
            icon_cache: None,
            icon_cache_needs_invalidation: false,
            closed_tabs: Vec::new(),
            #[cfg(not(windows))]
            everything: None,

            file_type_cache: HashMap::new(),
            pane_pictures: ThumbnailService::for_pane(),
            tags_state: load_tags()
                .map(TagsState::from_snapshot)
                .unwrap_or_default(),
            file_op: None,
            earlier_file_ops: Vec::new(),
            undo_history: Default::default(),
            ole_drag_countdown: None,
            theme_customizer: Default::default(),
            settings_window: Default::default(),
            about_window: Default::default(),
            batch_rename: None,
            go_to: None,
            update_window: Default::default(),
            dropped_files: Vec::new(), // Files dropped from external drag and drop
            external_drag_to_internal_hover: false, // Whether external drag is hovering over the item viewer
            dropped_files_pending_ui_refresh: false,
            shutdown: Arc::new(AtomicBool::new(false)),

            hwnd: None,
            clipboard_paths: Vec::new(),
            clipboard_set: HashSet::new(),
            clipboard_is_cut: false,
            clipboard_has_files: false,
            file_size_text_cache: HashMap::new(),
            folder_size_text_cache: HashMap::new(),
            drive_size_text_cache: HashMap::new(),
            column_settings_save_due: None,
            saved_directory_settings: loaded_settings.directory_settings.clone(),

            i18n: I18n::new(default_locale),
        };

        let lang = if loaded_settings.language.is_empty() {
            default_locale
        } else {
            loaded_settings.language.as_str()
        };

        app.i18n.set_locale(lang);
        app.settings_window.current_settings = loaded_settings;

        let current_settings = app.settings_window.current_settings.clone();
        for tab in &mut app.tabs {
            apply_directory_settings_to_view(&mut tab.primary_view, &current_settings);
            if let Some(split) = tab.split_view.as_mut() {
                apply_directory_settings_to_view(split, &current_settings);
            }
        }

        match load_theme_settings() {
            Some((light, dark)) => {
                set_palette(ThemeMode::Light, light);
                set_palette(ThemeMode::Dark, dark);
            }
            None => {
                let light = get_default_palette(ThemeMode::Light);
                let dark = get_default_palette(ThemeMode::Dark);

                set_palette(ThemeMode::Light, light);
                set_palette(ThemeMode::Dark, dark);
            }
        }

        app.theme_customizer.light_palette = get_palette(ThemeMode::Light);
        app.theme_customizer.dark_palette = get_palette(ThemeMode::Dark);
        let stored = load_favorites('C');
        if stored.is_empty() {
            app.sidebar_state.favorites = app.default_favorites();
            app.persist_favorites();
        } else {
            app.sidebar_state.favorites = stored
                .into_iter()
                .map(|path| {
                    let path = PathBuf::from(path);
                    let label = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| path.display().to_string());
                    FavoriteItem { path, label }
                })
                .collect();
        }
        app.load_path();
        app
    }
}

impl MainWindow {
    pub fn new_with_paths(paths: Vec<PathBuf>) -> Self {
        let mut app = Self::default();
        app.parked = crate::gui::windows::windowsoverrides::starts_hidden();
        app.background_start = app.parked.then_some(false);
        if !paths.is_empty() {
            app.open_startup_paths(&paths);
        }
        app
    }

    /* A waiting window becomes a new one. The folder views, the theme and the window size
    may have changed in another window since this one was made, so it starts from disk. */
    fn begin_anew(&mut self) {
        if std::mem::take(&mut self.parked) {
            self.start_over();
        }
    }

    fn open_requested(&mut self, paths: &[PathBuf]) {
        self.begin_anew();
        if !paths.is_empty() {
            self.open_startup_paths(paths);
        }
        if let Some(hwnd) = self.hwnd.filter(|_| self.window_override_set) {
            native::match_maximized(hwnd, self.opens_maximized());
            self.place_window(hwnd);
        }
    }

    fn opens_maximized(&self) -> bool {
        load_window_was_maximized_on_start()
            || matches!(
                self.settings_window.current_settings.window_size_mode,
                crate::core::indexer::WindowSizeMode::FullScreen
            )
    }

    /* The native viewport applies the maximized state at start-up. Avoid calling ShowWindow
    again here, which causes a visible normal-to-maximized flash. */
    fn place_window(&self, hwnd: HWND) {
        #[cfg(not(windows))]
        if let Some(bounds) = native::floating_bounds() {
            set_window_position(hwnd, bounds.x, bounds.y);
            return;
        }
        #[cfg(not(windows))]
        native::place_new_window(
            hwnd,
            &self.settings_window.current_settings.window_size_mode,
            load_window_position_on_start(),
            self.opens_maximized(),
        );
        #[cfg(windows)]
        self.place_window_in_steps(hwnd);
    }

    #[cfg(windows)]
    fn place_window_in_steps(&self, hwnd: HWND) {
        if self.opens_maximized() {
            return;
        }
        native::set_window_mode(
            hwnd,
            &self.settings_window.current_settings.window_size_mode,
        );
        if let Some((x, y)) = load_window_position_on_start() {
            set_window_position(hwnd, x, y);
        }
        native::clamp_window_to_monitor_work_area(hwnd);
        native::cascade_window(hwnd);
    }

    fn handle_request(&mut self, ctx: &egui::Context, request: Request) {
        match request {
            Request::Quit => {
                native::allow_close();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Request::Open(paths) => {
                self.open_requested(&paths);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                self.reveal = Reveal::Draw { focus: true };
            }
            Request::Float { tab, .. } => {
                self.begin_anew();
                self.become_window_of(tab);
                self.reveal = Reveal::Draw { focus: false };
            }
            Request::Land => {
                if let Some(hwnd) = self.hwnd {
                    native::stop_floating(hwnd);
                }
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Request::Discard => self.discard_window(ctx),
            Request::AddTab { tab, screen_x } => {
                native::forget_tab_over_strip();
                self.add_received_tab(ctx, tab, screen_x);
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            Request::Retire => {}
        }
    }

    fn discard_window(&mut self, ctx: &egui::Context) {
        if let Some(hwnd) = self.hwnd {
            native::stop_floating(hwnd);
            native::hide_window(hwnd);
        }
        self.start_over();
        self.wait_hidden(ctx);
    }

    fn wait_hidden(&mut self, ctx: &egui::Context) {
        self.parked = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        crate::core::window_family::wait_again();
        crate::core::launch::trim_working_set();
    }

    /* Closing the resident window: save as an exit would, then start over
    from a freshly loaded state, so the next open looks like a new window and
    the closed folders' listings, watchers and thumbnails are freed. The
    native window, its hooks, the icon cache, undo and clipboard state stay. */
    fn park(&mut self) {
        self.cleanup_resources();
        self.start_over();
    }

    fn start_over(&mut self) {
        self.shutdown
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let window_override_set = self.window_override_set;
        let hwnd = self.hwnd.take();
        let dragdrop = self.dragdrop.take();
        let icon_cache = self.icon_cache.take();
        let undo_history = std::mem::take(&mut self.undo_history);
        let applied_font_name = self.applied_font_name.take();
        let clipboard = (
            std::mem::take(&mut self.clipboard_paths),
            std::mem::take(&mut self.clipboard_set),
            self.clipboard_is_cut,
            self.clipboard_has_files,
        );
        let theme_dirty = self.theme_dirty;

        *self = Self::default();

        self.hwnd = hwnd;
        self.dragdrop = dragdrop;
        self.icon_cache = icon_cache;
        self.window_override_set = window_override_set;
        self.undo_history = undo_history;
        self.applied_font_name = applied_font_name;
        self.theme_dirty = theme_dirty;
        (
            self.clipboard_paths,
            self.clipboard_set,
            self.clipboard_is_cut,
            self.clipboard_has_files,
        ) = clipboard;
    }

    pub fn mark_tab_infos_dirty(&mut self) {
        self.tab_infos_dirty = true;
    }

    pub fn active_tab(&self) -> &TabState {
        &self.tabs[self.active_tab]
    }

    pub fn active_tab_mut(&mut self) -> &mut TabState {
        &mut self.tabs[self.active_tab]
    }
}

#[cfg(not(windows))]
impl MainWindow {
    fn draw_everything(
        &mut self,
        ui: &mut egui::Ui,
        icon_cache: &IconCache,
        is_focused: bool,
    ) -> Option<ItemViewerAction> {
        use crate::gui::windows::everything::{EverythingPage, Wish};
        let takes_keys = is_focused
            && !self.settings_window.open
            && !self.theme_customizer.open
            && !self.about_window.open
            && !self.update_window.open;
        let settings = &self.settings_window.current_settings;
        let page = self
            .everything
            .get_or_insert_with(|| EverythingPage::new(ui.ctx(), String::new()));
        page.set_dates(settings.date_style, settings.time_format_24h);
        let colors = xs::colors(self.theme == ThemeMode::Dark);
        let rect = ui.max_rect();
        let mut action = None;
        let mut folders = Vec::new();
        for wish in page.draw(ui, rect, &colors, icon_cache, self.hwnd, takes_keys) {
            match wish {
                Wish::OpenFolder(path) => folders.push(path),
                Wish::Show(path) => action = Some(ItemViewerAction::OpenFileLocation(vec![path])),
                Wish::Drag(paths) => {
                    if let Some(backend) = self.dragdrop.as_ref() {
                        native::set_moving_only_tab(false);
                        backend.begin_file_drag(&paths);
                    }
                }
                Wish::Close => {}
            }
        }
        /* One folder opens here; the others of a selection get tabs of their own. */
        let mut folders = folders.into_iter();
        if let Some(first) = folders.next() {
            action = Some(ItemViewerAction::Open(first));
        }
        for path in folders {
            self.open_new_tab_in_background(path);
        }
        action
    }

    /* A network address that was opened has become a folder: go on to it. */
    fn follow_network_arrivals(&mut self) {
        for (address, folder) in crate::core::network::take_arrivals() {
            for index in 0..self.tabs.len() {
                for side in [SplitSide::Primary, SplitSide::Secondary] {
                    if side == SplitSide::Secondary && self.tabs[index].split_view.is_none() {
                        continue;
                    }
                    let view = self.tabs[index].view_mut(side);
                    if view.nav.current != address {
                        continue;
                    }
                    view.nav.current = folder.clone();
                    self.mark_tab_infos_dirty();
                    if index == self.active_tab {
                        self.load_view(side);
                    }
                }
            }
        }
    }

    /* Opened on the folder an item lies in, with the item selected. */
    pub fn showing(mut self, item: &std::path::Path) -> Self {
        let Some(dir) = item.parent() else {
            return self;
        };
        self.open_startup_paths(&[dir.to_path_buf()]);
        let side = self.focused_split;
        self.active_tab_mut()
            .view_mut(side)
            .explorer_state
            .pending_selection_paths = Some(vec![item.to_path_buf()]);
        self
    }

    /* Everything a closing window leaves behind, however it is closed. */
    fn watch_close(&mut self, ctx: &egui::Context) {
        use crate::core::file_dialogs::{self as dialogs, Question};
        if !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        if !dialogs::operations().is_empty() && !crate::gui::windows::file_dialogs::closes_anyway()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if dialogs::current() != Some(Question::CloseWhileBusy) {
                dialogs::show(Question::CloseWhileBusy);
            }
            return;
        }
        if let Some(hwnd) = self.hwnd {
            native::save_manual_window_size(hwnd);
        }
    }
}

impl eframe::App for MainWindow {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        #[cfg(not(windows))]
        {
            native::filter_input(_ctx, raw_input);
            crate::gui::windows::file_dialogs::keep_back_buttons(raw_input);
            crate::gui::windows::dragdrop::tell_pointer(raw_input);
            crate::gui::windows::containers::itemviewer_helper::add_paste_press(raw_input);
        }
        if crate::gui::windows::windowsoverrides::take_paste_press() {
            raw_input
                .events
                .push(crate::gui::windows::containers::itemviewer_helper::paste_event());
        }
        if self.takes_shortcuts(_ctx) {
            let own = &self.settings_window.current_settings.hotkey_values;
            crate::gui::windows::settings::follow_hotkeys(raw_input, own);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if xs::mica_active() {
            return [0.0; 4];
        }
        get_palette(self.theme)
            .application_bg_color
            .to_normalized_gamma_f32()
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Reveal::Drawn { focus } = self.reveal {
            self.reveal = Reveal::Done;
            if let Some(hwnd) = self.hwnd {
                native::set_window_cloaked(hwnd, false);
            }
            if focus {
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
        for request in take_requests() {
            self.handle_request(ctx, request);
        }
        self.join_window_below();
        #[cfg(not(windows))]
        {
            self.watch_close(ctx);
            self.follow_network_arrivals();
            if !self.global_shortcuts_disabled(ctx)
                && ctx.input_mut(|i| {
                    i.consume_key(
                        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                        egui::Key::F,
                    )
                })
            {
                self.go_to_place(PathBuf::from(crate::core::fs::EVERYTHING_PATH));
                if let Some(page) = &mut self.everything {
                    page.focus_search();
                }
            }
        }
        if self.background_start == Some(true) {
            self.background_start = None;
            if self.parked {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                crate::core::launch::trim_working_set();
            }
        }
        if crate::gui::windows::windowsoverrides::take_park_request() {
            self.park();
            self.wait_hidden(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // The watcher thread wakes the UI on each event; no idle heartbeat.
        self.refresh_changed_directories(ui.ctx());
        #[cfg(not(windows))]
        if let Some(page) = &self.everything {
            let tab = self.active_tab();
            let mut views = std::iter::once(&tab.primary_view).chain(&tab.split_view);
            page.set_in_view(views.any(|view| crate::core::fs::is_everything(&view.nav.current)));
        }
        self.update_searches(ui.ctx());
        /* Before anything is drawn: what a click or key chooses this frame then refers to
        the same list as the action that follows from it. */
        self.handle_directory_batch_recieve(ui.ctx());
        xs::set_window_focused(ui.ctx().input(|i| i.viewport().focused.unwrap_or(true)));

        if crate::gui::windows::windowsoverrides::consume_system_theme_changed() {
            let theme = system_theme_mode();
            if theme != self.theme {
                self.theme = theme;
                self.theme_dirty = true;
            }
        }
        let palette = get_palette(self.theme);
        #[cfg(not(windows))]
        crate::gui::windows::file_dialogs::draw(ui.ctx());

        if self.hwnd.is_none() {
            if let Some(hwnd) = crate::gui::windows::windowsoverrides::get_hwnd_from_frame(frame) {
                self.hwnd = Some(hwnd);

                if self.background_start == Some(false) {
                    crate::gui::windows::windowsoverrides::set_window_cloaked(hwnd, true);
                    self.background_start = Some(true);
                    ui.ctx().request_repaint();
                } else {
                    /* Windows keeps a window back that the user did not start directly. */
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
                }

                native::attach(hwnd);

                self.dragdrop = Some(Box::new(
                    crate::gui::windows::dragdrop::NativeDragDropBackend::new(Some(hwnd)),
                ));
            } else {
                eprintln!("Failed to get HWND on first frame");
            }
        }

        if !self.window_override_set {
            if let Some(hwnd) = self.hwnd {
                apply_window_override(hwnd, &palette);
                #[cfg(windows)]
                let alpha_surface = frame
                    .wgpu_render_state()
                    .is_some_and(|rs| rs.adapter.get_info().backend == eframe::wgpu::Backend::Dx12);
                #[cfg(not(windows))]
                let alpha_surface = false;
                xs::set_mica_active(
                    alpha_surface
                        && crate::gui::windows::windowsoverrides::apply_system_backdrop(
                            hwnd,
                            self.theme == ThemeMode::Dark,
                        ),
                );

                self.place_window(hwnd);
                self.window_override_set = true;
            }
        }

        // Main layout: sidebar + tabs column
        let mut pending_action: Option<ItemViewerAction> = None;
        let mut drop_targets = DropTargets::default();
        let dragdrop = self.dragdrop.as_deref();
        let native_drag_active = dragdrop
            .map(|backend| backend.is_drag_active())
            .unwrap_or(false);
        let native_inbound_drag_active = dragdrop
            .map(|backend| backend.is_inbound_drag_active())
            .unwrap_or(false);
        let drag_hover_target = dragdrop.and_then(|backend| backend.hovered_drop_target());
        let drag_active = {
            let tab = self.active_tab();
            tab.primary_view.drag_state.active
                || tab
                    .split_view
                    .as_ref()
                    .map(|v| v.drag_state.active)
                    .unwrap_or(false)
        } || native_drag_active;
        if let Some(backend) = dragdrop {
            backend.set_scale_factor(ui.ctx().pixels_per_point());
        }

        if self.theme_dirty {
            apply_theme(ui.ctx(), self.theme);
            if font_needs_reload(&mut self.applied_font_name, &palette.font_name) {
                apply_font_to_context(ui.ctx(), &palette);
            }
            if let Some(hwnd) = self.hwnd {
                apply_window_theme(hwnd, &palette);
                if xs::mica_active() {
                    crate::gui::windows::windowsoverrides::apply_system_backdrop(
                        hwnd,
                        self.theme == ThemeMode::Dark,
                    );
                }
            }
            self.theme_dirty = false;
        }

        if consume_clipboard_dirty() {
            match crate::gui::utils::read_clipboard_files() {
                crate::gui::utils::ClipboardFileRead::Files(paths) => {
                    self.clipboard_is_cut = crate::gui::utils::is_clipboard_cut();
                    self.clipboard_has_files = !paths.is_empty();
                    self.clipboard_set = paths.iter().cloned().collect();
                    self.clipboard_paths = paths;
                }
                crate::gui::utils::ClipboardFileRead::Empty => {
                    self.clipboard_paths.clear();
                    self.clipboard_set.clear();
                    self.clipboard_is_cut = false;
                    self.clipboard_has_files = false;
                }
                // Preserve the last known clipboard state when another process is temporarily
                // using the clipboard. The next clipboard update will refresh it.
                crate::gui::utils::ClipboardFileRead::Unavailable => {}
            }
        }

        // Increase scroll speed for the explorer view.
        // Only over the main (background) layer: windows, popups and the theme
        // editor keep egui's native scroll speed.
        let pointer_over_background = ui.ctx().input(|i| i.pointer.hover_pos()).is_none_or(|pos| {
            ui.ctx()
                .layer_id_at(pos)
                .is_none_or(|l| l.order == egui::Order::Background)
        });
        if pointer_over_background {
            /* One wheel notch moves Windows' "lines per notch" setting worth of rows,
            as in File Explorer; egui's own step is one line_scroll_speed. */
            let row = xs::density().details_row;
            let step = ui
                .ctx()
                .options(|o| o.input_options.line_scroll_speed)
                .max(1.0);
            let factor = (xs::wheel_scroll_lines() * row / step).max(0.25);
            ui.ctx().input_mut(|i| {
                i.smooth_scroll_delta *= factor;
            });
        }

        if self.icon_cache.is_none() {
            self.icon_cache = Some(IconCache::new(ui.ctx().clone()));
        }

        let icon_cache = self.icon_cache.take().unwrap();
        if self.icon_cache_needs_invalidation {
            icon_cache.invalidate_all();
            self.icon_cache_needs_invalidation = false;
        }

        let key_owner = self.key_owner(ui.ctx());
        let held_keys = ui
            .ctx()
            .input_mut(|i| hold_back_keys(&mut i.events, key_owner));

        // Main layout: sidebar + tabs column
        let mut topbar_action = None;
        let mut sidebar_action: Option<SidebarAction> = None;
        let mut tabs_action: Option<TabsAction> = None;
        let mut tabbar_action = None;
        let mut secondary_tabbar_action: Option<ItemViewerNavBarAction> = None;
        let mut secondary_pending_action: Option<ItemViewerAction> = None;
        let mut tags_changed = false;
        let has_split = self.tabs[self.active_tab].split_view.is_some();

        // ------------------------------------------------------------------
        // SExplorer: Windows 11 File Explorer layout.
        //   tab strip / navigation row / command bar / nav pane + list / status bar
        // ------------------------------------------------------------------
        let _ = (&topbar_action, CAPTION_CONTROLS_WIDTH, TITLE_BAR_HEIGHT);
        let dark = self.theme == ThemeMode::Dark;
        let xc = xs::colors(dark);
        let nav_state_id = egui::Id::new("sx_nav_row_state");
        let pane_state_id = egui::Id::new("sx_nav_pane_state");
        let preview_id = egui::Id::new("sx_preview_open");
        let mut nav_state: NavRowState = ui
            .ctx()
            .data_mut(|d| d.get_temp(nav_state_id))
            .unwrap_or_default();
        let mut pane_state: NavPaneState = ui
            .ctx()
            .data_mut(|d| d.get_temp(pane_state_id))
            .unwrap_or_default();
        let mut side_pane: SidePane = ui
            .ctx()
            .data_mut(|d| d.get_temp(preview_id))
            .unwrap_or_else(|| {
                crate::core::indexer::load_view_options()
                    .map(|options| options.side_pane)
                    .unwrap_or_default()
            });
        let mut cmd_out: Option<CommandBarOut> = None;
        let mut pane_action: Option<PaneAction> = None;
        let mut status_mode: Option<
            crate::gui::windows::containers::structs::ItemViewerDisplayMode,
        > = None;
        let focused_side = if has_split {
            self.focused_split
        } else {
            SplitSide::Primary
        };

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let full = ui.max_rect();
                let tab_rect = egui::Rect::from_min_size(
                    full.min,
                    egui::vec2(full.width(), xs::TAB_STRIP_HEIGHT),
                );
                let nav_rect = egui::Rect::from_min_size(
                    egui::pos2(full.left(), tab_rect.bottom()),
                    egui::vec2(full.width(), xs::NAV_ROW_HEIGHT),
                );
                /* Everything below the navigation row is opaque; it and the tab strip may
                show Mica. */
                ui.painter().rect_filled(
                    egui::Rect::from_min_max(egui::pos2(full.left(), nav_rect.bottom()), full.max),
                    0.0,
                    xc.content,
                );
                let cmd_rect = egui::Rect::from_min_size(
                    egui::pos2(full.left(), nav_rect.bottom()),
                    egui::vec2(full.width(), xs::COMMAND_BAR_HEIGHT),
                );
                let status_rect = egui::Rect::from_min_max(
                    egui::pos2(full.left(), full.bottom() - xs::STATUS_BAR_HEIGHT),
                    full.right_bottom(),
                );
                let body = egui::Rect::from_min_max(
                    egui::pos2(full.left(), cmd_rect.bottom()),
                    egui::pos2(full.right(), status_rect.top()),
                );

                // ---- Tabs ----
                update_tab_infos_cache(
                    &self.tabs,
                    &mut self.tab_infos_cache,
                    &mut self.tab_infos_dirty,
                    &self.settings_window,
                    &self.i18n,
                );
                let active_id = self.tabs[self.active_tab].id;
                let drag_pointer = if native_inbound_drag_active {
                    let ppp = ui.ctx().pixels_per_point();
                    self.hwnd
                        .and_then(crate::gui::windows::windowsoverrides::cursor_client_pos)
                        .map(|(x, y)| egui::pos2(x as f32 / ppp, y as f32 / ppp))
                } else if drag_active {
                    ui.ctx().input(|i| i.pointer.hover_pos())
                } else {
                    None
                };
                tabs_action = Some(draw_tab_strip(
                    ui,
                    tab_rect,
                    &self.tab_infos_cache,
                    active_id,
                    &xc,
                    &icon_cache,
                    self.hwnd,
                    drag_pointer,
                    self.incoming_tab_x(ui.ctx()),
                    !self.closed_tabs.is_empty(),
                ));

                // ---- Navigation row (acts on the focused view) ----
                let nav_action = {
                    let view = self.tabs[self.active_tab].view_mut(focused_side);
                    draw_nav_row(
                        ui,
                        nav_rect,
                        view,
                        active_id,
                        &xc,
                        &icon_cache,
                        &mut nav_state,
                    )
                };

                // ---- Command bar ----
                let out = draw_command_bar(
                    ui,
                    cmd_rect,
                    self.tabs[self.active_tab].view(focused_side),
                    &xc,
                    self.clipboard_has_files,
                    self.settings_window
                        .current_settings
                        .show_hidden_files_folders,
                    side_pane,
                    xs::compact_view(),
                    dark,
                    has_split,
                    self.icon_cache.as_ref(),
                    self.hwnd,
                );
                let mut merged = nav_action;
                merge_nav_actions(&mut merged, &out.nav);
                if focused_side == SplitSide::Primary {
                    tabbar_action = Some(merged);
                } else {
                    secondary_tabbar_action = Some(merged);
                }
                cmd_out = Some(out);

                // ---- Navigation pane ----
                let pane_w = self
                    .sidebar_state
                    .sidebar_default_width
                    .clamp(120.0, (body.width() - 200.0).max(120.0));
                let pane_rect =
                    egui::Rect::from_min_size(body.min, egui::vec2(pane_w, body.height()));
                let quick_access = crate::core::quick_access::items(ui.ctx());
                let drives = crate::core::drives::get_drive_infos();
                let current = self.tabs[self.active_tab]
                    .view(focused_side)
                    .nav
                    .current
                    .clone();
                let nav_drag_sources: Option<Vec<PathBuf>> = {
                    let tab = &self.tabs[self.active_tab];
                    std::iter::once(&tab.primary_view)
                        .chain(tab.split_view.as_ref())
                        .find(|view| view.drag_state.active)
                        .map(|view| view.drag_state.source_items.clone())
                };
                sidebar_action = Some(draw_nav_pane(
                    ui,
                    pane_rect,
                    &xc,
                    &icon_cache,
                    &current,
                    &quick_access,
                    &drives,
                    &mut pane_state,
                    NavPaneDrag {
                        sources: nav_drag_sources.as_deref(),
                        hover_target: drag_hover_target
                            .as_deref()
                            .filter(|_| native_inbound_drag_active),
                    },
                    &mut drop_targets,
                ));

                // Pane splitter
                let split_rect = egui::Rect::from_min_size(
                    egui::pos2(pane_rect.right() - 3.0, body.top()),
                    egui::vec2(6.0, body.height()),
                );
                let split_resp = ui.interact(
                    split_rect,
                    egui::Id::new("sx_pane_splitter"),
                    egui::Sense::drag(),
                );
                if split_resp.hovered() || split_resp.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
                if split_resp.dragged() {
                    self.sidebar_state.sidebar_default_width =
                        (self.sidebar_state.sidebar_default_width + split_resp.drag_delta().x)
                            .clamp(120.0, (body.width() - 200.0).max(120.0));
                }

                // ---- Details or preview pane (right) ----
                let (narrowest, first_width) = xs::SIDE_PANE_WIDTH;
                let widest = (body.width() - pane_rect.width() - narrowest).max(narrowest);
                let pane_width_id = egui::Id::new("sx_side_pane_width");
                let mut preview_w = if side_pane.is_open() {
                    ui.data(|d| d.get_temp(pane_width_id))
                        .unwrap_or(first_width)
                        .clamp(narrowest, widest)
                } else {
                    0.0
                };
                if side_pane.is_open() {
                    let grip = egui::Rect::from_min_size(
                        egui::pos2(body.right() - preview_w - 1.0, body.top()),
                        egui::vec2(5.0, body.height()),
                    );
                    let id = egui::Id::new("sx_side_pane_splitter");
                    let response = ui.interact(grip, id, egui::Sense::drag());
                    if response.hovered() || response.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                    }
                    if response.dragged() {
                        preview_w = (preview_w - response.drag_delta().x).clamp(narrowest, widest);
                        ui.data_mut(|d| d.insert_temp(pane_width_id, preview_w));
                    }
                }
                let content_rect = egui::Rect::from_min_max(
                    egui::pos2(pane_rect.right() + xs::LIST_LEFT_MARGIN, body.top()),
                    egui::pos2(body.right() - preview_w, body.bottom()),
                );
                if side_pane.is_open() {
                    let preview_rect = egui::Rect::from_min_max(
                        egui::pos2(body.right() - preview_w, body.top()),
                        body.right_bottom(),
                    );
                    let view = self.tabs[self.active_tab].view(focused_side);
                    if side_pane == SidePane::Details {
                        pane_action = explorer_details::draw_details_pane(
                            ui,
                            preview_rect,
                            view,
                            &mut self.pane_pictures,
                            &mut self.file_type_cache,
                            &xc,
                            &icon_cache,
                        );
                    } else {
                        explorer_preview::draw_preview_pane(
                            ui,
                            preview_rect,
                            view,
                            &mut self.pane_pictures,
                            &xc,
                            &icon_cache,
                        );
                    }
                }

                // ---- File list ----
                ui.scope_builder(egui::UiBuilder::new().max_rect(content_rect), |ui| {
                    ui.set_clip_rect(content_rect);
                    if self.display_file_explorer {
                        if has_split {
                            const SPLIT_GAP: f32 = 8.0;
                            let half = ((content_rect.width() - SPLIT_GAP) * 0.5).floor();
                            let primary_rect = egui::Rect::from_min_size(
                                content_rect.min,
                                egui::vec2(half, content_rect.height()),
                            );
                            let secondary_rect = egui::Rect::from_min_max(
                                egui::pos2(primary_rect.right() + SPLIT_GAP, content_rect.top()),
                                content_rect.right_bottom(),
                            );
                            let (pointer_pos, clicked) = ui
                                .ctx()
                                .input(|i| (i.pointer.interact_pos(), i.pointer.primary_clicked()));
                            if clicked {
                                if let Some(pos) = pointer_pos {
                                    if primary_rect.contains(pos) {
                                        self.focused_split = SplitSide::Primary;
                                    } else if secondary_rect.contains(pos) {
                                        self.focused_split = SplitSide::Secondary;
                                    }
                                }
                            }
                            let primary_focused = self.focused_split == SplitSide::Primary;
                            for (side, rect, focused) in [
                                (SplitSide::Primary, primary_rect, primary_focused),
                                (SplitSide::Secondary, secondary_rect, !primary_focused),
                            ] {
                                /* Without a name of its own each side would share scroll and column state. */
                                let pane = egui::UiBuilder::new()
                                    .id_salt(("split", side == SplitSide::Secondary))
                                    .max_rect(rect);
                                ui.scope_builder(pane, |ui| {
                                    ui.set_clip_rect(rect);
                                    if focused {
                                        ui.painter().hline(
                                            rect.x_range(),
                                            rect.top() + 1.0,
                                            egui::Stroke::new(2.0, xc.accent),
                                        );
                                    }
                                    let (a, b) = self.draw_view_content(
                                        ui,
                                        &icon_cache,
                                        &palette,
                                        side,
                                        focused,
                                        drag_active,
                                        native_inbound_drag_active,
                                        drag_hover_target.clone(),
                                        &mut drop_targets,
                                    );
                                    // The shared navigation row owns breadcrumb actions;
                                    // keep only drops onto this pane's breadcrumbs.
                                    let _ = a;
                                    if side == SplitSide::Primary {
                                        pending_action = b.or(pending_action.take());
                                    } else {
                                        secondary_pending_action = b;
                                    }
                                });
                            }
                        } else {
                            let (_a, b) = self.draw_view_content(
                                ui,
                                &icon_cache,
                                &palette,
                                SplitSide::Primary,
                                true,
                                drag_active,
                                native_inbound_drag_active,
                                drag_hover_target.clone(),
                                &mut drop_targets,
                            );
                            pending_action = b;
                        }
                    } else if draw_tags(
                        ui,
                        &self.i18n,
                        &icon_cache,
                        &palette,
                        self.hwnd,
                        &mut self.tags_state,
                    ) {
                        tags_changed = true;
                    }

                    if let Some(tags_action) = self.tags_state.pending_action.take() {
                        pending_action = Some(tags_action);
                    }
                    if draw_delete_confirmation_popup(
                        ui.ctx(),
                        &self.i18n,
                        &palette,
                        &mut self.tags_state,
                    ) {
                        tags_changed = true;
                    }
                });

                // ---- Status bar ----
                let view = self.tabs[self.active_tab].view(focused_side);
                #[cfg(not(windows))]
                let page = self
                    .everything
                    .as_ref()
                    .filter(|_| crate::core::fs::is_everything(&view.nav.current));
                #[cfg(not(windows))]
                if let Some(page) = page {
                    page.draw_status(ui, status_rect, &xc);
                    return;
                }
                status_mode = draw_status_bar(ui, status_rect, view, &xc);
            });

        /* Explorer's other key for Back works on every page, but never while typing. */
        let goes_back = self.rename_state.is_none()
            && !ui.ctx().text_edit_focused()
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace));
        let focused_action = match focused_side {
            SplitSide::Primary => tabbar_action.as_mut(),
            SplitSide::Secondary => secondary_tabbar_action.as_mut(),
        };
        if let Some(action) = focused_action
            && goes_back
            && action.nav.is_none()
            && self.current_nav().can_go_back()
        {
            action.nav = Some(ItemViewerNavAction::Back);
        }
        ui.ctx().input_mut(|i| i.events.extend(held_keys));

        // Apply command-bar / status-bar requests that are not plain navigation actions.
        if let Some(mut out) = cmd_out {
            match pane_action {
                Some(PaneAction::Share(path)) => out.share = Some(vec![path]),
                Some(PaneAction::Properties(path)) => {
                    out.item = Some(ItemViewerAction::Context(
                        ItemViewerContextAction::Properties(vec![path]),
                    ));
                }
                None => {}
            }
            if let Some(pane) = out.toggle_pane {
                side_pane = side_pane.toggled(pane);
            }
            if out.toggle_compact {
                xs::set_compact_view(!xs::compact_view());
            }
            if out.toggle_pane.is_some() || out.toggle_compact {
                let options = crate::core::indexer::ViewOptions {
                    compact: xs::compact_view(),
                    side_pane,
                    full_path: xs::full_path_shown(),
                };
                if let Err(err) = crate::core::indexer::save_view_options(options) {
                    eprintln!("Could not save view options: {err}");
                }
            }
            if out.toggle_hidden {
                let s = &mut self.settings_window.current_settings;
                s.show_hidden_files_folders = !s.show_hidden_files_folders;
                self.save_app_settings_to_disk();
                self.load_path();
            }
            if let Some(mode) = out.set_display_mode {
                self.tabs[self.active_tab]
                    .view_mut(focused_side)
                    .display_mode = mode;
            }
            if let Some(size) = out.set_icon_size {
                let view = self.tabs[self.active_tab].view_mut(focused_side);
                view.display_mode =
                    crate::gui::windows::containers::structs::ItemViewerDisplayMode::Gallery;
                view.gallery_state.set_thumbnail_size(size);
            }
            if let Some(by) = out.set_group_by {
                let view = self.tabs[self.active_tab].view_mut(focused_side);
                crate::gui::windows::containers::grouping::set_group_by_for(&view.nav.current, by);
                view.item_viewer_filter_state.dirty = true;
            }
            if let Some(command) = out.context_command {
                self.run_context_command(command);
            }
            if let (Some(paths), Some(hwnd)) = (out.share, self.hwnd)
                && let Err(err) = crate::core::share::share_files(paths, hwnd)
            {
                eprintln!("Could not open the Share window: {err}");
            }
            if out.open_terminal {
                let dir = self.tabs[self.active_tab]
                    .view(focused_side)
                    .nav
                    .current
                    .clone();
                crate::gui::windows::containers::itemviewer_navbar::open_default_terminal(&dir);
            }
            if let Some(item) = out.item {
                let action = match focused_side {
                    SplitSide::Primary => &mut pending_action,
                    SplitSide::Secondary => &mut secondary_pending_action,
                };
                action.get_or_insert(item);
            }
            topbar_action = Some(out.topbar);
        }
        if let Some(mode) = status_mode {
            self.tabs[self.active_tab]
                .view_mut(focused_side)
                .display_mode = mode;
        }
        ui.ctx().data_mut(|d| {
            d.insert_temp(nav_state_id, nav_state);
            d.insert_temp(pane_state_id, pane_state);
            d.insert_temp(preview_id, side_pane);
        });

        if let Some(backend) = self.dragdrop.as_ref() {
            backend.update_drop_targets(drop_targets.clone());
        }

        let returned = dragdrop_returned(self.dragdrop.as_deref());
        if (!native_drag_active || returned) && self.ole_drag_countdown.is_none() {
            self.draw_internal_drag_image(
                ui.ctx(),
                &icon_cache,
                &drop_targets,
                sidebar_action.as_ref(),
            );
        }

        // ItemViewer emits the drop action itself when the source and target
        // are the same view. For split views, the target pane has a different
        // DragState, so handle the cross-pane release here using the shared
        // drop target collected from both panes.
        let has_navigation_drop_target = tabbar_action
            .as_ref()
            .and_then(|action| action.move_files_to_breadcrumb_dir.as_ref())
            .is_some()
            || secondary_tabbar_action
                .as_ref()
                .and_then(|action| action.move_files_to_breadcrumb_dir.as_ref())
                .is_some()
            || tabs_action
                .as_ref()
                .and_then(|action| action.move_files_to_tab_dir.as_ref())
                .is_some()
            || sidebar_action
                .as_ref()
                .and_then(|action| action.move_files_to_sidebar_dir.as_ref())
                .is_some();

        if !native_drag_active
            && !has_navigation_drop_target
            && ui.ctx().input(|input| input.pointer.primary_released())
        {
            let source_items = if self.tabs[self.active_tab].primary_view.drag_state.active {
                self.tabs[self.active_tab]
                    .primary_view
                    .drag_state
                    .source_items
                    .clone()
            } else if self.tabs[self.active_tab]
                .split_view
                .as_ref()
                .is_some_and(|view| view.drag_state.active)
            {
                self.tabs[self.active_tab]
                    .split_view
                    .as_ref()
                    .map(|view| view.drag_state.source_items.clone())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };

            let open_in_new_tabs = tabs_action
                .as_ref()
                .is_some_and(|a| a.open_dragged_in_new_tabs);
            if open_in_new_tabs && !source_items.is_empty() {
                // Released on the empty part of the tab row: open each dragged folder
                // in its own tab instead of moving anything.
                // Clear the drag state on the source tab first: open_new_tab switches
                // the active tab, so clearing afterwards would hit the new tab instead.
                let source_tab = &mut self.tabs[self.active_tab];
                source_tab.primary_view.drag_state.active = false;
                source_tab.primary_view.drag_state.start_pos = None;
                source_tab.primary_view.drag_state.source_items.clear();
                if let Some(split) = source_tab.split_view.as_mut() {
                    split.drag_state.active = false;
                    split.drag_state.start_pos = None;
                    split.drag_state.source_items.clear();
                }
                for path in source_items.iter().filter(|p| p.is_dir()) {
                    self.open_new_tab(path.clone());
                }
                self.load_path();
                self.save_remembered_tabs_if_enabled();
            } else if !source_items.is_empty() {
                let pointer_pos = ui.ctx().input(|input| input.pointer.interact_pos());
                let target_dir = drop_targets.item_target.target.clone().or_else(|| {
                    drop_targets
                        .item_background_targets
                        .iter()
                        .find(|region| {
                            pointer_pos
                                .zip(region.rect)
                                .is_some_and(|(pos, rect)| rect.contains(pos))
                        })
                        .and_then(|region| region.target.clone())
                });

                if let Some(target_dir) = target_dir {
                    pending_action = Some(ItemViewerAction::MoveItems {
                        sources: source_items,
                        target_dir,
                    });
                }

                // The release belongs to the internal drag even when target
                // hit-testing missed the second pane. Always clear both states
                // so a failed drop cannot leave the drag ghost stuck forever.
                self.tabs[self.active_tab].primary_view.drag_state.active = false;
                self.tabs[self.active_tab].primary_view.drag_state.start_pos = None;
                self.tabs[self.active_tab]
                    .primary_view
                    .drag_state
                    .source_items
                    .clear();
                if let Some(split) = self.tabs[self.active_tab].split_view.as_mut() {
                    split.drag_state.active = false;
                    split.drag_state.start_pos = None;
                    split.drag_state.source_items.clear();
                }
            }
        }

        if pending_action.is_none() {
            let dropped_paths: Vec<PathBuf> = ui.ctx().input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .filter_map(|file| file.path.clone())
                    .collect()
            });
            #[cfg(not(windows))]
            if !dropped_paths.is_empty()
                && let Some(crate::gui::dragdrop::NativeDropCommand::TransferFiles {
                    sources,
                    target_dir,
                    effect,
                }) =
                    crate::gui::windows::dragdrop::dropped(self.hwnd, &drop_targets, dropped_paths)
            {
                pending_action = Some(ItemViewerAction::TransferItems {
                    sources,
                    target_dir,
                    effect,
                });
            }
            #[cfg(windows)]
            if !dropped_paths.is_empty() {
                pending_action = Some(ItemViewerAction::FilesDropped(dropped_paths));
            }
        }

        let dragged_side = {
            let tab = &self.tabs[self.active_tab];
            if tab.primary_view.drag_state.active {
                Some(SplitSide::Primary)
            } else {
                tab.split_view
                    .as_ref()
                    .is_some_and(|view| view.drag_state.active)
                    .then_some(SplitSide::Secondary)
            }
        };
        if dragged_side.is_none() {
            self.ole_drag_countdown = None;
        }
        if let Some(side) = dragged_side
            && pending_action.is_none()
            && !native_drag_active
        {
            let pointer_inside = if let Some(hwnd) = self.hwnd {
                native::cursor_is_inside(hwnd)
            } else {
                true
            };

            /* Windows' drag loop blocks painting, so the window first presents one frame
            without SExplorer's own drag image, then hands the drag to Windows. */
            self.ole_drag_countdown = match (pointer_inside, self.ole_drag_countdown) {
                (true, _) => None,
                (false, None) => Some(2),
                (false, Some(n)) => Some(n.saturating_sub(1)),
            };
            if self.ole_drag_countdown.is_some_and(|n| n > 0) {
                ui.ctx().request_repaint();
            }
            if !pointer_inside && self.ole_drag_countdown == Some(0) {
                self.ole_drag_countdown = None;
                if let Some(backend) = self.dragdrop.as_ref() {
                    if backend.begin_file_drag(
                        &self.tabs[self.active_tab]
                            .view(side)
                            .drag_state
                            .source_items,
                    ) {
                        let view = self.tabs[self.active_tab].view_mut(side);
                        view.drag_state.active = false;
                        view.drag_state.start_pos = None;
                        view.drag_state.source_items.clear();
                        self.load_view(side);
                    }
                }
            }
        }

        let primary_drag_sources = if self.tabs[self.active_tab]
            .primary_view
            .drag_state
            .source_items
            .is_empty()
        {
            None
        } else {
            Some(
                self.tabs[self.active_tab]
                    .primary_view
                    .drag_state
                    .source_items
                    .clone(),
            )
        };
        let secondary_drag_sources = self.tabs[self.active_tab]
            .split_view
            .as_ref()
            .and_then(|v| {
                if v.drag_state.source_items.is_empty() {
                    None
                } else {
                    Some(v.drag_state.source_items.clone())
                }
            });
        let tabs_drag_sources = primary_drag_sources
            .clone()
            .or_else(|| secondary_drag_sources.clone());
        let sidebar_drag_sources = primary_drag_sources
            .clone()
            .or_else(|| secondary_drag_sources.clone());
        let primary_move_target = tabbar_action
            .as_ref()
            .and_then(|a| a.move_files_to_breadcrumb_dir.as_ref())
            .is_some()
            || tabs_action
                .as_ref()
                .and_then(|a| a.move_files_to_tab_dir.as_ref())
                .is_some()
            || sidebar_action
                .as_ref()
                .and_then(|a| a.move_files_to_sidebar_dir.as_ref())
                .is_some();
        let secondary_move_target = secondary_tabbar_action
            .as_ref()
            .and_then(|a| a.move_files_to_breadcrumb_dir.as_ref())
            .is_some();

        self.handle_file_op_progress(ui.ctx());
        self.handle_directory_size_updates(ui.ctx());
        self.handle_throttle_size_requests(ui.ctx());
        self.handle_topbar_action(topbar_action);
        self.handle_sidebar_action(sidebar_action, sidebar_drag_sources.as_deref());
        self.handle_tabs_action(tabs_action, tabs_drag_sources.as_deref());
        self.follow_pulled_tab(ui.ctx());
        #[cfg(not(windows))]
        {
            if crate::core::file_dialogs::take_reload() {
                self.load_path();
            }
            crate::gui::windows::properties::draw(ui.ctx(), self.icon_cache.as_ref());
            native::show_resize_cursor(ui.ctx());
        }
        if let Reveal::Draw { focus } = self.reveal {
            self.reveal = Reveal::Drawn { focus };
            ui.ctx().request_repaint();
        }

        // Route each view's breadcrumb actions with focus pinned to that view for the
        // duration of the call, since the shared handlers resolve via self.focused_split.
        let restore_focus = self.focused_split;
        if tabbar_action.is_some() {
            self.focused_split = SplitSide::Primary;
            self.handle_tabbar_action(tabbar_action, primary_drag_sources.as_deref());
        }
        if secondary_tabbar_action.is_some() {
            self.focused_split = SplitSide::Secondary;
            self.handle_tabbar_action(secondary_tabbar_action, secondary_drag_sources.as_deref());
        }
        self.focused_split = restore_focus;

        if primary_move_target {
            let view = &mut self.tabs[self.active_tab].primary_view;
            view.drag_state.active = false;
            view.drag_state.start_pos = None;
            view.drag_state.source_items.clear();
        }
        if secondary_move_target {
            if let Some(split) = self.tabs[self.active_tab].split_view.as_mut() {
                split.drag_state.active = false;
                split.drag_state.start_pos = None;
                split.drag_state.source_items.clear();
            }
        }

        if pending_action.is_none() {
            if let Some(command) = self
                .dragdrop
                .as_ref()
                .and_then(|backend| backend.poll_command())
            {
                pending_action = Some(match command {
                    crate::gui::dragdrop::NativeDropCommand::TransferFiles {
                        sources,
                        target_dir,
                        effect,
                    } => ItemViewerAction::TransferItems {
                        sources,
                        target_dir,
                        effect,
                    },
                });
            }
        }

        let restore_focus = self.focused_split;
        if pending_action.is_some() {
            self.focused_split = SplitSide::Primary;
            handle_pending_actions(pending_action, self);
        }
        if secondary_pending_action.is_some() {
            self.focused_split = SplitSide::Secondary;
            handle_pending_actions(secondary_pending_action, self);
        }
        self.focused_split = restore_focus;
        if draw_tag_picker_popup(ui.ctx(), &self.i18n, &palette, &mut self.tags_state) {
            tags_changed = true;
        }
        handle_draw_customizetheme_window(
            &mut self.i18n,
            ui.ctx(),
            &mut self.theme_customizer,
            &palette,
            self.theme,
            &mut self.theme_dirty,
            &mut self.theme_save_pending,
        );
        self.handle_draw_settings_window(ui.ctx(), &palette);
        self.handle_draw_about_window(ui.ctx(), &palette);
        self.handle_draw_batch_rename(ui.ctx(), &palette);
        self.handle_draw_go_to(ui.ctx());
        self.handle_draw_update_window(ui.ctx(), &palette);
        self.forget_lost_waits();
        self.handle_global_shortcuts(ui.ctx());

        if tags_changed {
            self.persist_tags();

            // Re-sort views if they're sorted by Tags
            for side in [SplitSide::Primary, SplitSide::Secondary] {
                if side == SplitSide::Secondary && self.active_tab().split_view.is_none() {
                    continue;
                }

                let sort_keys = self.active_tab().view(side).sort_keys.clone();
                if sort_keys.iter().any(|key| key.column == SortColumn::Tags) {
                    let tag_counts = self.tag_counts_for_sort_keys(&sort_keys);
                    sort_files_by_keys(
                        &mut self.active_tab_mut().view_mut(side).files,
                        &sort_keys,
                        &tag_counts,
                    );
                    self.active_tab_mut()
                        .view_mut(side)
                        .item_viewer_filter_state
                        .dirty = true;
                }
            }
        }

        // ✅ Step 5: Apply Deferred Refresh (IMPORTANT)
        if self.dropped_files_pending_ui_refresh {
            self.load_path();
            self.dropped_files_pending_ui_refresh = false;
        }

        self.flush_pending_column_settings_save(ui.ctx());

        self.icon_cache = Some(icon_cache);
    }
}

fn dragdrop_returned(backend: Option<&dyn DragDropBackend>) -> bool {
    backend.is_some_and(|backend| backend.returned_files().is_some())
}

// SExplorer: copies the command bar's requests into the navigation row's action.
fn merge_nav_actions(into: &mut ItemViewerNavBarAction, from: &ItemViewerNavBarAction) {
    if from.create_folder {
        into.create_folder = true;
    }
    if from.create_file {
        into.create_file = true;
    }
    if from.context_action.is_some() {
        into.context_action = from.context_action.clone();
    }
    if from.rename_path.is_some() {
        into.rename_path = from.rename_path.clone();
    }
    if from.refresh_current_directory {
        into.refresh_current_directory = true;
    }
    if from.nav_to.is_some() && into.nav_to.is_none() {
        into.nav_to = from.nav_to.clone();
    }
}

impl MainWindow {
    /// SExplorer: draws one view's file list (no breadcrumb bar or status bar;
    /// the Explorer chrome draws those once for the whole window).
    #[allow(clippy::too_many_arguments)]
    fn draw_view_content(
        &mut self,
        ui: &mut egui::Ui,
        icon_cache: &IconCache,
        palette: &crate::gui::theme::ThemePalette,
        side: SplitSide,
        is_focused: bool,
        drag_active: bool,
        native_inbound_drag_active: bool,
        drag_hover_target: Option<PathBuf>,
        drop_targets: &mut DropTargets,
    ) -> (Option<ItemViewerNavBarAction>, Option<ItemViewerAction>) {
        let tab_id = self.tabs[self.active_tab].id;
        let current = self.tabs[self.active_tab].view(side).nav.current.clone();
        // SExplorer: Home shows Explorer's Quick access tiles and recent files.
        if current.to_string_lossy() == crate::core::fs::MY_HOME_PATH {
            let rect = ui.max_rect();
            let xc = xs::colors(self.theme == ThemeMode::Dark);
            let a = crate::gui::windows::containers::explorer_chrome::draw_home_page(
                ui, rect, &xc, icon_cache,
            );
            return (None, a);
        }
        #[cfg(not(windows))]
        if crate::core::fs::is_everything(&current) {
            return (None, self.draw_everything(ui, icon_cache, is_focused));
        }
        // SExplorer: This PC shows Explorer's drive tiles.
        if current.to_string_lossy() == crate::core::fs::MY_PC_PATH {
            let hwnd = self.hwnd;
            let rect = ui.max_rect();
            let xc = xs::colors(self.theme == ThemeMode::Dark);
            let view = self.tabs[self.active_tab].view_mut(side);
            let a = crate::gui::windows::containers::explorer_chrome::draw_this_pc_tiles(
                ui, rect, view, &xc, icon_cache, hwnd,
            );
            let _ = (
                palette,
                is_focused,
                drag_active,
                native_inbound_drag_active,
                &drag_hover_target,
                &drop_targets,
            );
            return (None, a);
        }
        let is_favorited = self
            .sidebar_state
            .favorites
            .iter()
            .any(|fav| fav.path == current);
        let show_hidden = self
            .settings_window
            .current_settings
            .show_hidden_files_folders;
        let show_icons = self.settings_window.current_settings.show_item_viewer_icons;
        let extra_actions_bar = self.settings_window.current_settings.extra_actions_bar;
        let view = match side {
            SplitSide::Primary => &mut self.tabs[self.active_tab].primary_view,
            SplitSide::Secondary => match self.tabs[self.active_tab].split_view.as_mut() {
                Some(v) => v,
                None => return (None, None),
            },
        };
        let result = draw_tab_content(
            ui,
            &self.i18n,
            icon_cache,
            palette,
            self.hwnd,
            view,
            tab_id,
            is_favorited,
            &self.folder_sizes,
            self.clipboard_has_files,
            &self.clipboard_set,
            self.clipboard_is_cut,
            show_hidden,
            show_icons,
            extra_actions_bar,
            &mut self.rename_state,
            &mut self.file_type_cache,
            &mut self.file_size_text_cache,
            &mut self.folder_size_text_cache,
            &mut self.drive_size_text_cache,
            &mut self.external_drag_to_internal_hover,
            drag_active,
            native_inbound_drag_active,
            drag_hover_target,
            &mut self.tags_state,
            &mut self.theme_customizer,
            &mut self.settings_window,
            drop_targets,
            is_focused,
            true,
        );
        /* Every change to how this folder is shown (sort, view, icon size, group by,
        columns) lands here on the next frame; it is written to disk after a short
        quiet period so a column drag does not save every frame. */
        if self.remember_view_settings(side) {
            self.save_or_defer_column_settings_to_disk(false);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::default_locale_for_system;

    #[test]
    fn traditional_chinese_regions_map_to_their_own_locales() {
        assert_eq!(default_locale_for_system("zh-HK"), "zh-HK");
        assert_eq!(default_locale_for_system("zh-TW"), "zh-TW");
    }

    #[test]
    fn other_chinese_locales_map_to_simplified() {
        assert_eq!(default_locale_for_system("zh-CN"), "zh-CN");
        assert_eq!(default_locale_for_system("zh-SG"), "zh-CN");
        assert_eq!(default_locale_for_system("zh"), "zh-CN");
    }

    #[test]
    fn other_locales_map_to_their_bundles() {
        assert_eq!(default_locale_for_system("ja-JP"), "ja-JP");
        assert_eq!(default_locale_for_system("id-ID"), "id-ID");
        assert_eq!(default_locale_for_system("fr-FR"), "en-US");
    }
}
