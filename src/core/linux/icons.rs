use crate::core::desktop_entries as desktop;
use crate::core::icon_art::{self, Art, Kind};
use crate::gui::icon_system::AppIcon;
use crossbeam_channel::{Sender, unbounded};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const LARGE: f32 = 48.0;
const SMALL: f32 = 16.0;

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
    asked: Mutex<HashSet<String>>,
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
            asked: Mutex::new(HashSet::new()),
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
        if self.asked.lock().ok()?.insert(key.clone()) {
            let _ = self.sender.send(IconRequest { key, source, size });
        }
        None
    }

    /* The drawings never change; the icons of launchers may. */
    pub fn invalidate_all(&self) {
        if let Ok(mut asked) = self.asked.lock() {
            asked.retain(|key| !key.starts_with("Launcher"));
        }
        if let Ok(mut textures) = self.textures.lock() {
            textures.retain(|key, _| !key.starts_with("Launcher"));
        }
        forget_folders();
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

/* Whether a folder holds something, remembered so that drawing never waits for a disk. */
static FILLED: Mutex<Option<HashMap<PathBuf, bool>>> = Mutex::new(None);

fn forget_folders() {
    if let Ok(mut filled) = FILLED.lock() {
        *filled = None;
    }
}

fn folder_art(path: &Path) -> Art {
    if let Some(art) = known_folder(path) {
        return art;
    }
    let Ok(mut cache) = FILLED.lock() else {
        return Art::Folder;
    };
    let cache = cache.get_or_insert_with(HashMap::new);
    if let Some(&filled) = cache.get(path) {
        return if filled { Art::FolderFull } else { Art::Folder };
    }
    cache.insert(path.to_path_buf(), false);
    let path = path.to_path_buf();
    look_inside(path);
    Art::Folder
}

fn look_inside(path: PathBuf) {
    static WORKER: std::sync::OnceLock<Sender<PathBuf>> = std::sync::OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (sender, paths) = unbounded::<PathBuf>();
        std::thread::spawn(move || {
            while let Ok(path) = paths.recv() {
                let filled = std::fs::read_dir(&path).is_ok_and(|mut dir| dir.next().is_some());
                if filled && let Ok(mut cache) = FILLED.lock() {
                    cache.get_or_insert_with(HashMap::new).insert(path, true);
                    drop(cache);
                    crate::gui::windows::windowsoverrides::request_animation_frame();
                }
            }
        });
        sender
    });
    let _ = worker.send(path);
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
