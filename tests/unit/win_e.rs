use super::{KeyVerdict, WinE};

#[test]
fn holding_win_e_opens_once_and_hides_every_e_from_windows() {
    let mut keys = WinE::default();
    assert_eq!(keys.e_pressed(0, || true), KeyVerdict::Open);
    assert_eq!(keys.e_pressed(1000, || true), KeyVerdict::Swallow);
    /* Win let go first: the rest of this press is still not typing. */
    assert_eq!(keys.e_pressed(1030, || false), KeyVerdict::Swallow);
    assert_eq!(keys.e_released(), KeyVerdict::Swallow);
    assert_eq!(keys.e_pressed(1100, || true), KeyVerdict::Open);
}

#[test]
fn a_missed_release_does_not_block_the_next_press() {
    let mut keys = WinE::default();
    assert_eq!(keys.e_pressed(u32::MAX - 10, || true), KeyVerdict::Open);
    assert_eq!(keys.e_pressed(3000, || true), KeyVerdict::Open);
}

#[test]
fn typing_an_e_is_left_alone() {
    let mut keys = WinE::default();
    assert_eq!(keys.e_pressed(0, || false), KeyVerdict::Pass);
    assert_eq!(keys.e_released(), KeyVerdict::Pass);
}
