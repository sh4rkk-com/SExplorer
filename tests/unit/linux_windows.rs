use super::{Bounds, Rect, free_spot, resize_direction};
use eframe::egui::{ResizeDirection, pos2, vec2};

#[test]
fn a_new_window_steps_aside_and_stays_on_the_screen() {
    let work = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    let at = |x, y| Bounds {
        x,
        y,
        width: 1000,
        height: 700,
    };
    assert_eq!(free_spot(at(100, 100), 26, &[], work), (100, 100));
    let taken = [(100, 100), (126, 126)];
    assert_eq!(free_spot(at(100, 100), 26, &taken, work), (152, 152));
    let corner = [(920, 340)];
    assert_eq!(free_spot(at(920, 340), 26, &corner, work), (0, 0));
}

#[test]
fn edges_resize_but_the_caption_buttons_still_work() {
    let size = vec2(800.0, 600.0);
    let at = |x, y| resize_direction(size, pos2(x, y));
    assert_eq!(at(2.0, 300.0), Some(ResizeDirection::West));
    assert_eq!(at(798.0, 598.0), Some(ResizeDirection::SouthEast));
    assert_eq!(at(400.0, 1.0), Some(ResizeDirection::North));
    assert_eq!(at(400.0, 300.0), None);
    assert_eq!(at(780.0, 3.0), None);
}
