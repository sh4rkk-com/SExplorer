use super::{Bounds, RECT, free_spot};

const SCREEN: RECT = RECT {
    left: 0,
    top: 0,
    right: 1920,
    bottom: 1040,
};

fn window(x: i32, y: i32) -> Bounds {
    Bounds {
        x,
        y,
        width: 1000,
        height: 600,
    }
}

#[test]
fn a_window_on_its_own_stays_where_it_was() {
    assert_eq!(free_spot(window(300, 200), 26, &[], SCREEN), (300, 200));
    let far = [(800, 100)];
    assert_eq!(free_spot(window(300, 200), 26, &far, SCREEN), (300, 200));
}

#[test]
fn each_new_window_steps_past_the_ones_already_there() {
    let mut taken = Vec::new();
    for _ in 0..40 {
        let spot = free_spot(window(300, 200), 26, &taken, SCREEN);
        assert!(!taken.contains(&spot), "{spot:?} is covered");
        assert!(spot.0 + 1000 <= SCREEN.right && spot.1 + 600 <= SCREEN.bottom);
        taken.push(spot);
    }
    assert_eq!(taken[1], (326, 226));
}
