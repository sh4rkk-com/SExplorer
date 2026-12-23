/* The Network page: shares that are connected, computers that announce themselves, and
addresses such as smb://server/share.

GVfs, which every GTK desktop runs, does the connecting. A connected share is an ordinary
folder below `gvfs_root`, so everything past that point is plain file work. All calls here can
wait for another computer and belong on a thread. */

use crate::core::desktop_entries as desktop;
use crate::core::drives;
use crate::core::file_dialogs as dialogs;
use crate::core::fs::{FileItem, NETWORK_PATH};
use crossbeam_channel::Sender;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

const SCHEMES: [&str; 9] = [
    "smb", "sftp", "ssh", "ftp", "ftps", "dav", "davs", "nfs", "afp",
];
/* What GVfs calls its folders for network places; it also has some for phones and cameras. */
const SHARE_KINDS: [&str; 7] = [
    "smb-share",
    "sftp",
    "ftp",
    "ftps",
    "dav",
    "nfs",
    "afp-volume",
];

/* Addresses that turned out to be a folder on this computer now, for the window. */
static ARRIVALS: Mutex<Vec<(PathBuf, PathBuf)>> = Mutex::new(Vec::new());

pub fn is_address(path: &Path) -> bool {
    path.to_str()
        .and_then(|text| text.split_once("://"))
        .is_some_and(|(scheme, rest)| {
            !rest.is_empty()
                && SCHEMES
                    .iter()
                    .any(|known| scheme.eq_ignore_ascii_case(known))
        })
}

/* Asked for with every icon that is drawn, so it is worked out once. */
fn gvfs_root() -> Option<&'static Path> {
    static ROOT: LazyLock<Option<PathBuf>> =
        LazyLock::new(|| Some(dirs::runtime_dir()?.join("gvfs")));
    ROOT.as_deref()
}

/* The connected share this path lies in. */
pub fn share_root(path: &Path) -> Option<PathBuf> {
    let root = gvfs_root()?;
    let share = path.strip_prefix(root).ok()?.components().next()?;
    Some(root.join(share))
}

/* "smb-share:server=nas,share=media" is called "media on nas". */
pub fn share_name(folder: &str) -> Option<String> {
    let (kind, details) = folder.split_once(':')?;
    if !SHARE_KINDS.contains(&kind) {
        return None;
    }
    let detail = |wanted: &str| {
        details
            .split(',')
            .filter_map(|part| part.split_once('='))
            .find(|(key, _)| *key == wanted)
            .map(|(_, value)| {
                crate::core::trash::decode_path(value)
                    .to_string_lossy()
                    .into_owned()
            })
    };
    let host = detail("server").or_else(|| detail("host"))?;
    let part = detail("share")
        .or_else(|| detail("volume"))
        .or_else(|| detail("user"));
    Some(match part {
        Some(part) => format!("{part} on {host}"),
        None => host,
    })
}

fn place(name: String, path: PathBuf) -> FileItem {
    FileItem {
        name,
        path,
        is_dir: true,
        ..FileItem::default()
    }
}

fn gio(arguments: &[&OsStr]) -> std::io::Result<std::process::Output> {
    Command::new("gio")
        .args(arguments)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .output()
}

/* Lists the Network page or what a computer offers. */
pub fn list(path: &Path, found: &Sender<FileItem>) {
    if path == Path::new(NETWORK_PATH) {
        connected(found);
        browse(OsStr::new("network:///"), found);
    } else {
        connect(path, found);
    }
}

fn connected(found: &Sender<FileItem>) {
    let shares = gvfs_root()
        .and_then(|root| std::fs::read_dir(root).ok())
        .into_iter()
        .flatten()
        .flatten();
    for share in shares {
        if let Some(name) = share_name(&share.file_name().to_string_lossy()) {
            let _ = found.send(place(name, share.path()));
        }
    }
    for mount in drives::mounts().into_iter().filter(drives::is_network) {
        let name = format!("{} ({})", mount.device, mount.path.display());
        let _ = found.send(place(name, mount.path));
    }
}

fn browse(address: &OsStr, found: &Sender<FileItem>) {
    let attributes = OsStr::new("standard::display-name,standard::target-uri");
    let arguments = ["list", "-u", "-a"].map(OsStr::new);
    let output = gio(&[
        arguments[0],
        arguments[1],
        arguments[2],
        attributes,
        address,
    ]);
    let Ok(output) = output else { return };
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        if let Some((name, target)) = parse_listed(line) {
            let _ = found.send(place(name, target));
        }
    }
}

/* A line of `gio list -u`: the address, size and type, then the attributes that were asked
for, in no fixed order. Only names have spaces in them. */
pub fn parse_listed(line: &str) -> Option<(String, PathBuf)> {
    let own = line.split('\t').next()?;
    let attribute = |name: &str| {
        let (_, rest) = line.split_once(&format!("standard::{name}="))?;
        let end = rest.find(" standard::").unwrap_or(rest.len());
        Some(rest[..end].trim().to_string()).filter(|value| !value.is_empty())
    };
    let target = PathBuf::from(attribute("target-uri").unwrap_or_else(|| own.to_string()));
    if !is_address(&target) {
        return None;
    }
    let name = attribute("display-name").unwrap_or_else(|| target.to_string_lossy().into_owned());
    Some((name, target))
}

fn local_folder(address: &Path) -> Option<PathBuf> {
    let output = gio(&[OsStr::new("info"), address.as_os_str()]).ok()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let local = text
        .lines()
        .find_map(|line| line.strip_prefix("local path: "))
        .map(PathBuf::from)?;
    if local.is_file() {
        return local.parent().map(Path::to_path_buf);
    }
    local.is_dir().then_some(local)
}

fn arrive(address: &Path, folder: PathBuf) {
    if let Ok(mut arrivals) = ARRIVALS.lock() {
        arrivals.push((address.to_path_buf(), folder));
    }
}

pub fn take_arrivals() -> Vec<(PathBuf, PathBuf)> {
    ARRIVALS
        .lock()
        .map(|mut arrivals| std::mem::take(&mut *arrivals))
        .unwrap_or_default()
}

fn connect(address: &Path, found: &Sender<FileItem>) {
    if let Some(folder) = local_folder(address) {
        return arrive(address, folder);
    }
    let failure = match gio(&[OsStr::new("mount"), address.as_os_str()]) {
        Ok(output) if output.status.success() => None,
        Ok(output) => Some(String::from_utf8_lossy(&output.stderr).trim().to_string()),
        Err(err) => Some(format!(
            "{err}. Network places need GVfs and its gio command."
        )),
    };
    match failure {
        Some(text) if wants_login(&text) => return log_in(address),
        Some(text) if !text.contains("already mounted") => {
            return dialogs::tell(&format!("Could not open {}", address.display()), text);
        }
        _ => {}
    }
    match local_folder(address) {
        Some(folder) => arrive(address, folder),
        None => browse(address.as_os_str(), found),
    }
}

pub fn wants_login(failure: &str) -> bool {
    let failure = failure.to_lowercase();
    ["password", "authentication", "login", "permission denied"]
        .iter()
        .any(|word| failure.contains(word))
}

/* Name and password are typed into a terminal, where `gio mount` asks for them. The page
goes on to the folder once that has worked. */
fn log_in(address: &Path) {
    const LONGEST_WAIT: Duration = Duration::from_secs(180);
    let script = "gio mount \"$1\" || { printf 'Press Enter to close. '; read -r _; }";
    let arguments = [
        "/bin/sh".into(),
        "-c".into(),
        script.into(),
        "sh".into(),
        address.as_os_str().to_os_string(),
    ];
    if let Err(err) = desktop::start_in_terminal(&arguments, None) {
        return dialogs::tell("Could not ask for the password", err.to_string());
    }
    let begun = Instant::now();
    while begun.elapsed() < LONGEST_WAIT {
        std::thread::sleep(Duration::from_secs(1));
        if let Some(folder) = local_folder(address) {
            return arrive(address, folder);
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/linux_network.rs"]
mod tests;
