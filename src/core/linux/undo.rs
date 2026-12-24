use super::*;
use crate::core::file_dialogs::{self as dialogs, Operation};
use crate::core::trash;
use crate::core::utils::files::{
    Engine, exists, is_cancel, plain_reason, rename_beside, spawn_worker,
};
use std::io::{Error, Result};
use std::sync::atomic::AtomicBool;

pub fn undo_async(
    op: UndoOp,
    _owner_hwnd: isize,
    tx: Sender<FileOpProgress>,
    notify: Arc<dyn Fn() + Send + Sync>,
) {
    spawn_worker(move || {
        let operation = Operation::begin("Undoing".to_string(), Arc::new(AtomicBool::new(false)));
        let report = || notify();
        let mut engine = Engine::new(&operation, &dialogs::ask, &report);
        let result = reverse(&op, &mut engine);
        let result = result.and(engine.finish());
        operation.end();
        if let Some(back) = way_back(&op, engine) {
            let _ = tx.send(FileOpProgress::Did(back));
        }
        let error = result.err();
        let _ = tx.send(FileOpProgress::Finished {
            cancelled: error.as_ref().is_some_and(is_cancel),
            error: error.map(|err| plain_reason(&err)),
        });
        notify();
    });
}

pub(crate) fn reverse(op: &UndoOp, engine: &mut Engine) -> Result<()> {
    match op {
        UndoOp::Created(paths) => {
            for path in paths.iter().filter(|path| exists(path)) {
                engine.recycle(path)?;
            }
        }
        UndoOp::Moved(pairs) => {
            for (original, current) in pairs.iter().rev() {
                /* The folder may be gone that everything was moved out of. */
                if let Some(parent) = original.parent().filter(|_| exists(current)) {
                    std::fs::create_dir_all(parent)?;
                }
                engine.move_to(current, original)?;
            }
        }
        UndoOp::Renamed { original, current } => rename_beside(current, original)?,
        UndoOp::RenamedAll(steps) => crate::core::batch_rename::perform(&backwards(steps))?,
        UndoOp::Recycled(paths) => {
            for path in paths {
                let item = trash::newest_for(path).ok_or_else(|| {
                    Error::other(format!(
                        "{} is no longer in the Recycle Bin.",
                        path.display()
                    ))
                })?;
                engine.restore(&item)?;
            }
        }
    }
    Ok(())
}

/* What was really done, where the engine did it; renames are told by their names. */
fn way_back(op: &UndoOp, engine: Engine) -> Option<UndoOp> {
    match op {
        UndoOp::Created(_) => Some(UndoOp::Recycled(engine.recycled)),
        UndoOp::Moved(_) => Some(UndoOp::Moved(engine.moved)),
        UndoOp::Recycled(_) => Some(UndoOp::Created(
            engine.moved.into_iter().map(|(_, to)| to).collect(),
        )),
        UndoOp::Renamed { .. } | UndoOp::RenamedAll(_) => None,
    }
}
