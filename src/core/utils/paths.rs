/* How paths compare. Windows ignores case and a trailing backslash; elsewhere two names
that differ in case are two different items. */

use std::path::Path;

#[cfg(windows)]
pub fn path_key(path: &Path) -> String {
    path.to_string_lossy().trim_end_matches('\\').to_lowercase()
}

#[cfg(not(windows))]
pub fn path_key(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.trim_end_matches('/') {
        "" => text.into_owned(),
        trimmed => trimmed.to_string(),
    }
}

#[cfg(windows)]
pub fn same_path(a: &Path, b: &Path) -> bool {
    path_key(a) == path_key(b)
}

/* By parts, so that names that are no valid text are told apart as well. */
#[cfg(not(windows))]
pub fn same_path(a: &Path, b: &Path) -> bool {
    a.components().eq(b.components())
}

#[cfg(windows)]
pub fn path_within(child: &Path, parent: &Path) -> bool {
    let (child, parent) = (path_key(child), path_key(parent));
    child
        .strip_prefix(&parent)
        .is_some_and(|rest| rest.starts_with('\\'))
}

#[cfg(not(windows))]
pub fn path_within(child: &Path, parent: &Path) -> bool {
    child.starts_with(parent) && !same_path(child, parent)
}

#[cfg(windows)]
pub fn same_volume(a: &Path, b: &Path) -> bool {
    let volume = |path: &Path| match path.components().next()? {
        std::path::Component::Prefix(prefix) => {
            Some(prefix.as_os_str().to_string_lossy().to_lowercase())
        }
        _ => None,
    };
    volume(a).is_some_and(|volume_a| volume(b) == Some(volume_a))
}

/* A mounted drive is a folder like any other, so the file system says where one ends. What is
taken is the link itself, but a folder reached through a link lies where the link leads. */
#[cfg(not(windows))]
pub fn same_volume(source: &Path, target_dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let from = std::fs::symlink_metadata(source).map(|meta| meta.dev());
    let to = std::fs::metadata(target_dir).map(|meta| meta.dev());
    matches!((from, to), (Ok(from), Ok(to)) if from == to)
}

#[cfg(all(test, not(windows)))]
#[path = "../../../tests/unit/linux_paths.rs"]
mod tests;
