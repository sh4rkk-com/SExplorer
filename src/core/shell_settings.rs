/* File Explorer preferences and shell registrations that SExplorer follows.
Everything here only reads the registry; SExplorer never writes Explorer's
own settings. */

use std::path::{Path, PathBuf};

#[cfg(windows)]
#[path = "windows/shell_settings.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/shell_settings.rs"]
mod native;
#[allow(unused_imports)]
pub use native::*;

pub(crate) fn app_mode_is_light(apps_use_light_theme: Option<u32>) -> bool {
    apps_use_light_theme != Some(0)
}

/* Where File Explorer opens new windows and tabs ("Open File Explorer to" in its
options): 1 This PC, 3 Downloads, 4 OneDrive, anything else or unset Home. A
folder that is not available falls back to Home, as Explorer does. */
pub(crate) fn launch_folder_for(
    launch_to: Option<u32>,
    downloads: Option<PathBuf>,
    onedrive: Option<PathBuf>,
) -> PathBuf {
    let home = || PathBuf::from(crate::core::fs::MY_HOME_PATH);
    match launch_to {
        Some(1) => PathBuf::from(crate::core::fs::MY_PC_PATH),
        Some(3) => downloads.unwrap_or_else(home),
        Some(4) => onedrive.unwrap_or_else(home),
        _ => home(),
    }
}

pub fn explorer_launch_folder() -> PathBuf {
    let existing = |path: PathBuf| path.is_dir().then_some(path);
    launch_folder_for(
        explorer_dword("LaunchTo"),
        dirs::download_dir().and_then(existing),
        std::env::var_os("OneDrive")
            .map(PathBuf::from)
            .and_then(existing),
    )
}

/* The saved start folder is a sentinel until the user picks a folder in
Settings; the sentinel follows Explorer's own choice. */
pub fn resolve_start_path(saved: &Path) -> PathBuf {
    if saved.as_os_str() == crate::core::fs::MY_PC_PATH {
        explorer_launch_folder()
    } else {
        saved.to_path_buf()
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn is_protected_system_file(attributes: u32) -> bool {
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    attributes & (HIDDEN | SYSTEM) == (HIDDEN | SYSTEM)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerceivedKind {
    Image,
    Video,
    Other,
}

/* The name Explorer shows for an item: shortcut extensions are always dropped, known
ones when Windows is set to hide them. */
pub fn display_name(name: &str, path: &Path, is_dir: bool) -> String {
    if !is_dir
        && (never_shows_extension(path) || (hides_known_extensions() && is_registered_type(path)))
    {
        if let Some(stem) = Path::new(name).file_stem().and_then(|s| s.to_str()) {
            return stem.to_string();
        }
    }
    name.to_string()
}

/* One entry of Explorer's New menu, from an extension's ShellNew key. */
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellNewEntry {
    pub extension: String,
    pub type_name: String,
    pub template: ShellNewTemplate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellNewTemplate {
    Empty,
    File(PathBuf),
    Data(Vec<u8>),
    #[cfg_attr(not(windows), allow(dead_code))]
    Command(String),
}

/* Creates the item for one entry of Explorer's New menu, by its label: the
registered template when there is one, else an empty file of that type. */
pub fn create_new_of_type(dir: &Path, type_name: &str) -> std::io::Result<Option<PathBuf>> {
    if let Some(entry) = shell_new_entries()
        .into_iter()
        .find(|e| e.type_name.eq_ignore_ascii_case(type_name))
    {
        return create_shell_new(dir, &entry);
    }
    let ext = extension_for_type_name(type_name)
        .ok_or_else(|| std::io::Error::other(format!("no file type named {type_name}")))?;
    let entry = ShellNewEntry {
        extension: ext,
        type_name: type_name.to_string(),
        template: ShellNewTemplate::Empty,
    };
    create_shell_new(dir, &entry)
}

/* "New Text Document.txt", then "New Text Document (2).txt", like Explorer. */
pub fn new_item_name(dir: &Path, base: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{base}{ext}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| dir.join(format!("{base} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/* Creates the New item for `entry` in `dir` and returns its path. A Command
entry (the Shortcut wizard) is started instead and returns None. */
pub fn create_shell_new(dir: &Path, entry: &ShellNewEntry) -> std::io::Result<Option<PathBuf>> {
    let base = format!("New {}", entry.type_name);
    let target = new_item_name(dir, &base, &entry.extension);
    match &entry.template {
        ShellNewTemplate::Empty => std::fs::write(&target, [])?,
        ShellNewTemplate::Data(bytes) => std::fs::write(&target, bytes)?,
        ShellNewTemplate::File(source) => {
            std::fs::copy(source, &target)?;
        }
        ShellNewTemplate::Command(command) => {
            run_shell_new_command(command, &target)?;
            return Ok(None);
        }
    }
    Ok(Some(target))
}

fn run_shell_new_command(command: &str, target: &Path) -> std::io::Result<()> {
    let mut parts = shell_new_command_args(&expand_env(command), target).into_iter();
    let program = parts
        .next()
        .ok_or_else(|| std::io::Error::other("empty ShellNew command"))?;
    std::process::Command::new(program)
        .args(parts)
        .spawn()
        .map(|_| ())
}

/* Commands receive the new item's path for %1 / %2, e.g. the Shortcut wizard
"rundll32.exe appwiz.cpl,NewLinkHere %1". The command is split into arguments
before the path goes in, so a path with spaces stays one argument. */
pub(crate) fn shell_new_command_args(command: &str, target: &Path) -> Vec<String> {
    let target = target.to_string_lossy();
    split_command_line(command)
        .into_iter()
        .map(|part| part.replace("%1", &target).replace("%2", &target))
        .collect()
}

pub(crate) fn expand_env(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 && !after[..end].chars().all(|c| c.is_ascii_digit()) => {
                let name = &after[..end];
                out.push_str(&std::env::var(name).unwrap_or_else(|_| format!("%{name}%")));
                rest = &after[end + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn split_command_line(line: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for ch in line.chars() {
        match ch {
            '"' => quoted = !quoted,
            ' ' if !quoted => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

#[cfg(test)]
#[path = "../../tests/unit/shell_settings.rs"]
mod tests;
