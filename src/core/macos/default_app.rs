/* Makes SExplorer the file manager on macOS. Only ever done when the user asks.

NSFileViewer is the setting a Mac has for this: "Show in Finder" in other programs, and
every program that reveals a file, open the file viewer it names. Path Finder and ForkLift
go by it as well. Opening a folder itself stays with Finder: macOS refuses to give the
folder type to another program (LaunchServices answers paramErr). It is asked all the
same, in case a later macOS allows it. Finder also keeps the Desktop and the Dock's Trash.
What was set before is kept, so that turning this off gives it back. */

use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

use objc2::rc::Retained;
use objc2_foundation::{NSBundle, NSString, NSUserDefaults};

const FOLDERS: &str = "public.folder";
const FINDER: &str = "com.apple.finder";
/* Every role: viewer, editor and shell. */
const ALL_ROLES: u32 = 0xFFFF_FFFF;

#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C" {
    fn LSSetDefaultRoleHandlerForContentType(
        kind: *const NSString,
        role: u32,
        bundle: *const NSString,
    ) -> i32;
    fn LSCopyDefaultRoleHandlerForContentType(kind: *const NSString, role: u32) -> *mut NSString;
}

fn previous_file() -> Option<PathBuf> {
    let dir = crate::core::indexer::app_data_dir()?;
    Some(dir.join("previous-folder-app"))
}

/* The bundle this copy runs from; only an app bundle can be chosen by LaunchServices. */
fn own_id() -> Result<String> {
    NSBundle::mainBundle()
        .bundleIdentifier()
        .map(|id| id.to_string())
        .ok_or_else(|| {
            Error::other("SExplorer must run from SExplorer.app; tools/install-macos.sh makes it")
        })
}

/* The program that opens folders, as LaunchServices has it. */
fn folder_app() -> Option<String> {
    let kind = NSString::from_str(FOLDERS);
    let id = unsafe { LSCopyDefaultRoleHandlerForContentType(&*kind, ALL_ROLES) };
    /* A copy that is ours to release. */
    let id: Retained<NSString> = unsafe { Retained::from_raw(id) }?;
    Some(id.to_string())
}

fn choose_folder_app(id: &str) -> Result<()> {
    let (kind, bundle) = (NSString::from_str(FOLDERS), NSString::from_str(id));
    match unsafe { LSSetDefaultRoleHandlerForContentType(&*kind, ALL_ROLES, &*bundle) } {
        0 => Ok(()),
        status => Err(Error::other(format!(
            "LaunchServices could not change the default ({status})"
        ))),
    }
}

/* The global NSFileViewer default; Finder when it is not set. */
fn file_viewer() -> String {
    let key = NSString::from_str("NSFileViewer");
    NSUserDefaults::standardUserDefaults()
        .stringForKey(&key)
        .map(|id| id.to_string())
        .unwrap_or_else(|| FINDER.to_string())
}

fn set_file_viewer(id: &str) -> Result<()> {
    let mut command = Command::new("/usr/bin/defaults");
    if id == FINDER {
        command.args(["delete", "-g", "NSFileViewer"]);
        let _ = command.output()?;
        return Ok(());
    }
    command.args(["write", "-g", "NSFileViewer", "-string", id]);
    match command.status()? {
        status if status.success() => Ok(()),
        _ => Err(Error::other("macOS did not take the new file viewer")),
    }
}

pub fn turn_on(_exe: &Path) -> Result<()> {
    let id = own_id()?;
    let before = file_viewer();
    if !before.eq_ignore_ascii_case(&id)
        && let Some(file) = previous_file()
    {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(file, before)?;
    }
    set_file_viewer(&id)?;
    if folder_app().is_none_or(|app| !app.eq_ignore_ascii_case(&id))
        && let Err(err) = choose_folder_app(&id)
    {
        eprintln!("Folders still open in Finder; macOS does not let them go: {err}");
    }
    Ok(())
}

pub fn is_on() -> bool {
    own_id().is_ok_and(|id| file_viewer().eq_ignore_ascii_case(&id))
}

pub fn turn_off() {
    if !is_on() {
        return;
    }
    let before = previous_file()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| FINDER.to_string());
    if let Err(err) = set_file_viewer(&before) {
        eprintln!("Could not give the file viewer back: {err}");
    }
    if own_id().is_ok_and(|id| folder_app().is_some_and(|app| app.eq_ignore_ascii_case(&id))) {
        let _ = choose_folder_app(FINDER);
    }
}
