use super::{apps_for_mime, installed_apps, mime_for_extension};

#[test]
fn file_types_are_mime_types_as_on_linux() {
    assert_eq!(mime_for_extension("png").as_deref(), Some("image/png"));
    assert_eq!(
        mime_for_extension("PDF").as_deref(),
        Some("application/pdf")
    );
    assert_eq!(mime_for_extension("no-such-extension-here"), None);
}

/* Every Mac has Preview and TextEdit. */
#[test]
fn the_apps_for_a_type_come_from_launchservices() {
    let names = |mime| -> Vec<String> {
        apps_for_mime(mime)
            .into_iter()
            .map(|app| app.name)
            .collect()
    };
    assert!(names("image/png").iter().any(|name| name == "Preview"));
    assert!(names("text/plain").iter().any(|name| name == "TextEdit"));
    assert!(apps_for_mime("application/x-no-such-type").is_empty());
    let all = installed_apps();
    assert!(
        all.iter()
            .any(|app| app.path == std::path::Path::new("/System/Applications/TextEdit.app"))
    );
    assert!(
        all.windows(2)
            .all(|pair| pair[0].name.to_lowercase() <= pair[1].name.to_lowercase())
    );
}
