use super::*;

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
            UndoOp::RenamedAll(steps) => {
                crate::core::batch_rename::perform(&backwards(steps)).map_err(Into::into)
            }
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
            UndoOp::Recycled(_) | UndoOp::RenamedAll(_) => {}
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
