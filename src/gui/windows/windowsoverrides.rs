use crate::core::drives::mark_drive_cache_dirty;
use crate::core::i18n::I18n;
use crate::core::indexer::{
    WindowSizeMode, load_app_settings, save_app_settings, save_window_position,
    save_window_was_maximized,
};
use crate::core::win_e::{KeyVerdict, WinE};
use crate::core::window_family::{self, Bounds};
use crate::gui::icon_system::AppIcon;
use crate::gui::theme::ThemePalette;
use crate::gui::utils::clickable_windows_icon;
use crate::gui::windows::shell_context_menu::forward_active_shell_menu_message;
use eframe::egui;
use egui::Context;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicPtr, Ordering};
use std::sync::{Mutex, RwLock};
use windows::Win32::Foundation::HWND;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::DataExchange::{
    AddClipboardFormatListener, RemoveClipboardFormatListener,
};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, MOD_NOREPEAT, MOD_WIN, RegisterHotKey, SendInput, UnregisterHotKey,
    VIRTUAL_KEY, VK_CONTROL, VK_E, VK_INSERT, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RBUTTON, VK_RWIN,
    VK_SHIFT, VK_V,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const MIN_WIDTH: i32 = 600;
const MIN_HEIGHT: i32 = 400;
const REAPPLY_DPI_MESSAGE: u32 = WM_APP + 1;
/* A tab from another window is over this window's tab strip: lparam is the x on screen. */
const TAB_OVER_MESSAGE: u32 = WM_APP + 2;
const TAB_LEFT_MESSAGE: u32 = WM_APP + 3;
const NO_TAB: i32 = i32::MIN;
const RESIZE_BORDER_FALLBACK: i32 = 8;

// Title-bar caption button metrics in logical pixels (100% scale). Shared by
// the drawing code, the layouts that reserve room for the buttons, and the
// `WM_NCHITTEST` handling so they can never drift apart.
pub const CAPTION_BUTTON_WIDTH: f32 = 46.0;
pub const CAPTION_BUTTON_HEIGHT: f32 = 30.0;
pub const CAPTION_BUTTON_COUNT: f32 = 3.0;
pub const CAPTION_CONTROLS_WIDTH: f32 = CAPTION_BUTTON_WIDTH * CAPTION_BUTTON_COUNT;
pub const TITLE_BAR_HEIGHT: f32 = 32.0;

// Smallest gap kept between a dialog and the edges of the window.
const DIALOG_WINDOW_MARGIN: f32 = 40.0;

// Clamp a dialog's fixed size so it still fits inside a small window.
pub fn clamp_dialog_size(size: [f32; 2], available: egui::Vec2) -> [f32; 2] {
    [
        size[0].min((available.x - DIALOG_WINDOW_MARGIN).max(0.0)),
        size[1].min((available.y - DIALOG_WINDOW_MARGIN).max(0.0)),
    ]
}

// DPI scale factor (1.0 at 96 DPI).
fn dpi_scale(dpi: u32) -> f32 {
    if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 }
}

// Screen-space rectangle covered by the caption buttons, given the client
// rectangle in screen coordinates.
fn caption_buttons_rect(client: RECT, scale: f32) -> RECT {
    RECT {
        left: client.right - (CAPTION_CONTROLS_WIDTH * scale).round() as i32,
        top: client.top,
        right: client.right,
        bottom: client.top + (CAPTION_BUTTON_HEIGHT * scale).round() as i32,
    }
}

// Pure `WM_NCHITTEST` decision. `client` and `caption` are in screen
// coordinates, `resize` is the resize band thickness in pixels.
fn hit_test(x: i32, y: i32, client: RECT, resize: i32, maximized: bool, caption: RECT) -> u32 {
    // The caption buttons win over the inward top resize band so hovering or
    // clicking their upper edge does not start a resize.
    if x >= caption.left && x < caption.right && y >= caption.top && y < caption.bottom {
        return HTCLIENT;
    }

    let (left, top, right, bottom) = (client.left, client.top, client.right, client.bottom);
    let left_resize = x >= left - resize && x < left;
    let right_resize = x >= right && x < right + resize;
    // There is no outward top frame in the normal window state, so retain
    // the small inward top resize target there.
    let top_resize = if maximized {
        y >= top - resize && y < top
    } else {
        y >= top && y < top + resize
    };
    let bottom_resize = y >= bottom && y < bottom + resize;

    if left_resize && top_resize {
        HTTOPLEFT
    } else if right_resize && top_resize {
        HTTOPRIGHT
    } else if left_resize && bottom_resize {
        HTBOTTOMLEFT
    } else if right_resize && bottom_resize {
        HTBOTTOMRIGHT
    } else if left_resize {
        HTLEFT
    } else if right_resize {
        HTRIGHT
    } else if top_resize {
        HTTOP
    } else if bottom_resize {
        HTBOTTOM
    } else {
        HTCLIENT
    }
}

// Thickness of the invisible drag-to-resize border. Matches the native
// window frame width (SM_CXFRAME + SM_CXPADDEDBORDER) so the grab area
// feels identical to a normal decorated window. The old hard-coded 2px
// zone was practically impossible to hit with the mouse.
fn resize_border_thickness() -> i32 {
    unsafe {
        let frame = GetSystemMetrics(SM_CXFRAME);
        let padded = GetSystemMetrics(SM_CXPADDEDBORDER);
        let thickness = frame + padded;
        if thickness > 0 {
            thickness
        } else {
            RESIZE_BORDER_FALLBACK
        }
    }
}

static ORIGINAL_WNDPROC: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
static IN_SIZE_MOVE: AtomicBool = AtomicBool::new(false);

lazy_static::lazy_static! {
    static ref PENDING_DPI: Mutex<Option<WPARAM>> = Mutex::new(None);
}

fn get_original_wndproc() -> Option<WNDPROC> {
    let ptr = ORIGINAL_WNDPROC.load(Ordering::SeqCst);
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute::<*mut std::ffi::c_void, WNDPROC>(ptr) })
    }
}

fn set_original_wndproc(proc: WNDPROC) {
    let ptr = match proc {
        Some(f) => f as *mut std::ffi::c_void,
        None => std::ptr::null_mut(),
    };
    ORIGINAL_WNDPROC.store(ptr, Ordering::SeqCst);
}

lazy_static::lazy_static! {
    static ref EGUI_CTX: RwLock<Option<Context>> = RwLock::new(None);
}

thread_local! {
    static WIN_E: RefCell<WinE> = RefCell::new(WinE::default());
}

static PASTE_PRESSED: AtomicBool = AtomicBool::new(false);
static CLIPBOARD_DIRTY: AtomicBool = AtomicBool::new(true);

/* The resident instance hides its window on close instead of exiting (see
`core::window_family`). Closing it for real is reserved for a quit
request. A `--background` start keeps the window hidden until the first
request to open one arrives: eframe shows every new window after its first
frame, so that window is cloaked (drawn by nobody) and then hidden. */
static RESIDENT: AtomicBool = AtomicBool::new(false);
static QUITTING: AtomicBool = AtomicBool::new(false);
static PARK_REQUESTED: AtomicBool = AtomicBool::new(false);
static STARTS_HIDDEN: AtomicBool = AtomicBool::new(false);

pub fn set_resident(resident: bool, start_hidden: bool) {
    RESIDENT.store(resident, Ordering::Release);
    STARTS_HIDDEN.store(start_hidden, Ordering::Release);
}

pub fn is_resident() -> bool {
    RESIDENT.load(Ordering::Acquire)
}

pub fn starts_hidden() -> bool {
    STARTS_HIDDEN.load(Ordering::Acquire)
}

/* Answers Win+E while SExplorer is the default. The keyboard hook works at once, even while
Windows still has Win+E for itself, but Windows hides keys from it when an app running as
administrator is in front. The hotkey covers that; it is free once Windows has read the
setting that `default_app` writes. A press the hook swallowed never reaches the hotkey. */
pub fn watch_win_e() {
    const RETRY_MS: u32 = 20_000;
    std::thread::spawn(|| unsafe {
        let hooked = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0).is_ok();
        let mut hotkey = register_win_e();
        if !hotkey {
            SetTimer(None, 0, RETRY_MS, None);
        } else if !hooked {
            eprintln!("Win+E: no keyboard hook, using the hotkey alone");
        }
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            match message.message {
                WM_HOTKEY if crate::core::default_app::is_on() => open_from_win_e(),
                WM_TIMER if !hotkey => {
                    hotkey = register_win_e();
                    if hotkey {
                        let _ = KillTimer(None, message.wParam.0);
                    }
                }
                _ => {
                    DispatchMessageW(&message);
                }
            }
        }
    });
}

fn register_win_e() -> bool {
    crate::core::default_app::is_on()
        && unsafe { RegisterHotKey(None, 1, MOD_WIN | MOD_NOREPEAT, VK_E.0 as u32) }.is_ok()
}

/* After SExplorer has ended: nobody answers Win+E until File Explorer starts anew. */
pub fn win_e_is_unanswered() -> bool {
    let free = unsafe { RegisterHotKey(None, 1, MOD_WIN | MOD_NOREPEAT, VK_E.0 as u32) }.is_ok();
    if free {
        let _ = unsafe { UnregisterHotKey(None, 1) };
    }
    free
}

fn open_from_win_e() {
    std::thread::spawn(|| window_family::open_window(Vec::new()));
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let pass = || unsafe { CallNextHookEx(None, code, wparam, lparam) };
    if code != HC_ACTION as i32 {
        return pass();
    }
    let key = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
    if key.vkCode != VK_E.0 as u32 {
        return pass();
    }
    let verdict = WIN_E.with_borrow_mut(|win_e| match wparam.0 as u32 {
        WM_KEYDOWN | WM_SYSKEYDOWN => win_e.e_pressed(key.time, || {
            only_win_is_held() && crate::core::default_app::is_on()
        }),
        _ => win_e.e_released(),
    });
    match verdict {
        KeyVerdict::Pass => return pass(),
        KeyVerdict::Swallow => {}
        KeyVerdict::Open => {
            /* Every key press in Windows waits for this function, so only what must come
            before Win is let go happens here. */
            mask_win_key();
            open_from_win_e();
        }
    }
    LRESULT(1)
}

fn only_win_is_held() -> bool {
    let held = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(key.0 as i32) } < 0;
    (held(VK_LWIN) || held(VK_RWIN)) && ![VK_SHIFT, VK_CONTROL, VK_MENU].into_iter().any(held)
}

/* With the E gone, Windows would see Win pressed alone and open the Start menu. A key that
means nothing prevents that. */
fn mask_win_key() {
    const UNASSIGNED: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
    let press = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: UNASSIGNED,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let keys = [press(KEYBD_EVENT_FLAGS(0)), press(KEYEVENTF_KEYUP)];
    unsafe { SendInput(&keys, std::mem::size_of::<INPUT>() as i32) };
}

static TAB_OVER_X: AtomicI32 = AtomicI32::new(NO_TAB);
static MOVING_ONLY_TAB: AtomicBool = AtomicBool::new(false);
static ONLY_TAB_OVER: AtomicIsize = AtomicIsize::new(0);
static DROPPED_ON_STRIP: Mutex<Option<(isize, i32)>> = Mutex::new(None);

/* Where on screen a tab from another window is held over this window's tab strip. */
pub fn tab_held_over_strip() -> Option<i32> {
    let x = TAB_OVER_X.load(Ordering::Acquire);
    (x != NO_TAB).then_some(x)
}

pub fn forget_tab_over_strip() {
    TAB_OVER_X.store(NO_TAB, Ordering::Release);
}

pub fn announce_tab_over_strip(hwnd: HWND, screen_x: Option<i32>) {
    let (message, x) = match screen_x {
        Some(x) => (TAB_OVER_MESSAGE, x),
        None => (TAB_LEFT_MESSAGE, 0),
    };
    unsafe {
        let _ = PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(x as isize));
    }
}

/* The SExplorer window whose tab strip is at this point, with nothing lying over it. */
pub fn tab_strip_at(x: i32, y: i32, ignored: Option<HWND>) -> Option<HWND> {
    struct Search {
        point: POINT,
        ignored: Option<HWND>,
        found: Option<HWND>,
    }
    unsafe extern "system" fn look(hwnd: HWND, param: LPARAM) -> windows::core::BOOL {
        let search = unsafe { &mut *(param.0 as *mut Search) };
        if Some(hwnd) == search.ignored || !can_be_hit(hwnd) {
            return true.into();
        }
        let mut rect = RECT::default();
        let inside =
            unsafe { GetWindowRect(hwnd, &mut rect) }.is_ok() && rect_contains(rect, search.point);
        if inside {
            search.found = Some(hwnd);
        }
        (!inside).into()
    }
    let mut search = Search {
        point: POINT { x, y },
        ignored,
        found: None,
    };
    unsafe {
        let _ = EnumWindows(Some(look), LPARAM(&mut search as *mut _ as isize));
    }
    let hwnd = search
        .found
        .filter(|hwnd| window_family::is_family_window(*hwnd))?;
    let mut client = RECT::default();
    unsafe { GetClientRect(hwnd, &mut client) }.ok()?;
    let (left, top) = client_origin(hwnd)?;
    let scale = dpi_scale(unsafe { GetDpiForWindow(hwnd) });
    let strip = RECT {
        left,
        top,
        right: left + client.right,
        bottom: top + (crate::gui::explorer_style::TAB_STRIP_HEIGHT * scale).round() as i32,
    };
    rect_contains(strip, search.point).then_some(hwnd)
}

fn rect_contains(rect: RECT, point: POINT) -> bool {
    point.x >= rect.left && point.x < rect.right && point.y >= rect.top && point.y < rect.bottom
}

fn can_be_hit(hwnd: HWND) -> bool {
    unsafe {
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut _ as _,
            std::mem::size_of::<u32>() as u32,
        );
        let click_through =
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TRANSPARENT.0 as isize != 0;
        IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
            && cloaked == 0
            && !click_through
    }
}

/* The mouse as it is right now, wherever it is: where it points while its main button is
held, None once that is let go. */
pub fn mouse_held_at() -> Option<(i32, i32)> {
    unsafe {
        let button = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        if GetAsyncKeyState(button.0 as i32) >= 0 {
            return None;
        }
        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor).ok()?;
        Some((cursor.x, cursor.y))
    }
}

pub fn client_origin(hwnd: HWND) -> Option<(i32, i32)> {
    let mut origin = POINT::default();
    unsafe { ClientToScreen(hwnd, &mut origin) }
        .as_bool()
        .then_some((origin.x, origin.y))
}

/* The outer bounds this window has, or would have if it were not maximized, and how far
its client area lies inside them. */
pub fn normal_bounds(hwnd: HWND) -> Option<(Bounds, (i32, i32))> {
    unsafe {
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).ok()?;
        let origin = client_origin(hwnd)?;
        let mut inset = (origin.0 - rect.left, origin.1 - rect.top);
        if IsZoomed(hwnd).as_bool() {
            let mut placement = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            GetWindowPlacement(hwnd, &mut placement).ok()?;
            rect = placement.rcNormalPosition;
            inset.1 = 0;
        }
        Some((
            Bounds {
                x: rect.left,
                y: rect.top,
                width: rect.right - rect.left,
                height: rect.bottom - rect.top,
            },
            inset,
        ))
    }
}

/* Shown without being activated: the mouse still belongs to the window the tab came from,
and activating this one would take it away. */
pub fn prepare_floating(hwnd: HWND, bounds: Bounds) {
    unsafe {
        if IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
}

pub fn show_cloaked(hwnd: HWND) {
    set_window_cloaked(hwnd, true);
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

pub fn hide_window(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

pub fn stop_floating(hwnd: HWND) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_NOTOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/* Dragging a window's only tab moves the window itself. Let go over the tab strip of
another window, it goes in there. */
pub fn set_moving_only_tab(moving: bool) {
    MOVING_ONLY_TAB.store(moving, Ordering::Release);
}

pub fn take_drop_on_strip() -> Option<(HWND, i32)> {
    let dropped = DROPPED_ON_STRIP.lock().ok()?.take()?;
    Some((HWND(dropped.0 as *mut _), dropped.1))
}

fn strip_under_cursor(hwnd: HWND) -> Option<(HWND, i32)> {
    let mut cursor = POINT::default();
    unsafe { GetCursorPos(&mut cursor) }.ok()?;
    tab_strip_at(cursor.x, cursor.y, Some(hwnd)).map(|target| (target, cursor.x))
}

fn only_tab_moved(hwnd: HWND) {
    let target = strip_under_cursor(hwnd);
    let now = target.map_or(0, |(target, _)| target.0 as isize);
    let before = ONLY_TAB_OVER.swap(now, Ordering::AcqRel);
    if before != 0 && before != now {
        announce_tab_over_strip(HWND(before as *mut _), None);
    }
    if let Some((target, x)) = target {
        announce_tab_over_strip(target, Some(x));
    }
}

fn only_tab_dropped(hwnd: HWND) {
    let before = ONLY_TAB_OVER.swap(0, Ordering::AcqRel);
    if before != 0 {
        announce_tab_over_strip(HWND(before as *mut _), None);
    }
    if let Some((target, x)) = strip_under_cursor(hwnd)
        && let Ok(mut dropped) = DROPPED_ON_STRIP.lock()
    {
        *dropped = Some((target.0 as isize, x));
        request_repaint();
    }
}

/* Like File Explorer, a new window never lies exactly over another one. */
pub fn cascade_window(hwnd: HWND) {
    const STEP: f32 = 26.0;
    let Some((bounds, _)) = normal_bounds(hwnd) else {
        return;
    };
    let taken: Vec<(i32, i32)> = window_family::other_windows_in_use()
        .into_iter()
        .filter(|other| can_be_hit(*other) && !unsafe { IsZoomed(*other) }.as_bool())
        .filter_map(normal_bounds)
        .map(|(other, _)| (other.x, other.y))
        .collect();
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return;
    }
    let step = (STEP * dpi_scale(unsafe { GetDpiForWindow(hwnd) })).round() as i32;
    let (x, y) = free_spot(bounds, step, &taken, info.rcWork);
    if (x, y) != (bounds.x, bounds.y) {
        set_window_position(hwnd, x, y);
    }
}

/* Steps down and to the right until no window starts there. At the edge of the screen it
goes on from the top left corner; a screen full of windows ends the search. */
fn free_spot(bounds: Bounds, step: i32, taken: &[(i32, i32)], work: RECT) -> (i32, i32) {
    let close = |a: i32, b: i32| (a - b).abs() < step / 2;
    let (mut x, mut y) = (bounds.x, bounds.y);
    for _ in 0..=taken.len() {
        if !taken
            .iter()
            .any(|spot| close(spot.0, x) && close(spot.1, y))
        {
            break;
        }
        (x, y) = (x + step, y + step);
        if x + bounds.width > work.right && bounds.width < work.right - work.left {
            x = work.left;
        }
        if y + bounds.height > work.bottom && bounds.height < work.bottom - work.top {
            y = work.top;
        }
    }
    (x, y)
}

/* A window that waited hidden takes the size the last closed window left behind. */
pub fn match_maximized(hwnd: HWND, maximized: bool) {
    unsafe {
        if IsZoomed(hwnd).as_bool() != maximized {
            let _ = ShowWindow(hwnd, if maximized { SW_MAXIMIZE } else { SW_RESTORE });
        }
    }
}

pub fn set_window_cloaked(hwnd: HWND, cloaked: bool) {
    const DWMWA_CLOAK: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(13);
    let value = windows::core::BOOL::from(cloaked);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CLOAK,
            &value as *const _ as _,
            std::mem::size_of::<windows::core::BOOL>() as u32,
        );
    }
}

pub fn double_click_seconds() -> f64 {
    let milliseconds = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() };
    f64::from(milliseconds) / 1000.0
}

pub fn allow_close() {
    QUITTING.store(true, Ordering::Release);
}

pub fn take_park_request() -> bool {
    PARK_REQUESTED.swap(false, Ordering::AcqRel)
}

pub fn set_egui_ctx(ctx: &Context) {
    if let Ok(mut guard) = EGUI_CTX.write() {
        *guard = Some(ctx.clone());
    }
}

/* Ctrl and Shift as they are held right now; a drop reads them at release, as Explorer does. */
pub fn drop_modifier_keys() -> (bool, bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT};
    let held = |key: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY| unsafe {
        GetKeyState(key.0 as i32) < 0
    };
    (held(VK_CONTROL), held(VK_SHIFT))
}

pub fn request_repaint() {
    if let Ok(guard) = EGUI_CTX.read() {
        if let Some(ctx) = guard.as_ref() {
            ctx.request_repaint();
        }
    }
}

// For workers that report progress many times a second: wait for the next
// animation frame instead of repainting on every report.
pub fn request_animation_frame() {
    if let Some(ctx) = EGUI_CTX.read().ok().and_then(|guard| guard.clone()) {
        crate::core::utils::widgets::request_animation_frame(&ctx);
    }
}

pub fn consume_clipboard_dirty() -> bool {
    CLIPBOARD_DIRTY.swap(false, Ordering::AcqRel)
}

static SYSTEM_THEME_CHANGED: AtomicBool = AtomicBool::new(false);

pub fn consume_system_theme_changed() -> bool {
    SYSTEM_THEME_CHANGED.swap(false, Ordering::AcqRel)
}

pub fn mark_clipboard_dirty() {
    CLIPBOARD_DIRTY.store(true, Ordering::Release);
}

pub fn save_manual_window_size(hwnd: HWND) {
    unsafe {
        let is_maximized = IsZoomed(hwnd).as_bool();
        save_window_was_maximized(is_maximized);

        // Persist the outer window rectangle. Restoration uses SetWindowPos,
        // whose width and height are outer-window dimensions; saving the
        // client rectangle here loses the non-client/DWM frame on every
        // reopen and causes the restored size to drift.
        let mut window_rect = RECT::default();
        if GetWindowRect(hwnd, &mut window_rect).is_err() {
            return;
        }

        if !is_maximized {
            save_window_position(window_rect.left, window_rect.top);
        }

        let width = (window_rect.right - window_rect.left) as f32;
        let height = (window_rect.bottom - window_rect.top) as f32;

        if width <= 0.0 || height <= 0.0 {
            return;
        }

        let (
            folder_scanning_enabled,
            show_hidden_files_folders,
            show_item_viewer_icons,
            windows_context_menu_enabled,
            extra_actions_bar,
            window_size_mode,
            start_path,
            saved_theme,
            pinned_tabs,
            remember_open_tabs,
            unremembered_tabs,
            remembered_active_tab,
            time_format_24h,
            sort_column,
            sort_ascending,
            _language,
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
        // Keep the configured mode while maximized so the last normal size is
        // not replaced by the maximized client dimensions.
        let window_size_mode = if is_maximized {
            window_size_mode
        } else {
            WindowSizeMode::Custom { width, height }
        };

        save_app_settings(
            folder_scanning_enabled,
            show_hidden_files_folders,
            show_item_viewer_icons,
            windows_context_menu_enabled,
            extra_actions_bar,
            &window_size_mode,
            &Some(start_path),
            saved_theme.as_deref(),
            &pinned_tabs,
            remember_open_tabs,
            &unremembered_tabs,
            remembered_active_tab.as_ref(),
            time_format_24h,
            sort_column,
            sort_ascending,
            &_language,
            date_style,
            &item_viewer_file_column_order,
            &item_viewer_drive_column_order,
            &recycle_bin_column_order,
            &item_viewer_file_column_sizes,
            &item_viewer_drive_column_sizes,
            &recycle_bin_column_sizes,
            &directory_settings,
            &hotkey_values,
        );
    }
}

fn color32_to_dwm(color: egui::Color32) -> u32 {
    let r = color.r() as u32;
    let g = color.g() as u32;
    let b = color.b() as u32;
    (b << 16) | (g << 8) | r
}

fn apply_window_colors(hwnd: HWND, palette: &ThemePalette) {
    unsafe {
        let border_color = color32_to_dwm(palette.borders_default);
        let caption_color = color32_to_dwm(palette.application_bg_color);
        let text_color = color32_to_dwm(palette.application_bg_color);

        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(34),
            &border_color as *const _ as _,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(35),
            &caption_color as *const _ as _,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(36),
            &text_color as *const _ as _,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

// Update DWM colors without changing the window frame or triggering a new
// non-client-area calculation.
pub fn apply_window_theme(hwnd: HWND, palette: &ThemePalette) {
    apply_window_colors(hwnd, palette);
}

/* The cursor in client coordinates (physical pixels). During an OLE drag from
another app the window gets no mouse messages, so egui has no pointer position. */
pub fn cursor_client_pos(hwnd: HWND) -> Option<(i32, i32)> {
    unsafe {
        let mut pt = POINT::default();
        GetCursorPos(&mut pt).ok()?;
        windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt)
            .as_bool()
            .then_some((pt.x, pt.y))
    }
}

/* File Explorer draws its tab strip on the tabbed-window Mica backdrop: tinted
by the wallpaper while the window is active, solid while inactive. DWM only
shows it through pixels the swapchain leaves transparent, so the caller enables
this only when the surface carries alpha. Returns whether DWM accepted it. */
pub fn apply_system_backdrop(hwnd: HWND, dark: bool) -> bool {
    const DWMWA_USE_IMMERSIVE_DARK_MODE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(20);
    const DWMWA_SYSTEMBACKDROP_TYPE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(38);
    const DWMSBT_TABBEDWINDOW: u32 = 4;
    unsafe {
        let dark_mode: u32 = dark as u32;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_mode as *const _ as _,
            std::mem::size_of::<u32>() as u32,
        );
        /* A caption color would paint over the backdrop; hand it back to DWM. */
        const DWMWA_COLOR_DEFAULT: u32 = 0xFFFF_FFFF;
        let default_color = DWMWA_COLOR_DEFAULT;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(35),
            &default_color as *const _ as _,
            std::mem::size_of::<u32>() as u32,
        );
        let backdrop = DWMSBT_TABBEDWINDOW;
        let applied = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            &backdrop as *const _ as _,
            std::mem::size_of::<u32>() as u32,
        )
        .is_ok();
        if applied {
            let margins = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        }
        applied
    }
}

/* SExplorer stands in for File Explorer: its window and taskbar button carry
the system explorer.exe icon, loaded from Windows at runtime. */
fn apply_explorer_icon(hwnd: HWND) {
    use windows::Win32::UI::Shell::ExtractIconExW;
    use windows::Win32::UI::WindowsAndMessaging::{HICON, ICON_BIG, ICON_SMALL, WM_SETICON};
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let path: Vec<u16> = format!("{windir}\\explorer.exe")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut large = HICON::default();
    let mut small = HICON::default();
    let count = unsafe {
        ExtractIconExW(
            windows::core::PCWSTR(path.as_ptr()),
            0,
            Some(&mut large),
            Some(&mut small),
            1,
        )
    };
    set_taskbar_identity(hwnd, &format!("{windir}\\explorer.exe,0"));
    if count == 0 {
        return;
    }
    unsafe {
        if !large.is_invalid() {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(large.0 as isize)),
            );
        }
        if !small.is_invalid() {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(small.0 as isize)),
            );
        }
    }
}

/* The Windows 11 taskbar draws an app's icon from its identity, not from the
window, so the window gets its own AppUserModelID with a relaunch icon. */
fn set_taskbar_identity(hwnd: HWND, icon_resource: &str) {
    use windows::Win32::Storage::EnhancedStorage::{
        PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand,
        PKEY_AppUserModel_RelaunchDisplayNameResource, PKEY_AppUserModel_RelaunchIconResource,
    };
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::UI::Shell::PropertiesSystem::{
        IPropertyStore, SHGetPropertyStoreForWindow,
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Ok(store) = (unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd) }) else {
        return;
    };
    let set = |key, value: &str| unsafe {
        let _ = store.SetValue(key, &PROPVARIANT::from(value));
    };
    set(&PKEY_AppUserModel_ID, "SExplorer.FileExplorer");
    set(
        &PKEY_AppUserModel_RelaunchCommand,
        &format!("\"{}\"", exe.display()),
    );
    set(&PKEY_AppUserModel_RelaunchDisplayNameResource, "SExplorer");
    set(&PKEY_AppUserModel_RelaunchIconResource, icon_resource);
    let _ = unsafe { store.Commit() };
}

pub fn apply_window_override(hwnd: HWND, palette: &ThemePalette) {
    apply_explorer_icon(hwnd);
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_STYLE);

        let new_style = (style & !(WS_CAPTION.0 as i32))
            | (WS_THICKFRAME.0 as i32)
            | (WS_MINIMIZEBOX.0 as i32)
            | (WS_MAXIMIZEBOX.0 as i32)
            | (WS_SYSMENU.0 as i32);

        let _ = SetWindowLongW(hwnd, GWL_STYLE, new_style);

        let policy = DWMNCRENDERINGPOLICY(2);
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(2),
            &policy as *const _ as _,
            std::mem::size_of::<DWMNCRENDERINGPOLICY>() as u32,
        );

        const DWMWA_WINDOW_CORNER_PREFERENCE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(33);
        let preference: u32 = 2;

        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &preference as *const _ as _,
            std::mem::size_of::<u32>() as u32,
        );

        let margins = MARGINS {
            cxLeftWidth: 0,
            cxRightWidth: 0,
            cyTopHeight: 0,
            cyBottomHeight: 0,
        };

        apply_window_colors(hwnd, palette);

        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);

        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
    }
}

pub unsafe fn install_wndproc(hwnd: HWND) -> Result<(), String> {
    unsafe {
        let result = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, custom_wndproc as *const () as isize);

        if result == 0 {
            let err = std::io::Error::last_os_error();
            return Err(format!("SetWindowLongPtrW failed: {}", err));
        }

        set_original_wndproc(std::mem::transmute::<isize, WNDPROC>(result));
        window_family::register_window(hwnd);

        if AddClipboardFormatListener(hwnd).is_err() {
            return Err("AddClipboardFormatListener failed".to_string());
        }

        mark_clipboard_dirty();
        Ok(())
    }
}

/* egui reports a pressed Ctrl+V only as clipboard text, so with files on the clipboard
nothing arrives until V is let go. The press is picked up here instead. */
fn is_paste_press(wparam: WPARAM, lparam: LPARAM) -> bool {
    let repeated = lparam.0 & (1 << 30) != 0;
    let held = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0 as i32) } < 0;
    let key = VIRTUAL_KEY(wparam.0 as u16);
    let (ctrl, shift) = (held(VK_CONTROL), held(VK_SHIFT));
    !repeated
        && !held(VK_MENU)
        && ((key == VK_V && ctrl && !shift) || (key == VK_INSERT && shift && !ctrl))
}

pub fn take_paste_press() -> bool {
    PASTE_PRESSED.swap(false, Ordering::AcqRel)
}

unsafe extern "system" fn custom_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_KEYDOWN && is_paste_press(wparam, lparam) {
        PASTE_PRESSED.store(true, Ordering::Release);
        request_repaint();
    }
    match msg {
        WM_CLOSE if RESIDENT.load(Ordering::Acquire) && !QUITTING.load(Ordering::Acquire) => {
            /* Gone from the screen at once; parking still draws a reset window
            before it is hidden, which nobody should see. */
            set_window_cloaked(hwnd, true);
            save_manual_window_size(hwnd);
            PARK_REQUESTED.store(true, Ordering::Release);
            request_repaint();
            LRESULT(0)
        }

        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR => unsafe {
            if let Some(result) = forward_active_shell_menu_message(msg, wparam, lparam) {
                result
            } else if let Some(orig) = get_original_wndproc() {
                CallWindowProcW(orig, hwnd, msg, wparam, lparam)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        },

        WM_COPYDATA => {
            let on_screen = unsafe { IsWindowVisible(hwnd) }.as_bool();
            if window_family::receive(hwnd, lparam, on_screen) {
                request_repaint();
                LRESULT(1)
            } else {
                LRESULT(0)
            }
        }
        /* Windows broadcasts "ImmersiveColorSet" when the app mode changes. */
        WM_SETTINGCHANGE => unsafe {
            let area = (lparam.0 as *const u16).as_ref().map(|first| {
                let start = first as *const u16;
                let len = (0..256).take_while(|&i| *start.add(i) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(start, len))
            });
            if area.as_deref() == Some("ImmersiveColorSet") {
                SYSTEM_THEME_CHANGED.store(true, Ordering::Release);
                request_repaint();
            }
            if let Some(orig) = get_original_wndproc() {
                CallWindowProcW(orig, hwnd, msg, wparam, lparam)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        },

        TAB_OVER_MESSAGE | TAB_LEFT_MESSAGE => {
            let x = if msg == TAB_OVER_MESSAGE {
                lparam.0 as i32
            } else {
                NO_TAB
            };
            TAB_OVER_X.store(x, Ordering::Release);
            request_repaint();
            LRESULT(0)
        }

        WM_CLIPBOARDUPDATE => {
            mark_clipboard_dirty();
            LRESULT(0)
        }

        WM_DEVICECHANGE => {
            mark_drive_cache_dirty();
            request_repaint();
            LRESULT(0)
        }

        WM_NCDESTROY => unsafe {
            let _ = RemoveClipboardFormatListener(hwnd);

            if let Some(orig) = get_original_wndproc() {
                CallWindowProcW(orig, hwnd, msg, wparam, lparam)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        },

        // Let winit update the scale factor, but avoid its resize while the
        // user is dragging the window across monitors. Replaying the latest
        // DPI value after the drag avoids the boundary oscillation/flicker.
        WM_DPICHANGED if IN_SIZE_MOVE.load(Ordering::Acquire) => {
            if let Ok(mut pending) = PENDING_DPI.lock() {
                *pending = Some(wparam);
            }
            LRESULT(0)
        }

        REAPPLY_DPI_MESSAGE => unsafe {
            let pending_dpi = PENDING_DPI
                .lock()
                .ok()
                .and_then(|mut pending| pending.take());
            if let Some(pending_wparam) = pending_dpi {
                let mut current_rect = RECT::default();
                if GetWindowRect(hwnd, &mut current_rect).is_ok() {
                    let pending_lparam = LPARAM((&current_rect as *const RECT) as isize);
                    if let Some(orig) = get_original_wndproc() {
                        return CallWindowProcW(
                            orig,
                            hwnd,
                            WM_DPICHANGED,
                            pending_wparam,
                            pending_lparam,
                        );
                    }
                }
            }
            LRESULT(0)
        },

        WM_CLOSE => {
            // Persist the final size before closing: this is the single
            // authoritative save, in physical pixels, that the next launch
            // restores via set_window_mode.
            save_manual_window_size(hwnd);

            unsafe {
                if let Some(orig) = get_original_wndproc() {
                    CallWindowProcW(orig, hwnd, msg, wparam, lparam)
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
        }

        WM_MOVING if MOVING_ONLY_TAB.load(Ordering::Acquire) => unsafe {
            only_tab_moved(hwnd);
            if let Some(orig) = get_original_wndproc() {
                CallWindowProcW(orig, hwnd, msg, wparam, lparam)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        },

        WM_EXITSIZEMOVE => {
            save_manual_window_size(hwnd);
            if MOVING_ONLY_TAB.swap(false, Ordering::AcqRel) {
                only_tab_dropped(hwnd);
            }

            unsafe {
                if let Some(orig) = get_original_wndproc() {
                    let result = CallWindowProcW(orig, hwnd, msg, wparam, lparam);
                    IN_SIZE_MOVE.store(false, Ordering::Release);

                    if PENDING_DPI
                        .lock()
                        .map(|pending| pending.is_some())
                        .unwrap_or(false)
                    {
                        let _ = PostMessageW(Some(hwnd), REAPPLY_DPI_MESSAGE, WPARAM(0), LPARAM(0));
                    }

                    result
                } else {
                    IN_SIZE_MOVE.store(false, Ordering::Release);
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
        }

        WM_ENTERSIZEMOVE => {
            IN_SIZE_MOVE.store(true, Ordering::Release);
            unsafe {
                if let Some(orig) = get_original_wndproc() {
                    CallWindowProcW(orig, hwnd, msg, wparam, lparam)
                } else {
                    DefWindowProcW(hwnd, msg, wparam, lparam)
                }
            }
        }

        WM_GETMINMAXINFO => {
            unsafe {
                let info = &mut *(lparam.0 as *mut MINMAXINFO);

                info.ptMinTrackSize.x = MIN_WIDTH;
                info.ptMinTrackSize.y = MIN_HEIGHT;

                let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                if !monitor.is_invalid() {
                    let mut monitor_info = MONITORINFO::default();
                    monitor_info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;

                    if GetMonitorInfoW(monitor, &mut monitor_info).as_bool() {
                        let work_area = monitor_info.rcWork;
                        let monitor_area = monitor_info.rcMonitor;

                        info.ptMaxPosition.x = work_area.left - monitor_area.left;
                        info.ptMaxPosition.y = work_area.top - monitor_area.top;
                        info.ptMaxSize.x = work_area.right - work_area.left;
                        info.ptMaxSize.y = work_area.bottom - work_area.top;
                    }
                }
            }

            LRESULT(0)
        }

        // Reserve the native resize frame outside the client area. This keeps
        // the resize band available to Windows without taking pixels away
        // from edge controls such as the vertical scrollbar. Maximized
        // windows need the same inset to avoid clipping their outer edge.
        /* Under Mica the GDI surface must stay black: in a frame-extended window
        black reads as "show the backdrop" behind the transparent swapchain. */
        WM_ERASEBKGND if crate::gui::explorer_style::mica_active() => {
            unsafe {
                let mut rect = RECT::default();
                if GetClientRect(hwnd, &mut rect).is_ok() {
                    let hdc =
                        windows::Win32::Graphics::Gdi::HDC(wparam.0 as *mut core::ffi::c_void);
                    let brush = windows::Win32::Graphics::Gdi::GetStockObject(
                        windows::Win32::Graphics::Gdi::BLACK_BRUSH,
                    );
                    windows::Win32::Graphics::Gdi::FillRect(
                        hdc,
                        &rect,
                        windows::Win32::Graphics::Gdi::HBRUSH(brush.0),
                    );
                }
            }
            LRESULT(1)
        }

        WM_NCCALCSIZE if wparam.0 != 0 => {
            unsafe {
                let params = &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS);
                let border = resize_border_thickness();
                let rect = &mut params.rgrc[0];
                rect.left += border;
                rect.right -= border;
                rect.bottom -= border;
                // Keep the custom title-bar controls flush with the top of
                // the window. A top inset creates a dead strip above them.
                if IsZoomed(hwnd).as_bool() {
                    rect.top += border;
                }
            }
            LRESULT(0)
        }

        WM_NCHITTEST => {
            let x = get_x_lparam(lparam);
            let y = get_y_lparam(lparam);

            unsafe {
                let mut client_rect = RECT::default();

                if GetClientRect(hwnd, &mut client_rect).is_err() {
                    return DefWindowProcW(hwnd, msg, wparam, lparam);
                }

                // Convert client top-left and bottom-right to screen coordinates.
                let mut top_left = POINT {
                    x: client_rect.left,
                    y: client_rect.top,
                };

                let mut bottom_right = POINT {
                    x: client_rect.right,
                    y: client_rect.bottom,
                };

                let _ = ClientToScreen(hwnd, &mut top_left);
                let _ = ClientToScreen(hwnd, &mut bottom_right);

                let client = RECT {
                    left: top_left.x,
                    top: top_left.y,
                    right: bottom_right.x,
                    bottom: bottom_right.y,
                };
                let scale = dpi_scale(GetDpiForWindow(hwnd));
                let caption = caption_buttons_rect(client, scale);

                // The resize band lives outside the client area, like a
                // normal decorated window, so it does not steal the outer
                // pixels of edge controls such as the vertical scrollbar.
                LRESULT(hit_test(
                    x,
                    y,
                    client,
                    resize_border_thickness(),
                    IsZoomed(hwnd).as_bool(),
                    caption,
                ) as _)
            }
        }

        _ => unsafe {
            if let Some(orig) = get_original_wndproc() {
                CallWindowProcW(orig, hwnd, msg, wparam, lparam)
            } else {
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
        },
    }
}

fn get_x_lparam(lparam: LPARAM) -> i32 {
    (lparam.0 & 0xFFFF) as i16 as i32
}

fn get_y_lparam(lparam: LPARAM) -> i32 {
    ((lparam.0 >> 16) & 0xFFFF) as i16 as i32
}

pub fn handle_draw_windows_buttons(
    i18n: &I18n,
    ui: &mut egui::Ui,
    hwnd: Option<HWND>,
    palette: &ThemePalette,
) {
    let old_item_spacing_x = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = 0.0;

    if let Some(hwnd) = hwnd {
        let is_maximized = unsafe { IsZoomed(hwnd).as_bool() };

        let maximize_icon = if is_maximized {
            AppIcon::Copy.regular()
        } else {
            AppIcon::Square.regular()
        };

        if clickable_windows_icon(ui, AppIcon::X.regular(), palette.tab_close_hover, palette)
            .on_hover_text(
                egui::RichText::new(i18n.tr("close"))
                    .size(palette.tooltip_text_size)
                    .color(palette.tooltip_text_color),
            )
            .clicked()
        {
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }

        if clickable_windows_icon(ui, maximize_icon, palette.primary, palette)
            .on_hover_text(
                egui::RichText::new(if is_maximized {
                    i18n.tr("restore")
                } else {
                    i18n.tr("maximize")
                })
                .size(palette.tooltip_text_size)
                .color(palette.tooltip_text_color),
            )
            .clicked()
        {
            toggle_window_fullscreen(hwnd);
        }

        if clickable_windows_icon(ui, AppIcon::Minus.regular(), palette.primary, palette)
            .on_hover_text(
                egui::RichText::new(i18n.tr("minimize"))
                    .size(palette.tooltip_text_size)
                    .color(palette.tooltip_text_color),
            )
            .clicked()
        {
            unsafe {
                let _ = ShowWindow(hwnd, SW_MINIMIZE);
            }
        }
    }
    ui.spacing_mut().item_spacing.x = old_item_spacing_x;
}

pub fn toggle_window_fullscreen(hwnd: HWND) {
    unsafe {
        let mut placement = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };

        if GetWindowPlacement(hwnd, &mut placement).is_ok() {
            if placement.showCmd == SW_SHOWMAXIMIZED.0 as u32 {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            } else {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            }
        }
    }
}

pub fn get_hwnd_from_frame(frame: &eframe::Frame) -> Option<HWND> {
    let handle = frame.window_handle().ok()?;
    let raw = handle.as_raw();

    match raw {
        RawWindowHandle::Win32(h) => {
            let val = h.hwnd.get();
            if val == 0 {
                None
            } else {
                Some(HWND(val as *mut std::ffi::c_void))
            }
        }
        _ => None,
    }
}

fn resize_and_center_window(hwnd: HWND, width: i32, height: i32) {
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);

        if monitor.is_invalid() {
            return;
        }

        let mut monitor_info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };

        if !GetMonitorInfoW(monitor, &mut monitor_info).as_bool() {
            return;
        }

        let work = monitor_info.rcWork;

        let x = work.left + ((work.right - work.left) - width) / 2;
        let y = work.top + ((work.bottom - work.top) - height) / 2;

        let _ = ShowWindow(hwnd, SW_RESTORE);

        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

// Multi-monitor safety net: a size remembered on one monitor can overflow
// the monitor the window actually opens on (e.g. 3360x2100 remembered,
// 2560x1600 primary). An oversized borderless window pushes ALL its resize
// edges off-screen, making it impossible to grab. Clamp once at startup so
// the window is fully inside its monitor's work area and always resizable.
pub fn clamp_window_to_monitor_work_area(hwnd: HWND) {
    unsafe {
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }

        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor.is_invalid() {
            return;
        }

        let mut info = MONITORINFO::default();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }

        let work = info.rcWork;
        let max_w = work.right - work.left;
        let max_h = work.bottom - work.top;
        let mut width = rect.right - rect.left;
        let mut height = rect.bottom - rect.top;
        if width <= 0 || height <= 0 || max_w <= 0 || max_h <= 0 {
            return;
        }
        if width > max_w {
            width = max_w;
        }
        if height > max_h {
            height = max_h;
        }

        let mut x = rect.left;
        let mut y = rect.top;
        if x < work.left {
            x = work.left;
        }
        if y < work.top {
            y = work.top;
        }
        if x + width > work.right {
            x = work.right - width;
        }
        if y + height > work.bottom {
            y = work.bottom - height;
        }

        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn set_window_mode(hwnd: HWND, mode: &WindowSizeMode) {
    match mode {
        WindowSizeMode::FullScreen => unsafe {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
        },

        WindowSizeMode::Custom { width, height } => {
            resize_and_center_window(hwnd, width.round() as i32, height.round() as i32);
        }
    }
}

// Restore the saved top-left position without changing the current size.
pub fn set_window_position(hwnd: HWND, x: i32, y: i32) {
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

// Resize the window while keeping its current top-left corner. Used for
// live width/height edits from the settings dialog: re-centering on every
// DragValue tick made the window visibly jump around the screen.
pub fn set_window_size_keep_origin(hwnd: HWND, width: f32, height: f32) {
    unsafe {
        // Ignore the request while maximized: SetWindowPos with a different
        // size would un-maximize the window.
        if IsZoomed(hwnd).as_bool() {
            return;
        }

        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }

        let _ = SetWindowPos(
            hwnd,
            None,
            rect.left,
            rect.top,
            width.round() as i32,
            height.round() as i32,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIENT: RECT = RECT {
        left: 100,
        top: 100,
        right: 1100,
        bottom: 700,
    };
    const RESIZE: i32 = 8;

    fn caption() -> RECT {
        caption_buttons_rect(CLIENT, 1.0)
    }

    fn hit(x: i32, y: i32, maximized: bool) -> u32 {
        hit_test(x, y, CLIENT, RESIZE, maximized, caption())
    }

    #[test]
    fn caption_rect_matches_drawn_buttons() {
        let r = caption();
        // SExplorer: Windows 11 caption buttons are 46 x 30 (three of them).
        assert_eq!(r.right - r.left, 138);
        assert_eq!(r.bottom - r.top, 30);
        assert_eq!(r.right, CLIENT.right);
        let r2 = caption_buttons_rect(CLIENT, 1.5);
        assert_eq!(r2.right - r2.left, 207);
        assert_eq!(r2.bottom - r2.top, 45);
    }

    #[test]
    fn top_band_over_caption_buttons_is_client() {
        // Top 8 px of Close/Max/Min must not start a resize.
        assert_eq!(hit(1050, 100, false), HTCLIENT);
        assert_eq!(hit(1050, 103, false), HTCLIENT);
        assert_eq!(hit(CLIENT.right - 138, 100, false), HTCLIENT);
    }

    #[test]
    fn top_band_elsewhere_still_resizes() {
        assert_eq!(hit(500, 100, false), HTTOP);
        assert_eq!(hit(500, 107, false), HTTOP);
        assert_eq!(hit(500, 108, false), HTCLIENT);
        assert_eq!(hit(CLIENT.right - 139, 100, false), HTTOP);
    }

    #[test]
    fn corners_and_edges() {
        assert_eq!(hit(95, 100, false), HTTOPLEFT);
        assert_eq!(hit(1105, 100, false), HTTOPRIGHT);
        assert_eq!(hit(95, 705, false), HTBOTTOMLEFT);
        assert_eq!(hit(1105, 705, false), HTBOTTOMRIGHT);
        assert_eq!(hit(95, 400, false), HTLEFT);
        assert_eq!(hit(1105, 400, false), HTRIGHT);
        assert_eq!(hit(500, 705, false), HTBOTTOM);
    }

    #[test]
    fn maximized_uses_outward_top_band() {
        assert_eq!(hit(500, 95, true), HTTOP);
        assert_eq!(hit(500, 101, true), HTCLIENT);
        assert_eq!(hit(1050, 105, true), HTCLIENT);
    }

    #[test]
    fn drag_area_and_content_are_client() {
        assert_eq!(hit(500, 120, false), HTCLIENT);
        assert_eq!(hit(500, 400, false), HTCLIENT);
    }

    #[test]
    fn dpi_scale_defaults_to_one() {
        assert_eq!(dpi_scale(0), 1.0);
        assert_eq!(dpi_scale(96), 1.0);
        assert_eq!(dpi_scale(144), 1.5);
    }

    #[test]
    fn dialog_size_is_clamped_to_window() {
        let small = egui::vec2(600.0, 400.0);
        assert_eq!(clamp_dialog_size([600.0, 550.0], small), [560.0, 360.0]);
        let big = egui::vec2(1920.0, 1080.0);
        assert_eq!(clamp_dialog_size([600.0, 550.0], big), [600.0, 550.0]);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/cascade.rs"]
mod cascade_tests;
