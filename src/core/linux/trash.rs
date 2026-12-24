/* The Recycle Bin: the freedesktop.org trash that every Linux file manager shares. */

use chrono::{Local, NaiveDateTime, TimeZone};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{Error, ErrorKind, Result, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use crate::core::utils::files::{LONGEST_NAME, exists, rename_new, suffixed};

#[derive(Clone, Debug, PartialEq)]
pub struct TrashedItem {
    pub stored: PathBuf,
    pub info: PathBuf,
    pub original: PathBuf,
    /* Seconds since 1970. */
    pub deleted: Option<i64>,
}

struct Bin {
    dir: PathBuf,
    /* Paths in a drive's own bin are relative to the drive. */
    top: Option<PathBuf>,
}

fn uid() -> u32 {
    unsafe { libc::getuid() }
}

fn home_bin() -> Result<Bin> {
    /* Tests must not fill the bin of whoever runs them. */
    let data = if cfg!(test) {
        Some(std::env::temp_dir().join(format!("sexplorer-test-data-{}", uid())))
    } else {
        dirs::data_dir()
    };
    let dir = data
        .ok_or_else(|| Error::other("There is no home folder."))?
        .join("Trash");
    Ok(Bin { dir, top: None })
}

fn device_of_nearest(path: &Path) -> Option<u64> {
    path.ancestors()
        .find_map(|p| fs::metadata(p).ok())
        .map(|m| m.dev())
}

/* Where an item can go without being copied, the best place first. */
fn bins_for(path: &Path) -> Result<Vec<Bin>> {
    let device = fs::symlink_metadata(path)?.dev();
    let home = home_bin()?;
    let mut bins = Vec::new();
    if device_of_nearest(&home.dir) == Some(device) {
        bins.push(home);
    }
    let folder = fs::canonicalize(path.parent().unwrap_or(path))?;
    let top = crate::core::drives::mounts()
        .into_iter()
        .map(|mount| mount.path)
        .filter(|mount| folder.starts_with(mount))
        .max_by_key(|mount| mount.as_os_str().len());
    /* A bin inside of a mere part of a drive would be found by nobody again. */
    if let Some(top) = top.filter(|top| fs::metadata(top).is_ok_and(|m| m.dev() == device)) {
        let dirs = [shared_bin_dir(&top), Some(own_bin_dir(&top))];
        bins.extend(dirs.into_iter().flatten().map(|dir| Bin {
            dir,
            top: Some(top.clone()),
        }));
    }
    Ok(bins)
}

/* A bin the administrator set up for everybody; it must be sticky and no link. */
fn shared_bin_dir(top: &Path) -> Option<PathBuf> {
    let shared = top.join(".Trash");
    let meta = fs::symlink_metadata(&shared).ok()?;
    (meta.is_dir() && meta.mode() & 0o1000 != 0).then(|| shared.join(uid().to_string()))
}

fn own_bin_dir(top: &Path) -> PathBuf {
    top.join(format!(".Trash-{}", uid()))
}

fn create_private(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

pub fn recycle(path: &Path) -> Result<TrashedItem> {
    let absolute = std::path::absolute(path)?;
    let mut failed = Error::other("This place has no Recycle Bin.");
    for bin in bins_for(&absolute)? {
        match put_in(&bin, &absolute) {
            Ok(item) => return Ok(item),
            Err(err) => failed = err,
        }
    }
    Err(failed)
}

fn put_in(bin: &Bin, absolute: &Path) -> Result<TrashedItem> {
    if absolute.starts_with(&bin.dir) || bin.dir.starts_with(absolute) {
        return Err(Error::other("This is part of the Recycle Bin."));
    }
    let (files, infos) = (bin.dir.join("files"), bin.dir.join("info"));
    create_private(&files)?;
    create_private(&infos)?;
    if fs::symlink_metadata(&bin.dir)?.uid() != uid() {
        return Err(Error::from_raw_os_error(libc::EACCES));
    }
    let name = absolute
        .file_name()
        .ok_or_else(|| Error::other("This place cannot be deleted."))?;
    let is_dir = fs::symlink_metadata(absolute)?.is_dir();
    let recorded = match &bin.top {
        Some(top) => fs::canonicalize(absolute.parent().unwrap_or(top))?
            .join(name)
            .strip_prefix(top)
            .map_err(Error::other)?
            .to_path_buf(),
        None => absolute.to_path_buf(),
    };
    let now = Local::now();
    let text = format!(
        "[Trash Info]\nPath={}\nDeletionDate={}\n",
        encode_path(&recorded),
        now.format("%Y-%m-%dT%H:%M:%S")
    );
    for number in 1..100_000u32 {
        let candidate = numbered(name, is_dir, number);
        let info = infos.join(info_name(&candidate));
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&info)
        {
            Ok(file) => file,
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        };
        let stored = files.join(&candidate);
        let moved = file
            .write_all(text.as_bytes())
            .and_then(|()| rename_new(absolute, &stored));
        match moved {
            Ok(()) => {
                return Ok(TrashedItem {
                    stored,
                    info,
                    original: absolute.to_path_buf(),
                    deleted: Some(now.timestamp()),
                });
            }
            Err(err) => {
                let _ = fs::remove_file(&info);
                if err.kind() != ErrorKind::AlreadyExists {
                    return Err(err);
                }
            }
        }
    }
    Err(Error::other(
        "The Recycle Bin has too many items of this name.",
    ))
}

const INFO: &str = ".trashinfo";

fn info_name(stored: &OsStr) -> OsString {
    let mut name = stored.to_os_string();
    name.push(INFO);
    name
}

/* The name in the bin; its record, whose name is longer, has to fit as well. */
fn numbered(name: &OsStr, is_dir: bool, number: u32) -> OsString {
    let suffix = match number {
        1 => String::new(),
        number => format!(".{number}"),
    };
    suffixed(name, is_dir, &suffix, LONGEST_NAME - INFO.len())
}

fn bins() -> Vec<Bin> {
    use crate::core::drives;
    /* Asking there can wait for a server or make the system mount something. */
    let left_out = ["autofs", "fuse.gvfsd-fuse", "fuse.portal"];
    let shown = drives::mounted_places();
    let tops = drives::mounts().into_iter().filter(|mount| {
        !left_out.contains(&mount.kind.as_str())
            && (!drives::is_network(mount) || shown.contains(&mount.path))
    });
    let drives = tops.flat_map(|mount| {
        let dirs = [Some(own_bin_dir(&mount.path)), shared_bin_dir(&mount.path)];
        dirs.into_iter().flatten().map(move |dir| Bin {
            dir,
            top: Some(mount.path.clone()),
        })
    });
    /* One drive can be mounted in several places. */
    let mut seen = std::collections::HashSet::new();
    home_bin()
        .into_iter()
        .chain(drives)
        .filter(|bin| {
            fs::metadata(&bin.dir).is_ok_and(|m| m.is_dir() && seen.insert((m.dev(), m.ino())))
        })
        .collect()
}

fn files_in(dir: &Path) -> impl Iterator<Item = PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten();
    entries.flatten().map(|entry| entry.path())
}

pub fn list() -> Vec<TrashedItem> {
    let mut items = Vec::new();
    for bin in bins() {
        let mut known = std::collections::HashSet::new();
        for info in files_in(&bin.dir.join("info")) {
            if let Some(item) = read_info(&info, bin.top.as_deref())
                && exists(&item.stored)
            {
                known.insert(item.stored.clone());
                items.push(item);
            }
        }
        /* Without a record nobody knows where they came from, but they still take up room. */
        for stored in files_in(&bin.dir.join("files")) {
            if !known.contains(&stored)
                && let Some(name) = stored.file_name()
            {
                items.push(TrashedItem {
                    info: bin.dir.join("info").join(info_name(name)),
                    original: PathBuf::from(name),
                    deleted: None,
                    stored,
                });
            }
        }
    }
    items
}

/* Records whose file is gone. A fresh one can belong to a deletion under way elsewhere. */
pub fn forget_lost_records() {
    const FRESH: std::time::Duration = std::time::Duration::from_secs(60);
    for bin in bins() {
        for info in files_in(&bin.dir.join("info")) {
            let old = fs::metadata(&info)
                .and_then(|meta| meta.modified())
                .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > FRESH));
            if old && stored_for(&info).is_some_and(|stored| !exists(&stored)) {
                let _ = fs::remove_file(&info);
            }
        }
    }
}

fn stored_for(info: &Path) -> Option<PathBuf> {
    let name = info.file_name()?.as_bytes().strip_suffix(INFO.as_bytes())?;
    let files = info.parent()?.parent()?.join("files");
    Some(files.join(OsStr::from_bytes(name)))
}

pub fn read_info(info: &Path, top: Option<&Path>) -> Option<TrashedItem> {
    let stored = stored_for(info)?;
    let text = String::from_utf8_lossy(&fs::read(info).ok()?).into_owned();
    let value = |key: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
    };
    let path = decode_path(value("Path")?);
    let original = if path.is_absolute() {
        path
    } else {
        top?.join(path)
    };
    /* A forged entry must not write outside its drive. */
    if original
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        return None;
    }
    let deleted = value("DeletionDate")
        .and_then(|date| NaiveDateTime::parse_from_str(date.trim(), "%Y-%m-%dT%H:%M:%S").ok())
        .and_then(|date| Local.from_local_datetime(&date).earliest())
        .map(|date| date.timestamp());
    Some(TrashedItem {
        stored,
        info: info.to_path_buf(),
        original,
        deleted,
    })
}

pub fn item_from_info(info: &Path) -> Option<TrashedItem> {
    let bin = info.parent()?.parent()?;
    let top = bins()
        .into_iter()
        .find(|b| b.dir == bin)
        .and_then(|b| b.top);
    read_info(info, top.as_deref())
}

/* The record of something that lies in a bin. */
fn info_for(stored: &Path) -> Option<PathBuf> {
    let (name, files) = (stored.file_name()?, stored.parent()?);
    let bin = files.parent().filter(|_| files.ends_with("files"))?;
    let named = |dir: &Path, name: &str| dir.file_name().is_some_and(|n| n == name);
    let is_bin = named(bin, "Trash")
        || named(bin, &format!(".Trash-{}", uid()))
        || bin.parent().is_some_and(|parent| named(parent, ".Trash"));
    is_bin.then(|| bin.join("info").join(info_name(name)))
}

/* What something in a bin was called before a number was added to its name. */
pub fn original_name(stored: &Path) -> Option<OsString> {
    let item = read_info(&info_for(stored)?, Some(Path::new("/")))?;
    item.original.file_name().map(OsStr::to_os_string)
}

/* After a trashed item was deleted or moved out by its path in the bin. */
pub fn forget(stored: &Path) {
    if let Some(info) = info_for(stored)
        && !exists(stored)
    {
        let _ = fs::remove_file(info);
    }
}

/* The item that was deleted last from this place. The record's own time tells apart what
was deleted within one second. */
pub fn newest_for(path: &Path) -> Option<TrashedItem> {
    let real = path
        .parent()
        .and_then(|dir| fs::canonicalize(dir).ok())
        .zip(path.file_name())
        .map(|(dir, name)| dir.join(name));
    /* The same folder by another way: a link, or on macOS /var and /tmp, which lead into
    /private. */
    let same_place = |original: &Path| {
        original.file_name() == path.file_name()
            && original
                .parent()
                .and_then(|dir| fs::canonicalize(dir).ok())
                .zip(original.file_name())
                .map(|(dir, name)| dir.join(name))
                == real
    };
    list()
        .into_iter()
        .filter(|item| {
            item.original == path
                || Some(&item.original) == real.as_ref()
                || same_place(&item.original)
        })
        .max_by_key(|item| {
            let written = fs::metadata(&item.info).and_then(|meta| meta.modified());
            (item.deleted, written.ok())
        })
}

pub fn encode_path(path: &Path) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~/!$&'()*+,;=:@".contains(&byte) {
            out.push(byte as char);
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

pub fn decode_path(text: &str) -> PathBuf {
    let bytes = text.trim_end().as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match hex {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    PathBuf::from(OsString::from_vec(out))
}

#[cfg(test)]
#[path = "../../../tests/unit/linux_trash.rs"]
mod tests;
