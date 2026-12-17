use super::{entries, with_e, without_e};
use std::path::Path;

#[test]
fn every_command_quotes_the_exe_and_stays_in_the_user_hive() {
    let list = entries(Path::new("D:\\My Apps\\SExplorer.exe"));
    let commands: Vec<_> = list
        .iter()
        .filter(|entry| entry.value.contains("SExplorer.exe"))
        .collect();
    assert_eq!(commands.len(), 3);
    assert!(
        commands
            .iter()
            .all(|entry| entry.value.starts_with("\"D:\\My Apps\\SExplorer.exe\""))
    );
    assert!(list.iter().all(|entry| entry.key.starts_with("Software\\")));
}

#[test]
fn folders_and_drives_pass_on_what_was_opened() {
    let list = entries(Path::new("C:\\SExplorer.exe"));
    for class in ["Directory", "Drive"] {
        let key = format!("Software\\Classes\\{class}\\shell\\sexplorer\\command");
        let entry = list.iter().find(|entry| entry.key == key).unwrap();
        assert!(entry.value.ends_with("\"%1\""));
    }
}

#[test]
fn file_explorers_own_icons_are_left_alone() {
    let list = entries(Path::new("C:\\SExplorer.exe"));
    assert!(list.iter().all(|entry| !entry.key.contains("CLSID")));
}

#[test]
fn turning_off_win_e_keeps_other_disabled_letters() {
    assert_eq!(with_e(None).as_deref(), Some("E"));
    assert_eq!(with_e(Some("RS")).as_deref(), Some("RSE"));
    assert_eq!(with_e(Some("Re")), None);
    assert_eq!(without_e("RSE").as_deref(), Some("RS"));
    assert_eq!(without_e("E"), None);
}
