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
