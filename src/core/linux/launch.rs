use super::*;
use crate::core::fs::{EVERYTHING_PATH, NETWORK_PATH};
use crate::core::network::{is_address, share_name, share_root};

/* Nothing waits in memory on Linux, so there is nothing to guard. */
pub struct InstanceGuard;

pub fn system_locale() -> String {
    let value = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty()))
        .unwrap_or_default();
    locale_for(&value).to_string()
}

pub(crate) fn locale_for(value: &str) -> &'static str {
    match value.split(['.', '@']).next().unwrap_or_default() {
        "zh_TW" => "zh-TW",
        "zh_HK" | "zh_MO" => "zh-HK",
        name if name.starts_with("zh") => "zh-CN",
        name if name.starts_with("ja") => "ja-JP",
        name if name.starts_with("id") => "id-ID",
        _ => "en-US",
    }
}

/* Every launch is a window and a process of its own. */
pub fn acquire_or_forward(_paths: &[PathBuf], background: bool) -> Result<Instance, LaunchError> {
    Ok(if background {
        Instance::Done
    } else {
        Instance::Extra
    })
}

pub fn resident_is_running() -> bool {
    false
}

pub fn trim_working_set() {}

/* The places only this system has: they are pages of the window, not folders. */
pub fn is_own_place(path: &Path) -> bool {
    path == Path::new(NETWORK_PATH) || path == Path::new(EVERYTHING_PATH) || is_address(path)
}

/* What other programs and the address bar call them. */
pub fn own_place_named(name: &str) -> Option<PathBuf> {
    let place = match name.trim_end_matches('/').to_lowercase().as_str() {
        "network" | "network:" => NETWORK_PATH,
        "everything" => EVERYTHING_PATH,
        _ => return is_address(Path::new(name)).then(|| PathBuf::from(name)),
    };
    Some(PathBuf::from(place))
}

/* The path a "file:" address stands for. */
pub fn path_of_url(url: &str) -> Option<PathBuf> {
    crate::core::utils::clipboard::parse_uris(url).pop()
}

/* Up from a share or a computer is the Network page rather than the folder it hangs in. */
pub fn own_place_above(path: &Path) -> Option<PathBuf> {
    let on_network = is_address(path) || share_root(path).is_some_and(|root| root == path);
    on_network.then(|| PathBuf::from(NETWORK_PATH))
}

pub fn own_place_name(path: &Path) -> Option<String> {
    if path == Path::new(NETWORK_PATH) {
        return Some("Network".to_string());
    }
    if path == Path::new(EVERYTHING_PATH) {
        return Some("Everything".to_string());
    }
    if is_address(path) {
        return Some(path.to_string_lossy().into_owned());
    }
    share_root(path)
        .filter(|root| root == path)
        .and_then(|root| share_name(&root.file_name()?.to_string_lossy()))
}
