use super::*;
use crate::core::file_dialogs::{self as dialogs, Answer, Choice, Operation, Question};
use crate::core::trash;
use std::ffi::CString;
use std::fs::{self, File, Metadata};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};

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
    let target = source.with_file_name(new_name);
    match rename_new(source, &target) {
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {
            let id = |path: &Path| fs::symlink_metadata(path).map(|m| (m.dev(), m.ino())).ok();
            let old = source.file_name().unwrap_or_default().to_string_lossy();
            if old.to_lowercase() == new_name.to_lowercase()
                && id(source) == id(&target)
                && fs::symlink_metadata(source).is_ok_and(|m| m.is_dir() || m.nlink() == 1)
            {
                fs::rename(source, &target)
            } else {
                Err(err)
            }
        }
        result => result,
    }
}

type Ask<'a> = &'a dyn Fn(Question) -> Answer;

/* One copy, move or delete with everything it asks for along the way. */
pub struct Engine<'a> {
    pub operation: &'a Operation,
    pub ask: Ask<'a>,
    pub report: &'a dyn Fn(),
    pub conflict_answer: Option<Choice>,
    pub failure_answer: Option<Choice>,
    pub recycle_answer: Option<Choice>,
    pub failures: Vec<String>,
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

fn is_cancel(err: &Error) -> bool {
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
        }
    }

    fn check(&self) -> Result<()> {
        if self.operation.cancelled() {
            Err(cancelled_error())
        } else {
            Ok(())
        }
    }

    fn begin_item(&self, path: &Path) -> Result<()> {
        if let Ok(mut current) = self.operation.current.lock() {
            *current = path.to_string_lossy().into_owned();
        }
        (self.report)();
        self.check()
    }

    fn end_item(&self) {
        self.operation.done_items.fetch_add(1, Ordering::Relaxed);
        (self.report)();
    }

    /* Counts what lies ahead, for the progress bar. */
    pub fn measure(&self, sources: &[PathBuf]) -> Result<()> {
        let mut stack = sources.to_vec();
        while let Some(path) = stack.pop() {
            self.check()?;
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            self.operation.total_items.fetch_add(1, Ordering::Relaxed);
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
                Some(choice) => choice,
                None => {
                    let answer = (self.ask)(Question::Failed {
                        path: path.to_path_buf(),
                        reason: plain_reason(&err),
                    });
                    if answer.for_all {
                        self.failure_answer = Some(answer.choice);
                    }
                    answer.choice
                }
            };
            match choice {
                Choice::Retry => self.failure_answer = None,
                Choice::Cancel => return Err(cancelled_error()),
                _ => {
                    self.failures
                        .push(format!("{}: {}", path.display(), plain_reason(&err)));
                    return Ok(Outcome::Kept);
                }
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
        let name = file_name(source)?;
        let in_place = sources_outside(&[source.to_path_buf()], dir).is_empty();
        let target = if in_place {
            copy_name_in(dir, source)
        } else {
            dir.join(name)
        };
        self.attempt(source, |engine| {
            guard_inside(source, dir)?;
            engine.copy(source, &target, false)
        })
    }

    pub fn move_into(&mut self, source: &Path, dir: &Path) -> Result<Outcome> {
        let target = dir.join(file_name(source)?);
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
        let outcome = match rename_new(source, target) {
            Ok(()) => {
                self.end_item();
                Outcome::Done
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                self.relocate_onto(source, target)?
            }
            Err(err) if err.raw_os_error() == Some(libc::EXDEV) => {
                self.copy(source, target, true)?
            }
            Err(err) => return Err(err),
        };
        trash::forget(source);
        Ok(outcome)
    }

    fn relocate_onto(&mut self, source: &Path, target: &Path) -> Result<Outcome> {
        if is_real_dir(source)? && target.is_dir() {
            let mut outcome = Outcome::Done;
            for entry in fs::read_dir(source)? {
                let from = entry?.path();
                let to = target.join(file_name(&from)?);
                if self.attempt(&from, |engine| engine.relocate(&from, &to))? == Outcome::Kept {
                    outcome = Outcome::Kept;
                }
            }
            if outcome == Outcome::Done {
                fs::remove_dir(source)?;
            }
            return Ok(outcome);
        }
        match self.conflict(source, target)? {
            Choice::Replace => {
                refuse_other_kind(source, target)?;
                match fs::rename(source, target) {
                    Err(err) if err.raw_os_error() == Some(libc::EXDEV) => {
                        self.copy_file_over(source, target)?;
                        fs::remove_file(source)?;
                    }
                    result => result?,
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

    /* Copies a file or a whole folder; with `remove` the source goes once its copy is
    complete, which is how a move to another drive works. */
    fn copy(&mut self, source: &Path, target: &Path, remove: bool) -> Result<Outcome> {
        self.begin_item(source)?;
        let meta = fs::symlink_metadata(source)?;
        if meta.is_dir() {
            return self.copy_dir(source, target, &meta, remove);
        }
        if exists(target) {
            match self.conflict(source, target)? {
                Choice::Replace => {
                    refuse_other_kind(source, target)?;
                    self.copy_file_over(source, target)?;
                }
                Choice::KeepBoth => {
                    let free = numbered_name(target);
                    return self.copy(source, &free, remove);
                }
                _ => return Ok(Outcome::Kept),
            }
        } else {
            self.copy_leaf(source, target, &meta)?;
        }
        if remove {
            fs::remove_file(source)?;
        }
        self.end_item();
        Ok(Outcome::Done)
    }

    fn copy_dir(
        &mut self,
        source: &Path,
        target: &Path,
        meta: &Metadata,
        remove: bool,
    ) -> Result<Outcome> {
        let created = match fs::create_dir(target) {
            Ok(()) => true,
            Err(err) if err.kind() == ErrorKind::AlreadyExists && target.is_dir() => false,
            Err(err) => return Err(err),
        };
        let mut outcome = Outcome::Done;
        for entry in fs::read_dir(source)? {
            let from = entry?.path();
            let to = target.join(file_name(&from)?);
            if self.attempt(&from, |engine| engine.copy(&from, &to, remove))? == Outcome::Kept {
                outcome = Outcome::Kept;
            }
        }
        if created {
            keep_attributes(target, meta);
        }
        if remove && outcome == Outcome::Done {
            fs::remove_dir(source)?;
        }
        self.end_item();
        Ok(outcome)
    }

    fn copy_leaf(&mut self, source: &Path, target: &Path, meta: &Metadata) -> Result<()> {
        let kind = meta.file_type();
        if kind.is_symlink() {
            return std::os::unix::fs::symlink(fs::read_link(source)?, target);
        }
        if kind.is_fifo() || kind.is_socket() || kind.is_block_device() || kind.is_char_device() {
            return Err(Error::other("this is a device or pipe, not a file"));
        }
        let done_before = self.operation.done_bytes.load(Ordering::Relaxed);
        let result = self.copy_bytes(source, target);
        if result.is_err() {
            self.operation
                .done_bytes
                .store(done_before, Ordering::Relaxed);
            return result;
        }
        keep_attributes(target, meta);
        Ok(())
    }

    fn copy_bytes(&self, source: &Path, target: &Path) -> Result<()> {
        let mut from = File::open(source)?;
        let mut to = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)?;
        let result = self.pump(&mut from, &mut to);
        if result.is_err() {
            let _ = fs::remove_file(target);
        }
        result
    }

    fn pump(&self, from: &mut File, to: &mut File) -> Result<()> {
        const STEP: usize = 8 << 20;
        let mut in_kernel = true;
        let mut buffer = Vec::new();
        loop {
            self.check()?;
            let count = if in_kernel {
                let moved = unsafe {
                    libc::copy_file_range(
                        from.as_raw_fd(),
                        std::ptr::null_mut(),
                        to.as_raw_fd(),
                        std::ptr::null_mut(),
                        STEP,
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
                moved as usize
            } else {
                match from.read(&mut buffer) {
                    Ok(0) => return Ok(()),
                    Ok(count) => {
                        to.write_all(&buffer[..count])?;
                        count
                    }
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    Err(err) => return Err(err),
                }
            };
            self.operation
                .done_bytes
                .fetch_add(count as u64, Ordering::Relaxed);
            (self.report)();
        }
    }

    /* The old file stays until its replacement is complete. */
    fn copy_file_over(&mut self, source: &Path, target: &Path) -> Result<()> {
        let mut name = std::ffi::OsString::from(".");
        name.push(file_name(target)?);
        name.push(format!(".{}.part", std::process::id()));
        let part = target.with_file_name(name);
        let meta = fs::symlink_metadata(source)?;
        self.copy_leaf(source, &part, &meta)?;
        fs::rename(&part, target).inspect_err(|_| {
            let _ = fs::remove_file(&part);
        })
    }

    pub fn recycle(&mut self, path: &Path) -> Result<Outcome> {
        self.attempt(path, |engine| {
            engine.begin_item(path)?;
            let err = match trash::recycle(path) {
                Ok(_) => {
                    engine.end_item();
                    return Ok(Outcome::Done);
                }
                Err(err) if err.kind() == ErrorKind::NotFound => return Err(err),
                Err(err) => err,
            };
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
                Choice::Yes => {
                    engine.remove(path)?;
                    engine.end_item();
                    Ok(Outcome::Done)
                }
                Choice::Skip => Ok(Outcome::Kept),
                _ => Err(cancelled_error()),
            }
        })
    }

    pub fn delete(&mut self, path: &Path) -> Result<Outcome> {
        let outcome = self.attempt(path, |engine| {
            engine.begin_item(path)?;
            engine.remove(path)?;
            Ok(Outcome::Done)
        })?;
        trash::forget(path);
        Ok(outcome)
    }

    fn remove(&mut self, path: &Path) -> Result<()> {
        self.check()?;
        if is_real_dir(path)? {
            /* A folder without write permission still belongs to the user. */
            if let Ok(meta) = fs::metadata(path)
                && meta.mode() & 0o700 != 0o700
            {
                let _ = fs::set_permissions(path, fs::Permissions::from_mode(meta.mode() | 0o700));
            }
            for entry in fs::read_dir(path)? {
                self.remove(&entry?.path())?;
            }
            fs::remove_dir(path)?;
        } else {
            fs::remove_file(path)?;
        }
        self.end_item();
        Ok(())
    }
}

fn file_name(path: &Path) -> Result<&OsStr> {
    path.file_name()
        .ok_or_else(|| Error::other("this place has no name"))
}

fn is_real_dir(path: &Path) -> Result<bool> {
    Ok(fs::symlink_metadata(path)?.is_dir())
}

fn guard_inside(source: &Path, dir: &Path) -> Result<()> {
    let real = |path: &Path| fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if is_real_dir(source)? && real(dir).starts_with(real(source)) {
        return Err(Error::other(
            "the destination folder is a subfolder of the source folder",
        ));
    }
    Ok(())
}

fn refuse_other_kind(source: &Path, target: &Path) -> Result<()> {
    if is_real_dir(source)? != is_real_dir(target)? {
        return Err(Error::other(
            "a file and a folder cannot replace each other",
        ));
    }
    let id = |path: &Path| fs::metadata(path).map(|m| (m.dev(), m.ino())).ok();
    if id(source).is_some() && id(source) == id(target) {
        return Err(Error::other("both are the same file"));
    }
    Ok(())
}

/* "name (2).ext", the name Explorer gives when both files are kept. */
pub fn numbered_name(target: &Path) -> PathBuf {
    let stem = target.file_stem().unwrap_or_default().to_string_lossy();
    let extension = target
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| target.with_file_name(format!("{stem} ({n}){extension}")))
        .find(|candidate| !exists(candidate))
        .unwrap_or_else(|| target.to_path_buf())
}

/* Dates and permissions, as far as the drive can store them. */
fn keep_attributes(target: &Path, meta: &Metadata) {
    let _ = fs::set_permissions(target, fs::Permissions::from_mode(meta.mode() & 0o777));
    if let Ok(path) = c_path(target) {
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
        unsafe { libc::utimensat(libc::AT_FDCWD, path.as_ptr(), times.as_ptr(), 0) };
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
        _ => err.to_string(),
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
    let operation = Operation::begin(title_for(&kind, sources.len()), cancel);
    thread::spawn(move || {
        let result = run(&kind, &sources, &operation, &tx, &notify);
        operation.end();
        let (cancelled, error) = match result {
            Ok(failures) if failures.is_empty() => (false, None),
            Ok(failures) => (false, Some(failures.join("\n"))),
            Err(err) => (is_cancel(&err), Some(plain_reason(&err))),
        };
        let _ = tx.send(FileOpProgress::Finished { cancelled, error });
        notify();
    });
}

fn run(
    kind: &FileOpKind,
    sources: &[PathBuf],
    operation: &Operation,
    tx: &Sender<FileOpProgress>,
    notify: &Arc<dyn Fn() + Send + Sync>,
) -> Result<Vec<String>> {
    if matches!(kind, FileOpKind::Delete { allow_undo: false })
        && dialogs::ask(Question::DeletePermanently {
            paths: sources.to_vec(),
        })
        .choice
            != Choice::Yes
    {
        return Err(cancelled_error());
    }
    let _ = tx.send(FileOpProgress::Started);
    let report = || notify();
    let mut engine = Engine::new(operation, &dialogs::ask, &report);
    if matches!(kind, FileOpKind::Delete { allow_undo: true }) {
        operation
            .total_items
            .store(sources.len() as u64, Ordering::Relaxed);
    } else {
        engine.measure(sources)?;
    }
    for source in sources {
        match kind {
            FileOpKind::Delete { allow_undo: true } => engine.recycle(source)?,
            FileOpKind::Delete { .. } => engine.delete(source)?,
            FileOpKind::Move { dest } => engine.move_into(source, dest)?,
            FileOpKind::Copy { dest } => engine.copy_into(source, dest)?,
        };
    }
    Ok(engine.failures)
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
    thread::spawn(|| {
        let items = trash::list();
        if items.is_empty() {
            return;
        }
        let question = Question::EmptyRecycleBin { count: items.len() };
        if dialogs::ask(question).choice != Choice::Yes {
            return;
        }
        let title = "Emptying the Recycle Bin".to_string();
        let operation = Operation::begin(title, Arc::new(AtomicBool::new(false)));
        let report = crate::gui::windows::windowsoverrides::request_animation_frame;
        let mut engine = Engine::new(&operation, &dialogs::ask, &report);
        let paths: Vec<PathBuf> = items.into_iter().map(|item| item.stored).collect();
        let _ = engine.measure(&paths);
        for path in &paths {
            if engine.delete(path).is_err() {
                break;
            }
        }
        operation.end();
        dialogs::request_reload();
    });
    Ok(())
}

/* `infos` are the paths of the bin's own records, see `read_recycle_bin`. */
pub fn restore_paths_native(infos: Vec<Vec<u8>>) -> Result<()> {
    for info in infos {
        let info = PathBuf::from(OsStr::from_bytes(&info));
        let item = trash::item_from_info(&info)
            .ok_or_else(|| Error::other("the Recycle Bin has no record of this item"))?;
        trash::restore(&item)?;
    }
    Ok(())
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
