/* Files on the clipboard as text, the same on Linux and macOS: file: addresses, and the
"copy" or "cut" list Linux file managers exchange. The pasteboard of macOS only needs
the addresses. */
#![cfg_attr(target_os = "macos", allow(dead_code))]

use crate::core::trash::{decode_path, encode_path};
use std::path::{Path, PathBuf};

pub fn uri_of(path: &Path) -> String {
    format!("file://{}", encode_path(path))
}

pub fn parse_uris(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let rest = line.strip_prefix("file:")?;
            /* "file:/path", "file:///path" and "file://host/path" all occur. */
            let path = match rest.strip_prefix("//") {
                Some(rest) => &rest[rest.find('/')?..],
                None => rest,
            };
            path.starts_with('/').then(|| decode_path(path))
        })
        .collect()
}

pub(super) fn text_of(data: Option<Vec<u8>>) -> Option<String> {
    /* Some programs count the zero that ends a text in C as part of it. */
    let text = String::from_utf8(data?).ok()?;
    Some(text.trim_end_matches('\0').to_string())
}

/* The files of a list of addresses, as a drop brings it. */
pub fn files_from(data: Option<Vec<u8>>) -> Vec<PathBuf> {
    text_of(data).map_or_else(Vec::new, |text| parse_uris(&text))
}

pub(crate) fn parse_copied(text: &str) -> Option<(Vec<PathBuf>, bool)> {
    let text = text
        .strip_prefix("x-special/nautilus-clipboard\n")
        .unwrap_or(text);
    let (verb, list) = text.split_once('\n')?;
    let cut = match verb.trim() {
        "cut" => true,
        "copy" => false,
        _ => return None,
    };
    Some((parse_uris(list), cut)).filter(|(paths, _)| !paths.is_empty())
}

#[cfg(test)]
#[path = "../../../../tests/unit/linux_clipboard.rs"]
mod tests;
