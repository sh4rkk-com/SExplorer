use std::io::Result;
use std::path::PathBuf;

/* Files dropped by another program are taken through the window's own drop targets here. */
pub fn show_copy_move_dialog(_sources: Vec<PathBuf>, _destination: &PathBuf) -> Result<()> {
    Ok(())
}
