use super::*;
use std::ffi::OsStr;
use std::os::unix::fs::MetadataExt;

const PROC_MAGIC: i64 = 0x9fa0;
const SYSFS_MAGIC: i64 = 0x6265_6572;

/* Files Windows leaves on drives that it also uses. */
const WINDOWS_SYSTEM_NAMES: [&str; 6] = [
    "$recycle.bin",
    "system volume information",
    "desktop.ini",
    "thumbs.db",
    "pagefile.sys",
    "hiberfil.sys",
];

fn statvfs(path: &Path) -> Option<libc::statvfs> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut info: libc::statvfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statvfs(path.as_ptr(), &mut info) } == 0).then_some(info)
}

/* FSEvents also hands over what happened shortly before the watch began. Those reports are
told by the item itself: it last changed before then. What is gone counts as new. */
pub fn is_replayed(paths: &[PathBuf], since: std::time::SystemTime) -> bool {
    #[cfg(target_os = "macos")]
    {
        let changed_before = |path: &PathBuf| {
            std::fs::symlink_metadata(path).is_ok_and(|meta| {
                let changed = std::time::UNIX_EPOCH
                    + Duration::new(meta.ctime().max(0) as u64, meta.ctime_nsec().max(0) as u32);
                changed < since
            })
        };
        !paths.is_empty() && paths.iter().all(changed_before)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = (paths, since);
        false
    }
}

/* Total and free bytes. */
pub fn get_drive_space(path: &Path) -> Option<(u64, u64)> {
    let info = statvfs(path)?;
    /* Plain u64 on Linux; macOS counts blocks in 32 bits. */
    #[allow(clippy::unnecessary_cast)]
    let frame = info.f_frsize as u64;
    Some((info.f_blocks as u64 * frame, info.f_bavail as u64 * frame))
}

/* Folders that are only a view into the kernel; their sizes mean nothing. */
pub fn is_kernel_view(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut info: libc::statfs = unsafe { std::mem::zeroed() };
    (unsafe { libc::statfs(path.as_ptr(), &mut info) }) == 0
        && [PROC_MAGIC, SYSFS_MAGIC].contains(&(info.f_type as i64))
}

pub fn filetime_from(time: std::io::Result<std::time::SystemTime>) -> Option<i64> {
    let since = time.ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    filetime_from_unix(since.as_secs() as i64, since.subsec_nanos())
}

pub fn filetime_from_unix(seconds: i64, nanos: u32) -> Option<i64> {
    (seconds > 0).then(|| (seconds + 11_644_473_600) * 10_000_000 + i64::from(nanos / 100))
}

/* The attributes Windows would report for this item. */
pub fn attributes_of(name: &str, is_dir: bool, is_link: bool) -> u32 {
    let mut attributes = 0;
    if name.starts_with('.') {
        attributes |= FILE_ATTRIBUTE_HIDDEN;
    }
    if WINDOWS_SYSTEM_NAMES
        .iter()
        .any(|system| name.eq_ignore_ascii_case(system))
    {
        attributes |= FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM;
    }
    if is_dir {
        attributes |= FILE_ATTRIBUTE_DIRECTORY;
    }
    if is_link {
        attributes |= FILE_ATTRIBUTE_REPARSE_POINT;
    }
    attributes
}

pub fn is_hidden_path(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| attributes_of(&name.to_string_lossy(), false, false) != 0)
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
    for entry in std::fs::read_dir(path)?.flatten() {
        if cancelled() {
            break;
        }
        let raw_name = entry.file_name();
        let name = raw_name.to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        let full_path = entry.path();
        /* A link shows what it leads to; a broken one shows itself. */
        let target = kind
            .is_symlink()
            .then(|| std::fs::metadata(&full_path).ok())
            .flatten();
        let is_dir = target.as_ref().map_or(kind.is_dir(), |meta| meta.is_dir());
        let attributes = attributes_of(&name, is_dir, kind.is_symlink());
        if !wanted(&raw_name, attributes) {
            continue;
        }
        let Some(meta) = target.or_else(|| entry.metadata().ok()) else {
            continue;
        };
        found(item_from_metadata(
            name,
            full_path,
            &meta,
            attributes,
            date_style,
            time_format_24h,
        ));
    }
    Ok(())
}

/* The folders in which drives get theirs: nothing to see there but what is plugged in. */
pub fn holds_only_drives(path: &Path) -> bool {
    ["/media", "/run/media"]
        .iter()
        .filter_map(|place| path.strip_prefix(place).ok())
        .any(|user| user.components().count() <= 1)
}

pub fn item_from_metadata(
    name: String,
    path: PathBuf,
    meta: &std::fs::Metadata,
    attributes: u32,
    date_style: DateStyle,
    time_format_24h: bool,
) -> FileItem {
    let modified = filetime_from(meta.modified());
    let created = filetime_from(meta.created());
    let text = |time: Option<i64>| filetime_to_string(time?, date_style, time_format_24h);
    let is_dir = meta.is_dir();
    FileItem::new(
        name,
        path,
        is_dir,
        attributes & FILE_ATTRIBUTE_HIDDEN != 0,
        None,
        (!is_dir).then_some(meta.len()),
        text(modified),
        text(created),
        None,
        modified,
        created,
        None,
        None,
    )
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
    let mut last_emit = Instant::now();
    /* Other drives mounted below, and links, are not part of the folder. */
    let device = std::fs::metadata(&path).map(|meta| meta.dev()).ok();
    let mut stack = if is_kernel_view(&path) {
        Vec::new()
    } else {
        vec![path.clone()]
    };

    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if shutdown.load(Ordering::Relaxed) {
                return false;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                if Some(meta.dev()) == device {
                    stack.push(entry.path());
                }
            } else {
                total_size = total_size.saturating_add(meta.len());
            }
            if last_emit.elapsed() > Duration::from_millis(100) {
                if tx.send((path.clone(), total_size, false)).is_err() {
                    return false;
                }
                last_emit = Instant::now();
            }
        }
    }

    tx.send((path, total_size, true)).is_ok()
}

pub fn read_recycle_bin(date_style: DateStyle, time_format_24h: bool) -> Vec<FileItem> {
    use std::os::unix::ffi::OsStrExt;
    crate::core::trash::list()
        .into_iter()
        .filter_map(|trashed| {
            let meta = std::fs::symlink_metadata(&trashed.stored).ok()?;
            let name = trashed.original.file_name()?.to_string_lossy().into_owned();
            let attributes = attributes_of(&name, meta.is_dir(), false);
            let mut item = item_from_metadata(
                name,
                trashed.stored,
                &meta,
                attributes,
                date_style,
                time_format_24h,
            );
            item.recycle_bin_pidl = Some(trashed.info.as_os_str().as_bytes().to_vec());
            item.deleted_time_raw = trashed.deleted.and_then(|at| filetime_from_unix(at, 0));
            item.deleted_time = item
                .deleted_time_raw
                .and_then(|time| filetime_to_string(time, date_style, time_format_24h));
            item.original_directory = trashed
                .original
                .parent()
                .map(|dir| dir.to_string_lossy().into_owned());
            Some(item)
        })
        .collect()
}
