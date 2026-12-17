/* Windows' own Share window for files, the one Explorer's Share button opens. */

use std::cell::RefCell;
use std::path::PathBuf;
use windows::ApplicationModel::DataTransfer::{
    DataRequest, DataRequestedEventArgs, DataTransferManager,
};
use windows::Foundation::TypedEventHandler;
use windows::Storage::{IStorageItem, StorageFile};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::IDataTransferManagerInterop;
use windows::core::{HSTRING, Interface, Result};
use windows_collections::IIterable;

thread_local! {
    /* The last request's handler. Windows keeps handlers until they are removed. */
    static HANDLER: RefCell<Option<(DataTransferManager, i64)>> = const { RefCell::new(None) };
}

/* Call on the thread that owns `owner`. */
pub fn share_files(paths: Vec<PathBuf>, owner: HWND) -> Result<()> {
    if let Some((manager, token)) = HANDLER.take() {
        let _ = manager.RemoveDataRequested(token);
    }
    let interop = windows::core::factory::<DataTransferManager, IDataTransferManagerInterop>()?;
    let manager: DataTransferManager = unsafe { interop.GetForWindow(owner)? };
    let token = manager.DataRequested(&TypedEventHandler::new(
        move |_, args: windows::core::Ref<'_, DataRequestedEventArgs>| {
            let request = args.ok()?.Request()?;
            request
                .Data()?
                .Properties()?
                .SetTitle(&HSTRING::from(title(&paths)))?;
            /* Opening the files can wait on a disk or the cloud; the window may not. */
            let deferral = request.GetDeferral()?;
            let paths = paths.clone();
            std::thread::spawn(move || {
                if let Err(err) = add_files(&request, &paths) {
                    let _ = request.FailWithDisplayText(&HSTRING::from(err.message()));
                }
                let _ = deferral.Complete();
            });
            Ok(())
        },
    ))?;
    HANDLER.set(Some((manager, token)));
    unsafe { interop.ShowShareUIForWindow(owner) }
}

fn add_files(request: &DataRequest, paths: &[PathBuf]) -> Result<()> {
    let items = paths
        .iter()
        .map(|path| {
            let file =
                StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()?;
            Ok(Some(file.cast::<IStorageItem>()?))
        })
        .collect::<Result<Vec<_>>>()?;
    let items: IIterable<IStorageItem> = items.into();
    request.Data()?.SetStorageItemsReadOnly(&items)
}

fn title(paths: &[PathBuf]) -> String {
    match paths {
        [only] => only
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        _ => format!("{} files", paths.len()),
    }
}
