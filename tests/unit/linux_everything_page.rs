use super::moved_row;
use crate::core::everything::Results;
use crate::core::everything::index::{Found, Index, NONE, flag};
use std::sync::{Arc, RwLock};

fn list_of(names: &[&str]) -> Results {
    let mut index = Index::default();
    let entry = |name: &str, flags| Found {
        name: name.as_bytes().to_vec(),
        flags,
        size: 0,
        modified: None,
    };
    let root = index.push(NONE, &entry("/", flag::FOLDER)).unwrap();
    let ids = names
        .iter()
        .map(|name| index.push(root, &entry(name, 0)).unwrap())
        .collect();
    index.arrange();
    Results {
        ids,
        index: Arc::new(RwLock::new(index)),
        ..Results::default()
    }
}

#[test]
fn the_list_stays_at_the_same_file_when_others_come_before_it() {
    let old = list_of(&["b", "c", "d"]);
    let grown = Results {
        ids: vec![9, old.ids[0], old.ids[1], old.ids[2]],
        index: Arc::clone(&old.index),
        ..Results::default()
    };
    assert_eq!(moved_row(&old, &grown, 1), Some(2));
    let rebuilt = list_of(&["a", "a2", "b", "c"]);
    assert_eq!(moved_row(&old, &rebuilt, 1), Some(3));
    assert_eq!(moved_row(&old, &rebuilt, 2), None);
    assert_eq!(moved_row(&old, &rebuilt, 50), None);
}
