use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::LazyLock;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::*;

unsafe fn get_file_path_from_font_file(file: &IDWriteFontFile) -> Option<String> {
    let mut key_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
    let mut key_size: u32 = 0;

    let loader = unsafe {
        file.GetReferenceKey(&mut key_ptr, &mut key_size).ok()?;
        file.GetLoader().ok()?
    };

    let local_loader = loader.cast::<IDWriteLocalFontFileLoader>().ok()?;

    let mut path_buffer = vec![0u16; 512];

    unsafe {
        local_loader
            .GetFilePathFromKey(key_ptr, key_size, &mut path_buffer)
            .ok()?;
    }

    let end = path_buffer
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(path_buffer.len());

    Some(String::from_utf16_lossy(&path_buffer[..end]))
}

static SYSTEM_FONTS: LazyLock<Vec<String>> =
    LazyLock::new(|| get_system_fonts().unwrap_or_default());

static FONT_PATHS: LazyLock<HashMap<String, PathBuf>> = LazyLock::new(|| get_font_file_paths());

unsafe fn extract_localized_string(localized: &IDWriteLocalizedStrings) -> Result<String> {
    let length = unsafe { localized.GetStringLength(0)? };

    let mut buffer = vec![0u16; (length + 1) as usize];

    unsafe {
        localized.GetString(0, &mut buffer)?;
    }

    Ok(String::from_utf16_lossy(&buffer[..length as usize]))
}

pub fn get_font_list() -> &'static [String] {
    &SYSTEM_FONTS
}

pub fn load_font_data(font_name: &str) -> Option<Vec<u8>> {
    let path = get_font_path(font_name)?;
    std::fs::read(&path).ok()
}

/* Windows' own fonts are not needed beyond the bundled ones. */
pub(super) fn fallback_fonts() -> Vec<(String, egui::FontData)> {
    Vec::new()
}

/* Segoe UI Semibold, read from Windows at runtime like the icon font. */
pub fn semibold_font() -> Option<Vec<u8>> {
    std::fs::read(windows_font("seguisb.ttf")).ok()
}

/* Segoe Fluent Icons, or Segoe MDL2 Assets on Windows 10. The font is not bundled. */
pub fn icon_font() -> Option<Vec<u8>> {
    ["SegoeIcons.ttf", "segmdl2.ttf"]
        .into_iter()
        .find_map(|file| std::fs::read(windows_font(file)).ok())
}

fn windows_font(file: &str) -> PathBuf {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    PathBuf::from(windir).join("Fonts").join(file)
}

fn get_system_fonts() -> Result<Vec<String>> {
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;

        let mut collection: Option<IDWriteFontCollection> = None;
        factory.GetSystemFontCollection(&mut collection, true)?;

        let collection = collection.ok_or(Error::from(E_FAIL))?;
        let count = collection.GetFontFamilyCount();
        let mut fonts = Vec::with_capacity(count as usize);

        for i in 0..count {
            if let Ok(family) = collection.GetFontFamily(i) {
                if let Ok(localized_names) = family.GetFamilyNames() {
                    if let Ok(name) = extract_localized_string(&localized_names) {
                        if !name.is_empty() {
                            fonts.push(name);
                        }
                    }
                }
            }
        }

        fonts.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
        Ok(fonts)
    }
}

unsafe fn regular_file_of_family(family: &IDWriteFontFamily) -> Option<PathBuf> {
    unsafe {
        let font = family
            .GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )
            .ok()?;
        let face = font.CreateFontFace().ok()?;
        let mut num_files: u32 = 0;
        face.GetFiles(&mut num_files, None).ok()?;
        if num_files == 0 {
            return None;
        }
        let mut files: Vec<Option<IDWriteFontFile>> = vec![None; num_files as usize];
        face.GetFiles(
            &mut num_files,
            Some(files.as_mut_ptr() as *mut Option<IDWriteFontFile>),
        )
        .ok()?;
        let file = files.into_iter().next().flatten()?;
        get_file_path_from_font_file(&file).map(PathBuf::from)
    }
}

/* Opening every installed font to find one took over half a second on a PC
with many fonts, and it ran before the first frame. The family is looked up by
name first; the full scan is only for names DirectWrite does not know. */
pub(crate) fn system_font_file(font_name: &str) -> Option<PathBuf> {
    let name: Vec<u16> = font_name.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
        let mut collection: Option<IDWriteFontCollection> = None;
        factory
            .GetSystemFontCollection(&mut collection, false)
            .ok()?;
        let collection = collection?;
        let mut index = 0u32;
        let mut exists = windows::core::BOOL::default();
        collection
            .FindFamilyName(PCWSTR(name.as_ptr()), &mut index, &mut exists)
            .ok()?;
        if !exists.as_bool() {
            return None;
        }
        let family = collection.GetFontFamily(index).ok()?;
        regular_file_of_family(&family)
    }
}

fn get_font_file_paths() -> HashMap<String, PathBuf> {
    let mut paths = HashMap::new();

    let user_font_dir = dirs::font_dir().map(|p| p.to_string_lossy().to_string());

    let font_dirs = [r"C:\Windows\Fonts"];

    unsafe {
        if let Ok(factory) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) {
            let mut collection: Option<IDWriteFontCollection> = None;
            if factory
                .GetSystemFontCollection(&mut collection, true)
                .is_ok()
            {
                if let Some(collection) = collection {
                    let count = collection.GetFontFamilyCount();

                    for i in 0..count {
                        if let Ok(family) = collection.GetFontFamily(i) {
                            if let Some(path) = regular_file_of_family(&family) {
                                if let Ok(localized_names) = family.GetFamilyNames() {
                                    if let Ok(name) = extract_localized_string(&localized_names) {
                                        paths.insert(name, path);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    for dir in &font_dirs {
        let dir_path = std::path::Path::new(dir);
        if !dir_path.exists() {
            continue;
        }

        if let Ok(entries) = std::fs::read_dir(dir_path) {
            for entry in entries.flatten() {
                let path = entry.path();
                if let Some(ext) = path.extension() {
                    if ext == "ttf" || ext == "otf" || ext == "ttc" {
                        if let Some(stem) = path.file_stem() {
                            let name = stem.to_string_lossy().to_string();
                            paths.entry(name).or_insert(path);
                        }
                    }
                }
            }
        }
    }

    if let Some(user_dir) = user_font_dir {
        let dir_path = std::path::Path::new(&user_dir);
        if dir_path.exists() {
            if let Ok(entries) = std::fs::read_dir(dir_path) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if let Some(ext) = path.extension() {
                        if ext == "ttf" || ext == "otf" || ext == "ttc" {
                            if let Some(stem) = path.file_stem() {
                                let name = stem.to_string_lossy().to_string();
                                paths.entry(name).or_insert(path);
                            }
                        }
                    }
                }
            }
        }
    }

    paths
}

pub fn get_font_path(font_name: &str) -> Option<PathBuf> {
    if let Some(path) = system_font_file(font_name) {
        return Some(path);
    }

    if let Some(path) = FONT_PATHS.get(font_name) {
        return Some(path.clone());
    }

    for (name, path) in FONT_PATHS.iter() {
        if name.eq_ignore_ascii_case(font_name) {
            return Some(path.clone());
        }
    }

    let candidates = [
        format!(r"C:\Windows\Fonts\{}.ttf", font_name),
        format!(r"C:\Windows\Fonts\{}.otf", font_name),
        format!(r"C:\Windows\Fonts\{} Regular.ttf", font_name),
        format!(r"C:\Windows\Fonts\{}-Regular.ttf", font_name),
        format!(r"C:\Windows\Fonts\{}_Regular.ttf", font_name),
    ];

    for candidate in candidates {
        let path = PathBuf::from(&candidate);
        if path.exists() {
            return Some(path);
        }
    }

    None
}
