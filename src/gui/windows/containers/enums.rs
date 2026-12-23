use crate::gui::utils::SortColumn;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub enum ItemViewerNavAction {
    Back,
    Forward,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemViewerHeaderColumn {
    Name,
    Type,
    Size,
    Modified,
    Created,
    Usage,
    Deleted,
    OriginalDirectory,
    Tags,
}

#[cfg_attr(not(windows), allow(dead_code))]
pub enum ItemViewerAction {
    Sort {
        column: SortColumn,
        additive: bool,
        remove: bool,
    },
    ToggleColumnVisibility(ItemViewerHeaderColumn),
    FitColumn(ItemViewerHeaderColumn),
    FitAllColumns,
    CreateFolder,
    CreateFile,
    CreateShellNew(crate::core::shell_settings::ShellNewEntry),
    CreateShortcut,
    CreateNewOfType(String),
    RefreshCurrentDirectory,
    OpenTerminal,
    MoveColumnLeft(ItemViewerHeaderColumn),
    MoveColumnRight(ItemViewerHeaderColumn),
    MoveColumnToStart(ItemViewerHeaderColumn),
    MoveColumnToEnd(ItemViewerHeaderColumn),
    Select(PathBuf),
    Deselect(PathBuf),
    SelectAll,
    DeselectAll,
    InvertSelection,
    Undo,
    Redo,
    SetDisplayMode(crate::gui::windows::containers::structs::ItemViewerDisplayMode),
    SetIconSize(crate::gui::windows::containers::structs::GalleryThumbnailSize),
    SetGroupBy(crate::gui::windows::containers::grouping::GroupBy),
    ShowShellMenu(PathBuf),
    ShowFolderShellMenu(PathBuf),
    RangeSelect(Vec<PathBuf>),
    Open(PathBuf),
    OpenWithDefault(Vec<PathBuf>),
    OpenFileLocation(Vec<PathBuf>),
    OpenInNewTab(PathBuf),
    OpenInBackgroundTab(PathBuf),
    OpenInSplitView(PathBuf),
    Context(ItemViewerContextAction),
    StartEdit(PathBuf),
    FilesDropped(Vec<PathBuf>),
    ReplaceSelection(PathBuf),
    MoveItems {
        sources: Vec<PathBuf>,
        target_dir: PathBuf,
    },
    /* A drop from another program, with the move or copy already decided. */
    TransferItems {
        sources: Vec<PathBuf>,
        target_dir: PathBuf,
        effect: crate::core::utils::files::DropEffect,
    },
    ColumnSizesChanged {
        finished: bool,
    },
}

#[derive(Clone, Debug)]
pub enum ItemViewerContextAction {
    Copy(Vec<PathBuf>),
    CopyPath(Vec<PathBuf>),
    CopyName(Vec<PathBuf>),
    Cut(Vec<PathBuf>),
    Paste,
    Restore(Vec<PathBuf>),
    ManageTags(Vec<PathBuf>),
    RenameRequest(PathBuf, String),
    RenameCancel,
    Delete {
        paths: Vec<PathBuf>,
        permanent: bool,
    },
    Properties(Vec<PathBuf>),
    SetPinned(Vec<PathBuf>, bool),
}
