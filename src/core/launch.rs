use crate::core::fs::{MY_HOME_PATH, MY_PC_PATH, MY_RECYCLE_BIN_PATH};
use fluent_bundle::{FluentArgs, FluentBundle, FluentResource};
use rust_embed::RustEmbed;
use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use unic_langid::LanguageIdentifier;

#[cfg(windows)]
#[path = "windows/launch.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/launch.rs"]
mod native;
#[allow(unused_imports)]
pub use native::*;

#[derive(RustEmbed)]
#[folder = "locales/"]
struct LaunchLocalizations;

#[derive(Debug, Default)]
pub struct LaunchOptions {
    pub paths: Vec<PathBuf>,
    pub new_window: bool,
    pub background: bool,
    pub quit: bool,
    /* The window that searches every drive. */
    pub everything: bool,
    /* What to search for there: all that follows --everything. */
    pub search: String,
    /* The file with the tab that this window opens for; see `window_family`. */
    pub float: Option<PathBuf>,
    /* An item to select in the folder it lies in. */
    pub select: Option<PathBuf>,
    /* Some(true) makes SExplorer the default for folders, Some(false) undoes it. */
    pub set_default: Option<bool>,
    /* Where to write the app icon as a PNG; tools/install-macos.sh makes the bundle's from it. */
    pub app_icon: Option<PathBuf>,
}

#[derive(Debug)]
pub enum LaunchError {
    UnknownOption(String),
    InvalidDirectory(PathBuf),
    #[cfg_attr(not(windows), allow(dead_code))]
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

pub fn parse_args<I, S>(args: I) -> Result<LaunchOptions, LaunchError>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
{
    let mut options = LaunchOptions::default();
    let mut after_double_dash = false;

    for raw in args.into_iter().skip(1) {
        let raw: OsString = raw.into();
        let arg = raw.to_string_lossy().into_owned();
        if options.everything {
            if !options.search.is_empty() {
                options.search.push(' ');
            }
            options.search.push_str(&arg);
        } else if !after_double_dash && arg == "--" {
            after_double_dash = true;
        } else if !after_double_dash && arg == "--new-window" {
            options.new_window = true;
        } else if !after_double_dash && arg == "--background" {
            options.background = true;
        } else if !after_double_dash && arg == "--quit" {
            options.quit = true;
        } else if cfg!(not(windows)) && !after_double_dash && arg == "--everything" {
            options.everything = true;
        } else if cfg!(not(windows))
            && !after_double_dash
            && let Some(file) = value_of(&raw, "--float=")
        {
            options.float = Some(file);
        } else if cfg!(not(windows))
            && !after_double_dash
            && let Some(item) = value_of(&raw, "--select=")
        {
            options.select = Some(item);
        } else if cfg!(target_os = "macos")
            && !after_double_dash
            && let Some(file) = value_of(&raw, "--app-icon=")
        {
            options.app_icon = Some(file);
        } else if !after_double_dash && arg == "--make-default" {
            options.set_default = Some(true);
        } else if !after_double_dash && arg == "--undo-default" {
            options.set_default = Some(false);
        } else if !after_double_dash && arg.starts_with('-') {
            return Err(LaunchError::UnknownOption(arg));
        } else if !arg.is_empty() {
            options.paths.push(path_from_argument(&raw));
        }
    }

    Ok(options)
}

fn value_of(raw: &OsStr, option: &str) -> Option<PathBuf> {
    let value = raw.as_encoded_bytes().strip_prefix(option.as_bytes())?;
    /* What is left after text that is valid by itself is whole again. */
    Some(PathBuf::from(unsafe {
        OsStr::from_encoded_bytes_unchecked(value)
    }))
}

/* Other programs may hand over a file URI, and a relative path counts from where the
command was given. */
fn path_from_argument(raw: &OsStr) -> PathBuf {
    /* A name in an old encoding is no text, but it is still a path. */
    let Some(arg) = raw.to_str() else {
        let path = PathBuf::from(raw);
        return std::path::absolute(&path).unwrap_or(path);
    };
    #[cfg(not(windows))]
    if let Some(path) = crate::core::utils::clipboard::parse_uris(arg)
        .into_iter()
        .next()
    {
        return path;
    }
    let path = normalize_path(PathBuf::from(arg));
    if cfg!(windows) || is_virtual_path(&path) {
        return path;
    }
    std::path::absolute(&path).unwrap_or(path)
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
    #[cfg_attr(not(windows), allow(dead_code))]
    Resident(InstanceGuard),
    /* One more window beside the ones already open. */
    Extra,
    /* A window that waited in memory took over. */
    Done,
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
    if cfg!(windows)
        && let Some(root) = value.strip_suffix('"')
    {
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

#[derive(Debug, PartialEq, Eq)]
pub enum Destination {
    Browse(PathBuf),
    Open(PathBuf),
}

pub fn destination(path: PathBuf) -> Destination {
    if !is_virtual_path(&path) && path.is_file() {
        Destination::Open(path)
    } else {
        Destination::Browse(path)
    }
}

pub fn is_virtual_path(path: &Path) -> bool {
    matches!(
        path.to_string_lossy().as_ref(),
        MY_PC_PATH | MY_RECYCLE_BIN_PATH | MY_HOME_PATH
    ) || is_own_place(path)
}

#[cfg(test)]
#[path = "../../tests/unit/launch.rs"]
mod tests;
