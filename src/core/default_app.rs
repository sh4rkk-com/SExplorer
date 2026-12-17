/* Makes Windows open folders, drives and Win+E in SExplorer, and undoes it.

File Explorer itself stays within reach: its taskbar and Start icons, its own "Open" in a
folder's right-click menu, and every program that asks for it by name are left alone.

Only the current user's own keys are written, so neither direction needs admin rights.
Whatever opened folders before is remembered under SExplorer's own key and put back. */

use std::path::Path;

use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW, RegSetKeyValueW,
};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use windows::core::{HSTRING, PCWSTR};

use crate::core::shell_settings::{read_string, subkeys};

const CLASSES: &str = "Software\\Classes";
const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const OWN: &str = "Software\\SExplorer";
const VERB: &str = "sexplorer";
/* The shell object behind File Explorer's own icons. SExplorer
used to redirect it, so turning on also cleans that up. */
const FILE_EXPLORER: &str = "CLSID\\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}";
/* Windows leaves Win plus any letter listed here alone, from the next sign-in on. */
const EXPLORER_SETTINGS: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";
const DISABLED_HOTKEYS: &str = "DisabledHotkeys";
const DISABLED_BY_US: &str = "DisabledWinE";
const FOLDER_CLASSES: [&str; 2] = ["Directory", "Drive"];

#[derive(Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: String,
    pub name: &'static str,
    pub value: String,
}

pub fn entries(exe: &Path) -> Vec<Entry> {
    let exe = exe.to_string_lossy();
    let mut list = Vec::new();
    let mut add = |key: String, name: &'static str, value: String| {
        list.push(Entry { key, name, value });
    };
    for class in FOLDER_CLASSES {
        let shell = format!("{CLASSES}\\{class}\\shell");
        let verb = format!("{shell}\\{VERB}");
        add(verb.clone(), "", "Open in SExplorer".into());
        add(format!("{verb}\\command"), "", format!("\"{exe}\" \"%1\""));
        add(shell, "", VERB.into());
    }
    add(RUN.into(), "SExplorer", format!("\"{exe}\" --background"));
    list
}

pub fn turn_on(exe: &Path) -> windows::core::Result<()> {
    for class in FOLDER_CLASSES {
        let shell = format!("{CLASSES}\\{class}\\shell");
        if let Some(previous) = read_string(HKEY_CURRENT_USER, &shell, "")
            && previous != VERB
        {
            write(OWN, &format!("Previous{class}"), &previous)?;
        }
    }
    give_back_file_explorer();
    for entry in entries(exe) {
        write(&entry.key, entry.name, &entry.value)?;
    }
    let letters = read_string(HKEY_CURRENT_USER, EXPLORER_SETTINGS, DISABLED_HOTKEYS);
    if let Some(letters) = with_e(letters.as_deref()) {
        write(EXPLORER_SETTINGS, DISABLED_HOTKEYS, &letters)?;
        write(OWN, DISABLED_BY_US, "1")?;
    }
    announce();
    Ok(())
}

pub fn is_on() -> bool {
    let shell = format!("{CLASSES}\\{}\\shell", FOLDER_CLASSES[0]);
    read_string(HKEY_CURRENT_USER, &shell, "").as_deref() == Some(VERB)
}

pub fn turn_off() {
    delete_value(RUN, "SExplorer");
    give_back_file_explorer();
    for class in FOLDER_CLASSES {
        let shell = format!("{CLASSES}\\{class}\\shell");
        delete_tree(&format!("{shell}\\{VERB}"));
        if read_string(HKEY_CURRENT_USER, &shell, "").as_deref() == Some(VERB) {
            let kept = format!("Previous{class}");
            match read_string(HKEY_CURRENT_USER, OWN, &kept) {
                Some(previous) => {
                    let _ = write(&shell, "", &previous);
                }
                None => delete_value(&shell, ""),
            }
        }
    }
    if read_string(HKEY_CURRENT_USER, OWN, DISABLED_BY_US).is_some()
        && let Some(letters) = read_string(HKEY_CURRENT_USER, EXPLORER_SETTINGS, DISABLED_HOTKEYS)
    {
        match without_e(&letters) {
            Some(rest) => {
                let _ = write(EXPLORER_SETTINGS, DISABLED_HOTKEYS, &rest);
            }
            None => delete_value(EXPLORER_SETTINGS, DISABLED_HOTKEYS),
        }
    }
    delete_tree(OWN);
    announce();
}

fn give_back_file_explorer() {
    let file_explorer = format!("{CLASSES}\\{FILE_EXPLORER}");
    delete_tree(&format!("{file_explorer}\\shell\\opennewwindow"));
    for empty in [format!("{file_explorer}\\shell"), file_explorer] {
        if subkeys(HKEY_CURRENT_USER, &empty).is_empty() {
            delete_tree(&empty);
        }
    }
}

/* None: E is in the list already, so it is not ours to add or take away. */
fn with_e(letters: Option<&str>) -> Option<String> {
    let letters = letters.unwrap_or_default();
    (!letters.contains(['e', 'E'])).then(|| format!("{letters}E"))
}

/* None: nothing is left, so the value itself goes. */
fn without_e(letters: &str) -> Option<String> {
    let rest = letters.replace(['e', 'E'], "");
    (!rest.is_empty()).then_some(rest)
}

fn write(key: &str, name: &str, value: &str) -> windows::core::Result<()> {
    let data: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
    let name = HSTRING::from(name);
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            value_name(&name),
            REG_SZ.0,
            Some(data.as_ptr().cast()),
            (data.len() * 2) as u32,
        )
    }
    .ok()
}

fn value_name(name: &HSTRING) -> PCWSTR {
    if name.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(name.as_ptr())
    }
}

/* A key or value that is already gone is what turning off wants. */
fn delete_value(key: &str, name: &str) {
    let name = HSTRING::from(name);
    let _ =
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), value_name(&name)) };
}

fn delete_tree(key: &str) {
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
}

fn announce() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

#[cfg(test)]
#[path = "../../tests/unit/default_app.rs"]
mod tests;
