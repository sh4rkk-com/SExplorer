use super::*;
use crate::core::file_dialogs::{self as dialogs, Operation};
use crate::core::trash;
use crate::core::utils::files::{Engine, exists, plain_reason, rename_new};
use std::sync::atomic::AtomicBool;

pub fn undo_async(
    op: UndoOp,
    _owner_hwnd: isize,
    tx: Sender<FileOpProgress>,
    notify: Arc<dyn Fn() + Send + Sync>,
) {
    std::thread::spawn(move || {
        let error = reverse(&op, &notify).err().map(|err| plain_reason(&err));
        let _ = tx.send(FileOpProgress::Finished {
            cancelled: false,
            error,
        });
        notify();
    });
}

fn reverse(op: &UndoOp, notify: &Arc<dyn Fn() + Send + Sync>) -> std::io::Result<()> {
    let operation = Operation::begin("Undoing".to_string(), Arc::new(AtomicBool::new(false)));
    let report = || notify();
    let mut engine = Engine::new(&operation, &dialogs::ask, &report);
    let result = (|| {
        match op {
            UndoOp::Created(paths) => {
                for path in paths.iter().filter(|path| exists(path)) {
                    engine.recycle(path)?;
                }
            }
            UndoOp::Moved(pairs) => {
                for (original, current) in pairs.iter().filter(|(_, current)| exists(current)) {
                    engine.move_to(current, original)?;
                }
            }
            UndoOp::Renamed { original, current } => {
                if exists(current) {
                    rename_new(current, original)?;
                }
            }
            UndoOp::RenamedAll(steps) => {
                crate::core::batch_rename::perform(&backwards(steps))?;
            }
            UndoOp::Recycled(paths) => {
                for item in trash::newest_for(paths) {
                    trash::restore(&item)?;
                }
            }
        }
        Ok(())
    })();
    operation.end();
    result
}
