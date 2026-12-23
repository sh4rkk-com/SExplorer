/* Quick access: the usual folders, then the bookmarks that GTK file managers and file
dialogs share. Pinning here adds a bookmark there. */

use std::collections::HashSet;
use std::io::Result;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use crate::core::indexer::write_atomically;
use crate::core::trash::{decode_path, encode_path};

#[derive(Clone, Debug)]
pub struct QuickAccessItem {
    pub name: String,
    pub path: PathBuf,
    pub pinned: bool,
}

#[derive(Clone, Debug)]
pub struct RecentFile {
    pub path: PathBuf,
    pub accessed: SystemTime,
}

static ITEMS: Mutex<Option<(Instant, Vec<QuickAccessItem>)>> = Mutex::new(None);
static RECENT: Mutex<Option<(Instant, Vec<RecentFile>)>> = Mutex::new(None);
const FRESH: Duration = Duration::from_secs(10);

pub fn items(_ctx: &eframe::egui::Context) -> Vec<QuickAccessItem> {
    let Ok(mut cache) = ITEMS.lock() else {
        return Vec::new();
    };
    if let Some((read, items)) = cache.as_ref()
        && read.elapsed() < FRESH
    {
        return items.clone();
    }
    let items = load();
    *cache = Some((Instant::now(), items.clone()));
    items
}

pub fn invalidate() {
    if let Ok(mut cache) = ITEMS.lock() {
        *cache = None;
    }
}

fn usual_folders() -> Vec<PathBuf> {
    let home = dirs::home_dir();
    [
        dirs::desktop_dir(),
        dirs::download_dir(),
        dirs::document_dir(),
        dirs::picture_dir(),
        dirs::audio_dir(),
        dirs::video_dir(),
    ]
    .into_iter()
    .flatten()
    .filter(|path| Some(path) != home.as_ref() && path.is_dir())
    .collect()
}

fn load() -> Vec<QuickAccessItem> {
    let hidden = unpinned_folders();
    let mut seen = HashSet::new();
    let mut list: Vec<QuickAccessItem> = usual_folders()
        .into_iter()
        .filter(|path| !hidden.contains(path))
        .map(|path| (path, None))
        .chain(bookmarks())
        .filter(|(path, _)| seen.insert(path.clone()) && path.is_dir())
        .map(|(path, name)| QuickAccessItem {
            name: name.unwrap_or_else(|| {
                path.file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy()
                    .into_owned()
            }),
            path,
            pinned: true,
        })
        .collect();
    list.push(QuickAccessItem {
        name: "Recycle Bin".to_string(),
        path: PathBuf::from("::{645FF040-5081-101B-9F08-00AA002F954E}"),
        pinned: true,
    });
    list
}

fn bookmarks_file() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("gtk-3.0").join("bookmarks"))
}

pub fn parse_bookmark(line: &str) -> Option<(PathBuf, Option<String>)> {
    let (uri, name) = match line.trim().split_once(' ') {
        Some((uri, name)) => (uri, Some(name.trim().to_string())),
        None => (line.trim(), None),
    };
    let path = decode_path(uri.strip_prefix("file://")?);
    Some((path, name.filter(|name| !name.is_empty())))
}

fn bookmarks() -> Vec<(PathBuf, Option<String>)> {
    bookmarks_file()
        .and_then(|file| std::fs::read_to_string(file).ok())
        .map(|text| text.lines().filter_map(parse_bookmark).collect())
        .unwrap_or_default()
}

fn unpinned_file() -> Option<PathBuf> {
    Some(
        dirs::data_local_dir()?
            .join("SExplorer")
            .join("unpinned.json"),
    )
}

/* The usual folders the user took out. */
fn unpinned_folders() -> Vec<PathBuf> {
    unpinned_file()
        .and_then(|file| std::fs::read(file).ok())
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default()
}

pub fn set_pinned(path: &Path, pinned: bool) -> Result<()> {
    let result = change_pin(path, pinned);
    invalidate();
    result
}

fn change_pin(path: &Path, pinned: bool) -> Result<()> {
    if usual_folders().iter().any(|usual| usual == path) {
        let mut hidden = unpinned_folders();
        hidden.retain(|other| other != path);
        if !pinned {
            hidden.push(path.to_path_buf());
        }
        let file = unpinned_file().ok_or_else(|| std::io::Error::other("no home folder"))?;
        make_parent(&file)?;
        write_atomically(&file, &serde_json::to_vec(&hidden)?)?;
    }
    let file = bookmarks_file().ok_or_else(|| std::io::Error::other("no home folder"))?;
    let text = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err),
    };
    let is_this = |line: &&str| parse_bookmark(line).is_some_and(|(other, _)| other == path);
    let known = text.lines().any(|line| is_this(&line));
    let usual = usual_folders().iter().any(|usual| usual == path);
    let new = if pinned && !known && !usual {
        let mut text = text;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text + &format!("file://{}\n", encode_path(path))
    } else if !pinned && known {
        text.lines()
            .filter(|line| !is_this(line))
            .map(|line| format!("{line}\n"))
            .collect()
    } else {
        return Ok(());
    };
    make_parent(&file)?;
    /* The file may be a link into somebody's dotfiles; keep it one. */
    let file = std::fs::canonicalize(&file).unwrap_or(file);
    write_atomically(&file, new.as_bytes())
}

fn make_parent(file: &Path) -> Result<()> {
    file.parent().map_or(Ok(()), std::fs::create_dir_all)
}

pub fn is_pinned(path: &Path) -> bool {
    ITEMS.lock().is_ok_and(|cache| {
        cache
            .as_ref()
            .is_some_and(|(_, items)| items.iter().any(|i| i.pinned && i.path == path))
    })
}

/* Reading the list touches every file, so a worker does it; Home shows the last one. */
pub fn recent_files(ctx: &eframe::egui::Context, limit: usize) -> Vec<RecentFile> {
    let Ok(mut cache) = RECENT.lock() else {
        return Vec::new();
    };
    let list = cache
        .as_ref()
        .map(|(_, list)| list.iter().take(limit).cloned().collect())
        .unwrap_or_default();
    let stale = cache
        .as_ref()
        .is_none_or(|(read, _)| read.elapsed().as_secs() >= 30);
    if stale {
        let old = cache.take().map(|(_, list)| list).unwrap_or_default();
        *cache = Some((Instant::now(), old));
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let list = load_recent_files();
            if let Ok(mut cache) = RECENT.lock() {
                *cache = Some((Instant::now(), list));
            }
            ctx.request_repaint();
        });
    }
    list
}

fn load_recent_files() -> Vec<RecentFile> {
    let mut files = dirs::data_dir()
        .and_then(|dir| std::fs::read_to_string(dir.join("recently-used.xbel")).ok())
        .map(|text| parse_recent(&text))
        .unwrap_or_default();
    files.sort_by_key(|file| std::cmp::Reverse(file.accessed));
    files
        .into_iter()
        .filter(|file| file.path.is_file())
        .take(50)
        .collect()
}

pub fn parse_recent(text: &str) -> Vec<RecentFile> {
    text.split("<bookmark ")
        .skip(1)
        .filter_map(|entry| {
            let tag = &entry[..entry.find('>')?];
            let value = |name: &str| {
                let start = tag.find(&format!("{name}=\""))? + name.len() + 2;
                Some(&tag[start..start + tag[start..].find('"')?])
            };
            let uri = value("href")?
                .replace("&amp;", "&")
                .replace("&apos;", "'")
                .replace("&quot;", "\"");
            let when = value("visited").or_else(|| value("modified"))?;
            Some(RecentFile {
                path: decode_path(uri.strip_prefix("file://")?),
                accessed: chrono::DateTime::parse_from_rfc3339(when).ok()?.into(),
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "../../../tests/unit/linux_quick_access.rs"]
mod tests;
