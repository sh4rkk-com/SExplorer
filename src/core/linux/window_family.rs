use super::*;
use crate::core::window_handle::HWND;
use crate::gui::windows::windowsoverrides as native;
use std::io::{Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::Command;

const ANSWER_TIMEOUT: Duration = Duration::from_secs(2);
const LONGEST_REQUEST: u64 = 16 << 20;

static OWN_WINDOW: AtomicIsize = AtomicIsize::new(0);
/* Set while this process shows a tab that is still being dragged. */
static FLOATING: AtomicBool = AtomicBool::new(false);
static ANNOUNCE_TO: Mutex<Option<PathBuf>> = Mutex::new(None);

/* Every window listens at a socket named after its X11 window. Only the user can reach
the folder, and each display has its own. */
fn sockets() -> Option<PathBuf> {
    let display: String = std::env::var("DISPLAY")
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let dir = dirs::runtime_dir()
        .or_else(dirs::cache_dir)?
        .join(format!("sexplorer{display}"));
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .ok()?;
    Some(dir)
}

fn socket_of(window: u32) -> Option<PathBuf> {
    Some(sockets()?.join(format!("w-{window}.sock")))
}

pub fn start_in_use() {}

pub fn start_as_spare() -> bool {
    false
}

pub fn wait_again() {}

pub fn register_window(hwnd: HWND) {
    if OWN_WINDOW.swap(hwnd.0 as isize, Ordering::AcqRel) != 0 {
        return;
    }
    let Some(path) = socket_of(hwnd.x11()) else {
        return;
    };
    /* A window that crashed may have left a socket with this number behind. */
    let _ = std::fs::remove_file(&path);
    match UnixListener::bind(&path) {
        Ok(listener) => {
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    serve(stream);
                }
            });
        }
        Err(err) => eprintln!("Other windows cannot reach this one: {err}"),
    }
    if let Some(file) = ANNOUNCE_TO.lock().ok().and_then(|mut file| file.take()) {
        let _ = crate::core::indexer::write_atomically(&file, hwnd.x11().to_string().as_bytes());
    }
}

pub fn unregister_window() {
    let window = OWN_WINDOW.load(Ordering::Acquire);
    if window != 0
        && let Some(path) = socket_of(HWND(window as *mut _).x11())
    {
        let _ = std::fs::remove_file(path);
    }
}

fn serve(mut stream: UnixStream) {
    let _ = stream.set_read_timeout(Some(ANSWER_TIMEOUT));
    let mut bytes = Vec::new();
    if (&stream)
        .take(LONGEST_REQUEST)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return;
    }
    let accepted = match decode(&bytes) {
        Some(Request::Open(_) | Request::Float { .. } | Request::Retire) | None => false,
        Some(request @ (Request::Land | Request::Discard)) => {
            let floating = FLOATING.swap(false, Ordering::AcqRel);
            if floating && request == Request::Discard {
                unregister_window();
                let _ = stream.write_all(&[1]);
                std::process::exit(0);
            }
            if floating {
                queue(request);
            }
            floating
        }
        Some(request) => {
            queue(request);
            true
        }
    };
    if accepted {
        native::request_repaint();
    }
    let _ = stream.write_all(&[u8::from(accepted)]);
}

/* True: the window took the request. */
pub fn send(hwnd: HWND, request: &Request) -> bool {
    let answer = || -> std::io::Result<bool> {
        let path = socket_of(hwnd.x11()).ok_or_else(|| std::io::Error::other("no sockets"))?;
        let bytes = encode(request).ok_or_else(|| std::io::Error::other("cannot encode"))?;
        let mut stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(ANSWER_TIMEOUT))?;
        stream.set_write_timeout(Some(ANSWER_TIMEOUT))?;
        stream.write_all(&bytes)?;
        stream.shutdown(std::net::Shutdown::Write)?;
        let mut answer = [0];
        stream.read_exact(&mut answer)?;
        Ok(answer == [1])
    };
    answer().unwrap_or(false)
}

fn family() -> Vec<HWND> {
    let Some(files) = sockets().and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return Vec::new();
    };
    /* This window may not be shown yet while it places itself, and is there all the same. */
    let own = OWN_WINDOW.load(Ordering::Acquire);
    files
        .flatten()
        .filter_map(|file| {
            let name = file.file_name().to_string_lossy().into_owned();
            let window = name
                .strip_prefix("w-")?
                .strip_suffix(".sock")?
                .parse()
                .ok()?;
            if HWND::from_x11(window).0 as isize == own
                || native::window_exists(HWND::from_x11(window))
            {
                return Some(HWND::from_x11(window));
            }
            let _ = std::fs::remove_file(file.path());
            None
        })
        .collect()
}

/* Folders for this very window, as if another one had asked; for the folders that macOS
hands over while the window it started for them is new. */
#[cfg(target_os = "macos")]
pub fn open_here(paths: Vec<PathBuf>) {
    queue(Request::Open(paths));
    native::request_repaint();
}

/* Asks every running SExplorer to exit for good. */
pub fn request_quit() {
    for hwnd in family() {
        send(hwnd, &Request::Quit);
    }
}

pub fn is_family_window(hwnd: HWND) -> bool {
    socket_of(hwnd.x11()).is_some_and(|path| path.exists())
}

pub fn other_windows_in_use() -> Vec<HWND> {
    let own = OWN_WINDOW.load(Ordering::Acquire);
    let mut windows = family();
    windows.retain(|hwnd| hwnd.0 as isize != own);
    windows
}

fn start_process(options: &[&str], paths: &[PathBuf]) -> std::io::Result<()> {
    let mut command = Command::new(std::env::current_exe()?);
    command.args(options).arg("--").args(paths);
    crate::core::desktop_entries::start(command)
}

pub fn open_window(paths: Vec<PathBuf>) {
    if let Err(err) = start_process(&["--new-window"], &paths) {
        crate::core::file_dialogs::tell("Could not open a new window", err.to_string());
    }
}

/* A window on the folder an item lies in, with the item selected. */
pub fn open_window_at(path: &Path) {
    use std::os::unix::ffi::OsStrExt;
    let option = [b"--select=", path.as_os_str().as_bytes()].concat();
    let started = std::env::current_exe().and_then(|exe| {
        let mut command = Command::new(exe);
        command
            .arg("--new-window")
            .arg(std::ffi::OsStr::from_bytes(&option));
        crate::core::desktop_entries::start(command)
    });
    if let Err(err) = started {
        crate::core::file_dialogs::tell("Could not open a new window", err.to_string());
    }
}

struct FloatState {
    window: Option<HWND>,
    bounds: Bounds,
    hidden: bool,
    end: Option<Request>,
}

/* The handle is a number, not memory. */
unsafe impl Send for FloatState {}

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
        std::thread::spawn(move || start_floating_window(tab, &shared));
        Self(state)
    }

    pub fn window(&self) -> Option<HWND> {
        self.0.lock().ok()?.window
    }

    pub fn move_to(&self, x: i32, y: i32) {
        let Ok(mut state) = self.0.lock() else { return };
        (state.bounds.x, state.bounds.y) = (x, y);
        if let Some(window) = state.window {
            native::set_window_position(window, x, y);
        }
    }

    pub fn set_hidden(&self, hidden: bool) {
        let Ok(mut state) = self.0.lock() else { return };
        if std::mem::replace(&mut state.hidden, hidden) != hidden
            && let Some(window) = state.window
        {
            native::set_window_cloaked(window, hidden);
        }
    }

    pub fn land(self) {
        self.end(Request::Land);
    }

    pub fn discard(self) {
        self.end(Request::Discard);
    }

    fn end(self, end: Request) {
        let Ok(mut state) = self.0.lock() else { return };
        match state.window {
            Some(window) => {
                send(window, &end);
            }
            None => state.end = Some(end),
        }
    }
}

fn start_floating_window(tab: TabHandoff, shared: &Arc<Mutex<FloatState>>) {
    const GIVE_UP: Duration = Duration::from_secs(10);
    static NEXT: AtomicIsize = AtomicIsize::new(0);
    let folder = tab.primary.settings.directory.clone();
    let failed = |reason: String| {
        eprintln!("The tab could not get a window of its own: {reason}");
        /* The tab has left its window already, so its folder must open somewhere. */
        open_window(vec![folder.clone()]);
    };
    let Ok(bounds) = shared.lock().map(|state| state.bounds) else {
        return;
    };
    let Some(dir) = sockets() else {
        return failed("no folder for it".into());
    };
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let file = dir.join(format!("float-{}-{number}", std::process::id()));
    let answer = file.with_extension("window");
    let started = encode(&Request::Float { tab, bounds })
        .ok_or_else(|| std::io::Error::other("cannot encode"))
        .and_then(|bytes| std::fs::write(&file, bytes))
        .and_then(|()| {
            let option = format!("--float={}", file.display());
            start_process(&["--new-window", &option], &[])
        });
    if let Err(err) = started {
        return failed(err.to_string());
    }
    let begun = Instant::now();
    while begun.elapsed() < GIVE_UP {
        std::thread::sleep(Duration::from_millis(10));
        let Some(window) = std::fs::read_to_string(&answer)
            .ok()
            .and_then(|text| text.parse().ok())
            .map(HWND::from_x11)
        else {
            continue;
        };
        let _ = std::fs::remove_file(&answer);
        let Ok(mut state) = shared.lock() else { return };
        state.window = Some(window);
        native::set_window_position(window, state.bounds.x, state.bounds.y);
        if state.hidden {
            native::set_window_cloaked(window, true);
        }
        if let Some(end) = state.end.take() {
            send(window, &end);
        }
        return;
    }
    let _ = std::fs::remove_file(&file);
    failed("it did not start in time".into());
}

/* Runs in the new process: takes over the tab the other window left for it. */
pub fn receive_floating(file: &Path) -> Option<Bounds> {
    let request = decode(&std::fs::read(file).ok()?)?;
    let _ = std::fs::remove_file(file);
    let Request::Float { bounds, .. } = &request else {
        return None;
    };
    let bounds = *bounds;
    FLOATING.store(true, Ordering::Release);
    if let Ok(mut announce) = ANNOUNCE_TO.lock() {
        *announce = Some(file.with_extension("window"));
    }
    queue(request);
    Some(bounds)
}
