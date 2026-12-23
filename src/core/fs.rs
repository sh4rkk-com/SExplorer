use crate::core::portable;
use chrono::{DateTime, Local, TimeZone, Utc};
use crossbeam_channel::Sender;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
#[path = "windows/fs.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/fs.rs"]
mod native;
#[allow(unused_imports)]
pub use native::*;

/* Attributes of a listed item, as Windows numbers them. */
pub const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
#[cfg(not(windows))]
pub const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
pub const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
pub const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

pub const MY_PC_PATH: &str = "::MY_PC::";
/* Explorer's Home page: Quick access and recent files, not a folder. */
pub const MY_HOME_PATH: &str = "::MY_HOME::";
pub const NETWORK_PATH: &str = "::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}";
/* The page that searches every drive; Linux only. */
#[cfg(not(windows))]
pub const EVERYTHING_PATH: &str = "::EVERYTHING::";
pub const MY_RECYCLE_BIN_PATH: &str = "::RECYCLE_BIN::";

// Watch a directory for changes to its immediate children. The watcher is
// returned to the caller and must be kept alive for notifications to arrive.
// `on_event` runs on the watcher thread for every event (used to wake the UI).
pub fn watch_directory(
    path: &Path,
    changed_tx: Sender<()>,
    on_event: impl Fn() + Send + 'static,
) -> notify::Result<RecommendedWatcher> {
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok() {
            let _ = changed_tx.try_send(());
            on_event();
        }
    })?;
    watcher.watch(path, RecursiveMode::NonRecursive)?;
    Ok(watcher)
}

// Quiet period after the last filesystem event before a rescan is allowed.
pub const WATCH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(300);
// A continuous burst still rescans at least this often.
pub const WATCH_MAX_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

// Coalesces a burst of filesystem events into one rescan. Time is injected so
// it is a pure state machine.
#[derive(Debug, Default, Clone)]
pub struct ChangeDebouncer {
    first: Option<std::time::Instant>,
    last: Option<std::time::Instant>,
}

impl ChangeDebouncer {
    pub fn record_event(&mut self, now: std::time::Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    #[cfg(test)]
    pub fn is_pending(&self) -> bool {
        self.last.is_some()
    }

    // Time until a rescan is due, or `None` when nothing is pending.
    pub fn time_until_due(&self, now: std::time::Instant) -> Option<std::time::Duration> {
        let (first, last) = (self.first?, self.last?);
        let due = (last + WATCH_DEBOUNCE).min(first + WATCH_MAX_WAIT);
        Some(due.saturating_duration_since(now))
    }

    // Returns true (and resets) when a rescan should happen now.
    pub fn take_due(&mut self, now: std::time::Instant) -> bool {
        match self.time_until_due(now) {
            Some(d) if d.is_zero() => {
                self.first = None;
                self.last = None;
                true
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateStyle {
    Iso,
    UsShort,
    Long,
}

impl Default for DateStyle {
    fn default() -> Self {
        DateStyle::UsShort
    }
}

pub fn filetime_to_string(
    filetime: i64,
    date_style: DateStyle,
    time_format_24h: bool,
) -> Option<String> {
    if filetime == 0 {
        return None;
    }

    let unix_time = (filetime / 10_000_000) - 11_644_473_600;

    if unix_time <= 0 {
        return None;
    }

    let dt_utc = Utc.timestamp_opt(unix_time, 0).single()?;
    let dt_local: DateTime<Local> = dt_utc.into();

    let date_fmt = match date_style {
        DateStyle::Iso => "%Y-%m-%d",
        DateStyle::UsShort => "%-m/%-d/%Y",
        DateStyle::Long => "%B %-d, %Y",
    };
    let time_fmt = if time_format_24h {
        "%H:%M"
    } else {
        "%-I:%M %p"
    };

    Some(
        dt_local
            .format(&format!("{date_fmt} {time_fmt}"))
            .to_string(),
    )
}

// 🚀 Async directory scan
pub fn scan_dir_async(
    path: PathBuf,
    tx: Sender<FileItem>,
    date_style: DateStyle,
    time_format_24h: bool,
) {
    thread::spawn(move || {
        if path.to_string_lossy() == MY_PC_PATH || path.to_string_lossy() == MY_HOME_PATH {
            return;
        }

        if portable::is_portable_path(&path) {
            portable::scan_portable_async(path, tx);
            return;
        }

        #[cfg(not(windows))]
        if crate::core::launch::is_virtual_path(&path) {
            if !is_everything(&path) {
                crate::core::network::list(&path, &tx);
            }
            drop(tx);
            crate::gui::windows::windowsoverrides::request_repaint();
            return;
        }

        #[cfg(not(windows))]
        let begun = std::time::Instant::now();
        let found = |item: FileItem| {
            /* A slow drive must not keep the list waiting; the rest is looked up later. */
            #[cfg(not(windows))]
            if item.is_dir && begun.elapsed() < Duration::from_millis(150) {
                crate::core::icons::learn_folder(&item.path);
            }
            let _ = tx.send(item);
        };
        list_directory(
            &path,
            date_style,
            time_format_24h,
            |_, _| true,
            found,
            || false,
        );
    });
}

#[cfg(not(windows))]
pub fn is_everything(path: &Path) -> bool {
    path == Path::new(EVERYTHING_PATH)
}

#[derive(Clone, Debug, Default)]
pub struct FileItem {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_hidden: bool,
    pub recycle_bin_pidl: Option<Vec<u8>>,
    pub file_size: Option<u64>,
    pub modified_time: Option<String>,
    pub created_time: Option<String>,
    pub deleted_time: Option<String>,
    pub modified_time_raw: Option<i64>,
    pub created_time_raw: Option<i64>,
    pub deleted_time_raw: Option<i64>,
    pub original_directory: Option<String>,

    // Optional drive info (only populated for drive roots)
    pub total_space: Option<u64>,
    pub free_space: Option<u64>,
}

impl FileItem {
    pub fn new(
        name: String,
        path: PathBuf,
        is_dir: bool,
        is_hidden: bool,
        recycle_bin_pidl: Option<Vec<u8>>,
        file_size: Option<u64>,
        modified_time: Option<String>,
        created_time: Option<String>,
        deleted_time: Option<String>,
        modified_time_raw: Option<i64>,
        created_time_raw: Option<i64>,
        deleted_time_raw: Option<i64>,
        original_directory: Option<String>,
    ) -> Self {
        Self {
            name,
            path,
            is_dir,
            is_hidden,
            recycle_bin_pidl,
            file_size,
            modified_time,
            created_time,
            deleted_time,
            modified_time_raw,
            created_time_raw,
            deleted_time_raw,
            original_directory,
            total_space: None,
            free_space: None,
        }
    }

    pub fn with_drive_info(
        name: String,
        path: PathBuf,
        is_dir: bool,
        is_hidden: bool,
        recycle_bin_pidl: Option<Vec<u8>>,
        file_size: Option<u64>,
        modified_time: Option<String>,
        created_time: Option<String>,
        deleted_time: Option<String>,
        modified_time_raw: Option<i64>,
        created_time_raw: Option<i64>,
        deleted_time_raw: Option<i64>,
        original_directory: Option<String>,
        total: u64,
        free: u64,
    ) -> Self {
        Self {
            name,
            path,
            is_dir,
            is_hidden,
            recycle_bin_pidl,
            file_size,
            modified_time,
            created_time,
            deleted_time,
            modified_time_raw,
            created_time_raw,
            deleted_time_raw,
            original_directory,
            total_space: Some(total),
            free_space: Some(free),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn debouncer_is_idle_without_events() {
        let mut d = ChangeDebouncer::default();
        let t0 = Instant::now();
        assert!(!d.is_pending());
        assert_eq!(d.time_until_due(t0), None);
        assert!(!d.take_due(t0 + Duration::from_secs(10)));
    }

    #[test]
    fn debouncer_waits_for_quiet_period_then_fires_once() {
        let mut d = ChangeDebouncer::default();
        let t0 = Instant::now();
        d.record_event(t0);
        assert!(!d.take_due(t0 + Duration::from_millis(100)));
        assert!(d.take_due(t0 + WATCH_DEBOUNCE));
        assert!(!d.is_pending());
        assert!(!d.take_due(t0 + Duration::from_secs(5)));
    }

    #[test]
    fn debouncer_burst_coalesces_into_one_rescan() {
        let mut d = ChangeDebouncer::default();
        let t0 = Instant::now();
        for i in 0..10 {
            d.record_event(t0 + Duration::from_millis(i * 100));
        }
        // Last event at +900ms; not due until 300ms after it.
        assert!(!d.take_due(t0 + Duration::from_millis(1100)));
        assert!(d.take_due(t0 + Duration::from_millis(1200)));
        assert!(!d.take_due(t0 + Duration::from_millis(1300)));
    }

    #[test]
    fn debouncer_continuous_burst_is_capped_by_max_wait() {
        let mut d = ChangeDebouncer::default();
        let t0 = Instant::now();
        for i in 0..30 {
            d.record_event(t0 + Duration::from_millis(i * 100));
        }
        assert!(d.take_due(t0 + WATCH_MAX_WAIT));
    }

    #[test]
    fn debouncer_reports_remaining_time() {
        let mut d = ChangeDebouncer::default();
        let t0 = Instant::now();
        d.record_event(t0);
        assert_eq!(
            d.time_until_due(t0 + Duration::from_millis(100)),
            Some(WATCH_DEBOUNCE - Duration::from_millis(100))
        );
    }
}
