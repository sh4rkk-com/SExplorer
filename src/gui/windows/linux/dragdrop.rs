/* Files dragged to and from other programs, by the XDND protocol. winit cannot start a drag,
and what it receives it changes on the way: links become the files they lead to, and one odd
name spoils the whole drop. So both halves are spoken here. A window of this module's own
stands in for the main window (XdndProxy) and answers for it; winit only hears from programs
that do not know about such a proxy. */

use crate::core::utils::clipboard;
use crate::core::utils::files::{DropEffect, drop_effect};
use crate::core::window_handle::HWND;
use crate::gui::dragdrop::{DragDropBackend, DropTargets, NativeDropCommand};
use crate::gui::windows::windowsoverrides as native;
use eframe::egui;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/* What is being dragged over this window, or was just let go there. */
#[derive(Default)]
struct Inbound {
    /* In the pixels of the display, from the window's corner. */
    at: Option<(i32, i32)>,
    /* Where egui was last told that the pointer is. */
    told: Option<(i32, i32)>,
    /* The same for the frame that the drop targets are from. */
    drawn: Option<(i32, i32)>,
    files: Vec<PathBuf>,
    may_move: bool,
    /* Ctrl and Shift at the moment of the drop. */
    dropped: Option<(bool, bool)>,
}

static INBOUND: Mutex<Inbound> = Mutex::new(Inbound {
    at: None,
    told: None,
    drawn: None,
    files: Vec::new(),
    may_move: false,
    dropped: None,
});

fn inbound<T>(read: impl FnOnce(&mut Inbound) -> T) -> Option<T> {
    INBOUND.lock().ok().map(|mut inbound| read(&mut inbound))
}

pub struct NativeDragDropBackend {
    hwnd: Option<HWND>,
    dragging: Arc<AtomicBool>,
    targets: Arc<RwLock<DropTargets>>,
}

impl NativeDragDropBackend {
    pub fn new(hwnd: Option<HWND>) -> Self {
        let targets = Arc::new(RwLock::new(DropTargets::default()));
        if let Some(own) = hwnd.map(HWND::x11) {
            let targets = Arc::clone(&targets);
            std::thread::spawn(move || {
                if let Err(err) = receive(own, &targets) {
                    eprintln!("Drops from other programs are left to winit: {err}");
                }
            });
        }
        Self {
            hwnd,
            dragging: Arc::new(AtomicBool::new(false)),
            targets,
        }
    }
}

fn in_points(at: (i32, i32)) -> Option<egui::Pos2> {
    let scale = native::context()?.pixels_per_point();
    Some(egui::pos2(at.0 as f32 / scale, at.1 as f32 / scale))
}

/* egui hears nothing of the pointer while another program holds it for a drag, but lists,
tabs and the navigation pane show by it where a drop would go. */
pub fn tell_pointer(input: &mut egui::RawInput) {
    let _ = inbound(|inbound| {
        if inbound.at == inbound.told {
            return;
        }
        let event = match inbound.at {
            Some(at) => in_points(at).map(egui::Event::PointerMoved),
            None => Some(egui::Event::PointerGone),
        };
        if let Some(event) = event {
            input.events.push(event);
            inbound.told = inbound.at;
        }
    });
}

/* What a drop does at this place, if anything. A program that only lends its files keeps
them: they are copied where Explorer's rule would move. */
pub(crate) fn effect_at(
    targets: &DropTargets,
    at: egui::Pos2,
    files: &[PathBuf],
    may_move: bool,
    (ctrl, shift): (bool, bool),
) -> Option<(PathBuf, DropEffect)> {
    let dir = targets.at(at)?;
    if crate::core::launch::is_virtual_path(&dir) || !dir.is_dir() {
        return None;
    }
    let effect = drop_effect(files, &dir, ctrl, shift)?;
    Some((dir, if may_move { effect } else { DropEffect::Copy }))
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

impl DragDropBackend for NativeDragDropBackend {
    fn begin_file_drag(&self, paths: &[PathBuf]) -> bool {
        if paths.is_empty() || self.dragging.swap(true, Ordering::AcqRel) {
            return false;
        }
        let paths = paths.to_vec();
        let dragging = Arc::clone(&self.dragging);
        let own = self.hwnd.map(HWND::x11);
        std::thread::spawn(move || {
            if let Err(err) = drag(&paths, own) {
                eprintln!("The drag ended early: {err}");
            }
            dragging.store(false, Ordering::Release);
            native::request_repaint();
        });
        true
    }

    fn is_drag_active(&self) -> bool {
        self.dragging.load(Ordering::Acquire) || self.is_inbound_drag_active()
    }

    fn is_inbound_drag_active(&self) -> bool {
        inbound(|inbound| inbound.at.is_some()).unwrap_or(false)
    }

    /* Rows of a list find themselves by the pointer; the other places ask here. */
    fn hovered_drop_target(&self) -> Option<PathBuf> {
        let at = in_points(inbound(|inbound| inbound.at)??)?;
        let targets = self.targets.read().ok()?;
        targets.beside_list(at)
    }

    fn returned_files(&self) -> Option<Vec<PathBuf>> {
        if !self.dragging.load(Ordering::Acquire) {
            return None;
        }
        inbound(|inbound| inbound.at.map(|_| inbound.files.clone()))?
    }

    fn set_scale_factor(&self, _scale_factor: f32) {}

    fn update_drop_targets(&self, targets: DropTargets) {
        if let Ok(mut current) = self.targets.write() {
            *current = targets;
        }
        inbound(|inbound| inbound.drawn = inbound.told);
    }

    /* Decided here and not where the drop arrives: by now the window has been drawn with the
    pointer where it was let go, so that the targets are those the user saw. */
    fn poll_command(&self) -> Option<NativeDropCommand> {
        let (at, files, may_move, keys) = inbound(|inbound| {
            let keys = inbound.dropped?;
            if inbound.told != inbound.at {
                native::request_repaint();
                return None;
            }
            inbound.dropped = None;
            Some((
                inbound.at.take()?,
                std::mem::take(&mut inbound.files),
                inbound.may_move,
                keys,
            ))
        })??;
        native::request_repaint();
        let targets = self.targets.read().ok()?;
        let (target_dir, effect) = effect_at(&targets, in_points(at)?, &files, may_move, keys)?;
        Some(NativeDropCommand::TransferFiles {
            sources: files,
            target_dir,
            effect,
        })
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
        XdndActionAsk,
        XdndTypeList,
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

    fn all(&self, window: Window, property: Atom) -> Vec<Atom> {
        let reply = self
            .c
            .get_property(false, window, property, AtomEnum::ATOM, 0, 1024)
            .ok()
            .and_then(|cookie| cookie.reply().ok());
        reply
            .and_then(|reply| reply.value32().map(Iterator::collect))
            .unwrap_or_default()
    }

    fn target_at_pointer(&self) -> Answer<(QueryPointerReply, Option<Target>)> {
        let pointer = self.c.query_pointer(self.root)?.reply()?;
        let mut child = pointer.child;
        while child != x11rb::NONE {
            let window = child;
            /* A proxy names itself as well; what does not is left over from one long gone. */
            let proxy = self
                .first(window, self.a.XdndProxy)
                .filter(|proxy| self.first(*proxy, self.a.XdndProxy) == Some(*proxy))
                .unwrap_or(window);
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

fn connect() -> Answer<Source> {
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
    Ok(Source { c, root, window, a })
}

/* The program that drags something over this window. */
struct Guest {
    window: Window,
    /* Whether it was asked for the names of its files already. */
    read: bool,
    accepted: bool,
}

fn receive(own: Window, targets: &RwLock<DropTargets>) -> Answer<()> {
    let link = connect()?;
    let a = &link.a;
    let set = |window, property, kind: AtomEnum, value| {
        link.c
            .change_property32(PropMode::REPLACE, window, property, kind, &[value])
    };
    set(link.window, a.XdndAware, AtomEnum::ATOM, VERSION)?;
    set(link.window, a.XdndProxy, AtomEnum::WINDOW, link.window)?;
    set(own, a.XdndProxy, AtomEnum::WINDOW, link.window)?;
    link.c.flush()?;
    let forget = || {
        inbound(|inbound| {
            *inbound = Inbound {
                told: inbound.told,
                ..Inbound::default()
            }
        });
        native::request_repaint();
    };
    let mut guest: Option<Guest> = None;
    loop {
        let message = match link.c.wait_for_event()? {
            Event::ClientMessage(message) => message,
            Event::DestroyNotify(gone)
                if guest.as_ref().is_some_and(|g| g.window == gone.window) =>
            {
                guest = None;
                forget();
                continue;
            }
            _ => continue,
        };
        let data = message.data.as_data32();
        if message.type_ == a.XdndEnter {
            guest = link.welcome(data);
            forget();
            continue;
        }
        let Some(current) = guest.as_mut().filter(|guest| guest.window == data[0]) else {
            continue;
        };
        if message.type_ == a.XdndPosition {
            if !current.read {
                current.read = true;
                let files = link.files(data[3]);
                inbound(|inbound| inbound.files = files);
            }
            let action = link.position(own, data, targets).unwrap_or(None);
            current.accepted = action.is_some();
            let flags = 2 | u32::from(action.is_some());
            let answer = [own, flags, 0, 0, action.unwrap_or(x11rb::NONE)];
            link.reply(current.window, a.XdndStatus, answer)?;
        } else if message.type_ == a.XdndLeave {
            guest = None;
            forget();
        } else if message.type_ == a.XdndDrop {
            let keys = native::drop_modifier_keys();
            if current.accepted {
                inbound(|inbound| inbound.dropped = Some(keys));
                native::request_repaint();
            } else {
                forget();
            }
            /* The files are moved here, if at all. A source that heard of a move might
            delete them on top of that. */
            let answer = [own, u32::from(current.accepted), a.XdndActionCopy, 0, 0];
            link.reply(current.window, a.XdndFinished, answer)?;
            guest = None;
        }
    }
}

impl Source {
    fn reply(&self, to: Window, kind: Atom, data: [u32; 5]) -> Answer<()> {
        let message = ClientMessageEvent::new(32, to, kind, data);
        self.c.send_event(false, to, EventMask::NO_EVENT, message)?;
        self.c.flush()?;
        Ok(())
    }

    fn welcome(&self, data: [u32; 5]) -> Option<Guest> {
        let window = data[0];
        let kinds = if data[1] & 1 != 0 {
            self.all(window, self.a.XdndTypeList)
        } else {
            data[2..].to_vec()
        };
        /* So that a program that crashes does not leave its drag behind. */
        let watch = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
        self.c.change_window_attributes(window, &watch).ok()?;
        self.c.flush().ok()?;
        kinds.contains(&self.a.URI_LIST).then_some(Guest {
            window,
            read: false,
            accepted: false,
        })
    }

    fn files(&self, time: Timestamp) -> Vec<PathBuf> {
        let found = clipboard::fetch(self.a.XdndSelection, &[self.a.URI_LIST], time);
        let mut files = clipboard::files_from(found.into_iter().next().flatten());
        files.retain(|file| crate::core::utils::files::exists(file));
        files
    }

    /* Takes note of where the pointer is and tells what a drop would do there. */
    fn position(
        &self,
        own: Window,
        data: [u32; 5],
        targets: &RwLock<DropTargets>,
    ) -> Answer<Option<Atom>> {
        let (x, y) = ((data[2] >> 16) as i16, data[2] as u16 as i16);
        let there = self
            .c
            .translate_coordinates(self.root, own, x, y)?
            .reply()?;
        let at = (i32::from(there.dst_x), i32::from(there.dst_y));
        let offered = self.all(data[0], self.a.XdndActionList);
        let may_move = if offered.is_empty() {
            data[4] != self.a.XdndActionCopy
        } else {
            offered.contains(&self.a.XdndActionMove)
        };
        let keys = native::drop_modifier_keys();
        let files = inbound(|inbound| {
            inbound.at = Some(at);
            inbound.may_move = may_move;
            inbound.files.clone()
        })
        .unwrap_or_default();
        native::request_repaint();
        if files.is_empty() || crate::core::file_dialogs::current().is_some() {
            return Ok(None);
        }
        wait_until_drawn(at);
        let targets = targets.read().map_err(|_| "poisoned")?;
        let effect = in_points(at).and_then(|at| effect_at(&targets, at, &files, may_move, keys));
        Ok(effect.map(|(_, effect)| match effect {
            DropEffect::Move => self.a.XdndActionMove,
            DropEffect::Copy => self.a.XdndActionCopy,
        }))
    }
}

/* Which row lies under the pointer is known once the window has been drawn with it there. A
pointer that rests does not ask again, so an answer from the frame before would stay. */
fn wait_until_drawn(at: (i32, i32)) {
    const PATIENCE: Duration = Duration::from_millis(200);
    let asked = Instant::now();
    while inbound(|inbound| inbound.drawn) != Some(Some(at)) && asked.elapsed() < PATIENCE {
        std::thread::sleep(Duration::from_millis(2));
    }
}

/* The shapes the pointer takes outside of the window: it stays held by the window in which
the button went down, so that window's cursor is the one that shows. */
struct Cursors {
    window: Window,
    copy: Cursor,
    moves: Cursor,
    none: Cursor,
    shown: Option<Cursor>,
}

impl Cursors {
    fn load(source: &Source, window: Window) -> Answer<Self> {
        let resources = x11rb::resource_manager::new_from_default(&source.c)?;
        let handle = x11rb::cursor::Handle::new(&source.c, 0, &resources)?.reply()?;
        let load = |name: &str| handle.load_cursor(&source.c, name);
        Ok(Self {
            window,
            copy: load("dnd-copy")?,
            moves: load("dnd-move")?,
            none: load("dnd-none")?,
            shown: None,
        })
    }

    fn show(&mut self, source: &Source, cursor: Cursor) -> Answer<()> {
        if self.shown.replace(cursor) != Some(cursor) {
            let look = ChangeWindowAttributesAux::new().cursor(cursor);
            source.c.change_window_attributes(self.window, &look)?;
            source.c.flush()?;
        }
        Ok(())
    }
}

/* The key's code on this keyboard, and whether it is held down. */
fn escape_held(source: &Source, escape: Option<u8>) -> bool {
    let keys = || source.c.query_keymap().ok()?.reply().ok();
    escape
        .zip(keys())
        .is_some_and(|(code, held)| held.keys[usize::from(code / 8)] & (1 << (code % 8)) != 0)
}

fn escape_key(source: &Source) -> Option<u8> {
    const ESCAPE: u32 = 0xff1b;
    let setup = source.c.setup();
    let (first, last) = (setup.min_keycode, setup.max_keycode);
    let count = last.checked_sub(first)?.checked_add(1)?;
    let map = source
        .c
        .get_keyboard_mapping(first, count)
        .ok()?
        .reply()
        .ok()?;
    let width = usize::from(map.keysyms_per_keycode).max(1);
    let at = map
        .keysyms
        .chunks(width)
        .position(|keys| keys.contains(&ESCAPE))?;
    first.checked_add(u8::try_from(at).ok()?)
}

/* From the moment the drag leaves this window until the other program has the files. The
receiver copies or moves them itself; nothing is deleted here. */
fn drag(paths: &[PathBuf], own: Option<Window>) -> Answer<()> {
    let source = connect()?;
    let mut cursors = own.and_then(|own| Cursors::load(&source, own).ok());
    let result = carry(&source, paths, &mut cursors);
    if let Some(cursors) = &mut cursors {
        cursors.show(&source, x11rb::NONE)?;
    }
    result
}

fn carry(source: &Source, paths: &[PathBuf], cursors: &mut Option<Cursors>) -> Answer<()> {
    const PATIENCE: Duration = Duration::from_secs(3);
    let escape = escape_key(source);
    let both = [source.a.XdndActionCopy, source.a.XdndActionMove];
    let offer = |actions: &[Atom]| {
        source.c.change_property32(
            PropMode::REPLACE,
            source.window,
            source.a.XdndActionList,
            AtomEnum::ATOM,
            actions,
        )
    };
    offer(&both)?;
    source
        .c
        .set_selection_owner(source.window, source.a.XdndSelection, x11rb::CURRENT_TIME)?;
    source.c.flush()?;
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
    let mut agreed = x11rb::NONE;
    let mut waiting_since: Option<Instant> = None;
    let mut last_place = None;
    let mut last_keys = (false, false);
    let mut dropped_at: Option<Instant> = None;
    loop {
        while let Some(event) = source.c.poll_for_event()? {
            match event {
                Event::SelectionRequest(request) => source.give(request, &uris, &text)?,
                Event::ClientMessage(message) if message.type_ == a.XdndStatus => {
                    let data = message.data.as_data32();
                    if current.is_some_and(|target| target.window == data[0]) {
                        accepted = data[1] & 1 != 0;
                        agreed = data[4];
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
        if escape_held(source, escape) {
            return match current {
                Some(left) => source.tell(left, a.XdndLeave, [0; 4]),
                None => Ok(()),
            };
        }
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
        /* Without a key the receiver goes by its own rule: move within a drive, else copy. */
        let shift = pointer.mask.contains(KeyButMask::SHIFT);
        let ctrl = pointer.mask.contains(KeyButMask::CONTROL);
        let (action, offered) = match (ctrl, shift) {
            (false, true) => (a.XdndActionMove, &both[1..]),
            (true, false) => (a.XdndActionCopy, &both[..1]),
            _ => (a.XdndActionCopy, &both[..]),
        };
        if last_keys != (ctrl, shift) {
            last_keys = (ctrl, shift);
            offer(offered)?;
        }
        if let Some(cursors) = cursors {
            let cursor = match (current, accepted) {
                (Some(_), true) if agreed == a.XdndActionMove => cursors.moves,
                (Some(_), true) => cursors.copy,
                _ => cursors.none,
            };
            cursors.show(source, cursor)?;
        }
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

#[cfg(test)]
#[path = "../../../../tests/unit/linux_dragdrop.rs"]
mod tests;
