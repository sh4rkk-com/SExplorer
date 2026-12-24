/* Files dragged to and from other programs on macOS.

Drops from Finder and other programs reach egui by way of winit, and `dropped` decides
what they do, as on Linux. While such a drag is over the window, AppKit tells winit nothing
about the pointer, so `tell_pointer` asks the system where it is: lists, tabs and the
navigation pane show by it where the drop would go.

A drag out of the window is an AppKit dragging session with the files' URLs, the same as a
drag out of Finder: Finder, the Desktop, Mail and every other program take it. */

use crate::core::window_handle::HWND;
use crate::gui::dragdrop::{DragDropBackend, DropTargets, NativeDropCommand};
use crate::gui::windows::windowsoverrides as native;
use eframe::egui;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSDragOperation, NSDraggingContext, NSDraggingItem, NSDraggingSession,
    NSDraggingSource, NSWorkspace,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString, NSURL};
use std::path::PathBuf;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "../linux/drop_rules.rs"]
mod rules;
pub(crate) use rules::effect_at;

/* One drag out at a time, from whichever window started it. */
static DRAGGING: AtomicBool = AtomicBool::new(false);
/* Whether egui was last told about a pointer that only the system knew of. */
static TOLD: AtomicBool = AtomicBool::new(false);

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SExplorerDragSource"]
    struct DragSource;

    unsafe impl NSObjectProtocol for DragSource {}

    unsafe impl NSDraggingSource for DragSource {
        /* The program it lands in decides, as from Finder: Finder moves on the same drive
        and copies to another. */
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn operations(
            &self,
            _session: &NSDraggingSession,
            _context: NSDraggingContext,
        ) -> NSDragOperation {
            NSDragOperation::Copy | NSDragOperation::Move | NSDragOperation::Generic
        }

        #[unsafe(method(draggingSession:endedAtPoint:operation:))]
        fn ended(&self, _session: &NSDraggingSession, _at: NSPoint, _done: NSDragOperation) {
            DRAGGING.store(false, Ordering::Release);
            native::request_repaint();
        }
    }
);

impl DragSource {
    fn new(main_thread: MainThreadMarker) -> Retained<Self> {
        unsafe { msg_send![Self::alloc(main_thread), init] }
    }
}

pub struct NativeDragDropBackend {
    hwnd: Option<HWND>,
    targets: RwLock<DropTargets>,
}

impl NativeDragDropBackend {
    pub fn new(hwnd: Option<HWND>) -> Self {
        Self {
            hwnd,
            targets: RwLock::new(DropTargets::default()),
        }
    }
}

fn in_points(at: (i32, i32)) -> Option<egui::Pos2> {
    let scale = native::context()?.pixels_per_point();
    Some(egui::pos2(at.0 as f32 / scale, at.1 as f32 / scale))
}

fn own_pointer() -> Option<egui::Pos2> {
    in_points(native::cursor_client_pos(native::own_window()?)?)
}

/* egui hears nothing of the pointer while another program holds it for a drag. */
pub fn tell_pointer(input: &mut egui::RawInput) {
    if input.hovered_files.is_empty() {
        if TOLD.swap(false, Ordering::AcqRel) {
            input.events.push(egui::Event::PointerGone);
        }
        return;
    }
    if let Some(at) = own_pointer() {
        input.events.push(egui::Event::PointerMoved(at));
        TOLD.store(true, Ordering::Release);
        native::request_repaint();
    }
}

/* A drop that came by way of winit. */
pub fn dropped(
    hwnd: Option<HWND>,
    targets: &DropTargets,
    sources: Vec<PathBuf>,
) -> Option<NativeDropCommand> {
    let at = in_points(native::cursor_client_pos(hwnd?)?)?;
    let keys = native::drop_modifier_keys();
    let (target_dir, effect) = effect_at(targets, at, &sources, true, keys)?;
    Some(NativeDropCommand::TransferFiles {
        sources,
        target_dir,
        effect,
    })
}

/* Starts the session from the mouse event that is being handled; AppKit wants that one. */
fn drag(hwnd: HWND, paths: &[PathBuf]) -> Option<()> {
    let main_thread = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(main_thread);
    let window = app.windowWithWindowNumber(hwnd.x11() as isize)?;
    let view = window.contentView()?;
    let event = app.currentEvent()?;
    let at = view.convertPoint_fromView(event.locationInWindow(), None);
    let workspace = NSWorkspace::sharedWorkspace();
    const ICON: f64 = 48.0;
    let items: Vec<Retained<NSDraggingItem>> = paths
        .iter()
        .enumerate()
        .map(|(number, path)| {
            let text = NSString::from_str(&path.to_string_lossy());
            let url = NSURL::fileURLWithPath(&text);
            let writer = ProtocolObject::from_retained(url);
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), &writer);
            /* The icons lie a little apart, as Finder fans them out. */
            let step = (number.min(4) as f64) * 6.0;
            let frame = NSRect::new(
                NSPoint::new(at.x - ICON / 2.0 + step, at.y - ICON / 2.0 - step),
                NSSize::new(ICON, ICON),
            );
            let icon = workspace.iconForFile(&text);
            unsafe { item.setDraggingFrame_contents(frame, Some(&icon)) };
            item
        })
        .collect();
    let source = DragSource::new(main_thread);
    let source = ProtocolObject::from_ref(&*source);
    view.beginDraggingSessionWithItems_event_source(
        &NSArray::from_retained_slice(&items),
        &event,
        source,
    );
    Some(())
}

impl DragDropBackend for NativeDragDropBackend {
    fn begin_file_drag(&self, paths: &[PathBuf]) -> bool {
        let Some(hwnd) = self.hwnd else { return false };
        if paths.is_empty() || DRAGGING.swap(true, Ordering::AcqRel) {
            return false;
        }
        if drag(hwnd, paths).is_none() {
            DRAGGING.store(false, Ordering::Release);
            return false;
        }
        /* AppKit keeps the mouse until the drop; egui must not think it is still held. */
        native::set_moving_only_tab(false);
        true
    }

    fn is_drag_active(&self) -> bool {
        DRAGGING.load(Ordering::Acquire) || self.is_inbound_drag_active()
    }

    fn is_inbound_drag_active(&self) -> bool {
        native::context().is_some_and(|ctx| ctx.input(|input| !input.raw.hovered_files.is_empty()))
    }

    /* Rows of a list find themselves by the pointer; the other places ask here. */
    fn hovered_drop_target(&self) -> Option<PathBuf> {
        if !self.is_inbound_drag_active() {
            return None;
        }
        let at = in_points(native::cursor_client_pos(self.hwnd?)?)?;
        self.targets.read().ok()?.beside_list(at)
    }

    fn set_scale_factor(&self, _scale_factor: f32) {}

    fn update_drop_targets(&self, targets: DropTargets) {
        if let Ok(mut current) = self.targets.write() {
            *current = targets;
        }
    }

    /* Drops arrive through winit and `dropped`. */
    fn poll_command(&self) -> Option<NativeDropCommand> {
        None
    }
}
