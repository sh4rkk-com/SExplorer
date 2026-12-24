use super::{Art, Kind, kind_of, rgba};
use std::path::Path;

#[test]
fn icons_render_at_the_asked_size_and_are_not_empty() {
    for art in [Art::FolderFull, Art::Everything, Art::File(Kind::Picture)] {
        let pixels = rgba(art, 32).expect("the drawing is valid");
        assert_eq!(pixels.len(), 32 * 32 * 4);
        assert!(pixels.chunks(4).any(|pixel| pixel[3] == 255));
    }
}

#[test]
fn the_kind_follows_the_extension_without_regard_to_case() {
    assert!(matches!(kind_of(Path::new("/a/B.JPG")), Kind::Picture));
    assert!(matches!(kind_of(Path::new("/a/b.tar.gz")), Kind::Archive));
}

#[cfg(target_os = "macos")]
#[test]
fn the_app_icon_leaves_the_margin_macos_icons_have() {
    let size = 1024;
    let pixels = super::app_icon(size).expect("the drawing is valid");
    let drawn: Vec<(u32, u32)> = pixels
        .chunks(4)
        .enumerate()
        .filter(|(_, pixel)| pixel[3] > 0)
        .map(|(at, _)| (at as u32 % size, at as u32 / size))
        .collect();
    let left = drawn.iter().map(|at| at.0).min().unwrap();
    let right = drawn.iter().map(|at| at.0).max().unwrap() + 1;
    let top = drawn.iter().map(|at| at.1).min().unwrap();
    let bottom = drawn.iter().map(|at| at.1).max().unwrap() + 1;
    let widest = (right - left).max(bottom - top);
    assert!((820..=828).contains(&widest), "{widest}");
    /* Centred, to within a pixel or two. */
    assert!((left as i32 - (size - right) as i32).abs() <= 2);
    assert!((top as i32 - (size - bottom) as i32).abs() <= 2);
}
