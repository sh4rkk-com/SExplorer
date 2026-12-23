#[path = "../common/mod.rs"]
mod common;

use super::{NameQuery, SearchRequest, location_below, start_search};
use crate::core::fs::DateStyle;
use std::path::Path;
use std::time::Duration;

fn matches(query: &str, name: &str) -> bool {
    NameQuery::new(query).matches(name)
}

#[test]
fn words_match_anywhere_in_any_case_and_order() {
    assert!(matches("breakfast", "Breakfast 2 (Prod. @sh4rk).wav"));
    assert!(matches("wav breakfast", "Breakfast.wav"));
    assert!(matches("ΚΑΦΕΣ", "πρωινός καφες.txt"));
    assert!(!matches("breakfast", "B r e a k f a s t.wav"));
    assert!(!matches("breakfast lunch", "Breakfast.wav"));
}

#[test]
fn wildcards_describe_the_whole_name() {
    assert!(matches("*.wav", "Breakfast.WAV"));
    assert!(!matches("*.wav", "Breakfast.wav.txt"));
    assert!(matches("b?t*", "bat song.mp3"));
    assert!(matches("*a*b*", "xxaxxabyy"));
    assert!(!matches("?", ""));
}

#[test]
fn finds_files_in_subfolders_and_then_ends() {
    let root = std::env::temp_dir().join(format!("sexplorer-search-{}", std::process::id()));
    let deep = root.join("one").join("two");
    std::fs::create_dir_all(&deep).unwrap();
    for path in [
        root.join("Song.wav"),
        deep.join("my song.mp3"),
        deep.join("other.txt"),
    ] {
        std::fs::write(path, "x").unwrap();
    }
    let request = SearchRequest {
        folder: root.clone(),
        query: "song".into(),
        include_hidden: false,
    };
    let (_search, rx) = start_search(request, DateStyle::default(), true, || {});
    let mut found = Vec::new();
    while let Ok(item) = rx.recv_timeout(Duration::from_secs(10)) {
        found.push(item.name);
    }
    std::fs::remove_dir_all(&root).unwrap();
    assert_eq!(found, ["Song.wav", "my song.mp3"]);
}

#[test]
fn location_is_relative_to_the_searched_folder() {
    let root = &common::local_path("A:\\Music");
    let nested = common::local_path("A:\\Music\\Adds\\x.wav");
    let deep = location_below(&nested, root);
    assert_eq!(deep, Some(Path::new("Adds")));
    assert_eq!(
        location_below(&common::local_path("A:\\Music\\x.wav"), root),
        Some(Path::new(""))
    );
    assert_eq!(location_below(&common::local_path("B:\\x.wav"), root), None);
}
