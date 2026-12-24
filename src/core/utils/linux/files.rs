use super::*;
use crate::core::file_dialogs::{self as dialogs, Answer, Choice, Operation, Question};
use crate::core::trash;
use std::cell::Cell;
use std::ffi::{CStr, CString};
use std::fs::{self, File, Metadata};
use std::io::{Error, ErrorKind, Result, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{
    DirBuilderExt, FileExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt,
};
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

/* True for broken links too, unlike `Path::exists`. */
pub fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/* The file a shortcut leads to: a .desktop link, the kind this platform has. */
pub fn resolve_shortcut_target(path: &Path) -> Option<PathBuf> {
    if !path.extension().is_some_and(|e| e == "desktop") {
        return None;
    }
    let text = fs::read_to_string(path).ok()?;
    let entry = crate::core::desktop_entries::parse(&text)?;
    (entry.get("Type")? == "Link")
        .then(|| entry.get("URL")?.strip_prefix("file://"))
        .flatten()
        .map(trash::decode_path)
}

pub fn get_file_type_name<'a>(ext: &str, cache: &'a mut HashMap<String, String>) -> &'a str {
    cache
        .entry(ext.to_string())
        .or_insert_with(|| type_name_of(ext.trim_start_matches('.')))
}

/* The names Windows gives common types, and its "XYZ File" for the rest. */
fn type_name_of(ext: &str) -> String {
    let lower = ext.to_lowercase();
    let known = match lower.as_str() {
        "" => "File",
        "txt" | "log" => "Text Document",
        "zip" => "Compressed (zipped) Folder",
        "exe" => "Application",
        "dll" => "Application extension",
        "lnk" | "desktop" => "Shortcut",
        "sh" => "Shell Script",
        "py" => "Python File",
        "rs" => "Rust Source File",
        "appimage" => "AppImage Application",
        "deb" => "Debian Package",
        "ttf" => "TrueType font file",
        "otf" => "OpenType font file",
        "html" | "htm" => "HTML Document",
        "xml" => "XML Document",
        "pdf" => "PDF Document",
        "doc" | "docx" => "Word Document",
        "xls" | "xlsx" => "Excel Worksheet",
        "ppt" | "pptx" => "PowerPoint Presentation",
        "odt" => "OpenDocument Text",
        "ods" => "OpenDocument Spreadsheet",
        "ini" | "conf" | "cfg" => "Configuration settings",
        "iso" => "Disc Image File",
        _ => return format!("{} File", ext.to_uppercase()),
    };
    known.to_string()
}

pub(super) fn read_picture_dimensions(path: &Path) -> Option<String> {
    let (width, height) = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()?;
    Some(format!("{width} x {height}"))
}

/* Three digits, the rest cut off and not rounded, as Explorer writes sizes. */
pub fn format_size(size: u64) -> String {
    if size == 1 {
        return "1 byte".to_string();
    }
    if size < 1024 {
        return format!("{size} bytes");
    }
    const UNITS: [&str; 6] = ["KB", "MB", "GB", "TB", "PB", "EB"];
    let mut value = size as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    let decimals = match value {
        v if v >= 100.0 => 0,
        v if v >= 10.0 => 1,
        _ => 2,
    };
    let scale = 10f64.powi(decimals);
    let cut = (value * scale).floor() / scale;
    format!("{cut:.*} {}", decimals as usize, UNITS[unit])
}

pub fn folder_type_name() -> &'static str {
    "File folder"
}

fn c_path(path: &Path) -> Result<CString> {
    CString::new(path.as_os_str().as_bytes()).map_err(Error::other)
}

/* Renames without ever replacing something that is already there. */
pub fn rename_new(from: &Path, to: &Path) -> Result<()> {
    match rename_once(from, to) {
        /* A folder the user may not write to cannot change places, although it is theirs. */
        Err(err) if err.raw_os_error() == Some(libc::EACCES) => {
            let meta = fs::symlink_metadata(from)?;
            if !meta.is_dir() || meta.mode() & 0o200 != 0 || from.parent() == to.parent() {
                return Err(err);
            }
            let mode = fs::Permissions::from_mode;
            fs::set_permissions(from, mode(meta.mode() | 0o200)).map_err(|_| err)?;
            let result = rename_once(from, to);
            let place = if result.is_ok() { to } else { from };
            let _ = fs::set_permissions(place, mode(meta.mode()));
            result
        }
        result => result,
    }
}

fn rename_once(from: &Path, to: &Path) -> Result<()> {
    let (c_from, c_to) = (c_path(from)?, c_path(to)?);
    let done = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            c_from.as_ptr(),
            libc::AT_FDCWD,
            c_to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if done == 0 {
        return Ok(());
    }
    let err = Error::last_os_error();
    /* Some file systems (NTFS, network shares) cannot do this in one step. */
    if !matches!(
        err.raw_os_error(),
        Some(libc::EINVAL | libc::ENOSYS | libc::ENOTSUP)
    ) {
        return Err(err);
    }
    if exists(to) {
        return Err(ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

/* A new name in the same folder. On a drive that ignores case, "a" may become "A". */
pub fn rename_item(source: &Path, new_name: &str) -> Result<()> {
    rename_beside(source, &source.with_file_name(new_name))
}

pub fn rename_beside(source: &Path, target: &Path) -> Result<()> {
    let result = match rename_new(source, target) {
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {
            let lower = |path: &Path| {
                let name = path.file_name().unwrap_or_default();
                name.to_string_lossy().to_lowercase()
            };
            if lower(source) == lower(target)
                && identity(source).is_some()
                && identity(source) == identity(target)
                && fs::symlink_metadata(source).is_ok_and(|m| m.is_dir() || m.nlink() == 1)
            {
                fs::rename(source, target)
            } else {
                Err(err)
            }
        }
        result => result,
    };
    result.map_err(|err| explain_name(err, target))
}

/* Which file this is, a link counting as itself. */
fn identity(path: &Path) -> Option<(u64, u64)> {
    fs::symlink_metadata(path).map(|m| (m.dev(), m.ino())).ok()
}

type Ask<'a> = &'a dyn Fn(Question) -> Answer;

/* One copy, move or delete with everything it asks for along the way. What it did is kept
for Undo. `finish` belongs to it: only that takes away what was moved to another drive. */
pub struct Engine<'a> {
    pub operation: &'a Operation,
    pub ask: Ask<'a>,
    pub report: &'a dyn Fn(),
    pub conflict_answer: Option<Choice>,
    pub failure_answer: Option<Choice>,
    pub recycle_answer: Option<Choice>,
    pub failures: Vec<String>,
    /* New items, only the topmost of a folder that is new as a whole. */
    pub created: Vec<PathBuf>,
    /* (from, to), likewise. */
    pub moved: Vec<(PathBuf, PathBuf)>,
    pub recycled: Vec<PathBuf>,
    leaving: Vec<Leaving>,
    /* The first copy of a file that has several names, by its identity. */
    linked: HashMap<(u64, u64), PathBuf>,
    /* Drives written to, by device, and whether they can be pulled out. */
    drives: HashMap<u64, (File, bool)>,
    mounted: Option<Vec<PathBuf>>,
    /* Thousands of small files a second need not wake the window as often. */
    pub report_pause: Duration,
    last_report: Cell<Option<Instant>>,
}

/* Something whose copy on another drive is complete. It goes only once that copy is stored,
and only if nobody has changed it in the meantime. */
struct Leaving {
    path: PathBuf,
    meta: Metadata,
}

/* What became of one item. */
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    /* Left where it was, whole or in part. */
    Kept,
}

fn cancelled_error() -> Error {
    Error::from_raw_os_error(libc::ECANCELED)
}

pub fn is_cancel(err: &Error) -> bool {
    err.raw_os_error() == Some(libc::ECANCELED)
}

impl<'a> Engine<'a> {
    pub fn new(operation: &'a Operation, ask: Ask<'a>, report: &'a dyn Fn()) -> Self {
        Self {
            operation,
            ask,
            report,
            conflict_answer: None,
            failure_answer: None,
            recycle_answer: None,
            failures: Vec::new(),
            created: Vec::new(),
            moved: Vec::new(),
            recycled: Vec::new(),
            leaving: Vec::new(),
            linked: HashMap::new(),
            drives: HashMap::new(),
            mounted: None,
            report_pause: Duration::from_millis(30),
            last_report: Cell::new(None),
        }
    }

    fn check(&self) -> Result<()> {
        if self.operation.wait_while_paused() {
            Ok(())
        } else {
            Err(cancelled_error())
        }
    }

    fn progressed(&self) {
        let due = |at: Instant| at.elapsed() >= self.report_pause;
        if self.last_report.get().is_none_or(due) {
            self.last_report.set(Some(Instant::now()));
            (self.report)();
        }
    }

    fn begin_item(&self, path: &Path) -> Result<()> {
        if let Ok(mut current) = self.operation.current.lock() {
            *current = path.to_string_lossy().into_owned();
        }
        self.progressed();
        self.check()
    }

    fn end_item(&self) {
        self.operation.done_items.fetch_add(1, Ordering::Relaxed);
        self.progressed();
    }

    /* Counts what lies ahead, for the progress bar. What moves within a drive is one step
    each, however much is in it. */
    pub fn measure(&self, sources: &[PathBuf], moves_to: Option<&Path>) -> Result<()> {
        let device = moves_to
            .and_then(|dir| fs::metadata(dir).ok())
            .map(|m| m.dev());
        let mut stack = sources.to_vec();
        while let Some(path) = stack.pop() {
            self.check()?;
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            self.operation.total_items.fetch_add(1, Ordering::Relaxed);
            if device == Some(meta.dev()) {
                continue;
            }
            if meta.is_dir() {
                if let Ok(entries) = fs::read_dir(&path) {
                    stack.extend(entries.flatten().map(|entry| entry.path()));
                }
            } else if meta.is_file() {
                self.operation
                    .total_bytes
                    .fetch_add(meta.len(), Ordering::Relaxed);
            }
        }
        Ok(())
    }

    /* Runs one step, asking what to do when it fails. */
    fn attempt(
        &mut self,
        path: &Path,
        mut step: impl FnMut(&mut Self) -> Result<Outcome>,
    ) -> Result<Outcome> {
        loop {
            let err = match step(self) {
                Ok(outcome) => return Ok(outcome),
                Err(err) if is_cancel(&err) => return Err(err),
                Err(err) => err,
            };
            let choice = match self.failure_answer {
                Some(choice) => {
                    self.failures
                        .push(format!("{}: {}", path.display(), plain_reason(&err)));
                    choice
                }
                None => {
                    let answer = (self.ask)(Question::Failed {
                        path: path.to_path_buf(),
                        reason: plain_reason(&err),
                    });
                    if answer.for_all && answer.choice != Choice::Retry {
                        self.failure_answer = Some(answer.choice);
                    }
                    answer.choice
                }
            };
            match choice {
                Choice::Retry => {}
                Choice::Cancel => return Err(cancelled_error()),
                _ => return Ok(Outcome::Kept),
            }
        }
    }

    fn conflict(&mut self, source: &Path, target: &Path) -> Result<Choice> {
        if let Some(choice) = self.conflict_answer {
            return Ok(choice);
        }
        let answer = (self.ask)(Question::Conflict {
            source: source.to_path_buf(),
            target: target.to_path_buf(),
        });
        if answer.choice == Choice::Cancel {
            return Err(cancelled_error());
        }
        if answer.for_all {
            self.conflict_answer = Some(answer.choice);
        }
        Ok(answer.choice)
    }

    pub fn copy_into(&mut self, source: &Path, dir: &Path) -> Result<Outcome> {
        let target = if lies_in(source, dir) {
            copy_name_in(dir, source)
        } else {
            dir.join(name_to_give(source)?)
        };
        self.attempt(source, |engine| {
            guard_inside(source, dir)?;
            engine.copy(source, &target, false)
        })
    }

    pub fn move_into(&mut self, source: &Path, dir: &Path) -> Result<Outcome> {
        if lies_in(source, dir) {
            return Ok(Outcome::Kept);
        }
        let target = dir.join(name_to_give(source)?);
        self.move_to(source, &target)
    }

    pub fn move_to(&mut self, source: &Path, target: &Path) -> Result<Outcome> {
        self.attempt(source, |engine| {
            guard_inside(source, target.parent().unwrap_or(target))?;
            engine.relocate(source, target)
        })
    }

    fn relocate(&mut self, source: &Path, target: &Path) -> Result<Outcome> {
        self.begin_item(source)?;
        match rename_new(source, target) {
            Ok(()) => {
                self.moved
                    .push((source.to_path_buf(), target.to_path_buf()));
                trash::forget(source);
                self.end_item();
                Ok(Outcome::Done)
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                self.relocate_onto(source, target)
            }
            Err(err) if err.raw_os_error() == Some(libc::EXDEV) => {
                may_leave(source)?;
                self.copy(source, target, true)
            }
            Err(err) => Err(explain_name(err, target)),
        }
    }

    fn relocate_onto(&mut self, source: &Path, target: &Path) -> Result<Outcome> {
        if is_real_dir(source)? && target.is_dir() {
            guard_inside(source, target)?;
            let mut outcome = Outcome::Done;
            for from in children(source)? {
                let to = target.join(file_name(&from)?);
                if self.attempt(&from, |engine| engine.relocate(&from, &to))? == Outcome::Kept {
                    outcome = Outcome::Kept;
                }
            }
            if outcome == Outcome::Done {
                fs::remove_dir(source)?;
                trash::forget(source);
            }
            self.end_item();
            return Ok(outcome);
        }
        match self.conflict(source, target)? {
            Choice::Replace => {
                refuse_other_kind(source, target)?;
                match fs::rename(source, target) {
                    Err(err) if err.raw_os_error() == Some(libc::EXDEV) => {
                        may_leave(source)?;
                        let meta = fs::symlink_metadata(source)?;
                        self.copy_file_over(source, target, &meta, true)?;
                        self.leave(source, target, &meta);
                    }
                    result => {
                        result?;
                        self.moved
                            .push((source.to_path_buf(), target.to_path_buf()));
                        trash::forget(source);
                    }
                }
                self.end_item();
                Ok(Outcome::Done)
            }
            Choice::KeepBoth => {
                let free = numbered_name(target);
                self.relocate(source, &free)
            }
            _ => Ok(Outcome::Kept),
        }
    }

    /* Copies a file or a whole folder; with `moves` the source goes in the end, which is
    how a move to another drive works. */
    fn copy(&mut self, source: &Path, target: &Path, moves: bool) -> Result<Outcome> {
        self.begin_item(source)?;
        let meta = fs::symlink_metadata(source)?;
        if meta.is_dir() {
            return self.copy_dir(source, target, &meta, moves);
        }
        if exists(target) {
            match self.conflict(source, target)? {
                Choice::Replace => {
                    refuse_other_kind(source, target)?;
                    self.copy_file_over(source, target, &meta, moves)?;
                }
                Choice::KeepBoth => {
                    let free = numbered_name(target);
                    return self.copy(source, &free, moves);
                }
                _ => {
                    self.pass_over(&meta);
                    return Ok(Outcome::Kept);
                }
            }
        } else {
            self.copy_new(source, target, &meta, moves)?;
            if !moves {
                self.created.push(target.to_path_buf());
            }
        }
        if moves {
            self.leave(source, target, &meta);
        }
        self.end_item();
        Ok(Outcome::Done)
    }

    fn leave(&mut self, source: &Path, target: &Path, meta: &Metadata) {
        self.moved
            .push((source.to_path_buf(), target.to_path_buf()));
        self.leaving.push(Leaving {
            path: source.to_path_buf(),
            meta: meta.clone(),
        });
    }

    /* The progress bar must not wait for what the user chose to skip. */
    fn pass_over(&self, meta: &Metadata) {
        if meta.is_file() {
            let total = &self.operation.total_bytes;
            let left = total.load(Ordering::Relaxed).saturating_sub(meta.len());
            total.store(left, Ordering::Relaxed);
        }
        self.end_item();
    }

    fn copy_dir(
        &mut self,
        source: &Path,
        target: &Path,
        meta: &Metadata,
        moves: bool,
    ) -> Result<Outcome> {
        let entries = children(source)?;
        /* Nobody else sees into it before it has the permissions of the original. */
        let created = match fs::DirBuilder::new().mode(0o700).create(target) {
            Ok(()) => true,
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                if !target.is_dir() {
                    return Err(Error::other(OTHER_KIND));
                }
                guard_inside(source, target)?;
                false
            }
            Err(err) => return Err(explain_name(err, target)),
        };
        let (created_before, moved_before) = (self.created.len(), self.moved.len());
        if created && !moves {
            self.created.push(target.to_path_buf());
        }
        let result = self.copy_children(&entries, target, moves);
        if created {
            keep_attributes(source, target, meta, moves);
            self.created.truncate(created_before + usize::from(!moves));
        }
        let outcome = result?;
        if moves && outcome == Outcome::Done {
            if created {
                self.moved.truncate(moved_before);
                self.moved
                    .push((source.to_path_buf(), target.to_path_buf()));
            }
            self.leaving.push(Leaving {
                path: source.to_path_buf(),
                meta: meta.clone(),
            });
        }
        self.end_item();
        Ok(outcome)
    }

    fn copy_children(
        &mut self,
        entries: &[PathBuf],
        target: &Path,
        moves: bool,
    ) -> Result<Outcome> {
        self.note_drive(target);
        let mut outcome = Outcome::Done;
        for from in entries {
            let to = target.join(file_name(from)?);
            if self.attempt(from, |engine| engine.copy(from, &to, moves))? == Outcome::Kept {
                outcome = Outcome::Kept;
            }
        }
        Ok(outcome)
    }

    /* Under a name of its own until it is complete, so that a crash or a full drive never
    leaves half a file that looks like a whole one. */
    fn copy_new(
        &mut self,
        source: &Path,
        target: &Path,
        meta: &Metadata,
        moves: bool,
    ) -> Result<()> {
        let part = self.copy_beside(source, target, meta, moves)?;
        rename_new(&part, target).map_err(|err| {
            let _ = fs::remove_file(&part);
            explain_name(err, target)
        })?;
        self.remember_link(target, meta, moves);
        Ok(())
    }

    /* The old file stays until its replacement is complete. */
    fn copy_file_over(
        &mut self,
        source: &Path,
        target: &Path,
        meta: &Metadata,
        moves: bool,
    ) -> Result<()> {
        let part = self.copy_beside(source, target, meta, moves)?;
        fs::rename(&part, target).inspect_err(|_| {
            let _ = fs::remove_file(&part);
        })?;
        self.remember_link(target, meta, moves);
        Ok(())
    }

    fn remember_link(&mut self, target: &Path, meta: &Metadata, moves: bool) {
        if moves && meta.nlink() > 1 {
            self.linked
                .insert((meta.dev(), meta.ino()), target.to_path_buf());
        }
    }

    fn copy_beside(
        &mut self,
        source: &Path,
        target: &Path,
        meta: &Metadata,
        moves: bool,
    ) -> Result<PathBuf> {
        let kind = meta.file_type();
        if kind.is_fifo() || kind.is_socket() || kind.is_block_device() || kind.is_char_device() {
            return Err(Error::other("This is a device or pipe, not a file."));
        }
        let dir = target.parent().unwrap_or(Path::new("/"));
        self.note_drive(dir);
        refuse_too_large(dir, meta.len())?;
        loop {
            let part = unused_part_name(dir);
            let done_before = self.operation.done_bytes.load(Ordering::Relaxed);
            /* Two names of one file stay two names of one file. */
            let twin = self.linked.get(&(meta.dev(), meta.ino()));
            let made = if twin.is_some_and(|twin| moves && fs::hard_link(twin, &part).is_ok()) {
                self.operation
                    .done_bytes
                    .fetch_add(meta.len(), Ordering::Relaxed);
                return Ok(part);
            } else if kind.is_symlink() {
                fs::read_link(source).and_then(|to| std::os::unix::fs::symlink(to, &part))
            } else {
                self.copy_bytes(source, &part, meta)
            };
            match made {
                Ok(()) => {
                    keep_attributes(source, &part, meta, moves);
                    return Ok(part);
                }
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                Err(err) => {
                    self.operation
                        .done_bytes
                        .store(done_before, Ordering::Relaxed);
                    return Err(err);
                }
            }
        }
    }

    fn copy_bytes(&self, source: &Path, part: &Path, meta: &Metadata) -> Result<()> {
        let from = File::open(source)?;
        let to = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(part)?;
        let unplugs = self
            .drives
            .get(&to.metadata()?.dev())
            .is_some_and(|(_, unplugs)| *unplugs);
        let pump = Pump {
            engine: self,
            from: &from,
            to: &to,
            unplugs,
        };
        let result = pump.run(meta);
        if result.is_err() {
            let _ = fs::remove_file(part);
        }
        result
    }

    fn note_drive(&mut self, dir: &Path) {
        if let Ok(meta) = fs::metadata(dir)
            && !self.drives.contains_key(&meta.dev())
            && let Ok(dir) = File::open(dir)
        {
            self.drives
                .insert(meta.dev(), (dir, can_be_unplugged(meta.dev())));
        }
    }

    /* Waits until copies are really stored, then takes away what was moved to another
    drive. Nothing is lost if a stick is pulled out or the power fails before that. After a
    cancelled move this completes the files that had already arrived. */
    pub fn finish(&mut self) -> Result<()> {
        let leaving = std::mem::take(&mut self.leaving);
        for (dir, unplugs) in self.drives.values() {
            if (*unplugs || !leaving.is_empty()) && unsafe { libc::syncfs(dir.as_raw_fd()) } != 0 {
                return Err(Error::last_os_error());
            }
        }
        for item in leaving {
            self.attempt(&item.path, |_| {
                let gone = match take_away(&item) {
                    Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
                    result => result,
                };
                gone.map(|()| Outcome::Done)
            })?;
            trash::forget(&item.path);
        }
        Ok(())
    }

    pub fn recycle(&mut self, path: &Path) -> Result<Outcome> {
        self.attempt(path, |engine| {
            engine.begin_item(path)?;
            let err = match trash::recycle(path) {
                Ok(_) => {
                    engine.recycled.push(path.to_path_buf());
                    engine.end_item();
                    return Ok(Outcome::Done);
                }
                Err(err) if err.kind() == ErrorKind::NotFound => return Err(err),
                Err(err) => err,
            };
            /* What may not be removed at all is no question of the Recycle Bin. */
            may_leave(path)?;
            engine.refuse_mounted(path)?;
            let choice = match engine.recycle_answer {
                Some(choice) => choice,
                None => {
                    let answer = (engine.ask)(Question::CannotRecycle {
                        path: path.to_path_buf(),
                        reason: plain_reason(&err),
                    });
                    if answer.for_all {
                        engine.recycle_answer = Some(answer.choice);
                    }
                    answer.choice
                }
            };
            match choice {
                Choice::Yes => engine.remove(path),
                Choice::Skip => Ok(Outcome::Kept),
                _ => Err(cancelled_error()),
            }
        })
    }

    /* Back to where it was deleted. */
    pub fn restore(&mut self, item: &trash::TrashedItem) -> Result<Outcome> {
        let target = &item.original;
        self.attempt(&item.stored, |engine| {
            if !target.is_absolute() {
                return Err(Error::other(
                    "The Recycle Bin has no record of where this item came from.",
                ));
            }
            fs::create_dir_all(target.parent().unwrap_or(target))?;
            engine.relocate(&item.stored, target)
        })
    }

    pub fn delete(&mut self, path: &Path) -> Result<Outcome> {
        let outcome = self.attempt(path, |engine| engine.remove(path))?;
        trash::forget(path);
        Ok(outcome)
    }

    fn remove(&mut self, path: &Path) -> Result<Outcome> {
        self.begin_item(path)?;
        let mut outcome = Outcome::Done;
        if is_real_dir(path)? {
            self.refuse_mounted(path)?;
            make_writable(path);
            for entry in children(path)? {
                let removed = self.attempt(&entry, |engine| match engine.remove(&entry) {
                    /* Somebody else was faster. */
                    Err(err) if err.kind() == ErrorKind::NotFound => Ok(Outcome::Done),
                    result => result,
                })?;
                if removed == Outcome::Kept {
                    outcome = Outcome::Kept;
                }
            }
            if outcome == Outcome::Done {
                fs::remove_dir(path)?;
            }
        } else {
            fs::remove_file(path)?;
        }
        self.end_item();
        Ok(outcome)
    }

    /* Deleting a folder must not empty a drive that happens to be mounted in it. */
    fn refuse_mounted(&mut self, path: &Path) -> Result<()> {
        let mounted = self.mounted.get_or_insert_with(|| {
            let mounts = crate::core::drives::mounts();
            mounts.into_iter().map(|mount| mount.path).collect()
        });
        let named_alike = mounted
            .iter()
            .any(|mount| mount.file_name() == path.file_name());
        if named_alike && mounted.contains(&fs::canonicalize(path)?) && is_real_dir(path)? {
            return Err(Error::other(
                "A drive is mounted here. Eject it before you delete the folder.",
            ));
        }
        Ok(())
    }
}

const OTHER_KIND: &str = "A file and a folder of the same name cannot replace each other.";

/* The way of a file's contents to another file. */
struct Pump<'a, 'b> {
    engine: &'a Engine<'b>,
    from: &'a File,
    to: &'a File,
    /* Written straight away, so that the progress shown is that of the drive. */
    unplugs: bool,
}

impl Pump<'_, '_> {
    const STEP: u64 = 8 << 20;

    fn run(&self, meta: &Metadata) -> Result<()> {
        let (from, to) = (self.from.as_raw_fd(), self.to.as_raw_fd());
        /* File systems that can share the contents have the copy at once. */
        if unsafe { libc::ioctl(to, libc::FICLONE, from) } == 0 {
            self.count(meta.len());
            return Ok(());
        }
        let end = if meta.blocks() * 512 < meta.len() {
            self.data_only(meta.len())?
        } else {
            0
        };
        self.range(end, u64::MAX)
    }

    fn count(&self, bytes: u64) {
        let done = &self.engine.operation.done_bytes;
        done.fetch_add(bytes, Ordering::Relaxed);
        self.engine.progressed();
    }

    /* Leaves the holes out. Returns how far it came; the rest is read as usual. */
    fn data_only(&self, length: u64) -> Result<u64> {
        let seek = |at: u64, what| {
            let found = unsafe { libc::lseek64(self.from.as_raw_fd(), at as i64, what) };
            u64::try_from(found).map_err(|_| Error::last_os_error())
        };
        let mut at = 0;
        while at < length {
            self.engine.check()?;
            let data = match seek(at, libc::SEEK_DATA) {
                Ok(data) => data.min(length),
                Err(err) if err.raw_os_error() == Some(libc::ENXIO) => length,
                Err(_) => return Ok(at),
            };
            self.count(data - at);
            self.to.set_len(data)?;
            at = data;
            if data < length {
                let hole = seek(data, libc::SEEK_HOLE)?.min(length);
                self.range(data, hole)?;
                at = hole;
            }
        }
        Ok(at)
    }

    /* Copies from `at` to `end`, or to the end of the file. */
    fn range(&self, mut at: u64, end: u64) -> Result<()> {
        let mut in_kernel = true;
        let mut buffer = Vec::new();
        while at < end {
            self.engine.check()?;
            let wanted = Self::STEP.min(end - at);
            let count = if in_kernel {
                let (mut read_at, mut write_at) = (at as i64, at as i64);
                let moved = unsafe {
                    libc::copy_file_range(
                        self.from.as_raw_fd(),
                        &mut read_at,
                        self.to.as_raw_fd(),
                        &mut write_at,
                        wanted as usize,
                        0,
                    )
                };
                /* Not every pair of drives can; reading and writing goes on from here. An
                empty answer is checked by reading, too: some files only claim to be empty. */
                if moved <= 0 {
                    in_kernel = false;
                    buffer.resize(1 << 20, 0);
                    continue;
                }
                moved as u64
            } else {
                let room = buffer.len().min(wanted as usize);
                match self.from.read_at(&mut buffer[..room], at) {
                    Ok(0) => return Ok(()),
                    Ok(count) => {
                        self.to.write_all_at(&buffer[..count], at)?;
                        count as u64
                    }
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    Err(err) => return Err(err),
                }
            };
            if self.unplugs {
                self.write_through(at, count)?;
            }
            at += count;
            self.count(count);
        }
        Ok(())
    }

    fn write_through(&self, at: u64, count: u64) -> Result<()> {
        let flags = libc::SYNC_FILE_RANGE_WAIT_BEFORE
            | libc::SYNC_FILE_RANGE_WRITE
            | libc::SYNC_FILE_RANGE_WAIT_AFTER;
        let done =
            unsafe { libc::sync_file_range(self.to.as_raw_fd(), at as i64, count as i64, flags) };
        /* A drive that cannot do this is waited for at the end all the same. */
        let err = Error::last_os_error();
        if done != 0 && matches!(err.raw_os_error(), Some(libc::EIO | libc::ENOSPC)) {
            return Err(err);
        }
        Ok(())
    }
}

fn file_name(path: &Path) -> Result<&OsStr> {
    path.file_name()
        .ok_or_else(|| Error::other("This place has no name."))
}

/* What comes out of the Recycle Bin gets the name back that it had before. */
fn name_to_give(source: &Path) -> Result<OsString> {
    match trash::original_name(source) {
        Some(name) => Ok(name),
        None => file_name(source).map(OsStr::to_os_string),
    }
}

fn is_real_dir(path: &Path) -> Result<bool> {
    Ok(fs::symlink_metadata(path)?.is_dir())
}

/* All at once: a folder must not change while its list is being read. */
fn children(dir: &Path) -> Result<Vec<PathBuf>> {
    fs::read_dir(dir)?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect()
}

fn real_path(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/* Also when the folder is reached by another way than the item. */
fn lies_in(source: &Path, dir: &Path) -> bool {
    source
        .parent()
        .is_some_and(|parent| same_path(&real_path(parent), &real_path(dir)))
}

fn guard_inside(source: &Path, dir: &Path) -> Result<()> {
    if is_real_dir(source)? && real_path(dir).starts_with(real_path(source)) {
        return Err(Error::other(
            "The destination folder is the source folder or lies inside of it.",
        ));
    }
    Ok(())
}

fn refuse_other_kind(source: &Path, target: &Path) -> Result<()> {
    if is_real_dir(source)? != is_real_dir(target)? {
        return Err(Error::other(OTHER_KIND));
    }
    let id = |path: &Path| fs::metadata(path).map(|m| (m.dev(), m.ino())).ok();
    if id(source).is_some() && id(source) == id(target) {
        return Err(Error::other("Both are the same file."));
    }
    Ok(())
}

/* Whether the folder an item lies in lets go of it: known before gigabytes are copied. */
fn may_leave(source: &Path) -> Result<()> {
    let dir = source.parent().unwrap_or(source);
    let writable = unsafe { libc::access(c_path(dir)?.as_ptr(), libc::W_OK | libc::X_OK) };
    if writable != 0 {
        return Err(Error::last_os_error());
    }
    let (folder, item) = (fs::metadata(dir)?, fs::symlink_metadata(source)?);
    let me = unsafe { libc::geteuid() };
    if folder.mode() & 0o1000 != 0 && ![0, folder.uid(), item.uid()].contains(&me) && me != 0 {
        return Err(Error::from_raw_os_error(libc::EPERM));
    }
    Ok(())
}

/* A folder without write permission still belongs to the user. */
fn make_writable(dir: &Path) {
    if let Ok(meta) = fs::metadata(dir)
        && meta.mode() & 0o700 != 0o700
    {
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(meta.mode() | 0o700));
    }
}

fn take_away(item: &Leaving) -> Result<()> {
    let now = fs::symlink_metadata(&item.path)?;
    if item.meta.is_dir() {
        return match fs::remove_dir(&item.path) {
            /* Something was kept in it, or has arrived since. */
            Err(err) if err.kind() == ErrorKind::DirectoryNotEmpty => Ok(()),
            result => result,
        };
    }
    let state = |m: &Metadata| (m.dev(), m.ino(), m.len(), m.mtime(), m.mtime_nsec());
    if state(&now) != state(&item.meta) {
        return Err(Error::other(
            "It was changed while it was being moved, so the original stays.",
        ));
    }
    fs::remove_file(&item.path).or_else(|err| {
        if err.kind() == ErrorKind::PermissionDenied
            && let Some(dir) = item.path.parent()
        {
            make_writable(dir);
            return fs::remove_file(&item.path);
        }
        Err(err)
    })
}

fn unused_part_name(dir: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    loop {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let part = dir.join(format!(".sexplorer-{}-{number}.part", std::process::id()));
        if !exists(&part) {
            return part;
        }
    }
}

const FAT: i64 = 0x4d44;
const EXFAT: i64 = 0x2011_bab0;
const NTFS: [i64; 2] = [0x5346_544e, 0x7366_746e];

fn file_system_at(path: &Path) -> Option<i64> {
    let path = c_path(path).ok()?;
    let mut found = std::mem::MaybeUninit::<libc::statfs>::zeroed();
    (unsafe { libc::statfs(path.as_ptr(), found.as_mut_ptr()) } == 0)
        .then(|| unsafe { found.assume_init() }.f_type)
}

/* Before four gigabytes have been written in vain. */
fn refuse_too_large(dir: &Path, length: u64) -> Result<()> {
    if length >= 4 << 30 && file_system_at(dir) == Some(FAT) {
        return Err(Error::from_raw_os_error(libc::EFBIG));
    }
    Ok(())
}

/* Sticks and cards for Windows take fewer names than Linux does, and only say "invalid". */
fn explain_name(err: Error, target: &Path) -> Error {
    if err.raw_os_error() != Some(libc::EINVAL) {
        return err;
    }
    let dir = target.parent().unwrap_or(target);
    let from_windows = file_system_at(dir)
        .is_some_and(|kind| [FAT, EXFAT].contains(&kind) || NTFS.contains(&kind));
    let name = target.file_name().unwrap_or_default().as_bytes();
    if from_windows || name.iter().any(|byte| b"<>:\"|?*\\".contains(byte)) {
        return Error::other("The drive does not allow this name, for instance : or ? in it.");
    }
    err
}

/* USB drives and memory cards, by where the kernel has them. */
fn can_be_unplugged(device: u64) -> bool {
    let link = format!(
        "/sys/dev/block/{}:{}",
        libc::major(device),
        libc::minor(device)
    );
    fs::canonicalize(link).is_ok_and(|place| {
        let place = place.to_string_lossy();
        place.contains("/usb") || place.contains("/mmc_host/")
    })
}

/* "name (2).ext", the name Explorer gives when both are kept. */
pub fn numbered_name(target: &Path) -> PathBuf {
    let name = target.file_name().unwrap_or_default();
    let is_dir = target.is_dir();
    let numbered = |number| suffixed(name, is_dir, &format!(" ({number})"), LONGEST_NAME);
    (2u32..)
        .map(|number| target.with_file_name(numbered(number)))
        .find(|candidate| !exists(candidate))
        .unwrap_or_else(|| target.to_path_buf())
}

/* Extended attributes, dates and permissions, as far as the drive can store them. A moved
item also keeps its owner. */
fn keep_attributes(source: &Path, target: &Path, meta: &Metadata, moves: bool) {
    let (Ok(c_source), Ok(c_target)) = (c_path(source), c_path(target)) else {
        return;
    };
    let is_link = meta.file_type().is_symlink();
    if !is_link {
        copy_extended_attributes(&c_source, &c_target);
    }
    let Ok(new) = fs::symlink_metadata(target) else {
        return;
    };
    let mut same_owner = (new.uid(), new.gid()) == (meta.uid(), meta.gid());
    if moves && !same_owner {
        let owned = |uid, gid| unsafe { libc::lchown(c_target.as_ptr(), uid, gid) == 0 };
        same_owner = owned(meta.uid(), meta.gid());
        if !same_owner {
            let _ = owned(u32::MAX, meta.gid());
        }
    }
    if !is_link {
        /* A folder's own group rule comes from where it now lies, as with any new folder. */
        let mode = if moves && same_owner {
            meta.mode() & 0o7777
        } else {
            meta.mode() & 0o777 | new.mode() & 0o2000
        };
        let _ = fs::set_permissions(target, fs::Permissions::from_mode(mode));
    }
    let times = [
        libc::timespec {
            tv_sec: meta.atime(),
            tv_nsec: meta.atime_nsec(),
        },
        libc::timespec {
            tv_sec: meta.mtime(),
            tv_nsec: meta.mtime_nsec(),
        },
    ];
    let flags = libc::AT_SYMLINK_NOFOLLOW;
    unsafe { libc::utimensat(libc::AT_FDCWD, c_target.as_ptr(), times.as_ptr(), flags) };
}

fn copy_extended_attributes(source: &CString, target: &CString) {
    let length = unsafe { libc::llistxattr(source.as_ptr(), std::ptr::null_mut(), 0) };
    let mut names = vec![0u8; usize::try_from(length).unwrap_or(0)];
    let length =
        unsafe { libc::llistxattr(source.as_ptr(), names.as_mut_ptr().cast(), names.len()) };
    names.truncate(usize::try_from(length).unwrap_or(0));
    for name in names.split_inclusive(|byte| *byte == 0) {
        let Ok(name) = CStr::from_bytes_with_nul(name) else {
            continue;
        };
        let (from, to, name) = (source.as_ptr(), target.as_ptr(), name.as_ptr());
        unsafe {
            let length = libc::lgetxattr(from, name, std::ptr::null_mut(), 0);
            let mut value = vec![0u8; usize::try_from(length).unwrap_or(0)];
            let length = libc::lgetxattr(from, name, value.as_mut_ptr().cast(), value.len());
            if let Ok(length) = usize::try_from(length) {
                libc::lsetxattr(to, name, value.as_ptr().cast(), length, 0);
            }
        }
    }
}

pub fn plain_reason(err: &Error) -> String {
    match err.raw_os_error() {
        Some(libc::EACCES | libc::EPERM) => "You don't have permission to do this.".into(),
        Some(libc::ENOSPC | libc::EDQUOT) => "There is not enough space on the drive.".into(),
        Some(libc::EROFS) => "The drive is write-protected.".into(),
        Some(libc::ENOENT) => "It is no longer there.".into(),
        Some(libc::EBUSY | libc::ETXTBSY) => "It is in use by another program.".into(),
        Some(libc::EFBIG) => "The file is too large for this drive.".into(),
        Some(libc::ENAMETOOLONG) => "The name is too long.".into(),
        Some(libc::EXDEV) => "It is on another drive.".into(),
        Some(libc::EEXIST) => "There is already an item of this name.".into(),
        Some(libc::ENOTDIR) => "It is not a folder.".into(),
        Some(libc::EIO) => "The drive reported an error. It may be damaged.".into(),
        Some(libc::ENODEV | libc::ENXIO | libc::ENOTCONN | libc::EHOSTDOWN) => {
            "The drive is no longer connected.".into()
        }
        _ => match err.kind() {
            ErrorKind::AlreadyExists => "There is already an item of this name.".into(),
            _ => err.to_string(),
        },
    }
}

fn title_for(kind: &FileOpKind, count: usize) -> String {
    let items = if count == 1 {
        "1 item".to_string()
    } else {
        format!("{count} items")
    };
    match kind {
        FileOpKind::Delete { allow_undo: true } => format!("Recycling {items}"),
        FileOpKind::Delete { .. } => format!("Deleting {items}"),
        FileOpKind::Move { dest } => format!("Moving {items} to {}", dest.display()),
        FileOpKind::Copy { dest } => format!("Copying {items} to {}", dest.display()),
    }
}

/* Folders in folders take a stack that a thread has only when it is asked for. */
pub fn spawn_worker(work: impl FnOnce() + Send + 'static) {
    const STACK: usize = 64 << 20;
    let started = thread::Builder::new()
        .name("file operation".into())
        .stack_size(STACK)
        .spawn(work);
    if let Err(err) = started {
        dialogs::tell("The operation could not be started", err.to_string());
    }
}

/* Runs a copy, move or delete on a thread of its own. What Windows' shell would show, the
main window shows from `file_dialogs`. */
pub fn file_op_async(
    kind: FileOpKind,
    sources: Vec<PathBuf>,
    _owner_hwnd: isize,
    tx: Sender<FileOpProgress>,
    cancel: Arc<AtomicBool>,
    notify: Arc<dyn Fn() + Send + Sync>,
) {
    if sources.is_empty() {
        let _ = tx.send(FileOpProgress::Finished {
            cancelled: false,
            error: None,
        });
        notify();
        return;
    }
    spawn_worker(move || {
        let (cancelled, error) = match run(&kind, sources, cancel, &tx, &notify) {
            Ok(failures) => (false, summary(&failures)),
            Err(err) => (is_cancel(&err), Some(plain_reason(&err))),
        };
        let _ = tx.send(FileOpProgress::Finished { cancelled, error });
        notify();
    });
}

fn summary(failures: &[String]) -> Option<String> {
    const SHOWN: usize = 20;
    if failures.is_empty() {
        return None;
    }
    let mut text = failures[..failures.len().min(SHOWN)].join("\n");
    if failures.len() > SHOWN {
        text += &format!("\n… {} more", failures.len() - SHOWN);
    }
    Some(text)
}

/* A list of search results can hold a folder together with files inside of it. */
pub(crate) fn without_nested(sources: Vec<PathBuf>) -> Vec<PathBuf> {
    let all: HashSet<PathBuf> = sources.iter().cloned().collect();
    let mut seen = HashSet::new();
    sources
        .into_iter()
        .filter(|path| !path.ancestors().skip(1).any(|above| all.contains(above)))
        .filter(|path| seen.insert(path.clone()))
        .collect()
}

fn run(
    kind: &FileOpKind,
    sources: Vec<PathBuf>,
    cancel: Arc<AtomicBool>,
    tx: &Sender<FileOpProgress>,
    notify: &Arc<dyn Fn() + Send + Sync>,
) -> Result<Vec<String>> {
    if matches!(kind, FileOpKind::Delete { allow_undo: false })
        && dialogs::ask(Question::DeletePermanently {
            paths: sources.clone(),
        })
        .choice
            != Choice::Yes
    {
        return Err(cancelled_error());
    }
    let sources = match kind {
        FileOpKind::Copy { .. } => sources,
        _ => without_nested(sources),
    };
    let _ = tx.send(FileOpProgress::Started);
    let operation = Operation::begin(title_for(kind, sources.len()), cancel);
    let report = || notify();
    let mut engine = Engine::new(&operation, &dialogs::ask, &report);
    let result = transfer(&mut engine, kind, &sources);
    let finished = engine.finish();
    operation.end();
    use crate::core::undo::UndoOp;
    let _ = tx.send(FileOpProgress::Did(match kind {
        FileOpKind::Delete { .. } => UndoOp::Recycled(engine.recycled),
        FileOpKind::Move { .. } => UndoOp::Moved(engine.moved),
        FileOpKind::Copy { .. } => UndoOp::Created(engine.created),
    }));
    result.and(finished).map(|()| engine.failures)
}

fn transfer(engine: &mut Engine, kind: &FileOpKind, sources: &[PathBuf]) -> Result<()> {
    match kind {
        FileOpKind::Delete { allow_undo: true } => {
            let total = &engine.operation.total_items;
            total.store(sources.len() as u64, Ordering::Relaxed);
        }
        FileOpKind::Delete { .. } => engine.measure(sources, None)?,
        FileOpKind::Move { dest } | FileOpKind::Copy { dest } => {
            if !dest.is_dir() {
                return Err(Error::other(format!(
                    "The folder {} is no longer there.",
                    dest.display()
                )));
            }
            let moves = matches!(kind, FileOpKind::Move { .. });
            engine.measure(sources, moves.then_some(dest.as_path()))?;
            ask_for_room(engine, dest, sources)?;
        }
    }
    for source in sources {
        match kind {
            FileOpKind::Delete { allow_undo: true } => engine.recycle(source)?,
            FileOpKind::Delete { .. } => engine.delete(source)?,
            FileOpKind::Move { dest } => engine.move_into(source, dest)?,
            FileOpKind::Copy { dest } => engine.copy_into(source, dest)?,
        };
    }
    Ok(())
}

/* Said before the drive is full instead of after. Only where it is certain: files that are
replaced give their room back, and some file systems compress or share. */
fn ask_for_room(engine: &Engine, dest: &Path, sources: &[PathBuf]) -> Result<()> {
    const EXT: i64 = 0xef53;
    let replaces = || {
        sources
            .iter()
            .filter_map(|source| source.file_name())
            .any(|name| exists(&dest.join(name)))
    };
    let certain = file_system_at(dest)
        .is_some_and(|kind| [EXT, FAT, EXFAT].contains(&kind) || NTFS.contains(&kind));
    if !certain || replaces() {
        return Ok(());
    }
    loop {
        let needed = engine.operation.total_bytes.load(Ordering::Relaxed);
        let free = match crate::core::fs::get_drive_space(dest) {
            Some((_, free)) => free,
            None => return Ok(()),
        };
        if needed <= free || space_on_disk(sources) <= free {
            return Ok(());
        }
        let answer = (engine.ask)(Question::Failed {
            path: dest.to_path_buf(),
            reason: format!(
                "There is not enough space on the drive. You need an additional {} to copy \
                 these files.",
                format_size(needed - free)
            ),
        });
        if answer.choice != Choice::Retry {
            return Err(cancelled_error());
        }
    }
}

/* Without the holes in files, which a copy leaves out as well. */
fn space_on_disk(sources: &[PathBuf]) -> u64 {
    let mut total = 0;
    let mut stack = sources.to_vec();
    while let Some(path) = stack.pop() {
        if let Ok(meta) = fs::symlink_metadata(&path) {
            total += (meta.blocks() * 512).min(meta.len());
            if meta.is_dir()
                && let Ok(entries) = children(&path)
            {
                stack.extend(entries);
            }
        }
    }
    total
}

/* The command bar's buttons for archives and pictures. */
pub fn invoke_shell_verb(path: &Path, verb: &str, _owner_hwnd: isize) -> Result<()> {
    let path = path.to_path_buf();
    match verb {
        "extract" => {
            thread::spawn(move || {
                if let Err(err) = extract_archive(&path) {
                    dialogs::tell("Could not extract the archive", err.to_string());
                }
                dialogs::request_reload();
            });
            Ok(())
        }
        "setdesktopwallpaper" => crate::core::shell_settings::set_wallpaper(&path),
        "rotate90" => rotate_picture(&path, true),
        "rotate270" => rotate_picture(&path, false),
        _ => Err(Error::other(format!("no action named {verb}"))),
    }
}

/* Unpacks into a new folder named after the archive, beside it. */
pub fn extract_archive(archive: &Path) -> Result<()> {
    let archive = std::path::absolute(archive)?;
    let stem = archive.file_stem().unwrap_or_default();
    let mut dir = archive.with_file_name(stem);
    if exists(&dir) {
        dir = numbered_name(&dir);
    }
    fs::create_dir(&dir)?;
    let is_zip = archive
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    let mut commands = vec![
        (
            "7z",
            vec!["x".into(), "-y".into(), archive.clone().into_os_string()],
        ),
        (
            "bsdtar",
            vec!["-xf".into(), archive.clone().into_os_string()],
        ),
    ];
    if is_zip {
        let unzip: Vec<OsString> = vec!["-q".into(), archive.clone().into_os_string()];
        commands.insert(0, ("unzip", unzip));
    }
    let title = format!("Extracting {}", archive.display());
    let operation = Operation::begin(title, Arc::new(AtomicBool::new(false)));
    let result = run_first(&commands, &dir, &operation);
    operation.end();
    if result.is_err() {
        /* Only when nothing came out of it. */
        let _ = fs::remove_dir(&dir);
    }
    result
}

/* Packs items that share a folder into "name.zip" there. */
pub fn compress_to_zip(paths: &[PathBuf]) -> Result<PathBuf> {
    let first = paths
        .first()
        .ok_or_else(|| Error::other("nothing selected"))?;
    let dir = first.parent().ok_or_else(|| Error::other("no folder"))?;
    let name = if first.is_dir() {
        first.file_name()
    } else {
        first.file_stem()
    };
    let mut target_name = name.unwrap_or_default().to_os_string();
    target_name.push(".zip");
    let mut target = dir.join(target_name);
    if exists(&target) {
        target = numbered_name(&target);
    }
    let mut names = Vec::new();
    for path in paths {
        let mut name = OsString::from("./");
        name.push(file_name(path)?);
        names.push(name);
    }
    let with = |options: &[&str]| {
        let mut args: Vec<OsString> = options.iter().map(OsString::from).collect();
        args.push(target.clone().into_os_string());
        args.extend(names.iter().cloned());
        args
    };
    let commands = [
        ("zip", with(&["-q", "-r", "-y"])),
        ("7z", with(&["a", "-tzip"])),
    ];
    let title = format!("Compressing to {}", target.display());
    let operation = Operation::begin(title, Arc::new(AtomicBool::new(false)));
    let result = run_first(&commands, dir, &operation);
    operation.end();
    if result.is_err() {
        let _ = fs::remove_file(&target);
    }
    result.map(|()| target)
}

/* Runs the first of these programs that is installed. */
fn run_first(commands: &[(&str, Vec<OsString>)], dir: &Path, operation: &Operation) -> Result<()> {
    use std::process::{Command, Stdio};
    for (program, args) in commands {
        let child = Command::new(program)
            .args(args)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(err),
        };
        loop {
            if let Some(status) = child.try_wait()? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(Error::other(format!(
                        "{program} reported an error ({status})"
                    )))
                };
            }
            if operation.cancelled() {
                child.kill()?;
                child.wait()?;
                return Err(cancelled_error());
            }
            thread::sleep(std::time::Duration::from_millis(50));
        }
    }
    let names: Vec<&str> = commands.iter().map(|(program, _)| *program).collect();
    Err(Error::other(format!(
        "install one of: {}",
        names.join(", ")
    )))
}

fn rotate_picture(path: &Path, clockwise: bool) -> Result<()> {
    use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
    let reader = ImageReader::open(path)?.with_guessed_format()?;
    let format = reader
        .format()
        .ok_or_else(|| Error::other("unknown picture type"))?;
    if format == ImageFormat::Gif {
        return Err(Error::other("rotating would lose the animation"));
    }
    let mut decoder = reader.into_decoder().map_err(Error::other)?;
    let orientation = decoder.orientation().map_err(Error::other)?;
    let profile = decoder.icc_profile().ok().flatten();
    let mut picture = DynamicImage::from_decoder(decoder).map_err(Error::other)?;
    picture.apply_orientation(orientation);
    let turned = if clockwise {
        picture.rotate90()
    } else {
        picture.rotate270()
    };
    let meta = fs::metadata(path)?;
    let part = path.with_file_name(format!(
        ".{}.{}.part",
        file_name(path)?.to_string_lossy(),
        std::process::id()
    ));
    let write = || -> Result<()> {
        let mut file = std::io::BufWriter::new(File::create_new(&part)?);
        if format == ImageFormat::Jpeg {
            use image::ImageEncoder;
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut file, 95);
            if let Some(profile) = profile.clone() {
                let _ = encoder.set_icc_profile(profile);
            }
            turned
                .to_rgb8()
                .write_with_encoder(encoder)
                .map_err(Error::other)?;
        } else {
            turned.write_to(&mut file, format).map_err(Error::other)?;
        }
        file.flush()?;
        fs::set_permissions(&part, meta.permissions())?;
        fs::rename(&part, path)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&part);
    })
}

/* Empties the Recycle Bin of every drive once the user agrees. */
pub fn empty_recycle_bin(_owner_hwnd: isize) -> Result<()> {
    spawn_worker(|| {
        let items = trash::list();
        if items.is_empty() {
            return;
        }
        let question = Question::EmptyRecycleBin { count: items.len() };
        if dialogs::ask(question).choice != Choice::Yes {
            return;
        }
        let paths: Vec<PathBuf> = items.into_iter().map(|item| item.stored).collect();
        on_its_own("Emptying the Recycle Bin", |engine| {
            engine.measure(&paths, None)?;
            for path in &paths {
                engine.delete(path)?;
            }
            trash::forget_lost_records();
            Ok(())
        });
    });
    Ok(())
}

/* `infos` are the paths of the bin's own records, see `read_recycle_bin`. */
pub fn restore_paths_native(infos: Vec<Vec<u8>>) -> Result<()> {
    spawn_worker(move || {
        on_its_own("Restoring from the Recycle Bin", |engine| {
            let total = &engine.operation.total_items;
            total.store(infos.len() as u64, Ordering::Relaxed);
            for info in &infos {
                let info = PathBuf::from(OsStr::from_bytes(info));
                match trash::item_from_info(&info) {
                    Some(item) => {
                        engine.restore(&item)?;
                    }
                    None => engine.failures.push(format!(
                        "{}: The Recycle Bin has no record of where this item came from.",
                        info.file_stem().unwrap_or_default().display()
                    )),
                }
            }
            Ok(())
        });
    });
    Ok(())
}

/* An operation that is no part of the window's own, which hears of it when it is over. */
fn on_its_own(title: &str, work: impl FnOnce(&mut Engine) -> Result<()>) {
    let operation = Operation::begin(title.to_string(), Arc::new(AtomicBool::new(false)));
    let report = crate::gui::windows::windowsoverrides::request_animation_frame;
    let mut engine = Engine::new(&operation, &dialogs::ask, &report);
    let result = work(&mut engine);
    let result = result.and(engine.finish());
    operation.end();
    let told = match result {
        Err(err) if is_cancel(&err) => None,
        Err(err) => Some(plain_reason(&err)),
        Ok(()) => summary(&engine.failures),
    };
    if let Some(reason) = told {
        dialogs::tell("The operation could not be completed", reason);
    }
    dialogs::request_reload();
}

/* Linux forbids only the slash; everything else is up to the user. */
pub fn filename_has_valid_characters_realtime(name: &str) -> bool {
    !name.is_empty() && name.len() <= 255 && !name.contains(['/', '\0'])
}

#[cfg(test)]
#[path = "../../../../tests/unit/linux_files.rs"]
mod tests;

/* Gives an item another name, never over something else that has it. */
pub fn rename_path(from: &Path, to: &Path) -> Result<()> {
    match rename_new(from, to) {
        Err(err) if err.kind() == ErrorKind::AlreadyExists && !name_taken(from, to) => {
            fs::rename(from, to)
        }
        result => result,
    }
}

/* Whether something else has the name `to`. On a drive that ignores case, an item answers to
its own name in other letters. */
pub fn name_taken(from: &Path, to: &Path) -> bool {
    let id =
        |path: &Path| fs::symlink_metadata(path).map(|m| (m.dev(), m.ino(), m.nlink(), m.is_dir()));
    let Ok(there) = id(to) else { return false };
    let same_letters = from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase();
    !(same_letters && id(from).is_ok_and(|own| own == there && (own.3 || own.2 == 1)))
}
