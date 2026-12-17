/* How the open SExplorer windows work together.

Every window is its own process, so a crash takes one window and not all of them. The first
one, the resident, never ends: closing its window hides it. While its window is in use, one
more process waits hidden, so a new window appears at once either way. A window marks itself
with a window property that says whether it waits or is in use, and a waiting window belongs
to whoever claims it first. */

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, WPARAM,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, EnumWindows, GetPropW, GetWindowTextW, HWND_TOPMOST,
    SMTO_ABORTIFHUNG, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOSIZE, SendMessageTimeoutW, SetForegroundWindow, SetPropW, SetWindowPos, ShowWindow,
    ShowWindowAsync, WM_COPYDATA,
};
use windows::core::{BOOL, PCWSTR, w};

use crate::core::indexer::DirectorySettingsSnapshot;
use crate::core::launch::{resident_is_running, wait_for_resident_to_end, wide};

const WINDOW_TITLE: &str = "SExplorer";
const STATE: PCWSTR = w!("SExplorer.Window");
const WAITING: isize = 1;
const IN_USE: isize = 2;
const SPARE_MUTEX: &str = "Local\\SExplorer.SpareWindow.v1";
const COPYDATA_QUIT_ID: usize = 0x4544_454f;
const COPYDATA_REQUEST_ID: usize = 0x4544_4550;
const ANSWER_TIMEOUT_MS: u32 = 2000;
/* Long enough that opening several windows in a row does not compete with it. */
const SPARE_DELAY: Duration = Duration::from_millis(1500);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static USED: AtomicBool = AtomicBool::new(false);
static OWN_WINDOW: AtomicIsize = AtomicIsize::new(0);
static SPARE: AtomicIsize = AtomicIsize::new(0);
static REQUESTS: Mutex<Vec<Request>> = Mutex::new(Vec::new());

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewHandoff {
    /* Names the folder as well as how it is shown. */
    pub settings: DirectorySettingsSnapshot,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    pub selected: Vec<PathBuf>,
    pub search: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TabHandoff {
    pub primary: ViewHandoff,
    pub split: Option<ViewHandoff>,
}

/* Left, top, width and height of the outer window, in pixels. */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {
    /* For a waiting window: no folders means the start folder. */
    Open(Vec<PathBuf>),
    /* For a waiting window: a tab pulled out of another window and still being dragged. */
    Float { tab: TabHandoff, bounds: Bounds },
    /* The drag ended: the floating window stays. */
    Land,
    /* The drag ended in some window's tab strip: the floating window is not needed. */
    Discard,
    /* For a window in use. */
    AddTab { tab: TabHandoff, screen_x: i32 },
    /* A waiting window that is no longer needed. */
    Retire,
    Quit,
}

pub fn take_requests() -> Vec<Request> {
    REQUESTS
        .lock()
        .map(|mut pending| std::mem::take(&mut *pending))
        .unwrap_or_default()
}

fn queue(request: Request) {
    if let Ok(mut pending) = REQUESTS.lock() {
        pending.push(request);
    }
}

pub(crate) fn encode(request: &Request) -> Option<Vec<u8>> {
    postcard::to_allocvec(request).ok()
}

pub(crate) fn decode(bytes: &[u8]) -> Option<Request> {
    postcard::from_bytes(bytes).ok()
}

/* A window that opens straight away. */
pub fn start_in_use() {
    USED.store(true, Ordering::Release);
    keep_one_waiting();
}

/* False: another process is the spare already. */
pub fn start_as_spare() -> bool {
    let name = wide(SPARE_MUTEX);
    let Ok(handle) = (unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }) else {
        return false;
    };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe {
            let _ = CloseHandle(handle);
        }
        return false;
    }
    SPARE.store(handle.0 as isize, Ordering::Release);
    std::thread::spawn(|| {
        wait_for_resident_to_end();
        if claim() {
            std::process::exit(0);
        }
    });
    true
}

fn spare_exists() -> bool {
    let name = wide(SPARE_MUTEX);
    let handle = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(name.as_ptr())) };
    handle.is_ok_and(|handle| {
        unsafe {
            let _ = CloseHandle(handle);
        }
        true
    })
}

pub fn register_window(hwnd: HWND) {
    /* Another window began to wait while this spare one was starting: one is enough. */
    if SPARE.load(Ordering::Acquire) != 0 && !windows_in_state(WAITING).is_empty() {
        std::process::exit(0);
    }
    OWN_WINDOW.store(hwnd.0 as isize, Ordering::Release);
    mark(USED.load(Ordering::Acquire));
}

fn mark(used: bool) {
    let hwnd = HWND(OWN_WINDOW.load(Ordering::Acquire) as *mut _);
    if !hwnd.is_invalid() {
        let state = if used { IN_USE } else { WAITING };
        unsafe {
            let _ = SetPropW(hwnd, STATE, Some(HANDLE(state as *mut _)));
        }
    }
}

/* Takes this process's own waiting window. False: it is in use. */
fn claim() -> bool {
    if USED.swap(true, Ordering::AcqRel) {
        return false;
    }
    mark(true);
    let spare = SPARE.swap(0, Ordering::AcqRel);
    if spare != 0 {
        unsafe {
            let _ = CloseHandle(HANDLE(spare as *mut _));
        }
    }
    keep_one_waiting();
    true
}

/* The resident's window was closed, so it waits again and the spare one can go. */
pub fn wait_again() {
    for hwnd in windows_in_state(WAITING) {
        send(hwnd, &Request::Retire);
    }
    USED.store(false, Ordering::Release);
    mark(false);
}

fn keep_one_waiting() {
    std::thread::spawn(|| {
        std::thread::sleep(SPARE_DELAY);
        if windows_in_state(WAITING).is_empty() && resident_is_running() && !spare_exists() {
            start_process(&["--new-window", "--background"], &[]);
        }
    });
}

fn start_process(options: &[&str], paths: &[PathBuf]) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe)
            .args(options)
            .arg("--")
            .args(paths)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
}

/* Opens a new window from inside a running SExplorer. Never call this on the window's own
thread: it waits for other windows to answer. */
pub fn open_window(paths: Vec<PathBuf>) {
    if claim() {
        queue(Request::Open(paths));
        crate::gui::windows::windowsoverrides::request_repaint();
    } else if !open_in_waiting_window(&paths) {
        start_process(&["--new-window"], &paths);
    }
}

pub fn open_in_waiting_window(paths: &[PathBuf]) -> bool {
    let request = Request::Open(paths.to_vec());
    let taken = windows_in_state(WAITING)
        .into_iter()
        .find(|hwnd| send(*hwnd, &request));
    /* The waiting window may not come to the front by itself; whoever the user just
    started or pressed a key for may put it there. It stays cloaked until it is ready. */
    if let Some(hwnd) = taken {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
    taken.is_some()
}

/* True: the window took the request. */
pub fn send(hwnd: HWND, request: &Request) -> bool {
    encode(request).is_some_and(|bytes| send_bytes(hwnd, COPYDATA_REQUEST_ID, &bytes))
}

fn send_bytes(hwnd: HWND, id: usize, bytes: &[u8]) -> bool {
    let data = COPYDATASTRUCT {
        dwData: id,
        cbData: bytes.len() as u32,
        lpData: bytes.as_ptr() as *mut _,
    };
    let mut answer = 0usize;
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let delivered = SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(&data as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            ANSWER_TIMEOUT_MS,
            Some(&mut answer),
        );
        delivered.0 != 0 && answer != 0
    }
}

/* Runs in the window procedure. True: the request was taken. */
pub fn receive(hwnd: HWND, lparam: LPARAM, on_screen: bool) -> bool {
    let data = unsafe { (lparam.0 as *const COPYDATASTRUCT).as_ref() };
    let Some(data) = data else { return false };
    if data.dwData == COPYDATA_QUIT_ID {
        /* A hidden window draws no frames, so nothing would act on the request.
        Everything was saved when it was hidden: end here. */
        if !on_screen {
            std::process::exit(0);
        }
        queue(Request::Quit);
        return true;
    }
    if data.dwData != COPYDATA_REQUEST_ID || data.cbData == 0 || data.lpData.is_null() {
        return false;
    }
    let bytes =
        unsafe { std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize) };
    let Some(request) = decode(bytes) else {
        return false;
    };
    let accepted = match request {
        Request::Discard if USED.load(Ordering::Acquire) => {
            /* Hidden over a tab strip, the window draws no frames that would act on this. */
            if !crate::gui::windows::windowsoverrides::is_resident() {
                std::process::exit(0);
            }
            crate::gui::windows::windowsoverrides::show_cloaked(hwnd);
            true
        }
        Request::Retire if SPARE.load(Ordering::Acquire) != 0 && claim() => std::process::exit(0),
        Request::Retire | Request::Quit => false,
        Request::Open(_) | Request::Float { .. } => claim(),
        Request::AddTab { .. } | Request::Land | Request::Discard => USED.load(Ordering::Acquire),
    };
    if accepted {
        /* At once, so the moves that follow are not undone by it. */
        if let Request::Float { bounds, .. } = &request {
            crate::gui::windows::windowsoverrides::prepare_floating(hwnd, *bounds);
        }
        queue(request);
    }
    accepted
}

/* Asks every running SExplorer to exit for good (used before replacing the exe). */
pub fn request_quit() {
    for hwnd in titled_windows() {
        send_bytes(hwnd, COPYDATA_QUIT_ID, &[]);
    }
}

pub fn is_family_window(hwnd: HWND) -> bool {
    !unsafe { GetPropW(hwnd, STATE) }.is_invalid()
}

pub fn other_windows_in_use() -> Vec<HWND> {
    let own = OWN_WINDOW.load(Ordering::Acquire);
    let mut windows = windows_in_state(IN_USE);
    windows.retain(|hwnd| hwnd.0 as isize != own);
    windows
}

fn windows_in_state(state: isize) -> Vec<HWND> {
    let mut windows = titled_windows();
    windows.retain(|hwnd| unsafe { GetPropW(*hwnd, STATE) }.0 as isize == state);
    windows
}

fn titled_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        let mut title = [0u16; 16];
        let len = unsafe { GetWindowTextW(hwnd, &mut title) }.max(0) as usize;
        if String::from_utf16_lossy(&title[..len]) == WINDOW_TITLE {
            list.push(hwnd);
        }
        true.into()
    }
    let mut list: Vec<HWND> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragEnd {
    Land,
    Discard,
}

struct FloatState {
    window: Option<isize>,
    bounds: Bounds,
    hidden: bool,
    end: Option<DragEnd>,
}

/* The window of a tab that was pulled out and follows the mouse. The window it came from
keeps the mouse and moves this one. */
pub struct FloatingWindow(Arc<Mutex<FloatState>>);

impl FloatingWindow {
    pub fn open(tab: TabHandoff, bounds: Bounds) -> Self {
        let state = Arc::new(Mutex::new(FloatState {
            window: None,
            bounds,
            hidden: false,
            end: None,
        }));
        let shared = Arc::clone(&state);
        std::thread::spawn(move || find_floating_window(tab, &shared));
        Self(state)
    }

    pub fn window(&self) -> Option<HWND> {
        self.0.lock().ok()?.window.map(|hwnd| HWND(hwnd as *mut _))
    }

    pub fn move_to(&self, x: i32, y: i32) {
        let Ok(mut state) = self.0.lock() else { return };
        (state.bounds.x, state.bounds.y) = (x, y);
        if let Some(window) = state.window {
            unsafe {
                let _ = SetWindowPos(
                    HWND(window as *mut _),
                    Some(HWND_TOPMOST),
                    x,
                    y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                );
            }
        }
    }

    pub fn set_hidden(&self, hidden: bool) {
        let Ok(mut state) = self.0.lock() else { return };
        if std::mem::replace(&mut state.hidden, hidden) == hidden {
            return;
        }
        if let Some(window) = state.window {
            show_floating(window, !hidden);
        }
    }

    pub fn land(self) {
        self.end(DragEnd::Land);
    }

    pub fn discard(self) {
        self.end(DragEnd::Discard);
    }

    fn end(self, end: DragEnd) {
        let window = {
            let Ok(mut state) = self.0.lock() else { return };
            state.end = Some(end);
            state.window
        };
        if let Some(window) = window {
            finish_floating(window, end);
        }
    }
}

fn show_floating(window: isize, shown: bool) {
    let command = if shown { SW_SHOWNOACTIVATE } else { SW_HIDE };
    unsafe {
        let _ = ShowWindowAsync(HWND(window as *mut _), command);
    }
}

fn finish_floating(window: isize, end: DragEnd) {
    let request = match end {
        DragEnd::Land => Request::Land,
        DragEnd::Discard => Request::Discard,
    };
    send(HWND(window as *mut _), &request);
}

fn find_floating_window(tab: TabHandoff, shared: &Arc<Mutex<FloatState>>) {
    const GIVE_UP: Duration = Duration::from_secs(10);
    let folder = tab.primary.settings.directory.clone();
    let started = Instant::now();
    let mut asked_for_one = false;
    while started.elapsed() < GIVE_UP {
        let bounds = match shared.lock() {
            Ok(state) if state.end == Some(DragEnd::Discard) => return,
            Ok(state) => state.bounds,
            Err(_) => return,
        };
        let request = Request::Float {
            tab: tab.clone(),
            bounds,
        };
        let taken = windows_in_state(WAITING)
            .into_iter()
            .find(|hwnd| send(*hwnd, &request));
        if let Some(hwnd) = taken {
            let window = hwnd.0 as isize;
            let floating = FloatingWindow(Arc::clone(shared));
            let Ok(mut state) = shared.lock() else { return };
            state.window = Some(window);
            let (hidden, end, now) = (state.hidden, state.end, state.bounds);
            drop(state);
            floating.move_to(now.x, now.y);
            if hidden {
                show_floating(window, false);
            }
            if let Some(end) = end {
                finish_floating(window, end);
            }
            return;
        }
        if !asked_for_one && !spare_exists() {
            start_process(&["--new-window", "--background"], &[]);
            asked_for_one = true;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    /* The tab has left its window already, so its folder must open somewhere. */
    start_process(&["--new-window"], &[folder]);
}

#[cfg(test)]
#[path = "../../tests/unit/window_family.rs"]
mod tests;
