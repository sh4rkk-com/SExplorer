use crate::core::fs::FileItem;
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui;
use lru::LruCache;
use std::collections::{HashSet, VecDeque};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, GetDIBits, HBITMAP,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    ISharedBitmap, IShellItem, IThumbnailCache, LocalThumbnailCache, SHCreateItemFromParsingName,
    WTS_CACHEFLAGS, WTS_EXTRACT, WTS_FLAGS, WTS_INCACHEONLY, WTS_THUMBNAILID,
};
use windows::core::{Error, HRESULT, HSTRING, Result};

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

struct ComGuard;

impl ComGuard {
    fn init() -> Result<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        }
        Ok(Self)
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

/* COM stays up for the worker's whole life. Closing it after every picture let
Windows unload its image decoders each time, only to load them again. */
fn run_thumbnail_worker(
    queue: &JobQueue,
    tx: &Sender<ThumbnailResult>,
    repaint: Option<&egui::Context>,
    side: u32,
) {
    let _com = ComGuard::init();
    while let Some(job) = queue.next() {
        let image = shell_item_image(&job.path, side)
            .or_else(|_| extract_thumbnail(&job.path))
            .or_else(|_| decode_image_fallback(&job.path));
        let _ = tx.send(ThumbnailResult {
            key: job.key,
            image: image.ok(),
        });
        if let Some(ctx) = repaint {
            ctx.request_repaint();
        }
    }
}

fn extract_thumbnail(path: &Path) -> Result<ThumbnailImage> {
    let shell_item: IShellItem = unsafe {
        SHCreateItemFromParsingName(&HSTRING::from(path.to_string_lossy().as_ref()), None)?
    };

    let cache: IThumbnailCache =
        unsafe { CoCreateInstance(&LocalThumbnailCache, None, CLSCTX_INPROC_SERVER)? };

    if let Ok(result) = get_thumbnail_with_flags(&cache, &shell_item, WTS_INCACHEONLY) {
        if !result.low_quality {
            return Ok(result.image);
        }
    }

    if let Ok(result) = get_thumbnail_with_flags(&cache, &shell_item, WTS_EXTRACT) {
        return Ok(result.image);
    }

    Err(thumbnail_error("thumbnail unavailable"))
}

/* What File Explorer itself shows in its icon views: the item's thumbnail when it
has one (images, videos, folders with contents), otherwise its jumbo icon. */
/* The picture Explorer shows for an item: its thumbnail when it has one,
otherwise its jumbo icon. When the shell only has a small icon it pads it
onto a square, which is refused so the item keeps its regular shell icon
instead of a dark tile. */
fn shell_item_image(path: &Path, side: u32) -> Result<ThumbnailImage> {
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
        SIIGBF_THUMBNAILONLY,
    };

    let factory: IShellItemImageFactory = unsafe {
        SHCreateItemFromParsingName(&HSTRING::from(path.to_string_lossy().as_ref()), None)?
    };
    let square = |side: u32| SIZE {
        cx: side as i32,
        cy: side as i32,
    };
    if let Ok(hbitmap) =
        unsafe { factory.GetImage(square(side), SIIGBF_RESIZETOFIT | SIIGBF_THUMBNAILONLY) }
    {
        return shell_bitmap_to_image(hbitmap, false);
    }
    let hbitmap = unsafe {
        factory.GetImage(
            square(THUMBNAIL_SOURCE_SIZE),
            SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
        )
    }?;
    shell_bitmap_to_image(hbitmap, true).or_else(|_| {
        /* The shell only had a small icon to frame: scale the icon resource up
        instead, which is what Explorer's large views show. */
        let (rgba, w, h) = crate::core::icons::icon_rgba_at_size(path, THUMBNAIL_SOURCE_SIZE)
            .ok_or_else(|| thumbnail_error("no icon resource"))?;
        Ok(ThumbnailImage {
            size: [w as usize, h as usize],
            rgba,
            is_thumbnail: false,
        })
    })
}

fn shell_bitmap_to_image(hbitmap: HBITMAP, require_alpha: bool) -> Result<ThumbnailImage> {
    use windows::Win32::Graphics::Gdi::{BITMAP, DeleteObject, GetObjectW, HGDIOBJ};

    let mut info = BITMAP::default();
    let read = unsafe {
        GetObjectW(
            HGDIOBJ(hbitmap.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut info as *mut BITMAP as *mut _),
        )
    };
    let result = if read == 0 {
        Err(thumbnail_error("shell image has no bitmap header"))
    } else {
        hbitmap_to_rgba(
            hbitmap,
            SIZE {
                cx: info.bmWidth,
                cy: info.bmHeight.abs(),
            },
        )
        .and_then(|mut image| {
            image.is_thumbnail = !require_alpha;
            if require_alpha {
                let pixels = image.rgba.len() / 4;
                let opaque = image.rgba.chunks_exact(4).filter(|px| px[3] == 255).count();
                /* Fully opaque: a small icon padded onto a square. Almost empty: a small
                icon centred in a frame. Neither is the large icon Explorer shows. */
                if opaque == pixels || opaque * 25 < pixels {
                    return Err(thumbnail_error("shell has no large icon for this item"));
                }
            }
            /* The shell hands back premultiplied alpha; egui wants it straight. */
            for px in image.rgba.chunks_exact_mut(4) {
                let a = px[3] as u32;
                if a > 0 && a < 255 {
                    for c in &mut px[..3] {
                        *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
            Ok(image)
        })
    };
    unsafe {
        let _ = DeleteObject(HGDIOBJ(hbitmap.0));
    }
    result
}

struct ExtractedThumbnail {
    image: ThumbnailImage,
    low_quality: bool,
}

fn get_thumbnail_with_flags(
    cache: &IThumbnailCache,
    shell_item: &IShellItem,
    flags: WTS_FLAGS,
) -> Result<ExtractedThumbnail> {
    let mut bitmap: Option<ISharedBitmap> = None;
    let mut out_flags = WTS_CACHEFLAGS::default();
    let mut thumbnail_id = WTS_THUMBNAILID::default();

    unsafe {
        cache.GetThumbnail(
            shell_item,
            THUMBNAIL_SOURCE_SIZE,
            flags,
            Some(&mut bitmap),
            Some(&mut out_flags),
            Some(&mut thumbnail_id),
        )?;
    }

    let Some(bitmap) = bitmap else {
        return Err(thumbnail_error("thumbnail bitmap missing"));
    };

    let image = shared_bitmap_to_rgba(&bitmap)?;

    let low_quality = image.size[0] < THUMBNAIL_SOURCE_SIZE as usize
        || image.size[1] < THUMBNAIL_SOURCE_SIZE as usize;

    Ok(ExtractedThumbnail { image, low_quality })
}

fn shared_bitmap_to_rgba(bitmap: &ISharedBitmap) -> Result<ThumbnailImage> {
    let size = unsafe { bitmap.GetSize()? };
    let hbitmap = unsafe { bitmap.GetSharedBitmap()? };
    hbitmap_to_rgba(hbitmap, size)
}

fn hbitmap_to_rgba(hbitmap: HBITMAP, size: SIZE) -> Result<ThumbnailImage> {
    let width = size.cx.max(0) as usize;
    let height = size.cy.max(0) as usize;
    if width == 0 || height == 0 || hbitmap.is_invalid() {
        return Err(thumbnail_error("thumbnail bitmap has invalid dimensions"));
    }

    let hdc = unsafe { CreateCompatibleDC(None) };
    if hdc.is_invalid() {
        return Err(thumbnail_error("failed to create thumbnail device context"));
    }

    let mut info = BITMAPINFO::default();
    info.bmiHeader.biSize =
        std::mem::size_of::<windows::Win32::Graphics::Gdi::BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = width as i32;
    info.bmiHeader.biHeight = -(height as i32);
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB.0;

    let mut bgra = vec![0u8; width * height * 4];
    let lines = unsafe {
        GetDIBits(
            hdc,
            hbitmap,
            0,
            height as u32,
            Some(bgra.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    };

    unsafe {
        let _ = DeleteDC(hdc);
    }

    if lines == 0 {
        return Err(thumbnail_error("failed to read thumbnail bitmap pixels"));
    }

    let mut rgba = Vec::with_capacity(bgra.len());
    let mut has_alpha = false;
    for px in bgra.chunks_exact(4) {
        has_alpha |= px[3] != 0;
        rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }

    if !has_alpha {
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 255;
        }
    }

    Ok(ThumbnailImage {
        size: [width, height],
        rgba,
        is_thumbnail: true,
    })
}

fn decode_image_fallback(path: &Path) -> Result<ThumbnailImage> {
    let image = image::open(path).map_err(|_| thumbnail_error("fallback image decode failed"))?;
    let thumb = image.thumbnail(THUMBNAIL_SOURCE_SIZE, THUMBNAIL_SOURCE_SIZE);
    let rgba = thumb.to_rgba8();
    let (width, height) = rgba.dimensions();

    Ok(ThumbnailImage {
        size: [width as usize, height as usize],
        rgba: rgba.into_raw(),
        is_thumbnail: true,
    })
}

fn thumbnail_error(message: &str) -> Error {
    Error::new(HRESULT(0x80004005u32 as i32), message)
}

#[cfg(test)]
#[path = "../../../tests/unit/thumbnails.rs"]
mod tests;
