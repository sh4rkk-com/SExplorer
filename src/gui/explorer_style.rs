/* SExplorer: the Windows 11 File Explorer look.

Every size and color here was measured from a real Explorer window
(Windows 11, 100% scale, compact view) so the two can sit side by side.
Dark values are pixel samples; light values follow the same structure. */

use crate::gui::theme::{OwnLook, contrast, own_look, own_look_in_use, readable_on};
use eframe::egui::{self, Color32, FontFamily, FontId};

// ---- Layout (logical pixels at 100% scale) ----
/* Title bar / tab strip. */
pub const TAB_STRIP_HEIGHT: f32 = 40.0;
/* Back / forward / up / refresh + address bar + search box. */
pub const NAV_ROW_HEIGHT: f32 = 48.0;
/* "New", cut/copy/paste/rename/share/delete, Sort, View, "...", Preview. */
pub const COMMAND_BAR_HEIGHT: f32 = 48.0;
/* Status bar at the bottom ("13 items"), and the view buttons in it: they keep clear of the
window's edge. */
pub const STATUS_BAR_HEIGHT: f32 = 24.0;
pub const VIEW_TOGGLE_SIZE: f32 = 20.0;
pub const VIEW_TOGGLE_GAP: f32 = 2.0;
/* Icon-only buttons of the navigation row and command bar, and their hover square. */
pub const ICON_BUTTON: egui::Vec2 = egui::Vec2::splat(36.0);
/* Address bar and search box height and corner radius. */
pub const INPUT_HEIGHT: f32 = 32.0;
pub const INPUT_RADIUS: u8 = 4;
/* Square nav buttons (back, forward, up, refresh). */
pub const NAV_BUTTON_SIZE: f32 = 40.0;
/* Navigation pane width in a fresh Windows, used until Explorer has saved its own. */
pub const NAV_PANE_WIDTH: f32 = 160.0;
/* The line above the Settings row below the navigation pane, and the room around it. */
pub const NAV_FOOTER_GAP: f32 = 4.0;
/* Width of the scrollbar strip the navigation pane gets when its rows do not fit. */
pub const NAV_SCROLLBAR_WIDTH: f32 = 17.0;
/* From the 16 px icon of a navigation pane row to its label, Settings included. */
pub const NAV_LABEL_GAP: f32 = 4.0;

/* Every menu of the chrome has rows of one height on one grid: the middle of the icon (or
the mark of the current choice), then the label. A menu with both marks and icons gives the
marks a column of their own. */
pub const MENU_ROW_HEIGHT: f32 = 32.0;
pub const MENU_ICON_X: f32 = 18.0;
pub const MENU_LABEL_GAP: f32 = 22.0;
pub const MENU_MARK_COLUMN: f32 = 20.0;
/* What stays free above and below a menu that is as tall as the window. */
pub const MENU_WINDOW_MARGIN: f32 = 8.0;

/* Everything that differs between Explorer's normal and compact view, measured on
Windows 11 at 100% scaling. */
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Density {
    pub details_row: f32,
    pub name_header_inset: f32,
    pub nav_row: f32,
    pub nav_top: f32,
    pub nav_divider_line: f32,
    pub nav_icon_x: f32,
    pub nav_chevron_x: f32,
    pub nav_indent: f32,
    pub nav_chevrons_always: bool,
    pub recent_row: f32,
    pub recent_first_row: f32,
    pub recent_icon: f32,
    pub recent_icon_x: f32,
    pub recent_text_x: f32,
    pub recent_two_lines: bool,
}

pub const DENSITY_COMPACT: Density = Density {
    details_row: 21.0,
    name_header_inset: 0.0,
    nav_row: 24.0,
    nav_top: 3.0,
    nav_divider_line: 13.5,
    nav_icon_x: 28.0,
    nav_chevron_x: 13.0,
    nav_indent: 8.0,
    nav_chevrons_always: false,
    recent_row: 36.0,
    recent_first_row: 99.5,
    recent_icon: 24.0,
    recent_icon_x: 91.5,
    recent_text_x: 116.0,
    recent_two_lines: false,
};

pub const DENSITY_NORMAL: Density = Density {
    details_row: 28.0,
    name_header_inset: 13.0,
    nav_row: 32.0,
    nav_top: 5.0,
    nav_divider_line: 17.5,
    nav_icon_x: 36.0,
    nav_chevron_x: 17.0,
    nav_indent: 8.0,
    nav_chevrons_always: true,
    recent_row: 44.0,
    recent_first_row: 103.5,
    recent_icon: 32.0,
    recent_icon_x: 96.0,
    recent_text_x: 124.0,
    recent_two_lines: true,
};

pub fn density() -> Density {
    density_with(density_for(compact_view()), &own_look_in_use())
}

/* Larger letters and icons need higher rows. */
fn density_with(mut density: Density, look: &OwnLook) -> Density {
    let letters = look
        .text_size
        .map_or(0.0, |size| (1.34 * (size - TEXT_SIZE)).max(0.0));
    density.details_row = (density.details_row + letters + look.more_row_height).round();
    density.nav_row = (density.nav_row + letters + look.more_sidebar_spacing)
        .max(nav_icon_size(look) + 4.0)
        .round();
    density
}

pub fn nav_icon_size(look: &OwnLook) -> f32 {
    look.sidebar_icon_size.unwrap_or(ICON_SIZE)
}

/* Around the open tab, but not between it and the navigation row it belongs to. */
pub fn paint_tab_outline(painter: &egui::Painter, tab: egui::Rect) {
    let Some(color) = own_look_in_use().tab_outline else {
        return;
    };
    let radius = f32::from(TAB_RADIUS);
    let tab = tab.shrink(0.5);
    let arc = |x: f32, from: f32| {
        (0..=6).map(move |step| {
            let angle = from + step as f32 / 6.0 * std::f32::consts::FRAC_PI_2;
            egui::pos2(x, tab.top() + radius) + radius * egui::Vec2::angled(angle)
        })
    };
    let mut line = vec![tab.left_bottom()];
    line.extend(arc(tab.left() + radius, std::f32::consts::PI));
    line.extend(arc(tab.right() - radius, 1.5 * std::f32::consts::PI));
    line.push(tab.right_bottom());
    painter.add(egui::Shape::line(line, egui::Stroke::new(1.0, color)));
}

pub fn tab_icon_size(look: &OwnLook) -> f32 {
    look.tab_icon_size
        .unwrap_or(ICON_SIZE)
        .min(TAB_HEIGHT - 10.0)
}

pub fn density_for(compact: bool) -> Density {
    if compact {
        DENSITY_COMPACT
    } else {
        DENSITY_NORMAL
    }
}

/* Explorer hides item check boxes by default. */
pub const SHOW_CHECKBOX_COLUMN: bool = false;
/* The navigation row's search box replaces Eden's type-to-filter popup;
typing in the list does Explorer's type-ahead selection instead. */
pub const EXPLORER_SEARCH_BOX: bool = true;
/* Group-by header rows (Today, Yesterday, ...) in every list view. */
pub const GROUP_HEADER_HEIGHT: f32 = 32.0;
/* Explorer leaves less room above the first group, right under the column header. */
pub const FIRST_GROUP_HEADER_TRIM: f32 = 4.0;
pub const GROUP_HEADER_TEXT_SIZE: f32 = 14.5;
pub const GROUP_HEADER_BAND_HEIGHT: f32 = 24.0;
/* Left margin between the navigation pane and the file list. */
pub const LIST_LEFT_MARGIN: f32 = 11.0;
/* The details and preview panes: narrowest, and as first opened. */
pub const SIDE_PANE_WIDTH: (f32, f32) = (220.0, 302.0);
/* The drag-to-select box: Windows' own highlight blue, the same in light and dark. */
pub const BOX_SELECT_COLORS: (Color32, Color32) = (
    Color32::from_rgba_premultiplied(0x00, 0x27, 0x46, 0x53),
    Color32::from_rgb(0x00, 0x78, 0xD7),
);

static COMPACT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(2);

/* Compact view as last chosen here, or Explorer's own setting (Advanced\UseCompactMode). */
pub fn compact_view() -> bool {
    use std::sync::atomic::Ordering;
    match COMPACT.load(Ordering::Relaxed) {
        0 => false,
        1 => true,
        _ => {
            let v = crate::core::indexer::load_view_options()
                .map(|options| options.compact)
                .or_else(|| read_explorer_dword("UseCompactMode").map(|v| v != 0))
                .unwrap_or(false);
            COMPACT.store(v as u8, Ordering::Relaxed);
            v
        }
    }
}

static FOCUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_window_focused(on: bool) {
    FOCUSED.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn window_focused() -> bool {
    FOCUSED.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_compact_view(on: bool) {
    COMPACT.store(on as u8, std::sync::atomic::Ordering::Relaxed);
}

static FULL_PATH: std::sync::LazyLock<std::sync::atomic::AtomicBool> =
    std::sync::LazyLock::new(|| {
        crate::core::indexer::load_view_options()
            .is_some_and(|options| options.full_path)
            .into()
    });

/* Whether the address bar always spells out the whole path. */
pub fn full_path_shown() -> bool {
    FULL_PATH.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_full_path_shown(on: bool) {
    FULL_PATH.store(on, std::sync::atomic::Ordering::Relaxed);
}

/* Explorer keeps its navigation pane width as the first DWORD of PageSpaceControlSizer. */
pub fn nav_pane_width_from(sizer: &[u8]) -> Option<f32> {
    let width = u32::from_le_bytes(sizer.get(..4)?.try_into().ok()?);
    (80..=1000).contains(&width).then_some(width as f32)
}

/* Reads a DWORD from HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced. */
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn read_explorer_dword(name: &str) -> Option<u32> {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        use windows::core::{HSTRING, w};
        let mut value: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size),
        );
        if status.is_ok() { Some(value) } else { None }
    }
    #[cfg(not(windows))]
    None
}
/* Details view column header height. */
pub const HEADER_HEIGHT: f32 = 30.0;
/* Caption buttons (minimize / maximize / close). */
pub const CAPTION_BUTTON_WIDTH: f32 = 46.0;
/* Tabs. */
pub const TAB_HEIGHT: f32 = 32.0;
pub const TAB_TOP: f32 = 8.0;
/* The line that icon, title and close button of every tab and the "+" are centred on. */
pub const TAB_CENTER_Y: f32 = TAB_TOP + TAB_HEIGHT * 0.5;
/* Height of the fill under the pointer of a resting tab and of the "+". */
pub const TAB_PILL_HEIGHT: f32 = 28.0;
pub const TAB_STRIP_LEFT: f32 = 8.0;
/* How far a dragged tab leaves the strip before it becomes a window of its own. */
pub const TAB_PULL_DISTANCE: f32 = 12.0;
pub const TAB_MAX_WIDTH: f32 = 238.0;
pub const TAB_MIN_WIDTH: f32 = 60.0;
pub const TAB_RADIUS: u8 = 8;

// ---- Text ----
/* Explorer draws its chrome and lists in Segoe UI Variable / Segoe UI 9pt. */
pub const TEXT_SIZE: f32 = 12.0;
/* Segoe Fluent Icons glyph size for toolbar buttons. */
pub const ICON_SIZE: f32 = 16.0;

/* The blue sheets Explorer shows for several selected items: top left, bottom right. */
pub const SHEET_COLORS: (Color32, Color32) = (
    Color32::from_rgb(0x54, 0xE8, 0xFF),
    Color32::from_rgb(0x15, 0x8C, 0xDE),
);

pub fn text_font() -> FontId {
    let size = own_look_in_use().text_size.unwrap_or(TEXT_SIZE);
    FontId::new(size, FontFamily::Proportional)
}

pub fn tooltip_text(text: impl Into<String>) -> egui::RichText {
    let size = own_look_in_use().tooltip_text_size.unwrap_or(TEXT_SIZE);
    egui::RichText::new(text).size(size)
}

/* The address bar and search box use a larger size than the rest of the chrome:
measured on Explorer, their cap height is 11 px against 9 px elsewhere. */
pub const ADDRESS_TEXT_SIZE: f32 = 14.0;

pub fn address_font() -> FontId {
    FontId::new(ADDRESS_TEXT_SIZE, FontFamily::Proportional)
}

/* Font family name under which Segoe Fluent Icons is registered (if present). */
pub const FLUENT_FAMILY: &str = "fluent_icons";

pub fn fluent_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FLUENT_FAMILY.into()))
}

const SEMIBOLD_FAMILY: &str = "semibold";

/* A new font set is bound from the next frame on; until then the regular face serves. */
pub fn semibold_family(ctx: &egui::Context) -> FontFamily {
    let family = FontFamily::Name(SEMIBOLD_FAMILY.into());
    if ctx.fonts(|fonts| fonts.families().contains(&family)) {
        family
    } else {
        FontFamily::Proportional
    }
}

pub fn register_semibold(fonts: &mut egui::FontDefinitions) {
    let mut faces = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(bytes) = crate::core::utils::fonts::semibold_font() {
        fonts.font_data.insert(
            SEMIBOLD_FAMILY.to_string(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        faces.insert(0, SEMIBOLD_FAMILY.to_string());
    }
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD_FAMILY.into()), faces);
}

/* Segoe Fluent Icons code points used by Explorer's chrome. */
pub mod glyph {
    pub const BACK: char = '\u{E72B}';
    pub const FORWARD: char = '\u{E72A}';
    pub const UP: char = '\u{E74A}';
    pub const REFRESH: char = '\u{E72C}';
    pub const CHEVRON_RIGHT: char = '\u{E76C}';
    pub const CHEVRON_DOWN: char = '\u{E70D}';
    pub const CHEVRON_RIGHT_SMALL: char = '\u{E970}';
    pub const CHEVRON_DOWN_SMALL: char = '\u{E96E}';
    pub const SEARCH: char = '\u{E721}';
    pub const SETTINGS: char = '\u{E713}';
    pub const ADD: char = '\u{E710}';
    pub const NEW: char = '\u{ECC8}'; // circled plus ("New")
    pub const CUT: char = '\u{E8C6}';
    pub const COPY: char = '\u{E8C8}';
    pub const PASTE: char = '\u{E77F}';
    pub const RENAME: char = '\u{E8AC}';
    pub const SHARE: char = '\u{E72D}';
    pub const DELETE: char = '\u{E74D}';
    pub const SORT: char = '\u{E8CB}';
    pub const VIEW: char = '\u{E8FD}'; // bulleted list

    /* Not a font glyph: the command bar draws Explorer's four-line View icon for it. */
    pub const VIEW_LINES: char = '\u{F0000}';
    pub const EXTRACT_ALL: char = '\u{E8DE}';
    pub const SET_BACKGROUND: char = '\u{E91B}';
    pub const ROTATE_LEFT: char = '\u{E7A7}';
    pub const ROTATE_RIGHT: char = '\u{E7A6}';
    pub const RESTORE_ITEMS: char = '\u{E777}';
    pub const MORE: char = '\u{E712}';
    pub const PREVIEW: char = '\u{E90D}';
    /* Not a font glyph: the preview pane's icon with lines of text in the pane. */
    pub const DETAILS_PANE: char = '\u{F0001}';
    pub const WRENCH: char = '\u{E90F}';
    pub const INFO_FILLED: char = '\u{F167}';
    pub const CLOSE: char = '\u{E8BB}';
    pub const MINIMIZE: char = '\u{E921}';
    pub const MAXIMIZE: char = '\u{E922}';
    pub const RESTORE: char = '\u{E923}';
    pub const PIN: char = '\u{E841}';
    pub const PIN_OUTLINE: char = '\u{E840}';
    pub const SORT_UP: char = '\u{E70E}';
    pub const SORT_DOWN: char = '\u{E70D}';
    pub const VIEW_TILES: char = '\u{ECA5}';
    pub const FILTER: char = '\u{E71C}';
    pub const CHECK: char = '\u{E73E}';
    pub const FOLDER_NEW: char = '\u{E8F4}';
    pub const TERMINAL: char = '\u{E756}';
    pub const PROPERTIES: char = '\u{E946}';
    pub const OPEN: char = '\u{E8E5}';
    pub const NEW_TAB: char = '\u{EC6C}';
    pub const SPLIT: char = '\u{E89F}';
    pub const FOLDER_OPEN: char = '\u{E838}';
    pub const OPEN_WITH: char = '\u{E7AC}';
    pub const TAG: char = '\u{E8EC}';
    pub const COPY_PATH: char = '\u{E62F}';
    pub const MORE_OPTIONS: char = '\u{E7C3}';
}

// ---- Colors ----
/* The two view buttons at the right end of the status bar. */
#[derive(Clone, Copy, Debug)]
pub struct ViewToggleColors {
    pub selected_fill: Color32,
    pub selected_border: Color32,
    pub hover_border: Color32,
    /* The tile behind the icon in the dark theme: selected, not selected. */
    pub tile: Option<[Color32; 2]>,
    pub line: Color32,
    pub picture: Color32,
}

#[derive(Clone, Copy, Debug)]
pub struct ExplorerColors {
    pub view_toggle: ViewToggleColors,
    /* Title bar / tab strip behind inactive tabs. */
    pub tab_strip: Color32,
    /* Hairline under the tab strip, beside the active tab. */
    pub tab_strip_line: Color32,
    /* Active tab, and the navigation row it merges into. Opaque: menus and
    tooltips use it too. */
    pub nav_row: Color32,
    /* The active tab and navigation row as painted: see-through over Mica. */
    pub nav_row_surface: Color32,
    /* Address bar and search box fill as painted, and on hover: see-through over Mica. */
    pub input_surface: Color32,
    pub input_hover_surface: Color32,
    /* Inactive tab on hover. */
    pub tab_hover: Color32,
    /* Address bar and search box fill. */
    pub input: Color32,
    /* Address bar / search box fill on hover. */
    pub input_hover: Color32,
    /* Address bar / search box bottom accent when focused. */
    pub input_focus_line: Color32,
    /* Horizontal dividers around the command bar. */
    pub divider: Color32,
    /* Command bar, navigation pane, and file list background. */
    pub content: Color32,
    /* Status bar background. */
    pub status_bar: Color32,
    /* Column header separators. */
    pub header_divider: Color32,
    /* Button / row hover fill. */
    pub hover: Color32,
    /* Button pressed fill. */
    pub pressed: Color32,
    /* Navigation pane selected row. */
    pub nav_selected: Color32,
    /* File list selected row. */
    pub row_selected: Color32,
    /* File list selected row on hover. */
    pub row_selected_hover: Color32,
    /* Primary text. */
    pub text: Color32,
    /* Group headings in the file list, such as "Devices and drives". */
    pub group_heading: Color32,
    /* Secondary text (placeholder, captions). */
    pub text_secondary: Color32,
    /* Detail text: list columns after Name, column headers, status bar. */
    pub text_detail: Color32,
    /* Pin beside Quick access items in the navigation pane. */
    pub nav_pin: Color32,
    /* Disabled icons and text. */
    pub text_disabled: Color32,
    /* Toolbar icon color. */
    pub icon: Color32,
    /* Close-button red. */
    pub close_hover: Color32,
    /* Windows accent (focus line, selection outline). */
    pub accent: Color32,
    /* Separator inside the command bar. */
    pub command_separator: Color32,
    /* The two tones of the command bar icons. */
    pub command_icon: Color32,
    pub command_icon_accent: Color32,
    /* Navigation pane section divider. */
    pub nav_divider: Color32,
    /* Scrollbar thumb. */
    pub scrollbar: Color32,
    /* The selected pill on Home. */
    pub icon_accent: Color32,
    /* Navigation pane scrollbar strip, left of the pane divider. */
    pub nav_track: Color32,
    /* The 4 px divider between the navigation pane and the file list, left to right. */
    pub nav_split: [Color32; 4],
    /* The 3 px divider left of the details and preview panes, left to right. */
    pub pane_split: [Color32; 3],
    /* Behind the picture at the top of the details pane. */
    pub pane_header: Color32,
    /* The details pane's buttons: fill, then the edge and the bottom line. */
    pub pane_button: Color32,
    pub pane_button_border: [Color32; 2],
}

/* The chrome in the colours the user chose, readable whatever they are. */
fn colors_with(mut c: ExplorerColors, look: &OwnLook) -> ExplorerColors {
    if let Some(background) = look.background {
        /* The other surfaces keep their distance to the main one. */
        let (from, to) = (c.content, background);
        let moved = |old: Color32| {
            let channel = |i: usize| {
                let [old, from, to] = [old, from, to].map(|color| i16::from(color.to_array()[i]));
                (old + to - from).clamp(0, 255) as u8
            };
            Color32::from_rgb(channel(0), channel(1), channel(2))
        };
        for surface in [
            &mut c.tab_strip,
            &mut c.tab_strip_line,
            &mut c.nav_row,
            &mut c.tab_hover,
            &mut c.input,
            &mut c.input_hover,
            &mut c.divider,
            &mut c.content,
            &mut c.status_bar,
            &mut c.header_divider,
            &mut c.hover,
            &mut c.pressed,
            &mut c.nav_selected,
            &mut c.row_selected,
            &mut c.row_selected_hover,
            &mut c.command_separator,
            &mut c.nav_divider,
            &mut c.nav_track,
            &mut c.pane_header,
            &mut c.pane_button,
        ]
        .into_iter()
        .chain(&mut c.nav_split)
        .chain(&mut c.pane_split)
        .chain(&mut c.pane_button_border)
        {
            *surface = moved(*surface);
        }
    }
    let (content, text) = (c.content, c.text);
    let readable = |fill: Color32| {
        let mut fill = content.blend(fill);
        for _ in 0..20 {
            if contrast(fill, text) >= 4.5 {
                break;
            }
            fill = fill.lerp_to_gamma(content, 0.1);
        }
        fill
    };
    if let Some(primary) = look.primary {
        let primary = content.blend(primary);
        c.accent = primary;
        c.icon_accent = primary;
        c.command_icon_accent = primary;
        c.input_focus_line = primary;
    }
    if let Some(hover) = look.hover {
        c.hover = readable(hover);
    }
    if let Some(selected) = look.selected {
        c.row_selected = readable(selected);
        c.row_selected_hover = readable(c.row_selected.lerp_to_gamma(text, 0.06));
        c.nav_selected = c.row_selected;
        c.pressed = c.row_selected;
    }
    if let Some(border) = look.border {
        let border = content.blend(border);
        for line in [
            &mut c.tab_strip_line,
            &mut c.divider,
            &mut c.header_divider,
            &mut c.command_separator,
            &mut c.nav_divider,
        ] {
            *line = border;
        }
    }
    if let Some(border) = look.active_border {
        c.input_focus_line = content.blend(border);
    }
    c
}

pub fn colors(dark: bool) -> ExplorerColors {
    let mut look = own_look(dark);
    let mut c = base_colors(dark);
    if let Some(background) = &mut look.background {
        *background = c.content.blend(*background);
        /* A light background needs the dark letters of the light theme, and the other way round. */
        c = base_colors(readable_on(*background) == Color32::WHITE);
    }
    let own_background = look.background.is_some();
    /* Over Mica Explorer deepens its navigation row and inputs while the window is active.
    On the plain strip that would leave the open tab the colour of what is behind it. */
    if dark && !own_background && window_focused() && mica_active() {
        c.nav_row = Color32::from_rgb(0x1F, 0x1F, 0x1F);
        c.input = Color32::from_rgb(0x2C, 0x2C, 0x2C);
        c.input_hover = Color32::from_rgb(0x32, 0x32, 0x32);
    }
    c = colors_with(c, &look);
    c.nav_row_surface = c.nav_row;
    c.input_surface = c.input;
    c.input_hover_surface = c.input_hover;
    if mica_active() && !own_background {
        c.tab_strip = Color32::TRANSPARENT;
        c.tab_strip_line = Color32::TRANSPARENT;
        c.tab_hover = c.hover_on(Color32::TRANSPARENT);
        /* Explorer layers its navigation row and inputs over Mica with the Fluent
        fills LayerOnMicaBaseAlt and ControlFill Default / Secondary, so the
        wallpaper tint shows through the whole top. Measured in Sandbox against
        Explorer over red and blue wallpapers; over Windows' own fallback colour
        (inactive window) they give the opaque values above. */
        if dark {
            c.nav_row_surface = Color32::from_rgba_unmultiplied(0x3A, 0x3A, 0x3A, 0x73);
            c.tab_hover = Color32::from_white_alpha(0x18);
            c.input_surface = Color32::from_white_alpha(0x0F);
            c.input_hover_surface = Color32::from_white_alpha(0x15);
        } else {
            c.nav_row_surface = Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0xB3);
            c.input_surface = Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0xB3);
            c.input_hover_surface = Color32::from_rgba_unmultiplied(0xF9, 0xF9, 0xF9, 0x80);
        }
    }
    c
}

fn base_colors(dark: bool) -> ExplorerColors {
    let accent = system_accent_opt().unwrap_or(Color32::from_rgb(0x00, 0x78, 0xD4));
    if dark {
        ExplorerColors {
            view_toggle: ViewToggleColors {
                selected_fill: Color32::from_rgb(0x4D, 0x4D, 0x4D),
                selected_border: Color32::from_rgb(0x63, 0x63, 0x63),
                hover_border: Color32::from_rgb(0xC3, 0xC3, 0xC3),
                tile: Some([
                    Color32::from_rgb(0xC2, 0xC0, 0xC0),
                    Color32::from_rgb(0xB9, 0xB7, 0xB7),
                ]),
                line: Color32::BLACK,
                picture: Color32::WHITE,
            },
            tab_strip: Color32::from_rgb(0x20, 0x20, 0x20),
            tab_strip_line: Color32::from_rgb(0x1D, 0x1D, 0x1D),
            nav_row: Color32::from_rgb(0x2C, 0x2C, 0x2C),
            nav_row_surface: Color32::TRANSPARENT,
            input_surface: Color32::TRANSPARENT,
            input_hover_surface: Color32::TRANSPARENT,
            tab_hover: Color32::from_rgb(0x34, 0x34, 0x34),
            input: Color32::from_rgb(0x38, 0x38, 0x38),
            input_hover: Color32::from_rgb(0x3D, 0x3D, 0x3D),
            input_focus_line: accent_light(accent),
            divider: Color32::from_rgb(0x3A, 0x3A, 0x3A),
            content: Color32::from_rgb(0x19, 0x19, 0x19),
            status_bar: Color32::from_rgb(0x1C, 0x1C, 0x1C),
            header_divider: Color32::from_rgb(0x63, 0x63, 0x63),
            hover: Color32::from_rgb(0x2D, 0x2D, 0x2D),
            pressed: Color32::from_rgb(0x29, 0x29, 0x29),
            nav_selected: Color32::from_rgb(0x33, 0x33, 0x33),
            row_selected: Color32::from_rgb(0x41, 0x41, 0x41),
            row_selected_hover: Color32::from_rgb(0x4A, 0x4A, 0x4A),
            text: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            group_heading: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            text_secondary: Color32::from_rgb(0xCF, 0xCF, 0xCF),
            text_detail: Color32::from_rgb(0xDE, 0xDE, 0xDE),
            nav_pin: Color32::from_rgb(0x95, 0xA0, 0xA6),
            text_disabled: Color32::from_rgb(0x5D, 0x5D, 0x5D),
            icon: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            close_hover: Color32::from_rgb(0xC4, 0x2B, 0x1C),
            accent,
            command_separator: Color32::from_rgb(0x2C, 0x2C, 0x2C),
            command_icon: Color32::from_rgb(0xE0, 0xDF, 0xDF),
            command_icon_accent: Color32::from_rgb(0x4C, 0xC2, 0xFF),
            nav_divider: Color32::from_rgb(0x38, 0x38, 0x38),
            scrollbar: Color32::from_rgb(0x95, 0x95, 0x95),
            /* Measured on Explorer, dark theme: icon blue, a 17 px strip at 0x17, then
            0x13 / 0x20 / 0x2B / 0x20 across the divider. */
            icon_accent: Color32::from_rgb(0x4C, 0xC2, 0xFF),
            nav_track: Color32::from_rgb(0x17, 0x17, 0x17),
            nav_split: [
                Color32::from_rgb(0x13, 0x13, 0x13),
                Color32::from_rgb(0x20, 0x20, 0x20),
                Color32::from_rgb(0x2B, 0x2B, 0x2B),
                Color32::from_rgb(0x20, 0x20, 0x20),
            ],
            pane_split: [
                Color32::from_rgb(0x20, 0x20, 0x20),
                Color32::from_rgb(0x2B, 0x2B, 0x2B),
                Color32::from_rgb(0x20, 0x20, 0x20),
            ],
            pane_header: Color32::from_rgb(0x22, 0x22, 0x22),
            pane_button: Color32::from_rgb(0x27, 0x27, 0x27),
            pane_button_border: [Color32::from_rgb(0x29, 0x29, 0x29); 2],
        }
    } else {
        ExplorerColors {
            view_toggle: ViewToggleColors {
                selected_fill: Color32::from_rgb(0xE5, 0xF3, 0xFB),
                selected_border: Color32::from_rgb(0x00, 0x78, 0xD4),
                hover_border: Color32::from_rgb(0x02, 0x09, 0x0D),
                tile: None,
                line: Color32::from_rgb(0x55, 0x55, 0x55),
                picture: Color32::WHITE,
            },
            tab_strip: Color32::from_rgb(0xEE, 0xEE, 0xEE),
            tab_strip_line: Color32::from_rgb(0xE5, 0xE5, 0xE5),
            nav_row: Color32::from_rgb(0xF9, 0xF9, 0xF9),
            nav_row_surface: Color32::TRANSPARENT,
            input_surface: Color32::TRANSPARENT,
            input_hover_surface: Color32::TRANSPARENT,
            tab_hover: Color32::from_rgb(0xF4, 0xF4, 0xF4),
            input: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            input_hover: Color32::from_rgb(0xFB, 0xFB, 0xFB),
            input_focus_line: accent,
            divider: Color32::from_rgb(0xE5, 0xE5, 0xE5),
            content: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            status_bar: Color32::from_rgb(0xFA, 0xFA, 0xFA),
            header_divider: Color32::from_rgb(0xE5, 0xE5, 0xE5),
            hover: Color32::from_rgb(0xF0, 0xF0, 0xF0),
            pressed: Color32::from_rgb(0xE8, 0xE8, 0xE8),
            nav_selected: Color32::from_rgb(0xE6, 0xE6, 0xE6),
            row_selected: Color32::from_rgb(0xCC, 0xE8, 0xFF),
            row_selected_hover: Color32::from_rgb(0xBE, 0xE0, 0xFC),
            text: Color32::from_rgb(0x00, 0x00, 0x00),
            group_heading: Color32::from_rgb(0x1E, 0x32, 0x87),
            text_secondary: Color32::from_rgb(0x5D, 0x5D, 0x5D),
            text_detail: Color32::from_rgb(0x21, 0x21, 0x21),
            nav_pin: Color32::from_rgb(0x6E, 0x77, 0x7D),
            text_disabled: Color32::from_rgb(0xA0, 0xA0, 0xA0),
            icon: Color32::from_rgb(0x1A, 0x1A, 0x1A),
            close_hover: Color32::from_rgb(0xC4, 0x2B, 0x1C),
            accent,
            command_separator: Color32::from_rgb(0xF0, 0xF0, 0xF0),
            command_icon: Color32::from_rgb(0x55, 0x55, 0x55),
            command_icon_accent: Color32::from_rgb(0x00, 0x78, 0xD4),
            nav_divider: Color32::from_rgb(0xE5, 0xE5, 0xE5),
            scrollbar: Color32::from_rgb(0x8A, 0x8A, 0x8A),
            icon_accent: Color32::from_rgb(0x00, 0x5F, 0xB8),
            nav_track: Color32::from_rgb(0xFA, 0xFA, 0xFA),
            nav_split: [
                Color32::from_rgb(0xFF, 0xFF, 0xFF),
                Color32::from_rgb(0xFF, 0xFF, 0xFF),
                Color32::from_rgb(0xF7, 0xF7, 0xF7),
                Color32::from_rgb(0xFF, 0xFF, 0xFF),
            ],
            pane_split: [
                Color32::from_rgb(0xFF, 0xFF, 0xFF),
                Color32::from_rgb(0xF7, 0xF7, 0xF7),
                Color32::from_rgb(0xFF, 0xFF, 0xFF),
            ],
            pane_header: Color32::from_rgb(0xF9, 0xF9, 0xF9),
            pane_button: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            pane_button_border: [
                Color32::from_rgb(0xF0, 0xF0, 0xF0),
                Color32::from_rgb(0xD6, 0xD6, 0xD6),
            ],
        }
    }
}

/* Explorer outlines focus and selection with the accent's Light2 shade on dark
surfaces. Windows computes that shade itself, so it is read rather than mixed. */
fn accent_light(accent: Color32) -> Color32 {
    use std::sync::OnceLock;
    static LIGHT2: OnceLock<Option<Color32>> = OnceLock::new();
    let read = *LIGHT2.get_or_init(|| {
        #[cfg(windows)]
        {
            use windows::UI::ViewManagement::{UIColorType, UISettings};
            let settings = UISettings::new().ok()?;
            let c = settings.GetColorValue(UIColorType::AccentLight2).ok()?;
            Some(Color32::from_rgb(c.R, c.G, c.B))
        }
        #[cfg(not(windows))]
        None
    });
    read.unwrap_or_else(|| {
        let mix = |c: u8| (c as u16 + (255 - c as u16) * 45 / 100) as u8;
        Color32::from_rgb(mix(accent.r()), mix(accent.g()), mix(accent.b()))
    })
}

static MICA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/* Set once the window shows the system backdrop through a transparent tab strip. */
pub fn set_mica_active(on: bool) {
    MICA.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn mica_active() -> bool {
    MICA.load(std::sync::atomic::Ordering::Relaxed)
}

/* Windows' "lines to scroll per notch" (Mouse settings), 3 by default. A value
of WHEEL_PAGESCROLL means a page, which the caller treats as many lines. */
pub fn wheel_scroll_lines() -> f32 {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{
            SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        };
        let mut lines: u32 = 3;
        if SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some(&mut lines as *mut u32 as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
        {
            return if lines == u32::MAX {
                30.0
            } else {
                lines.min(100) as f32
            };
        }
    }
    3.0
}

/* Reads the user's Windows accent color (HKCU\...\DWM\AccentColor, ABGR). */
pub fn system_accent_opt() -> Option<Color32> {
    use std::sync::OnceLock;
    static ACCENT: OnceLock<Option<Color32>> = OnceLock::new();
    *ACCENT.get_or_init(|| {
        /* The personalization accent comes from UISettings, as Explorer reads it.
        DWM's AccentColor is the title-bar colour and can hold a stale value. */
        #[cfg(windows)]
        {
            use windows::UI::ViewManagement::{UIColorType, UISettings};
            if let Some(c) = UISettings::new()
                .ok()
                .and_then(|s| s.GetColorValue(UIColorType::Accent).ok())
            {
                return Some(Color32::from_rgb(c.R, c.G, c.B));
            }
        }
        #[cfg(windows)]
        unsafe {
            use windows::Win32::System::Registry::{
                HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW,
            };
            use windows::core::w;
            let mut value: u32 = 0;
            let mut size = std::mem::size_of::<u32>() as u32;
            let status = RegGetValueW(
                HKEY_CURRENT_USER,
                w!("Software\\Microsoft\\Windows\\DWM"),
                w!("AccentColor"),
                RRF_RT_REG_DWORD,
                None,
                Some(&mut value as *mut u32 as *mut _),
                Some(&mut size),
            );
            if status.is_ok() {
                let r = (value & 0xFF) as u8;
                let g = ((value >> 8) & 0xFF) as u8;
                let b = ((value >> 16) & 0xFF) as u8;
                return Some(Color32::from_rgb(r, g, b));
            }
            None
        }
        #[cfg(not(windows))]
        None
    })
}

/* Loads the font behind the glyph code points below. */
pub fn register_fluent_icons(fonts: &mut egui::FontDefinitions) -> bool {
    if let Some(bytes) = crate::core::utils::fonts::icon_font() {
        fonts.font_data.insert(
            FLUENT_FAMILY.to_string(),
            std::sync::Arc::new(egui::FontData::from_owned(bytes)),
        );
        fonts.families.insert(
            FontFamily::Name(FLUENT_FAMILY.into()),
            vec![FLUENT_FAMILY.to_string()],
        );
        return true;
    }
    // No icon font: map the family to the default so glyph lookups still resolve.
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    fonts
        .families
        .insert(FontFamily::Name(FLUENT_FAMILY.into()), fallback);
    false
}

/* Paints one Segoe Fluent Icons glyph centered in `rect`. */
pub fn paint_glyph(
    painter: &egui::Painter,
    rect: egui::Rect,
    glyph: char,
    size: f32,
    color: Color32,
) {
    // The icon font is bound from the second frame on; skip glyphs until then.
    let family = FontFamily::Name(FLUENT_FAMILY.into());
    if !painter.fonts(|f| f.families().contains(&family)) {
        painter.ctx().request_repaint();
        return;
    }
    if glyph == glyph::DETAILS_PANE {
        paint_glyph(painter, rect, glyph::PREVIEW, size, color);
        let unit = size / 16.0;
        /* The pane in Windows' icon starts further right than in the bundled one. */
        let (x, rows) = if cfg!(windows) {
            (3.0, [-2.5, 0.0, 2.5])
        } else {
            (2.0, [-3.5, -0.5, 2.5])
        };
        let left = rect.center().x + x * unit;
        for y in rows {
            painter.hline(
                left..=left + 3.0 * unit,
                rect.center().y + y * unit,
                egui::Stroke::new(unit, color),
            );
        }
        return;
    }
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        glyph.to_string(),
        fluent_font(size),
        color,
    );
}

/* An Explorer two-tone icon: the glyph in `base`, with the parts inside `accent_parts`
(fractions of the glyph's square, 0..1) repainted in `accent`. */
pub fn paint_glyph_two_tone(
    painter: &egui::Painter,
    rect: egui::Rect,
    glyph: char,
    size: f32,
    base: Color32,
    accent: Color32,
    surface: Color32,
    accent_parts: &[egui::Rect],
) {
    paint_glyph(painter, rect, glyph, size, base);
    let square = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(size));
    for part in accent_parts {
        let clip = egui::Rect::from_min_max(
            square.lerp_inside(part.min.to_vec2()),
            square.lerp_inside(part.max.to_vec2()),
        );
        let painter = painter.with_clip_rect(clip);
        /* Painting over the base tone would leave it glowing through the thin strokes. */
        painter.rect_filled(clip, 0.0, surface);
        paint_glyph(&painter, rect, glyph, size, accent);
    }
}

pub fn fitted_text(
    ui: &egui::Ui,
    text: &str,
    font: FontId,
    color: Color32,
    room: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(0.0));
    ui.painter().layout_job(job)
}

/* A flat Explorer toolbar button: transparent until hovered, rounded 4px.
Returns the response; the caller paints the content. */
/* A double-click that comes soon after a click on something else is a triple click to egui,
which does not look at where the first one was. */
pub fn double_clicked(resp: &egui::Response) -> bool {
    const LONGEST_TRIPLE: f64 = 1.0;
    let id = egui::Id::new("sx_last_double_click");
    let time = resp.ctx.input(|i| i.time);
    if resp.double_clicked() {
        resp.ctx.data_mut(|d| d.insert_temp(id, time));
        return true;
    }
    let last = resp.ctx.data(|d| d.get_temp::<f64>(id));
    resp.triple_clicked() && last.is_none_or(|last| time - last > LONGEST_TRIPLE)
}

pub fn flat_button(
    ui: &mut egui::Ui,
    size: egui::Vec2,
    enabled: bool,
    c: &ExplorerColors,
) -> egui::Response {
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    if enabled {
        let fill = if resp.is_pointer_button_down_on() {
            Some(c.pressed)
        } else if resp.hovered() {
            Some(c.hover_on(c.tab_strip_or_content(rect, ui)))
        } else {
            None
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, 4.0, fill);
        }
    }
    resp
}

impl ExplorerColors {
    /* Group headers read a step quieter than item names. */
    pub fn on_icon_accent(&self) -> Color32 {
        let [r, g, b, _] = self.icon_accent.to_array();
        let luma = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
        if luma > 140.0 {
            Color32::BLACK
        } else {
            Color32::WHITE
        }
    }

    pub fn group_header_text(&self) -> Color32 {
        self.text_detail
    }

    /* The two tones of a command bar icon; a disabled one fades into the bar. */
    pub fn command_tones(&self, enabled: bool) -> [Color32; 2] {
        [self.command_icon, self.command_icon_accent].map(|tone| {
            if enabled {
                tone
            } else {
                self.content.lerp_to_gamma(tone, 0.36)
            }
        })
    }

    /* Hover fill that reads on whatever surface the button sits on. */
    pub fn hover_on(&self, surface: Color32) -> Color32 {
        if surface.a() < 255 {
            /* A see-through surface (the Mica tab strip): tint whatever shows through. */
            return if self.text.r() > 128 {
                Color32::from_white_alpha(0x10)
            } else {
                Color32::from_black_alpha(0x0A)
            };
        }
        let lighten = surface.r() < 128;
        let shift = |c: u8| {
            if lighten {
                c.saturating_add(14)
            } else {
                c.saturating_sub(10)
            }
        };
        Color32::from_rgb(shift(surface.r()), shift(surface.g()), shift(surface.b()))
    }

    fn tab_strip_or_content(&self, _rect: egui::Rect, ui: &egui::Ui) -> Color32 {
        // Buttons know their surface through the ui's stored background.
        ui.ctx()
            .data(|d| d.get_temp::<Color32>(egui::Id::new("sexplorer_surface")))
            .unwrap_or(self.content)
    }
}

/* Tells `flat_button` which surface the next buttons sit on. */
pub fn set_surface(ui: &egui::Ui, surface: Color32) {
    ui.ctx()
        .data_mut(|d| d.insert_temp(egui::Id::new("sexplorer_surface"), surface));
}

/* The Windows accent color, or Windows blue (#0078D4) when it cannot be read. */
pub fn system_accent() -> Color32 {
    system_accent_opt().unwrap_or(Color32::from_rgb(0, 120, 212))
}

#[cfg(test)]
#[path = "../../tests/unit/explorer_style.rs"]
mod tests;
