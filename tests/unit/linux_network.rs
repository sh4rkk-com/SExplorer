use super::{is_address, parse_listed, share_name, wants_login};
use crate::core::fs::{EVERYTHING_PATH, NETWORK_PATH};
use crate::core::launch::{is_virtual_path, own_place_above, own_place_named};
use crate::gui::windows::containers::enums::ItemViewerContextAction;
use crate::gui::windows::mainwindow_imp::changes_a_network_place;
use crate::gui::windows::structs::Navigation;
use std::path::{Path, PathBuf};

#[test]
fn only_network_addresses_are_opened_as_places() {
    assert!(is_address(Path::new("smb://nas/media")));
    assert!(is_address(Path::new("SFTP://box")));
    for other in ["https://example.org", "smb://", "/smb/nas", "smb:nas"] {
        assert!(!is_address(Path::new(other)), "{other}");
    }
}

#[test]
fn shares_get_names_people_know() {
    let name = |folder| share_name(folder);
    assert_eq!(
        name("smb-share:server=nas,share=my%20films").as_deref(),
        Some("my films on nas")
    );
    assert_eq!(name("sftp:host=box").as_deref(), Some("box"));
    assert_eq!(name("sftp:host=box,user=me").as_deref(), Some("me on box"));
    assert_eq!(name("mtp:host=Phone"), None);
}

#[test]
fn listed_places_are_read_whatever_the_order_of_their_attributes() {
    let expected = Some(("My NAS".to_string(), PathBuf::from("smb://nas/")));
    for attributes in [
        "standard::display-name=My NAS standard::target-uri=smb://nas/",
        "standard::target-uri=smb://nas/ standard::display-name=My NAS",
    ] {
        let line = format!("network:///nas\t0\t(shortcut)\t{attributes}");
        assert_eq!(parse_listed(&line), expected);
    }
    let share = "smb://nas/media\t0\t(mountable)\tstandard::display-name=media";
    assert_eq!(
        parse_listed(share),
        Some(("media".to_string(), PathBuf::from("smb://nas/media")))
    );
    assert_eq!(parse_listed("network:///x\t0\t(shortcut)\t"), None);
}

#[test]
fn a_missing_password_is_told_from_a_missing_computer() {
    assert!(wants_login("gio: smb://nas/x: Password dialog cancelled"));
    assert!(wants_login("gio: Permission denied"));
    assert!(!wants_login("gio: Failed to mount: No route to host"));
}

#[test]
fn network_and_everything_are_pages_and_up_from_a_share_is_the_network() {
    for place in [NETWORK_PATH, EVERYTHING_PATH] {
        assert!(is_virtual_path(Path::new(place)));
        let mut nav = Navigation::new(PathBuf::from(place));
        assert_eq!(nav.get_parent(), None);
        nav.go_up();
        assert_eq!(nav.current, Path::new(place));
    }
    assert_eq!(own_place_named("network:///"), Some(NETWORK_PATH.into()));
    let mut nav = Navigation::new(PathBuf::from("smb://nas/media"));
    nav.go_up();
    assert_eq!(nav.current, Path::new(NETWORK_PATH));
    assert_eq!(own_place_above(Path::new("/home")), None);
}

#[test]
fn a_whole_share_cannot_be_deleted_cut_or_renamed() {
    let share = PathBuf::from("smb://nas/media");
    let file = PathBuf::from("/tmp/file");
    let delete = |paths| ItemViewerContextAction::Delete {
        paths,
        permanent: false,
    };
    assert!(changes_a_network_place(&delete(vec![
        file.clone(),
        share.clone()
    ])));
    assert!(changes_a_network_place(&ItemViewerContextAction::Cut(
        vec![share.clone()]
    )));
    assert!(changes_a_network_place(
        &ItemViewerContextAction::RenameRequest(share.clone(), "x".into())
    ));
    assert!(!changes_a_network_place(&delete(vec![file])));
    assert!(!changes_a_network_place(&ItemViewerContextAction::Copy(
        vec![share]
    )));
}
