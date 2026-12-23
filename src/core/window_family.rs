/* How the open SExplorer windows work together.

Every window is its own process, so a crash takes one window and not all of them. The first
one, the resident, never ends: closing its window hides it. While its window is in use, one
more process waits hidden, so a new window appears at once either way. A window marks itself
with a window property that says whether it waits or is in use, and a waiting window belongs
to whoever claims it first. */
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::core::indexer::DirectorySettingsSnapshot;

#[cfg(windows)]
#[path = "windows/window_family.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/window_family.rs"]
mod native;
#[allow(unused_imports)]
pub use native::*;

static REQUESTS: Mutex<Vec<Request>> = Mutex::new(Vec::new());

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewHandoff {
    /* Names the folder as well as how it is shown. */
    pub settings: DirectorySettingsSnapshot,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    pub selected: Vec<PathBuf>,
    pub search: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TabHandoff {
    pub primary: ViewHandoff,
    pub split: Option<ViewHandoff>,
}

/* Left, top, width and height of the outer window, in pixels. */
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {
    /* For a waiting window: no folders means the start folder. */
    Open(Vec<PathBuf>),
    /* For a waiting window: a tab pulled out of another window and still being dragged. */
    Float { tab: TabHandoff, bounds: Bounds },
    /* The drag ended: the floating window stays. */
    Land,
    /* The drag ended in some window's tab strip: the floating window is not needed. */
    Discard,
    /* For a window in use. */
    AddTab { tab: TabHandoff, screen_x: i32 },
    /* A waiting window that is no longer needed. */
    Retire,
    Quit,
}

pub fn take_requests() -> Vec<Request> {
    REQUESTS
        .lock()
        .map(|mut pending| std::mem::take(&mut *pending))
        .unwrap_or_default()
}

fn queue(request: Request) {
    if let Ok(mut pending) = REQUESTS.lock() {
        pending.push(request);
    }
}

pub(crate) fn encode(request: &Request) -> Option<Vec<u8>> {
    postcard::to_allocvec(request).ok()
}

pub(crate) fn decode(bytes: &[u8]) -> Option<Request> {
    postcard::from_bytes(bytes).ok()
}

#[cfg(test)]
#[path = "../../tests/unit/window_family.rs"]
mod tests;
