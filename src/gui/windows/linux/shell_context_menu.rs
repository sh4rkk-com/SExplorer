/* The rows of the right-click menu that come from the system: the applications that open
the selected files, and the kinds of new files. */

use crate::core::desktop_entries::{self as desktop, App};
use crate::core::file_dialogs::{self as dialogs, Question};
use crate::core::window_handle::HWND;
use std::io::Result;
use std::path::{Path, PathBuf};

const CHOOSE: u32 = u32::MAX;

#[derive(Clone, Debug)]
pub struct ShellContextMenuItem {
    pub id: u32,
    pub label: String,
    pub disabled: bool,
    pub children: Vec<ShellContextMenuItem>,
    #[allow(dead_code)]
    pub icon_rgba: Option<(usize, usize, Vec<u8>)>,
}

impl ShellContextMenuItem {
    fn new(id: u32, label: String) -> Self {
        Self {
            id,
            label,
            disabled: false,
            children: Vec::new(),
            icon_rgba: None,
        }
    }
}

pub struct ShellContextMenu {
    paths: Vec<PathBuf>,
    apps: Vec<App>,
    items: Vec<ShellContextMenuItem>,
}

impl ShellContextMenu {
    pub fn for_paths(paths: &[PathBuf], _hwnd: HWND) -> Result<Self> {
        const MOST: usize = 12;
        let first = paths
            .first()
            .ok_or_else(|| std::io::Error::other("nothing selected"))?;
        let mut apps = desktop::apps_for_type(&desktop::type_of(first));
        apps.retain(|app| !app.hidden || app.id != "sexplorer.desktop");
        apps.truncate(MOST);
        let mut open_with = ShellContextMenuItem::new(0, "Open with".to_string());
        open_with.children = apps
            .iter()
            .enumerate()
            .map(|(at, app)| ShellContextMenuItem::new(at as u32, app.name.clone()))
            .collect();
        open_with.children.push(ShellContextMenuItem::new(
            CHOOSE,
            "Choose another app...".to_string(),
        ));
        Ok(Self {
            paths: paths.to_vec(),
            apps,
            items: vec![open_with],
        })
    }

    pub fn for_background(dir: &Path, hwnd: HWND) -> Result<Self> {
        Self::for_paths(&[dir.to_path_buf()], hwnd)
    }

    pub fn items(&self) -> &[ShellContextMenuItem] {
        &self.items
    }

    pub fn invoke_item(&self, _hwnd: HWND, item: &ShellContextMenuItem) -> Result<()> {
        if item.id == CHOOSE {
            dialogs::show(Question::OpenWith {
                paths: self.paths.clone(),
            });
            return Ok(());
        }
        let Some(app) = self.apps.get(item.id as usize) else {
            return Ok(());
        };
        let result = desktop::start_app(app, &self.paths);
        if let Err(err) = &result {
            dialogs::tell(&format!("Could not start {}", app.name), err.to_string());
        }
        result
    }

    /* Windows' classic menu has no counterpart; the row that opens it is not shown. */
    pub fn show_native(&self, _hwnd: HWND) -> Result<()> {
        Ok(())
    }
}

pub fn new_menu_entries_for(_dir: &Path, _hwnd: HWND) -> Vec<ShellContextMenuItem> {
    Vec::new()
}
