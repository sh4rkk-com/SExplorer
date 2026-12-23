/* Windows' share sheet has no counterpart on Linux; a mail with the files attached is what
other file managers offer in its place. */

use crate::core::window_handle::HWND;
use std::path::PathBuf;

pub fn share_files(paths: Vec<PathBuf>, _owner: HWND) -> std::io::Result<()> {
    let mut command = std::process::Command::new("xdg-email");
    for path in paths {
        command.arg("--attach").arg(path);
    }
    crate::core::desktop_entries::start(command)
}
