/* Explorer-style Undo (Ctrl+Z). File Explorer's own undo stack is private to
explorer.exe, so SExplorer records the operations it performed itself and
reverses them through IFileOperation, keeping the shell's progress and conflict
dialogs. Each record holds only what is proven to have happened (new entries,
sources that left their folder), so an undo never touches a file that was
already there before the operation. */

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crossbeam_channel::Sender;

use crate::core::utils::files::FileOpProgress;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoOp {
    /* Copies or new items: undone by sending them to the Recycle Bin. */
    Created(Vec<PathBuf>),
    /* (original, current) pairs: undone by moving each item back. */
    Moved(Vec<(PathBuf, PathBuf)>),
    Renamed { original: PathBuf, current: PathBuf },
    /* Original paths of recycled items: undone by restoring them. */
    Recycled(Vec<PathBuf>),
}

pub const MAX_UNDO: usize = 50;

fn is_empty(op: &UndoOp) -> bool {
    match op {
        UndoOp::Created(p) | UndoOp::Recycled(p) => p.is_empty(),
        UndoOp::Moved(p) => p.is_empty(),
        UndoOp::Renamed { original, current } => original == current,
    }
}

fn push(stack: &mut Vec<UndoOp>, op: UndoOp) {
    if is_empty(&op) {
        return;
    }
    stack.push(op);
    if stack.len() > MAX_UNDO {
        stack.remove(0);
    }
}

/* Explorer's Undo (Ctrl+Z) and Redo (Ctrl+Y). Reversing an entry yields the entry
that reverses it back, so redo runs through the same engine as undo. A new
operation drops the redo entries, as Explorer does. */
#[derive(Default)]
pub struct UndoHistory {
    undo: Vec<UndoOp>,
    redo: Vec<UndoOp>,
}

impl UndoHistory {
    pub fn record(&mut self, op: UndoOp) {
        if is_empty(&op) {
            return;
        }
        self.redo.clear();
        push(&mut self.undo, op);
    }

    pub fn take_undo(&mut self) -> Option<UndoOp> {
        self.undo.pop()
    }

    pub fn take_redo(&mut self) -> Option<UndoOp> {
        self.redo.pop()
    }

    /* `reversal` is what an undo (or redo) of `op` proved it did; it lands on the
    opposite stack so the step can be taken again the other way. */
    pub fn finish(&mut self, reversal: UndoOp, was_redo: bool) {
        if was_redo {
            push(&mut self.undo, reversal);
        } else {
            push(&mut self.redo, reversal);
        }
    }
}

/* The entry that takes back the reversal of `op`, holding only the items the
reversal is proven to have changed: recycled copies come back by restoring them,
restored items go back by recycling them, and moves and renames swap ends. */
pub fn reversal_of(op: &UndoOp, exists: impl Fn(&Path) -> bool) -> UndoOp {
    match op {
        UndoOp::Created(paths) => UndoOp::Recycled(recycled_paths(paths, &exists)),
        UndoOp::Recycled(paths) => {
            UndoOp::Created(paths.iter().filter(|p| exists(p)).cloned().collect())
        }
        UndoOp::Moved(pairs) => UndoOp::Moved(
            pairs
                .iter()
                .filter(|(original, current)| exists(original) && !exists(current))
                .map(|(original, current)| (current.clone(), original.clone()))
                .collect(),
        ),
        UndoOp::Renamed { original, current } => {
            if exists(original) && !exists(current) {
                UndoOp::Renamed {
                    original: current.clone(),
                    current: original.clone(),
                }
            } else {
                UndoOp::Renamed {
                    original: original.clone(),
                    current: original.clone(),
                }
            }
        }
    }
}

pub fn created_entries(after: &HashSet<PathBuf>, before: &HashSet<PathBuf>) -> Vec<PathBuf> {
    let mut created: Vec<PathBuf> = after.difference(before).cloned().collect();
    created.sort();
    created
}

pub fn moved_pairs(
    sources: &[PathBuf],
    target_dir: &Path,
    exists: impl Fn(&Path) -> bool,
) -> Vec<(PathBuf, PathBuf)> {
    sources
        .iter()
        .filter_map(|source| {
            let current = target_dir.join(source.file_name()?);
            (current != *source && !exists(source) && exists(&current))
                .then(|| (source.clone(), current))
        })
        .collect()
}

pub fn recycled_paths(paths: &[PathBuf], exists: &impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    paths.iter().filter(|p| !exists(p)).cloned().collect()
}

pub fn undo_async(
    op: UndoOp,
    owner_hwnd: isize,
    tx: Sender<FileOpProgress>,
    notify: Arc<dyn Fn() + Send + Sync>,
) {
    std::thread::spawn(move || {
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let result = match &op {
            UndoOp::Recycled(paths) => restore_from_recycle_bin(paths),
            _ => reverse_with_file_operation(&op, owner_hwnd),
        };
        let _ = tx.send(FileOpProgress::Finished {
            cancelled: false,
            error: result.err().map(|e| e.to_string()),
        });
        notify();
        unsafe { CoUninitialize() };
    });
}

fn reverse_with_file_operation(op: &UndoOp, owner_hwnd: isize) -> windows::core::Result<()> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
    use windows::Win32::UI::Shell::{
        FILEOPERATION_FLAGS, FOF_ALLOWUNDO, FileOperation, IFileOperation, IShellItem,
        SHCreateItemFromParsingName,
    };
    use windows::core::HSTRING;

    let item = |p: &Path| -> windows::core::Result<IShellItem> {
        unsafe { SHCreateItemFromParsingName(&HSTRING::from(p.as_os_str()), None) }
    };
    let name = |p: &Path| HSTRING::from(p.file_name().unwrap_or_default());

    unsafe {
        let file_op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        file_op.SetOperationFlags(FILEOPERATION_FLAGS(FOF_ALLOWUNDO.0))?;
        if owner_hwnd != 0 {
            file_op.SetOwnerWindow(HWND(owner_hwnd as *mut core::ffi::c_void))?;
        }
        let mut queued = false;
        match op {
            UndoOp::Created(paths) => {
                for path in paths.iter().filter(|p| p.exists()) {
                    file_op.DeleteItem(&item(path)?, None)?;
                    queued = true;
                }
            }
            UndoOp::Moved(pairs) => {
                for (original, current) in pairs.iter().filter(|(_, c)| c.exists()) {
                    let Some(parent) = original.parent() else {
                        continue;
                    };
                    file_op.MoveItem(&item(current)?, &item(parent)?, &name(original), None)?;
                    queued = true;
                }
            }
            UndoOp::Renamed { original, current } => {
                if current.exists() {
                    file_op.RenameItem(&item(current)?, &name(original), None)?;
                    queued = true;
                }
            }
            UndoOp::Recycled(_) => {}
        }
        if queued {
            file_op.PerformOperations()?;
        }
    }
    Ok(())
}

fn restore_from_recycle_bin(paths: &[PathBuf]) -> windows::core::Result<()> {
    use windows::Win32::UI::Shell::PropertiesSystem::PSGetPropertyKeyFromName;
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, BHID_SFUIObject, CMF_NORMAL, CMINVOKECOMMANDINFO,
        FOLDERID_RecycleBinFolder, IContextMenu, IEnumShellItems, IShellItem, IShellItem2,
        KF_FLAG_DEFAULT, SHGetKnownFolderItem,
    };
    use windows::Win32::UI::WindowsAndMessaging::{CreatePopupMenu, DestroyMenu};
    use windows::core::{Interface, PCSTR, w};

    unsafe {
        let mut deleted_from = Default::default();
        let mut date_deleted = Default::default();
        let mut file_name = Default::default();
        PSGetPropertyKeyFromName(w!("System.Recycle.DeletedFrom"), &mut deleted_from)?;
        PSGetPropertyKeyFromName(w!("System.Recycle.DateDeleted"), &mut date_deleted)?;
        PSGetPropertyKeyFromName(w!("System.FileName"), &mut file_name)?;

        let bin: IShellItem =
            SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = bin.BindToHandler(None, &BHID_EnumItems)?;
        let mut newest: Vec<Option<(u64, IShellItem)>> = vec![None; paths.len()];
        loop {
            let mut fetched: [Option<IShellItem>; 1] = [None];
            if items.Next(&mut fetched, None).is_err() {
                break;
            }
            let Some(entry) = fetched[0].take() else {
                break;
            };
            let Ok(entry2) = entry.cast::<IShellItem2>() else {
                continue;
            };
            let from = entry2
                .GetString(&deleted_from)
                .ok()
                .and_then(|s| s.to_string().ok());
            let name = entry2
                .GetString(&file_name)
                .ok()
                .and_then(|s| s.to_string().ok());
            let (Some(from), Some(name)) = (from, name) else {
                continue;
            };
            let when = entry2
                .GetFileTime(&date_deleted)
                .map(|ft| ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64)
                .unwrap_or(0);
            let original = Path::new(&from).join(&name);
            for (i, path) in paths.iter().enumerate() {
                let same = original
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&path.to_string_lossy());
                if same && newest[i].as_ref().is_none_or(|(t, _)| when > *t) {
                    newest[i] = Some((when, entry.clone()));
                }
            }
        }

        for (_, entry) in newest.into_iter().flatten() {
            let menu: IContextMenu = entry.BindToHandler(None, &BHID_SFUIObject)?;
            /* The Recycle Bin menu resolves its verbs only once it has been built. */
            let popup = CreatePopupMenu()?;
            let _ = menu.QueryContextMenu(popup, 0, 1, 0x7FFF, CMF_NORMAL);
            let info = CMINVOKECOMMANDINFO {
                cbSize: std::mem::size_of::<CMINVOKECOMMANDINFO>() as u32,
                lpVerb: PCSTR(b"undelete\0".as_ptr()),
                nShow: 1,
                ..Default::default()
            };
            let invoked = menu.InvokeCommand(&info);
            let _ = DestroyMenu(popup);
            invoked?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/undo.rs"]
mod tests;
