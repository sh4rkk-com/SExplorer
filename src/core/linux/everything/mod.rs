/* Everything: every file and folder of every drive, found by name as you type.

`index` holds the names in memory and on disk, `scan` fills and refreshes it, `query` is the
search language, and this module joins them for the window. All work happens on threads; the
window only ever reads finished results. */

pub mod index;
pub mod query;
pub mod scan;

use index::{Entry, Index};
use query::Query;
use rayon::prelude::*;
use std::cmp::Ordering as Order;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

/* The least time between two updates of a list that nobody asked for. */
const CALM: Duration = Duration::from_secs(2);
const LONGEST_CALM: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    Name,
    Path,
    Size,
    Modified,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub match_case: bool,
    pub whole_word: bool,
    pub match_path: bool,
    pub regex: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub text: String,
    pub options: Options,
    pub filter: query::Filter,
    pub sort: SortBy,
    pub ascending: bool,
}

pub type SharedIndex = Arc<RwLock<Index>>;

#[derive(Default)]
pub struct Results {
    pub ids: Vec<u32>,
    pub total_size: u64,
    /* All dates added up: tells whether any of them changed. */
    pub dates: i64,
    /* What is wrong with the search text, such as an unfinished regular expression. */
    pub error: Option<String>,
    /* The one the ids belong to. A rebuild makes another, and until that has been searched
    this list can still be shown whole. */
    pub index: SharedIndex,
}

impl Results {
    fn shows_the_same_as(&self, other: &Results) -> bool {
        Arc::ptr_eq(&self.index, &other.index)
            && (self.total_size, self.dates) == (other.total_size, other.dates)
            && self.error == other.error
            && self.ids == other.ids
    }
}

#[derive(Default)]
pub struct Progress {
    pub scanning: AtomicBool,
    /* There is no complete index yet, so any list is only a part. */
    pub first_scan: AtomicBool,
    pub found: AtomicUsize,
}

pub struct Engine {
    index: RwLock<SharedIndex>,
    pub progress: Arc<Progress>,
    changed: AtomicU64,
    asked: AtomicU64,
    wanted: Mutex<(u64, Option<Request>)>,
    wake: Condvar,
    results: RwLock<Arc<Results>>,
    pub stop: AtomicBool,
    rebuild: AtomicBool,
    recheck: AtomicBool,
    recheck_now: AtomicBool,
    /* The index differs from the file it is kept in. */
    pub unsaved: AtomicBool,
    /* Nobody sees the list otherwise, so nothing is searched for it. */
    in_view: AtomicBool,
    notify: Box<dyn Fn() + Send + Sync>,
}

impl Engine {
    fn new(notify: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            index: RwLock::default(),
            progress: Arc::new(Progress::default()),
            changed: AtomicU64::new(0),
            asked: AtomicU64::new(0),
            wanted: Mutex::new((0, None)),
            wake: Condvar::new(),
            results: RwLock::new(Arc::new(Results::default())),
            stop: AtomicBool::new(false),
            rebuild: AtomicBool::new(false),
            recheck: AtomicBool::new(false),
            recheck_now: AtomicBool::new(false),
            unsaved: AtomicBool::new(false),
            in_view: AtomicBool::new(true),
            notify: Box::new(notify),
        }
    }

    pub fn start(notify: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        let engine = Arc::new(Self::new(notify));
        let search = Arc::clone(&engine);
        std::thread::spawn(move || search.search_loop());
        let keep = Arc::clone(&engine);
        std::thread::spawn(move || scan::keep_current(&keep));
        engine
    }

    pub fn search(&self, request: Request) {
        if let Ok(mut wanted) = self.wanted.lock() {
            if wanted.1.as_ref() == Some(&request) {
                return;
            }
            wanted.0 += 1;
            wanted.1 = Some(request);
            self.asked.fetch_add(1, Ordering::AcqRel);
            self.wake.notify_all();
        }
    }

    pub fn results(&self) -> Arc<Results> {
        self.results
            .read()
            .map(|results| Arc::clone(&results))
            .unwrap_or_default()
    }

    pub fn index(&self) -> SharedIndex {
        self.index
            .read()
            .map(|index| Arc::clone(&index))
            .unwrap_or_default()
    }

    /* The index has other contents now, so the same search can find something else. */
    pub fn index_changed(&self) {
        self.unsaved.store(true, Ordering::Release);
        self.changed.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut wanted) = self.wanted.lock() {
            wanted.0 += 1;
            self.wake.notify_all();
        }
    }

    pub fn replace_index(&self, index: Index) {
        if let Ok(mut current) = self.index.write() {
            *current = Arc::new(RwLock::new(index));
        }
        self.index_changed();
    }

    pub fn repaint(&self) {
        if self.in_view.load(Ordering::Acquire) {
            (self.notify)();
        }
    }

    pub fn set_in_view(&self, in_view: bool) {
        if self.in_view.swap(in_view, Ordering::AcqRel) != in_view
            && let Ok(_wanted) = self.wanted.lock()
        {
            self.wake.notify_all();
        }
    }

    pub fn request_rebuild(&self) {
        self.rebuild.store(true, Ordering::Release);
    }

    pub fn take_rebuild(&self) -> bool {
        self.rebuild.swap(false, Ordering::AcqRel)
    }

    pub fn request_recheck(&self) {
        self.recheck.store(true, Ordering::Release);
    }

    pub fn take_recheck(&self) -> bool {
        self.recheck.swap(false, Ordering::AcqRel)
    }

    /* Even if the last check was a moment ago. */
    pub fn request_recheck_now(&self) {
        self.recheck_now.store(true, Ordering::Release);
    }

    pub fn take_recheck_now(&self) -> bool {
        self.recheck_now.swap(false, Ordering::AcqRel)
    }

    fn search_loop(&self) {
        let mut done = 0;
        let mut answered = 0;
        let mut calm_until = Instant::now();
        loop {
            let (number, request, asked) = {
                let Ok(mut wanted) = self.wanted.lock() else {
                    return;
                };
                while wanted.0 == done
                    || wanted.1.is_none()
                    || !self.in_view.load(Ordering::Acquire)
                {
                    let Ok(next) = self.wake.wait(wanted) else {
                        return;
                    };
                    wanted = next;
                }
                /* Something typed is answered at once. Files that come and go all the time
                must not keep the list moving, nor the processor busy. */
                while self.asked.load(Ordering::Acquire) == answered {
                    let left = calm_until.saturating_duration_since(Instant::now());
                    if left.is_zero() || self.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok((next, _)) = self.wake.wait_timeout(wanted, left) else {
                        return;
                    };
                    wanted = next;
                }
                (
                    wanted.0,
                    wanted.1.clone(),
                    self.asked.load(Ordering::Acquire),
                )
            };
            done = number;
            let Some(request) = request else { continue };
            let shared = self.index();
            let began = Instant::now();
            let results = {
                let Ok(index) = shared.read() else {
                    return;
                };
                let outdated = || self.asked.load(Ordering::Relaxed) != asked;
                let Some(mut results) = find_unless(&index, &request, &outdated) else {
                    continue;
                };
                results.index = Arc::clone(&shared);
                results
            };
            let was_asked = std::mem::replace(&mut answered, asked) != asked;
            /* Every processor takes part in a search, so a large index rests longer. */
            let calm = (began.elapsed() * 200).clamp(CALM, LONGEST_CALM);
            /* Most changes concern files that are not in the list: nothing to draw then. */
            if was_asked || !results.shows_the_same_as(&self.results()) {
                if let Ok(mut current) = self.results.write() {
                    *current = Arc::new(results);
                }
                (self.notify)();
            }
            if shared.read().is_ok_and(|index| index.len() > 0) {
                calm_until = Instant::now() + calm;
            }
        }
    }
}

/* `outdated` tells that the text was typed on, so nobody waits for this answer any more. */
fn find_unless(
    index: &Index,
    request: &Request,
    outdated: &(dyn Fn() -> bool + Sync),
) -> Option<Results> {
    let query = match Query::new(&request.text, request.options, request.filter) {
        Ok(query) => query,
        Err(error) => {
            return Some(Results {
                error: Some(error),
                ..Results::default()
            });
        }
    };
    const PART: usize = 16_384;
    let count = index.len();
    let mut ids: Vec<u32> = (0..count.div_ceil(PART))
        .into_par_iter()
        .flat_map_iter(|part| {
            let mut paths = index::PathMemory::default();
            if outdated() {
                return Vec::new();
            }
            let end = ((part + 1) * PART).min(count);
            let mut found = Vec::new();
            for id in part * PART..end {
                let entry = index.entry(id as u32);
                if !entry.is_gone() && query.matches(index, &entry, &mut paths) {
                    found.push(id as u32);
                }
            }
            found
        })
        .collect();
    if outdated() {
        return None;
    }
    let total_size = ids
        .par_iter()
        .map(|id| index.entry(*id).size().unwrap_or(0))
        .sum();
    let dates = ids
        .par_iter()
        .map(|id| index.entry(*id).modified().unwrap_or(0))
        .reduce(|| 0, i64::wrapping_add);
    sort(index, &mut ids, request.sort, request.ascending);
    Some(Results {
        ids,
        total_size,
        dates,
        error: None,
        index: Arc::default(),
    })
}

/* The start of each name lies next to its id here, so that few comparisons have to fetch the
names themselves from all over memory. */
fn sort_by_name(index: &Index, ids: &mut [u32], ascending: bool) {
    let start_of = |id: u32| {
        let entry = index.entry(id);
        let name = entry.lower_name();
        let mut start = [0u8; 8];
        let length = name.len().min(8);
        start[..length].copy_from_slice(&name[..length]);
        u64::from_be_bytes(start)
    };
    let mut keyed: Vec<(u64, u32)> = ids.par_iter().map(|id| (start_of(*id), *id)).collect();
    keyed.par_sort_unstable_by(|a, b| {
        let order = a.0.cmp(&b.0).then_with(|| {
            let (a, b) = (index.entry(a.1), index.entry(b.1));
            a.lower_name().cmp(b.lower_name()).then(a.id.cmp(&b.id))
        });
        if ascending { order } else { order.reverse() }
    });
    ids.par_iter_mut()
        .zip(&keyed)
        .for_each(|(id, (_, sorted))| *id = *sorted);
}

fn sort(index: &Index, ids: &mut [u32], by: SortBy, ascending: bool) {
    let turn = |order: Order| if ascending { order } else { order.reverse() };
    let by_name = |a: &Entry, b: &Entry| a.lower_name().cmp(b.lower_name()).then(a.id.cmp(&b.id));
    match by {
        SortBy::Name => sort_by_name(index, ids, ascending),
        SortBy::Size => ids.par_sort_unstable_by(|a, b| {
            let (a, b) = (index.entry(*a), index.entry(*b));
            turn(a.size().cmp(&b.size())).then_with(|| by_name(&a, &b))
        }),
        SortBy::Modified => ids.par_sort_unstable_by(|a, b| {
            let (a, b) = (index.entry(*a), index.entry(*b));
            turn(a.modified().cmp(&b.modified())).then_with(|| by_name(&a, &b))
        }),
        SortBy::Path => {
            /* Few folders hold many files, so the folders are put in order once. */
            let mut folders: Vec<u32> =
                ids.par_iter().map(|id| index.entry(*id).parent()).collect();
            folders.par_sort_unstable();
            folders.dedup();
            let mut named: Vec<(Vec<u8>, u32)> = folders
                .par_iter()
                .map(|folder| (index.path_bytes(*folder).to_ascii_lowercase(), *folder))
                .collect();
            named.par_sort_unstable();
            let mut rank = std::collections::HashMap::with_capacity(named.len());
            for (at, (_, folder)) in named.iter().enumerate() {
                rank.insert(*folder, at);
            }
            ids.par_sort_unstable_by(|a, b| {
                let (a, b) = (index.entry(*a), index.entry(*b));
                turn(
                    rank.get(&a.parent())
                        .cmp(&rank.get(&b.parent()))
                        .then_with(|| by_name(&a, &b)),
                )
            });
        }
    }
}

/* One search window is enough: a second start brings the first one forward. */
fn socket_path() -> Option<PathBuf> {
    let dir = dirs::runtime_dir()?;
    let display: String = std::env::var("DISPLAY")
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    Some(dir.join(format!("sexplorer-everything-{display}.sock")))
}

pub fn show_running(text: &str) -> bool {
    let Some(mut stream) = socket_path().and_then(|path| UnixStream::connect(path).ok()) else {
        return false;
    };
    stream.write_all(text.as_bytes()).is_ok()
}

pub fn listen(show: impl Fn(String) + Send + 'static) {
    let Some(path) = socket_path() else { return };
    let _ = std::fs::remove_file(&path);
    let Ok(listener) = UnixListener::bind(&path) else {
        return;
    };
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
            let mut text = String::new();
            let _ = stream.read_to_string(&mut text);
            show(text);
        }
    });
}

pub fn stop_listening() {
    if let Some(path) = socket_path() {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/linux_everything.rs"]
mod tests;
