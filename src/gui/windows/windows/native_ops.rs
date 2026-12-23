use crate::core::fs::{DateStyle, FileItem, get_shell_item_metadata};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::{
    IShellItem, SEE_MASK_INVOKEIDLIST, SHELLEXECUTEINFOW, ShellExecuteExW, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOW, SW_SHOWNORMAL};
use windows::{Win32::System::Com::*, Win32::UI::Shell::*, core::*};

pub fn recycle_bin_items(date_style: DateStyle, time_format_24h: bool) -> Vec<FileItem> {
    use windows::Win32::System::SystemServices::{SFGAO_FOLDER, SFGAO_HIDDEN};
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_RecycleBinFolder, IEnumShellItems, ILFree, ILGetSize, IShellItem,
        SHCreateItemFromIDList, SHGetIDListFromObject, SHGetKnownFolderIDList,
        SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_FILESYSPATH, SIGDN_NORMALDISPLAY,
    };

    let mut recycle_items = Vec::new();

    unsafe {
        let recycle_pidl = match SHGetKnownFolderIDList(&FOLDERID_RecycleBinFolder, 0, None) {
            Ok(pidl) => pidl,
            Err(err) => {
                eprintln!("Failed to resolve Recycle Bin: {:?}", err);
                return recycle_items;
            }
        };

        let recycle_item: IShellItem = match SHCreateItemFromIDList(recycle_pidl) {
            Ok(item) => item,
            Err(err) => {
                eprintln!("Failed to open Recycle Bin shell item: {:?}", err);
                CoTaskMemFree(Some(recycle_pidl as _));
                return recycle_items;
            }
        };

        let enum_items: IEnumShellItems = match recycle_item.BindToHandler(None, &BHID_EnumItems) {
            Ok(items) => items,
            Err(err) => {
                eprintln!("Failed to enumerate Recycle Bin items: {:?}", err);
                CoTaskMemFree(Some(recycle_pidl as _));
                return recycle_items;
            }
        };

        loop {
            let mut fetched_items: [Option<IShellItem>; 1] = [None];
            if let Err(err) = enum_items.Next(&mut fetched_items, None) {
                eprintln!("Failed to read Recycle Bin item: {:?}", err);
                break;
            }

            if fetched_items[0].is_none() {
                break;
            }

            let Some(item) = fetched_items[0].take() else {
                continue;
            };

            let recycle_bin_pidl = match SHGetIDListFromObject(&item) {
                Ok(pidl) => {
                    let pidl_size = ILGetSize(Some(pidl as _)) as usize;
                    let mut pidl_bytes = vec![0u8; pidl_size];
                    std::ptr::copy_nonoverlapping(
                        pidl as *const u8,
                        pidl_bytes.as_mut_ptr(),
                        pidl_size,
                    );
                    ILFree(Some(pidl as _));
                    Some(pidl_bytes)
                }
                Err(err) => {
                    eprintln!("Failed to capture Recycle Bin PIDL: {:?}", err);
                    None
                }
            };

            let display_name = item
                .GetDisplayName(SIGDN_NORMALDISPLAY)
                .ok()
                .and_then(|name| {
                    let text = pwstr_to_string(name);
                    CoTaskMemFree(Some(name.0 as _));
                    if text.is_empty() { None } else { Some(text) }
                })
                .unwrap_or_else(|| "Unknown".to_string());

            let path = item
                .GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING)
                .or_else(|_| item.GetDisplayName(SIGDN_FILESYSPATH))
                .ok()
                .map(|name| {
                    let text = pwstr_to_string(name);
                    CoTaskMemFree(Some(name.0 as _));
                    text
                });

            let Some(path) = path.map(PathBuf::from) else {
                continue;
            };

            let attrs = item.GetAttributes(SFGAO_FOLDER | SFGAO_HIDDEN).ok();
            let is_dir = attrs.is_some_and(|flags| flags.contains(SFGAO_FOLDER));
            let is_hidden = attrs.is_some_and(|flags| flags.contains(SFGAO_HIDDEN));

            let (
                file_size,
                modified_time,
                created_time,
                deleted_time,
                modified_time_raw,
                created_time_raw,
                deleted_time_raw,
                original_object_name,
                original_directory,
            ) = get_shell_item_metadata(&item, date_style, time_format_24h);

            recycle_items.push(FileItem::new(
                original_object_name.unwrap_or(display_name),
                path,
                is_dir,
                is_hidden,
                recycle_bin_pidl,
                file_size,
                modified_time,
                created_time,
                deleted_time,
                modified_time_raw,
                created_time_raw,
                deleted_time_raw,
                original_directory,
            ));
        }

        CoTaskMemFree(Some(recycle_pidl as _));
    }

    recycle_items
}

pub fn show_properties(paths: &[PathBuf]) {
    if paths.is_empty() {
        return;
    }

    if paths.len() == 1 {
        open_properties(&paths[0]);
        return;
    }

    if let Some(data_object) = create_data_object(paths) {
        unsafe {
            let _ = SHMultiFileProperties(&data_object, 0);
        }
    }
}

fn open_properties(path: &Path) {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let verb: Vec<u16> = OsStr::new("properties")
        .encode_wide()
        .chain(Some(0))
        .collect();

    unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_INVOKEIDLIST,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(wide.as_ptr()),
            nShow: SW_SHOW.0,
            ..Default::default()
        };
        let _ = ShellExecuteExW(&mut info);
    }
}

pub fn open_url(url: &str) {
    let wide_url: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = ShellExecuteW(
            None,
            PCWSTR::null(),
            PCWSTR(wide_url.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn open_file(path: &Path) {
    let wide_path: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // Pass the item's containing directory to the launched
    // process. This is especially important for scripts:
    // `%CD%` should refer to the folder the user opened the
    // script from, rather than Eden Explorer's startup
    // directory.
    let wide_working_dir = path.parent().map(|parent| {
        parent
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>()
    });
    let working_dir = wide_working_dir
        .as_ref()
        .map_or(PCWSTR::null(), |directory| PCWSTR(directory.as_ptr()));

    unsafe {
        let result = ShellExecuteW(
            None,
            PCWSTR::null(),
            PCWSTR(wide_path.as_ptr()),
            PCWSTR::null(),
            working_dir,
            SW_SHOWNORMAL,
        );

        if result.0 <= std::ptr::null_mut() {
            eprintln!("Failed to open file: {}", path.display());
        }
    }
}

unsafe fn pwstr_to_string(pw: windows::core::PWSTR) -> String {
    let mut len = 0usize;
    let mut ptr = pw.0;
    while !ptr.is_null() && unsafe { *ptr } != 0 {
        len += 1;
        ptr = unsafe { ptr.add(1) };
    }
    let slice = unsafe { std::slice::from_raw_parts(pw.0, len) };
    String::from_utf16_lossy(slice)
}

// Renames `source` to `new_name` within its parent. Shell failures (for example
// the file was removed by another process) are returned instead of panicking.
pub fn rename_item(source: &Path, new_name: &str) -> Result<()> {
    unsafe {
        let file_op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;

        file_op.SetOperationFlags(FOF_ALLOWUNDO)?;

        let source_item: IShellItem = SHCreateItemFromParsingName(
            &HSTRING::from(source.to_string_lossy().to_string()),
            None,
        )?;

        // Rename keeps same parent, so only pass new name
        file_op.RenameItem(&source_item, &HSTRING::from(new_name), None)?;

        /* A rename the user cancelled or that failed must not reach the undo history. */
        file_op.PerformOperations()?;
        if file_op.GetAnyOperationsAborted()?.as_bool() {
            return Err(Error::from(HRESULT::from_win32(ERROR_CANCELLED.0)));
        }
    }
    Ok(())
}

fn split_parent(paths: &[PathBuf]) -> Option<(PathBuf, Vec<PathBuf>)> {
    if paths.is_empty() {
        return None;
    }

    let parent = paths[0].parent()?.to_path_buf();

    // Ensure all share same parent (Explorer requirement)
    if !paths.iter().all(|p| p.parent() == Some(parent.as_path())) {
        return None;
    }

    let children: Vec<PathBuf> = paths
        .iter()
        .filter_map(|p| p.file_name().map(PathBuf::from))
        .collect();

    Some((parent, children))
}

pub fn create_data_object(paths: &[PathBuf]) -> Option<IDataObject> {
    let (parent, children) = split_parent(paths)?;

    unsafe {
        // Parent PIDL
        let parent_w: Vec<u16> = parent.as_os_str().encode_wide().chain(Some(0)).collect();
        let parent_pidl = ILCreateFromPathW(PCWSTR(parent_w.as_ptr()));
        if parent_pidl.is_null() {
            return None;
        }

        let mut child_pidls: Vec<*const ITEMIDLIST> = Vec::new();
        let mut full_pidls: Vec<*mut ITEMIDLIST> = Vec::new();

        for child in children {
            let full = parent.join(child);
            let wide: Vec<u16> = full.as_os_str().encode_wide().chain(Some(0)).collect();

            let full_pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
            if !full_pidl.is_null() {
                // 🔥 Convert to relative PIDL
                let rel = ILFindLastID(full_pidl);
                child_pidls.push(rel);
                full_pidls.push(full_pidl);
            }
        }

        let result: Result<IDataObject> =
            SHCreateDataObject(Some(parent_pidl), Some(&child_pidls), None);

        for full_pidl in full_pidls {
            CoTaskMemFree(Some(full_pidl as _));
        }
        CoTaskMemFree(Some(parent_pidl as _));

        result.ok()
    }
}

pub fn display_name(path: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES;
    use windows::Win32::UI::Shell::{SHFILEINFOW, SHGFI_DISPLAYNAME, SHGetFileInfoW};
    use windows::core::PCWSTR;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut info = SHFILEINFOW::default();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_DISPLAYNAME,
        );
        if res == 0 {
            return None;
        }
        let len = info
            .szDisplayName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDisplayName.len());
        let name = String::from_utf16_lossy(&info.szDisplayName[..len]);
        if name.is_empty() { None } else { Some(name) }
    }
}

/* Opens a shell location (Network, phones) in the real File Explorer. */
pub fn open_shell_place(target: &str) {
    let _ = std::process::Command::new("explorer.exe")
        .arg(target)
        .spawn();
}

pub fn is_hidden_or_system(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    std::fs::metadata(path)
        .map(|m| m.file_attributes() & (0x2 | 0x4) != 0)
        .unwrap_or(false)
}

pub fn open_terminal(start_dir: &Path) {
    let launched = std::process::Command::new("wt.exe")
        .arg("-d")
        .arg(start_dir)
        .spawn()
        .is_ok()
        || std::process::Command::new("powershell.exe")
            .current_dir(start_dir)
            .spawn()
            .is_ok()
        || std::process::Command::new("cmd.exe")
            .current_dir(start_dir)
            .spawn()
            .is_ok();

    if !launched {
        eprintln!("Failed to open terminal");
    }
}

/* True: the line was a command. Like the Run box, the shell finds programs by name. */
pub fn run_typed_command(line: &str, dir: &Path) -> bool {
    let (program, arguments) = match line.strip_prefix('"').and_then(|rest| rest.split_once('"')) {
        Some((program, arguments)) => (program, arguments),
        None => line.split_once(' ').unwrap_or((line, "")),
    };
    unsafe {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_FLAG_NO_UI,
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        let program = HSTRING::from(program);
        let arguments = HSTRING::from(arguments.trim());
        let dir = HSTRING::from(dir.as_os_str());
        info.lpFile = PCWSTR(program.as_ptr());
        info.lpParameters = PCWSTR(arguments.as_ptr());
        info.lpDirectory = PCWSTR(dir.as_ptr());
        ShellExecuteExW(&mut info).is_ok()
    }
}

/* Used when the user commits a name (Enter, a new file or folder). */
pub fn is_valid_name(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }

    if name.len() > 255 {
        return false;
    }

    // Cannot be "." or ".."
    if name == "." || name == ".." {
        return false;
    }

    // Cannot start or end with space
    if name.starts_with(' ') || name.ends_with(' ') {
        return false;
    }

    // Cannot end with dot
    if name.ends_with('.') {
        return false;
    }

    // Invalid characters
    let invalid_chars = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
    if name.chars().any(|c| invalid_chars.contains(&c)) {
        return false;
    }

    // Control characters (0x00–0x1F)
    if name.chars().any(|c| c < '\u{20}') {
        return false;
    }

    // Reserved names (check base name before extension)
    let reserved_names = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];

    let base = name.split('.').next().unwrap_or("");
    let base_upper = base.to_uppercase();

    if reserved_names.contains(&base_upper.as_str()) {
        return false;
    }

    // Optional: max length
    if name.len() > 255 {
        return false;
    }

    true
}

/* The shell shows its own messages for file operations. */
