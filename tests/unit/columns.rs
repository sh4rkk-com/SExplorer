use super::ItemViewerColumnState;
use super::ItemViewerHeaderColumn::{Modified, Name, Size, Type};

#[test]
fn a_column_moves_among_the_others_and_never_before_the_name() {
    let mut columns = ItemViewerColumnState::default();
    let shown = |columns: &ItemViewerColumnState| columns.visible_order(false, false);
    assert_eq!(shown(&columns), [Name, Modified, Type, Size]);

    assert!(!columns.move_column(false, false, Modified, -1));
    assert!(!columns.move_column(false, false, Size, 1));
    assert!(!columns.move_column(false, false, Name, 1));
    assert!(columns.move_column(false, false, Size, -1));
    assert_eq!(shown(&columns), [Name, Modified, Size, Type]);

    assert!(columns.move_column_to_edge(false, false, Type, true));
    assert_eq!(shown(&columns), [Name, Type, Modified, Size]);
    assert!(columns.move_column_to_edge(false, false, Type, false));
    assert_eq!(shown(&columns), [Name, Modified, Size, Type]);
}

#[test]
fn a_column_moves_past_one_that_is_not_on_screen() {
    /* This PC has no Type column, though it is in the saved order. */
    let mut columns = ItemViewerColumnState::default();
    let before = columns.visible_order(true, false);
    let last = *before.last().unwrap();
    assert!(columns.move_column(true, false, last, -1));
    let after = columns.visible_order(true, false);
    assert_ne!(before, after);
    assert_eq!(after[0], Name);
    assert_eq!(after[1], last);
}
