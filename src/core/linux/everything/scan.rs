/* Reads the drives into the index and keeps it right.

A start loads the index of the last time and shows it at once. Then every folder whose time
of change differs from the one on record is read again. From there on inotify reports changes
in the folders nearest to the top of your own files; the rest is checked again whenever you
come back to the window. */

use super::Engine;
use super::index::{Found, Index, NONE, flag};
use crate::core::drives;
use crossbeam_channel::{RecvTimeoutError, unbounded};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsStr;
use std::io::ErrorKind;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirEntryExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/* Each watched folder costs the kernel about a kilobyte, and other programs need theirs. */
const MOST_WATCHED: usize = 40_000;
const COPY_EVERY: Duration = Duration::from_secs(1);
const RECHECK_AFTER: Duration = Duration::from_secs(15);
const WAKE_EVERY: Duration = Duration::from_millis(400);
const LONGEST_REST: Duration = Duration::from_secs(10);

pub fn index_file() -> Option<PathBuf> {
    Some(dirs::cache_dir()?.join("sexplorer").join("everything.idx"))
}

pub struct Root {
    pub path: PathBuf,
    /* Drives of other systems mark every file as a program. */
    pub tells_programs: bool,
    /* A share whose computer is off: nothing can be read, but what was there is still known. */
    pub is_silent: bool,
}

/* Every drive once, however many places it is mounted in. */
pub fn roots() -> (Vec<Root>, HashSet<PathBuf>) {
    const PATIENCE: Duration = Duration::from_secs(2);
    const FOREIGN: [&str; 6] = ["fuseblk", "ntfs", "ntfs3", "vfat", "exfat", "msdos"];
    let mounts = drives::mounts();
    let storage: Vec<_> = mounts.iter().filter(|m| drives::is_storage(m)).collect();
    let places = storage.iter().map(|mount| mount.path.clone()).collect();
    let identity = |path: &Path| {
        let meta = std::fs::metadata(path).ok()?;
        Some((meta.is_dir(), meta.dev(), meta.ino()))
    };
    let mut seen = HashSet::new();
    let mut roots = Vec::new();
    for (mount, answer) in storage.iter().zip(drives::ask(places, PATIENCE, identity)) {
        let is_silent = answer.is_none();
        let is_new = match answer {
            Some(Some((is_dir, device, number))) => is_dir && seen.insert((device, number)),
            Some(None) => false,
            None => true,
        };
        if is_new {
            roots.push(Root {
                path: mount.path.clone(),
                tells_programs: !FOREIGN.contains(&mount.kind.as_str()),
                is_silent,
            });
        }
    }
    (roots, mounts.into_iter().map(|mount| mount.path).collect())
}

fn time_of(meta: &std::fs::Metadata) -> Option<i64> {
    Some(meta.mtime())
}

/* Times are kept in whole seconds, and some drives count in steps of two: what happens to a
folder right after it was read can leave its time as it was. */
fn is_unsettled(modified: i64) -> bool {
    const COARSEST: i64 = 2;
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .is_ok_and(|now| modified + COARSEST >= now.as_secs() as i64)
}

fn found(name: &OsStr, meta: Option<&std::fs::Metadata>, tells_programs: bool) -> Found {
    let mut flags = 0;
    if let Some(meta) = meta {
        if meta.is_dir() {
            flags |= flag::FOLDER;
            if is_unsettled(meta.mtime()) {
                flags |= flag::UNSETTLED;
            }
        } else if meta.is_symlink() {
            flags |= flag::LINK;
        } else if tells_programs && meta.permissions().mode() & 0o111 != 0 {
            flags |= flag::PROGRAM;
        }
    }
    Found {
        name: name.as_bytes().to_vec(),
        flags,
        size: meta.map_or(0, |meta| meta.len()),
        modified: meta.and_then(time_of),
    }
}

/* A folder that cannot be read has nothing to show, as in Explorer's own search. */
fn read_folder(
    path: &Path,
    tells_programs: bool,
    mounted: &HashSet<PathBuf>,
) -> Option<Vec<Found>> {
    let entries = std::fs::read_dir(path).ok()?;
    let mut list = Vec::new();
    let may_hold_mounts = mounted.iter().any(|mount| mount.parent() == Some(path));
    for entry in entries.flatten() {
        if entry.ino() == 0 {
            continue;
        }
        let name = entry.file_name();
        if may_hold_mounts && mounted.contains(&path.join(&name)) {
            continue;
        }
        list.push(found(&name, entry.metadata().ok().as_ref(), tells_programs));
    }
    Some(list)
}

/* Reads all drives anew. `publish` gets the index as it grows. */
pub fn scan(
    roots: &[Root],
    mounted: &HashSet<PathBuf>,
    count: &AtomicUsize,
    stop: &(dyn Fn() -> bool + Sync),
    publish: &mut dyn FnMut(&mut Index),
) -> Index {
    let mut index = Index::default();
    /* Folders still to be read, each drive with a queue and workers of its own: a slow one
    must not hold up the others. */
    type Job = (u32, PathBuf);
    struct Queue {
        jobs: Mutex<(VecDeque<Job>, bool)>,
        more: Condvar,
    }
    let queues: Vec<Queue> = roots
        .iter()
        .map(|_| Queue {
            jobs: Mutex::default(),
            more: Condvar::new(),
        })
        .collect();
    let (sender, receiver) = unbounded::<(usize, u32, PathBuf, Vec<Found>)>();
    let mut open = 0usize;
    for (root, queue) in roots
        .iter()
        .zip(&queues)
        .filter(|(root, _)| !root.is_silent)
    {
        let meta = std::fs::metadata(&root.path).ok();
        let mut entry = found(root.path.as_os_str(), meta.as_ref(), root.tells_programs);
        entry.flags |= flag::FOLDER;
        if let Some(id) = index.push(NONE, &entry)
            && let Ok(mut jobs) = queue.jobs.lock()
        {
            jobs.0.push_back((id, root.path.clone()));
            open += 1;
        }
    }
    let workers = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .clamp(2, 8);
    std::thread::scope(|scope| {
        for at in 0..roots.len() * workers {
            let drive = at / workers;
            let sender = sender.clone();
            let (root, queue) = (&roots[drive], &queues[drive]);
            scope.spawn(move || {
                loop {
                    let job = {
                        let Ok(mut state) = queue.jobs.lock() else {
                            return;
                        };
                        loop {
                            if state.1 {
                                return;
                            }
                            /* The newest first keeps the list of waiting folders short. */
                            if let Some(job) = state.0.pop_back() {
                                break job;
                            }
                            let Ok(next) = queue.more.wait(state) else {
                                return;
                            };
                            state = next;
                        }
                    };
                    let (id, path) = job;
                    let list = read_folder(&path, root.tells_programs, mounted).unwrap_or_default();
                    if sender.send((drive, id, path, list)).is_err() {
                        return;
                    }
                }
            });
        }
        let mut last_shown = Instant::now();
        while open > 0 && !stop() {
            let Ok((drive, parent, path, list)) = receiver.recv_timeout(Duration::from_millis(200))
            else {
                continue;
            };
            open -= 1;
            let mut folders = Vec::new();
            for item in &list {
                if let Some(id) = index.push(parent, item)
                    && item.flags & flag::FOLDER != 0
                {
                    folders.push((id, path.join(OsStr::from_bytes(&item.name))));
                }
            }
            count.fetch_add(list.len(), Ordering::Relaxed);
            if !folders.is_empty() {
                open += folders.len();
                if let Ok(mut jobs) = queues[drive].jobs.lock() {
                    jobs.0.extend(folders);
                }
                queues[drive].more.notify_all();
            }
            if last_shown.elapsed() > Duration::from_millis(700) {
                publish(&mut index);
                last_shown = Instant::now();
            }
        }
        index.complete = open == 0;
        for queue in &queues {
            if let Ok(mut jobs) = queue.jobs.lock() {
                jobs.1 = true;
            }
            queue.more.notify_all();
        }
    });
    index.arrange();
    index
}

/* Reads one folder again and changes the index to match. New folders are read completely.
Returns whether anything differed. */
pub fn refresh_folder(
    engine: &Engine,
    id: u32,
    path: &Path,
    tells_programs: bool,
    mounted: &HashSet<PathBuf>,
) -> bool {
    /* Taken first: a change during the reading makes the time differ again. */
    let folder = match std::fs::symlink_metadata(path) {
        Ok(meta) => Some(found(OsStr::new(""), Some(&meta), tells_programs)),
        Err(err) if err.kind() == ErrorKind::NotFound => None,
        /* It is there but cannot be asked just now. */
        Err(_) => return false,
    };
    let now = read_folder(path, tells_programs, mounted);
    let mut new_folders = Vec::new();
    let mut differs = false;
    {
        let shared = engine.index();
        let Ok(mut index) = shared.write() else {
            return false;
        };
        if id as usize >= index.len() || index.entry(id).is_gone() {
            return false;
        }
        let Some(folder) = folder else {
            index.remove(id);
            return true;
        };
        let Some(now) = now else { return false };
        index.set_read_at(id, &folder);
        let mut before: HashMap<Vec<u8>, u32> = index
            .children_of(id)
            .into_iter()
            .map(|child| (index.entry(child).name().to_vec(), child))
            .collect();
        for item in &now {
            let is_folder = item.flags & flag::FOLDER != 0;
            match before.remove(&item.name) {
                Some(child) if index.entry(child).is_folder() == is_folder => {
                    /* A folder keeps its old time until it is read itself. */
                    if !is_folder {
                        differs |= index.update(child, item);
                    }
                }
                other => {
                    differs = true;
                    if let Some(child) = other {
                        index.remove(child);
                    }
                    if let Some(new) = index.add(id, item)
                        && is_folder
                    {
                        new_folders.push((new, path.join(OsStr::from_bytes(&item.name))));
                    }
                }
            }
        }
        differs |= !before.is_empty();
        for child in before.into_values() {
            index.remove(child);
        }
    }
    for (id, path) in new_folders {
        if engine.stop.load(Ordering::Relaxed) {
            break;
        }
        refresh_folder(engine, id, &path, tells_programs, mounted);
    }
    differs
}

/* Reads every folder again whose time is not the one on record. Each drive is checked on
threads of its own, and what they find is shown at once, so a slow drive holds up neither the
others nor the searches. */
pub(super) fn refresh_all(
    engine: &Engine,
    roots: &[Root],
    mounted: &HashSet<PathBuf>,
    watches: &mut Option<Watches>,
) -> bool {
    const WORKERS: usize = 4;
    const SHOW_EVERY: Duration = Duration::from_millis(500);
    type Known = (u32, PathBuf, Option<i64>);
    let mut drives: HashMap<u32, Vec<Known>> = HashMap::new();
    {
        let shared = engine.index();
        let Ok(index) = shared.read() else {
            return false;
        };
        /* Parents come before their children, so each finds its drive in one step. */
        let mut root_of: Vec<u32> = Vec::with_capacity(index.len());
        for id in 0..index.len() as u32 {
            let entry = index.entry(id);
            let root = match entry.parent() {
                NONE => id,
                parent => root_of[parent as usize],
            };
            root_of.push(root);
            if entry.is_folder() && !entry.is_gone() {
                let time = entry.modified().filter(|_| !entry.is_unsettled());
                let known = (id, index.path(id), time);
                drives.entry(root).or_default().push(known);
            }
        }
        for root in roots.iter().filter(|root| root.is_silent) {
            drives.retain(|id, _| index.path(*id) != root.path);
        }
    }
    let (sender, receiver) = unbounded::<(u32, PathBuf)>();
    let mut any = false;
    std::thread::scope(|scope| {
        for folders in drives.values() {
            let next = Arc::new(AtomicUsize::new(0));
            for _ in 0..WORKERS {
                let (next, sender) = (Arc::clone(&next), sender.clone());
                scope.spawn(move || {
                    while !engine.stop.load(Ordering::Relaxed)
                        && let Some((id, path, time)) =
                            folders.get(next.fetch_add(1, Ordering::Relaxed))
                    {
                        let now = std::fs::symlink_metadata(path).ok();
                        if now.is_none_or(|meta| time_of(&meta) != *time) {
                            let _ = sender.send((*id, path.clone()));
                        }
                    }
                });
            }
        }
        drop(sender);
        let mut shown = Instant::now();
        let mut unseen = false;
        loop {
            match receiver.recv_timeout(SHOW_EVERY) {
                Ok((id, path)) => {
                    if engine.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let programs = tells_programs(roots, &path);
                    unseen |= refresh_folder(engine, id, &path, programs, mounted);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if shown.elapsed() > SHOW_EVERY {
                unseen |= apply_watched(engine, roots, mounted, watches, Duration::ZERO);
                if unseen {
                    engine.index_changed();
                }
                any |= unseen;
                (unseen, shown) = (false, Instant::now());
            }
        }
        any |= unseen;
    });
    any
}

/* Reads the folders again that the kernel reported since the last call. */
pub(super) fn apply_watched(
    engine: &Engine,
    roots: &[Root],
    mounted: &HashSet<PathBuf>,
    watches: &mut Option<Watches>,
    wait: Duration,
) -> bool {
    let Some(watches) = watches else {
        std::thread::sleep(wait);
        return false;
    };
    let mut any = false;
    let mut again: Vec<(u32, PathBuf)> = watches.changed(wait).into_iter().collect();
    while !again.is_empty() && !engine.stop.load(Ordering::Relaxed) {
        for (id, path) in again {
            any |= refresh_folder(engine, id, &path, tells_programs(roots, &path), mounted);
        }
        /* What went into a new folder between its reading and its watch nobody reports. */
        again = watch_new_folders(engine, watches);
    }
    any
}

fn tells_programs(roots: &[Root], path: &Path) -> bool {
    roots
        .iter()
        .filter(|root| path.starts_with(&root.path))
        .max_by_key(|root| root.path.as_os_str().len())
        .is_some_and(|root| root.tells_programs)
}

fn full_scan(engine: &Engine, roots: &[Root], mounted: &HashSet<PathBuf>, show_growth: bool) {
    let progress = &engine.progress;
    progress.found.store(0, Ordering::Relaxed);
    progress.first_scan.store(show_growth, Ordering::Release);
    progress.scanning.store(true, Ordering::Release);
    engine.repaint();
    let mut shown = 0;
    let mut next_copy = Instant::now();
    let index = scan(
        roots,
        mounted,
        &progress.found,
        &|| engine.stop.load(Ordering::Relaxed),
        &mut |index| {
            /* The first scan already answers searches with what it has. A copy costs more the
            more there is, so they take up a tenth of the time at most. */
            if show_growth && Instant::now() >= next_copy && index.len() > shown {
                shown = index.len();
                let began = Instant::now();
                engine.replace_index(index.compacted());
                next_copy = Instant::now() + (began.elapsed() * 9).max(COPY_EVERY);
            }
        },
    );
    progress.scanning.store(false, Ordering::Release);
    progress.first_scan.store(false, Ordering::Release);
    if engine.stop.load(Ordering::Relaxed) && !index.complete {
        return;
    }
    engine.replace_index(index);
    engine.repaint();
    save(engine);
}

pub fn save(engine: &Engine) {
    let Some(path) = index_file() else { return };
    if let Ok(index) = engine.index().read()
        && index.complete
        && engine.unsaved.swap(false, Ordering::AcqRel)
        && let Err(err) = index.save(&path)
    {
        eprintln!("The index could not be saved: {err}");
    }
}

/* Folders to watch, those of the user first and the ones nearest to the top before the
ones deep below. */
fn folders_to_watch(index: &Index) -> Vec<(u32, PathBuf)> {
    let mut list = Vec::new();
    let mut waiting: VecDeque<u32> = VecDeque::new();
    waiting.extend(dirs::home_dir().and_then(|home| index.find_path(&home)));
    let home = waiting.front().copied();
    let mut hidden = VecDeque::new();
    let mut rest: VecDeque<u32> = index.roots().into();
    while list.len() < MOST_WATCHED {
        let Some(id) = waiting
            .pop_front()
            .or_else(|| rest.pop_front())
            .or_else(|| hidden.pop_front())
        else {
            break;
        };
        let is_first_home = list.is_empty();
        if Some(id) == home && !is_first_home {
            continue;
        }
        list.push((id, index.path(id)));
        for child in index.children_of(id) {
            let entry = index.entry(child);
            if !entry.is_folder() {
                continue;
            }
            if entry.name().starts_with(b".") || entry.name() == b"node_modules" {
                hidden.push_back(child);
            } else {
                waiting.push_back(child);
            }
        }
    }
    list
}

#[cfg(target_os = "macos")]
#[path = "fsevents.rs"]
mod fsevents;
#[cfg(target_os = "macos")]
pub(super) use fsevents::Watches;

#[cfg(target_os = "linux")]
pub(super) struct Watches {
    descriptor: std::os::fd::OwnedFd,
    folders: HashMap<i32, (u32, PathBuf)>,
    /* Entries before this one have been looked at for folders to watch. */
    seen: usize,
    /* More happened than the kernel keeps for us, so anything can have changed. */
    overflowed: bool,
}

#[cfg(target_os = "linux")]
impl Watches {
    fn new() -> Option<Self> {
        use std::os::fd::FromRawFd;
        let raw = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        (raw >= 0).then(|| Self {
            descriptor: unsafe { std::os::fd::OwnedFd::from_raw_fd(raw) },
            folders: HashMap::new(),
            seen: 0,
            overflowed: false,
        })
    }

    fn add(&mut self, id: u32, path: PathBuf) -> bool {
        use std::os::fd::AsRawFd;
        let Ok(name) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return true;
        };
        let events = libc::IN_CREATE
            | libc::IN_DELETE
            | libc::IN_MOVED_FROM
            | libc::IN_MOVED_TO
            | libc::IN_CLOSE_WRITE
            | libc::IN_ONLYDIR
            | libc::IN_DONT_FOLLOW;
        let watch =
            unsafe { libc::inotify_add_watch(self.descriptor.as_raw_fd(), name.as_ptr(), events) };
        if watch >= 0 {
            self.folders.insert(watch, (id, path));
            return true;
        }
        /* No room for more watches; other failures concern this folder alone. */
        std::io::Error::last_os_error().raw_os_error() != Some(libc::ENOSPC)
    }

    /* Makes room by letting go of folders that are no longer there, or not where they were. */
    fn forget_gone(&mut self, index: &Index) {
        use std::os::fd::AsRawFd;
        let descriptor = self.descriptor.as_raw_fd();
        self.folders.retain(|watch, (id, _)| {
            let stays = (*id as usize) < index.len() && !index.entry(*id).is_gone();
            if !stays {
                unsafe { libc::inotify_rm_watch(descriptor, *watch) };
            }
            stays
        });
    }

    /* The folders something changed in, after waiting at most this long. */
    fn changed(&mut self, wait: Duration) -> HashMap<u32, PathBuf> {
        use std::os::fd::AsRawFd;
        let mut poll = libc::pollfd {
            fd: self.descriptor.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let mut changed = HashMap::new();
        if unsafe { libc::poll(&mut poll, 1, wait.as_millis() as i32) } <= 0 {
            return changed;
        }
        const HEAD: usize = 16;
        let mut buffer = [0u8; 65_536];
        loop {
            let read = unsafe { libc::read(poll.fd, buffer.as_mut_ptr().cast(), buffer.len()) };
            if read <= 0 {
                return changed;
            }
            let mut at = 0;
            while at + HEAD <= read as usize {
                let number = |from: usize| {
                    u32::from_ne_bytes([
                        buffer[from],
                        buffer[from + 1],
                        buffer[from + 2],
                        buffer[from + 3],
                    ])
                };
                let watch = number(at) as i32;
                if number(at + 4) & libc::IN_Q_OVERFLOW != 0 {
                    self.overflowed = true;
                } else if number(at + 4) & libc::IN_IGNORED != 0 {
                    self.folders.remove(&watch);
                } else if let Some((id, path)) = self.folders.get(&watch) {
                    changed.insert(*id, path.clone());
                }
                at += HEAD + number(at + 12) as usize;
            }
        }
    }
}

pub(super) fn watch(engine: &Engine) -> Option<Watches> {
    let mut watches = Watches::new()?;
    let folders = {
        let shared = engine.index();
        let index = shared.read().ok()?;
        watches.seen = index.len();
        folders_to_watch(&index)
    };
    for (id, path) in folders {
        if engine.stop.load(Ordering::Relaxed) || !watches.add(id, path) {
            break;
        }
    }
    Some(watches)
}

/* The thread that owns the index's truth for as long as the window is open. */
pub fn keep_current(engine: &Arc<Engine>) {
    let known = index_file().and_then(|path| Index::load(&path).ok());
    let known = known.filter(|index| index.complete);
    let started_with_index = known.is_some();
    engine.progress.scanning.store(true, Ordering::Release);
    if let Some(index) = known {
        engine.replace_index(index);
        engine.unsaved.store(false, Ordering::Release);
    }
    engine.repaint();
    let mounts = MountWatch::new();
    let (mut roots, mut mounted) = roots();
    if started_with_index {
        if sync_roots(engine, &roots, &mounted) {
            engine.index_changed();
        }
    } else {
        full_scan(engine, &roots, &mounted, true);
    }
    let mut watches = watch(engine);
    /* Also after a full scan, which takes long enough for a lot to happen meanwhile. */
    let mut must_check = true;
    let mut checked = Instant::now();
    let mut rest_until = Instant::now();
    while !engine.stop.load(Ordering::Relaxed) {
        if engine.take_rebuild() {
            (roots, mounted) = self::roots();
            full_scan(engine, &roots, &mounted, false);
            watches = watch(engine);
            must_check = true;
        }
        let mut any = false;
        let rest = rest_until.saturating_duration_since(Instant::now());
        if rest.is_zero() {
            let began = Instant::now();
            any = apply_watched(engine, &roots, &mounted, &mut watches, Duration::ZERO);
            /* A folder that something is written to all the time is not read all the time. */
            rest_until = Instant::now() + (began.elapsed() * 10).clamp(WAKE_EVERY, LONGEST_REST);
        } else {
            std::thread::sleep(rest.min(WAKE_EVERY));
        }
        if let Some(watches) = &mut watches {
            must_check |= std::mem::take(&mut watches.overflowed);
        }
        let drives_changed = mounts.as_ref().is_some_and(MountWatch::changed);
        let asked = checked.elapsed() > RECHECK_AFTER && engine.take_recheck();
        if engine.take_recheck_now() || drives_changed || asked || must_check {
            let (now, places) = self::roots();
            let same = places == mounted
                && now.len() == roots.len()
                && now
                    .iter()
                    .zip(&roots)
                    .all(|(a, b)| a.is_silent == b.is_silent);
            (roots, mounted) = (now, places);
            if !same {
                any |= sync_roots(engine, &roots, &mounted);
            }
            any |= refresh_all(engine, &roots, &mounted, &mut watches);
            if let Some(watches) = &mut watches {
                any |= !watch_new_folders(engine, watches).is_empty();
            }
            if engine.progress.scanning.swap(false, Ordering::AcqRel) {
                engine.repaint();
            }
            give_back_memory();
            must_check = false;
            checked = Instant::now();
        }
        if any {
            engine.index_changed();
        }
        tidy_up(engine, &mut watches);
    }
}

/* A check of every folder needs a lot of memory for a moment, which the allocator would
otherwise keep. */
fn give_back_memory() {
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0);
    }
}

/* Files that come and go leave gaps behind, which add up in a window that stays open. */
pub(super) fn tidy_up(engine: &Engine, watches: &mut Option<Watches>) {
    let (fresh, new_ids) = {
        let shared = engine.index();
        let Ok(index) = shared.read() else { return };
        if !index.is_wasteful() {
            return;
        }
        index.renumbered()
    };
    if let Some(watches) = watches {
        watches.seen = fresh.len();
        watches.folders.retain(|_, (id, _)| {
            *id = new_ids.get(*id as usize).copied().unwrap_or(NONE);
            *id != NONE
        });
    }
    engine.replace_index(fresh);
}

/* Tells when a drive is mounted or removed. */
#[cfg(target_os = "macos")]
struct MountWatch(std::cell::RefCell<Vec<drives::Mount>>);

#[cfg(target_os = "macos")]
impl MountWatch {
    fn new() -> Option<Self> {
        Some(Self(std::cell::RefCell::new(drives::mounts())))
    }

    fn changed(&self) -> bool {
        let now = drives::mounts();
        now != self.0.replace(now.clone())
    }
}

#[cfg(target_os = "linux")]
struct MountWatch(std::fs::File);

#[cfg(target_os = "linux")]
impl MountWatch {
    fn new() -> Option<Self> {
        std::fs::File::open("/proc/self/mounts").ok().map(Self)
    }

    fn changed(&self) -> bool {
        use std::os::fd::AsRawFd;
        let mut poll = libc::pollfd {
            fd: self.0.as_raw_fd(),
            events: libc::POLLPRI,
            revents: 0,
        };
        unsafe { libc::poll(&mut poll, 1, 0) > 0 }
    }
}

/* Watches the folders that joined the index since the last call, and returns them. */
fn watch_new_folders(engine: &Engine, watches: &mut Watches) -> Vec<(u32, PathBuf)> {
    let shared = engine.index();
    let Ok(index) = shared.read() else {
        return Vec::new();
    };
    let mut new = Vec::new();
    let mut made_room = false;
    for id in std::mem::replace(&mut watches.seen, index.len()) as u32..index.len() as u32 {
        let entry = index.entry(id);
        if !entry.is_folder() || entry.is_gone() {
            continue;
        }
        if watches.folders.len() >= MOST_WATCHED && !std::mem::replace(&mut made_room, true) {
            watches.forget_gone(&index);
        }
        if watches.folders.len() >= MOST_WATCHED || !watches.add(id, index.path(id)) {
            break;
        }
        new.push((id, index.path(id)));
    }
    new
}

/* Drives come and go between two starts. */
fn sync_roots(engine: &Engine, roots: &[Root], mounted: &HashSet<PathBuf>) -> bool {
    let mut new = Vec::new();
    let mut any = false;
    if let Ok(mut index) = engine.index().write() {
        let known: Vec<(u32, PathBuf)> = index
            .roots()
            .into_iter()
            .map(|id| (id, index.path(id)))
            .collect();
        for (id, path) in &known {
            if !roots.iter().any(|root| root.path == *path) {
                index.remove(*id);
                any = true;
            }
        }
        for root in roots {
            if root.is_silent || known.iter().any(|(_, path)| *path == root.path) {
                continue;
            }
            let mut entry = found(root.path.as_os_str(), None, root.tells_programs);
            entry.flags = flag::FOLDER;
            if let Some(id) = index.push(NONE, &entry) {
                new.push((id, root));
            }
        }
    }
    for (id, root) in new {
        any |= refresh_folder(engine, id, &root.path, root.tells_programs, mounted);
    }
    any
}
