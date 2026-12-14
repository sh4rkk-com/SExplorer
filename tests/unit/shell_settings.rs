use super::{
    expand_env, is_protected_system_file, launch_folder_for, new_item_name, resolve_start_path,
    split_command_line,
};
use crate::core::fs::{MY_HOME_PATH, MY_PC_PATH};
use std::path::{Path, PathBuf};

#[test]
fn protected_files_need_hidden_and_system() {
    assert!(is_protected_system_file(0x2 | 0x4));
    assert!(is_protected_system_file(0x2 | 0x4 | 0x20));
    assert!(!is_protected_system_file(0x2));
    assert!(!is_protected_system_file(0x4));
}

#[test]
fn shell_new_commands_split_like_windows() {
    assert_eq!(
        split_command_line("\"C:\\Program Files\\App\\app.exe\" /new \"C:\\a b\\New.txt\""),
        vec![
            "C:\\Program Files\\App\\app.exe",
            "/new",
            "C:\\a b\\New.txt"
        ]
    );
    assert_eq!(expand_env("%1 stays"), "%1 stays");
    assert_eq!(expand_env("100%"), "100%");
}

#[test]
fn new_item_names_count_up() {
    let dir = std::env::temp_dir().join(format!("sx_shellnew_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let first = new_item_name(&dir, "New Text Document", ".txt");
    assert_eq!(first.file_name().unwrap(), "New Text Document.txt");
    std::fs::write(&first, []).unwrap();
    let second = new_item_name(&dir, "New Text Document", ".txt");
    assert_eq!(second.file_name().unwrap(), "New Text Document (2).txt");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn new_windows_open_where_explorer_is_set_to_open() {
    let downloads = || Some(PathBuf::from(r"C:\Users\me\Downloads"));
    let onedrive = || Some(PathBuf::from(r"C:\Users\me\OneDrive"));
    assert_eq!(
        launch_folder_for(None, downloads(), onedrive()),
        PathBuf::from(MY_HOME_PATH)
    );
    assert_eq!(
        launch_folder_for(Some(2), downloads(), onedrive()),
        PathBuf::from(MY_HOME_PATH)
    );
    assert_eq!(
        launch_folder_for(Some(1), downloads(), onedrive()),
        PathBuf::from(MY_PC_PATH)
    );
    assert_eq!(
        launch_folder_for(Some(3), downloads(), onedrive()),
        downloads().unwrap()
    );
    assert_eq!(
        launch_folder_for(Some(4), downloads(), onedrive()),
        onedrive().unwrap()
    );
}

#[test]
fn a_missing_launch_folder_falls_back_to_home() {
    assert_eq!(
        launch_folder_for(Some(3), None, None),
        PathBuf::from(MY_HOME_PATH)
    );
    assert_eq!(
        launch_folder_for(Some(4), None, None),
        PathBuf::from(MY_HOME_PATH)
    );
}

#[test]
fn a_start_folder_picked_in_settings_wins_over_explorer() {
    let picked = Path::new(r"D:\Work");
    assert_eq!(resolve_start_path(picked), picked.to_path_buf());
}
