/* Files on the clipboard, in the forms Linux file managers exchange them: GNOME's list with
"copy" or "cut" on top, KDE's mark for cut files, a plain URI list and the paths as text. */

use crate::core::trash::{decode_path, encode_path};
use crate::core::window_handle::HWND;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        CLIPBOARD_MANAGER,
        SAVE_TARGETS,
        TARGETS,
        TIMESTAMP,
        ATOM_PAIR,
        MULTIPLE,
        INCR,
        UTF8_STRING,
        TEXT,
        TEXT_PLAIN: b"text/plain;charset=utf-8",
        URI_LIST: b"text/uri-list",
        GNOME_FILES: b"x-special/gnome-copied-files",
        NAUTILUS_FILES: b"x-special/nautilus-clipboard",
        KDE_CUT: b"application/x-kde-cutselection",
        SEXPLORER_DATA,
    }
}

pub enum ClipboardFileRead {
    Files(Vec<PathBuf>),
    Empty,
    #[allow(dead_code)]
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Content {
    Files { paths: Vec<PathBuf>, cut: bool },
    Text(String),
}

struct Owner {
    connection: RustConnection,
    window: Window,
    atoms: Atoms,
    content: Mutex<Option<Content>>,
}

/* Whoever puts something on the clipboard answers for it, so a thread does that. */
static OWNER: LazyLock<Option<&'static Owner>> = LazyLock::new(|| {
    let owner = connect()
        .inspect_err(|err| eprintln!("No clipboard: {err}"))
        .ok()?;
    let owner: &'static Owner = Box::leak(Box::new(owner));
    std::thread::spawn(move || {
        while let Ok(event) = owner.connection.wait_for_event() {
            let _ = owner.answer(event);
        }
    });
    Some(owner)
});

fn connect() -> Result<Owner, Box<dyn std::error::Error>> {
    let (connection, screen) = x11rb::connect(None)?;
    let root = connection.setup().roots[screen].root;
    let window = connection.generate_id()?;
    connection.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )?;
    let atoms = Atoms::new(&connection)?.reply()?;
    connection.flush()?;
    Ok(Owner {
        connection,
        window,
        atoms,
        content: Mutex::new(None),
    })
}

pub fn uri_of(path: &Path) -> String {
    format!("file://{}", encode_path(path))
}

pub fn parse_uris(text: &str) -> Vec<PathBuf> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let rest = line.strip_prefix("file:")?;
            /* "file:/path", "file:///path" and "file://host/path" all occur. */
            let path = match rest.strip_prefix("//") {
                Some(rest) => &rest[rest.find('/')?..],
                None => rest,
            };
            path.starts_with('/').then(|| decode_path(path))
        })
        .collect()
}

fn lines(paths: &[PathBuf], line: impl Fn(&Path) -> String, separator: &str) -> String {
    let lines: Vec<String> = paths.iter().map(|path| line(path)).collect();
    lines.join(separator)
}

impl Owner {
    fn data_for(&self, content: &Content, target: Atom) -> Option<Vec<u8>> {
        let a = &self.atoms;
        let is_text =
            [a.UTF8_STRING, a.TEXT, a.TEXT_PLAIN, AtomEnum::STRING.into()].contains(&target);
        let text = match content {
            Content::Text(text) => is_text.then(|| text.clone()),
            Content::Files { paths, cut } => {
                let verb = if *cut { "cut" } else { "copy" };
                let uris = |separator| lines(paths, uri_of, separator);
                if is_text {
                    Some(lines(
                        paths,
                        |path| path.to_string_lossy().into_owned(),
                        "\n",
                    ))
                } else if target == a.GNOME_FILES {
                    Some(format!("{verb}\n{}", uris("\n")))
                } else if target == a.URI_LIST {
                    Some(uris("\r\n") + "\r\n")
                } else if target == a.KDE_CUT {
                    Some(if *cut { "1" } else { "0" }.to_string())
                } else {
                    None
                }
            }
        };
        text.map(String::into_bytes)
    }

    fn targets(&self, content: &Content) -> Vec<Atom> {
        let a = &self.atoms;
        let mut targets = vec![a.TARGETS, a.SAVE_TARGETS];
        if matches!(content, Content::Files { .. }) {
            targets.extend([a.GNOME_FILES, a.URI_LIST, a.KDE_CUT]);
        }
        targets.extend([a.UTF8_STRING, a.TEXT_PLAIN, a.TEXT, AtomEnum::STRING.into()]);
        targets
    }

    fn answer(&self, event: Event) -> Result<(), Box<dyn std::error::Error>> {
        match event {
            Event::SelectionClear(_) => {
                /* It may tell of an earlier loss, with new content put there since. */
                if let Ok(mut content) = self.content.lock()
                    && self.owner()? != self.window
                {
                    *content = None;
                }
            }
            Event::SelectionRequest(request) => {
                let property = if request.property == x11rb::NONE {
                    request.target
                } else {
                    request.property
                };
                let content = self.content.lock().ok().and_then(|c| c.clone());
                let put = content.is_some_and(|content| {
                    self.put(&content, request.requestor, property, request.target)
                        .unwrap_or(false)
                });
                self.connection.send_event(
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
                        property: if put { property } else { x11rb::NONE },
                    },
                )?;
                self.connection.flush()?;
            }
            _ => {}
        }
        Ok(())
    }

    fn put(
        &self,
        content: &Content,
        window: Window,
        property: Atom,
        target: Atom,
    ) -> Result<bool, Box<dyn std::error::Error>> {
        let c = &self.connection;
        if target == self.atoms.TARGETS {
            let targets = self.targets(content);
            c.change_property32(
                PropMode::REPLACE,
                window,
                property,
                AtomEnum::ATOM,
                &targets,
            )?;
            return Ok(true);
        }
        if target == self.atoms.MULTIPLE {
            let pairs = c
                .get_property(false, window, property, self.atoms.ATOM_PAIR, 0, 1024)?
                .reply()?;
            let pairs: Vec<Atom> = pairs.value32().ok_or("no atoms")?.collect();
            for [target, property] in pairs.as_chunks::<2>().0 {
                self.put(content, window, *property, *target)?;
            }
            return Ok(true);
        }
        let Some(data) = self.data_for(content, target) else {
            return Ok(false);
        };
        /* The server's limit is far beyond any selection of files made by hand; a longer
        one is refused instead of being cut short. */
        if data.len() + 64 > c.maximum_request_bytes() {
            return Ok(false);
        }
        c.change_property8(PropMode::REPLACE, window, property, target, &data)?;
        Ok(true)
    }

    fn owner(&self) -> Result<Window, Box<dyn std::error::Error>> {
        let c = &self.connection;
        Ok(c.get_selection_owner(self.atoms.CLIPBOARD)?.reply()?.owner)
    }

    fn own(&self, content: Content) -> Result<bool, Box<dyn std::error::Error>> {
        let mut current = self.content.lock().map_err(|_| "poisoned")?;
        self.connection
            .set_selection_owner(self.window, self.atoms.CLIPBOARD, x11rb::CURRENT_TIME)?
            .check()?;
        let owned = self.owner()? == self.window;
        *current = owned.then_some(content);
        Ok(owned)
    }
}

fn own(content: Content) -> bool {
    OWNER.is_some_and(|owner| owner.own(content).unwrap_or(false))
}

pub fn clear_clipboard_files(_hwnd: Option<HWND>) {
    if let Some(owner) = *OWNER {
        if let Ok(mut content) = owner.content.lock() {
            *content = None;
        }
        let _ = owner.connection.set_selection_owner(
            x11rb::NONE,
            owner.atoms.CLIPBOARD,
            x11rb::CURRENT_TIME,
        );
        let _ = owner.connection.flush();
    }
}

pub fn set_clipboard_files(_hwnd: Option<HWND>, paths: &[PathBuf], cut: bool) -> bool {
    !paths.is_empty()
        && own(Content::Files {
            paths: paths.to_vec(),
            cut,
        })
}

pub fn copy_text_to_clipboard(_hwnd: Option<HWND>, text: &str) -> bool {
    own(Content::Text(text.to_string()))
}

/* What another program has on the clipboard or lets go of in a drag, asked over a connection
of its own so that the threads which answer such questions can go on. */
pub fn fetch(selection: Atom, targets: &[Atom], time: Timestamp) -> Vec<Option<Vec<u8>>> {
    let all = || -> Result<Vec<Option<Vec<u8>>>, Box<dyn std::error::Error>> {
        let asker = connect()?;
        let mut found = Vec::new();
        for target in targets {
            let answer = fetch_one(&asker, selection, *target, time)?;
            /* Whoever does not answer once is not asked again: the window waits for this. */
            if matches!(answer, Fetched::Nothing) {
                break;
            }
            found.push(match answer {
                Fetched::Data(data) => Some(data),
                _ => None,
            });
        }
        Ok(found)
    };
    let mut found = all().unwrap_or_default();
    found.resize(targets.len(), None);
    found
}

enum Fetched {
    Data(Vec<u8>),
    Refused,
    Nothing,
}

fn fetch_one(
    asker: &Owner,
    selection: Atom,
    target: Atom,
    time: Timestamp,
) -> Result<Fetched, Box<dyn std::error::Error>> {
    const PATIENCE: Duration = Duration::from_millis(600);
    let c = &asker.connection;
    let place = asker.atoms.SEXPLORER_DATA;
    c.delete_property(asker.window, place)?;
    c.convert_selection(asker.window, selection, target, place, time)?;
    c.flush()?;
    let mut heard = Instant::now();
    let mut pieces: Option<Vec<u8>> = None;
    while heard.elapsed() < PATIENCE {
        let Some(event) = c.poll_for_event()? else {
            std::thread::sleep(Duration::from_millis(1));
            continue;
        };
        let ready = match &event {
            Event::SelectionNotify(notify) if notify.target != target => false,
            Event::SelectionNotify(notify) if notify.property == x11rb::NONE => {
                return Ok(Fetched::Refused);
            }
            Event::SelectionNotify(_) => true,
            Event::PropertyNotify(change) => {
                pieces.is_some() && change.atom == place && change.state == Property::NEW_VALUE
            }
            _ => false,
        };
        if !ready {
            continue;
        }
        heard = Instant::now();
        let property = c
            .get_property(true, asker.window, place, AtomEnum::ANY, 0, u32::MAX / 4)?
            .reply()?;
        c.flush()?;
        match &mut pieces {
            /* A long list comes in pieces, and an empty one ends it. */
            None if property.type_ == asker.atoms.INCR => pieces = Some(Vec::new()),
            None => return Ok(Fetched::Data(property.value)),
            Some(all) if property.value.is_empty() => {
                return Ok(Fetched::Data(std::mem::take(all)));
            }
            Some(all) => all.extend(property.value),
        }
    }
    Ok(Fetched::Nothing)
}

fn text_of(data: Option<Vec<u8>>) -> Option<String> {
    /* Some programs count the zero that ends a text in C as part of it. */
    let text = String::from_utf8(data?).ok()?;
    Some(text.trim_end_matches('\0').to_string())
}

/* The files of a list of addresses, as a drop brings it. */
pub fn files_from(data: Option<Vec<u8>>) -> Vec<PathBuf> {
    text_of(data).map_or_else(Vec::new, |text| parse_uris(&text))
}

pub(crate) fn parse_copied(text: &str) -> Option<(Vec<PathBuf>, bool)> {
    let text = text
        .strip_prefix("x-special/nautilus-clipboard\n")
        .unwrap_or(text);
    let (verb, list) = text.split_once('\n')?;
    let cut = match verb.trim() {
        "cut" => true,
        "copy" => false,
        _ => return None,
    };
    Some((parse_uris(list), cut)).filter(|(paths, _)| !paths.is_empty())
}

fn read() -> Option<(Vec<PathBuf>, bool)> {
    let owner = (*OWNER)?;
    match owner.content.lock().ok()?.as_ref() {
        Some(Content::Files { paths, cut }) => return Some((paths.clone(), *cut)),
        Some(Content::Text(_)) => return None,
        None => {}
    }
    let a = &owner.atoms;
    let kinds = [a.GNOME_FILES, a.URI_LIST, a.KDE_CUT];
    let mut found = fetch(a.CLIPBOARD, &kinds, x11rb::CURRENT_TIME).into_iter();
    let mut next = || text_of(found.next().flatten());
    let (copied, uris, mark) = (next(), next(), next());
    copied.and_then(|list| parse_copied(&list)).or_else(|| {
        let paths = parse_uris(&uris?);
        let cut = mark.is_some_and(|mark| mark.starts_with('1'));
        Some((paths, cut)).filter(|(paths, _)| !paths.is_empty())
    })
}

static LAST_READ_WAS_CUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn read_clipboard_files() -> ClipboardFileRead {
    use std::sync::atomic::Ordering;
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
    LAST_READ_WAS_CUT.load(std::sync::atomic::Ordering::Acquire)
}

/* What was copied goes away with this process unless the desktop's clipboard manager takes
it over first. */
pub fn hand_over_clipboard() {
    let Some(owner) = *OWNER else { return };
    if owner
        .content
        .lock()
        .map_or(true, |content| content.is_none())
    {
        return;
    }
    let save = || -> Result<(), Box<dyn std::error::Error>> {
        let asker = connect()?;
        let c = &asker.connection;
        let a = &asker.atoms;
        if c.get_selection_owner(a.CLIPBOARD_MANAGER)?.reply()?.owner == x11rb::NONE {
            return Ok(());
        }
        c.convert_selection(
            asker.window,
            a.CLIPBOARD_MANAGER,
            a.SAVE_TARGETS,
            a.SEXPLORER_DATA,
            x11rb::CURRENT_TIME,
        )?;
        c.flush()?;
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(1) {
            match c.poll_for_event()? {
                Some(Event::SelectionNotify(_)) => break,
                Some(_) => {}
                None => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        Ok(())
    };
    let _ = save();
}

#[cfg(test)]
#[path = "../../../../tests/unit/linux_clipboard.rs"]
mod tests;
