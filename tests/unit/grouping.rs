#[path = "../common/mod.rs"]
mod common;

use super::{
    GroupBy, apply_grouping, date_group, default_group_by, folder_key, group_by_for,
    header_row_height, name_group, set_group_by_for, size_group, with_choices,
};
use crate::core::fs::FileItem;
use chrono::NaiveDate;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

#[test]
fn date_groups_match_explorer() {
    /* Monday 2026-12-14. */
    let today = day(2026, 12, 14);
    let label = |d| date_group(Some(d), today).1;
    assert_eq!(label(day(2026, 12, 15)), "In the future");
    assert_eq!(label(day(2026, 12, 14)), "Today");
    assert_eq!(label(day(2026, 12, 13)), "Yesterday");
    assert_eq!(label(day(2026, 12, 8)), "Last week");
    assert_eq!(label(day(2026, 12, 2)), "Earlier this month");
    assert_eq!(label(day(2026, 11, 3)), "Last month");
    assert_eq!(label(day(2026, 2, 1)), "Earlier this year");
    assert_eq!(label(day(2019, 6, 1)), "A long time ago");
    assert_eq!(date_group(None, today).1, "Unspecified");
    /* Thursday: Monday to Tuesday of the same week are "Earlier this week". */
    assert_eq!(
        date_group(Some(day(2026, 12, 15)), day(2026, 12, 17)).1,
        "Earlier this week"
    );
}

#[test]
fn name_and_size_groups() {
    assert_eq!(name_group("apple").1, "A - H");
    assert_eq!(name_group("Kiwi").1, "I - P");
    assert_eq!(name_group("zeta").1, "Q - Z");
    assert_eq!(name_group("2024 report").1, "0 - 9");
    assert_eq!(name_group("_misc").1, "Other");
    assert_eq!(size_group(Some(0)).1, "Empty (0 KB)");
    assert_eq!(size_group(Some(10 * 1024)).1, "Tiny (0 - 16 KB)");
    assert_eq!(size_group(Some(5 * 1024 * 1024)).1, "Medium (1 - 128 MB)");
    assert_eq!(size_group(None).1, "Unspecified");
}

#[test]
fn downloads_groups_by_date_by_default() {
    let downloads = &common::local_path("C:\\Users\\me\\Downloads");
    assert_eq!(
        default_group_by(
            &common::retyped("C:\\Users\\me\\Downloads"),
            Some(downloads)
        ),
        GroupBy::DateModified
    );
    assert_eq!(
        default_group_by(
            &common::local_path("C:\\Users\\me\\Desktop"),
            Some(downloads)
        ),
        GroupBy::None
    );
}

#[test]
fn grouping_keeps_sort_inside_groups_and_hides_collapsed() {
    let file = |name: &str, size: u64| {
        FileItem::new(
            name.to_string(),
            PathBuf::from(name),
            false,
            false,
            None,
            Some(size),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
    };
    let files = vec![
        file("b", 5 * 1024 * 1024),
        file("a", 10),
        file("c", 20),
        file("d", 6 * 1024 * 1024),
    ];
    let mut indices = vec![0, 1, 2, 3];
    let spans = apply_grouping(
        &files,
        &mut indices,
        GroupBy::Size,
        true,
        &HashSet::new(),
        |_| String::new(),
    );
    assert_eq!(indices, vec![1, 2, 0, 3]);
    assert_eq!(
        spans
            .iter()
            .map(|s| (s.label.as_str(), s.start, s.len))
            .collect::<Vec<_>>(),
        vec![("Tiny (0 - 16 KB)", 0, 2), ("Medium (1 - 128 MB)", 2, 2),]
    );

    let collapsed: HashSet<String> = ["Tiny (0 - 16 KB)".to_string()].into();
    let mut indices = vec![0, 1, 2, 3];
    let spans = apply_grouping(
        &files,
        &mut indices,
        GroupBy::Size,
        true,
        &collapsed,
        |_| String::new(),
    );
    assert_eq!(indices, vec![0, 3]);
    assert!(spans[0].collapsed && spans[0].len == 0 && spans[0].total == 2);
    assert_eq!(spans[1].start, 0);
}

#[test]
fn display_rows_interleave_headers() {
    use super::{DisplayRow, GroupSpan, display_rows, header_row_height, row_span};
    let span = |label: &str, start, len| GroupSpan {
        label: label.into(),
        start,
        len,
        total: len,
        collapsed: false,
    };
    let groups = vec![span("Today", 0, 2), span("Yesterday", 2, 1)];
    assert_eq!(
        display_rows(&groups, 3),
        vec![
            DisplayRow::Header(0),
            DisplayRow::Item(0),
            DisplayRow::Item(1),
            DisplayRow::Header(1),
            DisplayRow::Item(2)
        ]
    );
    let (first, second) = (header_row_height(0), header_row_height(1));
    assert_eq!(row_span(&groups, 0, 20.0), 0.0..=first + 20.0);
    assert_eq!(row_span(&groups, 1, 20.0), first + 20.0..=first + 40.0);
    assert_eq!(
        row_span(&groups, 2, 20.0),
        first + 40.0..=first + 40.0 + second + 20.0
    );
    assert_eq!(row_span(&[], 5, 20.0), 100.0..=120.0);
}

#[test]
fn type_groups_are_plural() {
    use super::plural_type_name;
    assert_eq!(plural_type_name("Text Document"), "Text Documents");
    assert_eq!(plural_type_name("File folder"), "File folders");
    assert_eq!(
        plural_type_name("Compressed (zipped) Folder"),
        "Compressed (zipped) Folders"
    );
    assert_eq!(
        plural_type_name("MP4 Video File (VLC)"),
        "MP4 Video Files (VLC)"
    );
    assert_eq!(
        plural_type_name("Adobe Photoshop Image"),
        "Adobe Photoshop Images"
    );
    assert_eq!(plural_type_name("Library"), "Libraries");
    assert_eq!(plural_type_name("Shortcut"), "Shortcuts");
    assert_eq!(
        plural_type_name("Windows Batch File"),
        "Windows Batch Files"
    );
    assert_eq!(plural_type_name("TS File"), "TS Files");
    assert_eq!(plural_type_name("Bookmarks"), "Bookmarks");
    assert_eq!(plural_type_name("Archive Box"), "Archive Boxes");
}

#[test]
fn the_first_group_header_sits_closer_to_the_column_header() {
    use crate::gui::explorer_style::{FIRST_GROUP_HEADER_TRIM, GROUP_HEADER_HEIGHT};
    assert_eq!(
        header_row_height(0),
        GROUP_HEADER_HEIGHT - FIRST_GROUP_HEADER_TRIM
    );
    assert_eq!(header_row_height(1), GROUP_HEADER_HEIGHT);
    assert_eq!(header_row_height(7), GROUP_HEADER_HEIGHT);
}

#[test]
fn a_folder_keeps_its_group_choice_whatever_case_the_path_is_typed_in() {
    let dir = &common::local_path(r"C:\sx-group-memory\Projects");
    set_group_by_for(dir, GroupBy::Type);
    assert_eq!(
        group_by_for(&common::retyped(r"C:\sx-group-memory\Projects")),
        GroupBy::Type
    );
    assert_eq!(
        group_by_for(&common::local_path(r"C:\sx-group-memory\Other")),
        GroupBy::None
    );
}

#[test]
fn picking_the_folder_default_forgets_the_choice() {
    let dir = Path::new(r"C:\sx-group-memory\Reset");
    set_group_by_for(dir, GroupBy::Size);
    set_group_by_for(dir, GroupBy::None);
    let stored = with_choices(|choices| choices.contains_key(&folder_key(dir)));
    assert_eq!(stored, Some(false));
    assert_eq!(group_by_for(dir), GroupBy::None);
}
