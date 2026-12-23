/* The rows that archive programs add to Windows' right-click menu. */

use crate::core::file_dialogs as dialogs;
use crate::core::utils::files::{compress_to_zip, extract_archive};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct AppCommand {
    pub label: String,
    pub enabled: bool,
    pub icon_rgba: Option<(usize, usize, Vec<u8>)>,
    pub children: Vec<AppCommand>,
    target: Action,
}

#[derive(Clone, Debug)]
enum Action {
    Compress(Vec<PathBuf>),
    Extract(Vec<PathBuf>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Items,
    FolderBackground,
}

const ARCHIVES: [&str; 14] = [
    "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "iso", "cab", "jar",
];

pub fn is_archive(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ARCHIVES.contains(&e.to_ascii_lowercase().as_str()))
}

pub fn commands_for(
    paths: &[PathBuf],
    place: Place,
    _on_change: impl Fn() + Send + 'static,
) -> Vec<AppCommand> {
    if place == Place::FolderBackground || paths.is_empty() {
        return Vec::new();
    }
    let command = |label: &str, target| AppCommand {
        label: label.to_string(),
        enabled: true,
        icon_rgba: None,
        children: Vec::new(),
        target,
    };
    let mut commands = Vec::new();
    if paths.iter().all(|path| is_archive(path)) {
        commands.push(command("Extract All", Action::Extract(paths.to_vec())));
    }
    commands.push(command(
        "Compress to ZIP file",
        Action::Compress(paths.to_vec()),
    ));
    commands
}

pub fn run(command: &AppCommand) {
    let action = command.target.clone();
    std::thread::spawn(move || {
        let result = match &action {
            Action::Compress(paths) => compress_to_zip(paths).map(|_| ()),
            Action::Extract(paths) => paths.iter().try_for_each(|path| extract_archive(path)),
        };
        if let Err(err) = result
            && err.raw_os_error() != Some(libc::ECANCELED)
        {
            let title = match action {
                Action::Compress(_) => "Could not compress the files",
                Action::Extract(_) => "Could not extract the archive",
            };
            dialogs::tell(title, err.to_string());
        }
        dialogs::request_reload();
    });
}
