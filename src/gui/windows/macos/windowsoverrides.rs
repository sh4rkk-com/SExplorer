/* The native window layer on macOS: the same functions as the X11 layer in linux/, built on
what a Mac offers instead.

- A window is named by its CoreGraphics window number, which every process sees alike, as
  X11 window ids are on Linux. The window family's sockets are named after it.
- Positions are screen pixels, as on Linux: CoreGraphics points (top left of the main
  display) times the backing scale. The shared code turns egui points into such pixels.
  Window sizes in the settings are points, which is what they are on Linux at scale 1, so
  a window keeps its size on a Retina screen.
- This window is moved, sized, maximised and hidden by egui's viewport commands, which may
  be sent from any thread. Another SExplorer window is a process of its own and cannot be
  moved from here, so it is asked to do it itself through a control socket.
- Where windows are and which lies on top comes from CGWindowList, which needs no
  permission for bounds and numbers. */

use crate::core::indexer::{
    DEFAULT_WINDOW_SIZE, WindowSizeMode, load_app_settings, save_window_position, save_window_size,
    save_window_was_maximized,
};
use crate::core::window_family::{self, Bounds};
use crate::core::window_handle::HWND;
use eframe::egui;
use egui::{Context, ViewportCommand, ViewportId};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[path = "../linux/frameless.rs"]
mod frameless;
pub use frameless::*;

/* The screens' free areas in pixels, read on the main thread, where AppKit allows it. */
static WORK_AREAS: Mutex<Vec<Rect>> = Mutex::new(Vec::new());
/* The backing scale of the main screen; Retina screens have two pixels to a point. */
static SCALE_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/* CoreGraphics and CoreFoundation, as far as they are needed here. */
mod cg {
    use std::ffi::c_void;

    pub type CFTypeRef = *const c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct CGPoint {
        pub x: f64,
        pub y: f64,
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct CGRect {
        pub origin: CGPoint,
        pub size: CGPoint,
    }

    pub const ON_SCREEN_ONLY: u32 = 1 << 0;
    pub const INCLUDING_WINDOW: u32 = 1 << 3;
    pub const EXCLUDE_DESKTOP: u32 = 1 << 4;
    const NUMBER_SINT64: isize = 4;
    const COMBINED_SESSION: i32 = 0;
    const LEFT_BUTTON: u32 = 0;
    pub const FLAG_SHIFT: u64 = 0x0002_0000;
    pub const FLAG_CONTROL: u64 = 0x0004_0000;
    pub const FLAG_OPTION: u64 = 0x0008_0000;
    pub const FLAG_COMMAND: u64 = 0x0010_0000;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFTypeRef;
        fn CGRectMakeWithDictionaryRepresentation(dict: CFTypeRef, rect: *mut CGRect) -> bool;
        fn CGEventCreate(source: CFTypeRef) -> CFTypeRef;
        fn CGEventGetLocation(event: CFTypeRef) -> CGPoint;
        fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
        fn CGEventSourceFlagsState(state: i32) -> u64;
        static kCGWindowNumber: CFTypeRef;
        static kCGWindowBounds: CFTypeRef;
        static kCGWindowLayer: CFTypeRef;
        static kCGWindowOwnerPID: CFTypeRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFArrayGetCount(array: CFTypeRef) -> isize;
        fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
        fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        fn CFNumberGetValue(number: CFTypeRef, kind: isize, value: *mut c_void) -> bool;
        fn CFRelease(object: CFTypeRef);
    }

    pub struct WindowInfo {
        pub number: u32,
        pub pid: i64,
        pub layer: i64,
        pub bounds: CGRect,
    }

    fn number_in(dict: CFTypeRef, key: CFTypeRef) -> Option<i64> {
        let value = unsafe { CFDictionaryGetValue(dict, key) };
        let mut out = 0i64;
        (!value.is_null()
            && unsafe { CFNumberGetValue(value, NUMBER_SINT64, (&raw mut out).cast()) })
        .then_some(out)
    }

    /* The windows asked for, the one on top first. */
    pub fn windows(option: u32, relative_to: u32) -> Vec<WindowInfo> {
        let list = unsafe { CGWindowListCopyWindowInfo(option, relative_to) };
        if list.is_null() {
            return Vec::new();
        }
        let mut found = Vec::new();
        for at in 0..unsafe { CFArrayGetCount(list) } {
            let dict = unsafe { CFArrayGetValueAtIndex(list, at) };
            let mut bounds = CGRect::default();
            let bounds_dict = unsafe { CFDictionaryGetValue(dict, kCGWindowBounds) };
            if bounds_dict.is_null()
                || !unsafe { CGRectMakeWithDictionaryRepresentation(bounds_dict, &mut bounds) }
            {
                continue;
            }
            let (Some(number), Some(pid)) = (
                number_in(dict, unsafe { kCGWindowNumber }),
                number_in(dict, unsafe { kCGWindowOwnerPID }),
            ) else {
                continue;
            };
            found.push(WindowInfo {
                number: number as u32,
                pid,
                layer: number_in(dict, unsafe { kCGWindowLayer }).unwrap_or(0),
                bounds,
            });
        }
        unsafe { CFRelease(list) };
        found
    }

    /* The mouse, in points from the top left of the main display. */
    pub fn mouse() -> Option<CGPoint> {
        let event = unsafe { CGEventCreate(std::ptr::null()) };
        if event.is_null() {
            return None;
        }
        let at = unsafe { CGEventGetLocation(event) };
        unsafe { CFRelease(event) };
        Some(at)
    }

    pub fn left_button_down() -> bool {
        unsafe { CGEventSourceButtonState(COMBINED_SESSION, LEFT_BUTTON) }
    }

    pub fn modifier_flags() -> u64 {
        unsafe { CGEventSourceFlagsState(COMBINED_SESSION) }
    }
}

/* Pixels to a point on the main screen, also before any window exists. */
pub fn startup_scale() -> f32 {
    let known = f32::from_bits(SCALE_BITS.load(Ordering::Acquire));
    if known > 0.0 {
        return known;
    }
    refresh_screens();
    let known = f32::from_bits(SCALE_BITS.load(Ordering::Acquire));
    if known > 0.0 { known } else { 2.0 }
}

fn scale() -> f64 {
    startup_scale() as f64
}

fn pixels(rect: cg::CGRect) -> Rect {
    let s = scale();
    let (left, top) = (rect.origin.x * s, rect.origin.y * s);
    Rect {
        left: left.round() as i32,
        top: top.round() as i32,
        right: (left + rect.size.x * s).round() as i32,
        bottom: (top + rect.size.y * s).round() as i32,
    }
}

/* Reads the screens again. AppKit only answers on the main thread; elsewhere the last
reading stays. */
fn refresh_screens() {
    use objc2_app_kit::NSScreen;
    let Some(main_thread) = objc2::MainThreadMarker::new() else {
        return;
    };
    let screens = NSScreen::screens(main_thread);
    let Some(first) = screens.firstObject() else {
        return;
    };
    let scale = first.backingScaleFactor();
    SCALE_BITS.store((scale as f32).to_bits(), Ordering::Release);
    /* AppKit counts from the bottom of the main screen, CoreGraphics from its top. */
    let height = first.frame().size.height;
    let areas = screens
        .iter()
        .map(|screen| {
            let free = screen.visibleFrame();
            pixels(cg::CGRect {
                origin: cg::CGPoint {
                    x: free.origin.x,
                    y: height - free.origin.y - free.size.height,
                },
                size: cg::CGPoint {
                    x: free.size.width,
                    y: free.size.height,
                },
            })
        })
        .collect();
    if let Ok(mut known) = WORK_AREAS.lock() {
        *known = areas;
    }
}

/* The free part of the screen under this point: no menu bar, no Dock. */
fn work_area(x: i32, y: i32) -> Option<Rect> {
    refresh_screens();
    let areas = WORK_AREAS.lock().ok()?;
    areas
        .iter()
        .find(|area| area.contains(x, y))
        .or_else(|| areas.first())
        .copied()
}

fn pointer() -> Option<(i32, i32)> {
    let at = cg::mouse()?;
    let s = scale();
    Some(((at.x * s).round() as i32, (at.y * s).round() as i32))
}

fn rect_of(hwnd: HWND) -> Option<Rect> {
    cg::windows(cg::INCLUDING_WINDOW, hwnd.x11())
        .into_iter()
        .find(|window| window.number == hwnd.x11())
        .map(|window| pixels(window.bounds))
}

fn own() -> HWND {
    HWND::from_x11(OWN.load(Ordering::Acquire))
}

/* This process's window, once it is known. */
pub fn own_window() -> Option<HWND> {
    Some(own()).filter(|hwnd| hwnd.x11() != 0)
}

fn is_own(hwnd: HWND) -> bool {
    hwnd.x11() != 0 && hwnd == own()
}

/* What one SExplorer window asks of another, or of itself. */
#[derive(Debug, Clone, PartialEq)]
enum Command {
    Move(i32, i32),
    Size(i32, i32),
    Maximize(bool),
    FullScreen(bool),
    Minimize,
    Hide(bool),
    Float(bool),
    Activate,
    TabOver(Option<i32>),
}

impl Command {
    fn line(&self) -> String {
        match self {
            Command::Move(x, y) => format!("move {x} {y}"),
            Command::Size(w, h) => format!("size {w} {h}"),
            Command::Maximize(on) => format!("max {}", u8::from(*on)),
            Command::FullScreen(on) => format!("full {}", u8::from(*on)),
            Command::Minimize => "min".into(),
            Command::Hide(on) => format!("hide {}", u8::from(*on)),
            Command::Float(on) => format!("float {}", u8::from(*on)),
            Command::Activate => "activate".into(),
            Command::TabOver(Some(x)) => format!("over {x}"),
            Command::TabOver(None) => "over none".into(),
        }
    }

    fn parse(line: &str) -> Option<Self> {
        let words: Vec<&str> = line.split_whitespace().collect();
        let int = |at: usize| words.get(at)?.parse::<i32>().ok();
        let on = || words.get(1).map(|word| *word == "1");
        Some(match *words.first()? {
            "move" => Command::Move(int(1)?, int(2)?),
            "size" => Command::Size(int(1)?, int(2)?),
            "max" => Command::Maximize(on()?),
            "full" => Command::FullScreen(on()?),
            "min" => Command::Minimize,
            "hide" => Command::Hide(on()?),
            "float" => Command::Float(on()?),
            "activate" => Command::Activate,
            "over" => Command::TabOver(int(1)),
            _ => return None,
        })
    }
}

/* Carries a command out on this window. egui takes viewport commands from any thread. */
fn apply(command: Command) {
    if let Command::TabOver(x) = command {
        TAB_OVER_X.store(x.unwrap_or(NO_TAB), Ordering::Release);
        request_repaint();
        return;
    }
    let Some(ctx) = context() else { return };
    let ppp = ctx.pixels_per_point();
    let send = |command| ctx.send_viewport_cmd_to(ViewportId::ROOT, command);
    match command {
        Command::Move(x, y) => send(ViewportCommand::OuterPosition(egui::pos2(
            x as f32 / ppp,
            y as f32 / ppp,
        ))),
        Command::Size(w, h) => send(ViewportCommand::InnerSize(egui::vec2(
            w.max(1) as f32 / ppp,
            h.max(1) as f32 / ppp,
        ))),
        Command::Maximize(on) => send(ViewportCommand::Maximized(on)),
        Command::FullScreen(on) => {
            FULL_SCREEN.store(on, Ordering::Release);
            send(ViewportCommand::Fullscreen(on));
        }
        Command::Minimize => send(ViewportCommand::Minimized(true)),
        Command::Hide(on) => send(ViewportCommand::Visible(!on)),
        Command::Float(on) => send(ViewportCommand::WindowLevel(if on {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        })),
        Command::Activate => {
            send(ViewportCommand::Visible(true));
            send(ViewportCommand::Focus);
        }
        Command::TabOver(_) => {}
    }
    ctx.request_repaint();
}

fn control_dir() -> Option<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let dir = dirs::cache_dir()?.join("sexplorer-control");
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .ok()?;
    Some(dir)
}

fn control_socket(window: u32) -> Option<PathBuf> {
    Some(control_dir()?.join(format!("c-{window}.sock")))
}

/* To this window it is done at once; another one is asked through its socket. */
fn command(hwnd: HWND, command: Command) {
    if is_own(hwnd) {
        return apply(command);
    }
    let sent = control_socket(hwnd.x11())
        .and_then(|path| UnixStream::connect(path).ok())
        .and_then(|mut stream| writeln!(stream, "{}", command.line()).ok());
    if sent.is_none() && hwnd.x11() != 0 && own().x11() == 0 {
        /* Before the window is known, everything asked is about this one. */
        apply(command);
    }
}

fn listen(window: u32) {
    let Some(path) = control_socket(window) else {
        return;
    };
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        return;
    };
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                if let Some(command) = Command::parse(&line) {
                    apply(command);
                }
            }
        }
    });
}

/* The clipboard and the light or dark choice have no events that reach a thread of ours;
asking twice a second costs next to nothing. */
fn watch_system() {
    std::thread::spawn(|| {
        let mut clipboard = crate::core::apple::pasteboard_change_count();
        let mut dark = crate::core::apple::is_dark_mode();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let now = crate::core::apple::pasteboard_change_count();
            if now != clipboard {
                clipboard = now;
                mark_clipboard_dirty();
                request_repaint();
            }
            let now = crate::core::apple::is_dark_mode();
            if now != dark {
                dark = now;
                SYSTEM_THEME_CHANGED.store(true, Ordering::Release);
                request_repaint();
            }
        }
    });
}

/* Nothing to choose between on a Mac. */
pub fn prefer_x11() {}

/* The free area of the screen the mouse is on, in points: the window does not exist yet. */
pub fn screen_size() -> Option<(f32, f32)> {
    let (x, y) = pointer().unwrap_or((0, 0));
    let area = work_area(x, y)?;
    let s = startup_scale();
    Some((area.width() as f32 / s, area.height() as f32 / s))
}

pub fn set_egui_ctx(ctx: &Context) {
    ctx.options_mut(|options| {
        options.input_options.max_double_click_delay = double_click_seconds();
    });
    if let Ok(mut guard) = EGUI_CTX.write() {
        *guard = Some(ctx.clone());
    }
}

pub fn double_click_seconds() -> f64 {
    objc2_app_kit::NSEvent::doubleClickInterval().clamp(0.1, 5.0)
}

/* Option copies and Command moves in Finder; Control and Shift do as on the other systems. */
pub fn drop_modifier_keys() -> (bool, bool) {
    let flags = cg::modifier_flags();
    (
        flags & (cg::FLAG_CONTROL | cg::FLAG_OPTION) != 0,
        flags & (cg::FLAG_SHIFT | cg::FLAG_COMMAND) != 0,
    )
}

pub fn get_hwnd_from_frame(frame: &eframe::Frame) -> Option<HWND> {
    let RawWindowHandle::AppKit(handle) = frame.window_handle().ok()?.as_raw() else {
        return None;
    };
    let view: &objc2_app_kit::NSView = unsafe { handle.ns_view.cast().as_ref() };
    let number = view.window()?.windowNumber();
    refresh_screens();
    u32::try_from(number)
        .ok()
        .filter(|n| *n != 0)
        .map(HWND::from_x11)
}

/* This window counts before macOS lists it, while it is still being placed. */
pub fn window_exists(hwnd: HWND) -> bool {
    is_own(hwnd) || rect_of(hwnd).is_some()
}

pub fn attach(hwnd: HWND) {
    window_family::register_window(hwnd);
    attach_alone(hwnd);
}

/* Starts listening for what happens outside of the window, for one without tabs. */
pub fn attach_alone(hwnd: HWND) {
    if OWN.swap(hwnd.x11(), Ordering::AcqRel) != 0 {
        return;
    }
    listen(hwnd.x11());
    deliver_waiting();
    watch_system();
    crate::core::drives::watch_mounts(request_repaint);
}

pub fn announce_tab_over_strip(hwnd: HWND, screen_x: Option<i32>) {
    command(hwnd, Command::TabOver(screen_x));
}

/* The SExplorer window whose tab strip is at this point, with nothing lying over it. */
pub fn tab_strip_at(at_x: i32, at_y: i32, ignored: Option<HWND>) -> Option<HWND> {
    for window in cg::windows(cg::ON_SCREEN_ONLY | cg::EXCLUDE_DESKTOP, 0) {
        /* Menus, the Dock and the like lie on higher layers. */
        if window.layer != 0 || ignored.is_some_and(|hwnd| hwnd.x11() == window.number) {
            continue;
        }
        let mut rect = pixels(window.bounds);
        if !rect.contains(at_x, at_y) {
            continue;
        }
        let height = crate::gui::explorer_style::TAB_STRIP_HEIGHT * scale() as f32;
        rect.bottom = rect.top + height.round() as i32;
        let hwnd = HWND::from_x11(window.number);
        let hit =
            window.pid > 0 && rect.contains(at_x, at_y) && window_family::is_family_window(hwnd);
        return hit.then_some(hwnd);
    }
    None
}

pub fn mouse_held_at() -> Option<(i32, i32)> {
    cg::left_button_down().then(pointer).flatten()
}

pub fn client_origin(hwnd: HWND) -> Option<(i32, i32)> {
    let rect = rect_of(hwnd)?;
    Some((rect.left, rect.top))
}

pub fn cursor_client_pos(hwnd: HWND) -> Option<(i32, i32)> {
    let (left, top) = client_origin(hwnd)?;
    let (x, y) = pointer()?;
    Some((x - left, y - top))
}

pub fn cursor_is_inside(hwnd: HWND) -> bool {
    match (rect_of(hwnd), pointer()) {
        (Some(rect), Some((x, y))) => rect.contains(x, y),
        _ => true,
    }
}

/* This window knows from egui; another one fills the free area of its screen. */
pub fn is_maximized(hwnd: HWND) -> bool {
    if is_own(hwnd)
        && let Some(ctx) = context()
    {
        return ctx.input(|input| input.viewport().maximized.unwrap_or(false));
    }
    let Some(rect) = rect_of(hwnd) else {
        return false;
    };
    work_area(rect.left, rect.top).is_some_and(|area| {
        let near = |a: i32, b: i32| (a - b).abs() <= 2;
        near(rect.left, area.left)
            && near(rect.top, area.top)
            && near(rect.width(), area.width())
            && near(rect.height(), area.height())
    })
}

pub fn set_maximized(hwnd: HWND, on: bool) {
    command(hwnd, Command::Maximize(on));
}

fn is_full_screen(hwnd: HWND) -> bool {
    if is_own(hwnd)
        && let Some(ctx) = context()
    {
        return ctx.input(|input| input.viewport().fullscreen.unwrap_or(false));
    }
    false
}

/* The caption button: out of full screen first, as a maximised window would not show. */
pub fn toggle_window_fullscreen(hwnd: HWND) {
    if is_full_screen(hwnd) {
        toggle_full_screen(hwnd);
    } else {
        set_maximized(hwnd, !is_maximized(hwnd));
    }
}

pub fn toggle_full_screen(hwnd: HWND) {
    command(hwnd, Command::FullScreen(!is_full_screen(hwnd)));
}

pub fn minimize_window(hwnd: HWND) {
    command(hwnd, Command::Minimize);
}

pub fn close_window(_hwnd: HWND) {
    if let Some(ctx) = context() {
        ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Close);
    }
}

pub fn normal_bounds(hwnd: HWND) -> Option<(Bounds, (i32, i32))> {
    let rect = rect_of(hwnd)?;
    let mut bounds = Bounds {
        x: rect.left,
        y: rect.top,
        width: rect.width(),
        height: rect.height(),
    };
    if is_maximized(hwnd) {
        let (width, height) = match load_app_settings().5 {
            WindowSizeMode::Custom { width, height } => (width, height),
            WindowSizeMode::FullScreen => DEFAULT_WINDOW_SIZE,
        };
        let s = startup_scale();
        (bounds.width, bounds.height) = ((width * s) as i32, (height * s) as i32);
    }
    Some((bounds, (0, 0)))
}

pub fn stop_floating(hwnd: HWND) {
    set_window_cloaked(hwnd, false);
    command(hwnd, Command::Float(false));
}

pub fn hide_window(hwnd: HWND) {
    set_window_cloaked(hwnd, true);
}

pub fn match_maximized(hwnd: HWND, maximized: bool) {
    if is_maximized(hwnd) != maximized {
        set_maximized(hwnd, maximized);
    }
}

pub fn set_window_cloaked(hwnd: HWND, cloaked: bool) {
    command(hwnd, Command::Hide(cloaked));
}

/* Like File Explorer, a new window never lies exactly over another one. */
pub fn cascade_window(hwnd: HWND) {
    let Some((bounds, _)) = normal_bounds(hwnd) else {
        return;
    };
    let Some(work) = work_area(bounds.x, bounds.y) else {
        return;
    };
    let step = (CASCADE_STEP * scale() as f32).round() as i32;
    let (x, y) = free_spot(bounds, step, &window_places(), work);
    if (x, y) != (bounds.x, bounds.y) {
        set_window_position(hwnd, x, y);
    }
}

pub fn set_window_position(hwnd: HWND, x: i32, y: i32) {
    command(hwnd, Command::Move(x, y));
}

/* The size chosen in the settings, in points. */
pub fn set_window_size_keep_origin(hwnd: HWND, width: f32, height: f32) {
    if !is_maximized(hwnd) {
        let s = startup_scale();
        let (width, height) = ((width * s).round() as i32, (height * s).round() as i32);
        command(hwnd, Command::Size(width, height));
    }
}

pub fn set_window_mode(hwnd: HWND, mode: &WindowSizeMode) {
    let WindowSizeMode::Custom { width, height } = mode else {
        return set_maximized(hwnd, true);
    };
    if is_maximized(hwnd) {
        set_maximized(hwnd, false);
    }
    let s = startup_scale();
    let (width, height) = ((width * s).round() as i32, (height * s).round() as i32);
    command(hwnd, Command::Size(width, height));
    if let Some(area) = pointer().and_then(|(x, y)| work_area(x, y)) {
        command(
            hwnd,
            Command::Move(
                area.left + (area.width() - width) / 2,
                area.top + (area.height() - height) / 2,
            ),
        );
    }
}

pub fn place_new_window(
    hwnd: HWND,
    mode: &WindowSizeMode,
    position: Option<(i32, i32)>,
    maximized: bool,
) {
    let size = match mode {
        WindowSizeMode::Custom { width, height } => (*width, *height),
        WindowSizeMode::FullScreen => DEFAULT_WINDOW_SIZE,
    };
    let s = startup_scale();
    let size = (size.0 * s, size.1 * s);
    let Some(work) = position.or_else(pointer).and_then(|(x, y)| work_area(x, y)) else {
        return;
    };
    let mut bounds = start_bounds(size, position, work);
    if !maximized {
        let step = (CASCADE_STEP * scale() as f32).round() as i32;
        (bounds.x, bounds.y) = free_spot(bounds, step, &window_places(), work);
    }
    command(hwnd, Command::Size(bounds.width, bounds.height));
    command(hwnd, Command::Move(bounds.x, bounds.y));
    if maximized {
        set_maximized(hwnd, true);
    }
}

/* A place and size remembered from another screen must not put the window out of reach. */
pub fn clamp_window_to_monitor_work_area(hwnd: HWND) {
    let Some(rect) = rect_of(hwnd) else { return };
    let Some(work) = work_area(rect.left, rect.top) else {
        return;
    };
    let width = rect.width().min(work.width());
    let height = rect.height().min(work.height());
    let left = rect
        .left
        .clamp(work.left, (work.right - width).max(work.left));
    let top = rect
        .top
        .clamp(work.top, (work.bottom - height).max(work.top));
    command(hwnd, Command::Size(width.max(1), height.max(1)));
    command(hwnd, Command::Move(left, top));
}

pub fn save_manual_window_size(hwnd: HWND) {
    let Some(rect) = rect_of(hwnd) else { return };
    let maximized = is_maximized(hwnd);
    save_window_was_maximized(maximized);
    let fills_screen = maximized || is_full_screen(hwnd);
    if !fills_screen && rect.width() > 0 && rect.height() > 0 {
        let s = startup_scale();
        save_window_position(rect.left, rect.top);
        save_window_size(rect.width() as f32 / s, rect.height() as f32 / s);
    }
}

/* Folders that macOS asks this app to open: a double-click where SExplorer opens folders,
`open -a SExplorer folder`, or "Show in Finder" from another program once SExplorer is the
file viewer. They come as an Apple Event, not on the command line. The first ones, while the
window that was started for them is still new, go into that window; later ones get a window
of their own, as a new process does on Linux. */
mod open_documents {
    use super::*;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol};
    use objc2::{AnyThread, define_class, msg_send, sel};
    use std::time::Instant;

    const CORE_EVENTS: u32 = u32::from_be_bytes(*b"aevt");
    const OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
    const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
    const FILE_URL: u32 = u32::from_be_bytes(*b"furl");
    /* Long enough for macOS to hand over what it started the app for. */
    const STARTING: Duration = Duration::from_secs(5);

    pub(super) static STARTED: Mutex<Option<Instant>> = Mutex::new(None);
    /* Folders for this window that came before the window was known. */
    pub(super) static WAITING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

    define_class!(
        #[unsafe(super(NSObject))]
        #[name = "SExplorerOpenDocuments"]
        pub(super) struct Handler;

        unsafe impl NSObjectProtocol for Handler {}

        impl Handler {
            /* AppKit puts its own handlers in place while it starts; ours goes over them
            right after, before any event is handed out. */
            #[unsafe(method(willFinishLaunching:))]
            fn will_finish_launching(&self, _note: &AnyObject) {
                let manager: Retained<AnyObject> =
                    unsafe { msg_send![objc2::class!(NSAppleEventManager), sharedAppleEventManager] };
                let _: () = unsafe {
                    msg_send![&*manager,
                        setEventHandler: self,
                        andSelector: sel!(openDocuments:withReply:),
                        forEventClass: CORE_EVENTS,
                        andEventID: OPEN_DOCUMENTS]
                };
            }

            #[unsafe(method(openDocuments:withReply:))]
            fn open_documents(&self, event: &AnyObject, _reply: &AnyObject) {
                let paths = paths_in(event);
                if !paths.is_empty() {
                    arrived(paths);
                }
            }
        }
    );

    fn paths_in(event: &AnyObject) -> Vec<PathBuf> {
        let list: Option<Retained<AnyObject>> =
            unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
        let Some(list) = list else {
            return Vec::new();
        };
        let count: isize = unsafe { msg_send![&*list, numberOfItems] };
        /* A single item comes without a list around it. */
        let items: Vec<Retained<AnyObject>> = if count == 0 {
            vec![list]
        } else {
            (1..=count)
                .filter_map(|at| unsafe { msg_send![&*list, descriptorAtIndex: at] })
                .collect()
        };
        items
            .iter()
            .filter_map(|item| {
                let url: Option<Retained<AnyObject>> =
                    unsafe { msg_send![&**item, coerceToDescriptorType: FILE_URL] };
                /* The address as UTF-8 bytes; macOS sends a bookmark that turns into it. */
                let data: Retained<objc2_foundation::NSData> = unsafe { msg_send![&*url?, data] };
                let text = String::from_utf8(data.to_vec()).ok()?;
                crate::core::utils::clipboard::parse_uris(&text).pop()
            })
            .collect()
    }

    /* Folders are opened; a file ("Show in Finder") is shown in its folder. */
    fn arrived(paths: Vec<PathBuf>) {
        let starting = STARTED
            .lock()
            .ok()
            .and_then(|mut started| started.take())
            .is_some_and(|started| started.elapsed() < STARTING);
        let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) =
            paths.into_iter().partition(|path| path.is_dir());
        if !starting {
            for file in &files {
                window_family::open_window_at(file);
            }
            if !folders.is_empty() {
                window_family::open_window(folders);
            }
            return;
        }
        /* The window that was started for them is new and still empty. */
        let mut paths = folders;
        paths.extend(
            files
                .iter()
                .filter_map(|file| file.parent().map(Path::to_path_buf)),
        );
        paths.dedup();
        match own_window() {
            Some(_) => window_family::open_here(paths),
            None => {
                if let Ok(mut waiting) = WAITING.lock() {
                    waiting.extend(paths);
                }
            }
        }
    }

    pub(super) fn listen(started_with_folders: bool) {
        if !started_with_folders && let Ok(mut started) = STARTED.lock() {
            *started = Some(Instant::now());
        }
        let handler: Retained<Handler> = unsafe { msg_send![Handler::alloc(), init] };
        let center: Retained<AnyObject> =
            unsafe { msg_send![objc2::class!(NSNotificationCenter), defaultCenter] };
        let name =
            objc2_foundation::NSString::from_str("NSApplicationWillFinishLaunchingNotification");
        let nothing: Option<&AnyObject> = None;
        let _: () = unsafe {
            msg_send![&*center,
                addObserver: &*handler,
                selector: sel!(willFinishLaunching:),
                name: &*name,
                object: nothing]
        };
        /* Needed for as long as the app runs. */
        std::mem::forget(handler);
    }
}

/* Before the event loop starts. Folders given on the command line are opened already;
then later requests each get a window of their own. */
pub fn listen_for_open_documents(started_with_folders: bool) {
    open_documents::listen(started_with_folders);
}

/* Folders that arrived before this window was known go into it now. */
fn deliver_waiting() {
    let paths = open_documents::WAITING
        .lock()
        .map(|mut waiting| std::mem::take(&mut *waiting))
        .unwrap_or_default();
    if !paths.is_empty() {
        window_family::open_here(paths);
    }
}

/* Brings another SExplorer window to the front, as clicking it would. */
pub fn activate(hwnd: HWND) {
    command(hwnd, Command::Activate);
}

#[cfg(test)]
#[path = "../../../../tests/unit/macos_windows.rs"]
mod tests;
