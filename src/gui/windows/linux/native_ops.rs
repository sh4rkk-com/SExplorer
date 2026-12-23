use crate::core::desktop_entries as desktop;
use crate::core::file_dialogs as dialogs;
use crate::core::fs::{DateStyle, FileItem};
use std::path::{Path, PathBuf};

pub fn show_properties(paths: &[PathBuf]) {
    crate::gui::windows::properties::open(paths);
}

pub fn open_url(url: &str) {
    if let Err(err) = desktop::open_url(url) {
        dialogs::tell("Could not open the link", err.to_string());
    }
}

/* Opens a file as a double-click does, in the folder it lies in. */
pub fn open_file(path: &Path) {
    let path = path.to_path_buf();
    std::thread::spawn(move || desktop::open_or_tell(&path));
}

pub fn rename_item(source: &Path, new_name: &str) -> std::io::Result<()> {
    crate::core::utils::files::rename_item(source, new_name).inspect_err(|err| {
        let reason = if err.kind() == std::io::ErrorKind::AlreadyExists {
            format!("There is already an item named \"{new_name}\" in this folder.")
        } else {
            crate::core::utils::files::plain_reason(err)
        };
        dialogs::tell("Could not rename the item", reason);
    })
}

pub fn recycle_bin_items(date_style: DateStyle, time_format_24h: bool) -> Vec<FileItem> {
    crate::core::fs::read_recycle_bin(date_style, time_format_24h)
}

pub fn display_name(path: &Path) -> Option<String> {
    crate::core::drives::drive_label(path)
}

/* Places beyond the file system, such as the network, belong to the desktop. */
pub fn open_shell_place(target: &str) {
    use crate::gui::windows::containers::explorer_chrome::{
        EVERYTHING, SHELL_NETWORK, SHELL_RECYCLE_BIN, SHELL_THIS_PC,
    };
    let place = target.strip_prefix("shell:").unwrap_or(target);
    let url = match place {
        EVERYTHING => return crate::core::window_family::open_everything(),
        SHELL_NETWORK | "NetworkPlacesFolder" => "network:///",
        SHELL_RECYCLE_BIN => "trash:///",
        SHELL_THIS_PC => "computer:///",
        place => place,
    };
    open_url(url);
}

pub fn is_hidden_or_system(path: &Path) -> bool {
    crate::core::fs::is_hidden_path(path)
}

pub fn open_terminal(dir: &Path) {
    if let Err(err) = desktop::open_terminal(dir) {
        dialogs::tell("Could not open a terminal", err.to_string());
    }
}

/* True: the line was a command and it was started, or failed with a message. */
pub fn run_typed_command(line: &str, dir: &Path) -> bool {
    match desktop::run_typed(line, dir) {
        Ok(known) => known,
        Err(err) => {
            dialogs::tell(line, err.to_string());
            true
        }
    }
}

pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.contains(['/', '\0'])
}

pub fn tell(title: &str, text: &str) {
    dialogs::tell(title, text);
}
