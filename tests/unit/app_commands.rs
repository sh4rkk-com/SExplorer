use super::{Place, applies, commands_for, manifest_verbs, split_icon_location, types_of};
use std::path::{Path, PathBuf};

const MANIFEST: &str = r#"<Package>
  <desktop4:Extension Category="windows.fileExplorerContextMenus">
    <desktop4:FileExplorerContextMenus>
      <!-- <desktop5:ItemType Type=".old"><desktop5:Verb Id="Old" Clsid="0" /></desktop5:ItemType> -->
      <desktop5:ItemType Type="*">
        <desktop5:Verb Id="Send" Clsid="160a73d9-5263-41b8-b9c7-930db8da5d5c" />
      </desktop5:ItemType>
      <desktop5:ItemType Type='Directory\Background'>
        <desktop5:Verb Clsid='{6351E20C-35FA-4BE3-98FB-4CABF1363E12}' Id='Here'/>
      </desktop5:ItemType>
    </desktop4:FileExplorerContextMenus>
  </desktop4:Extension>
  <other:Verb Id="Elsewhere" Clsid="1" />
</Package>"#;

#[test]
fn manifest_commands_keep_their_item_types() {
    let verbs: Vec<(String, String)> = manifest_verbs(MANIFEST)
        .into_iter()
        .map(|verb| (verb.item_type, verb.clsid))
        .collect();
    assert_eq!(
        verbs,
        vec![
            (
                "*".to_string(),
                "160a73d9-5263-41b8-b9c7-930db8da5d5c".to_string()
            ),
            (
                "Directory\\Background".to_string(),
                "6351E20C-35FA-4BE3-98FB-4CABF1363E12".to_string()
            ),
        ]
    );
}

#[test]
fn a_command_must_fit_the_whole_selection() {
    let photo = types_of(Path::new("C:/d/Photo.JPG"), false);
    let folder = types_of(Path::new("C:/d/Trips"), true);
    assert!(applies("*", &[photo.clone()]));
    assert!(applies(".jpg", &[photo.clone()]));
    assert!(applies("Directory", &[folder.clone()]));
    assert!(!applies("*", &[photo, folder]));
    assert!(!applies("*", &[]));
}

#[test]
fn icon_locations_split_into_file_and_index() {
    assert_eq!(
        split_icon_location("\"C:\\a, b\\app.exe\",-101"),
        ("C:\\a, b\\app.exe".to_string(), -101)
    );
    assert_eq!(
        split_icon_location("C:\\app\\icon.ico"),
        ("C:\\app\\icon.ico".to_string(), 0)
    );
}

/* Lists this PC's real commands: cargo test app_menu -- --ignored --nocapture
SEXPLORER_MENU_PATH picks the item; SEXPLORER_MENU_RUN runs the command with that label. */
#[test]
#[ignore]
fn app_menu_of_this_pc() {
    let path = std::env::var_os("SEXPLORER_MENU_PATH").map(PathBuf::from);
    let path = path.unwrap_or_else(|| PathBuf::from("C:\\Windows\\win.ini"));
    let started = std::time::Instant::now();
    let mut shown = 0;
    let mut ran = false;
    while started.elapsed().as_secs() < 12 {
        let rows = commands_for(&[path.clone()], Place::Items, || {});
        for row in &rows[shown..] {
            println!(
                "{:>5} ms  {} icon={} enabled={} children={:?}",
                started.elapsed().as_millis(),
                row.label,
                row.icon_rgba.is_some(),
                row.enabled,
                row.children.iter().map(|c| &c.label).collect::<Vec<_>>()
            );
        }
        if let Some(wanted) = std::env::var("SEXPLORER_MENU_RUN").ok().filter(|_| !ran) {
            let all = rows.iter().chain(rows.iter().flat_map(|row| &row.children));
            if let Some(command) = all.into_iter().find(|command| command.label == wanted) {
                println!("running {wanted}");
                super::run(command);
                ran = true;
            }
        }
        shown = rows.len();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
