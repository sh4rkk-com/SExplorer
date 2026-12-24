/* macOS has no inotify. FSEvents watches the whole disk in one stream, which is cheaper than
a watch per folder; the folders on record decide which reports count. The shape is the
same as the inotify version in scan.rs, so the rest of the search does not tell them apart. */

use super::super::index::Index;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::Duration;

pub(crate) struct Watches {
    _watcher: RecommendedWatcher,
    events: Receiver<notify::Result<notify::Event>>,
    /* Watch number to entry and place, as inotify has it. */
    pub(crate) folders: HashMap<i32, (u32, PathBuf)>,
    numbers: HashMap<PathBuf, i32>,
    next: i32,
    /* Entries before this one have been looked at for folders to watch. */
    pub(crate) seen: usize,
    /* FSEvents dropped reports, so anything can have changed. */
    pub(crate) overflowed: bool,
}

impl Watches {
    pub(crate) fn new() -> Option<Self> {
        let (sender, events) = channel();
        let mut watcher = notify::recommended_watcher(sender).ok()?;
        watcher
            .watch(Path::new("/"), RecursiveMode::Recursive)
            .ok()?;
        Some(Self {
            _watcher: watcher,
            events,
            folders: HashMap::new(),
            numbers: HashMap::new(),
            next: 1,
            seen: 0,
            overflowed: false,
        })
    }

    pub(crate) fn add(&mut self, id: u32, path: PathBuf) -> bool {
        let number = self.next;
        self.next = self.next.wrapping_add(1).max(1);
        /* FSEvents names the real place: /private/var for /var, the target for a link. */
        if let Ok(real) = std::fs::canonicalize(&path)
            && real != path
        {
            self.numbers.insert(real, number);
        }
        self.numbers.insert(path.clone(), number);
        self.folders.insert(number, (id, path));
        true
    }

    /* Lets go of folders that are no longer there, or not where they were. */
    pub(crate) fn forget_gone(&mut self, index: &Index) {
        self.folders
            .retain(|_, (id, _)| (*id as usize) < index.len() && !index.entry(*id).is_gone());
        let folders = &self.folders;
        self.numbers
            .retain(|_, number| folders.contains_key(number));
    }

    fn folder_of(&self, path: &Path) -> Option<(u32, PathBuf)> {
        let number = self.numbers.get(path)?;
        self.folders.get(number).cloned()
    }

    fn note(&mut self, event: notify::Result<notify::Event>, changed: &mut HashMap<u32, PathBuf>) {
        let Ok(event) = event else {
            self.overflowed = true;
            return;
        };
        if event.need_rescan() {
            self.overflowed = true;
            return;
        }
        for path in &event.paths {
            /* What changed is reported in the folder that holds it. */
            for place in [path.parent(), Some(path.as_path())].into_iter().flatten() {
                if let Some((id, folder)) = self.folder_of(place) {
                    changed.insert(id, folder);
                }
            }
        }
    }

    /* The folders something changed in, after waiting at most this long. */
    pub(crate) fn changed(&mut self, wait: Duration) -> HashMap<u32, PathBuf> {
        let mut changed = HashMap::new();
        match self.events.recv_timeout(wait) {
            Ok(event) => self.note(event, &mut changed),
            Err(RecvTimeoutError::Timeout) => return changed,
            Err(RecvTimeoutError::Disconnected) => {
                self.overflowed = true;
                return changed;
            }
        }
        while let Ok(event) = self.events.try_recv() {
            self.note(event, &mut changed);
        }
        changed
    }
}
