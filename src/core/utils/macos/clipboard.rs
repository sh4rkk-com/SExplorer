/* Files on the clipboard on macOS: the general pasteboard, as Finder fills it, so files
copied here paste in Finder and the other way round. Finder has no cut; a mark of our own
says that the files are to be moved, and Finder simply copies them. */

use crate::core::window_handle::HWND;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSPasteboard, NSPasteboardItem, NSPasteboardTypeFileURL, NSPasteboardTypeString,
    NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSString, NSURL};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

#[path = "../linux/clipboard_text.rs"]
mod text;
pub use text::*;

pub enum ClipboardFileRead {
    Files(Vec<PathBuf>),
    Empty,
    #[allow(dead_code)]
    Unavailable,
}

/* Ours alone: "1" while the files on the pasteboard were cut. */
const CUT_TYPE: &str = "com.sexplorer.cut";

/* The pasteboard's count right after this process wrote to it; none other is ours. */
static WRITTEN: AtomicIsize = AtomicIsize::new(-1);
static LAST_READ_WAS_CUT: AtomicBool = AtomicBool::new(false);

fn pasteboard() -> Retained<NSPasteboard> {
    /* Tests must not take what the user has copied. */
    if cfg!(test) {
        return NSPasteboard::pasteboardWithName(&NSString::from_str("com.sexplorer.test"));
    }
    NSPasteboard::generalPasteboard()
}

/* The address is written as text: NSURL would decompose ü into u and a mark, and the
name would no longer be the same bytes as on the drive. */
fn item_for(path: &std::path::Path) -> Retained<NSPasteboardItem> {
    let item = NSPasteboardItem::new();
    let address = NSString::from_str(&uri_of(path));
    item.setString_forType(&address, unsafe { NSPasteboardTypeFileURL });
    item.setString_forType(&NSString::from_str(&path.to_string_lossy()), unsafe {
        NSPasteboardTypeString
    });
    item
}

/* Finder at times hands over a reference ("file:///.file/id=…") that only macOS can turn
into a path. */
fn path_of(address: &str) -> Option<PathBuf> {
    let path = parse_uris(address).pop()?;
    if !path.starts_with("/.file") {
        return Some(path);
    }
    let url = NSURL::URLWithString(&NSString::from_str(address))?;
    let real = url.filePathURL()?.path()?;
    Some(PathBuf::from(real.to_string()))
}

pub fn clear_clipboard_files(_hwnd: Option<HWND>) {
    let board = pasteboard();
    if board.changeCount() == WRITTEN.load(Ordering::Acquire) {
        board.clearContents();
    }
}

pub fn set_clipboard_files(_hwnd: Option<HWND>, paths: &[PathBuf], cut: bool) -> bool {
    if paths.is_empty() {
        return false;
    }
    let board = pasteboard();
    board.clearContents();
    let items: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = paths
        .iter()
        .map(|path| ProtocolObject::from_retained(item_for(path)))
        .collect();
    let written = board.writeObjects(&NSArray::from_retained_slice(&items));
    if written && cut {
        let kind = NSString::from_str(CUT_TYPE);
        board.setString_forType(&NSString::from_str("1"), &kind);
    }
    WRITTEN.store(board.changeCount(), Ordering::Release);
    written
}

pub fn copy_text_to_clipboard(_hwnd: Option<HWND>, text: &str) -> bool {
    let board = pasteboard();
    board.clearContents();
    let written =
        board.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
    WRITTEN.store(board.changeCount(), Ordering::Release);
    written
}

/* Only files: a web address copied in a browser is no file to paste. */
fn read() -> Option<(Vec<PathBuf>, bool)> {
    let board = pasteboard();
    let paths: Vec<PathBuf> = board
        .pasteboardItems()?
        .iter()
        .filter_map(|item| item.stringForType(unsafe { NSPasteboardTypeFileURL }))
        .filter_map(|address| path_of(&address.to_string()))
        .collect();
    let cut = board
        .stringForType(&NSString::from_str(CUT_TYPE))
        .is_some_and(|mark| mark.to_string() == "1");
    Some((paths, cut)).filter(|(paths, _)| !paths.is_empty())
}

pub fn read_clipboard_files() -> ClipboardFileRead {
    match read() {
        Some((paths, cut)) => {
            LAST_READ_WAS_CUT.store(cut, Ordering::Release);
            ClipboardFileRead::Files(paths)
        }
        None => {
            LAST_READ_WAS_CUT.store(false, Ordering::Release);
            ClipboardFileRead::Empty
        }
    }
}

/* About the files that were read last. */
pub fn is_clipboard_cut() -> bool {
    LAST_READ_WAS_CUT.load(Ordering::Acquire)
}

/* The pasteboard is the system's; what was copied stays when this window closes. */
pub fn hand_over_clipboard() {}

#[cfg(test)]
#[path = "../../../../tests/unit/macos_clipboard.rs"]
mod tests;
