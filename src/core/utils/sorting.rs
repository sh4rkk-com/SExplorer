use crate::core::fs::FileItem;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering::{Equal, Greater, Less};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(PartialEq, Clone, Copy, Debug, Serialize, Deserialize)]
pub enum SortColumn {
    Name,
    Size,
    Modified,
    Created,
    Type,
    Deleted,
    OriginalDirectory,
    // NOTE: appended last so existing serialized variant indices stay stable.
    Tags,
}

#[derive(PartialEq, Clone, Copy, Debug, Serialize, Deserialize)]
pub struct SortKey {
    pub column: SortColumn,
    pub ascending: bool,
}

pub fn sort_files_by_keys(
    files: &mut Vec<FileItem>,
    keys: &[SortKey],
    tag_counts: &HashMap<PathBuf, usize>,
) {
    let mut named: Vec<(Vec<u8>, FileItem)> = files
        .drain(..)
        .map(|file| (name_sort_key(&file.name), file))
        .collect();
    named.sort_by(|(a_name, a), (b_name, b)| {
        if a.is_dir != b.is_dir {
            return if a.is_dir { Less } else { Greater };
        }

        for key in keys {
            let ord = match key.column {
                SortColumn::Name => a_name.cmp(b_name),
                SortColumn::Size => a.file_size.unwrap_or(0).cmp(&b.file_size.unwrap_or(0)),
                SortColumn::Modified => a.modified_time_raw.cmp(&b.modified_time_raw),
                SortColumn::Created => a.created_time_raw.cmp(&b.created_time_raw),
                SortColumn::Deleted => a.deleted_time_raw.cmp(&b.deleted_time_raw),
                SortColumn::OriginalDirectory => a.original_directory.cmp(&b.original_directory),
                SortColumn::Tags => tag_counts
                    .get(&a.path)
                    .copied()
                    .unwrap_or(0)
                    .cmp(&tag_counts.get(&b.path).copied().unwrap_or(0)),
                SortColumn::Type => match (a.is_dir, b.is_dir) {
                    (true, false) => Less,
                    (false, true) => Greater,
                    (true, true) => a_name.cmp(b_name),
                    (false, false) => {
                        let a_ext = a
                            .path
                            .extension()
                            .and_then(|s| s.to_str())
                            .unwrap_or("")
                            .to_lowercase();
                        let b_ext = b
                            .path
                            .extension()
                            .and_then(|s| s.to_str())
                            .unwrap_or("")
                            .to_lowercase();
                        a_ext.cmp(&b_ext)
                    }
                },
            };

            if ord != Equal {
                return if key.ascending { ord } else { ord.reverse() };
            }
        }

        a_name.cmp(b_name)
    });
    files.extend(named.into_iter().map(|(_, file)| file));
}

#[cfg(windows)]
#[path = "windows/sorting.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/sorting.rs"]
mod native;
pub use native::name_sort_key;

#[cfg(test)]
#[path = "../../../tests/unit/sorting.rs"]
mod tests;
