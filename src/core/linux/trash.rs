/* The Recycle Bin: the freedesktop.org trash that every Linux file manager shares. */

use chrono::{Local, NaiveDateTime, TimeZone};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::{Error, ErrorKind, Result, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use crate::core::utils::files::{exists, rename_new};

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
    let dir = dirs::data_dir()
        .ok_or_else(|| Error::other("no home folder"))?
        .join("Trash");
    Ok(Bin { dir, top: None })
}

/* The mount point a path lies on. */
pub fn mount_root(path: &Path) -> Result<PathBuf> {
    let start = path.parent().unwrap_or(path);
    let device = fs::metadata(start)?.dev();
    let mut root = fs::canonicalize(start)?;
    while let Some(parent) = root.parent() {
        if fs::metadata(parent)?.dev() != device {
            break;
        }
        root = parent.to_path_buf();
    }
    Ok(root)
}

fn device_of_nearest(path: &Path) -> Option<u64> {
    path.ancestors()
        .find_map(|p| fs::metadata(p).ok())
        .map(|m| m.dev())
}

fn bin_for(path: &Path) -> Result<Bin> {
    let home = home_bin()?;
    let device = fs::symlink_metadata(path)?.dev();
    if device_of_nearest(&home.dir) == Some(device) {
        return Ok(home);
    }
    let top = mount_root(path)?;
    Ok(Bin {
        dir: drive_bin_dir(&top).unwrap_or_else(|| top.join(format!(".Trash-{}", uid()))),
        top: Some(top),
    })
}

/* A bin the administrator set up for everybody; it must be sticky and no link. */
fn drive_bin_dir(top: &Path) -> Option<PathBuf> {
    let shared = top.join(".Trash");
    let meta = fs::symlink_metadata(&shared).ok()?;
    (meta.is_dir() && meta.mode() & 0o1000 != 0).then(|| shared.join(uid().to_string()))
}

fn create_private(dir: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

pub fn recycle(path: &Path) -> Result<TrashedItem> {
    let absolute = std::path::absolute(path)?;
    let bin = bin_for(&absolute)?;
    let stored_in_bin = absolute.starts_with(&bin.dir);
    if stored_in_bin || bin.dir.starts_with(&absolute) {
        return Err(Error::other("this is part of the Recycle Bin"));
    }
    let (files, infos) = (bin.dir.join("files"), bin.dir.join("info"));
    create_private(&files)?;
    create_private(&infos)?;
    let name = absolute
        .file_name()
        .ok_or_else(|| Error::other("this place cannot be deleted"))?;
    let recorded = match &bin.top {
        Some(top) => fs::canonicalize(absolute.parent().unwrap_or(top))?
            .join(name)
            .strip_prefix(top)
            .map_err(Error::other)?
            .to_path_buf(),
        None => absolute.clone(),
    };
    let now = Local::now();
    let text = format!(
        "[Trash Info]\nPath={}\nDeletionDate={}\n",
        encode_path(&recorded),
        now.format("%Y-%m-%dT%H:%M:%S")
    );
    for number in 1..100_000u32 {
        let candidate = numbered(name, number);
        let mut info_name = candidate.clone();
        info_name.push(".trashinfo");
        let info = infos.join(info_name);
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
            .and_then(|()| rename_new(&absolute, &stored));
        match moved {
            Ok(()) => {
                return Ok(TrashedItem {
                    stored,
                    info,
                    original: absolute,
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
        "the Recycle Bin has too many items of this name",
    ))
}

fn numbered(name: &OsStr, number: u32) -> OsString {
    if number == 1 {
        return name.to_os_string();
    }
    let path = Path::new(name);
    let mut out = path.file_stem().unwrap_or(name).to_os_string();
    out.push(format!(".{number}"));
    if let Some(extension) = path.extension() {
        out.push(".");
        out.push(extension);
    }
    out
}

fn bins() -> Vec<Bin> {
    let mut all: Vec<Bin> = home_bin().into_iter().collect();
    for mount in crate::core::drives::mounted_places() {
        let own = mount.join(format!(".Trash-{}", uid()));
        for dir in [Some(own), drive_bin_dir(&mount)].into_iter().flatten() {
            if dir.is_dir() {
                all.push(Bin {
                    dir,
                    top: Some(mount.clone()),
                });
            }
        }
    }
    all
}

pub fn list() -> Vec<TrashedItem> {
    let mut items = Vec::new();
    for bin in bins() {
        let Ok(infos) = fs::read_dir(bin.dir.join("info")) else {
            continue;
        };
        for entry in infos.flatten() {
            if let Some(item) = read_info(&entry.path(), bin.top.as_deref())
                && exists(&item.stored)
            {
                items.push(item);
            }
        }
    }
    items
}

pub fn read_info(info: &Path, top: Option<&Path>) -> Option<TrashedItem> {
    let name = info.file_name()?.as_bytes().strip_suffix(b".trashinfo")?;
    let stored = info
        .parent()?
        .parent()?
        .join("files")
        .join(OsStr::from_bytes(name));
    let text = fs::read_to_string(info).ok()?;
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

/* Puts an item back. When its name has been taken since, it comes back beside the newcomer. */
pub fn restore(item: &TrashedItem) -> Result<PathBuf> {
    let parent = item
        .original
        .parent()
        .ok_or_else(|| Error::other("no original folder"))?;
    fs::create_dir_all(parent)?;
    let mut target = item.original.clone();
    loop {
        match rename_new(&item.stored, &target) {
            Ok(()) => break,
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                target = crate::core::utils::files::copy_name_in(parent, &target);
            }
            Err(err) => return Err(err),
        }
    }
    let _ = fs::remove_file(&item.info);
    Ok(target)
}

/* After a trashed item was deleted or moved out by its path in the bin. */
pub fn forget(stored: &Path) {
    let Some((name, files)) = stored.file_name().zip(stored.parent()) else {
        return;
    };
    let in_bin = files.file_name() == Some(OsStr::new("files"))
        && files
            .parent()
            .and_then(Path::file_name)
            .is_some_and(|bin| bin == "Trash" || bin.as_bytes().starts_with(b".Trash"));
    if in_bin && !exists(stored) {
        let mut info = name.to_os_string();
        info.push(".trashinfo");
        let _ = fs::remove_file(files.with_file_name("info").join(info));
    }
}

/* The newest trashed item for each original path. */
pub fn newest_for(paths: &[PathBuf]) -> Vec<TrashedItem> {
    let mut items = list();
    items.sort_by_key(|item| std::cmp::Reverse(item.deleted));
    paths
        .iter()
        .filter_map(|path| items.iter().find(|item| item.original == *path).cloned())
        .collect()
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
