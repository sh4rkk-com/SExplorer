/* Commands that apps add to Windows 11's right-click menu (Blip, WinRAR, VS Code...).

These are not part of the classic IContextMenu. Each app's package manifest names the
file types it wants and a COM class implementing IExplorerCommand, which Windows runs in
the app's own surrogate process. Every menu gets a thread of its own that owns those COM
objects: a slow or stuck app delays only its own row and never the window. */

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    ECF_HASSUBCOMMANDS, ECF_ISSEPARATOR, ECS_DISABLED, ECS_HIDDEN, IExplorerCommand, ILFree,
    IShellItemArray, SHCreateShellItemArrayFromIDLists, SHParseDisplayName,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{GUID, HSTRING, PWSTR};

const PACKAGES: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages";
const BLOCKED: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Shell Extensions\\Blocked";
const ICON_SIZE: u32 = 16;
const KEEP_FOR: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verb {
    pub item_type: String,
    pub clsid: String,
}

#[derive(Clone, Debug)]
struct App {
    name: String,
    verbs: Vec<Verb>,
}

#[derive(Clone, Debug)]
pub struct AppCommand {
    pub label: String,
    pub enabled: bool,
    pub icon_rgba: Option<(usize, usize, Vec<u8>)>,
    pub children: Vec<AppCommand>,
    target: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Items,
    FolderBackground,
}

struct OpenMenu {
    paths: Vec<PathBuf>,
    place: Place,
    started: Instant,
    commands: Arc<Mutex<Vec<AppCommand>>>,
    run: Sender<usize>,
}

thread_local! {
    static MENU: RefCell<Option<OpenMenu>> = const { RefCell::new(None) };
}

/* The app commands for a selection, as far as they have loaded; `on_change` runs each
time another app has answered. */
pub fn commands_for(
    paths: &[PathBuf],
    place: Place,
    on_change: impl Fn() + Send + 'static,
) -> Vec<AppCommand> {
    MENU.with(|cell| {
        let mut menu = cell.borrow_mut();
        let current = menu.as_ref().is_some_and(|m| {
            m.place == place && m.paths == paths && m.started.elapsed() < KEEP_FOR
        });
        if !current {
            let (run, requests) = channel();
            let commands = Arc::new(Mutex::new(Vec::new()));
            let (sink, selection) = (commands.clone(), paths.to_vec());
            std::thread::spawn(move || serve(selection, place, sink, requests, on_change));
            *menu = Some(OpenMenu {
                paths: paths.to_vec(),
                place,
                started: Instant::now(),
                commands,
                run,
            });
        }
        menu.as_ref()
            .and_then(|m| m.commands.lock().ok().map(|list| list.clone()))
            .unwrap_or_default()
    })
}

pub fn run(command: &AppCommand) {
    /* The app's window may come up in front of SExplorer's. */
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    MENU.with(|cell| {
        if let Some(menu) = cell.borrow().as_ref() {
            let _ = menu.run.send(command.target);
        }
    });
}

fn serve(
    paths: Vec<PathBuf>,
    place: Place,
    sink: Arc<Mutex<Vec<AppCommand>>>,
    requests: Receiver<usize>,
    on_change: impl Fn(),
) {
    if unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_err() {
        return;
    }
    if let Some(items) = shell_items(&paths) {
        let types = item_types(&paths, place);
        let mut targets: Vec<IExplorerCommand> = Vec::new();
        for app in installed_apps() {
            let mut rows = Vec::new();
            let mut seen = Vec::new();
            for verb in &app.verbs {
                if !applies(&verb.item_type, &types) || seen.contains(&verb.clsid) {
                    continue;
                }
                seen.push(verb.clsid.clone());
                if let Some(command) = activate(&verb.clsid)
                    && let Some(row) = read_command(&command, &items, &mut targets, 0)
                {
                    rows.push(row);
                }
            }
            /* Like Windows 11, an app with several commands gets one row with a submenu. */
            let row = if rows.len() > 1 {
                Some(AppCommand {
                    label: app.name.clone(),
                    enabled: true,
                    icon_rgba: rows.iter().find_map(|row| row.icon_rgba.clone()),
                    children: rows,
                    target: usize::MAX,
                })
            } else {
                rows.pop()
            };
            if let Some(row) = row {
                if let Ok(mut list) = sink.lock() {
                    list.push(row);
                }
                on_change();
            }
        }
        while let Ok(target) = requests.recv() {
            if let Some(command) = targets.get(target)
                && let Err(err) = unsafe { command.Invoke(&items, None) }
            {
                eprintln!("App menu command failed: {err}");
            }
        }
    }
    unsafe { CoUninitialize() };
}

fn activate(clsid: &str) -> Option<IExplorerCommand> {
    let id = GUID::try_from(clsid).ok()?;
    unsafe { CoCreateInstance(&id, None, CLSCTX_LOCAL_SERVER) }.ok()
}

fn read_command(
    command: &IExplorerCommand,
    items: &IShellItemArray,
    targets: &mut Vec<IExplorerCommand>,
    depth: usize,
) -> Option<AppCommand> {
    let state = unsafe { command.GetState(items, true) }.unwrap_or(0);
    let flags = unsafe { command.GetFlags() }.unwrap_or(0);
    if state & ECS_HIDDEN.0 as u32 != 0 || flags & ECF_ISSEPARATOR.0 as u32 != 0 {
        return None;
    }
    let label = take_string(unsafe { command.GetTitle(items) }.ok()?).replace('&', "");
    if label.trim().is_empty() {
        return None;
    }
    let icon_rgba = unsafe { command.GetIcon(items) }
        .ok()
        .map(take_string)
        .and_then(|location| icon_from(&location));
    let mut children = Vec::new();
    if flags & ECF_HASSUBCOMMANDS.0 as u32 != 0 && depth < 3 {
        if let Ok(list) = unsafe { command.EnumSubCommands() } {
            loop {
                let mut next = [None];
                let mut fetched = 0;
                let status = unsafe { list.Next(&mut next, Some(&mut fetched)) };
                let Some(child) = next[0].take().filter(|_| status.is_ok() && fetched == 1) else {
                    break;
                };
                children.extend(read_command(&child, items, targets, depth + 1));
            }
        }
        if children.is_empty() {
            return None;
        }
    }
    targets.push(command.clone());
    Some(AppCommand {
        label,
        enabled: state & ECS_DISABLED.0 as u32 == 0,
        icon_rgba,
        children,
        target: targets.len() - 1,
    })
}

fn take_string(text: PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    let value = unsafe { text.to_string() }.unwrap_or_default();
    unsafe { CoTaskMemFree(Some(text.0 as _)) };
    value
}

/* "C:\app\app.exe,-101" into the file and the icon's index. */
pub fn split_icon_location(location: &str) -> (String, i32) {
    let location = location.trim();
    let (file, index) = location
        .rsplit_once(',')
        .and_then(|(file, index)| Some((file, index.trim().parse().ok()?)))
        .unwrap_or((location, 0));
    (file.trim().trim_matches('"').to_string(), index)
}

fn icon_from(location: &str) -> Option<(usize, usize, Vec<u8>)> {
    let (file, index) = split_icon_location(location);
    if file.is_empty() {
        return None;
    }
    let file = crate::core::shell_settings::expand_env(&file);
    let (rgba, width, height) =
        crate::core::icons::icon_resource_rgba(&HSTRING::from(file), index, ICON_SIZE)?;
    Some((width as usize, height as usize, rgba))
}

fn shell_items(paths: &[PathBuf]) -> Option<IShellItemArray> {
    let mut ids: Vec<*const ITEMIDLIST> = Vec::new();
    for path in paths {
        let mut id: *mut ITEMIDLIST = std::ptr::null_mut();
        let name = HSTRING::from(path.as_os_str());
        if unsafe { SHParseDisplayName(&name, None, &mut id, 0, None) }.is_ok() {
            ids.push(id);
        }
    }
    let items = if ids.is_empty() {
        None
    } else {
        unsafe { SHCreateShellItemArrayFromIDLists(&ids) }.ok()
    };
    for id in ids {
        unsafe { ILFree(Some(id)) };
    }
    items
}

/* What each selected item counts as in a manifest: "*" and its extension for files,
"Directory" for folders. */
fn item_types(paths: &[PathBuf], place: Place) -> Vec<Vec<String>> {
    if place == Place::FolderBackground {
        return vec![vec!["directory\\background".to_string()]];
    }
    paths
        .iter()
        .map(|path| types_of(path, path.is_dir()))
        .collect()
}

pub fn types_of(path: &Path, is_dir: bool) -> Vec<String> {
    if is_dir {
        return vec!["directory".to_string()];
    }
    let mut types = vec!["*".to_string()];
    if let Some(extension) = path.extension() {
        types.push(format!(".{}", extension.to_string_lossy().to_lowercase()));
    }
    types
}

/* Windows offers a command only when it fits everything that is selected. */
pub fn applies(item_type: &str, selection: &[Vec<String>]) -> bool {
    let item_type = item_type.to_lowercase();
    !selection.is_empty() && selection.iter().all(|types| types.contains(&item_type))
}

fn installed_apps() -> Vec<App> {
    static CACHE: OnceLock<Mutex<(Vec<String>, Vec<App>)>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let packages = crate::core::shell_settings::subkeys(HKEY_CURRENT_USER, PACKAGES);
    if let Ok(cached) = cache.lock()
        && cached.0 == packages
        && !packages.is_empty()
    {
        return cached.1.clone();
    }
    let mut apps: Vec<App> = packages.iter().filter_map(|name| read_app(name)).collect();
    apps.sort_by_key(|app| app.name.to_lowercase());
    if let Ok(mut cached) = cache.lock() {
        *cached = (packages, apps.clone());
    }
    apps
}

fn read_app(package: &str) -> Option<App> {
    use crate::core::shell_settings::read_string;
    let key = format!("{PACKAGES}\\{package}");
    let root = PathBuf::from(read_string(HKEY_CURRENT_USER, &key, "PackageRootFolder")?);
    /* An app that only adds its menu through a package keeps its program elsewhere: the
    registered root is then the program's folder and the manifest is with the package. */
    let packages = PathBuf::from(std::env::var_os("ProgramW6432")?).join("WindowsApps");
    let manifest = [packages.join(package), root]
        .iter()
        .find_map(|folder| std::fs::read_to_string(folder.join("AppxManifest.xml")).ok())?;
    let verbs: Vec<Verb> = manifest_verbs(&manifest)
        .into_iter()
        .filter(|verb| !is_blocked(&verb.clsid))
        .collect();
    if verbs.is_empty() {
        return None;
    }
    let name = read_string(HKEY_CURRENT_USER, &key, "DisplayName")
        .and_then(|name| crate::core::shell_settings::resolve_resource_string(&name))
        .unwrap_or_else(|| package.split('_').next().unwrap_or(package).to_string());
    Some(App { name, verbs })
}

fn is_blocked(clsid: &str) -> bool {
    let name = format!("{{{}}}", clsid.to_uppercase());
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .any(|root| crate::core::shell_settings::read_string(root, BLOCKED, &name).is_some())
}

/* The ItemType / Verb pairs inside a manifest's FileExplorerContextMenus elements,
whatever namespace prefixes it uses. */
pub fn manifest_verbs(manifest: &str) -> Vec<Verb> {
    let mut verbs = Vec::new();
    let mut inside = false;
    let mut item_type = String::new();
    let mut rest = manifest;
    while let Some(start) = rest.find('<') {
        rest = &rest[start..];
        if rest.starts_with("<!--") {
            let Some(end) = rest.find("-->") else { break };
            rest = &rest[end + 3..];
            continue;
        }
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        let closing = tag.starts_with('/');
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or_default();
        let name = name.rsplit(':').next().unwrap_or(name);
        match name {
            "FileExplorerContextMenus" => inside = !closing,
            "ItemType" if inside && !closing => {
                item_type = attribute(tag, "Type").unwrap_or_default();
            }
            "Verb" if inside && !closing => {
                if let Some(clsid) = attribute(tag, "Clsid") {
                    verbs.push(Verb {
                        item_type: item_type.clone(),
                        clsid: clsid.trim_matches(['{', '}']).to_string(),
                    });
                }
            }
            _ => {}
        }
    }
    verbs
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let mut values = HashMap::new();
    let mut rest = tag;
    while let Some(equals) = rest.find('=') {
        let key = rest[..equals]
            .split_whitespace()
            .next_back()
            .unwrap_or_default()
            .to_string();
        let value = rest[equals + 1..].trim_start();
        let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let value = &value[1..];
        let end = value.find(quote)?;
        values.insert(key, value[..end].to_string());
        rest = &value[end + 1..];
    }
    values.remove(name)
}

#[cfg(test)]
#[path = "../../tests/unit/app_commands.rs"]
mod tests;
