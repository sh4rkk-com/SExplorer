/* Installed applications and file types, from the freedesktop.org files that every Linux
desktop shares, and the ways to start things: files, programs, commands and a terminal.
macOS takes apps and types from LaunchServices (core/macos/apple.rs) and starts things with
`open`; the freedesktop.org readers stay built and tested there, but go unused. */
#![cfg_attr(target_os = "macos", allow(dead_code))]

use crate::core::utils::files::plain_reason;
use std::collections::{HashMap, HashSet};
use std::io::{Error, ErrorKind, Read, Result};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
#[cfg(target_os = "linux")]
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    /* The file name, such as "org.gnome.gedit.desktop". */
    pub id: String,
    pub name: String,
    pub exec: String,
    pub icon: String,
    pub terminal: bool,
    pub hidden: bool,
    pub types: Vec<String>,
}

pub fn parse(text: &str) -> Option<HashMap<String, String>> {
    let mut entry = HashMap::new();
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            if inside {
                break;
            }
            inside = line == "[Desktop Entry]";
        } else if inside
            && !line.starts_with('#')
            && let Some((key, value)) = line.split_once('=')
        {
            entry.insert(key.trim().to_string(), unescape(value.trim()));
        }
    }
    inside.then_some(entry).filter(|entry| !entry.is_empty())
}

/* Every value may hold these; the quoting of an Exec line comes on top of it. */
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        let meant = match (ch, chars.peek()) {
            ('\\', Some('s')) => ' ',
            ('\\', Some('n')) => '\n',
            ('\\', Some('t')) => '\t',
            ('\\', Some('r')) => '\r',
            ('\\', Some('\\')) => '\\',
            _ => {
                out.push(ch);
                continue;
            }
        };
        chars.next();
        out.push(meant);
    }
    out
}

/* One word of an Exec line that stands for exactly this text. */
pub fn quoted_for_exec(text: &str) -> String {
    let mut quoted = String::from("\"");
    for ch in text.chars() {
        match ch {
            /* Once for the quoting, and each backslash of that once more for the value. */
            '\\' => quoted.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(ch);
            }
            '%' => quoted.push_str("%%"),
            ch => quoted.push(ch),
        }
    }
    quoted.push('"');
    quoted
}

pub fn app_from(id: &str, text: &str) -> Option<App> {
    let entry = parse(text)?;
    let is = |key: &str| entry.get(key).is_some_and(|v| v == "true");
    if entry.get("Type").is_some_and(|t| t != "Application") || is("Hidden") {
        return None;
    }
    let get = |key: &str| entry.get(key).cloned().unwrap_or_default();
    Some(App {
        id: id.to_string(),
        name: entry.get("Name")?.clone(),
        exec: entry.get("Exec")?.clone(),
        icon: get("Icon"),
        terminal: is("Terminal"),
        hidden: is("NoDisplay"),
        types: get("MimeType")
            .split(';')
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .collect(),
    })
}

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = dirs::data_dir().into_iter().collect();
    let system = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    dirs.extend(std::env::split_paths(&system));
    let mut seen = HashSet::new();
    dirs.retain(|dir| seen.insert(dir.clone()));
    dirs
}

#[cfg(target_os = "macos")]
fn app_of(bundle: crate::core::apple::AppBundle) -> App {
    let id = bundle.path.to_string_lossy().into_owned();
    App {
        id: id.clone(),
        name: bundle.name,
        exec: String::new(),
        icon: id,
        terminal: false,
        hidden: false,
        types: Vec::new(),
    }
}

/* Every app in the Applications folders. */
#[cfg(target_os = "macos")]
pub fn apps() -> Vec<App> {
    crate::core::apple::installed_apps()
        .into_iter()
        .map(app_of)
        .collect()
}

/* Every installed application; the user's own files come before the system's. */
#[cfg(target_os = "linux")]
pub fn apps() -> Vec<App> {
    static CACHE: Mutex<Option<(Instant, Vec<App>)>> = Mutex::new(None);
    let Ok(mut cache) = CACHE.lock() else {
        return Vec::new();
    };
    if let Some((read, apps)) = cache.as_ref()
        && read.elapsed() < Duration::from_secs(60)
    {
        return apps.clone();
    }
    let mut seen = HashSet::new();
    let mut apps = Vec::new();
    for dir in data_dirs() {
        let root = dir.join("applications");
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e == "desktop")
                    && let Ok(relative) = path.strip_prefix(&root)
                {
                    let id = relative.to_string_lossy().replace('/', "-");
                    if seen.insert(id.clone())
                        && let Ok(text) = std::fs::read_to_string(&path)
                    {
                        apps.extend(app_from(&id, &text));
                    }
                }
            }
        }
    }
    *cache = Some((Instant::now(), apps.clone()));
    apps
}

struct Types {
    by_extension: HashMap<String, String>,
    by_name: HashMap<String, String>,
    parents: HashMap<String, Vec<String>>,
}

static TYPES: LazyLock<Types> = LazyLock::new(|| {
    let mut types = Types {
        by_extension: HashMap::new(),
        by_name: HashMap::new(),
        parents: HashMap::new(),
    };
    for dir in data_dirs().into_iter().map(|dir| dir.join("mime")) {
        /* weight:type:pattern, the heaviest first. */
        for line in read_lines(&dir.join("globs2")) {
            let mut fields = line.splitn(3, ':').skip(1);
            let (Some(kind), Some(pattern)) = (fields.next(), fields.next()) else {
                continue;
            };
            let pattern = pattern.split(':').next().unwrap_or(pattern).to_lowercase();
            let (map, key) = match pattern.strip_prefix("*.") {
                Some(extension) => (&mut types.by_extension, extension.to_string()),
                None => (&mut types.by_name, pattern),
            };
            map.entry(key).or_insert_with(|| kind.to_string());
        }
        for line in read_lines(&dir.join("subclasses")) {
            if let Some((child, parent)) = line.split_once(' ') {
                types
                    .parents
                    .entry(child.to_string())
                    .or_default()
                    .push(parent.to_string());
            }
        }
    }
    types
});

fn read_lines(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .map(|text| {
            text.lines()
                .filter(|line| !line.starts_with('#'))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/* "a.tar.gz" is looked up as "tar.gz" before "gz". */
#[cfg(target_os = "macos")]
pub fn type_from_name(name: &str) -> Option<String> {
    let name = name.to_lowercase();
    name.match_indices('.')
        .filter(|(at, _)| *at > 0)
        .find_map(|(at, _)| crate::core::apple::mime_for_extension(&name[at + 1..]))
}

#[cfg(target_os = "linux")]
pub fn type_from_name(name: &str) -> Option<String> {
    let name = name.to_lowercase();
    if let Some(kind) = TYPES.by_name.get(&name) {
        return Some(kind.clone());
    }
    /* "a.tar.gz" is looked up as "tar.gz" before "gz". */
    name.match_indices('.')
        .filter(|(at, _)| *at > 0)
        .find_map(|(at, _)| TYPES.by_extension.get(&name[at + 1..]).cloned())
}

pub fn type_of(path: &Path) -> String {
    if path.is_dir() {
        return "inode/directory".to_string();
    }
    /* Reading from a pipe or a device can wait for ever. */
    if std::fs::metadata(path).is_ok_and(|meta| !meta.is_file()) {
        return "application/octet-stream".to_string();
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    type_from_name(&name).unwrap_or_else(|| {
        let mut start = Vec::new();
        let read =
            std::fs::File::open(path).and_then(|file| file.take(2048).read_to_end(&mut start));
        let kind = match read {
            Ok(_) if start.starts_with(b"\x7fELF") => "application/x-executable",
            Ok(_) if start.starts_with(b"%PDF") => "application/pdf",
            Ok(_) if start.starts_with(b"\x89PNG") => "image/png",
            Ok(_) if start.starts_with(b"\xff\xd8\xff") => "image/jpeg",
            Ok(_) if start.starts_with(b"#!") => "application/x-shellscript",
            Ok(_) if !start.contains(&0) => "text/plain",
            _ => "application/octet-stream",
        };
        kind.to_string()
    })
}

/* The type and everything it is a kind of: Rust source is also plain text. */
fn with_parents(kind: &str) -> Vec<String> {
    let mut all = vec![kind.to_string()];
    let mut at = 0;
    while at < all.len() {
        for parent in TYPES.parents.get(&all[at]).into_iter().flatten() {
            if !all.contains(parent) {
                all.push(parent.clone());
            }
        }
        at += 1;
    }
    if kind.starts_with("text/") && !all.iter().any(|t| t == "text/plain") {
        all.push("text/plain".to_string());
    }
    all
}

#[derive(Default)]
struct Associations {
    default: HashMap<String, Vec<String>>,
    added: HashMap<String, Vec<String>>,
    removed: HashMap<String, Vec<String>>,
}

fn associations() -> Associations {
    let mut found = Associations::default();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let desktops: Vec<String> = desktop
        .split(':')
        .filter(|name| !name.is_empty())
        .map(|name| format!("{}-mimeapps.list", name.to_lowercase()))
        .chain(["mimeapps.list".to_string()])
        .collect();
    let dirs = dirs::config_dir()
        .into_iter()
        .chain([PathBuf::from("/etc/xdg")])
        .chain(data_dirs().into_iter().map(|dir| dir.join("applications")));
    for dir in dirs {
        for name in desktops.iter().map(String::as_str).chain(["defaults.list"]) {
            let mut section = String::new();
            for line in read_lines(&dir.join(name)) {
                if line.starts_with('[') {
                    section = line.trim().to_string();
                    continue;
                }
                let Some((kind, ids)) = line.split_once('=') else {
                    continue;
                };
                let map = match section.as_str() {
                    "[Default Applications]" => &mut found.default,
                    "[Added Associations]" => &mut found.added,
                    "[Removed Associations]" => &mut found.removed,
                    _ => continue,
                };
                map.entry(kind.trim().to_string()).or_default().extend(
                    ids.split(';')
                        .map(str::trim)
                        .filter(|id| !id.is_empty())
                        .map(str::to_string),
                );
            }
        }
    }
    found
}

/* The applications that open a file of this type, the default one first. */
#[cfg(target_os = "macos")]
pub fn apps_for_type(kind: &str) -> Vec<App> {
    crate::core::apple::apps_for_mime(kind)
        .into_iter()
        .map(app_of)
        .collect()
}

/* The applications that open a file of this type, the default one first. */
#[cfg(target_os = "linux")]
pub fn apps_for_type(kind: &str) -> Vec<App> {
    let apps = apps();
    let by_id = |id: &String| apps.iter().find(|app| app.id == *id).cloned();
    let chosen = associations();
    let kinds = with_parents(kind);
    let of = |map: &HashMap<String, Vec<String>>, kind: &String| -> Vec<App> {
        map.get(kind)
            .into_iter()
            .flatten()
            .filter_map(by_id)
            .collect()
    };
    let mut list: Vec<App> = Vec::new();
    for kind in &kinds {
        list.extend(of(&chosen.default, kind));
        list.extend(of(&chosen.added, kind));
        list.extend(apps.iter().filter(|app| app.types.contains(kind)).cloned());
    }
    let mut seen = HashSet::new();
    let removed = |app: &App| {
        kinds.iter().any(|kind| {
            chosen
                .removed
                .get(kind)
                .is_some_and(|ids| ids.contains(&app.id))
        })
    };
    list.retain(|app| seen.insert(app.id.clone()) && !removed(app));
    list
}

/* Splits an Exec line and puts the files in. Quotes and backslashes as the
desktop entry specification has them. */
pub fn exec_args(app: &App, files: &[PathBuf]) -> Vec<std::ffi::OsString> {
    let mut out: Vec<std::ffi::OsString> = Vec::new();
    for word in split_words(&app.exec) {
        match word.as_str() {
            "%f" | "%u" => out.extend(files.first().map(|f| f.clone().into_os_string())),
            "%F" | "%U" => out.extend(files.iter().map(|f| f.clone().into_os_string())),
            "%i" if !app.icon.is_empty() => {
                out.push("--icon".into());
                out.push(app.icon.clone().into());
            }
            "%c" => out.push(app.name.clone().into()),
            "%i" | "%k" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
            _ => out.push(filled_in(&word, app, files.first())),
        }
    }
    out
}

/* Goes through the word once, so that a file name with a % in it stays as it is. */
fn filled_in(word: &str, app: &App, file: Option<&PathBuf>) -> std::ffi::OsString {
    let mut out = std::ffi::OsString::new();
    let mut parts = word.split('%');
    out.push(parts.next().unwrap_or_default());
    while let Some(part) = parts.next() {
        let mut rest = part.chars();
        match rest.next() {
            /* Two in a row: the second one is meant. */
            None => {
                out.push("%");
                out.push(parts.next().unwrap_or_default());
                continue;
            }
            Some('f' | 'u' | 'F' | 'U') => out.push(file.map_or("".as_ref(), |f| f.as_os_str())),
            Some('c') => out.push(&app.name),
            Some('i' | 'k' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm') => {}
            Some(_) => {
                out.push("%");
                rest = part.chars();
            }
        }
        out.push(rest.as_str());
    }
    out
}

pub fn split_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut chars = line.chars();
    while let Some(ch) = chars.next() {
        match (ch, quote) {
            ('\\', None | Some('"')) => {
                if let Some(next) = chars.next() {
                    word.get_or_insert_default().push(next);
                }
            }
            (ch, Some(open)) if ch == open => quote = None,
            (ch, Some(_)) => word.get_or_insert_default().push(ch),
            ('"' | '\'', None) => {
                quote = Some(ch);
                word.get_or_insert_default();
            }
            (ch, None) if ch.is_whitespace() => words.extend(word.take()),
            (ch, None) => word.get_or_insert_default().push(ch),
        }
    }
    words.extend(word);
    words
}

/* Starts a program on its own: it goes on when this window is closed. */
pub fn start(mut command: Command) -> Result<()> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    let mut child = command.spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn folder_for(files: &[PathBuf]) -> Option<&Path> {
    files.first()?.parent().filter(|dir| dir.is_dir())
}

#[cfg(target_os = "macos")]
pub fn start_app(app: &App, files: &[PathBuf]) -> Result<()> {
    start(crate::core::apple::open_with(Path::new(&app.id), files))
}

#[cfg(target_os = "linux")]
pub fn start_app(app: &App, files: &[PathBuf]) -> Result<()> {
    let takes_many = ["%F", "%U"].iter().any(|code| app.exec.contains(code));
    let takes_one = ["%f", "%u"].iter().any(|code| app.exec.contains(code));
    let batches: Vec<&[PathBuf]> = if takes_one && !takes_many && files.len() > 1 {
        files.chunks(1).collect()
    } else {
        vec![files]
    };
    for files in batches {
        let mut args = exec_args(app, files);
        if !takes_one && !takes_many {
            args.extend(files.iter().map(|file| file.clone().into_os_string()));
        }
        if app.terminal {
            start_in_terminal(&args, folder_for(files))?;
            continue;
        }
        let (program, args) = args
            .split_first()
            .ok_or_else(|| Error::other("the application names no program"))?;
        let mut command = Command::new(program);
        command.args(args);
        if let Some(dir) = folder_for(files) {
            command.current_dir(dir);
        }
        start(command)?;
    }
    Ok(())
}

pub fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/* A program that a double-click runs. Scripts are opened to read; the address bar and
the terminal run them. On Windows drives every file counts as executable, so the start of
the file decides. */
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn is_program(path: &Path) -> bool {
    let mut start = [0u8; 4];
    is_executable(path)
        && std::fs::File::open(path)
            .and_then(|mut file| file.read_exact(&mut start))
            .is_ok()
        && start == *b"\x7fELF"
}

/* What double-click and "Open" do. On macOS LaunchServices knows the app for every file,
and starts apps, which are folders there, as well. */
#[cfg(target_os = "macos")]
pub fn open(path: &Path) -> Result<()> {
    let mut command = Command::new("/usr/bin/open");
    command.arg("--").arg(path);
    start(command)
}

/* What double-click and "Open" do. */
#[cfg(target_os = "linux")]
pub fn open(path: &Path) -> Result<()> {
    if path.extension().is_some_and(|e| e == "desktop")
        && is_executable(path)
        && let Ok(text) = std::fs::read_to_string(path)
        && let Some(app) = app_from("", &text)
    {
        return start_app(&app, &[]);
    }
    let kind = type_of(path);
    let is_library = kind.contains("sharedlib");
    if is_program(path) && !is_library {
        let mut command = Command::new(path);
        if let Some(dir) = path.parent() {
            command.current_dir(dir);
        }
        return start(command);
    }
    let files = [path.to_path_buf()];
    match apps_for_type(&kind).first() {
        Some(app) => start_app(app, &files),
        None => Err(Error::other(format!(
            "No application is set to open this type of file ({kind}). Use \"Open with\" to choose one."
        ))),
    }
}

pub fn open_or_tell(path: &Path) {
    if let Err(err) = open(path) {
        crate::core::file_dialogs::tell(&path.display().to_string(), plain_reason(&err));
    }
}

pub fn open_url(url: &str) -> Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "xdg-open"
    };
    let mut command = Command::new(opener);
    command.arg(url);
    start(command)
}

pub fn gsetting(schema: &str, key: &str) -> Option<String> {
    let output = Command::new("gsettings")
        .args(["get", schema, key])
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let text = String::from_utf8(output.stdout).ok()?;
    let text = text.trim().trim_matches('\'');
    (!text.is_empty()).then(|| text.to_string())
}

pub fn find_program(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let path = PathBuf::from(name);
        return is_executable(&path).then_some(path);
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|path| is_executable(path))
}

/* The user's terminal and the option it wants before a command. */
fn terminal() -> Result<(PathBuf, Option<&'static str>)> {
    let configured = [
        std::env::var("TERMINAL").ok(),
        gsetting("org.cinnamon.desktop.default-applications.terminal", "exec"),
        gsetting("org.gnome.desktop.default-applications.terminal", "exec"),
        gsetting("org.mate.applications-terminal", "exec"),
    ];
    let usual = [
        "x-terminal-emulator",
        "kitty",
        /* macOS keeps apps out of PATH. */
        "/Applications/kitty.app/Contents/MacOS/kitty",
        "gnome-terminal",
        "konsole",
        "xfce4-terminal",
        "alacritty",
        "foot",
        "xterm",
    ];
    let program = configured
        .into_iter()
        .flatten()
        .chain(usual.into_iter().map(str::to_string))
        .find_map(|name| find_program(&name))
        .ok_or_else(|| Error::new(ErrorKind::NotFound, "no terminal is installed"))?;
    let name = program
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let option = match name.as_str() {
        "kitty" | "foot" => None,
        "gnome-terminal" | "kgx" | "ptyxis" => Some("--"),
        "xfce4-terminal" | "mate-terminal" => Some("-x"),
        _ => Some("-e"),
    };
    Ok((program, option))
}

pub fn open_terminal(dir: &Path) -> Result<()> {
    /* Every Mac has Terminal, which LaunchServices opens in a folder. */
    #[cfg(target_os = "macos")]
    if terminal().is_err() {
        let mut command = Command::new("/usr/bin/open");
        command.args(["-a", "Terminal"]).arg(dir);
        return start(command);
    }
    let mut command = Command::new(terminal()?.0);
    command.current_dir(dir);
    start(command)
}

pub fn start_in_terminal(args: &[std::ffi::OsString], dir: Option<&Path>) -> Result<()> {
    let (program, option) = terminal()?;
    let mut command = Command::new(program);
    command.args(option).args(args);
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    start(command)
}

/* What a line typed into the address bar starts. */
#[derive(Clone, Debug, PartialEq)]
pub enum Typed {
    Terminal,
    Window,
    App(App),
    InTerminal,
}

/* None: this is no command, so it was meant as a path. */
pub fn recognise(line: &str, dir: &Path) -> Option<Typed> {
    let words = split_words(line);
    /* "NAME=value command" is a command too. */
    let first = words.iter().find(|word| {
        !word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    })?;
    let alone = words.len() == 1;
    match first.to_lowercase().trim_end_matches(".exe") {
        "cmd" | "powershell" | "pwsh" | "wt" if alone && find_program(first).is_none() => {
            return Some(Typed::Terminal);
        }
        "explorer" if find_program(first).is_none() => return Some(Typed::Window),
        "notepad" if find_program(first).is_none() => {
            let app = apps_for_type("text/plain").into_iter().next()?;
            return Some(Typed::App(app));
        }
        _ => {}
    }
    let program = if first.contains('/') {
        dir.join(first)
    } else if let Some(program) = find_program(first) {
        program
    } else {
        /* The desktop starts SExplorer without what the shell's own start-up files add:
        more folders with programs, aliases and functions. */
        let meant_for_a_shell = reads_as_command(&words) || shell_knows(first);
        return meant_for_a_shell.then_some(Typed::InTerminal);
    };
    if !is_executable(&program) {
        return None;
    }
    let same = |app: &App| {
        split_words(&app.exec)
            .iter()
            .find(|word| *word != "env" && !word.contains('='))
            .and_then(|word| find_program(word))
            .is_some_and(|other| other == program)
    };
    /* A shell line or a program without a window belongs in a terminal. */
    let plain = !line.contains(['|', '>', '<', ';', '&', '$', '`', '*', '?'])
        && words.first() == Some(first);
    match apps().into_iter().find(same) {
        Some(app) if plain && !app.terminal => Some(Typed::App(app)),
        _ => Some(Typed::InTerminal),
    }
}

/* An option after the first word: no folder is called that, so whatever is wrong with the
line is for the shell to say. */
fn reads_as_command(words: &[String]) -> bool {
    words.iter().skip(1).any(|word| {
        let name = word.trim_start_matches('-');
        name.len() < word.len() && name.starts_with(|c: char| c.is_ascii_alphabetic())
    })
}

fn user_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/sh".to_string())
}

/* Asks the user's shell, as it is in a terminal, whether it has a command of this name. */
fn shell_knows(name: &str) -> bool {
    const LONGEST_WAIT: Duration = Duration::from_secs(2);
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c))
        || name.starts_with('-')
    {
        return false;
    }
    let mut command = Command::new(user_shell());
    command
        .args(["-i", "-c", &format!("command -v {name}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    /* A session of its own: an interactive shell would take over the terminal that
    SExplorer was started from. */
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let begun = Instant::now();
    while begun.elapsed() < LONGEST_WAIT {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

/* Runs a line from the address bar in the folder that is open, as File Explorer does.
False: it is not a command. */
pub fn run_typed(line: &str, dir: &Path) -> Result<bool> {
    let Some(kind) = recognise(line, dir) else {
        return Ok(false);
    };
    let words = split_words(line);
    match kind {
        Typed::Terminal => open_terminal(dir)?,
        Typed::Window => {
            let target = words
                .get(1)
                .map_or(dir.to_path_buf(), |path| dir.join(path));
            crate::core::window_family::open_window(vec![target]);
        }
        Typed::App(app) => {
            let is_alias = find_program(&words[0]).is_none() && !words[0].contains('/');
            let program = if is_alias {
                split_words(&app.exec).into_iter().next()
            } else {
                words.first().cloned()
            };
            let mut command =
                Command::new(program.ok_or_else(|| Error::other("nothing to start"))?);
            command.args(&words[1..]).current_dir(dir);
            start(command)?;
        }
        Typed::InTerminal => {
            /* The terminal stays open afterwards, so the output can be read. */
            let args = [
                "/bin/sh".into(),
                "-c".into(),
                "\"$1\" -i -c \"$2\"; exec \"$1\"".into(),
                "sh".into(),
                user_shell().into(),
                line.into(),
            ];
            start_in_terminal(&args, Some(dir))?;
        }
    }
    Ok(true)
}

#[cfg(test)]
#[path = "../../../tests/unit/linux_desktop_entries.rs"]
mod tests;
