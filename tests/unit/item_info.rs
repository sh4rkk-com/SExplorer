use super::*;

#[path = "../common/mod.rs"]
mod common;

#[test]
fn a_folder_tells_its_first_names_and_its_whole_size() {
    let dir = common::Scratch::new("item-info");
    for name in ["b", "a", "C", "d", "e"] {
        std::fs::create_dir(dir.0.join(name)).unwrap();
    }
    dir.file("one.txt", "12345");
    std::fs::write(dir.0.join("a/deep.txt"), "123").unwrap();
    let inside = look_into(&dir.0, PATIENCE, &|| true);
    assert_eq!(inside.folders, "a, b, C, d, ...");
    assert_eq!(inside.files, "one.txt");
    assert_eq!(inside.size, Some(8));
}

#[test]
fn no_size_is_told_when_counting_was_given_up_or_not_allowed() {
    let dir = common::Scratch::new("item-info-stop");
    std::fs::create_dir(dir.0.join("sub")).unwrap();
    assert_eq!(look_into(&dir.0, PATIENCE, &|| false).size, None);
    assert_eq!(
        look_into(&dir.0.join("gone"), PATIENCE, &|| true).size,
        None
    );
}

#[cfg(unix)]
#[test]
fn links_are_not_followed() {
    let dir = common::Scratch::new("item-info-links");
    std::os::unix::fs::symlink(&dir.0, dir.0.join("loop")).unwrap();
    let inside = look_into(&dir.0, PATIENCE, &|| true);
    assert_eq!(inside.files, "loop");
    assert!(inside.size.is_some());
}
