/* What core needs to ask macOS itself, where Linux reads a file or asks gsettings. */

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use objc2_app_kit::{NSPasteboard, NSWorkspace};
use objc2_foundation::{NSArray, NSString, NSURL, NSUserDefaults};
use std::path::{Path, PathBuf};

/* System Settings > Appearance. Light is the default and leaves the key out. */
pub fn is_dark_mode() -> bool {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str("AppleInterfaceStyle");
    defaults
        .stringForKey(&key)
        .is_some_and(|style| style.to_string().eq_ignore_ascii_case("dark"))
}

/* Goes up whenever anything is copied, by any program. */
pub fn pasteboard_change_count() -> isize {
    NSPasteboard::generalPasteboard().changeCount()
}

/* File types and the apps for them, from Uniform Type Identifiers and LaunchServices: what
the freedesktop.org MIME database and .desktop files are on Linux. Types stay MIME types,
so everything that goes by them works as on Linux. */

#[link(name = "UniformTypeIdentifiers", kind = "framework")]
unsafe extern "C" {}

fn ut_type(by: &str, value: &str) -> Option<Retained<AnyObject>> {
    let value = NSString::from_str(value);
    unsafe {
        match by {
            "extension" => msg_send![class!(UTType), typeWithFilenameExtension: &*value],
            _ => msg_send![class!(UTType), typeWithMIMEType: &*value],
        }
    }
}

/* "image/png" for "photo.png"; None where macOS knows no MIME type for it. */
pub fn mime_for_extension(extension: &str) -> Option<String> {
    let kind = ut_type("extension", extension)?;
    let mime: Option<Retained<NSString>> = unsafe { msg_send![&*kind, preferredMIMEType] };
    mime.map(|mime| mime.to_string())
}

/* An installed app: the bundle and the name Finder shows. */
pub struct AppBundle {
    pub path: PathBuf,
    pub name: String,
}

fn bundle(url: &NSURL) -> Option<AppBundle> {
    let path = PathBuf::from(url.path()?.to_string());
    let name = path.file_stem()?.to_string_lossy().into_owned();
    Some(AppBundle { path, name })
}

/* The apps that open this type, the default one first. */
pub fn apps_for_mime(mime: &str) -> Vec<AppBundle> {
    let Some(kind) = ut_type("mime", mime) else {
        return Vec::new();
    };
    let workspace = NSWorkspace::sharedWorkspace();
    let default: Option<Retained<NSURL>> =
        unsafe { msg_send![&*workspace, URLForApplicationToOpenContentType: &*kind] };
    let all: Option<Retained<NSArray<NSURL>>> =
        unsafe { msg_send![&*workspace, URLsForApplicationsToOpenContentType: &*kind] };
    let mut found: Vec<AppBundle> = default.iter().filter_map(|url| bundle(url)).collect();
    for url in all.iter().flat_map(|all| all.iter()) {
        if let Some(app) = bundle(&url)
            && !found.iter().any(|other| other.path == app.path)
        {
            found.push(app);
        }
    }
    found
}

/* Every app in the places Finder's Applications folder shows. */
pub fn installed_apps() -> Vec<AppBundle> {
    let home = dirs::home_dir().map(|home| home.join("Applications"));
    let places = [
        Some(PathBuf::from("/Applications")),
        Some(PathBuf::from("/Applications/Utilities")),
        Some(PathBuf::from("/System/Applications")),
        Some(PathBuf::from("/System/Applications/Utilities")),
        home,
    ];
    let mut found: Vec<AppBundle> = places
        .into_iter()
        .flatten()
        .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "app"))
        .filter_map(|path| {
            let name = path.file_stem()?.to_string_lossy().into_owned();
            Some(AppBundle { path, name })
        })
        .collect();
    found.sort_by_key(|app| app.name.to_lowercase());
    found
}

/* Opens the files with this app, as Finder's Open With does. */
pub fn open_with(app: &Path, files: &[PathBuf]) -> std::process::Command {
    let mut command = std::process::Command::new("/usr/bin/open");
    command.arg("-a").arg(app).arg("--").args(files);
    command
}

#[cfg(test)]
#[path = "../../../tests/unit/macos_apple.rs"]
mod tests;
