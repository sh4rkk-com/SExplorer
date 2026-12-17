use crate::core::fs::{MY_HOME_PATH, MY_PC_PATH, MY_RECYCLE_BIN_PATH};
use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use rust_embed::RustEmbed;
use std::borrow::Cow;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use unic_langid::LanguageIdentifier;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::Threading::{
    CreateMutexW, INFINITE, OpenMutexW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE,
    WaitForSingleObject,
};
use windows::core::PCWSTR;

#[derive(RustEmbed)]
#[folder = "locales/"]
struct LaunchLocalizations;

const INSTANCE_MUTEX: &str = "Local\\SExplorer.SingleInstance.v1";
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

pub enum Instance {
    /* The first SExplorer: it stays in memory when its window is closed. */
    Resident(InstanceGuard),
    /* One more window beside the ones already open. */
    Extra,
    /* A window that waited in memory took over. */
    Done,
}

/* Every launch gets its own window, as in File Explorer. One that waits in memory is used
when there is one, so opening a window costs no process, graphics or font start-up. A
`--background` launch (at sign-in) that finds SExplorer running has nothing to do. */
pub fn acquire_or_forward(paths: &[PathBuf], background: bool) -> Result<Instance, LaunchError> {
    let name = wide(INSTANCE_MUTEX);
    let handle = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }
        .map_err(|e| LaunchError::MutexCreate(e.to_string()))?;
    if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        return Ok(Instance::Resident(InstanceGuard { handle }));
    }
    unsafe {
        let _ = CloseHandle(handle);
    }
    if background || crate::core::window_family::open_in_waiting_window(paths) {
        return Ok(Instance::Done);
    }
    Ok(Instance::Extra)
}

pub fn resident_is_running() -> bool {
    open_resident_mutex().is_some_and(|handle| {
        unsafe {
            let _ = CloseHandle(handle);
        }
        true
    })
}

/* Returns once the resident SExplorer has ended, however it ended. */
pub fn wait_for_resident_to_end() {
    let Some(handle) = open_resident_mutex() else {
        return;
    };
    unsafe {
        WaitForSingleObject(handle, INFINITE);
        let _ = ReleaseMutex(handle);
        let _ = CloseHandle(handle);
    }
}

fn open_resident_mutex() -> Option<HANDLE> {
    let name = wide(INSTANCE_MUTEX);
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(name.as_ptr())) }.ok()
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

pub(crate) fn wide(value: &str) -> Vec<u16> {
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
