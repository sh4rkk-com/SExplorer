use super::*;
use std::os::windows::ffi::OsStrExt;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::System::Threading::{
    CreateMutexW, INFINITE, OpenMutexW, ReleaseMutex, SYNCHRONIZATION_SYNCHRONIZE,
    WaitForSingleObject,
};
use windows::core::PCWSTR;

const INSTANCE_MUTEX: &str = "Local\\SExplorer.SingleInstance.v1";
const LANGUAGE_MAP: &[(u16, &str)] = &[
    // English
    (0x0409, "en-US"),
    (0x0809, "en-US"),
    (0x0C09, "en-US"),
    (0x1009, "en-US"),
    (0x1409, "en-US"),
    (0x1809, "en-US"),
    (0x1C09, "en-US"),
    (0x2009, "en-US"),
    (0x2409, "en-US"),
    (0x2809, "en-US"),
    (0x2C09, "en-US"),
    (0x3009, "en-US"),
    (0x3409, "en-US"),
    // Indonesian
    (0x0421, "id-ID"),
    // Japanese
    (0x0411, "ja-JP"),
    // Chinese
    (0x0404, "zh-TW"),
    (0x0804, "zh-CN"),
    (0x0C04, "zh-HK"),
];

pub struct InstanceGuard {
    handle: HANDLE,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.handle);
            let _ = CloseHandle(self.handle);
        }
    }
}

#[cfg(windows)]
pub fn system_locale() -> String {
    let langid = unsafe { GetUserDefaultUILanguage() };

    LANGUAGE_MAP
        .iter()
        .find(|(id, _)| *id == langid)
        .map(|(_, locale)| (*locale).to_string())
        .unwrap_or_else(|| "en-US".to_string())
}

/* Every launch gets its own window, as in File Explorer. One that waits in memory is used
when there is one, so opening a window costs no process, graphics or font start-up. A
`--background` launch (at sign-in) that finds SExplorer running has nothing to do. */
pub fn acquire_or_forward(paths: &[PathBuf], background: bool) -> Result<Instance, LaunchError> {
    let name = wide(INSTANCE_MUTEX);
    let handle = unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) }
        .map_err(|e| LaunchError::MutexCreate(e.to_string()))?;
    if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        return Ok(Instance::Resident(InstanceGuard { handle }));
    }
    unsafe {
        let _ = CloseHandle(handle);
    }
    if background || crate::core::window_family::open_in_waiting_window(paths) {
        return Ok(Instance::Done);
    }
    Ok(Instance::Extra)
}

pub fn resident_is_running() -> bool {
    open_resident_mutex().is_some_and(|handle| {
        unsafe {
            let _ = CloseHandle(handle);
        }
        true
    })
}

/* Returns once the resident SExplorer has ended, however it ended. */
pub fn wait_for_resident_to_end() {
    let Some(handle) = open_resident_mutex() else {
        return;
    };
    unsafe {
        WaitForSingleObject(handle, INFINITE);
        let _ = ReleaseMutex(handle);
        let _ = CloseHandle(handle);
    }
}

fn open_resident_mutex() -> Option<HANDLE> {
    let name = wide(INSTANCE_MUTEX);
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, PCWSTR(name.as_ptr())) }.ok()
}

/* A parked SExplorer gives its pages back to Windows; they come back on use. */
pub fn trim_working_set() {
    use windows::Win32::System::Memory::{
        SETPROCESSWORKINGSETSIZEEX_FLAGS, SetProcessWorkingSetSizeEx,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let _ = SetProcessWorkingSetSizeEx(
            GetCurrentProcess(),
            usize::MAX,
            usize::MAX,
            SETPROCESSWORKINGSETSIZEEX_FLAGS(0),
        );
    }
}

pub(crate) fn wide(value: &str) -> Vec<u16> {
    std::ffi::OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/* Windows opens places beyond its folders itself; see linux/launch.rs. */
pub fn is_own_place(_path: &Path) -> bool {
    false
}

pub fn own_place_named(_name: &str) -> Option<PathBuf> {
    None
}

/* Windows opens such an address itself. */
pub fn path_of_url(_url: &str) -> Option<PathBuf> {
    None
}

pub fn own_place_above(_path: &Path) -> Option<PathBuf> {
    None
}

pub fn own_place_name(_path: &Path) -> Option<String> {
    None
}
