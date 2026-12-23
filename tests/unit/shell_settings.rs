use super::{
    app_mode_is_light, expand_env, is_protected_system_file, launch_folder_for, new_item_name,
    resolve_start_path, shell_new_command_args, split_command_line,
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

#[test]
fn a_new_item_path_with_spaces_reaches_its_command_as_one_argument() {
    let target = Path::new(r"C:\New folder\New shortcut.lnk");
    assert_eq!(
        shell_new_command_args(
            r"C:\Windows\System32\rundll32.exe appwiz.cpl,NewLinkHere %1",
            target
        ),
        vec![
            r"C:\Windows\System32\rundll32.exe".to_string(),
            "appwiz.cpl,NewLinkHere".to_string(),
            r"C:\New folder\New shortcut.lnk".to_string(),
        ]
    );
}

#[test]
fn a_quoted_placeholder_is_still_one_argument() {
    let target = Path::new(r"C:\a b\c d.txt");
    assert_eq!(
        shell_new_command_args(r#""C:\Program Files\Tool\tool.exe" /new "%1""#, target),
        vec![
            r"C:\Program Files\Tool\tool.exe".to_string(),
            "/new".to_string(),
            r"C:\a b\c d.txt".to_string(),
        ]
    );
}

#[test]
fn the_window_is_light_or_dark_as_windows_app_mode_says() {
    assert!(!app_mode_is_light(Some(0)));
    assert!(app_mode_is_light(Some(1)));
    assert!(app_mode_is_light(None));
}

#[cfg(windows)]
#[test]
fn images_use_the_windows_picture_icon_whatever_app_opens_them() {
    use super::windows_picture_icon;
    let png = "C:\\WINDOWS\\System32\\imageres.dll,-83";
    assert_eq!(
        windows_picture_icon(Some(png)),
        ("C:\\WINDOWS\\System32\\imageres.dll".to_string(), -83)
    );
    let general = ("imageres.dll".to_string(), -72);
    assert_eq!(windows_picture_icon(None), general);
    assert_eq!(
        windows_picture_icon(Some("C:\\Apps\\viewer.exe,3")),
        general
    );
}
