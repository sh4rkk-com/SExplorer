use super::*;
use egui::Key;

fn span(start: usize, len: usize) -> GroupSpan {
    GroupSpan {
        label: format!("from {start}"),
        start,
        len,
        total: len,
        collapsed: false,
    }
}

fn layout(size: GalleryThumbnailSize, count: usize, groups: &[GroupSpan]) -> (Layout, Metrics) {
    let m = metrics(size, 500.0);
    let layout = build_layout(count, &vec![1; count], groups, &m, 500.0, 300.0, 0);
    (layout, m)
}

fn walk(layout: &Layout, m: &Metrics, from: usize, keys: &[Key]) -> usize {
    keys.iter().fold(from, |at, &key| {
        grid_step(layout, m.flow, 200.0, key, at).unwrap_or(at)
    })
}

#[test]
fn up_and_down_keep_the_column_across_groups() {
    /* Four icons a row: a group of six (4 + 2) and one of five (4 + 1). */
    let (layout, m) = layout(GalleryThumbnailSize::Large, 11, &[span(0, 6), span(6, 5)]);
    assert_eq!(layout.columns, 4);
    assert_eq!(walk(&layout, &m, 1, &[Key::ArrowDown]), 5);
    assert_eq!(walk(&layout, &m, 5, &[Key::ArrowDown]), 7);
    assert_eq!(walk(&layout, &m, 7, &[Key::ArrowUp]), 5);
    assert_eq!(walk(&layout, &m, 3, &[Key::ArrowDown]), 5);
    assert_eq!(walk(&layout, &m, 10, &[Key::ArrowDown]), 10);
    assert_eq!(walk(&layout, &m, 5, &[Key::ArrowRight]), 6);
    assert_eq!(walk(&layout, &m, 0, &[Key::ArrowUp, Key::ArrowLeft]), 0);
}

#[test]
fn page_keys_go_by_what_the_view_shows() {
    let (layout, m) = layout(GalleryThumbnailSize::Large, 40, &[]);
    let row = layout.bands[1].0 - layout.bands[0].0;
    let page = grid_step(&layout, m.flow, row * 2.0, Key::PageDown, 1);
    assert_eq!(page, Some(9));
    assert_eq!(
        grid_step(&layout, m.flow, row * 2.0, Key::PageUp, 9),
        Some(1)
    );
    assert_eq!(
        grid_step(&layout, m.flow, 1.0, Key::PageDown, 0),
        Some(4),
        "a page is never less than a row"
    );
    assert_eq!(walk(&layout, &m, 7, &[Key::End]), 39);
    assert_eq!(walk(&layout, &m, 7, &[Key::Home]), 0);
}

#[test]
fn the_list_runs_down_its_columns() {
    let (layout, m) = layout(GalleryThumbnailSize::List, 30, &[]);
    let height = layout.columns;
    assert_eq!(walk(&layout, &m, 0, &[Key::ArrowDown]), 1);
    assert_eq!(walk(&layout, &m, 2, &[Key::ArrowRight]), 2 + height);
    assert_eq!(walk(&layout, &m, 2 + height, &[Key::ArrowLeft]), 2);
    assert_eq!(walk(&layout, &m, 2, &[Key::ArrowLeft]), 2);
    assert_eq!(walk(&layout, &m, height - 1, &[Key::ArrowRight; 9]), 29);
}

#[test]
fn no_key_leads_out_of_any_view() {
    use GalleryThumbnailSize as S;
    let keys = [
        Key::ArrowUp,
        Key::ArrowDown,
        Key::ArrowLeft,
        Key::ArrowRight,
        Key::PageUp,
        Key::PageDown,
        Key::Home,
        Key::End,
    ];
    for size in [
        S::ExtraLarge,
        S::Small,
        S::ExtraSmall,
        S::List,
        S::Tiles,
        S::Content,
    ] {
        for groups in [vec![], vec![span(0, 5), span(5, 0), span(5, 9)]] {
            let (layout, m) = layout(size, 14, &groups);
            for from in 0..14 {
                for key in keys {
                    assert!(grid_step(&layout, m.flow, 100.0, key, from).is_none_or(|to| to < 14));
                }
            }
        }
        let (empty, m) = layout(size, 0, &[]);
        assert_eq!(grid_step(&empty, m.flow, 100.0, Key::ArrowDown, 0), None);
    }
}
