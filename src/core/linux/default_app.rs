/* Makes SExplorer the program that opens folders. Only ever done when the user asks. */

use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

const ID: &str = "sexplorer.desktop";
const FOLDERS: &str = "inode/directory";

fn previous_file() -> Option<PathBuf> {
    let dir = dirs::data_local_dir()?.join("SExplorer");
    Some(dir.join("previous-folder-app"))
}

fn current() -> Option<String> {
    let output = Command::new("xdg-mime")
        .args(["query", "default", FOLDERS])
        .output()
        .ok()?;
    let id = String::from_utf8(output.stdout).ok()?.trim().to_string();
    (!id.is_empty()).then_some(id)
}

fn choose(id: &str) -> Result<()> {
    let status = Command::new("xdg-mime")
        .args(["default", id, FOLDERS])
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::other("xdg-mime could not change the default"))
    }
}

fn entry_file() -> Result<PathBuf> {
    Ok(dirs::data_dir()
        .ok_or_else(|| Error::other("no home folder"))?
        .join("applications")
        .join(ID))
}

pub fn entry_text(exe: &Path) -> String {
    let exe = exe.display().to_string();
    let exe = exe.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "[Desktop Entry]\nType=Application\nName=SExplorer\nGenericName=File Explorer\n\
         Comment=Browse and search files\nExec=\"{exe}\" %F\nIcon=sexplorer\nTerminal=false\n\
         StartupNotify=true\nStartupWMClass=SExplorer\n\
         Categories=System;FileTools;FileManager;\nMimeType=inode/directory;\n\
         Keywords=files;folders;explorer;search;everything;\nActions=new-window;everything;\n\n\
         [Desktop Action new-window]\nName=New window\nExec=\"{exe}\" --new-window\n\n\
         [Desktop Action everything]\nName=Search Everything\nExec=\"{exe}\" --everything\n"
    )
}

pub fn turn_on(exe: &Path) -> Result<()> {
    let entry = entry_file()?;
    if !entry.exists() {
        if let Some(dir) = entry.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&entry, entry_text(exe))?;
    }
    if let (Some(before), Some(file)) = (current().filter(|id| id != ID), previous_file()) {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(file, before)?;
    }
    choose(ID)
}

pub fn is_on() -> bool {
    current().is_some_and(|id| id == ID)
}

pub fn turn_off() {
    let before = previous_file()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty());
    if is_on()
        && let Some(before) = before
        && let Err(err) = choose(&before)
    {
        eprintln!("Could not restore the default file manager: {err}");
    }
}
