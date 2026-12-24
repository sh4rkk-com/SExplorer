/* The few calls in which Linux and macOS differ, each under one name. The rest of the
Unix half calls these and does not care which of the two it runs on. */

use std::ffi::{CStr, CString};
use std::os::fd::RawFd;

/* Renames, but never over something that is already there. */
pub fn rename_no_replace(from: &CStr, to: &CStr) -> libc::c_int {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    }
    #[cfg(target_os = "macos")]
    unsafe {
        libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL)
    }
}

/* Waits until everything written to the drive holding `dir` is really stored. */
pub fn sync_drive(dir: RawFd) -> libc::c_int {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::syncfs(dir)
    }
    #[cfg(target_os = "macos")]
    unsafe {
        /* macOS has no syncfs; F_FULLFSYNC also empties the drive's own cache. */
        if libc::fcntl(dir, libc::F_FULLFSYNC) == 0 {
            return 0;
        }
        libc::sync();
        0
    }
}

/* Lets `to` share the contents of `from`, where the file system can. */
pub fn share_contents(from: RawFd, to: RawFd) -> bool {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::ioctl(to, libc::FICLONE, from) == 0
    }
    #[cfg(target_os = "macos")]
    {
        /* APFS clones only into a name that does not exist yet, and the copy has already
        made the file. The ordinary copy follows. */
        let _ = (from, to);
        false
    }
}

pub fn seek(fd: RawFd, at: u64, whence: libc::c_int) -> i64 {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::lseek64(fd, at as i64, whence)
    }
    #[cfg(target_os = "macos")]
    unsafe {
        libc::lseek(fd, at as libc::off_t, whence)
    }
}

/* Copies inside the kernel. Zero or less means it could not, and the caller reads and
writes itself. */
pub fn copy_range(
    from: RawFd,
    read_at: &mut i64,
    to: RawFd,
    write_at: &mut i64,
    len: usize,
) -> isize {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::copy_file_range(from, read_at, to, write_at, len, 0)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (from, read_at, to, write_at, len);
        -1
    }
}

/* Writes this part of the file out to the drive now. */
pub fn write_through(fd: RawFd, at: u64, count: u64) -> libc::c_int {
    #[cfg(target_os = "linux")]
    unsafe {
        let flags = libc::SYNC_FILE_RANGE_WAIT_BEFORE
            | libc::SYNC_FILE_RANGE_WRITE
            | libc::SYNC_FILE_RANGE_WAIT_AFTER;
        libc::sync_file_range(fd, at as i64, count as i64, flags)
    }
    #[cfg(target_os = "macos")]
    unsafe {
        let _ = (at, count);
        libc::fsync(fd)
    }
}

/* Extended attributes of the link itself, not what it points to. */
pub fn list_attributes(path: &CString, list: *mut libc::c_char, size: usize) -> isize {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::llistxattr(path.as_ptr(), list, size)
    }
    #[cfg(target_os = "macos")]
    unsafe {
        libc::listxattr(path.as_ptr(), list, size, libc::XATTR_NOFOLLOW)
    }
}

pub fn get_attribute(
    path: &CString,
    name: *const libc::c_char,
    value: *mut libc::c_void,
    size: usize,
) -> isize {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::lgetxattr(path.as_ptr(), name, value, size)
    }
    #[cfg(target_os = "macos")]
    unsafe {
        libc::getxattr(path.as_ptr(), name, value, size, 0, libc::XATTR_NOFOLLOW)
    }
}

pub fn set_attribute(
    path: &CString,
    name: *const libc::c_char,
    value: *const libc::c_void,
    size: usize,
) -> libc::c_int {
    #[cfg(target_os = "linux")]
    unsafe {
        libc::lsetxattr(path.as_ptr(), name, value, size, 0)
    }
    #[cfg(target_os = "macos")]
    unsafe {
        libc::setxattr(path.as_ptr(), name, value, size, 0, libc::XATTR_NOFOLLOW)
    }
}

/* Linux's magic number for each kind of file system that matters here. */
pub const FAT: i64 = 0x4d44;
pub const EXFAT: i64 = 0x2011_bab0;
pub const NTFS: [i64; 2] = [0x5346_544e, 0x7366_746e];

/* The kind of file system, in Linux's numbers on both systems. */
pub fn file_system_kind(info: &libc::statfs) -> i64 {
    #[cfg(target_os = "linux")]
    {
        info.f_type as i64
    }
    #[cfg(target_os = "macos")]
    {
        let name = unsafe { CStr::from_ptr(info.f_fstypename.as_ptr()) };
        match name.to_bytes() {
            b"msdos" => FAT,
            b"exfat" => EXFAT,
            b"ntfs" | b"ufsd_NTFS" | b"tuxera_ntfs" => NTFS[0],
            _ => -1,
        }
    }
}

/* Sticks and cards, which may be pulled out at any moment. */
pub fn can_be_unplugged(device: u64) -> bool {
    #[cfg(target_os = "linux")]
    {
        let link = format!(
            "/sys/dev/block/{}:{}",
            libc::major(device as libc::dev_t),
            libc::minor(device as libc::dev_t)
        );
        std::fs::canonicalize(link).is_ok_and(|place| {
            let place = place.to_string_lossy();
            place.contains("/usb") || place.contains("/mmc_host/")
        })
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::MetadataExt;
        /* Everything but the system drive is mounted under /Volumes, which also links back
        to the system drive itself. */
        let system = std::fs::metadata("/").map(|meta| meta.dev()).ok();
        let Ok(volumes) = std::fs::read_dir("/Volumes") else {
            return false;
        };
        volumes.flatten().any(|volume| {
            std::fs::metadata(volume.path())
                .is_ok_and(|meta| meta.dev() == device && Some(meta.dev()) != system)
        })
    }
}
