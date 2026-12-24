use crate::core::desktop_entries as desktop;
use crate::core::icon_art::{self, Art, Kind};
use crate::gui::icon_system::AppIcon;
use crossbeam_channel::{Sender, unbounded};
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

const LARGE: f32 = 48.0;
const SMALL: f32 = 16.0;

/* How long the look of a folder counts as current. */
const FOLDER_CHECK_AFTER: Duration = Duration::from_secs(5);

struct IconRequest {
    key: String,
    source: Source,
    size: u32,
}

/* What an icon shows. Most items share one of the drawings. */
#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    Art(Art),
    /* A launcher carries its application's icon. */
    Launcher(PathBuf),
}

pub struct IconCache {
    textures: Arc<Mutex<HashMap<String, egui::TextureHandle>>>,
    asked: Mutex<HashMap<String, (Source, u32)>>,
    sender: Sender<IconRequest>,
    ctx: egui::Context,
}

impl IconCache {
    pub fn new(ctx: egui::Context) -> Self {
        let (sender, requests) = unbounded::<IconRequest>();
        let textures = Arc::new(Mutex::new(HashMap::new()));
        let (sink, worker_ctx) = (Arc::clone(&textures), ctx.clone());
        std::thread::spawn(move || {
            while let Ok(request) = requests.recv() {
                let Some(texture) = load(&worker_ctx, &request) else {
                    continue;
                };
                if let Ok(mut textures) = sink.lock() {
                    textures.insert(request.key, texture);
                }
                worker_ctx.request_repaint();
            }
        });
        Self {
            textures,
            asked: Mutex::new(HashMap::new()),
            sender,
            ctx,
        }
    }

    pub fn shortcut_overlay(&self) -> Option<egui::TextureHandle> {
        self.texture(Source::Art(Art::ShortcutArrow), LARGE)
    }

    pub fn picture_icon(&self, _path: &Path, size: u32) -> Option<egui::TextureHandle> {
        let source = Source::Art(Art::File(Kind::Picture));
        self.texture(source, size as f32 / self.ctx.pixels_per_point())
    }

    pub fn get(&self, path: &Path, is_dir: bool) -> Option<egui::TextureHandle> {
        self.texture(source_for(path, is_dir), LARGE)
    }

    pub fn get_small(&self, path: &Path, is_dir: bool) -> Option<egui::TextureHandle> {
        self.texture(source_for(path, is_dir), SMALL)
    }

    pub fn art(&self, art: Art, points: f32) -> Option<egui::TextureHandle> {
        self.texture(Source::Art(art), points)
    }

    /* Drawn for the exact number of pixels, so that small icons stay sharp. */
    fn texture(&self, source: Source, points: f32) -> Option<egui::TextureHandle> {
        let size = (points * self.ctx.pixels_per_point()).round().max(1.0) as u32;
        let key = format!("{source:?}|{size}");
        if let Some(texture) = self.textures.lock().ok()?.get(&key) {
            return Some(texture.clone());
        }
        let mut asked = self.asked.lock().ok()?;
        if !asked.contains_key(&key) {
            asked.insert(key.clone(), (source.clone(), size));
            let _ = self.sender.send(IconRequest { key, source, size });
        }
        None
    }

    /* The drawings never change; the icons of launchers may. What is on screen stays there
    until its replacement is ready, so a refresh never blanks an icon. */
    pub fn invalidate_all(&self) {
        if let Ok(asked) = self.asked.lock() {
            for (key, (source, size)) in asked.iter() {
                if matches!(source, Source::Launcher(_)) {
                    let _ = self.sender.send(IconRequest {
                        key: key.clone(),
                        source: source.clone(),
                        size: *size,
                    });
                }
            }
        }
        if let Ok(mut looks) = FOLDER_LOOKS.lock() {
            looks.expire();
        }
    }

    pub fn get_custom_folder_icon(&self, _path: &Path, _is_dir: bool) -> Option<AppIcon> {
        None
    }
}

fn load(ctx: &egui::Context, request: &IconRequest) -> Option<egui::TextureHandle> {
    let rgba = match &request.source {
        Source::Art(art) => icon_art::rgba(*art, request.size),
        Source::Launcher(path) => launcher_icon(path, request.size)
            .or_else(|| icon_art::rgba(Art::File(Kind::Program), request.size)),
    }?;
    let side = request.size as usize;
    let image = egui::ColorImage::from_rgba_unmultiplied([side, side], &rgba);
    Some(ctx.load_texture(
        format!("icon:{}", request.key),
        image,
        egui::TextureOptions::LINEAR,
    ))
}

fn launcher_icon(path: &Path, size: u32) -> Option<Vec<u8>> {
    let entry = desktop::parse(&std::fs::read_to_string(path).ok()?)?;
    named_icon(entry.get("Icon")?, size)
}

/* An application's icon by the name its launcher gives. */
pub fn named_icon(name: &str, size: u32) -> Option<Vec<u8>> {
    let file = find_icon(name, size)?;
    let data = std::fs::read(&file).ok()?;
    if file.extension().is_some_and(|e| e == "svg") {
        return icon_art::render(&data, size);
    }
    let picture = image::load_from_memory(&data).ok()?;
    let fitted = picture.resize(size, size, image::imageops::FilterType::Lanczos3);
    let mut square = image::RgbaImage::new(size, size);
    let (left, top) = ((size - fitted.width()) / 2, (size - fitted.height()) / 2);
    image::imageops::overlay(&mut square, &fitted.to_rgba8(), left.into(), top.into());
    Some(square.into_raw())
}

fn find_icon(name: &str, size: u32) -> Option<PathBuf> {
    let direct = PathBuf::from(name);
    if direct.is_absolute() {
        return direct.is_file().then_some(direct);
    }
    let mut roots: Vec<PathBuf> = dirs::data_dir().into_iter().collect();
    roots.extend(["/usr/local/share".into(), "/usr/share".into()]);
    roots.push("/var/lib/flatpak/exports/share".into());
    let wanted = [size, 48, 64, 128, 256, 96, 32, 512, 24, 22, 16];
    for root in &roots {
        let theme = root.join("icons/hicolor");
        for size in wanted {
            let file = theme.join(format!("{size}x{size}/apps/{name}.png"));
            if file.is_file() {
                return Some(file);
            }
        }
        let file = theme.join(format!("scalable/apps/{name}.svg"));
        if file.is_file() {
            return Some(file);
        }
        for extension in ["svg", "png"] {
            let file = root.join(format!("pixmaps/{name}.{extension}"));
            if file.is_file() {
                return Some(file);
            }
        }
    }
    None
}

/* The user's own folders and where they are. */
fn known_folder(path: &Path) -> Option<Art> {
    static KNOWN: Mutex<Option<Vec<(PathBuf, Art)>>> = Mutex::new(None);
    let mut known = KNOWN.lock().ok()?;
    let home = dirs::home_dir();
    let list = known.get_or_insert_with(|| {
        [
            (dirs::desktop_dir(), Art::Desktop),
            (dirs::document_dir(), Art::Documents),
            (dirs::download_dir(), Art::Downloads),
            (dirs::audio_dir(), Art::Music),
            (dirs::picture_dir(), Art::Pictures),
            (dirs::video_dir(), Art::Videos),
        ]
        .into_iter()
        .filter_map(|(path, art)| Some((path?, art)))
        .filter(|(path, _)| Some(path) != home.as_ref())
        .collect()
    });
    list.iter()
        .find(|(folder, _)| folder == path)
        .map(|(_, art)| *art)
}

/* Whether each folder holds something, remembered so that drawing never waits for a disk.
An answer that has grown old is still shown while the folder is looked at again. */
#[derive(Default)]
struct FolderLooks {
    known: HashMap<PathBuf, Look>,
}

struct Look {
    filled: Option<bool>,
    /* None: to be looked at again when it is next drawn. */
    checked: Option<Instant>,
}

impl FolderLooks {
    /* How to draw the folder, and whether to look into it. Most folders hold something, so
    that is the guess for a new one. */
    fn see(&mut self, path: &Path, now: Instant) -> (bool, bool) {
        let look = self.known.entry(path.to_path_buf()).or_insert(Look {
            filled: None,
            checked: None,
        });
        let due = look
            .checked
            .is_none_or(|at| now.saturating_duration_since(at) >= FOLDER_CHECK_AFTER);
        if due {
            look.checked = Some(now);
        }
        (look.filled.unwrap_or(true), due)
    }

    /* True: the folder looks different from how it was drawn. */
    fn learn(&mut self, path: PathBuf, filled: bool, now: Instant) -> bool {
        let look = Look {
            filled: Some(filled),
            checked: Some(now),
        };
        let before = self.known.insert(path, look);
        before.is_some_and(|before| before.filled.unwrap_or(true) != filled)
    }

    fn expire(&mut self) {
        for look in self.known.values_mut() {
            look.checked = None;
        }
    }
}

static FOLDER_LOOKS: LazyLock<Mutex<FolderLooks>> = LazyLock::new(Mutex::default);

fn is_filled(path: &Path) -> bool {
    match std::fs::read_dir(path) {
        Ok(mut dir) => dir.next().is_some(),
        /* Nobody can say it is empty. */
        Err(err) => err.kind() == std::io::ErrorKind::PermissionDenied,
    }
}

/* For the thread that lists a folder: its subfolders are known before they are drawn. */
pub fn learn_folder(path: &Path) {
    let filled = is_filled(path);
    if let Ok(mut looks) = FOLDER_LOOKS.lock() {
        looks.learn(path.to_path_buf(), filled, Instant::now());
    }
}

fn folder_art(path: &Path) -> Art {
    if let Some(art) = known_folder(path) {
        return art;
    }
    let Ok(mut looks) = FOLDER_LOOKS.lock() else {
        return Art::Folder;
    };
    let (filled, due) = looks.see(path, Instant::now());
    drop(looks);
    if due {
        look_inside(path.to_path_buf());
    }
    if filled { Art::FolderFull } else { Art::Folder }
}

fn look_inside(path: PathBuf) {
    static WORKER: LazyLock<Sender<PathBuf>> = LazyLock::new(|| {
        let (sender, paths) = unbounded::<PathBuf>();
        std::thread::spawn(move || {
            while let Ok(path) = paths.recv() {
                let filled = is_filled(&path);
                let changed = FOLDER_LOOKS
                    .lock()
                    .is_ok_and(|mut looks| looks.learn(path, filled, Instant::now()));
                if changed {
                    crate::gui::windows::windowsoverrides::request_animation_frame();
                }
            }
        });
        sender
    });
    let _ = WORKER.send(path);
}

fn source_for(path: &Path, is_dir: bool) -> Source {
    let text = path.to_string_lossy();
    if text.starts_with("::") {
        let id = text.to_ascii_lowercase();
        return Source::Art(if id.contains("645ff040") || id.contains("recycle") {
            Art::RecycleBin
        } else if id.contains("everything") {
            Art::Everything
        } else if id.contains("f02c1a0d") {
            Art::Network
        } else if id.contains("679f85cb") || id.contains("f874310e") || id.contains("home") {
            Art::Home
        } else if id.contains("e88865ea") {
            Art::Pictures
        } else {
            Art::ThisPc
        });
    }
    if crate::core::launch::own_place_above(path).is_some() {
        return Source::Art(Art::Network);
    }
    if is_dir {
        return Source::Art(place_art(path).unwrap_or_else(|| folder_art(path)));
    }
    if path.extension().is_some_and(|e| e == "desktop") {
        return Source::Launcher(path.to_path_buf());
    }
    Source::Art(Art::File(icon_art::kind_of(path)))
}

fn place_art(path: &Path) -> Option<Art> {
    if path == Path::new("/") {
        return Some(Art::SystemDrive);
    }
    /* Asked for every folder in every frame: only the last known list, never a read. */
    crate::core::drives::known_drive(path).map(|removable| {
        if removable {
            Art::Removable
        } else {
            Art::Drive
        }
    })
}

pub fn icon_rgba_at_size(path: &Path, size: u32) -> Option<(Vec<u8>, u32, u32)> {
    let rgba = match source_for(path, path.is_dir()) {
        Source::Art(art) => icon_art::rgba(art, size),
        Source::Launcher(path) => {
            launcher_icon(&path, size).or_else(|| icon_art::rgba(Art::File(Kind::Program), size))
        }
    }?;
    Some((rgba, size, size))
}

#[cfg(test)]
#[path = "../../../tests/unit/linux_icons.rs"]
mod tests;
