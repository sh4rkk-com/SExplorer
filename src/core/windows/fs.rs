use super::*;
use ntapi::ntioapi::{FILE_DIRECTORY_INFORMATION, IO_STATUS_BLOCK, NtQueryDirectoryFile};
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::sync::OnceLock;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Foundation::{FILETIME, PROPERTYKEY};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW,
    OPEN_EXISTING,
};
use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
use windows::Win32::UI::Shell::{IShellItem, IShellItem2};
use windows::core::w;
use windows::core::{GUID, Interface, PCWSTR};

const STATUS_NO_MORE_FILES: i32 = 0x80000006u32 as i32;
static RECYCLE_DATE_DELETED: OnceLock<PROPERTYKEY> = OnceLock::new();
static RECYCLE_NAME: OnceLock<PROPERTYKEY> = OnceLock::new();
static RECYCLE_ORIGINAL_DIRECTORY: OnceLock<PROPERTYKEY> = OnceLock::new();

// Convert PathBuf -> UTF-16
fn path_to_wide(path: &Path) -> Vec<u16> {
    let mut w: Vec<u16> = path.as_os_str().encode_wide().collect();
    w.push(0);
    w
}

// Open directory handle
fn open_directory_handle(path: &Path) -> Option<HANDLE> {
    let wide = path_to_wide(path);
    let pcw = PCWSTR(wide.as_ptr());

    unsafe {
        match CreateFileW(
            pcw,
            FILE_LIST_DIRECTORY.0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            None,
        ) {
            Ok(handle) => Some(handle),
            Err(_) => None,
        }
    }
}

// Get drive space
pub fn get_drive_space(path: &PathBuf) -> Option<(u64, u64)> {
    let wide = path_to_wide(path);
    let pcw = PCWSTR(wide.as_ptr());

    unsafe {
        let mut free: u64 = 0;
        let mut total: u64 = 0;
        let mut _total_free: u64 = 0;

        let res = GetDiskFreeSpaceExW(
            pcw,
            Some(&mut free),
            Some(&mut total),
            Some(&mut _total_free),
        );

        if res.is_ok() {
            Some((total, free))
        } else {
            None
        }
    }
}

/* Reads one folder. `wanted` sees each name and its attributes before the rest of the item
is put together. */
pub fn list_directory(
    path: &Path,
    date_style: DateStyle,
    time_format_24h: bool,
    mut wanted: impl FnMut(&OsStr, u32) -> bool,
    mut found: impl FnMut(FileItem),
    cancelled: impl Fn() -> bool,
) -> std::io::Result<()> {
    let handle = match open_directory_handle(path) {
        Some(h) => h,
        None => return Err(std::io::Error::last_os_error()),
    };

    unsafe {
        let mut buffer = vec![0u8; 64 * 1024];
        let mut io_status: IO_STATUS_BLOCK = std::mem::zeroed();

        while !cancelled() {
            let status = NtQueryDirectoryFile(
                handle.0 as *mut _,
                std::ptr::null_mut(),
                None,
                std::ptr::null_mut(),
                &mut io_status,
                buffer.as_mut_ptr() as *mut _,
                buffer.len() as u32,
                1,
                0,
                std::ptr::null_mut(),
                0,
            );

            if status == STATUS_NO_MORE_FILES || status < 0 {
                break;
            }

            let mut offset = 0;

            while offset < io_status.Information as usize {
                let entry_ptr = buffer.as_ptr().add(offset) as *const FILE_DIRECTORY_INFORMATION;
                let entry = &*entry_ptr;

                let name_len = entry.FileNameLength as usize / 2;

                let name_os = OsString::from_wide(std::slice::from_raw_parts(
                    entry.FileName.as_ptr(),
                    name_len,
                ));

                let name = name_os.to_string_lossy().to_string();

                if name == "." || name == ".." {
                    if entry.NextEntryOffset == 0 {
                        break;
                    }
                    offset += entry.NextEntryOffset as usize;
                    continue;
                }

                /* desktop.ini, thumbs.db and the like: hidden and system. */
                if crate::core::shell_settings::is_protected_system_file(entry.FileAttributes)
                    && !crate::core::shell_settings::shows_protected_files()
                {
                    if entry.NextEntryOffset == 0 {
                        break;
                    }
                    offset += entry.NextEntryOffset as usize;
                    continue;
                }

                if !wanted(&name_os, entry.FileAttributes) {
                    if entry.NextEntryOffset == 0 {
                        break;
                    }
                    offset += entry.NextEntryOffset as usize;
                    continue;
                }

                let full_path = path.join(&name_os);

                let is_dir = (entry.FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
                let is_hidden = (entry.FileAttributes & FILE_ATTRIBUTE_HIDDEN.0) != 0;

                let file_size = if is_dir {
                    None
                } else {
                    Some(*entry.EndOfFile.QuadPart() as u64)
                };

                let modified_time_filetime = *entry.LastWriteTime.QuadPart();
                let created_time_filetime = *entry.CreationTime.QuadPart();

                let modified_time =
                    filetime_to_string(modified_time_filetime, date_style, time_format_24h);
                let created_time =
                    filetime_to_string(created_time_filetime, date_style, time_format_24h);

                let modified_time_raw = if modified_time_filetime == 0 {
                    None
                } else {
                    Some(modified_time_filetime)
                };
                let created_time_raw = if created_time_filetime == 0 {
                    None
                } else {
                    Some(created_time_filetime)
                };

                let item = FileItem::new(
                    name,
                    full_path.clone(),
                    is_dir,
                    is_hidden,
                    None,
                    file_size,
                    modified_time,
                    created_time,
                    None,
                    modified_time_raw,
                    created_time_raw,
                    None,
                    None,
                );

                found(item);

                if entry.NextEntryOffset == 0 {
                    break;
                }

                offset += entry.NextEntryOffset as usize;
            }
        }

        let _ = CloseHandle(handle);
    }
    Ok(())
}

/* A drive has its own letter here, not a folder in another drive. */
pub fn holds_only_drives(_path: &Path) -> bool {
    false
}

// ⚡ Fast, accurate folder size calculation with progress updates.
// Returns false if it stopped early because of shutdown or because the
// receiver was dropped (the view navigated away, or its tab was closed).
pub fn parallel_directory_scan(
    path: PathBuf,
    tx: Sender<(PathBuf, u64, bool)>,
    shutdown: &AtomicBool,
) -> bool {
    let mut total_size = 0u64;
    let mut stack = vec![path.clone()];
    let mut last_emit = Instant::now();

    while let Some(dir) = stack.pop() {
        if shutdown.load(Ordering::Relaxed) {
            return false;
        }
        if let Some(handle) = open_directory_handle(&dir) {
            unsafe {
                let mut buffer = vec![0u8; 64 * 1024];
                let mut io_status: IO_STATUS_BLOCK = std::mem::zeroed();

                loop {
                    let status = NtQueryDirectoryFile(
                        handle.0 as *mut _,
                        std::ptr::null_mut(),
                        None,
                        std::ptr::null_mut(),
                        &mut io_status,
                        buffer.as_mut_ptr() as *mut _,
                        buffer.len() as u32,
                        1, // FileDirectoryInformation
                        0,
                        std::ptr::null_mut(),
                        0,
                    );

                    if status == STATUS_NO_MORE_FILES || status < 0 {
                        break;
                    }

                    let mut offset = 0;
                    while offset < io_status.Information as usize {
                        let entry_ptr =
                            buffer.as_ptr().add(offset) as *const FILE_DIRECTORY_INFORMATION;
                        let entry = &*entry_ptr;

                        let name_len = entry.FileNameLength as usize / 2;
                        let name = OsString::from_wide(std::slice::from_raw_parts(
                            entry.FileName.as_ptr(),
                            name_len,
                        ));

                        if name != "." && name != ".." {
                            let full_path = dir.join(&name);
                            let is_dir = (entry.FileAttributes & FILE_ATTRIBUTE_DIRECTORY.0) != 0;
                            let is_reparse =
                                (entry.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;

                            // Only traverse real directories (skip symlinks/junctions)
                            if is_dir && !is_reparse {
                                stack.push(full_path);
                            } else if !is_dir {
                                total_size =
                                    total_size.saturating_add(*entry.EndOfFile.QuadPart() as u64);
                            }
                        }

                        if entry.NextEntryOffset == 0 {
                            break;
                        }
                        offset += entry.NextEntryOffset as usize;
                    }

                    // Emit progress every 100ms
                    if last_emit.elapsed() > Duration::from_millis(100) {
                        if tx.send((path.clone(), total_size, false)).is_err() {
                            let _ = CloseHandle(handle);
                            return false;
                        }
                        last_emit = Instant::now();
                    }
                }

                let _ = CloseHandle(handle);
            }
        }
    }

    // Final emit
    tx.send((path, total_size, true)).is_ok()
}

#[inline]
pub fn filetime_struct_to_i64(ft: FILETIME) -> Option<i64> {
    let value = ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);

    if value == 0 { None } else { Some(value as i64) }
}

// Source: Windows SDK propkey.h
pub const PKEY_SIZE: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xB725F130_47EF_101A_A5F1_02608C9EEBAC),
    pid: 12,
};

// Source: Windows SDK propkey.h
pub const PKEY_DATE_MODIFIED: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xB725F130_47EF_101A_A5F1_02608C9EEBAC),
    pid: 14,
};

// Source: Windows SDK propkey.h
pub const PKEY_DATE_CREATED: PROPERTYKEY = PROPERTYKEY {
    fmtid: GUID::from_u128(0xB725F130_47EF_101A_A5F1_02608C9EEBAC),
    pid: 15,
};

pub fn get_shell_item_metadata(
    item: &IShellItem,
    date_style: DateStyle,
    time_format_24h: bool,
) -> (
    Option<u64>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<String>,
) {
    let Ok(item2) = item.cast::<IShellItem2>() else {
        return (None, None, None, None, None, None, None, None, None);
    };

    let (
        file_size,
        modified_time_raw,
        created_time_raw,
        deleted_time_raw,
        original_name,
        original_directory,
    ) = unsafe {
        (
            item2.GetUInt64(&PKEY_SIZE).ok(),
            item2
                .GetFileTime(&PKEY_DATE_MODIFIED)
                .ok()
                .and_then(filetime_struct_to_i64),
            item2
                .GetFileTime(&PKEY_DATE_CREATED)
                .ok()
                .and_then(filetime_struct_to_i64),
            item2
                .GetFileTime(recycle_date_deleted_key())
                .ok()
                .and_then(filetime_struct_to_i64),
            item2.GetString(recycle_name_key()).ok(),
            item2.GetString(recycle_original_directory_key()).ok(),
        )
    };

    let modified_time =
        modified_time_raw.and_then(|ft| filetime_to_string(ft, date_style, time_format_24h));

    let created_time =
        created_time_raw.and_then(|ft| filetime_to_string(ft, date_style, time_format_24h));

    let deleted_time =
        deleted_time_raw.and_then(|ft| filetime_to_string(ft, date_style, time_format_24h));

    let original_name = unsafe { original_name.and_then(|name| name.to_string().ok()) };

    let original_directory = unsafe { original_directory.and_then(|dir| dir.to_string().ok()) };

    (
        file_size,
        modified_time,
        created_time,
        deleted_time,
        modified_time_raw,
        created_time_raw,
        deleted_time_raw,
        original_name,
        original_directory,
    )
}

fn recycle_date_deleted_key() -> &'static PROPERTYKEY {
    RECYCLE_DATE_DELETED.get_or_init(|| {
        let mut key = PROPERTYKEY::default();
        unsafe {
            PSGetPropertyKeyFromName(w!("System.Recycle.DateDeleted"), &mut key)
                .expect("System.Recycle.DateDeleted");
        }
        key
    })
}

fn recycle_name_key() -> &'static PROPERTYKEY {
    RECYCLE_NAME.get_or_init(|| {
        let mut key = PROPERTYKEY::default();
        unsafe {
            PSGetPropertyKeyFromName(w!("System.ItemNameDisplay"), &mut key)
                .expect("PKEY_ItemNameDisplay");
        }
        key
    })
}

fn recycle_original_directory_key() -> &'static PROPERTYKEY {
    RECYCLE_ORIGINAL_DIRECTORY.get_or_init(|| {
        let mut key = PROPERTYKEY::default();

        unsafe {
            PSGetPropertyKeyFromName(w!("System.Recycle.DeletedFrom"), &mut key)
                .expect("System.Recycle.DeletedFrom");
        }

        key
    })
}

pub fn is_hidden_path(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_HIDDEN;
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN.0 != 0)
}
