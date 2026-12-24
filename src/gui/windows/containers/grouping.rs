/* File Explorer's "Group by": the folder's items are split into labelled groups
(Today, Yesterday, ...), each shown under a collapsible header. Grouping only
reorders the visible indices so every group is contiguous; the sort the user
picked still orders items inside each group. */

use crate::core::fs::FileItem;
use chrono::{Datelike, Duration, Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GroupBy {
    None,
    Name,
    DateModified,
    Type,
    Size,
    DateCreated,
}

impl GroupBy {
    pub const MENU: [(GroupBy, &'static str); 6] = [
        (GroupBy::Name, "Name"),
        (GroupBy::DateModified, "Date modified"),
        (GroupBy::Type, "Type"),
        (GroupBy::Size, "Size"),
        (GroupBy::DateCreated, "Date created"),
        (GroupBy::None, "(None)"),
    ];

    pub fn is_date(self) -> bool {
        matches!(self, GroupBy::DateModified | GroupBy::DateCreated)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupSpan {
    pub label: String,
    /* Range into the grouped visible indices. Collapsed groups keep their label
    and total but contribute no visible items. */
    pub start: usize,
    pub len: usize,
    pub total: usize,
    pub collapsed: bool,
}

/* The user's Group-by choice per folder, kept across restarts in its own file
(see core::indexer); folders without one use Explorer's default (Downloads groups
by date modified, the rest not at all). Like Explorer, the choice belongs to the
folder, so every tab and window showing it agrees. Keys ignore case and trailing
separators, as Windows paths do. Unit tests never touch the user's file. */
static CHOICES: Mutex<Option<HashMap<String, GroupBy>>> = Mutex::new(None);

fn folder_key(dir: &Path) -> String {
    crate::core::utils::paths::path_key(dir)
}

fn with_choices<R>(f: impl FnOnce(&mut HashMap<String, GroupBy>) -> R) -> Option<R> {
    let mut guard = CHOICES.lock().ok()?;
    let choices = guard.get_or_insert_with(|| {
        if cfg!(test) {
            HashMap::new()
        } else {
            crate::core::indexer::load_folder_groups()
                .into_iter()
                .collect()
        }
    });
    Some(f(choices))
}

fn save_choices(choices: &HashMap<String, GroupBy>) {
    if cfg!(test) {
        return;
    }
    let mut entries: Vec<(String, GroupBy)> =
        choices.iter().map(|(dir, by)| (dir.clone(), *by)).collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    if let Err(err) = crate::core::indexer::save_folder_groups(entries) {
        eprintln!("Could not save Group by choices: {err}");
    }
}

pub fn group_by_for(dir: &Path) -> GroupBy {
    with_choices(|choices| choices.get(&folder_key(dir)).copied())
        .flatten()
        .unwrap_or_else(|| folder_default_group_by(dir))
}

pub fn folder_default_group_by(dir: &Path) -> GroupBy {
    default_group_by(dir, dirs::download_dir().as_deref())
}

/* Other SExplorer windows save to the same file; an empty or unreadable one is
ignored rather than taken as "nothing chosen". */
pub fn reload_group_choices() {
    if cfg!(test) {
        return;
    }
    let saved = crate::core::indexer::load_folder_groups();
    if !saved.is_empty() {
        with_choices(|choices| *choices = saved.into_iter().collect());
    }
}

/* Picking the folder's own default forgets the choice, so the file only holds
folders the user actually changed. */
pub fn set_group_by_for(dir: &Path, by: GroupBy) {
    let is_default = by == folder_default_group_by(dir);
    reload_group_choices();
    with_choices(|choices| {
        let changed = if is_default {
            choices.remove(&folder_key(dir)).is_some()
        } else {
            choices.insert(folder_key(dir), by) != Some(by)
        };
        if changed {
            save_choices(choices);
        }
    });
}

pub fn forget_all_group_choices() {
    with_choices(|choices| {
        if !choices.is_empty() {
            choices.clear();
            save_choices(choices);
        }
    });
}

pub(crate) fn default_group_by(dir: &Path, downloads: Option<&Path>) -> GroupBy {
    if downloads.is_some_and(|d| crate::core::utils::paths::same_path(d, dir)) {
        GroupBy::DateModified
    } else {
        GroupBy::None
    }
}

/* Rank (for ordering) and label of the group one item belongs to. */
pub fn group_of(file: &FileItem, by: GroupBy, today: NaiveDate, type_label: &str) -> (u32, String) {
    match by {
        GroupBy::None => (0, String::new()),
        GroupBy::Name => name_group(&file.name),
        GroupBy::DateModified => {
            date_group(file.modified_time_raw.and_then(filetime_to_date), today)
        }
        GroupBy::DateCreated => date_group(file.created_time_raw.and_then(filetime_to_date), today),
        GroupBy::Type => (0, plural_type_name(type_label)),
        GroupBy::Size => size_group(if file.is_dir { None } else { file.file_size }),
    }
}

pub(crate) fn name_group(name: &str) -> (u32, String) {
    let first = name.chars().next().map(|c| c.to_ascii_uppercase());
    match first {
        Some('0'..='9') => (0, "0 - 9".into()),
        Some('A'..='H') => (1, "A - H".into()),
        Some('I'..='P') => (2, "I - P".into()),
        Some('Q'..='Z') => (3, "Q - Z".into()),
        _ => (4, "Other".into()),
    }
}

/* Ranks run newest first; ascending order reverses them. */
pub(crate) fn date_group(date: Option<NaiveDate>, today: NaiveDate) -> (u32, String) {
    let Some(date) = date else {
        return (9, "Unspecified".into());
    };
    let week_start = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let last_week_start = week_start - Duration::days(7);
    let month_start = today.with_day(1).unwrap_or(today);
    let last_month_start = (month_start - Duration::days(1))
        .with_day(1)
        .unwrap_or(month_start);
    let year_start = NaiveDate::from_ymd_opt(today.year(), 1, 1).unwrap_or(today);
    let (rank, label) = if date > today {
        (0, "In the future")
    } else if date == today {
        (1, "Today")
    } else if date == today - Duration::days(1) {
        (2, "Yesterday")
    } else if date >= week_start {
        (3, "Earlier this week")
    } else if date >= last_week_start {
        (4, "Last week")
    } else if date >= month_start {
        (5, "Earlier this month")
    } else if date >= last_month_start {
        (6, "Last month")
    } else if date >= year_start {
        (7, "Earlier this year")
    } else {
        (8, "A long time ago")
    };
    (rank, label.into())
}

pub(crate) fn size_group(size: Option<u64>) -> (u32, String) {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * KB;
    const GB: u64 = 1024 * MB;
    let (rank, label) = match size {
        None => (7, "Unspecified"),
        Some(0) => (0, "Empty (0 KB)"),
        Some(s) if s <= 16 * KB => (1, "Tiny (0 - 16 KB)"),
        Some(s) if s <= MB => (2, "Small (16 KB - 1 MB)"),
        Some(s) if s <= 128 * MB => (3, "Medium (1 - 128 MB)"),
        Some(s) if s <= GB => (4, "Large (128 MB - 1 GB)"),
        Some(s) if s <= 4 * GB => (5, "Huge (1 - 4 GB)"),
        Some(_) => (6, "Gigantic (> 4 GB)"),
    };
    (rank, label.into())
}

pub(crate) fn filetime_to_date(filetime: i64) -> Option<NaiveDate> {
    const TICKS_PER_SECOND: i64 = 10_000_000;
    const EPOCH_DIFFERENCE_SECONDS: i64 = 11_644_473_600;
    let unix = filetime / TICKS_PER_SECOND - EPOCH_DIFFERENCE_SECONDS;
    Local
        .timestamp_opt(unix, 0)
        .single()
        .map(|t| t.date_naive())
}

/* Reorders `indices` so each group is contiguous (stable, so the current sort
holds inside a group) and returns the groups in display order. Collapsed groups
are removed from `indices`. Date groups list newest first unless `ascending`;
the other kinds list A to Z unless descending. */
pub fn apply_grouping(
    files: &[FileItem],
    indices: &mut Vec<usize>,
    by: GroupBy,
    ascending: bool,
    collapsed: &std::collections::HashSet<String>,
    mut type_label: impl FnMut(&FileItem) -> String,
) -> Vec<GroupSpan> {
    if by == GroupBy::None || indices.is_empty() {
        return Vec::new();
    }
    let today = Local::now().date_naive();
    let mut keyed: Vec<(u32, String, usize)> = indices
        .iter()
        .map(|&i| {
            let label = if by == GroupBy::Type {
                type_label(&files[i])
            } else {
                String::new()
            };
            let (rank, group) = group_of(&files[i], by, today, &label);
            (rank, group, i)
        })
        .collect();
    let reverse = if by.is_date() { ascending } else { !ascending };
    keyed.sort_by(|a, b| {
        let order =
            a.0.cmp(&b.0)
                .then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
        if reverse { order.reverse() } else { order }
    });

    let mut spans: Vec<GroupSpan> = Vec::new();
    indices.clear();
    for (_, label, i) in keyed {
        if spans.last().is_none_or(|s| s.label != label) {
            let is_collapsed = collapsed.contains(&label);
            spans.push(GroupSpan {
                label,
                start: indices.len(),
                len: 0,
                total: 0,
                collapsed: is_collapsed,
            });
        }
        let span = spans.last_mut().expect("a span was just pushed");
        span.total += 1;
        if !span.collapsed {
            indices.push(i);
            span.len += 1;
        }
    }
    spans
}

/* A Type group holds every item of that type, so its header is plural:
"Text Documents", "File folders", "MP4 Video Files (VLC)". The last word
before any trailing bracket takes the plural. */
pub(crate) fn plural_type_name(name: &str) -> String {
    let name = name.trim();
    let (head, tail) = match name.rfind(" (") {
        Some(i) if name.ends_with(')') => name.split_at(i),
        _ => (name, ""),
    };
    let start = head.rfind(' ').map_or(0, |i| i + 1);
    let (before, word) = head.split_at(start);
    if word.is_empty() || !word.chars().last().is_some_and(|c| c.is_alphabetic()) {
        return name.to_string();
    }
    let lower = word.to_lowercase();
    let plural = if lower.ends_with('s')
        || lower.ends_with('x')
        || lower.ends_with("ch")
        || lower.ends_with("sh")
    {
        if lower.ends_with("ss")
            || lower.ends_with('x')
            || lower.ends_with("ch")
            || lower.ends_with("sh")
        {
            format!("{word}es")
        } else {
            word.to_string()
        }
    } else if lower.ends_with('y')
        && !lower.ends_with("ay")
        && !lower.ends_with("ey")
        && !lower.ends_with("oy")
        && !lower.ends_with("uy")
    {
        let stem: String = word.chars().take(word.chars().count() - 1).collect();
        format!("{stem}ies")
    } else {
        format!("{word}s")
    };
    format!("{before}{plural}{tail}")
}

/* Rows of a list that shows group headers between its items. */
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayRow {
    Header(usize),
    Item(usize),
}

pub fn display_rows(groups: &[GroupSpan], item_count: usize) -> Vec<DisplayRow> {
    if groups.is_empty() {
        return (0..item_count).map(DisplayRow::Item).collect();
    }
    let mut rows = Vec::with_capacity(item_count + groups.len());
    for (g, span) in groups.iter().enumerate() {
        rows.push(DisplayRow::Header(g));
        rows.extend((span.start..span.start + span.len).map(DisplayRow::Item));
    }
    rows
}

pub fn header_row_height(group: usize) -> f32 {
    use crate::gui::explorer_style::{FIRST_GROUP_HEADER_TRIM, GROUP_HEADER_HEIGHT};
    if group == 0 {
        GROUP_HEADER_HEIGHT - FIRST_GROUP_HEADER_TRIM
    } else {
        GROUP_HEADER_HEIGHT
    }
}

/* Where a visible item is in a list with group headers. The first item of a group brings
its header along, so scrolling up to it shows what it belongs to. */
pub fn row_span(groups: &[GroupSpan], position: usize, row_height: f32) -> egui::Rangef {
    let headers = groups.iter().take_while(|group| group.start <= position);
    let above: f32 = (0..headers.clone().count()).map(header_row_height).sum();
    let top = above + position as f32 * row_height;
    let own_header = headers
        .enumerate()
        .last()
        .filter(|(_, group)| group.start == position)
        .map_or(0.0, |(index, _)| header_row_height(index));
    egui::Rangef::new(top - own_header, top + row_height)
}

#[cfg(test)]
#[path = "../../../../tests/unit/grouping.rs"]
mod tests;
