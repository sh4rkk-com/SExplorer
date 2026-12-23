/* Drives under This PC: the root file system and everything mounted for the user. */

use crate::core::fs::get_drive_space;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static DRIVE_LIST_DIRTY: AtomicBool = AtomicBool::new(true);
static CACHE: Mutex<Option<(Instant, Vec<DriveInfo>)>> = Mutex::new(None);
const CACHE_DURATION: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct DriveInfo {
    pub display: String,
    pub path: PathBuf,
    #[allow(dead_code)]
    pub is_removable: bool,
    pub total_space: Option<u64>,
    pub free_space: Option<u64>,
    #[allow(dead_code)]
    pub device_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount {
    pub device: String,
    pub path: PathBuf,
    pub kind: String,
    pub options: String,
}

pub fn mark_drive_cache_dirty() {
    DRIVE_LIST_DIRTY.store(true, Ordering::Release);
    if let Ok(mut cache) = CACHE.lock() {
        *cache = None;
    }
}

#[allow(dead_code)]
pub fn consume_drive_list_dirty() -> bool {
    DRIVE_LIST_DIRTY.swap(false, Ordering::AcqRel)
}

pub fn parse_mounts(text: &str) -> Vec<Mount> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split(' ');
            Some(Mount {
                device: unescape(fields.next()?),
                path: PathBuf::from(unescape(fields.next()?)),
                kind: fields.next()?.to_string(),
                options: fields.next()?.to_string(),
            })
        })
        .collect()
}

/* Spaces and the like are written as octal numbers there. */
fn unescape(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'\\')
            .then(|| field.get(i + 1..i + 4))
            .flatten()
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match code {
            Some(byte) => {
                out.push(byte);
                i += 4;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn mounts() -> Vec<Mount> {
    std::fs::read_to_string("/proc/self/mounts")
        .map(|text| parse_mounts(&text))
        .unwrap_or_default()
}

/* Real storage, as opposed to the kernel's own and packaged file systems. */
pub fn is_storage(mount: &Mount) -> bool {
    const NETWORK: [&str; 7] = [
        "nfs",
        "nfs4",
        "cifs",
        "smb3",
        "9p",
        "virtiofs",
        "fuse.sshfs",
    ];
    let on_disk = mount.device.starts_with("/dev/")
        && !mount.device.starts_with("/dev/loop")
        && mount.kind != "squashfs";
    on_disk || mount.kind == "zfs" || NETWORK.contains(&mount.kind.as_str())
}

/* What Explorer would show as a drive: no boot partitions or system folders. */
fn is_shown(mount: &Mount) -> bool {
    let places = ["/media", "/run/media", "/mnt", "/home"];
    mount.path == Path::new("/")
        || (is_storage(mount) && places.iter().any(|place| mount.path.starts_with(place)))
}

pub fn mounted_places() -> Vec<PathBuf> {
    let mut places: Vec<PathBuf> = mounts()
        .into_iter()
        .filter(is_shown)
        .map(|mount| mount.path)
        .collect();
    places.dedup();
    places
}

/* The name a drive carries: its label, else what Explorer calls an unnamed one. */
pub fn drive_label(path: &Path) -> Option<String> {
    if path == Path::new("/") {
        return Some("Local Disk (/)".to_string());
    }
    let mount = mounts().into_iter().rfind(|mount| mount.path == path)?;
    let folder = mount.path.file_name()?.to_string_lossy().into_owned();
    Some(if is_shown(&mount) {
        mount_name(&mount.options).unwrap_or(folder)
    } else {
        folder
    })
}

fn mount_name(options: &str) -> Option<String> {
    let name = options
        .split(',')
        .find_map(|option| option.strip_prefix("x-gvfs-name="))?;
    Some(
        crate::core::trash::decode_path(&unescape(name))
            .to_string_lossy()
            .into_owned(),
    )
}

fn is_removable(device: &str) -> bool {
    let Some(name) = Path::new(device).file_name() else {
        return false;
    };
    let block = Path::new("/sys/class/block").join(name);
    let Ok(real) = std::fs::canonicalize(block) else {
        return false;
    };
    [Some(real.as_path()), real.parent()]
        .into_iter()
        .flatten()
        .any(|dir| std::fs::read_to_string(dir.join("removable")).is_ok_and(|v| v.trim() == "1"))
}

pub fn get_drive_infos() -> Vec<DriveInfo> {
    if let Ok(cache) = CACHE.lock()
        && let Some((read, drives)) = cache.as_ref()
        && read.elapsed() < CACHE_DURATION
    {
        return drives.clone();
    }
    let mut drives: Vec<DriveInfo> = Vec::new();
    for mount in mounts().into_iter().filter(is_shown) {
        if drives.iter().any(|drive| drive.path == mount.path) {
            continue;
        }
        let space = get_drive_space(&mount.path);
        drives.push(DriveInfo {
            display: drive_label(&mount.path).unwrap_or_else(|| mount.path.display().to_string()),
            is_removable: is_removable(&mount.device),
            total_space: space.map(|(total, _)| total),
            free_space: space.map(|(_, free)| free),
            device_path: Some(mount.device),
            path: mount.path,
        });
    }
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some((Instant::now(), drives.clone()));
    }
    drives
}

/* Whether this is a drive's own folder, and then whether it can be unplugged. */
pub fn known_drive(path: &Path) -> Option<bool> {
    let cache = CACHE.lock().ok()?;
    let (_, drives) = cache.as_ref()?;
    drives
        .iter()
        .find(|drive| drive.path == path)
        .map(|drive| drive.is_removable)
}

pub fn is_raw_physical_drive_path(_path: &Path) -> bool {
    false
}

/* Wakes the window when something is plugged in, mounted or removed. */
pub fn watch_mounts(changed: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        use std::os::fd::AsRawFd;
        let Ok(file) = std::fs::File::open("/proc/self/mounts") else {
            return;
        };
        loop {
            let mut poll = libc::pollfd {
                fd: file.as_raw_fd(),
                events: libc::POLLPRI | libc::POLLERR,
                revents: 0,
            };
            if unsafe { libc::poll(&mut poll, 1, -1) } < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return;
            }
            mark_drive_cache_dirty();
            changed();
            std::thread::sleep(Duration::from_millis(200));
        }
    });
}

#[cfg(test)]
#[path = "../../../tests/unit/linux_drives.rs"]
mod tests;
