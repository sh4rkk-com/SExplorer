use crate::core::i18n::I18n;
use crate::core::{
    fs::{DateStyle, MY_PC_PATH},
    indexer::{
        WindowSizeMode, default_item_viewer_drive_column_size,
        default_item_viewer_file_column_size, default_recycle_bin_column_size,
    },
    utils::widgets::{
        page_button, page_card, page_choice, page_heading, page_icon_button, page_number, page_row,
        page_scroll, page_tabs, page_text, page_toggle, show_page,
    },
};
use crate::gui::explorer_style as xs;
use crate::gui::icon_system::AppIcon;
use crate::gui::theme::{ThemePalette, error_color};
use crate::gui::utils::SortColumn;
use crate::gui::windows::containers::enums::ItemViewerHeaderColumn;
use crate::gui::windows::enums::SettingsAction;
use crate::gui::windows::structs::{AppSettings, SettingsTab, SettingsWindow};
use eframe::egui;
use egui::RichText;
use std::path::PathBuf;

const CHOICE_WIDTH: f32 = 190.0;
const NUMBER_WIDTH: f32 = 92.0;

pub(crate) const HOTKEYS: &[(&str, &str, bool)] = &[
    ("F11 (F1)", "hotkey_toggle_fullscreen", true),
    ("Ctrl+Shift+C", "hotkey_copy_selected_path", true),
    ("Ctrl+W", "hotkey_close_current_tab", true),
    ("Ctrl+T", "hotkey_new_tab", true),
    ("Ctrl+Tab", "hotkey_next_tab", true),
    ("Ctrl+Shift+Tab", "hotkey_previous_tab", true),
    ("Ctrl+Shift+N", "hotkey_new_folder", true),
    ("Ctrl+R (F5)", "hotkey_refresh_directory", true),
    ("Alt+D", "hotkey_select_address_bar", true),
    ("F2", "hotkey_rename_file", true),
    ("Alt+Enter", "hotkey_open_properties", true),
    ("Home / End", "hotkey_scroll_and_select_edges", false),
    ("Alt+Left Arrow (Backspace)", "hotkey_navigate_back", true),
    ("Alt+Right Arrow", "hotkey_navigate_forward", true),
    ("Alt+Up Arrow", "hotkey_navigate_up", true),
    ("Enter", "hotkey_run_default_program", true),
    ("Shift+Delete", "hotkey_permanent_delete", false),
    ("PageUp / PageDown", "hotkey_page_navigation", false),
    ("Ctrl+Shift+T", "hotkey_reopen_tab", true),
    ("Ctrl+Shift+D", "hotkey_duplicate_tab", true),
    ("Ctrl+N", "hotkey_new_window", true),
    ("F12", "hotkey_terminal", true),
    ("Ctrl+H", "hotkey_hidden_files", true),
    ("Ctrl+Shift+S", "hotkey_split_view", true),
    ("Ctrl+1 ... Ctrl+9", "hotkey_go_to_tab", false),
    ("Ctrl+,", "hotkey_settings", false),
    ("Ctrl+Shift+P", "hotkey_go_to", true),
];

/* Saved lists name shortcuts by position. New ones are added at the end, so that a list
from an older version keeps what the user chose and only gains the rest. */
pub(crate) fn complete_hotkey_values(mut saved: Vec<String>) -> Vec<String> {
    saved.truncate(HOTKEYS.len());
    let known = saved.len();
    /* The key every other program uses came later; whoever kept the old one gains it. */
    if let Some(full_screen) = saved.first_mut().filter(|key| *key == "F1") {
        *full_screen = HOTKEYS[0].0.to_string();
    }
    saved.extend(default_hotkey_values().into_iter().skip(known));
    saved
}

pub(crate) fn default_hotkey_values() -> Vec<String> {
    HOTKEYS
        .iter()
        .map(|(shortcut, _, _)| (*shortcut).to_string())
        .collect()
}

type Combination = (egui::Modifiers, egui::Key);

/* The keys a shortcut's text stands for: "Ctrl+R (F5)" is two of them, and texts such as
"Home / End" describe keys that cannot be changed. */
fn combinations(binding: &str) -> Vec<Combination> {
    let (first, second) = binding.split_once(" (").unwrap_or((binding, ""));
    [first, second.trim_end_matches(')')]
        .into_iter()
        .filter_map(|text| {
            let (modifiers, key) = text.rsplit_once('+').unwrap_or(("", text));
            let mut wanted = egui::Modifiers::NONE;
            for modifier in modifiers.split('+').filter(|part| !part.is_empty()) {
                match modifier.trim() {
                    "Ctrl" => wanted.ctrl = true,
                    "Alt" => wanted.alt = true,
                    "Shift" => wanted.shift = true,
                    "Cmd" => wanted.mac_cmd = true,
                    _ => return None,
                }
            }
            let name = key.replace("Arrow", "");
            egui::Key::from_name(name.trim()).map(|key| (wanted, key))
        })
        .collect()
}

fn holds(wanted: egui::Modifiers, held: egui::Modifiers) -> bool {
    held.ctrl == wanted.ctrl
        && held.alt == wanted.alt
        && held.shift == wanted.shift
        /* Outside of macOS egui reports Ctrl as the command key too. */
        && (held.command && !held.ctrl) == wanted.mac_cmd
}

pub(crate) fn hotkey_matches(binding: &str, key: egui::Key, modifiers: egui::Modifiers) -> bool {
    combinations(binding)
        .into_iter()
        .any(|(wanted, known)| known == key && holds(wanted, modifiers))
}

pub(crate) fn hotkey_pressed(input: &egui::InputState, binding: &str) -> bool {
    input.events.iter().any(|event| {
        matches!(event, egui::Event::Key { key, pressed: true, modifiers, .. }
            if hotkey_matches(binding, *key, *modifiers))
    })
}

/* Parts of the window look for keys of their own. A shortcut the user chose for one of these
is turned into the key that part knows, and the key it had before no longer reaches it. */
const FIXED_ELSEWHERE: [usize; 5] = [1, 12, 13, 14, 15];
const ALSO_FIXED_ELSEWHERE: [usize; 2] = [7, 8];

pub(crate) fn follow_hotkeys(input: &mut egui::RawInput, values: &[String]) {
    let changed = |indices: &[usize]| -> Vec<(Vec<Combination>, Vec<Combination>)> {
        indices
            .iter()
            .filter_map(|index| {
                let own = values.get(*index)?;
                let known = HOTKEYS[*index].0;
                (own != known).then(|| (combinations(own), combinations(known)))
            })
            .collect()
    };
    let turned = changed(&FIXED_ELSEWHERE);
    let mut held_back = changed(&ALSO_FIXED_ELSEWHERE);
    held_back.extend(turned.iter().cloned());
    let has = |list: &[Combination], key: egui::Key, modifiers: egui::Modifiers| {
        list.iter()
            .any(|(wanted, known)| *known == key && holds(*wanted, modifiers))
    };
    let press = |key: egui::Key, modifiers: egui::Modifiers| {
        [true, false].map(|pressed| egui::Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        })
    };
    let mut modifiers = input.modifiers;
    let mut events = Vec::with_capacity(input.events.len());
    for event in input.events.drain(..) {
        let (key, held, pressed) = match &event {
            egui::Event::Key {
                key,
                modifiers,
                pressed,
                ..
            } => (*key, *modifiers, *pressed),
            /* egui calls Ctrl+Shift+C a copy too. */
            egui::Event::Copy if input.modifiers.shift => (egui::Key::C, input.modifiers, true),
            _ => {
                events.push(event);
                continue;
            }
        };
        if let Some((_, known)) = turned.iter().find(|(own, _)| has(own, key, held)) {
            if let Some((wanted, key)) = known.first().filter(|_| pressed) {
                modifiers = egui::Modifiers {
                    command: wanted.ctrl,
                    ..*wanted
                };
                events.extend(press(*key, modifiers));
            }
        } else if !held_back.iter().any(|(_, known)| has(known, key, held)) {
            if matches!(event, egui::Event::Copy) {
                events.extend(press(key, held));
            } else {
                events.push(event);
            }
        }
    }
    if modifiers != input.modifiers {
        input.modifiers = modifiers;
        events.retain(|event| !matches!(event, egui::Event::Text(_)));
    }
    input.events = events;
}

/* What the window does with keys that are not in the list above. */
const TAKEN_KEYS: &[&str] = &[
    "Ctrl+A",
    "Ctrl+C",
    "Ctrl+X",
    "Ctrl+V",
    "Ctrl+Z",
    "Ctrl+Y",
    "Ctrl+Shift+Z",
    "Ctrl+E",
    "Ctrl+F",
    "Ctrl+Shift+F",
    "Ctrl+L",
    "Ctrl+,",
    "Alt+P",
    "Alt+Shift+P",
    "Alt+F4",
    "Shift+F10",
    "F3",
    "F4",
    "F11",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyRefusal {
    NeedsModifier,
    /* By another shortcut of the list, or by something that cannot be changed. */
    Taken(Option<usize>),
}

fn hotkey_text(key: egui::Key, modifiers: egui::Modifiers) -> String {
    let mut text = String::new();
    for (held, name) in [
        (modifiers.ctrl, "Ctrl+"),
        (modifiers.alt, "Alt+"),
        (modifiers.shift, "Shift+"),
        (modifiers.command && !modifiers.ctrl, "Cmd+"),
    ] {
        if held {
            text.push_str(name);
        }
    }
    text.push_str(key.name());
    if matches!(
        key,
        egui::Key::ArrowUp | egui::Key::ArrowDown | egui::Key::ArrowLeft | egui::Key::ArrowRight
    ) {
        text.push_str(" Arrow");
    }
    text
}

fn refuse_hotkey(index: usize, binding: &str, values: &[String]) -> Option<HotkeyRefusal> {
    for (wanted, key) in combinations(binding) {
        let held = egui::Modifiers {
            command: wanted.ctrl || wanted.mac_cmd,
            ..wanted
        };
        let user_of = |other: usize| {
            let now = values.get(other).map_or(HOTKEYS[other].0, String::as_str);
            let keeps = FIXED_ELSEWHERE.contains(&other) || ALSO_FIXED_ELSEWHERE.contains(&other);
            hotkey_matches(now, key, held) || keeps && hotkey_matches(HOTKEYS[other].0, key, held)
        };
        if let Some(other) = (0..HOTKEYS.len()).find(|other| *other != index && user_of(*other)) {
            return Some(HotkeyRefusal::Taken(Some(other)));
        }
        let number = key.name().parse::<u8>().is_ok_and(|n| (1..=9).contains(&n));
        if TAKEN_KEYS
            .iter()
            .any(|taken| hotkey_matches(taken, key, held))
            || number && held.ctrl && !held.alt
        {
            return Some(HotkeyRefusal::Taken(None));
        }
        let is_function_key = key.name().len() > 1 && key.name().starts_with('F');
        if !(held.ctrl || held.alt || held.command || is_function_key) {
            return Some(HotkeyRefusal::NeedsModifier);
        }
    }
    None
}

const HOTKEY_GROUPS: &[(&str, &[usize])] = &[
    ("hotkey_group_application", &[0, 20, 25]),
    ("hotkey_group_tabs", &[2, 3, 4, 5, 18, 19, 23, 24]),
    ("hotkey_group_files_folders", &[1, 6, 9, 10, 15, 16, 21, 22]),
    ("hotkey_group_navigation", &[26, 7, 8, 11, 12, 13, 14, 17]),
];

fn choose_hotkey(settings: &mut SettingsWindow, index: usize, binding: String) -> bool {
    let default = HOTKEYS[index].0;
    let values = &mut settings.current_settings.hotkey_values;
    let is_default = binding == default || hotkey_is_part_of(&binding, default);
    let refusal = refuse_hotkey(index, &binding, values);
    settings.recording_hotkey = None;
    /* The key an action always had may be one that needs no Ctrl, such as Enter. */
    settings.refused_hotkey = refusal
        .filter(|refusal| !is_default || matches!(refusal, HotkeyRefusal::Taken(Some(_))))
        .map(|refusal| (index, binding.clone(), refusal));
    if settings.refused_hotkey.is_some() || values.get(index) == Some(&binding) {
        return false;
    }
    values[index] = if is_default {
        default.to_string()
    } else {
        binding
    };
    true
}

fn hotkey_is_part_of(binding: &str, whole: &str) -> bool {
    let whole = combinations(whole);
    let own = combinations(binding);
    !own.is_empty() && own.iter().all(|one| whole.contains(one))
}

fn is_modifier(key: egui::Key) -> bool {
    ["Shift", "Control", "Alt", "Super"]
        .iter()
        .any(|name| key.name().starts_with(name))
}

/* Runs before the page is drawn, so that Escape ends the recording and not the page. */
fn record_hotkey(ctx: &egui::Context, settings: &mut SettingsWindow) -> bool {
    let Some(index) = settings.recording_hotkey else {
        return false;
    };
    let mut pressed = None;
    let clicked = ctx.input_mut(|input| {
        let held = input.modifiers;
        input.events.retain(|event| {
            let key = match event {
                egui::Event::Key { key, modifiers, .. } => Some((*key, *modifiers)),
                egui::Event::Copy => Some((egui::Key::C, held)),
                egui::Event::Cut if held.shift && !held.command => Some((egui::Key::Delete, held)),
                egui::Event::Cut => Some((egui::Key::X, held)),
                egui::Event::Paste(_) => Some((egui::Key::V, held)),
                egui::Event::Text(_) => return false,
                _ => return true,
            };
            let is_release = matches!(event, egui::Event::Key { pressed: false, .. });
            if !is_release && pressed.is_none() {
                /* Holding Ctrl down is a key of its own; the one it is held for follows. */
                pressed = key.filter(|(key, _)| !is_modifier(*key));
            }
            is_release
        });
        input.pointer.any_pressed()
    });
    match pressed {
        Some((egui::Key::Escape, _)) => settings.recording_hotkey = None,
        Some((egui::Key::Backspace, held)) if held.is_none() => {
            return choose_hotkey(settings, index, HOTKEYS[index].0.to_string());
        }
        Some((key, held)) => return choose_hotkey(settings, index, hotkey_text(key, held)),
        None if clicked => settings.recording_hotkey = None,
        None => {}
    }
    false
}

fn draw_hotkeys_tab(
    ui: &mut egui::Ui,
    settings: &mut SettingsWindow,
    palette: &ThemePalette,
    i18n: &I18n,
) -> Option<SettingsAction> {
    const SHORTCUT_WIDTH: f32 = 190.0;
    let mut action = None;
    if page_button(ui, palette, &i18n.tr("hotkeys_reset"), false).clicked() {
        settings.show_reset_hotkeys_confirmation = true;
    }
    for (group, indices) in HOTKEY_GROUPS {
        ui.add_space(4.0);
        page_heading(ui, palette, &i18n.tr(group));
        page_card(ui, |ui| {
            for index in *indices {
                let (default, description, can_change) = HOTKEYS[*index];
                let own = settings
                    .current_settings
                    .hotkey_values
                    .get(*index)
                    .cloned()
                    .unwrap_or_else(|| default.to_string());
                let recording = settings.recording_hotkey == Some(*index);
                let refused = settings
                    .refused_hotkey
                    .as_ref()
                    .filter(|(refused, _, _)| refused == index)
                    .map(|(_, binding, refusal)| match refusal {
                        HotkeyRefusal::NeedsModifier => i18n.tr("hotkeys_needs_modifier"),
                        HotkeyRefusal::Taken(None) => {
                            format!("{} {binding}", i18n.tr("hotkeys_in_use"))
                        }
                        HotkeyRefusal::Taken(Some(other)) => format!(
                            "{} {binding} ({})",
                            i18n.tr("hotkeys_in_use"),
                            i18n.tr(HOTKEYS[*other].1)
                        ),
                    });
                let mut chosen = None;
                let room = SHORTCUT_WIDTH + 8.0 + ui.spacing().interact_size.y;
                let text = (i18n.tr(description), refused.unwrap_or_default());
                page_row(ui, palette, (&text.0, &text.1), room, |ui| {
                    let size = egui::vec2(SHORTCUT_WIDTH, ui.spacing().interact_size.y);
                    if !can_change {
                        ui.add_sized(
                            size,
                            egui::Label::new(RichText::new(default).color(palette.text_normal)),
                        );
                        return;
                    }
                    let label = if recording {
                        RichText::new(i18n.tr("hotkeys_press"))
                            .color(error_color(ui.visuals().dark_mode))
                    } else {
                        RichText::new(&own)
                    };
                    let mut button = egui::Button::new(label).truncate();
                    if recording {
                        let color = error_color(ui.visuals().dark_mode);
                        button = button.stroke(egui::Stroke::new(1.0, color));
                    }
                    let resp = ui
                        .add_sized(size, button)
                        .on_hover_text(i18n.tr("hotkeys_record"));
                    if resp.clicked() {
                        settings.recording_hotkey = Some(*index);
                        settings.refused_hotkey = None;
                    }
                    if own != default
                        && page_icon_button(
                            ui,
                            AppIcon::ArrowCounterClockwise.regular(),
                            &i18n.tr("reset"),
                        )
                        .clicked()
                    {
                        chosen = Some(default.to_string());
                    }
                });
                if let Some(binding) = chosen
                    && choose_hotkey(settings, *index, binding)
                {
                    action = Some(SettingsAction::ApplySettings);
                }
            }
        });
    }
    action
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            folder_scanning_enabled: true,
            show_hidden_files_folders: true,
            show_item_viewer_icons: true,
            windows_context_menu_enabled: false,
            extra_actions_bar: false,
            start_path: Some(PathBuf::from(MY_PC_PATH)),
            window_size_mode: WindowSizeMode::default(),
            pinned_tabs: Vec::new(),
            remember_open_tabs: false,
            unremembered_tabs: Vec::new(),
            remembered_active_tab: None,
            time_format_24h: false,
            date_style: DateStyle::default(),
            sort_column: SortColumn::Name,
            sort_ascending: true,
            language: "en-US".to_string(),
            item_viewer_file_column_order: vec![
                ItemViewerHeaderColumn::Type,
                ItemViewerHeaderColumn::Size,
                ItemViewerHeaderColumn::Tags,
                ItemViewerHeaderColumn::Modified,
                ItemViewerHeaderColumn::Created,
            ],
            item_viewer_drive_column_order: vec![
                ItemViewerHeaderColumn::Type,
                ItemViewerHeaderColumn::Size,
                ItemViewerHeaderColumn::Usage,
            ],
            recycle_bin_column_order: vec![
                ItemViewerHeaderColumn::OriginalDirectory,
                ItemViewerHeaderColumn::Type,
                ItemViewerHeaderColumn::Size,
                ItemViewerHeaderColumn::Deleted,
                ItemViewerHeaderColumn::Created,
            ],
            item_viewer_file_column_sizes: default_item_viewer_file_column_size(),
            item_viewer_drive_column_sizes: default_item_viewer_drive_column_size(),
            recycle_bin_column_sizes: default_recycle_bin_column_size(),
            directory_settings: vec![],
            hotkey_values: default_hotkey_values(),
        }
    }
}

const DEFAULT_FILE_COLUMNS: [ItemViewerHeaderColumn; 5] = [
    ItemViewerHeaderColumn::Type,
    ItemViewerHeaderColumn::Size,
    ItemViewerHeaderColumn::Tags,
    ItemViewerHeaderColumn::Modified,
    ItemViewerHeaderColumn::Created,
];

fn set_default_file_column_visible(
    order: &mut Vec<ItemViewerHeaderColumn>,
    column: ItemViewerHeaderColumn,
    visible: bool,
) {
    if visible {
        if order.contains(&column) {
            return;
        }

        let default_index = DEFAULT_FILE_COLUMNS
            .iter()
            .position(|candidate| *candidate == column)
            .unwrap_or(order.len());
        let insert_index = order
            .iter()
            .filter_map(|existing| DEFAULT_FILE_COLUMNS.iter().position(|c| c == existing))
            .filter(|index| *index < default_index)
            .count();
        order.insert(insert_index, column);
    } else {
        order.retain(|existing| *existing != column);
    }
}

fn file_column_label(i18n: &I18n, column: ItemViewerHeaderColumn) -> String {
    match column {
        ItemViewerHeaderColumn::Name => i18n.tr("explorer_cols_name"),
        ItemViewerHeaderColumn::Type => i18n.tr("explorer_cols_type"),
        ItemViewerHeaderColumn::Size => i18n.tr("explorer_cols_size"),
        ItemViewerHeaderColumn::Tags => i18n.tr("explorer_cols_tags"),
        ItemViewerHeaderColumn::Modified => i18n.tr("explorer_cols_modified"),
        ItemViewerHeaderColumn::Created => i18n.tr("explorer_cols_created"),
        _ => String::new(),
    }
}

fn draw_view_defaults_tab(
    ui: &mut egui::Ui,
    settings: &mut SettingsWindow,
    palette: &ThemePalette,
    i18n: &I18n,
) -> Option<SettingsAction> {
    let current = &mut settings.current_settings;
    let mut changed = false;
    page_heading(ui, palette, &i18n.tr("settings_view_defaults_columns"));
    page_card(ui, |ui| {
        for column in DEFAULT_FILE_COLUMNS {
            let order = &mut current.item_viewer_file_column_order;
            let mut visible = order.contains(&column);
            let label = file_column_label(i18n, column);
            if page_toggle(ui, palette, (&label, ""), &mut visible) {
                set_default_file_column_visible(order, column, visible);
                changed = true;
            }
        }
    });
    ui.add_space(4.0);
    page_heading(ui, palette, &i18n.tr("settings_default_column_width"));
    let widths = &mut current.item_viewer_file_column_sizes;
    let defaults = default_item_viewer_file_column_size();
    if widths.len() != defaults.len() {
        *widths = defaults;
    }
    page_card(ui, |ui| {
        let columns = std::iter::once(ItemViewerHeaderColumn::Name).chain(DEFAULT_FILE_COLUMNS);
        for (width, column) in widths.iter_mut().zip(columns) {
            let label = file_column_label(i18n, column);
            let new = page_row(ui, palette, (&label, ""), NUMBER_WIDTH, |ui| {
                page_number(ui, &label, *width, 20.0..=1000.0, 1.0)
            });
            if let Some(new) = new {
                *width = new;
                changed = true;
            }
        }
    });
    ui.add_space(4.0);
    page_card(ui, |ui| {
        let clear = i18n.tr("reset");
        let text = (
            i18n.tr("settings_clear_directory_cache"),
            i18n.tr("settings_directory_cache_detail"),
        );
        let room = button_width(ui, palette, &clear);
        page_row(ui, palette, (&text.0, &text.1), room, |ui| {
            if page_button(ui, palette, &clear, false).clicked() {
                settings.show_clear_directory_cache_confirmation = true;
            }
        });
    });
    changed.then_some(SettingsAction::ApplySettings)
}

/* Changes a setting of the desktop, not one of SExplorer's own. */
#[cfg(not(windows))]
fn draw_folder_app_setting(
    ui: &mut egui::Ui,
    settings: &mut SettingsWindow,
    palette: &ThemePalette,
    i18n: &I18n,
) {
    use crate::core::default_app;
    let mut is_on = *settings
        .is_folder_app
        .get_or_insert_with(default_app::is_on);
    let text = (
        i18n.tr("settings_folder_app"),
        i18n.tr("tooltip_settings_folder_app"),
    );
    if !page_toggle(ui, palette, (&text.0, &text.1), &mut is_on) {
        return;
    }
    if is_on {
        let turned_on = std::env::current_exe().and_then(|exe| default_app::turn_on(&exe));
        if let Err(err) = turned_on {
            crate::core::file_dialogs::tell(
                &i18n.tr("settings_folder_app_failed"),
                err.to_string(),
            );
        }
    } else {
        default_app::turn_off();
    }
    settings.is_folder_app = Some(default_app::is_on());
}

fn draw_general_tab(
    ui: &mut egui::Ui,
    settings: &mut SettingsWindow,
    palette: &ThemePalette,
    i18n: &mut I18n,
) -> Option<SettingsAction> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        for (label, chosen) in [
            ("theme", SettingsAction::CustomizeTheme),
            ("check_for_updates", SettingsAction::CheckForUpdates),
            ("about", SettingsAction::ShowAbout),
        ] {
            if page_button(ui, palette, &i18n.tr(label), false).clicked() {
                action = Some(chosen);
            }
        }
    });
    page_card(ui, |ui| {
        let current = &mut settings.current_settings;
        /* Each in its own words, so that it is found from any other. */
        let languages = [
            ("en-US", "English"),
            ("ja-JP", "日本語"),
            ("id-ID", "Bahasa Indonesia"),
            ("zh-CN", "中文（简体）"),
            ("zh-TW", "中文（繁體）"),
            ("zh-HK", "中文（繁體，香港）"),
        ]
        .map(|(code, name)| (code.to_string(), name.to_string()));
        let label = i18n.tr("language");
        let language = page_row(ui, palette, (&label, ""), CHOICE_WIDTH, |ui| {
            page_choice(ui, "language", &current.language, &languages)
        });
        if let Some(language) = language {
            i18n.set_locale(&language);
            current.language = language;
            action = Some(SettingsAction::ApplySettings);
        }
        let turned = |ui: &mut egui::Ui, label: &str, detail: &str, on: &mut bool| {
            let detail = if detail.is_empty() {
                String::new()
            } else {
                i18n.tr(detail)
            };
            page_toggle(ui, palette, (&i18n.tr(label), &detail), on)
        };
        let mut changed = turned(
            ui,
            "settings_directoryscanning",
            "tooltip_settings_directoryscanning",
            &mut current.folder_scanning_enabled,
        );
        changed |= turned(
            ui,
            "settings_show_hidden_files_folders",
            "tooltip_settings_show_hidden_files_folders",
            &mut current.show_hidden_files_folders,
        );
        if turned(
            ui,
            "settings_remember_open_tabs",
            "tooltip_settings_remember_open_tabs",
            &mut current.remember_open_tabs,
        ) {
            changed = true;
            if current.remember_open_tabs {
                /* It counts for all tabs, also for those left out one by one before. */
                current.unremembered_tabs.clear();
            }
        }
        changed |= turned(
            ui,
            "settings_show_item_viewer_file_icons",
            "",
            &mut current.show_item_viewer_icons,
        );
        #[cfg(windows)]
        {
            changed |= turned(
                ui,
                "settings_contextmenu_enable",
                "tooltip_settings_contextmenu",
                &mut current.windows_context_menu_enabled,
            );
        }
        if changed {
            action = Some(SettingsAction::ApplySettings);
        }
        let mut full_path = xs::full_path_shown();
        if turned(
            ui,
            "settings_full_path",
            "tooltip_settings_full_path",
            &mut full_path,
        ) {
            xs::set_full_path_shown(full_path);
            action = Some(SettingsAction::SaveViewOptions);
        }
        #[cfg(not(windows))]
        draw_folder_app_setting(ui, settings, palette, i18n);
    });
    page_card(ui, |ui| {
        let current = &mut settings.current_settings;
        let styles = [
            (DateStyle::Iso, i18n.tr("settings_datestyle_iso")),
            (DateStyle::UsShort, i18n.tr("settings_datestyle_us_short")),
            (DateStyle::Long, i18n.tr("settings_datestyle_long")),
        ];
        let text = (
            i18n.tr("settings_datestyle"),
            i18n.tr("tooltip_settings_datestyle"),
        );
        let style = page_row(ui, palette, (&text.0, &text.1), CHOICE_WIDTH, |ui| {
            page_choice(ui, "date_style", &current.date_style, &styles)
        });
        if let Some(style) = style {
            current.date_style = style;
            action = Some(SettingsAction::ApplySettings);
        }
        let text = (
            i18n.tr("settings_timeformat_24h"),
            i18n.tr("tooltip_settings_timeformat"),
        );
        if page_toggle(
            ui,
            palette,
            (&text.0, &text.1),
            &mut current.time_format_24h,
        ) {
            action = Some(SettingsAction::ApplySettings);
        }
    });
    page_card(ui, |ui| {
        let folder = draw_start_folder(ui, settings, palette, i18n);
        let size = draw_window_size(ui, settings, palette, i18n);
        if let Some(done) = folder.or(size) {
            action = Some(done);
        }
    });
    page_card(ui, |ui| {
        let reset = i18n.tr("reset");
        let room = button_width(ui, palette, &reset);
        for (label, detail, asked) in [
            (
                "settings_favorites_reset",
                "tooltip_settings_favorites_reset",
                &mut settings.show_reset_favorites_confirmation,
            ),
            (
                "settings_reset_confirm",
                "settings_reset_detail",
                &mut settings.show_reset_confirmation,
            ),
        ] {
            let text = (i18n.tr(label), i18n.tr(detail));
            page_row(ui, palette, (&text.0, &text.1), room, |ui| {
                *asked |= page_button(ui, palette, &reset, false).clicked();
            });
        }
    });
    action
}

fn button_width(ui: &egui::Ui, palette: &ThemePalette, label: &str) -> f32 {
    let font = egui::FontId::proportional(palette.text_size);
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, palette.text_normal);
    (text.size().x + 2.0 * ui.spacing().button_padding.x + 2.0).ceil()
}

fn draw_start_folder(
    ui: &mut egui::Ui,
    settings: &mut SettingsWindow,
    palette: &ThemePalette,
    i18n: &I18n,
) -> Option<SettingsAction> {
    let current = settings
        .current_settings
        .start_path
        .as_ref()
        .filter(|path| path.as_os_str() != MY_PC_PATH)
        .map(|path| path.to_string_lossy().into_owned());
    let text = (
        i18n.tr("settings_startpath"),
        current
            .clone()
            .unwrap_or_else(|| i18n.tr("settings_startpath_default")),
    );
    let mut chosen = None;
    let room = 2.0 * ui.spacing().interact_size.y + 8.0;
    page_row(ui, palette, (&text.0, &text.1), room, |ui| {
        let choose = i18n.tr("settings_startpath_choose_hover");
        if page_icon_button(ui, AppIcon::FolderOpen.regular(), &choose).clicked()
            && settings.folder_choice.is_none()
        {
            /* The system's dialog blocks whoever opens it, which must not be this window. */
            let (sender, receiver) = std::sync::mpsc::channel();
            let ctx = ui.ctx().clone();
            let from = current.clone();
            std::thread::spawn(move || {
                let mut dialog = rfd::FileDialog::new();
                if let Some(from) = from {
                    dialog = dialog.set_directory(from);
                }
                let _ = sender.send(dialog.pick_folder());
                ctx.request_repaint();
            });
            settings.folder_choice = Some(receiver);
        }
        let reset = i18n.tr("settings_startpath_reset_hover");
        if current.is_some()
            && page_icon_button(ui, AppIcon::ArrowCounterClockwise.regular(), &reset).clicked()
        {
            chosen = Some(PathBuf::from(MY_PC_PATH));
        }
    });
    if let Some(choice) = &settings.folder_choice {
        match choice.try_recv() {
            Ok(path) => {
                chosen = path.or(chosen);
                settings.folder_choice = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => settings.folder_choice = None,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }
    chosen.map(|path| {
        settings.current_settings.start_path = Some(path);
        SettingsAction::ApplySettings
    })
}

fn draw_window_size(
    ui: &mut egui::Ui,
    settings: &mut SettingsWindow,
    palette: &ThemePalette,
    i18n: &I18n,
) -> Option<SettingsAction> {
    let mode = &mut settings.current_settings.window_size_mode;
    let before = mode.clone();
    let is_full = matches!(mode, WindowSizeMode::FullScreen);
    let modes = [
        (false, i18n.tr("settings_windowsize_custom")),
        (true, i18n.tr("settings_windowsize_fullscreen")),
    ];
    let text = (
        i18n.tr("settings_windowsize"),
        i18n.tr("tooltip_settings_windowsize"),
    );
    let room = CHOICE_WIDTH + ui.spacing().interact_size.y + 8.0;
    page_row(ui, palette, (&text.0, &text.1), room, |ui| {
        let size = egui::vec2(CHOICE_WIDTH, ui.available_height());
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        let full = ui
            .allocate_ui_with_layout(size, layout, |ui| {
                page_choice(ui, "window_size", &is_full, &modes)
            })
            .inner;
        match full {
            Some(true) => *mode = WindowSizeMode::FullScreen,
            Some(false) => {
                *mode = WindowSizeMode::Custom {
                    width: 1200.0,
                    height: 800.0,
                }
            }
            None => {}
        }
        let reset = i18n.tr("settings_windowsize_reset_hover");
        if *mode != WindowSizeMode::default()
            && page_icon_button(ui, AppIcon::ArrowCounterClockwise.regular(), &reset).clicked()
        {
            *mode = WindowSizeMode::default();
        }
    });
    if let WindowSizeMode::Custom { width, height } = mode {
        for (key, value, range) in [
            ("settings_windowsize_width", width, 800.0..=4000.0),
            ("settings_windowsize_height", height, 600.0..=3000.0),
        ] {
            let label = i18n.tr(key);
            let new = page_row(ui, palette, (&label, ""), NUMBER_WIDTH, |ui| {
                page_number(ui, key, *value, range, 1.0)
            });
            if let Some(new) = new {
                *value = new;
            }
        }
    }
    (*mode != before).then_some(SettingsAction::ApplySettings)
}

type Question = (&'static str, [&'static str; 2]);

fn draw_confirmation(
    ctx: &egui::Context,
    palette: &ThemePalette,
    i18n: &I18n,
    (title, lines): Question,
) -> Option<bool> {
    let mut answer = None;
    let title = i18n.tr(title);
    let frame = ("settings_question", 380.0, None);
    let closed = show_page(ctx, palette, &title, frame, |ui| {
        for line in lines {
            page_text(ui, palette, &i18n.tr(line));
        }
        ui.add_space(8.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            if page_button(ui, palette, &i18n.tr("cancel"), false).clicked() {
                answer = Some(false);
            }
            if page_button(ui, palette, &i18n.tr("reset"), true).clicked() {
                answer = Some(true);
            }
        });
    });
    answer.or(closed.then_some(false))
}

fn draw_questions(
    ctx: &egui::Context,
    settings: &mut SettingsWindow,
    palette: &ThemePalette,
    i18n: &I18n,
) -> Option<SettingsAction> {
    let questions: [(&mut bool, Question, SettingsAction); 4] = [
        (
            &mut settings.show_reset_favorites_confirmation,
            (
                "settings_favorites_reset_confirm",
                [
                    "settings_favorite_reset_confirm_label1",
                    "settings_favorite_reset_confirm_label2",
                ],
            ),
            SettingsAction::ResetFavourites,
        ),
        (
            &mut settings.show_reset_confirmation,
            (
                "settings_reset_confirm",
                [
                    "settings_reset_confirm_label1",
                    "settings_reset_confirm_label2",
                ],
            ),
            SettingsAction::ResetToDefaults,
        ),
        (
            &mut settings.show_reset_hotkeys_confirmation,
            (
                "hotkeys_reset_confirm",
                [
                    "hotkeys_reset_confirm_label1",
                    "hotkeys_reset_confirm_label2",
                ],
            ),
            SettingsAction::ApplySettings,
        ),
        (
            &mut settings.show_clear_directory_cache_confirmation,
            (
                "settings_clear_directory_cache_confirm",
                [
                    "settings_clear_directory_cache_confirm_label1",
                    "settings_clear_directory_cache_confirm_label2",
                ],
            ),
            SettingsAction::ClearDirectoryCache,
        ),
    ];
    let mut action = None;
    for (asked, question, consequence) in questions {
        if !*asked {
            continue;
        }
        if let Some(sure) = draw_confirmation(ctx, palette, i18n, question) {
            *asked = false;
            if sure {
                if matches!(consequence, SettingsAction::ApplySettings) {
                    settings.current_settings.hotkey_values = default_hotkey_values();
                    settings.refused_hotkey = None;
                }
                action = Some(consequence);
            }
        }
    }
    action
}

pub fn draw_settings_window(
    ctx: &egui::Context,
    settings: &mut SettingsWindow,
    i18n: &mut I18n,
    palette: &ThemePalette,
) -> Option<SettingsAction> {
    if !settings.open {
        return None;
    }
    let values = &mut settings.current_settings.hotkey_values;
    if values.len() != HOTKEYS.len() {
        *values = complete_hotkey_values(std::mem::take(values));
    }
    let mut action = record_hotkey(ctx, settings).then_some(SettingsAction::ApplySettings);
    let title = i18n.tr("settings");
    let frame = ("settings_page", 640.0, Some(600.0));
    let closed = show_page(ctx, palette, &title, frame, |ui| {
        let tabs = [
            (SettingsTab::General, i18n.tr("settings_tab_general")),
            (
                SettingsTab::ViewDefaults,
                i18n.tr("settings_tab_view_defaults"),
            ),
            (SettingsTab::Hotkeys, i18n.tr("settings_tab_hotkeys")),
        ];
        if let Some(tab) = page_tabs(ui, palette, settings.selected_tab, &tabs) {
            settings.selected_tab = tab;
            settings.recording_hotkey = None;
            settings.refused_hotkey = None;
        }
        let tab = settings.selected_tab;
        page_scroll(ui, tab, |ui| {
            let done = match tab {
                SettingsTab::General => draw_general_tab(ui, settings, palette, i18n),
                SettingsTab::ViewDefaults => draw_view_defaults_tab(ui, settings, palette, i18n),
                SettingsTab::Hotkeys => draw_hotkeys_tab(ui, settings, palette, i18n),
            };
            if done.is_some() {
                action = done;
            }
        });
    });
    if let Some(answered) = draw_questions(ctx, settings, palette, i18n) {
        action = Some(answered);
    }
    if closed {
        settings.close();
    }
    action
}

#[cfg(test)]
#[path = "../../../tests/unit/settings.rs"]
mod tests;
