#[path = "../common/mod.rs"]
mod common;

use super::ThumbnailService;
use crate::core::fs::FileItem;
use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn file(path: std::path::PathBuf) -> FileItem {
    FileItem::new(
        "item".to_string(),
        path,
        false,
        false,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    )
}

#[test]
fn a_finished_thumbnail_wakes_the_window_without_any_input() {
    let ctx = egui::Context::default();
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    ctx.set_request_repaint_callback(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
    });

    let mut service = ThumbnailService::new(8);
    service.pump_completed(&ctx);
    let before = wakes.load(Ordering::SeqCst);
    service.request(&file(common::missing_path("thumbnail.png")));

    let deadline = Instant::now() + Duration::from_secs(20);
    while wakes.load(Ordering::SeqCst) == before && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(wakes.load(Ordering::SeqCst) > before);
}

#[test]
fn pictures_scrolled_out_of_view_no_longer_wait_in_line() {
    let mut service = ThumbnailService::new(8);
    /* No workers, so nothing is picked up while the test looks at the queue. */
    service.workers_started = true;
    let passed_by = file(common::missing_path("passed-by.png"));
    let on_screen = file(common::missing_path("on-screen.png"));

    service.request(&passed_by);
    service.drop_unstarted();
    service.request(&on_screen);

    let queued: Vec<_> = service
        .queue
        .take_unstarted()
        .into_iter()
        .map(|job| job.path)
        .collect();
    assert_eq!(queued, vec![on_screen.path.clone()]);

    /* Scrolling back asks for it again. */
    service.request(&passed_by);
    assert_eq!(service.queue.take_unstarted().len(), 1);
}
