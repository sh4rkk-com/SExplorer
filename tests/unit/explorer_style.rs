use super::{density_for, nav_pane_width_from};

#[test]
fn compact_view_tightens_every_list() {
    let (normal, compact) = (density_for(false), density_for(true));
    assert!(compact.details_row < normal.details_row);
    assert!(compact.nav_row < normal.nav_row);
    assert!(compact.recent_row < normal.recent_row);
}

#[test]
fn navigation_pane_width_follows_explorer() {
    assert_eq!(
        nav_pane_width_from(&[0xbe, 0, 0, 0, 1, 0, 0, 0]),
        Some(190.0)
    );
    assert_eq!(nav_pane_width_from(&[0, 0, 0, 0]), None);
    assert_eq!(nav_pane_width_from(&[0xff; 4]), None);
    assert_eq!(nav_pane_width_from(&[0xbe]), None);
}
