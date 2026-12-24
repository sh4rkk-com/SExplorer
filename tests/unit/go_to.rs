use super::*;

fn folder(title: &str, detail: &str) -> Entry {
    Entry {
        title: title.to_string(),
        detail: detail.to_string(),
        target: Target::Folder(PathBuf::from(detail)),
    }
}

#[test]
fn a_folders_own_name_beats_the_path_it_lies_in() {
    let entries = [
        folder("a", "/home/me/music/a"),
        folder("Music", "/home/me/Music"),
        folder("b", "/srv/b"),
    ];
    let found = find("music", &entries);
    let titles: Vec<&str> = found.iter().map(|entry| entry.title.as_str()).collect();
    assert_eq!(titles, ["Music", "a"]);
    assert_eq!(find("", &entries).len(), 3);
}

#[cfg(not(windows))]
#[test]
fn a_typed_path_is_its_folder_and_the_letters_after_it() {
    let home = Path::new("/home/me");
    let split = |text| typed_path(text, Some(home));
    let is = |folder: &str, letters: &str| Some((PathBuf::from(folder), letters.to_string()));
    assert_eq!(split("~/Pic"), is("/home/me/", "Pic"));
    assert_eq!(split("~"), is("/home/", "me"));
    assert_eq!(split("/"), is("/", ""));
    assert_eq!(split("/usr/sh"), is("/usr/", "sh"));
    assert_eq!(split("pictures"), None);
    assert_eq!(split("~other/x"), None);
}

#[test]
fn every_offered_command_is_a_shortcut_with_a_text() {
    let i18n = I18n::new("en-US");
    for index in COMMANDS {
        let key = HOTKEYS[*index].1;
        assert_ne!(i18n.tr(key), key);
    }
}
