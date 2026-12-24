/* Finds files and folders by name in a folder and everything below it.

Matches stream over the same channel type as a folder listing, nearest folders first, so the
view shows them as they come in. Dropping the `FolderSearch` ends the walk. */

use crate::core::fs::{
    DateStyle, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT,
    FileItem, list_directory,
};
use crossbeam_channel::{Receiver, unbounded};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchRequest {
    pub folder: PathBuf,
    pub query: String,
    pub include_hidden: bool,
}

pub struct FolderSearch {
    pub request: SearchRequest,
    cancelled: Arc<AtomicBool>,
}

impl Drop for FolderSearch {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

pub fn start_search(
    request: SearchRequest,
    date_style: DateStyle,
    time_format_24h: bool,
    notify: impl Fn() + Send + 'static,
) -> (FolderSearch, Receiver<FileItem>) {
    let (tx, rx) = unbounded();
    let cancelled = Arc::new(AtomicBool::new(false));
    let search = FolderSearch {
        request: request.clone(),
        cancelled: cancelled.clone(),
    };
    std::thread::spawn(move || {
        let query = NameQuery::new(&request.query);
        let mut folders = VecDeque::from([request.folder]);
        while let Some(folder) = folders.pop_front() {
            let mut found = false;
            /* A folder that cannot be read holds nothing that could be shown. */
            let _ = list_directory(
                &folder,
                date_style,
                time_format_24h,
                |name, attributes| {
                    let has = |flag: u32| attributes & flag != 0;
                    let hidden = has(FILE_ATTRIBUTE_HIDDEN);
                    /* Links are not followed: they can lead back to where the walk came from. */
                    if has(FILE_ATTRIBUTE_DIRECTORY)
                        && !has(FILE_ATTRIBUTE_REPARSE_POINT)
                        && (request.include_hidden || !hidden)
                    {
                        folders.push_back(folder.join(name));
                    }
                    query.matches(&name.to_string_lossy())
                },
                |item| {
                    found = true;
                    let _ = tx.send(item);
                },
                || cancelled.load(Ordering::Relaxed),
            );
            if cancelled.load(Ordering::Relaxed) {
                return;
            }
            if found {
                notify();
            }
        }
        drop(tx);
        notify();
    });
    (search, rx)
}

/* Every word must appear somewhere in the name, in any case and order. A word with * or ?
is a pattern for the whole name, as in "*.wav". */
pub struct NameQuery {
    words: Vec<String>,
}

impl NameQuery {
    pub fn new(query: &str) -> Self {
        Self {
            words: query.split_whitespace().map(str::to_lowercase).collect(),
        }
    }

    pub fn matches(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.words.iter().all(|word| {
            if word.contains(['*', '?']) {
                matches_pattern(&name, word)
            } else {
                name.contains(word.as_str())
            }
        })
    }
}

fn matches_pattern(name: &str, pattern: &str) -> bool {
    let name: Vec<char> = name.chars().collect();
    let pattern: Vec<char> = pattern.chars().collect();
    let (mut n, mut p) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if pattern.get(p) == Some(&'*') {
            star = Some((p, n));
            p += 1;
        } else if pattern.get(p).is_some_and(|&c| c == '?' || c == name[n]) {
            n += 1;
            p += 1;
        } else if let Some((star_p, star_n)) = star {
            star = Some((star_p, star_n + 1));
            n = star_n + 1;
            p = star_p + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

/* Where a match was found, relative to the searched folder. Empty for the folder itself. */
pub fn location_below<'a>(item: &'a Path, searched: &Path) -> Option<&'a Path> {
    item.parent()?.strip_prefix(searched).ok()
}

#[cfg(test)]
#[path = "../../tests/unit/search.rs"]
mod tests;
