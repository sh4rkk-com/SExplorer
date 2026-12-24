/* The questions, progress and messages that Windows' shell shows during file operations.
Workers ask here and wait; the main window draws whatever is asked and passes the answer
back. Without a window (tests, or a window that closed) every question is answered with the
choice that changes nothing. */

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub enum Question {
    /* A file of this name is already there. */
    Conflict { source: PathBuf, target: PathBuf },
    DeletePermanently { paths: Vec<PathBuf> },
    /* The place has no usable Recycle Bin. */
    CannotRecycle { path: PathBuf, reason: String },
    EmptyRecycleBin { count: usize },
    Failed { path: PathBuf, reason: String },
    Message { title: String, text: String },
    CloseWhileBusy,
    ChangeExtension { path: PathBuf },
    OpenWith { paths: Vec<PathBuf> },
    ShortcutTarget { dir: PathBuf },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Replace,
    Skip,
    KeepBoth,
    Yes,
    Retry,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    pub choice: Choice,
    /* Use the same answer for the rest of this operation. */
    pub for_all: bool,
}

impl Answer {
    pub const fn once(choice: Choice) -> Self {
        Self {
            choice,
            for_all: false,
        }
    }
}

struct Pending {
    question: Question,
    reply: Option<Sender<Answer>>,
}

static PENDING: Mutex<VecDeque<Pending>> = Mutex::new(VecDeque::new());
static HAS_WINDOW: AtomicBool = AtomicBool::new(false);
static RELOAD: AtomicBool = AtomicBool::new(false);
static OPERATIONS: Mutex<Vec<Arc<Operation>>> = Mutex::new(Vec::new());

pub fn set_has_window(on: bool) {
    HAS_WINDOW.store(on, Ordering::Release);
    if !on && let Ok(mut pending) = PENDING.lock() {
        pending.clear();
    }
}

pub fn ask(question: Question) -> Answer {
    let nothing = Answer::once(match question {
        Question::Conflict { .. } | Question::Failed { .. } => Choice::Skip,
        _ => Choice::Cancel,
    });
    if !HAS_WINDOW.load(Ordering::Acquire) {
        return nothing;
    }
    let (reply, answer) = channel();
    push(question, Some(reply));
    answer.recv().unwrap_or(nothing)
}

pub fn tell(title: &str, text: impl Into<String>) {
    let text = text.into();
    eprintln!("{title}: {text}");
    if HAS_WINDOW.load(Ordering::Acquire) {
        push(
            Question::Message {
                title: title.to_string(),
                text,
            },
            None,
        );
    }
}

/* For the window's own thread, which must not wait: nobody receives the answer. */
pub fn show(question: Question) {
    push(question, None);
}

pub fn ask_shortcut_target(dir: &std::path::Path) {
    show(Question::ShortcutTarget {
        dir: dir.to_path_buf(),
    });
}

fn push(question: Question, reply: Option<Sender<Answer>>) {
    if let Ok(mut pending) = PENDING.lock() {
        pending.push_back(Pending { question, reply });
    }
    crate::gui::windows::windowsoverrides::request_repaint();
}

pub fn current() -> Option<Question> {
    PENDING.lock().ok()?.front().map(|p| p.question.clone())
}

pub fn answer(answer: Answer) {
    if let Ok(mut pending) = PENDING.lock()
        && let Some(front) = pending.pop_front()
        && let Some(reply) = front.reply
    {
        let _ = reply.send(answer);
    }
}

pub fn request_reload() {
    RELOAD.store(true, Ordering::Release);
    crate::gui::windows::windowsoverrides::request_repaint();
}

pub fn take_reload() -> bool {
    RELOAD.swap(false, Ordering::AcqRel)
}

/* One running copy, move or delete, for its progress window. */
pub struct Operation {
    pub title: String,
    pub started: Instant,
    pub total_bytes: AtomicU64,
    pub done_bytes: AtomicU64,
    pub total_items: AtomicU64,
    pub done_items: AtomicU64,
    pub current: Mutex<String>,
    pub cancel: Arc<AtomicBool>,
    pub paused: AtomicBool,
}

impl Operation {
    pub fn begin(title: String, cancel: Arc<AtomicBool>) -> Arc<Self> {
        let operation = Arc::new(Self {
            title,
            started: Instant::now(),
            total_bytes: AtomicU64::new(0),
            done_bytes: AtomicU64::new(0),
            total_items: AtomicU64::new(0),
            done_items: AtomicU64::new(0),
            current: Mutex::new(String::new()),
            cancel,
            paused: AtomicBool::new(false),
        });
        if let Ok(mut list) = OPERATIONS.lock() {
            list.push(Arc::clone(&operation));
        }
        operation
    }

    pub fn end(self: &Arc<Self>) {
        if let Ok(mut list) = OPERATIONS.lock() {
            list.retain(|other| !Arc::ptr_eq(other, self));
        }
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /* False once the operation is to stop, also while it is paused. */
    pub fn wait_while_paused(&self) -> bool {
        while self.paused.load(Ordering::Relaxed) && !self.cancelled() {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        !self.cancelled()
    }

    pub fn fraction(&self) -> f32 {
        let part = |done: &AtomicU64, total: &AtomicU64| {
            let total = total.load(Ordering::Relaxed);
            (total > 0).then(|| (done.load(Ordering::Relaxed) as f64 / total as f64) as f32)
        };
        part(&self.done_bytes, &self.total_bytes)
            .or_else(|| part(&self.done_items, &self.total_items))
            .unwrap_or(0.0)
            .clamp(0.0, 1.0)
    }
}

pub fn operations() -> Vec<Arc<Operation>> {
    OPERATIONS.lock().map(|l| l.clone()).unwrap_or_default()
}
