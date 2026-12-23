/* The native window handle that the shared UI passes around: Windows' own on Windows, and
an X11 window id in the same shape elsewhere. */

#[cfg(windows)]
pub use windows::Win32::Foundation::HWND;

#[cfg(not(windows))]
#[allow(clippy::upper_case_acronyms)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HWND(pub *mut core::ffi::c_void);

#[cfg(not(windows))]
impl HWND {
    pub fn from_x11(window: u32) -> Self {
        Self(window as usize as *mut _)
    }

    pub fn x11(self) -> u32 {
        self.0 as usize as u32
    }
}
