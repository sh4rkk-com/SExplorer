use crate::core::fs::FileItem;
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui;
use lru::LruCache;
use std::collections::{HashSet, VecDeque};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

#[cfg(windows)]
#[path = "windows/thumbnails.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/thumbnails.rs"]
mod native;
#[allow(unused_imports)]
pub use native::*;

pub const THUMBNAIL_SOURCE_SIZE: u32 = 256;

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct ThumbnailCacheKey {
    path: PathBuf,
    file_size: Option<u64>,
    modified_time_raw: Option<i64>,
    created_time_raw: Option<i64>,
    is_dir: bool,
}

impl ThumbnailCacheKey {
    pub fn from_file(file: &FileItem) -> Self {
        Self {
            path: file.path.clone(),
            file_size: file.file_size,
            modified_time_raw: file.modified_time_raw,
            created_time_raw: file.created_time_raw,
            is_dir: file.is_dir,
        }
    }
}

#[derive(Clone)]
pub struct ThumbnailImage {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
    /* False when the shell gave the item's icon rather than a picture of it. */
    pub is_thumbnail: bool,
}

struct ThumbnailEntry {
    image: ThumbnailImage,
    texture: Option<egui::TextureHandle>,
}

struct ThumbnailResult {
    key: ThumbnailCacheKey,
    image: Option<ThumbnailImage>,
}

/* Pictures still to load. Every drawn frame replaces what has not been started
with what that frame shows, so scrolling past a thousand pictures, or a listing
that is still being sorted, never delays the ones on screen. */
#[derive(Default)]
struct JobQueue {
    state: Mutex<JobQueueState>,
    ready: Condvar,
}

#[derive(Default)]
struct JobQueueState {
    jobs: VecDeque<ThumbnailJob>,
    closed: bool,
}

impl JobQueue {
    fn lock(&self) -> std::sync::MutexGuard<'_, JobQueueState> {
        self.state.lock().unwrap_or_else(|err| err.into_inner())
    }

    fn push(&self, job: ThumbnailJob) {
        self.lock().jobs.push_back(job);
        self.ready.notify_one();
    }

    fn take_unstarted(&self) -> VecDeque<ThumbnailJob> {
        std::mem::take(&mut self.lock().jobs)
    }

    fn close(&self) {
        let mut state = self.lock();
        state.jobs.clear();
        state.closed = true;
        self.ready.notify_all();
    }

    fn next(&self) -> Option<ThumbnailJob> {
        let mut state = self.lock();
        loop {
            if state.closed {
                return None;
            }
            if let Some(job) = state.jobs.pop_front() {
                return Some(job);
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(|err| err.into_inner());
        }
    }
}

pub struct ThumbnailService {
    cache: LruCache<ThumbnailCacheKey, ThumbnailEntry>,
    pending: HashSet<ThumbnailCacheKey>,
    failed: HashSet<ThumbnailCacheKey>,
    tx: Sender<ThumbnailResult>,
    rx: Receiver<ThumbnailResult>,
    queue: Arc<JobQueue>,
    /* Longest side of a picture, in pixels. */
    side: u32,
    workers: usize,
    /* Started by the first request: most tabs never show a picture. */
    workers_started: bool,
    frame: Option<u64>,
    /* Finished jobs wake the window themselves: the UI repaints only on events, so
    a thumbnail that lands while the mouse is still would otherwise wait for the
    next input before it shows. */
    repaint: Option<egui::Context>,
}

impl Default for ThumbnailService {
    fn default() -> Self {
        Self::new(512)
    }
}

impl ThumbnailService {
    pub fn new(capacity: usize) -> Self {
        let (tx, rx) = unbounded();
        Self {
            cache: LruCache::new(NonZeroUsize::new(capacity.max(1)).unwrap()),
            pending: HashSet::new(),
            failed: HashSet::new(),
            tx,
            rx,
            queue: Arc::new(JobQueue::default()),
            side: THUMBNAIL_SOURCE_SIZE,
            workers: (num_cpus::get() / 2).clamp(2, 8),
            workers_started: false,
            frame: None,
            repaint: None,
        }
    }

    /* For the pane at the right: a few pictures, sharp at any width the pane can have. */
    pub fn for_pane() -> Self {
        let mut service = Self::new(6);
        service.side = 1024;
        service.workers = 1;
        service
    }

    pub fn pump_completed(&mut self, ctx: &egui::Context) {
        if self.repaint.is_none() {
            self.repaint = Some(ctx.clone());
        }
        let frame = ctx.cumulative_pass_nr();
        if self.frame != Some(frame) {
            self.frame = Some(frame);
            self.drop_unstarted();
        }
        while let Ok(result) = self.rx.try_recv() {
            self.pending.remove(&result.key);

            if let Some(image) = result.image {
                self.failed.remove(&result.key);
                self.cache.put(
                    result.key,
                    ThumbnailEntry {
                        image,
                        texture: None,
                    },
                );
                ctx.request_repaint();
            } else {
                self.failed.insert(result.key);
            }
        }
    }

    /* Forgets every request no worker has picked up yet. */
    pub(crate) fn drop_unstarted(&mut self) {
        for job in self.queue.take_unstarted() {
            self.pending.remove(&job.key);
        }
    }

    pub fn request(&mut self, file: &FileItem) {
        let key = ThumbnailCacheKey::from_file(file);

        if self.cache.contains(&key) || self.pending.contains(&key) || self.failed.contains(&key) {
            return;
        }

        self.start_workers();
        self.pending.insert(key.clone());
        self.queue.push(ThumbnailJob {
            key,
            path: file.path.clone(),
        });
    }

    fn start_workers(&mut self) {
        if std::mem::replace(&mut self.workers_started, true) {
            return;
        }
        for index in 0..self.workers {
            let side = self.side;
            let queue = Arc::clone(&self.queue);
            let tx = self.tx.clone();
            let repaint = self.repaint.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("thumbnail-worker-{index}"))
                .spawn(move || run_thumbnail_worker(&queue, &tx, repaint.as_ref(), side));
            if let Err(err) = spawned {
                eprintln!("Could not start a thumbnail worker: {err}");
            }
        }
    }

    pub fn texture_for(
        &mut self,
        ctx: &egui::Context,
        file: &FileItem,
    ) -> Option<egui::TextureHandle> {
        let key = ThumbnailCacheKey::from_file(file);
        let entry = self.cache.get_mut(&key)?;

        if entry.texture.is_none() {
            let color_image = egui::ColorImage::from_rgba_unmultiplied(
                entry.image.size,
                entry.image.rgba.as_slice(),
            );
            entry.texture = Some(ctx.load_texture(
                format!("thumbnail:{}", file.path.display()),
                color_image,
                egui::TextureOptions::LINEAR,
            ));
            /* The texture now holds the picture; the 256 KB pixel copy is not needed
            again while the entry lives. */
            entry.image.rgba = Vec::new();
        }

        entry.texture.clone()
    }

    pub fn is_thumbnail(&mut self, file: &FileItem) -> bool {
        self.cache
            .get_mut(&ThumbnailCacheKey::from_file(file))
            .is_some_and(|entry| entry.image.is_thumbnail)
    }
}

impl Drop for ThumbnailService {
    fn drop(&mut self) {
        self.queue.close();
    }
}

struct ThumbnailJob {
    key: ThumbnailCacheKey,
    path: PathBuf,
}

fn run_thumbnail_worker(
    queue: &JobQueue,
    tx: &Sender<ThumbnailResult>,
    repaint: Option<&egui::Context>,
    side: u32,
) {
    let loader = native::Loader::new();
    while let Some(job) = queue.next() {
        let image = loader.load(&job.path, side);
        let _ = tx.send(ThumbnailResult {
            key: job.key,
            image,
        });
        if let Some(ctx) = repaint {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/thumbnails.rs"]
mod tests;
