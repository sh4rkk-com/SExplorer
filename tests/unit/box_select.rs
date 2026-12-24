use super::*;

fn paths(names: &[&str]) -> HashSet<PathBuf> {
    names.iter().map(PathBuf::from).collect()
}

#[test]
fn modes_combine_with_the_earlier_selection() {
    let before = paths(&["a", "b"]);
    let covered = || paths(&["b", "c"]);
    assert_eq!(
        combine(BoxMode::Replace, &before, covered()),
        paths(&["b", "c"])
    );
    assert_eq!(
        combine(BoxMode::Add, &before, covered()),
        paths(&["a", "b", "c"])
    );
    assert_eq!(
        combine(BoxMode::Toggle, &before, covered()),
        paths(&["a", "c"])
    );
}

#[test]
fn a_box_covers_every_row_it_touches_but_no_group_header() {
    let rows = || {
        [
            (None, 30.0),
            (Some(0), 20.0),
            (Some(1), 20.0),
            (None, 30.0),
            (Some(2), 20.0),
        ]
        .into_iter()
    };
    assert_eq!(rows_in_box(rows(), 0.0, 35.0, 55.0), vec![0, 1]);
    assert_eq!(rows_in_box(rows(), 0.0, 0.0, 10.0), Vec::<usize>::new());
    assert_eq!(rows_in_box(rows(), 0.0, 0.0, 500.0), vec![0, 1, 2]);
    assert_eq!(rows_in_box(rows(), 0.0, 130.0, 500.0), Vec::<usize>::new());
}

#[test]
fn the_list_scrolls_only_while_the_pointer_is_past_an_edge() {
    assert_eq!(edge_scroll(50.0, 0.0, 100.0, 0.016), 0.0);
    assert!(edge_scroll(-10.0, 0.0, 100.0, 0.016) < 0.0);
    let near = edge_scroll(110.0, 0.0, 100.0, 0.016);
    let far = edge_scroll(160.0, 0.0, 100.0, 0.016);
    assert!(0.0 < near && near < far);
    assert_eq!(
        edge_scroll(9_000.0, 0.0, 100.0, 0.5),
        edge_scroll(20_000.0, 0.0, 100.0, 0.5)
    );
}

#[test]
fn a_view_squeezed_to_nothing_still_takes_the_pointer() {
    let crossed = Rect::from_min_max(egui::pos2(100.0, 50.0), egui::pos2(92.0, 40.0));
    let inside = nearest_inside(crossed, egui::pos2(500.0, 500.0));
    assert_eq!(inside, egui::pos2(100.0, 50.0));
    let normal = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(10.0, 10.0));
    assert_eq!(
        nearest_inside(normal, egui::pos2(-5.0, 20.0)),
        egui::pos2(0.0, 10.0)
    );
}
