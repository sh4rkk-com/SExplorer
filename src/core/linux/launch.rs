use super::*;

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
