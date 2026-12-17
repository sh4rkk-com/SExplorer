use super::*;

fn labels(item: &FileItem) -> Vec<&'static str> {
    facts(&egui::Context::default(), item, &mut HashMap::new())
        .into_iter()
        .map(|(label, _)| label)
        .collect()
}

#[test]
fn folder_title_counts_its_items() {
    assert_eq!(folder_title("Docs", 0), "Docs (0 items)");
    assert_eq!(folder_title("Docs", 1), "Docs (1 item)");
    assert_eq!(folder_title("Docs", 14), "Docs (14 items)");
}

#[test]
fn a_drive_shows_its_sizes() {
    let drive = FileItem {
        is_dir: true,
        path: PathBuf::from("C:\\"),
        total_space: Some(2048),
        free_space: Some(1024),
        ..Default::default()
    };
    assert_eq!(labels(&drive), ["Space free", "Total size"]);
}

#[test]
fn a_folder_shows_no_size() {
    let folder = FileItem {
        is_dir: true,
        path: PathBuf::from("C:\\Work\\Docs"),
        file_size: Some(4096),
        modified_time: Some("today".into()),
        ..Default::default()
    };
    assert_eq!(labels(&folder), ["Type", "File location", "Date modified"]);
}

#[test]
fn a_file_shows_its_size() {
    let file = FileItem {
        path: PathBuf::from("C:\\Work\\notes.txt"),
        file_size: Some(8),
        modified_time: Some("today".into()),
        ..Default::default()
    };
    assert_eq!(
        labels(&file),
        ["Type", "Size", "File location", "Date modified"]
    );
}
