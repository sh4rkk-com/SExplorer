#[path = "../common/mod.rs"]
mod common;

use super::*;
use std::path::PathBuf;

#[test]
fn parses_multiple_paths_and_new_window() {
    let options = parse_args([
        "EdenExplorer.exe",
        "--new-window",
        &common::local_path("C:\\Projects").to_string_lossy(),
        &common::local_path("D:\\Archive").to_string_lossy(),
    ])
    .unwrap();
    assert!(options.new_window);
    assert_eq!(
        options.paths,
        vec![
            common::local_path("C:\\Projects"),
            common::local_path("D:\\Archive")
        ]
    );
}

#[cfg(windows)]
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
    let text = LaunchI18n::new().tr_args("launch-mutex-create", &FluentArgs::new());
    assert!(!text.is_empty() && text != "launch-mutex-create");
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
    let options = parse_args([
        "EdenExplorer.exe",
        &common::local_path("C:\\Projects").to_string_lossy(),
        &common::local_path("D:\\Archive").to_string_lossy(),
    ])
    .unwrap();
    assert_eq!(
        options.paths,
        vec![
            common::local_path("C:\\Projects"),
            common::local_path("D:\\Archive")
        ]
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
fn default_switches_are_read() {
    let read = |arg: &str| parse_args(["SExplorer.exe", arg]).unwrap().set_default;
    assert_eq!(read("--make-default"), Some(true));
    assert_eq!(read("--undo-default"), Some(false));
    assert_eq!(read("--new-window"), None);
}

#[cfg(windows)]
#[test]
fn a_quoted_drive_root_survives_windows_argument_rules() {
    let options = parse_args(["SExplorer.exe", "C:\""]).unwrap();
    assert_eq!(options.paths, vec![PathBuf::from("C:\\")]);
}

#[cfg(not(windows))]
#[test]
fn linux_arguments_may_be_uris_relative_or_after_a_double_dash() {
    let read = |args: &[&str]| {
        parse_args(std::iter::once("sexplorer").chain(args.iter().copied())).unwrap()
    };
    let options = read(&[
        "--new-window",
        "file:///home/a%20b",
        "--",
        "/-dash",
        "/quote\"",
    ]);
    assert!(options.new_window);
    assert_eq!(
        options.paths,
        ["/home/a b", "/-dash", "/quote\""].map(PathBuf::from)
    );
    let here = std::env::current_dir().unwrap();
    assert_eq!(read(&["src"]).paths, [here.join("src")]);
    assert!(read(&["--everything"]).everything);
    let search = read(&["--everything", "ext:mp4", "-draft", "size:>1gb"]);
    assert_eq!(search.search, "ext:mp4 -draft size:>1gb");
    assert!(search.paths.is_empty());
    assert_eq!(read(&["--select=/a/b"]).select, Some("/a/b".into()));
}

#[test]
fn a_typed_file_is_opened_and_a_typed_folder_is_browsed() {
    let dir = std::env::temp_dir().join(format!("sx_destination_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Background.png");
    std::fs::write(&file, b"png").unwrap();

    assert_eq!(destination(file.clone()), Destination::Open(file.clone()));
    assert_eq!(destination(dir.clone()), Destination::Browse(dir.clone()));
    assert_eq!(
        destination(PathBuf::from(MY_PC_PATH)),
        Destination::Browse(PathBuf::from(MY_PC_PATH))
    );
    let missing = dir.join("missing.png");
    assert_eq!(destination(missing.clone()), Destination::Browse(missing));

    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn folders_with_names_that_are_no_text_can_be_opened() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let name = OsStr::from_bytes(b"/tmp/caf\xe9");
    let select = OsStr::from_bytes(b"--select=/tmp/caf\xe9");
    let options = super::parse_args([OsStr::new("SExplorer"), select, name]).unwrap();
    assert_eq!(options.paths, [std::path::Path::new(name)]);
    assert_eq!(options.select.as_deref(), Some(std::path::Path::new(name)));
}

#[cfg(not(windows))]
#[test]
fn a_typed_file_address_is_the_path_it_stands_for() {
    assert_eq!(
        path_of_url("file:///home/with%20space"),
        Some(PathBuf::from("/home/with space"))
    );
    for other in ["https://example.org/a", "/home", "file name", "files:/x"] {
        assert_eq!(path_of_url(other), None);
    }
}
