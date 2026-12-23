/* What is in a folder, for the box that appears over a resting pointer. It is read on a
thread of its own, for one folder at a time; moving on to another one gives up on the one
before. */

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::core::fs::is_hidden_path;
use crate::core::utils::sorting::name_sort_key;

/* A folder too big to add up in this time is told about without its size. */
const PATIENCE: Duration = Duration::from_millis(1500);
/* How long an answer stands before the item is looked at again. */
const FRESH: Duration = Duration::from_secs(10);
const NAMES_SHOWN: usize = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inside {
    pub size: Option<u64>,
    /* The first names in it, with "..." after them when there are more. */
    pub folders: String,
    pub files: String,
}

struct Asked {
    path: PathBuf,
    at: Instant,
    answer: Option<Arc<Inside>>,
}

static ASKED: Mutex<Option<Asked>> = Mutex::new(None);
static NUMBER: AtomicU64 = AtomicU64::new(0);

/* None until it has been read; `notify` runs then. */
pub fn inside(path: &Path, notify: impl FnOnce() + Send + 'static) -> Option<Arc<Inside>> {
    let mut asked = ASKED.lock().ok()?;
    if let Some(asked) = asked.as_ref()
        && asked.path == path
        && asked.at.elapsed() < FRESH
    {
        return asked.answer.clone();
    }
    *asked = Some(Asked {
        path: path.to_path_buf(),
        at: Instant::now(),
        answer: None,
    });
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let wanted = || NUMBER.load(Ordering::Relaxed) == number;
        let answer = look_into(&path, PATIENCE, &wanted);
        if let Ok(mut asked) = ASKED.lock()
            && let Some(asked) = asked.as_mut()
            && asked.path == path
        {
            asked.at = Instant::now();
            asked.answer = Some(Arc::new(answer));
        }
        notify();
    });
    None
}

fn some_names(mut names: Vec<String>) -> String {
    names.sort_by_cached_key(|name| name_sort_key(name));
    let more = names.len() > NAMES_SHOWN;
    names.truncate(NAMES_SHOWN);
    let mut text = names.join(", ");
    if more {
        text.push_str(", ...");
    }
    text
}

pub fn look_into(folder: &Path, patience: Duration, wanted: &dyn Fn() -> bool) -> Inside {
    let (mut folders, mut files) = (Vec::new(), Vec::new());
    let mut waiting = Vec::new();
    let mut size = 0;
    let readable = match std::fs::read_dir(folder) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let is_dir = entry.file_type().is_ok_and(|kind| kind.is_dir());
                if is_dir {
                    waiting.push(entry.path());
                } else {
                    size += entry.metadata().map_or(0, |meta| meta.len());
                }
                if is_hidden_path(&entry.path()) {
                    continue;
                }
                if is_dir { &mut folders } else { &mut files }.push(name);
            }
            true
        }
        Err(_) => false,
    };
    let begun = Instant::now();
    let mut complete = readable;
    while let Some(next) = waiting.pop() {
        if begun.elapsed() > patience || !wanted() {
            complete = false;
            break;
        }
        for entry in std::fs::read_dir(next).into_iter().flatten().flatten() {
            /* Links count as themselves and are not followed. */
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => waiting.push(entry.path()),
                Ok(_) => size += entry.metadata().map_or(0, |meta| meta.len()),
                Err(_) => {}
            }
        }
    }
    Inside {
        size: complete.then_some(size),
        folders: some_names(folders),
        files: some_names(files),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/item_info.rs"]
mod tests;
