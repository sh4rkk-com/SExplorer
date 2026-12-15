use crate::core::fs::{MY_HOME_PATH, MY_PC_PATH, MY_RECYCLE_BIN_PATH};
use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use rust_embed::RustEmbed;
use std::borrow::Cow;
use std::ffi::c_void;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;
use unic_langid::LanguageIdentifier;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Foundation::ERROR_ALREADY_EXISTS;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SW_RESTORE, SW_SHOW, SendMessageW, SetForegroundWindow, ShowWindow,
    WM_COPYDATA,
};
use windows::core::PCWSTR;

#[derive(RustEmbed)]
#[folder = "locales/"]
struct LaunchLocalizations;

const INSTANCE_MUTEX: &str = "Local\\SExplorer.SingleInstance.v1";
const WINDOW_TITLE: &str = "SExplorer";
const COPYDATA_ID: usize = 0x4544_454e;
const COPYDATA_QUIT_ID: usize = 0x4544_454f;
static FORWARDED: Mutex<Vec<InstanceRequest>> = Mutex::new(Vec::new());

/* What a later launch asks the running SExplorer to do. An empty Open is a
plain launch (Win+E, the taskbar): show the window at the start folder. */
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstanceRequest {
    Open(Vec<PathBuf>),
    Quit,
}
const LANGUAGE_MAP: &[(u16, &str)] = &[
    // English
    (0x0409, "en-US"),
    (0x0809, "en-US"),
    (0x0C09, "en-US"),
    (0x1009, "en-US"),
    (0x1409, "en-US"),
    (0x1809, "en-US"),
    (0x1C09, "en-US"),
    (0x2009, "en-US"),
    (0x2409, "en-US"),
    (0x2809, "en-US"),
    (0x2C09, "en-US"),
    (0x3009, "en-US"),
    (0x3409, "en-US"),
    // Indonesian
    (0x0421, "id-ID"),
    // Japanese
    (0x0411, "ja-JP"),
    // Chinese
    (0x0404, "zh-TW"),
    (0x0804, "zh-CN"),
    (0x0C04, "zh-HK"),
];

pub struct InstanceGuard {
    handle: HANDLE,
}

#[derive(Debug, Default)]
pub struct LaunchOptions {
    pub paths: Vec<PathBuf>,
    pub new_window: bool,
    pub background: bool,
    pub quit: bool,
    /* Some(true) makes SExplorer the default for folders, Some(false) undoes it. */
    pub set_default: Option<bool>,
}

#[derive(Debug)]
pub enum LaunchError {
    UnknownOption(String),
    InvalidDirectory(PathBuf),
    MutexCreate(String),
    WindowNotReady,
    WindowRejected,
}

impl LaunchError {
    pub fn message(&self) -> String {
        let i18n = LaunchI18n::new();

        match self {
            Self::UnknownOption(option) => {
                let mut args = FluentArgs::new();
                args.set("option", option.as_str());
                i18n.tr_args("launch-unknown-option", &args)
            }

            Self::InvalidDirectory(path) => {
                let mut args = FluentArgs::new();
                args.set("path", path.display().to_string());
                i18n.tr_args("launch-invalid-directory", &args)
            }

            Self::MutexCreate(error) => {
                let mut args = FluentArgs::new();
                args.set("error", error.as_str());
                i18n.tr_args("launch-mutex-create", &args)
            }

            Self::WindowNotReady => i18n.tr("launch-window-not-ready"),

            Self::WindowRejected => i18n.tr("launch-window-rejected"),
        }
    }
}

struct LaunchI18n {
    primary: FluentBundle<FluentResource>,
    fallback: FluentBundle<FluentResource>,
}

impl LaunchI18n {
    fn new() -> Self {
        let locale = system_locale();
        println!("Windows locale: {}", locale);

        let langid = LanguageIdentifier::from_str(&locale)
            .unwrap_or_else(|_| LanguageIdentifier::from_str("en-US").unwrap());

        let mut primary = FluentBundle::new(vec![langid]);
        primary.set_use_isolating(false);
        load_locale(&mut primary, &locale);

        let mut fallback = FluentBundle::new(vec![LanguageIdentifier::from_str("en-US").unwrap()]);
        fallback.set_use_isolating(false);
        load_locale(&mut fallback, "en-US");

        Self { primary, fallback }
    }

    fn format_bundle(
        bundle: &FluentBundle<FluentResource>,
        key: &str,
        args: Option<&FluentArgs>,
    ) -> Option<String> {
        let message = bundle.get_message(key)?;
        let pattern = message.value()?;

        let mut errors = Vec::new();

        Some(
            bundle
                .format_pattern(pattern, args, &mut errors)
                .to_string(),
        )
    }

    fn tr(&self, key: &str) -> String {
        Self::format_bundle(&self.primary, key, None)
            .or_else(|| Self::format_bundle(&self.fallback, key, None))
            .unwrap_or_else(|| key.to_string())
    }

    fn tr_args(&self, key: &str, args: &FluentArgs) -> String {
        Self::format_bundle(&self.primary, key, Some(args))
            .or_else(|| Self::format_bundle(&self.fallback, key, Some(args)))
            .unwrap_or_else(|| key.to_string())
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.handle);
            let _ = CloseHandle(self.handle);
        }
    }
}

#[cfg(windows)]
pub fn system_locale() -> String {
    let langid = unsafe { GetUserDefaultUILanguage() };

    LANGUAGE_MAP
        .iter()
        .find(|(id, _)| *id == langid)
        .map(|(_, locale)| (*locale).to_string())
        .unwrap_or_else(|| "en-US".to_string())
}

pub fn parse_args<I, S>(args: I) -> Result<LaunchOptions, LaunchError>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut options = LaunchOptions::default();
    let mut after_double_dash = false;

    for raw in args.into_iter().skip(1) {
        let arg = raw.into();
        if !after_double_dash && arg == "--" {
            after_double_dash = true;
        } else if !after_double_dash && arg == "--new-window" {
            options.new_window = true;
        } else if !after_double_dash && arg == "--background" {
            options.background = true;
        } else if !after_double_dash && arg == "--quit" {
            options.quit = true;
        } else if !after_double_dash && arg == "--make-default" {
            options.set_default = Some(true);
        } else if !after_double_dash && arg == "--undo-default" {
            options.set_default = Some(false);
        } else if !after_double_dash && arg.starts_with('-') {
            return Err(LaunchError::UnknownOption(arg));
        } else if !arg.is_empty() {
            options.paths.push(normalize_path(PathBuf::from(arg)));
        }
    }

    Ok(options)
}

pub fn existing_directories(options: &LaunchOptions) -> Result<Vec<PathBuf>, LaunchError> {
    let mut paths = Vec::with_capacity(options.paths.len());

    for path in &options.paths {
        if !is_virtual_path(path) && !path.is_dir() {
            return Err(LaunchError::InvalidDirectory(path.clone()));
        }

        paths.push(path.clone());
    }

    Ok(paths)
}

/* The first SExplorer owns the instance and stays in memory when its window
is closed; every later launch hands its folders to it and exits, so opening a
window costs no process, graphics or font start-up. A `--background` launch
(at sign-in) that finds one running has nothing to do. */
pub fn acquire_or_forward(
    paths: &[PathBuf],
    background: bool,
) -> Result<Option<InstanceGuard>, LaunchError> {
    let name = wide(INSTANCE_MUTEX);
    let handle = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }
        .map_err(|e| LaunchError::MutexCreate(e.to_string()))?;

    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let result = if background {
            Ok(())
        } else {
            forward_paths(paths)
        };
        unsafe {
            let _ = CloseHandle(handle);
        }
        result.map(|_| None)
    } else {
        Ok(Some(InstanceGuard { handle }))
    }
}

pub fn is_quit_request(lparam: LPARAM) -> bool {
    let data = unsafe { (lparam.0 as *const COPYDATASTRUCT).as_ref() };
    data.is_some_and(|data| data.dwData == COPYDATA_QUIT_ID)
}

pub fn receive_copydata(lparam: LPARAM) -> bool {
    let data = unsafe { (lparam.0 as *const COPYDATASTRUCT).as_ref() };
    let Some(data) = data else { return false };
    let request = if data.dwData == COPYDATA_QUIT_ID {
        InstanceRequest::Quit
    } else if data.dwData == COPYDATA_ID && data.cbData != 0 && !data.lpData.is_null() {
        let units = data.cbData as usize / size_of::<u16>();
        let words = unsafe { std::slice::from_raw_parts(data.lpData as *const u16, units) };
        InstanceRequest::Open(decode_paths(words))
    } else {
        return false;
    };
    if let Ok(mut pending) = FORWARDED.lock() {
        pending.push(request);
    }
    true
}

pub(crate) fn encode_paths(paths: &[PathBuf]) -> Vec<u16> {
    let mut payload: Vec<u16> = Vec::new();
    for path in paths {
        payload.extend(path.as_os_str().encode_wide());
        payload.push(0);
    }
    payload.push(0);
    payload
}

pub(crate) fn decode_paths(words: &[u16]) -> Vec<PathBuf> {
    words
        .split(|unit| *unit == 0)
        .take_while(|part| !part.is_empty())
        .map(String::from_utf16_lossy)
        .map(PathBuf::from)
        .filter(|path| is_virtual_path(path) || path.is_dir())
        .collect()
}

pub fn take_instance_requests() -> Vec<InstanceRequest> {
    FORWARDED
        .lock()
        .map(|mut pending| std::mem::take(&mut *pending))
        .unwrap_or_default()
}

/* Asks a running SExplorer to exit for good (used before replacing the exe). */
pub fn request_quit() {
    let title = wide(WINDOW_TITLE);
    let Ok(hwnd) = (unsafe { FindWindowW(None, PCWSTR(title.as_ptr())) }) else {
        return;
    };
    let data = COPYDATASTRUCT {
        dwData: COPYDATA_QUIT_ID,
        cbData: 0,
        lpData: std::ptr::null_mut(),
    };
    unsafe {
        let _ = SendMessageW(
            hwnd,
            WM_COPYDATA,
            Some(WPARAM(0)),
            Some(LPARAM(&data as *const COPYDATASTRUCT as isize)),
        );
    }
}

/* A parked SExplorer gives its pages back to Windows; they come back on use. */
pub fn trim_working_set() {
    use windows::Win32::System::Memory::{
        SETPROCESSWORKINGSETSIZEEX_FLAGS, SetProcessWorkingSetSizeEx,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let _ = SetProcessWorkingSetSizeEx(
            GetCurrentProcess(),
            usize::MAX,
            usize::MAX,
            SETPROCESSWORKINGSETSIZEEX_FLAGS(0),
        );
    }
}

fn wide(value: &str) -> Vec<u16> {
    std::ffi::OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn load_locale(bundle: &mut FluentBundle<FluentResource>, locale: &str) {
    let path = format!("{}/main.ftl", locale);
    let file = match LaunchLocalizations::get(&path) {
        Some(file) => file,
        None => {
            println!("Missing locale file: {}", path);
            return;
        }
    };

    let source = match file.data {
        Cow::Borrowed(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(e) => {
                println!("UTF-8 error: {:?}", e);
                return;
            }
        },
        Cow::Owned(bytes) => match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(e) => {
                println!("UTF-8 error: {:?}", e);
                return;
            }
        },
    };

    let resource = match FluentResource::try_new(source) {
        Ok(resource) => resource,
        Err((_, errors)) => {
            println!("Fluent parse errors: {:?}", errors);
            return;
        }
    };

    if let Err(errors) = bundle.add_resource(resource) {
        println!("add_resource errors: {:?}", errors);
    }
}

fn forward_paths(paths: &[PathBuf]) -> Result<(), LaunchError> {
    let payload = encode_paths(paths);

    let title = wide(WINDOW_TITLE);
    let mut hwnd = HWND::default();
    for _ in 0..30 {
        hwnd = unsafe { FindWindowW(None, PCWSTR(title.as_ptr())) }.unwrap_or_default();
        if !hwnd.is_invalid() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    if hwnd.is_invalid() {
        return Err(LaunchError::WindowNotReady);
    }

    let data = COPYDATASTRUCT {
        dwData: COPYDATA_ID,
        cbData: (payload.len() * size_of::<u16>()) as u32,
        lpData: payload.as_ptr() as *mut c_void,
    };
    let mut delivered = false;
    for _ in 0..20 {
        let result = unsafe {
            SendMessageW(
                hwnd,
                WM_COPYDATA,
                Some(WPARAM(0)),
                Some(LPARAM(&data as *const COPYDATASTRUCT as isize)),
            )
        };
        if result.0 != 0 {
            delivered = true;
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    if !delivered {
        return Err(LaunchError::WindowRejected);
    }
    /* This process was started by the user, so it may bring the window to
    the front; the parked one may not. Restoring would un-maximize it. */
    unsafe {
        let show = if IsIconic(hwnd).as_bool() {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        let _ = ShowWindow(hwnd, show);
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(())
}

pub fn normalize_path(path: PathBuf) -> PathBuf {
    let value = path.to_string_lossy();

    /* Windows opens a drive with "C:\", where \" reads as an escaped quote. */
    if let Some(root) = value.strip_suffix('"') {
        return normalize_path(PathBuf::from(format!("{root}\\")));
    }

    if value.eq_ignore_ascii_case(MY_PC_PATH)
        || value.eq_ignore_ascii_case("file:\\")
        || value.eq_ignore_ascii_case("shell:MyComputerFolder")
    {
        return PathBuf::from(MY_PC_PATH);
    }

    if value.eq_ignore_ascii_case(MY_HOME_PATH)
        || value.eq_ignore_ascii_case("shell:::{679f85cb-0220-4080-b29b-5540cc05aab6}")
        || value.eq_ignore_ascii_case("shell:::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}")
    {
        return PathBuf::from(MY_HOME_PATH);
    }

    if value.eq_ignore_ascii_case(MY_RECYCLE_BIN_PATH)
        || value.eq_ignore_ascii_case("shell:RecycleBinFolder")
    {
        return PathBuf::from(MY_RECYCLE_BIN_PATH);
    }

    path
}

pub fn is_virtual_path(path: &Path) -> bool {
    matches!(
        path.to_string_lossy().as_ref(),
        MY_PC_PATH | MY_RECYCLE_BIN_PATH | MY_HOME_PATH
    )
}

#[cfg(test)]
#[path = "../../tests/unit/launch.rs"]
mod tests;
