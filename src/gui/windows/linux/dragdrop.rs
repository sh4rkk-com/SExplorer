/* Files dragged to and from other programs, by the XDND protocol. winit receives drops; it
cannot start a drag, so that half is spoken here. */

use crate::core::utils::files::drop_effect;
use crate::core::window_handle::HWND;
use crate::gui::dragdrop::{DragDropBackend, DropTargets, NativeDropCommand};
use crate::gui::windows::windowsoverrides as native;
use eframe::egui;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub struct NativeDragDropBackend {
    hwnd: Option<HWND>,
    dragging: Arc<AtomicBool>,
    targets: RwLock<DropTargets>,
}

impl NativeDragDropBackend {
    pub fn new(hwnd: Option<HWND>) -> Self {
        Self {
            hwnd,
            dragging: Arc::new(AtomicBool::new(false)),
            targets: RwLock::new(DropTargets::default()),
        }
    }
}

/* The pointer as the display has it: egui hears nothing of it during a drag from outside. */
fn pointer(hwnd: Option<HWND>) -> Option<egui::Pos2> {
    let (x, y) = native::cursor_client_pos(hwnd?)?;
    let scale = native::context()?.pixels_per_point();
    Some(egui::pos2(x as f32 / scale, y as f32 / scale))
}

/* What a drop from another program does here. */
pub fn dropped(
    hwnd: Option<HWND>,
    targets: &DropTargets,
    sources: Vec<PathBuf>,
) -> Option<NativeDropCommand> {
    let target_dir = targets.at(pointer(hwnd)?)?;
    if crate::core::launch::is_virtual_path(&target_dir) || !target_dir.is_dir() {
        return None;
    }
    let (ctrl, shift) = native::drop_modifier_keys();
    let effect = drop_effect(&sources, &target_dir, ctrl, shift)?;
    Some(NativeDropCommand::TransferFiles {
        sources,
        target_dir,
        effect,
    })
}

impl DragDropBackend for NativeDragDropBackend {
    fn begin_file_drag(&self, paths: &[PathBuf]) -> bool {
        if paths.is_empty() || self.dragging.swap(true, Ordering::AcqRel) {
            return false;
        }
        let paths = paths.to_vec();
        let dragging = Arc::clone(&self.dragging);
        std::thread::spawn(move || {
            if let Err(err) = drag(&paths) {
                eprintln!("The drag ended early: {err}");
            }
            dragging.store(false, Ordering::Release);
            native::request_repaint();
        });
        true
    }

    fn is_drag_active(&self) -> bool {
        self.dragging.load(Ordering::Acquire)
    }

    fn is_inbound_drag_active(&self) -> bool {
        let hovering =
            native::context().is_some_and(|ctx| ctx.input(|i| !i.raw.hovered_files.is_empty()));
        if hovering {
            native::request_animation_frame();
        }
        hovering
    }

    fn hovered_drop_target(&self) -> Option<PathBuf> {
        if !self.is_inbound_drag_active() {
            return None;
        }
        self.targets.read().ok()?.at(pointer(self.hwnd)?)
    }

    fn set_scale_factor(&self, _scale_factor: f32) {}

    fn update_drop_targets(&self, targets: DropTargets) {
        if let Ok(mut current) = self.targets.write() {
            *current = targets;
        }
    }

    fn poll_command(&self) -> Option<NativeDropCommand> {
        None
    }
}

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        XdndAware,
        XdndProxy,
        XdndSelection,
        XdndEnter,
        XdndPosition,
        XdndStatus,
        XdndLeave,
        XdndDrop,
        XdndFinished,
        XdndActionCopy,
        XdndActionMove,
        XdndActionList,
        TARGETS,
        UTF8_STRING,
        URI_LIST: b"text/uri-list",
        TEXT_PLAIN: b"text/plain;charset=utf-8",
    }
}

const VERSION: u32 = 5;

struct Source {
    c: RustConnection,
    root: Window,
    window: Window,
    a: Atoms,
}

#[derive(Clone, Copy, PartialEq)]
struct Target {
    /* What the messages name, and where they go: a proxy can take them. */
    window: Window,
    to: Window,
    version: u32,
}

type Answer<T> = Result<T, Box<dyn std::error::Error>>;

impl Source {
    fn first(&self, window: Window, property: Atom) -> Option<u32> {
        let reply = self
            .c
            .get_property(false, window, property, AtomEnum::ANY, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        reply.value32()?.next()
    }

    fn target_at_pointer(&self) -> Answer<(QueryPointerReply, Option<Target>)> {
        let pointer = self.c.query_pointer(self.root)?.reply()?;
        let mut child = pointer.child;
        while child != x11rb::NONE {
            let window = child;
            let proxy = self.first(window, self.a.XdndProxy).unwrap_or(window);
            if let Some(version) = self.first(proxy, self.a.XdndAware) {
                let target = Target {
                    window,
                    to: proxy,
                    version: version.min(VERSION),
                };
                return Ok((pointer, Some(target)));
            }
            child = self.c.query_pointer(window)?.reply()?.child;
        }
        Ok((pointer, None))
    }

    fn tell(&self, target: Target, kind: Atom, data: [u32; 4]) -> Answer<()> {
        let data = [self.window, data[0], data[1], data[2], data[3]];
        self.c.send_event(
            false,
            target.to,
            EventMask::NO_EVENT,
            ClientMessageEvent::new(32, target.window, kind, data),
        )?;
        self.c.flush()?;
        Ok(())
    }

    fn give(&self, request: SelectionRequestEvent, uris: &str, text: &str) -> Answer<()> {
        let a = &self.a;
        let property = if request.property == x11rb::NONE {
            request.target
        } else {
            request.property
        };
        let mut given = property;
        if request.target == a.TARGETS {
            self.c.change_property32(
                PropMode::REPLACE,
                request.requestor,
                property,
                AtomEnum::ATOM,
                &[a.URI_LIST, a.TEXT_PLAIN, a.UTF8_STRING],
            )?;
        } else if request.target == a.URI_LIST {
            self.c.change_property8(
                PropMode::REPLACE,
                request.requestor,
                property,
                request.target,
                uris.as_bytes(),
            )?;
        } else if request.target == a.TEXT_PLAIN || request.target == a.UTF8_STRING {
            self.c.change_property8(
                PropMode::REPLACE,
                request.requestor,
                property,
                request.target,
                text.as_bytes(),
            )?;
        } else {
            given = x11rb::NONE;
        }
        self.c.send_event(
            false,
            request.requestor,
            EventMask::NO_EVENT,
            SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: request.time,
                requestor: request.requestor,
                selection: request.selection,
                target: request.target,
                property: given,
            },
        )?;
        self.c.flush()?;
        Ok(())
    }
}

/* From the moment the drag leaves this window until the other program has the files. The
receiver copies or moves them itself; nothing is deleted here. */
fn drag(paths: &[PathBuf]) -> Answer<()> {
    const PATIENCE: Duration = Duration::from_secs(3);
    let (c, screen) = x11rb::connect(None)?;
    let root = c.setup().roots[screen].root;
    let window = c.generate_id()?;
    c.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        -10,
        -10,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new().override_redirect(1),
    )?;
    let a = Atoms::new(&c)?.reply()?;
    c.change_property32(
        PropMode::REPLACE,
        window,
        a.XdndActionList,
        AtomEnum::ATOM,
        &[a.XdndActionCopy, a.XdndActionMove],
    )?;
    c.set_selection_owner(window, a.XdndSelection, x11rb::CURRENT_TIME)?;
    c.flush()?;
    let source = Source { c, root, window, a };
    let a = &source.a;
    let uris: Vec<String> = paths
        .iter()
        .map(|path| crate::core::utils::clipboard::uri_of(path) + "\r\n")
        .collect();
    let uris = uris.concat();
    let names: Vec<_> = paths.iter().map(|path| path.to_string_lossy()).collect();
    let text = names.join("\n");

    let mut current: Option<Target> = None;
    let mut accepted = false;
    let mut waiting_since: Option<Instant> = None;
    let mut last_place = None;
    let mut dropped_at: Option<Instant> = None;
    loop {
        while let Some(event) = source.c.poll_for_event()? {
            match event {
                Event::SelectionRequest(request) => source.give(request, &uris, &text)?,
                Event::ClientMessage(message) if message.type_ == a.XdndStatus => {
                    let data = message.data.as_data32();
                    if current.is_some_and(|target| target.window == data[0]) {
                        accepted = data[1] & 1 != 0;
                        waiting_since = None;
                    }
                }
                Event::ClientMessage(message)
                    if message.type_ == a.XdndFinished && dropped_at.is_some() =>
                {
                    return Ok(());
                }
                _ => {}
            }
        }
        if let Some(since) = dropped_at {
            if since.elapsed() > PATIENCE * 10 {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        let (pointer, target) = source.target_at_pointer()?;
        let held = pointer.mask.contains(KeyButMask::BUTTON1);
        if held && target != current {
            if let Some(left) = current {
                source.tell(left, a.XdndLeave, [0; 4])?;
            }
            if let Some(entered) = target {
                source.tell(
                    entered,
                    a.XdndEnter,
                    [entered.version << 24, a.URI_LIST, a.TEXT_PLAIN, 0],
                )?;
            }
            current = target;
            accepted = false;
            waiting_since = None;
            last_place = None;
        }
        let action = if pointer.mask.contains(KeyButMask::SHIFT) {
            a.XdndActionMove
        } else {
            a.XdndActionCopy
        };
        let place = (pointer.root_x, pointer.root_y, action);
        if let Some(target) = current {
            /* One question at a time, as the protocol asks for. */
            if held && waiting_since.is_none() && last_place != Some(place) {
                let at =
                    (u32::from(pointer.root_x as u16) << 16) | u32::from(pointer.root_y as u16);
                source.tell(target, a.XdndPosition, [0, at, x11rb::CURRENT_TIME, action])?;
                last_place = Some(place);
                waiting_since = Some(Instant::now());
            } else if !held {
                let answered = waiting_since.is_none_or(|since| since.elapsed() > PATIENCE);
                if !answered {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                }
                if !accepted {
                    return source.tell(target, a.XdndLeave, [0; 4]);
                }
                source.tell(target, a.XdndDrop, [0, x11rb::CURRENT_TIME, 0, 0])?;
                dropped_at = Some(Instant::now());
            }
        } else if !held {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(8));
    }
}
