use crate::core::portable;
use crate::gui::icon_system::AppIcon;
use crossbeam_channel::{Sender, unbounded};
use eframe::egui;
use std::os::windows::ffi::OsStrExt;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HGDIOBJ, ReleaseDC,
};
use windows::Win32::UI::WindowsAndMessaging::HICON;
use windows::{
    Win32::{
        Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL},
        UI::{
            Controls::IImageList,
            Shell::{
                SHFILEINFOW, SHGFI_SYSICONINDEX, SHGFI_USEFILEATTRIBUTES, SHGSI_ICON,
                SHGSI_LARGEICON, SHGetFileInfoW, SHGetImageList, SHGetStockIconInfo,
                SHIL_EXTRALARGE, SHIL_SMALL, SHSTOCKICONID, SHSTOCKICONINFO, SIID_DRIVEUNKNOWN,
                SIID_LINK,
            },
            WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO},
        },
    },
    core::{HSTRING, PCWSTR},
};

struct IconRequest {
    path: PathBuf,
    is_dir: bool,
    generation: u64,
    // SExplorer: 16 px system icons for lists and the navigation pane.
    small: bool,
    /* A refresh asks again for an icon that is already shown; the old texture stays on
    screen until the new one replaces it, so icons never blank out. */
    replace: bool,
}

type IconKey = String;

pub struct IconCache {
    textures: Arc<Mutex<HashMap<IconKey, egui::TextureHandle>>>,
    #[allow(dead_code)]
    stale: Mutex<std::collections::HashSet<String>>,
    icon_indices: Arc<Mutex<HashMap<IconKey, i32>>>,
    sender: Sender<IconRequest>,
    generation: Arc<AtomicU64>,
    ctx: egui::Context,
    shortcut_overlay: Mutex<Option<Option<egui::TextureHandle>>>,
    picture_icons: Mutex<HashMap<(String, u32), Option<egui::TextureHandle>>>,
}

impl IconCache {
    pub fn new(ctx: egui::Context) -> Self {
        let (tx, rx) = unbounded::<IconRequest>();
        let textures = Arc::new(Mutex::new(HashMap::new()));
        let icon_indices = Arc::new(Mutex::new(HashMap::new()));
        let generation = Arc::new(AtomicU64::new(0));

        let textures_bg = textures.clone();
        let icon_indices_bg = icon_indices.clone();
        let generation_bg = generation.clone();
        let ctx_bg = ctx.clone();

        thread::spawn(move || {
            let image_list: IImageList = match unsafe { SHGetImageList(SHIL_EXTRALARGE as i32) } {
                Ok(list) => list,
                Err(_) => return,
            };
            let small_list: Option<IImageList> = unsafe { SHGetImageList(SHIL_SMALL as i32) }.ok();

            while let Ok(req) = rx.recv() {
                if req.generation != generation_bg.load(Ordering::Acquire) {
                    continue;
                }

                let base_key = icon_key(&req.path, req.is_dir);
                let key = if req.small {
                    format!("s|{}", base_key)
                } else {
                    base_key.clone()
                };

                if base_key.starts_with("portable_device") {
                    if !req.replace && textures_bg.lock().unwrap().contains_key(&key) {
                        continue;
                    }
                    if let Some((pixels, w, h)) = get_portable_device_icon_rgba()
                        && req.generation == generation_bg.load(Ordering::Acquire)
                    {
                        let image = egui::ColorImage::from_rgba_unmultiplied(
                            [w as usize, h as usize],
                            &pixels,
                        );
                        let texture =
                            ctx_bg.load_texture(format!("icon_{}", key), image, Default::default());
                        textures_bg.lock().unwrap().insert(key.clone(), texture);
                        ctx_bg.request_repaint();
                        continue;
                    }
                }

                // 1️⃣ Get icon index (cached)
                let icon_index = {
                    let mut idx_cache = icon_indices_bg.lock().unwrap();
                    if req.generation != generation_bg.load(Ordering::Acquire) {
                        continue;
                    }
                    if let Some(&idx) = idx_cache.get(&base_key) {
                        idx
                    } else {
                        let idx =
                            get_icon_index_for_key(&base_key, &req.path, req.is_dir).unwrap_or(0);
                        idx_cache.insert(base_key.clone(), idx);
                        idx
                    }
                };

                if req.generation != generation_bg.load(Ordering::Acquire) {
                    continue;
                }

                // 2️⃣ Skip if texture already exists
                if !req.replace && textures_bg.lock().unwrap().contains_key(&key) {
                    continue;
                }

                // 3️⃣ Fetch icon from system image list
                let list = if req.small {
                    small_list.as_ref().unwrap_or(&image_list)
                } else {
                    &image_list
                };
                if let Some(icon) = get_icon_from_list(list, icon_index) {
                    if let Some((pixels, w, h)) = icon_to_rgba(icon) {
                        let _ = unsafe { DestroyIcon(icon) };

                        let image = egui::ColorImage::from_rgba_unmultiplied(
                            [w as usize, h as usize],
                            &pixels,
                        );
                        let texture =
                            ctx_bg.load_texture(format!("icon_{}", key), image, Default::default());

                        if req.generation == generation_bg.load(Ordering::Acquire) {
                            textures_bg.lock().unwrap().insert(key.clone(), texture);
                            ctx_bg.request_repaint();
                        }
                    }
                }
            }
        });

        Self {
            textures,
            stale: Mutex::new(std::collections::HashSet::new()),
            icon_indices,
            sender: tx,
            generation,
            ctx,
            shortcut_overlay: Mutex::new(None),
            picture_icons: Mutex::new(HashMap::new()),
        }
    }

    /* The arrow Windows draws on shortcut icons. */
    pub fn shortcut_overlay(&self) -> Option<egui::TextureHandle> {
        let mut slot = self.shortcut_overlay.lock().ok()?;
        slot.get_or_insert_with(|| {
            let (rgba, w, h) = stock_icon_rgba(SIID_LINK)?;
            let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
            Some(self.ctx.load_texture(
                "shell:shortcut_overlay",
                image,
                egui::TextureOptions::LINEAR,
            ))
        })
        .clone()
    }

    /* Windows' own icon for an image type, drawn for `size` pixels. */
    pub fn picture_icon(&self, path: &Path, size: u32) -> Option<egui::TextureHandle> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        let mut icons = self.picture_icons.lock().ok()?;
        icons
            .entry((extension.clone(), size))
            .or_insert_with(|| {
                let (file, index) = crate::core::shell_settings::picture_icon_location(&extension);
                let (rgba, w, h) = icon_resource_rgba(&HSTRING::from(file), index, size)?;
                let image =
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                Some(self.ctx.load_texture(
                    format!("shell:picture:{extension}:{size}"),
                    image,
                    egui::TextureOptions::LINEAR,
                ))
            })
            .clone()
    }

    pub fn get(&self, path: &Path, is_dir: bool) -> Option<egui::TextureHandle> {
        self.get_sized(path, is_dir, false)
    }

    /// SExplorer: crisp 16 px system icon (details view, tabs, navigation pane).
    pub fn get_small(&self, path: &Path, is_dir: bool) -> Option<egui::TextureHandle> {
        self.get_sized(path, is_dir, true)
    }

    fn get_sized(&self, path: &Path, is_dir: bool, small: bool) -> Option<egui::TextureHandle> {
        let base = icon_key(path, is_dir);
        let key = if small { format!("s|{}", base) } else { base };

        // Return cached if ready
        if let Some(tex) = self.textures.lock().unwrap().get(&key) {
            if self.stale.lock().unwrap().remove(&key) {
                let _ = self.sender.send(IconRequest {
                    path: path.to_path_buf(),
                    is_dir,
                    generation: self.generation.load(Ordering::Acquire),
                    small,
                    replace: true,
                });
            }
            return Some(tex.clone());
        }

        // Send request for background thread
        let _ = self.sender.send(IconRequest {
            path: path.to_path_buf(),
            is_dir,
            generation: self.generation.load(Ordering::Acquire),
            small,
            replace: false,
        });

        None
    }

    // Re-read shell icons so changes made through Windows folder properties show
    // after a refresh; each icon keeps its old texture until its new one is ready.
    pub fn invalidate_all(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.icon_indices.lock().unwrap().clear();
        let keys: Vec<String> = self.textures.lock().unwrap().keys().cloned().collect();
        self.stale.lock().unwrap().extend(keys);
    }

    // Returns a custom application icon for folders with a recognized name.
    pub fn get_custom_folder_icon(&self, path: &Path, is_dir: bool) -> Option<AppIcon> {
        // SExplorer: always use the real shell icon, like File Explorer.
        if !is_dir || EXPLORER_SHELL_ICONS_ONLY {
            return None;
        }

        let name = path.file_name()?.to_str()?;

        custom_folder_icon(name)
    }
}

// ---------------- helpers ----------------

const EXPLORER_SHELL_ICONS_ONLY: bool = true;

fn icon_key(path: &Path, is_dir: bool) -> String {
    // SExplorer: shell virtual folders such as "::{20D04FE0-...}" (This PC).
    let text = path.to_string_lossy();
    if text.starts_with("::{") {
        return format!("shell:{}", text.to_lowercase());
    }
    if portable::is_portable_device_path(&path.to_path_buf()) {
        if let Some((device_id, _)) = portable::parse_portable_path(&path.to_path_buf()) {
            return format!("portable_device:stock:{}", device_id);
        }
        return "portable_device".to_string();
    }
    if is_dir {
        if is_drive_root(path) {
            format!("drive:{}", path.to_string_lossy().to_lowercase())
        } else {
            // Directory icons can be customized through desktop.ini. Keep the
            // path in the cache key so each directory gets its own shell icon.
            format!("dir:{}", path.to_string_lossy().to_lowercase())
        }
    } else if crate::core::shell_settings::has_per_file_icon(path) {
        /* Programs, shortcuts and icon files each carry their own icon. */
        format!("file:{}", path.to_string_lossy().to_lowercase())
    } else if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        format!("ext:{}", ext.to_lowercase())
    } else {
        "file".to_string()
    }
}

fn is_drive_root(path: &Path) -> bool {
    let s = path.to_string_lossy();
    s.len() >= 3 && s.ends_with(":\\") && path.parent().is_none()
}

fn get_icon_index_for_key(key: &str, path: &Path, is_dir: bool) -> Option<i32> {
    let wide: Vec<u16>;
    let mut flags = SHGFI_SYSICONINDEX;
    let file_attrs = if is_dir {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };

    if key.starts_with("shell:") {
        return shell_namespace_icon_index(path);
    }

    if key.starts_with("drive:") || key.starts_with("file:") {
        wide = path.as_os_str().encode_wide().chain(Some(0)).collect();
    } else if key.starts_with("portable_device") {
        let fake = PathBuf::from("C:\\");
        wide = fake.as_os_str().encode_wide().chain(Some(0)).collect();
    } else if is_dir {
        // Query the actual directory instead of a synthetic "folder" path so
        // Windows can resolve desktop.ini/IconResource customizations.
        wide = path.as_os_str().encode_wide().chain(Some(0)).collect();
    } else {
        let ext = key.strip_prefix("ext:").unwrap_or("");
        let fake = if ext.is_empty() {
            "file".to_string()
        } else {
            format!("file.{}", ext)
        };
        wide = fake.encode_utf16().chain(Some(0)).collect();
        flags |= SHGFI_USEFILEATTRIBUTES;
    }

    unsafe {
        let mut info = std::mem::zeroed::<SHFILEINFOW>();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            file_attrs,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            flags,
        );
        if res == 0 { None } else { Some(info.iIcon) }
    }
}

// Icon index for a shell namespace item given by its parsing name.
fn shell_namespace_icon_index(path: &Path) -> Option<i32> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{SHGFI_PIDL, SHParseDisplayName};
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
        SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut pidl, 0, None).ok()?;
        if pidl.is_null() {
            return None;
        }
        let mut info = std::mem::zeroed::<SHFILEINFOW>();
        let res = SHGetFileInfoW(
            PCWSTR(pidl as *const u16),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_PIDL | SHGFI_SYSICONINDEX,
        );
        CoTaskMemFree(Some(pidl as *const _));
        if res == 0 { None } else { Some(info.iIcon) }
    }
}

fn get_icon_from_list(list: &IImageList, index: i32) -> Option<HICON> {
    unsafe { list.GetIcon(index, 0).ok() }
}

/* An item's icon drawn at `size` straight from its icon resource, as Explorer
does for its large icon views: the best size the resource has, scaled. */
pub fn icon_rgba_at_size(path: &Path, size: u32) -> Option<(Vec<u8>, u32, u32)> {
    use windows::Win32::UI::Shell::SHGFI_ICONLOCATION;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut info = std::mem::zeroed::<SHFILEINFOW>();
        let res = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICONLOCATION,
        );
        if res == 0 {
            return None;
        }
        let len = info.szDisplayName.iter().position(|&c| c == 0).unwrap_or(0);
        if len == 0 || info.szDisplayName[0] == u16::from(b'*') {
            return None;
        }
        let location = HSTRING::from_wide(&info.szDisplayName[..len]);
        icon_resource_rgba(&location, info.iIcon, size)
    }
}

pub(crate) fn icon_resource_rgba(
    file: &HSTRING,
    index: i32,
    size: u32,
) -> Option<(Vec<u8>, u32, u32)> {
    use windows::Win32::UI::Shell::SHDefExtractIconW;
    unsafe {
        let mut large = HICON::default();
        SHDefExtractIconW(file, index, 0, Some(&mut large), None, size)
            .ok()
            .ok()?;
        if large.0.is_null() {
            return None;
        }
        let rgba = icon_to_rgba(large);
        let _ = DestroyIcon(large);
        rgba
    }
}

fn get_portable_device_icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    stock_icon_rgba(SIID_DRIVEUNKNOWN)
}

fn stock_icon_rgba(id: SHSTOCKICONID) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let mut info = SHSTOCKICONINFO::default();
        info.cbSize = std::mem::size_of::<SHSTOCKICONINFO>() as u32;
        SHGetStockIconInfo(id, SHGSI_ICON | SHGSI_LARGEICON, &mut info).ok()?;

        if info.hIcon.0.is_null() {
            return None;
        }

        let rgba = icon_to_rgba(info.hIcon);
        let _ = DestroyIcon(info.hIcon);
        rgba
    }
}

fn icon_to_rgba(icon: HICON) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let mut icon_info = ICONINFO::default();
        GetIconInfo(icon, &mut icon_info).ok()?;

        let mut bmp = BITMAP::default();
        if GetObjectW(
            icon_info.hbmColor.into(),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut _ as _),
        ) == 0
        {
            return None;
        }

        let width = bmp.bmWidth as u32;
        let height = bmp.bmHeight as u32;

        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let hdc = GetDC(None);

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = width as i32;
        bmi.bmiHeader.biHeight = -(height as i32);
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB.0;

        let res = GetDIBits(
            hdc,
            icon_info.hbmColor,
            0,
            height,
            Some(pixels.as_mut_ptr() as _),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, hdc);

        let _ = DeleteObject(HGDIOBJ(icon_info.hbmColor.0));
        let _ = DeleteObject(HGDIOBJ(icon_info.hbmMask.0));

        if res == 0 {
            return None;
        }

        // Convert BGRA -> RGBA
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }

        Some((pixels, width, height))
    }
}

fn custom_folder_icon(name: &str) -> Option<AppIcon> {
    if name.eq_ignore_ascii_case("Music") {
        Some(AppIcon::MusicNotes)
    } else if name.eq_ignore_ascii_case("Pictures") {
        Some(AppIcon::Image)
    } else if name.eq_ignore_ascii_case("Videos") {
        Some(AppIcon::VideoCamera)
    } else if name.eq_ignore_ascii_case("Downloads") {
        Some(AppIcon::DownloadSimple)
    } else if name.eq_ignore_ascii_case("Documents") {
        Some(AppIcon::FileText)
    } else {
        None
    }
}
