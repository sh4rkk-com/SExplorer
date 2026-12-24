/* The native window layer on Linux: X11 requests for what egui has no command for, and a
thread that listens for changes the window must follow. A Wayland session runs SExplorer
through XWayland, because file drags, window positions and the file clipboard need it. */

use crate::core::indexer::{
    DEFAULT_WINDOW_SIZE, WindowSizeMode, load_app_settings, save_window_position, save_window_size,
    save_window_was_maximized,
};
use crate::core::window_family::{self, Bounds};
use crate::core::window_handle::HWND;
use eframe::egui;
use egui::{Context, ViewportCommand};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::sync::LazyLock;
use std::sync::atomic::Ordering;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

#[path = "frameless.rs"]
mod frameless;
pub use frameless::*;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_WM_STATE,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_MAXIMIZED_VERT,
        _NET_WM_STATE_HIDDEN,
        _NET_WM_STATE_ABOVE,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_WINDOW_OPACITY,
        _NET_WM_DESKTOP,
        _NET_CURRENT_DESKTOP,
        _NET_ACTIVE_WINDOW,
        _NET_WORKAREA,
        _NET_CLIENT_LIST_STACKING,
        WM_CHANGE_STATE,
        CLIPBOARD,
        SEXPLORER_TAB_OVER,
        _XSETTINGS_S0,
        _XSETTINGS_SETTINGS,
    }
}

pub struct X {
    c: RustConnection,
    root: Window,
    a: Atoms,
}

type Answer<T> = Result<T, Box<dyn std::error::Error>>;

fn connect() -> Answer<X> {
    let (c, screen) = x11rb::connect(None)?;
    let root = c.setup().roots[screen].root;
    let a = Atoms::new(&c)?.reply()?;
    Ok(X { c, root, a })
}

static X11: LazyLock<Option<X>> = LazyLock::new(|| {
    connect()
        .inspect_err(|err| eprintln!("No X11 display: {err}"))
        .ok()
});

fn x() -> Option<&'static X> {
    X11.as_ref()
}

/* A window that has just gone makes requests fail; that is never worth more than None. */
fn with<T>(run: impl FnOnce(&X) -> Answer<T>) -> Option<T> {
    let x = x()?;
    let result = run(x).ok();
    let _ = x.c.flush();
    result
}

impl X {
    fn cardinals(&self, window: Window, property: Atom) -> Answer<Vec<u32>> {
        let reply = self
            .c
            .get_property(false, window, property, AtomEnum::ANY, 0, 4096)?
            .reply()?;
        Ok(reply.value32().map(Iterator::collect).unwrap_or_default())
    }

    fn rect(&self, window: Window) -> Answer<Rect> {
        let size = self.c.get_geometry(window)?.reply()?;
        let at = self
            .c
            .translate_coordinates(window, self.root, 0, 0)?
            .reply()?;
        let (left, top) = (i32::from(at.dst_x), i32::from(at.dst_y));
        Ok(Rect {
            left,
            top,
            right: left + i32::from(size.width),
            bottom: top + i32::from(size.height),
        })
    }

    fn has_state(&self, window: Window, states: &[Atom]) -> bool {
        self.cardinals(window, self.a._NET_WM_STATE)
            .is_ok_and(|set| states.iter().all(|state| set.contains(state)))
    }

    /* A request to the window manager about a window. */
    fn ask_manager(&self, window: Window, kind: Atom, data: [u32; 5]) -> Answer<()> {
        self.c.send_event(
            false,
            self.root,
            EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            ClientMessageEvent::new(32, window, kind, data),
        )?;
        Ok(())
    }

    /* The part of the monitor under this point that panels leave free. */
    fn work_area(&self, x: i32, y: i32) -> Answer<Rect> {
        let monitors = self
            .c
            .randr_get_monitors(self.root, true)?
            .reply()?
            .monitors;
        let rects: Vec<Rect> = monitors
            .iter()
            .map(|m| Rect {
                left: m.x.into(),
                top: m.y.into(),
                right: i32::from(m.x) + i32::from(m.width),
                bottom: i32::from(m.y) + i32::from(m.height),
            })
            .collect();
        let primary = monitors.iter().position(|m| m.primary).unwrap_or(0);
        let monitor = rects
            .iter()
            .find(|rect| rect.contains(x, y))
            .or_else(|| rects.get(primary))
            .copied()
            .ok_or("no monitor")?;
        let desktop = self
            .cardinals(self.root, self.a._NET_CURRENT_DESKTOP)?
            .first()
            .copied()
            .unwrap_or(0) as usize;
        let areas = self.cardinals(self.root, self.a._NET_WORKAREA)?;
        let areas = areas.as_chunks::<4>().0;
        let Some(area) = areas.get(desktop).or(areas.first()) else {
            return Ok(monitor);
        };
        let (left, top) = (area[0] as i32, area[1] as i32);
        let free = monitor.overlap(&Rect {
            left,
            top,
            right: left + area[2] as i32,
            bottom: top + area[3] as i32,
        });
        Ok(if free.width() > 0 && free.height() > 0 {
            free
        } else {
            monitor
        })
    }
}

/* Window sizes are pixels here, and so is what main() is given. */
pub fn startup_scale() -> f32 {
    1.0
}

/* Before the first window: XWayland is used where there is a choice. */
pub fn prefer_x11() {
    if std::env::var_os("DISPLAY").is_some() {
        /* No other thread runs yet. */
        unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
    }
}

/* The free area of the monitor the mouse is on. */
pub fn screen_size() -> Option<(f32, f32)> {
    let area = with(|x| {
        let pointer = x.c.query_pointer(x.root)?.reply()?;
        x.work_area(pointer.root_x.into(), pointer.root_y.into())
    })?;
    Some((area.width() as f32, area.height() as f32))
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
    static SECONDS: LazyLock<f64> = LazyLock::new(|| {
        crate::core::desktop_entries::gsetting(
            "org.cinnamon.desktop.peripherals.mouse",
            "double-click",
        )
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|ms| (100.0..=5000.0).contains(ms))
        .unwrap_or(400.0)
            / 1000.0
    });
    *SECONDS
}

pub fn drop_modifier_keys() -> (bool, bool) {
    with(|x| {
        let mask = x.c.query_pointer(x.root)?.reply()?.mask;
        Ok((
            mask.contains(KeyButMask::CONTROL),
            mask.contains(KeyButMask::SHIFT),
        ))
    })
    .unwrap_or_default()
}

pub fn get_hwnd_from_frame(frame: &eframe::Frame) -> Option<HWND> {
    match frame.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(handle) => Some(HWND::from_x11(handle.window as u32)),
        RawWindowHandle::Xcb(handle) => Some(HWND::from_x11(handle.window.get())),
        _ => None,
    }
}

pub fn window_exists(hwnd: HWND) -> bool {
    with(|x| Ok(x.c.get_window_attributes(hwnd.x11())?.reply().is_ok())).unwrap_or(false)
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
    let window = hwnd.x11();
    std::thread::spawn(move || {
        if let Err(err) = listen(window) {
            eprintln!("Changes outside of the window go unnoticed: {err}");
        }
    });
    crate::core::drives::watch_mounts(request_repaint);
}

fn listen(window: Window) -> Answer<()> {
    let x = connect()?;
    x.c.change_window_attributes(
        window,
        &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )?;
    x.c.xfixes_query_version(5, 0)?.reply()?;
    x.c.xfixes_select_selection_input(
        x.root,
        x.a.CLIPBOARD,
        SelectionEventMask::SET_SELECTION_OWNER
            | SelectionEventMask::SELECTION_WINDOW_DESTROY
            | SelectionEventMask::SELECTION_CLIENT_CLOSE,
    )?;
    /* The desktop's settings, among them the theme, hang on a window of their own. */
    let settings = x.c.get_selection_owner(x.a._XSETTINGS_S0)?.reply()?.owner;
    if settings != x11rb::NONE {
        x.c.change_window_attributes(
            settings,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
    }
    x.c.flush()?;
    loop {
        match x.c.wait_for_event()? {
            Event::XfixesSelectionNotify(_) => {
                mark_clipboard_dirty();
                request_repaint();
            }
            Event::PropertyNotify(change) if change.atom == x.a.SEXPLORER_TAB_OVER => {
                let held = x.cardinals(window, x.a.SEXPLORER_TAB_OVER)?;
                TAB_OVER_X.store(
                    held.first().map_or(NO_TAB, |x| *x as i32),
                    Ordering::Release,
                );
                request_repaint();
            }
            Event::PropertyNotify(change)
                if change.window == window && change.atom == x.a._NET_WM_STATE =>
            {
                let on = x.has_state(window, &[x.a._NET_WM_STATE_FULLSCREEN]);
                FULL_SCREEN.store(on, Ordering::Release);
            }
            Event::PropertyNotify(change) if change.window == settings => {
                SYSTEM_THEME_CHANGED.store(true, Ordering::Release);
                request_repaint();
            }
            _ => {}
        }
    }
}

pub fn announce_tab_over_strip(hwnd: HWND, screen_x: Option<i32>) {
    with(|x| {
        let property = x.a.SEXPLORER_TAB_OVER;
        match screen_x {
            Some(at) => {
                x.c.change_property32(
                    PropMode::REPLACE,
                    hwnd.x11(),
                    property,
                    AtomEnum::INTEGER,
                    &[at as u32],
                )?;
            }
            None => {
                x.c.delete_property(hwnd.x11(), property)?;
            }
        }
        Ok(())
    });
}

/* The SExplorer window whose tab strip is at this point, with nothing lying over it. */
pub fn tab_strip_at(at_x: i32, at_y: i32, ignored: Option<HWND>) -> Option<HWND> {
    with(|x| {
        let stacked = x.cardinals(x.root, x.a._NET_CLIENT_LIST_STACKING)?;
        let desktop = x.cardinals(x.root, x.a._NET_CURRENT_DESKTOP)?;
        for window in stacked.into_iter().rev() {
            if ignored.is_some_and(|hwnd| hwnd.x11() == window)
                || x.has_state(window, &[x.a._NET_WM_STATE_HIDDEN])
            {
                continue;
            }
            let on = x.cardinals(window, x.a._NET_WM_DESKTOP).unwrap_or_default();
            if on.first().is_some_and(|d| *d != u32::MAX) && on.first() != desktop.first() {
                continue;
            }
            let Ok(mut rect) = x.rect(window) else {
                continue;
            };
            if !rect.contains(at_x, at_y) {
                continue;
            }
            let height = crate::gui::explorer_style::TAB_STRIP_HEIGHT * pixels_per_point();
            rect.bottom = rect.top + height.round() as i32;
            let hwnd = HWND::from_x11(window);
            let hit = rect.contains(at_x, at_y) && window_family::is_family_window(hwnd);
            return Ok(hit.then_some(hwnd));
        }
        Ok(None)
    })
    .flatten()
}

pub fn mouse_held_at() -> Option<(i32, i32)> {
    with(|x| {
        let pointer = x.c.query_pointer(x.root)?.reply()?;
        let held = pointer.mask.contains(KeyButMask::BUTTON1);
        Ok(held.then_some((pointer.root_x.into(), pointer.root_y.into())))
    })
    .flatten()
}

pub fn client_origin(hwnd: HWND) -> Option<(i32, i32)> {
    let rect = with(|x| x.rect(hwnd.x11()))?;
    Some((rect.left, rect.top))
}

pub fn cursor_client_pos(hwnd: HWND) -> Option<(i32, i32)> {
    with(|x| {
        let pointer = x.c.query_pointer(hwnd.x11())?.reply()?;
        Ok((pointer.win_x.into(), pointer.win_y.into()))
    })
}

pub fn cursor_is_inside(hwnd: HWND) -> bool {
    with(|x| {
        let pointer = x.c.query_pointer(x.root)?.reply()?;
        Ok(x.rect(hwnd.x11())?
            .contains(pointer.root_x.into(), pointer.root_y.into()))
    })
    .unwrap_or(true)
}

pub fn is_maximized(hwnd: HWND) -> bool {
    with(|x| {
        Ok(x.has_state(
            hwnd.x11(),
            &[
                x.a._NET_WM_STATE_MAXIMIZED_HORZ,
                x.a._NET_WM_STATE_MAXIMIZED_VERT,
            ],
        ))
    })
    .unwrap_or(false)
}

fn set_state(hwnd: HWND, on: bool, first: impl Fn(&Atoms) -> (Atom, Atom)) {
    with(|x| {
        let (one, two) = first(&x.a);
        /* The 1 at the end: the request comes from an ordinary application. */
        x.ask_manager(hwnd.x11(), x.a._NET_WM_STATE, [on.into(), one, two, 1, 0])
    });
}

pub fn set_maximized(hwnd: HWND, on: bool) {
    set_state(hwnd, on, |a| {
        (
            a._NET_WM_STATE_MAXIMIZED_HORZ,
            a._NET_WM_STATE_MAXIMIZED_VERT,
        )
    });
}

fn is_full_screen(hwnd: HWND) -> bool {
    with(|x| Ok(x.has_state(hwnd.x11(), &[x.a._NET_WM_STATE_FULLSCREEN]))).unwrap_or(false)
}

/* The caption button: out of full screen first, as a maximised window would not show. */
pub fn toggle_window_fullscreen(hwnd: HWND) {
    if is_full_screen(hwnd) {
        toggle_full_screen(hwnd);
    } else {
        set_maximized(hwnd, !is_maximized(hwnd));
    }
}

/* The whole monitor, panels included. */
pub fn toggle_full_screen(hwnd: HWND) {
    let on = !is_full_screen(hwnd);
    set_state(hwnd, on, |a| (a._NET_WM_STATE_FULLSCREEN, 0));
}

pub fn minimize_window(hwnd: HWND) {
    const ICONIC: u32 = 3;
    with(|x| x.ask_manager(hwnd.x11(), x.a.WM_CHANGE_STATE, [ICONIC, 0, 0, 0, 0]));
}

pub fn close_window(_hwnd: HWND) {
    if let Some(ctx) = context() {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
}

pub fn normal_bounds(hwnd: HWND) -> Option<(Bounds, (i32, i32))> {
    let rect = with(|x| x.rect(hwnd.x11()))?;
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
        (bounds.width, bounds.height) = (width as i32, height as i32);
    }
    Some((bounds, (0, 0)))
}

pub fn stop_floating(hwnd: HWND) {
    set_window_cloaked(hwnd, false);
    set_state(hwnd, false, |a| (a._NET_WM_STATE_ABOVE, 0));
}

pub fn hide_window(hwnd: HWND) {
    set_window_cloaked(hwnd, true);
}

pub fn match_maximized(hwnd: HWND, maximized: bool) {
    if is_maximized(hwnd) != maximized {
        set_maximized(hwnd, maximized);
    }
}

/* Out of sight without being unmapped, so it goes on drawing. */
pub fn set_window_cloaked(hwnd: HWND, cloaked: bool) {
    with(|x| {
        let property = x.a._NET_WM_WINDOW_OPACITY;
        if cloaked {
            x.c.change_property32(
                PropMode::REPLACE,
                hwnd.x11(),
                property,
                AtomEnum::CARDINAL,
                &[0],
            )?;
        } else {
            x.c.delete_property(hwnd.x11(), property)?;
        }
        Ok(())
    });
}

/* Like File Explorer, a new window never lies exactly over another one. */
pub fn cascade_window(hwnd: HWND) {
    let Some((bounds, _)) = normal_bounds(hwnd) else {
        return;
    };
    let Some(work) = with(|x| x.work_area(bounds.x, bounds.y)) else {
        return;
    };
    let step = (CASCADE_STEP * pixels_per_point()).round() as i32;
    let (x, y) = free_spot(bounds, step, &window_places(), work);
    if (x, y) != (bounds.x, bounds.y) {
        set_window_position(hwnd, x, y);
    }
}

fn configure(hwnd: HWND, change: &ConfigureWindowAux) {
    with(|x| {
        x.c.configure_window(hwnd.x11(), change)?;
        Ok(())
    });
}

pub fn set_window_position(hwnd: HWND, x: i32, y: i32) {
    configure(hwnd, &ConfigureWindowAux::new().x(x).y(y));
}

pub fn set_window_size_keep_origin(hwnd: HWND, width: f32, height: f32) {
    if !is_maximized(hwnd) {
        let (width, height) = (
            width.round().max(1.0) as u32,
            height.round().max(1.0) as u32,
        );
        configure(hwnd, &ConfigureWindowAux::new().width(width).height(height));
    }
}

pub fn set_window_mode(hwnd: HWND, mode: &WindowSizeMode) {
    let WindowSizeMode::Custom { width, height } = mode else {
        return set_maximized(hwnd, true);
    };
    if is_maximized(hwnd) {
        set_maximized(hwnd, false);
    }
    let (width, height) = (width.round() as i32, height.round() as i32);
    let area = with(|x| {
        let pointer = x.c.query_pointer(x.root)?.reply()?;
        x.work_area(pointer.root_x.into(), pointer.root_y.into())
    });
    let mut change = ConfigureWindowAux::new()
        .width(width.max(1) as u32)
        .height(height.max(1) as u32);
    if let Some(area) = area {
        change = change
            .x(area.left + (area.width() - width) / 2)
            .y(area.top + (area.height() - height) / 2);
    }
    configure(hwnd, &change);
}

/* Where a new window goes, in one request: the window manager answers later, so a size read
back in between would still be the old one. */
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
    let Some(work) = with(|x| {
        let (left, top) = match position {
            Some(position) => position,
            None => {
                let pointer = x.c.query_pointer(x.root)?.reply()?;
                (pointer.root_x.into(), pointer.root_y.into())
            }
        };
        x.work_area(left, top)
    }) else {
        return;
    };
    let mut bounds = start_bounds(size, position, work);
    if !maximized {
        let step = (CASCADE_STEP * pixels_per_point()).round() as i32;
        (bounds.x, bounds.y) = free_spot(bounds, step, &window_places(), work);
    }
    configure(
        hwnd,
        &ConfigureWindowAux::new()
            .x(bounds.x)
            .y(bounds.y)
            .width(bounds.width as u32)
            .height(bounds.height as u32),
    );
    if maximized {
        open_maximized(hwnd);
    }
}

/* Window managers only listen to requests about windows they already show. One that is still to
appear carries its state with it instead. */
fn open_maximized(hwnd: HWND) {
    let shown = with(|x| {
        let window = hwnd.x11();
        let shown = x.c.get_window_attributes(window)?.reply()?.map_state != MapState::UNMAPPED;
        if !shown {
            x.c.change_property32(
                PropMode::REPLACE,
                window,
                x.a._NET_WM_STATE,
                AtomEnum::ATOM,
                &[
                    x.a._NET_WM_STATE_MAXIMIZED_HORZ,
                    x.a._NET_WM_STATE_MAXIMIZED_VERT,
                ],
            )?;
        }
        Ok(shown)
    });
    if shown.unwrap_or(false) {
        set_maximized(hwnd, true);
    }
}

/* A place and size remembered from another monitor must not put the window out of reach. */
pub fn clamp_window_to_monitor_work_area(hwnd: HWND) {
    let Some((rect, work)) = with(|x| {
        let rect = x.rect(hwnd.x11())?;
        Ok((rect, x.work_area(rect.left, rect.top)?))
    }) else {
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
    configure(
        hwnd,
        &ConfigureWindowAux::new()
            .x(left)
            .y(top)
            .width(width.max(1) as u32)
            .height(height.max(1) as u32),
    );
}

pub fn save_manual_window_size(hwnd: HWND) {
    let Some(rect) = with(|x| x.rect(hwnd.x11())) else {
        return;
    };
    let maximized = is_maximized(hwnd);
    save_window_was_maximized(maximized);
    let fills_screen = maximized || is_full_screen(hwnd);
    if !fills_screen && rect.width() > 0 && rect.height() > 0 {
        save_window_position(rect.left, rect.top);
        save_window_size(rect.width() as f32, rect.height() as f32);
    }
}

pub fn activate(hwnd: HWND) {
    with(|x| {
        x.c.map_window(hwnd.x11())?;
        x.ask_manager(
            hwnd.x11(),
            x.a._NET_ACTIVE_WINDOW,
            [2, x11rb::CURRENT_TIME, 0, 0, 0],
        )
    });
}
