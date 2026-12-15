use super::*;
use std::path::PathBuf;

#[test]
fn parses_multiple_paths_and_new_window() {
    let options = parse_args([
        "EdenExplorer.exe",
        "--new-window",
        "C:\\Projects",
        "D:\\Archive",
    ])
    .unwrap();
    assert!(options.new_window);
    assert_eq!(
        options.paths,
        vec![PathBuf::from("C:\\Projects"), PathBuf::from("D:\\Archive")]
    );
}

#[test]
fn allows_dash_prefixed_paths_after_double_dash() {
    let options = parse_args(["EdenExplorer.exe", "--", "-folder"]).unwrap();
    assert_eq!(options.paths, vec![PathBuf::from("-folder")]);
}

#[test]
fn rejects_unknown_options() {
    assert!(matches!(
        parse_args(["EdenExplorer.exe", "--unknown"]).unwrap_err(),
        LaunchError::UnknownOption(_)
    ));
}

#[test]
fn startup_i18n_loads() {
    assert_ne!(LaunchI18n::new().tr("launch-window-not-ready"), "");
}

#[test]
fn normalizes_my_pc_aliases() {
    for alias in [
        "::MY_PC::",
        "file:\\",
        "shell:MyComputerFolder",
        "SHELL:MYCOMPUTERFOLDER",
    ] {
        assert_eq!(
            parse_args(["EdenExplorer.exe", alias]).unwrap().paths,
            vec![PathBuf::from(MY_PC_PATH)]
        );
    }
}

#[test]
fn normalizes_recycle_bin_aliases() {
    for alias in [
        "::RECYCLE_BIN::",
        "shell:RecycleBinFolder",
        "SHELL:RECYCLEBINFOLDER",
    ] {
        assert_eq!(
            parse_args(["EdenExplorer.exe", alias]).unwrap().paths,
            vec![PathBuf::from(MY_RECYCLE_BIN_PATH)]
        );
    }
}

#[test]
fn preserves_normal_directories() {
    let options = parse_args(["EdenExplorer.exe", "C:\\Projects", "D:\\Archive"]).unwrap();
    assert_eq!(
        options.paths,
        vec![PathBuf::from("C:\\Projects"), PathBuf::from("D:\\Archive")]
    );
}

#[test]
fn normalizes_virtual_paths_before_directory_validation() {
    let options = parse_args(["EdenExplorer.exe", "file:\\", "shell:RecycleBinFolder"]).unwrap();
    assert_eq!(
        existing_directories(&options).unwrap(),
        vec![
            PathBuf::from(MY_PC_PATH),
            PathBuf::from(MY_RECYCLE_BIN_PATH)
        ]
    );
}

#[test]
fn parses_background_and_quit() {
    let options = parse_args(["SExplorer.exe", "--background"]).unwrap();
    assert!(options.background && !options.quit && options.paths.is_empty());
    let options = parse_args(["SExplorer.exe", "--quit"]).unwrap();
    assert!(options.quit && !options.background);
}

#[test]
fn a_plain_launch_is_forwarded_as_an_open_with_no_folders() {
    assert_eq!(decode_paths(&encode_paths(&[])), Vec::<PathBuf>::new());
}

#[test]
fn forwarded_folders_arrive_in_order() {
    let dir = std::env::temp_dir();
    let paths = vec![PathBuf::from(MY_HOME_PATH), dir.clone()];
    assert_eq!(decode_paths(&encode_paths(&paths)), paths);
}

#[test]
fn a_forwarded_folder_that_no_longer_exists_is_dropped() {
    let gone = std::env::temp_dir().join("sexplorer-no-such-folder-7c2e");
    assert_eq!(decode_paths(&encode_paths(&[gone])), Vec::<PathBuf>::new());
}

#[test]
fn default_switches_are_read() {
    let read = |arg: &str| parse_args(["SExplorer.exe", arg]).unwrap().set_default;
    assert_eq!(read("--make-default"), Some(true));
    assert_eq!(read("--undo-default"), Some(false));
    assert_eq!(read("--new-window"), None);
}

#[test]
fn a_quoted_drive_root_survives_windows_argument_rules() {
    let options = parse_args(["SExplorer.exe", "C:\""]).unwrap();
    assert_eq!(options.paths, vec![PathBuf::from("C:\\")]);
}
