use super::expand_environment_variables;

#[test]
fn expands_environment_variables() {
    if let Ok(appdata) = std::env::var("APPDATA") {
        assert_eq!(expand_environment_variables("%appdata%"), appdata);
    }
    if let Ok(windir) = std::env::var("WINDIR") {
        assert_eq!(expand_environment_variables("%WiNdIr%"), windir);
    }
    assert_eq!(
        expand_environment_variables("%nonexistent%"),
        "%nonexistent%"
    );
    assert_eq!(
        expand_environment_variables("C:\\Windows\\System32"),
        "C:\\Windows\\System32"
    );
    assert_eq!(expand_environment_variables(""), "");
}

#[test]
fn a_percent_sign_in_a_name_is_left_alone() {
    assert_eq!(expand_environment_variables("100% done"), "100% done");
    assert_eq!(expand_environment_variables("50%/a%b"), "50%/a%b");
}

#[cfg(not(windows))]
#[test]
fn the_shells_short_forms_work_in_paths() {
    let home = dirs::home_dir().unwrap().to_string_lossy().into_owned();
    assert_eq!(expand_environment_variables("~"), home);
    assert_eq!(expand_environment_variables("$HOME/a"), format!("{home}/a"));
    assert_eq!(expand_environment_variables("/a/~"), "/a/~");
    assert_eq!(expand_environment_variables("cost $"), "cost $");
}
