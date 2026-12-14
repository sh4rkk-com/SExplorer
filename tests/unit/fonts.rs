use super::{get_font_path, system_font_file};

#[test]
fn an_installed_font_is_found_by_its_family_name() {
    let path = system_font_file("Segoe UI").expect("Segoe UI ships with Windows");
    assert!(path.is_file());
    assert!(
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("segoeui.ttf"))
    );
}

#[test]
fn a_family_name_is_matched_whatever_its_case() {
    let file_name = |path: Option<std::path::PathBuf>| {
        path.and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
    };
    assert_eq!(
        file_name(get_font_path("segoe ui")),
        file_name(system_font_file("Segoe UI"))
    );
}

#[test]
fn an_unknown_font_is_not_found() {
    assert_eq!(system_font_file("No Such Font 4f1c"), None);
    assert_eq!(get_font_path("No Such Font 4f1c"), None);
}
