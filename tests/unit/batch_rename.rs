use super::*;
use crate::core::utils::files::name_taken;
use std::fs;

#[path = "../common/mod.rs"]
mod common;

fn item(path: &Path) -> Item {
    Item {
        path: path.to_path_buf(),
        is_dir: path.is_dir(),
        date: "2026-12-24".to_string(),
    }
}

fn items(names: &[&str]) -> Vec<Item> {
    names
        .iter()
        .map(|name| item(&Path::new("/d").join(name)))
        .collect()
}

fn new_names(names: &[&str], recipe: &Recipe) -> Vec<String> {
    plan(&items(names), recipe, |_| true, |_, _| false)
        .unwrap()
        .iter()
        .map(|change| {
            change
                .to
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn pattern(text: &str) -> Recipe {
    Recipe {
        pattern: text.to_string(),
        ..Recipe::default()
    }
}

#[test]
fn a_plain_name_gets_numbers_like_in_explorer() {
    assert_eq!(
        new_names(&["a.jpg", "b.png", "c"], &pattern("Trip")),
        ["Trip (1).jpg", "Trip (2).png", "Trip (3)"]
    );
    assert_eq!(new_names(&["a.jpg"], &pattern("Trip")), ["Trip.jpg"]);
}

#[test]
fn tags_are_filled_in_and_other_braces_stay() {
    let recipe = Recipe {
        start: 9,
        ..pattern("{date} {nnn} {name} {n} {no} {")
    };
    assert_eq!(
        new_names(&["x.txt", "é.txt"], &recipe),
        [
            "2026-12-24 009 x 9 {no} {.txt",
            "2026-12-24 010 é 10 {no} {.txt"
        ]
    );
}

#[test]
fn finding_and_replacing_leaves_the_extension_alone() {
    let mut recipe = Recipe {
        find: "TXT".into(),
        replace: "$1".into(),
        ..Recipe::default()
    };
    assert_eq!(new_names(&["txt a.txt"], &recipe), ["$1 a.txt"]);
    recipe.with_extension = true;
    assert_eq!(new_names(&["txt a.txt"], &recipe), ["$1 a.$1"]);
    recipe.match_case = true;
    assert_eq!(new_names(&["txt a.txt"], &recipe), ["txt a.txt"]);
    let recipe = Recipe {
        find: r"(\w+) - (\w+)".into(),
        replace: "$2 - $1".into(),
        regex: true,
        ..Recipe::default()
    };
    assert_eq!(new_names(&["one - two.mp3"], &recipe), ["two - one.mp3"]);
    let broken = Recipe {
        find: "(".into(),
        regex: true,
        ..Recipe::default()
    };
    assert!(plan(&items(&["a"]), &broken, |_| true, |_, _| false).is_err());
}

#[test]
fn letters_change_case() {
    let with = |case| Recipe {
        case,
        ..Recipe::default()
    };
    assert_eq!(
        new_names(&["don't STOP me.TXT"], &with(LetterCase::Title)),
        ["Don't Stop Me.TXT"]
    );
    assert_eq!(new_names(&["Ab.TXT"], &with(LetterCase::Lower)), ["ab.TXT"]);
    assert_eq!(new_names(&["Ab.txt"], &with(LetterCase::Upper)), ["AB.txt"]);
}

#[test]
fn names_that_cannot_be_given_are_marked() {
    let all = items(&["a.txt", "b.txt", "c.txt"]);
    let same = Recipe {
        find: "[ab]".into(),
        replace: "x".into(),
        regex: true,
        ..Recipe::default()
    };
    let changes = plan(&all, &same, |_| true, |_, _| false).unwrap();
    let problems: Vec<_> = changes.iter().map(|change| change.problem).collect();
    assert_eq!(problems, [Some(Problem::Twice), Some(Problem::Twice), None]);

    let onto_unchanged = Recipe {
        find: "a".into(),
        replace: "c".into(),
        ..Recipe::default()
    };
    let changes = plan(&all, &onto_unchanged, |_| true, |_, _| false).unwrap();
    assert_eq!(changes[0].problem, Some(Problem::Twice));

    let changes = plan(&all[..1], &pattern("z"), |_| true, |_, _| true).unwrap();
    assert_eq!(changes[0].problem, Some(Problem::Taken));
    let changes = plan(
        &all[..1],
        &pattern("a/b"),
        |n| !n.contains('/'),
        |_, _| false,
    )
    .unwrap();
    assert_eq!(changes[0].problem, Some(Problem::NotAllowed));
    let changes = plan(&all[..1], &pattern(" "), |_| true, |_, _| false).unwrap();
    assert_eq!(changes[0].problem, Some(Problem::NotAllowed));
}

fn change(from: &Path, to: &Path) -> Change {
    Change {
        from: from.to_path_buf(),
        to: to.to_path_buf(),
        problem: None,
    }
}

#[test]
fn chains_rings_and_nested_items_end_up_right_and_come_back() {
    let dir = common::Scratch::new("batch-rename");
    let at = |name: &str| dir.0.join(name);
    for name in ["1", "2", "3", "x", "y", "z"] {
        fs::write(at(name), name).unwrap();
    }
    fs::create_dir(at("sub")).unwrap();
    fs::write(at("sub/in"), "in").unwrap();
    let changes = [
        change(&at("1"), &at("2")),
        change(&at("2"), &at("3")),
        change(&at("3"), &at("4")),
        change(&at("x"), &at("y")),
        change(&at("y"), &at("z")),
        change(&at("z"), &at("x")),
        change(&at("sub"), &at("bus")),
        change(&at("sub/in"), &at("sub/out")),
    ];
    let steps = steps_for(&changes);
    perform(&steps).unwrap();
    let read = |name: &str| fs::read_to_string(at(name)).unwrap_or_default();
    assert_eq!(
        ["2", "3", "4", "y", "z", "x", "bus/out"].map(read),
        ["1", "2", "3", "x", "y", "z", "in"]
    );
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 7);

    perform(&backwards(&steps)).unwrap();
    assert_eq!(
        ["1", "2", "3", "x", "y", "z", "sub/in"].map(read),
        ["1", "2", "3", "x", "y", "z", "in"]
    );
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 7);
}

#[test]
fn a_step_that_fails_takes_the_others_back() {
    let dir = common::Scratch::new("batch-rename-fail");
    let at = |name: &str| dir.0.join(name);
    for name in ["a", "b", "taken"] {
        fs::write(at(name), name).unwrap();
    }
    let steps = [(at("a"), at("a2")), (at("b"), at("taken"))];
    assert!(perform(&steps).is_err());
    assert_eq!(fs::read_to_string(at("a")).unwrap(), "a");
    assert_eq!(fs::read_to_string(at("b")).unwrap(), "b");
    assert_eq!(fs::read_to_string(at("taken")).unwrap(), "taken");
    assert!(name_taken(&at("a"), &at("taken")));
    assert!(!name_taken(&at("a"), &at("free")));
}
