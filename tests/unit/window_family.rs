use super::{Bounds, Request, TabHandoff, ViewHandoff, decode, encode};
use crate::core::fs::MY_HOME_PATH;
use crate::gui::windows::mainwindow_imp::default_directory_settings_snapshot;
use std::path::PathBuf;

fn view(folder: &str) -> ViewHandoff {
    ViewHandoff {
        settings: default_directory_settings_snapshot(PathBuf::from(folder), &Default::default()),
        back: vec![PathBuf::from(MY_HOME_PATH)],
        forward: vec![PathBuf::from("C:\\Windows")],
        selected: vec![PathBuf::from("C:\\Users\\a.txt")],
        search: "notes".into(),
    }
}

#[test]
fn requests_arrive_as_they_were_sent() {
    let tab = TabHandoff {
        primary: view("C:\\Users"),
        split: Some(view("C:\\")),
    };
    let bounds = Bounds {
        x: -1200,
        y: 40,
        width: 1050,
        height: 620,
    };
    for request in [
        Request::Open(Vec::new()),
        Request::Open(vec![PathBuf::from("C:\\"), PathBuf::from(MY_HOME_PATH)]),
        Request::Float {
            tab: tab.clone(),
            bounds,
        },
        Request::AddTab { tab, screen_x: -7 },
        Request::Land,
        Request::Discard,
    ] {
        assert_eq!(decode(&encode(&request).unwrap()), Some(request));
    }
}

#[test]
fn a_message_that_makes_no_sense_is_refused() {
    assert_eq!(decode(&[]), None);
    assert_eq!(decode(&[0xff, 0xff, 0xff]), None);
}
