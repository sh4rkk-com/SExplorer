/* File Explorer preferences and shell registrations that SExplorer follows.
Everything here only reads the registry; SExplorer never writes Explorer's
own settings. */

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use windows::Win32::System::Registry::{
    HKEY, HKEY_CLASSES_ROOT, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_DWORD, RRF_RT_REG_EXPAND_SZ,
    RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegGetValueW, RegOpenKeyExW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

const EXPLORER_ADVANCED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced";
const TYPED_PATHS: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\TypedPaths";

pub fn read_dword(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let mut value: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            root,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    status.is_ok().then_some(value)
}

/* A string value; an empty `name` reads the key's default value. */
pub fn read_string(root: HKEY, key: &str, name: &str) -> Option<String> {
    let name_h = HSTRING::from(name);
    let name_ptr = if name.is_empty() {
        PCWSTR::null()
    } else {
        PCWSTR(name_h.as_ptr())
    };
    let key_h = HSTRING::from(key);
    let mut size: u32 = 0;
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
    unsafe {
        if RegGetValueW(root, &key_h, name_ptr, flags, None, None, Some(&mut size)).is_err() {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2) + 1];
        let mut size = (buf.len() * 2) as u32;
        RegGetValueW(
            root,
            &key_h,
            name_ptr,
            flags,
            None,
            Some(buf.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
        .ok()
        .ok()?;
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..len]))
    }
}

fn key_exists(root: HKEY, key: &str) -> bool {
    let mut handle = HKEY::default();
    unsafe {
        let ok = RegOpenKeyExW(root, &HSTRING::from(key), None, KEY_READ, &mut handle).is_ok();
        if ok {
            let _ = RegCloseKey(handle);
        }
        ok
    }
}

/* Explorer is light or dark as Windows' app mode says ("Choose your app mode"
in Settings), and follows it when it changes. Unset means light, as on a
fresh install. */
const PERSONALIZE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";

pub(crate) fn app_mode_is_light(apps_use_light_theme: Option<u32>) -> bool {
    apps_use_light_theme != Some(0)
}

pub fn windows_app_mode_is_light() -> bool {
    app_mode_is_light(read_dword(
        HKEY_CURRENT_USER,
        PERSONALIZE,
        "AppsUseLightTheme",
    ))
}

pub fn explorer_dword(name: &str) -> Option<u32> {
    read_dword(HKEY_CURRENT_USER, EXPLORER_ADVANCED, name)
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

/* Explorer keeps files that are both hidden and system ("protected operating
system files", such as desktop.ini) out of sight even when hidden items are
shown, unless the user turned that off. */
pub fn shows_protected_files() -> bool {
    static VALUE: OnceLock<bool> = OnceLock::new();
    *VALUE.get_or_init(|| explorer_dword("ShowSuperHidden") == Some(1))
}

pub fn is_protected_system_file(attributes: u32) -> bool {
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    attributes & (HIDDEN | SYSTEM) == (HIDDEN | SYSTEM)
}

/* File types whose extension Explorer never shows (shortcuts, internet links),
found through the NeverShowExt value on the type's ProgID. */
pub fn never_shows_extension(path: &Path) -> bool {
    static CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = format!(".{}", ext.to_ascii_lowercase());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some(&hit) = map.get(&ext)
    {
        return hit;
    }
    let hidden = read_string(HKEY_CLASSES_ROOT, &ext, "")
        .filter(|progid| !progid.is_empty())
        .is_some_and(|progid| never_show_value_exists(&progid));
    if let Ok(mut map) = cache.lock() {
        map.insert(ext, hidden);
    }
    hidden
}

fn never_show_value_exists(progid: &str) -> bool {
    let mut handle = HKEY::default();
    unsafe {
        if RegOpenKeyExW(
            HKEY_CLASSES_ROOT,
            &HSTRING::from(progid),
            None,
            KEY_READ,
            &mut handle,
        )
        .is_err()
        {
            return false;
        }
        let found = RegGetValueW(
            handle,
            PCWSTR::null(),
            &HSTRING::from("NeverShowExt"),
            windows::Win32::System::Registry::RRF_RT_ANY,
            None,
            None,
            None,
        )
        .is_ok();
        let _ = RegCloseKey(handle);
        found
    }
}

/* Types whose icon comes from each file rather than from the type: their
DefaultIcon is "%1", or they register an icon handler (programs, shortcuts,
icon files, internet shortcuts). */
pub fn has_per_file_icon(path: &Path) -> bool {
    static CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = format!(".{}", ext.to_ascii_lowercase());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some(&hit) = map.get(&ext)
    {
        return hit;
    }
    let progid = read_string(HKEY_CLASSES_ROOT, &ext, "").unwrap_or_default();
    let per_file = matches!(
        ext.as_str(),
        ".exe" | ".lnk" | ".ico" | ".url" | ".cur" | ".ani" | ".scr" | ".appref-ms"
    ) || (!progid.is_empty()
        && (read_string(HKEY_CLASSES_ROOT, &format!("{progid}\\DefaultIcon"), "")
            .is_some_and(|v| v.trim() == "%1")
            || key_exists(
                HKEY_CLASSES_ROOT,
                &format!("{progid}\\ShellEx\\IconHandler"),
            )));
    if let Ok(mut map) = cache.lock() {
        map.insert(ext, per_file);
    }
    per_file
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PerceivedKind {
    Image,
    Video,
    Other,
}

/* Where Windows keeps its own icon for an image type: the one its built-in file
type uses in imageres.dll, or the general picture icon for types without one.
Apps that take over a type do not change it. */
pub fn picture_icon_location(extension: &str) -> (String, i32) {
    let registered = read_string(HKEY_CLASSES_ROOT, &format!(".{extension}"), "")
        .and_then(|class| read_string(HKEY_CLASSES_ROOT, &format!("{class}\\DefaultIcon"), ""));
    windows_picture_icon(registered.as_deref())
}

pub(crate) fn windows_picture_icon(registered: Option<&str>) -> (String, i32) {
    const IMAGERES: &str = "imageres.dll";
    const PICTURE: i32 = -72;
    registered
        .and_then(|location| location.rsplit_once(','))
        .filter(|(file, _)| file.trim().to_ascii_lowercase().ends_with(IMAGERES))
        .and_then(|(file, index)| Some((file.trim().to_string(), index.trim().parse().ok()?)))
        .unwrap_or_else(|| (IMAGERES.to_string(), PICTURE))
}

/* What kind of content Windows says a file holds, by its extension. */
pub fn perceived_kind(path: &Path) -> PerceivedKind {
    use windows::Win32::UI::Shell::AssocGetPerceivedType;
    use windows::Win32::UI::Shell::Common::{
        PERCEIVED, PERCEIVED_TYPE_IMAGE, PERCEIVED_TYPE_VIDEO,
    };
    static CACHE: OnceLock<Mutex<HashMap<String, PerceivedKind>>> = OnceLock::new();
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return PerceivedKind::Other;
    };
    let ext = format!(".{}", ext.to_ascii_lowercase());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock()
        && let Some(&hit) = map.get(&ext)
    {
        return hit;
    }
    let mut kind = PERCEIVED::default();
    let mut flags = 0u32;
    let result =
        unsafe { AssocGetPerceivedType(&HSTRING::from(ext.as_str()), &mut kind, &mut flags, None) };
    let value = match (result.is_ok(), kind) {
        (true, k) if k == PERCEIVED_TYPE_IMAGE => PerceivedKind::Image,
        (true, k) if k == PERCEIVED_TYPE_VIDEO => PerceivedKind::Video,
        _ => PerceivedKind::Other,
    };
    if let Ok(mut map) = cache.lock() {
        map.insert(ext, value);
    }
    value
}

pub fn subkeys(root: HKEY, key: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut handle = HKEY::default();
    unsafe {
        if RegOpenKeyExW(root, &HSTRING::from(key), None, KEY_READ, &mut handle).is_err() {
            return names;
        }
        loop {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            let status = RegEnumKeyExW(
                handle,
                names.len() as u32,
                Some(PWSTR(name.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            );
            if status.is_err() {
                break;
            }
            names.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        let _ = RegCloseKey(handle);
    }
    names
}

/* Plain text as it is, or the text behind an "@{package?ms-resource://...}" reference. */
pub fn resolve_resource_string(text: &str) -> Option<String> {
    if !text.starts_with('@') {
        return Some(text.to_string()).filter(|t| !t.is_empty() && !t.starts_with("ms-resource"));
    }
    let mut buffer = [0u16; 256];
    unsafe {
        windows::Win32::UI::Shell::SHLoadIndirectString(&HSTRING::from(text), &mut buffer, None)
    }
    .ok()?;
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len])).filter(|t| !t.is_empty())
}

pub fn explorer_nav_pane_sizer() -> Option<Vec<u8>> {
    let mut data = vec![0u8; 64];
    let mut size = data.len() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(
                "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Modules\\GlobalSettings\\Sizer",
            ),
            &HSTRING::from("PageSpaceControlSizer"),
            windows::Win32::System::Registry::RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then(|| {
        data.truncate(size as usize);
        data
    })
}

/* Explorer's "File name extensions" switch, read again now and then because SExplorer
stays in memory while people change it. Windows hides them until told otherwise. */
fn hides_known_extensions() -> bool {
    static CACHE: Mutex<Option<(std::time::Instant, bool)>> = Mutex::new(None);
    let Ok(mut cache) = CACHE.lock() else {
        return false;
    };
    if let Some((read, hidden)) = *cache
        && read.elapsed().as_secs() < 2
    {
        return hidden;
    }
    let hidden = read_dword(HKEY_CURRENT_USER, EXPLORER_ADVANCED, "HideFileExt") != Some(0);
    *cache = Some((std::time::Instant::now(), hidden));
    hidden
}

fn is_registered_type(path: &Path) -> bool {
    static CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = format!(".{}", ext.to_ascii_lowercase());
    let cache = CACHE.get_or_init(Default::default);
    if let Ok(map) = cache.lock()
        && let Some(&hit) = map.get(&ext)
    {
        return hit;
    }
    let registered = read_string(HKEY_CLASSES_ROOT, &ext, "").is_some_and(|p| !p.is_empty());
    if let Ok(mut map) = cache.lock() {
        map.insert(ext, registered);
    }
    registered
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

/* Paths typed into Explorer's address bar, newest first (url1, url2, ...). */
pub fn typed_paths() -> Vec<String> {
    let mut values: Vec<(u32, String)> = Vec::new();
    let mut handle = HKEY::default();
    unsafe {
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            &HSTRING::from(TYPED_PATHS),
            None,
            KEY_READ,
            &mut handle,
        )
        .is_err()
        {
            return Vec::new();
        }
        let mut index = 0;
        loop {
            let mut name = [0u16; 64];
            let mut name_len = name.len() as u32;
            let mut data = vec![0u8; 4096];
            let mut data_len = data.len() as u32;
            let status = RegEnumValueW(
                handle,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            );
            if status.is_err() {
                break;
            }
            index += 1;
            let key = String::from_utf16_lossy(&name[..name_len as usize]);
            let wide: Vec<u16> = data[..data_len as usize]
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .take_while(|&c| c != 0)
                .collect();
            if let Some(n) = key.strip_prefix("url").and_then(|n| n.parse::<u32>().ok()) {
                values.push((n, String::from_utf16_lossy(&wide)));
            }
        }
        let _ = RegCloseKey(handle);
    }
    values.sort_by_key(|(n, _)| *n);
    values
        .into_iter()
        .map(|(_, v)| v)
        .filter(|v| !v.is_empty())
        .collect()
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
    Command(String),
}

fn sub_keys(root: HKEY, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut handle = HKEY::default();
    unsafe {
        let key_h = HSTRING::from(key);
        let path = if key.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(key_h.as_ptr())
        };
        if RegOpenKeyExW(root, path, None, KEY_READ, &mut handle).is_err() {
            return out;
        }
        let mut index = 0;
        loop {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            if RegEnumKeyExW(
                handle,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
            .is_err()
            {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
            index += 1;
        }
        let _ = RegCloseKey(handle);
    }
    out
}

fn shell_new_key_for(ext: &str) -> Option<String> {
    let direct = format!("{ext}\\ShellNew");
    if key_exists(HKEY_CLASSES_ROOT, &direct) {
        return Some(direct);
    }
    let progid = read_string(HKEY_CLASSES_ROOT, ext, "")?;
    let nested = format!("{ext}\\{progid}\\ShellNew");
    key_exists(HKEY_CLASSES_ROOT, &nested).then_some(nested)
}

fn shell_new_template(key: &str) -> Option<ShellNewTemplate> {
    if read_string(HKEY_CLASSES_ROOT, key, "NullFile").is_some() {
        return Some(ShellNewTemplate::Empty);
    }
    if let Some(command) = read_string(HKEY_CLASSES_ROOT, key, "Command") {
        return Some(ShellNewTemplate::Command(command));
    }
    if let Some(file) = read_string(HKEY_CLASSES_ROOT, key, "FileName") {
        let path = PathBuf::from(&file);
        let full = if path.is_absolute() {
            path
        } else {
            let windows = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
            PathBuf::from(windows).join("ShellNew").join(path)
        };
        return Some(ShellNewTemplate::File(full));
    }
    read_string(HKEY_CLASSES_ROOT, key, "Data").map(|d| ShellNewTemplate::Data(d.into_bytes()))
}

/* Every file type with a New entry, sorted by name like Explorer's menu.
Folder and Shortcut are added by the caller, as Explorer lists them first. */
pub fn shell_new_entries() -> Vec<ShellNewEntry> {
    static CACHE: OnceLock<Vec<ShellNewEntry>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let mut entries: Vec<ShellNewEntry> = sub_keys(HKEY_CLASSES_ROOT, "")
                .into_iter()
                .filter(|k| k.starts_with('.') && k.len() > 1 && !k.eq_ignore_ascii_case(".lnk"))
                .filter_map(|ext| {
                    let key = shell_new_key_for(&ext)?;
                    let template = shell_new_template(&key)?;
                    let type_name = type_name_for(&ext);
                    Some(ShellNewEntry {
                        extension: ext.to_ascii_lowercase(),
                        type_name,
                        template,
                    })
                })
                .collect();
            entries.sort_by_key(|e| e.type_name.to_lowercase());
            entries.dedup_by(|a, b| a.type_name.eq_ignore_ascii_case(&b.type_name));
            entries
        })
        .clone()
}

/* The name Explorer's New menu shows: the ProgID's friendly name, else the
shell's type name for the extension. */
fn type_name_for(ext: &str) -> String {
    read_string(HKEY_CLASSES_ROOT, ext, "")
        .and_then(|progid| read_string(HKEY_CLASSES_ROOT, &progid, ""))
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| {
            crate::core::utils::files::get_file_type_name(
                ext.trim_start_matches('.'),
                &mut HashMap::new(),
            )
            .to_string()
        })
}

/* Finds the extension whose type name is `type_name` ("PY File" -> ".py"), for
New entries that packaged apps register outside the classic ShellNew keys. */
pub fn extension_for_type_name(type_name: &str) -> Option<String> {
    static FOUND: std::sync::Mutex<Option<HashMap<String, Option<String>>>> =
        std::sync::Mutex::new(None);
    let key = type_name.to_lowercase();
    if let Ok(guard) = FOUND.lock()
        && let Some(hit) = guard.as_ref().and_then(|m| m.get(&key))
    {
        return hit.clone();
    }
    let mut cache = HashMap::new();
    let hit = sub_keys(HKEY_CLASSES_ROOT, "")
        .into_iter()
        .filter(|k| k.starts_with('.') && k.len() > 1)
        .find(|ext| {
            crate::core::utils::files::get_file_type_name(ext.trim_start_matches('.'), &mut cache)
                .eq_ignore_ascii_case(type_name)
        })
        .map(|ext| ext.to_ascii_lowercase());
    if let Ok(mut guard) = FOUND.lock() {
        guard
            .get_or_insert_with(HashMap::new)
            .insert(key, hit.clone());
    }
    hit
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

/* Starts Windows' Create Shortcut wizard for a new shortcut in `dir`. */
pub fn start_shortcut_wizard(dir: &Path) -> std::io::Result<()> {
    let target = new_item_name(dir, "New shortcut", ".lnk");
    std::fs::write(&target, [])?;
    let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    std::process::Command::new(PathBuf::from(system).join("System32").join("rundll32.exe"))
        .arg("appwiz.cpl,NewLinkHere")
        .arg(&target)
        .spawn()
        .map(|_| ())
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
