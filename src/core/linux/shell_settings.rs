use super::*;
use crate::core::desktop_entries as desktop;
#[cfg(target_os = "linux")]
use crate::core::desktop_entries::gsetting;

/* Explorer keeps these in the registry; without one every setting has its default. */
pub fn explorer_dword(_name: &str) -> Option<u32> {
    None
}

/* System Settings > Appearance. */
#[cfg(target_os = "macos")]
pub fn windows_app_mode_is_light() -> bool {
    app_mode_is_light(Some(u32::from(!crate::core::apple::is_dark_mode())))
}

/* The desktop's light or dark choice, else what the name of its theme says. */
#[cfg(target_os = "linux")]
pub fn windows_app_mode_is_light() -> bool {
    let schemas = [
        ("org.x.apps.portal", "color-scheme"),
        ("org.gnome.desktop.interface", "color-scheme"),
    ];
    for (schema, key) in schemas {
        match gsetting(schema, key).as_deref() {
            Some("prefer-dark") => return app_mode_is_light(Some(0)),
            Some("prefer-light") => return app_mode_is_light(Some(1)),
            _ => {}
        }
    }
    let theme = gsetting("org.cinnamon.desktop.interface", "gtk-theme")
        .or_else(|| gsetting("org.gnome.desktop.interface", "gtk-theme"))
        .unwrap_or_default();
    app_mode_is_light(theme.to_lowercase().contains("dark").then_some(0))
}

pub fn never_shows_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["lnk", "url", "desktop"].contains(&e.to_ascii_lowercase().as_str()))
}

/* Linux names mean what they say: an extension is part of the name and stays visible. */
pub(super) fn hides_known_extensions() -> bool {
    false
}

pub(super) fn is_registered_type(_path: &Path) -> bool {
    false
}

pub fn perceived_kind(path: &Path) -> PerceivedKind {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    match desktop::type_from_name(&name) {
        Some(kind) if kind.starts_with("image/") => PerceivedKind::Image,
        Some(kind) if kind.starts_with("video/") => PerceivedKind::Video,
        _ => PerceivedKind::Other,
    }
}

pub fn explorer_nav_pane_sizer() -> Option<Vec<u8>> {
    None
}

pub fn typed_paths() -> Vec<String> {
    Vec::new()
}

/* The New menu: what Windows offers everywhere, then the files in the Templates folder. */
pub fn shell_new_entries() -> Vec<ShellNewEntry> {
    let entry = |extension: &str, type_name: &str, template| ShellNewEntry {
        extension: extension.to_string(),
        type_name: type_name.to_string(),
        template,
    };
    /* An empty zip archive is just its closing record. */
    let mut zip = b"PK\x05\x06".to_vec();
    zip.resize(22, 0);
    let mut entries = vec![
        entry(".txt", "Text Document", ShellNewTemplate::Empty),
        entry(".md", "Markdown Document", ShellNewTemplate::Empty),
        entry(
            ".sh",
            "Shell Script",
            ShellNewTemplate::Data(b"#!/bin/sh\n".to_vec()),
        ),
        entry(
            ".zip",
            "Compressed (zipped) Folder",
            ShellNewTemplate::Data(zip),
        ),
    ];
    let templates = dirs::template_dir().filter(|dir| Some(dir) != dirs::home_dir().as_ref());
    if let Some(files) = templates.and_then(|dir| std::fs::read_dir(dir).ok()) {
        for path in files.flatten().map(|file| file.path()) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if path.is_file() && !name.starts_with('.') {
                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                let extension = path
                    .extension()
                    .map(|e| format!(".{}", e.to_string_lossy()))
                    .unwrap_or_default();
                entries.push(entry(
                    &extension,
                    &stem,
                    ShellNewTemplate::File(path.clone()),
                ));
            }
        }
    }
    entries.sort_by_key(|e| e.type_name.to_lowercase());
    entries
}

pub(super) fn extension_for_type_name(_type_name: &str) -> Option<String> {
    None
}

/* The window asks where the shortcut leads; see `create_shortcut`. */
pub fn start_shortcut_wizard(dir: &Path) -> std::io::Result<()> {
    crate::core::file_dialogs::ask_shortcut_target(dir);
    Ok(())
}

/* A shortcut here is a symbolic link, which every program follows. */
pub fn create_shortcut(dir: &Path, target: &str) -> std::io::Result<PathBuf> {
    let typed = crate::core::utils::expand_environment_variables(target.trim());
    let source = dir.join(typed);
    if !source.exists() {
        return Err(std::io::Error::other(format!(
            "{} does not exist",
            source.display()
        )));
    }
    let name = source
        .file_name()
        .map_or_else(|| "Shortcut".into(), |name| name.to_string_lossy());
    let link = new_item_name(dir, &format!("{name} - Shortcut"), "");
    std::os::unix::fs::symlink(&source, &link)?;
    Ok(link)
}

pub fn set_wallpaper(path: &Path) -> std::io::Result<()> {
    let uri = format!("file://{}", crate::core::trash::encode_path(path));
    let mut set = false;
    for (schema, key) in [
        ("org.cinnamon.desktop.background", "picture-uri"),
        ("org.gnome.desktop.background", "picture-uri"),
        ("org.gnome.desktop.background", "picture-uri-dark"),
    ] {
        set |= std::process::Command::new("gsettings")
            .args(["set", schema, key, &uri])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
    }
    if set {
        Ok(())
    } else {
        Err(std::io::Error::other(
            "this desktop has no setting for its background that SExplorer knows",
        ))
    }
}
