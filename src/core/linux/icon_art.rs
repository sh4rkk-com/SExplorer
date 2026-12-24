/* The icons: drawn for SExplorer in the manner of Windows 11, since Windows' own may not be
handed on. Every picture is 48 units wide. */

use std::path::Path;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Art {
    Folder,
    FolderFull,
    Desktop,
    Documents,
    Downloads,
    Music,
    Pictures,
    Videos,
    Home,
    ThisPc,
    Drive,
    SystemDrive,
    Removable,
    RecycleBin,
    RecycleBinFull,
    Network,
    Everything,
    ShortcutArrow,
    File(Kind),
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Text,
    Code,
    Picture,
    Audio,
    Video,
    Archive,
    Pdf,
    Document,
    Sheet,
    Slides,
    Program,
    Script,
    Font,
    Disc,
    Web,
    Settings,
}

pub fn kind_of(path: &Path) -> Kind {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "txt" | "log" | "md" | "nfo" | "srt" | "rst" => Kind::Text,
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "hpp" | "cs" | "java"
        | "go" | "rb" | "php" | "swift" | "kt" | "lua" | "sql" | "css" | "scss" | "vue"
        | "json" | "xml" | "yaml" | "yml" | "toml" | "dart" | "zig" | "patch" | "diff" => {
            Kind::Code
        }
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "tif" | "tiff" | "ico"
        | "heic" | "avif" | "raw" | "cr2" | "nef" | "arw" | "dng" | "psd" | "xcf" | "kra" => {
            Kind::Picture
        }
        "mp3" | "flac" | "wav" | "ogg" | "oga" | "opus" | "m4a" | "aac" | "wma" | "mid"
        | "aiff" => Kind::Audio,
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "flv" | "m4v" | "mpg" | "mpeg" | "3gp"
        | "ts_video" | "m2ts" | "ogv" | "mxf" | "braw" => Kind::Video,
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "cab" | "jar"
        | "deb" | "rpm" | "apk" => Kind::Archive,
        "pdf" => Kind::Pdf,
        "doc" | "docx" | "odt" | "rtf" | "epub" | "pages" => Kind::Document,
        "xls" | "xlsx" | "ods" | "csv" | "tsv" => Kind::Sheet,
        "ppt" | "pptx" | "odp" => Kind::Slides,
        "exe" | "msi" | "appimage" | "run" | "bin" | "com" => Kind::Program,
        "sh" | "bash" | "zsh" | "fish" | "bat" | "cmd" | "ps1" => Kind::Script,
        "ttf" | "otf" | "woff" | "woff2" | "ttc" => Kind::Font,
        "iso" | "img" | "vhd" | "vhdx" | "vmdk" | "qcow2" => Kind::Disc,
        "html" | "htm" | "url" | "mhtml" => Kind::Web,
        "ini" | "conf" | "cfg" | "dll" | "sys" | "so" | "service" | "reg" | "desktop" => {
            Kind::Settings
        }
        _ => Kind::Plain,
    }
}

const FOLDER_BACK: &str = r##"<path fill="#dd9a1c" d="M4 12a4 4 0 0 1 4-4h10.2a4 4 0 0 1 2.9 1.2L24 12h16a4 4 0 0 1 4 4v20H4z"/>"##;
const FOLDER_FRONT: &str = r##"<path fill="url(#front)" d="M4 20a4 4 0 0 1 4-4h11.4a4 4 0 0 0 2.6-1l2.2-1.9a4 4 0 0 1 2.6-1H40a4 4 0 0 1 4 4V37a4 4 0 0 1-4 4H8a4 4 0 0 1-4-4z"/><path fill="#fff" fill-opacity=".35" d="M4 21a4 4 0 0 1 4-4h11.4a5 5 0 0 0 3.2-1.2l2.2-1.9a3 3 0 0 1 2-.8H40a4 4 0 0 1 4 4v-1a4 4 0 0 0-4-4H26.800a4 4 0 0 0-2.6 1L22 15a4 4 0 0 1-2.600 1H8a4 4 0 0 0-4 4z"/>"##;

fn gradient(id: &str, top: &str, bottom: &str) -> String {
    format!(
        r##"<linearGradient id="{id}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{top}"/><stop offset="1" stop-color="{bottom}"/></linearGradient>"##
    )
}

fn page(accent: &str, mark: &str) -> String {
    format!(
        r##"<defs>{}</defs><path fill="#8b8b8b" d="M12 3h16l11 11v28a3.500 3.500 0 0 1-3.500 3.500h-23A3.500 3.500 0 0 1 9 42V6.500A3.500 3.500 0 0 1 12.500 3z" fill-opacity=".55"/><path fill="url(#paper)" d="M12.500 4H28l10 10v28a2.500 2.500 0 0 1-2.500 2.500h-23A2.500 2.500 0 0 1 10 42V6.500A2.500 2.500 0 0 1 12.500 4z"/><path fill="#c9ced6" d="M28 4l10 10h-7.500A2.500 2.500 0 0 1 28 11.500z"/><g fill="{accent}" stroke="{accent}" stroke-width="0">{mark}</g>"##,
        gradient("paper", "#ffffff", "#eceff3")
    )
}

fn tile(top: &str, bottom: &str, mark: &str) -> String {
    format!(
        r##"<defs>{}</defs><rect x="5" y="6" width="38" height="36" rx="7" fill="url(#tile)"/><g fill="#fff">{mark}</g>"##,
        gradient("tile", top, bottom)
    )
}

fn drive(light: &str, extra: &str) -> String {
    format!(
        r##"<defs>{}{}</defs><path fill="url(#top)" d="M10 14h28a3 3 0 0 1 2.800 2L45 27H3l4.200-11A3 3 0 0 1 10 14z"/><path fill="url(#body)" d="M3 27h42v8a3 3 0 0 1-3 3H6a3 3 0 0 1-3-3z"/><circle cx="38" cy="32.500" r="2" fill="{light}"/><rect x="8" y="31.500" width="16" height="2" rx="1" fill="#5d6570"/>{extra}"##,
        gradient("top", "#e6eaef", "#c4cbd4"),
        gradient("body", "#a9b2bd", "#828c99")
    )
}

const NOTE: &str = r##"<path d="M20 15.500l13-3v16.700a4.300 4.300 0 1 1-2.600-4V17.800l-7.800 1.800v12a4.300 4.300 0 1 1-2.600-4z"/>"##;
const PLAY: &str = r##"<path d="M19 16.200c0-1.300 1.400-2.100 2.500-1.400l11 6.800c1.100.7 1.100 2.200 0 2.900l-11 6.700c-1.100.7-2.500-.1-2.500-1.400z"/>"##;
const LINES: &str = r##"<rect x="15" y="19" width="18" height="2" rx="1"/><rect x="15" y="24.500" width="18" height="2" rx="1"/><rect x="15" y="30" width="18" height="2" rx="1"/><rect x="15" y="35.500" width="11" height="2" rx="1"/>"##;

fn body(art: Art) -> String {
    let folder = |paper: &str| {
        format!(
            "<defs>{}</defs>{FOLDER_BACK}{paper}{FOLDER_FRONT}",
            gradient("front", "#ffe08a", "#ffc83d")
        )
    };
    match art {
        Art::Folder => folder(""),
        Art::FolderFull => folder(
            r##"<path fill="#fff" d="M9 11.500h30a1 1 0 0 1 1 1V24H8V12.500a1 1 0 0 1 1-1z"/><path fill="#d5d9df" d="M9 11.500h30v1H9z"/>"##,
        ),
        Art::Desktop => format!(
            r##"<defs>{}</defs><rect x="4" y="8" width="40" height="32" rx="5" fill="url(#d)"/><rect x="4" y="32" width="40" height="8" fill="#0b5a9e"/><rect x="4" y="34" width="40" height="6" rx="3" fill="#0b5a9e"/><rect x="17" y="34.500" width="3" height="3" rx=".7" fill="#fff"/><rect x="22.500" y="34.500" width="3" height="3" rx=".7" fill="#ffd257"/><rect x="28" y="34.500" width="3" height="3" rx=".7" fill="#7fd6ff"/>"##,
            gradient("d", "#5cc6f7", "#1479c9")
        ),
        Art::Documents => tile(
            "#8fa9c4",
            "#5b7797",
            r##"<rect x="14" y="15" width="20" height="2.600" rx="1.300"/><rect x="14" y="21" width="20" height="2.600" rx="1.300"/><rect x="14" y="27" width="20" height="2.600" rx="1.300"/><rect x="14" y="33" width="12" height="2.600" rx="1.300"/>"##,
        ),
        Art::Downloads => tile(
            "#3ec98f",
            "#0f8f5f",
            r##"<path d="M22.300 13h3.400v11.600l4.300-4.200 2.300 2.400L24 31l-8.300-8.200 2.300-2.400 4.300 4.200z"/><rect x="14.500" y="33" width="19" height="3" rx="1.500"/>"##,
        ),
        Art::Music => tile("#ff9a62", "#dd4f2c", NOTE),
        Art::Pictures => tile(
            "#58b8f5",
            "#1b76cf",
            r##"<circle cx="31" cy="17" r="3.200"/><path d="M9 36.500l11.200-12.300a2.400 2.400 0 0 1 3.500 0L31 32l2.700-2.700a2.400 2.400 0 0 1 3.400 0L41 33v2a4 4 0 0 1-4 4H12a3 3 0 0 1-3-2.500z"/>"##,
        ),
        Art::Videos => tile("#b98bf0", "#7a48c9", PLAY),
        Art::Home => format!(
            r##"<defs>{}</defs><path fill="#c2571a" d="M31 8h5v9h-5z"/><path fill="#fff" d="M9 22L24 9l15 13v17a3 3 0 0 1-3 3H12a3 3 0 0 1-3-3z"/><path fill="#e3e8ee" d="M9 24L24 11l15 13v15a3 3 0 0 1-3 3H12a3 3 0 0 1-3-3z"/><path fill="url(#roof)" d="M22 6.300a3 3 0 0 1 4 0l18 15.900a2 2 0 0 1-2.700 3L24 10.200 6.700 25.200a2 2 0 0 1-2.700-3z"/><path fill="#2d7dd2" d="M19 30a2 2 0 0 1 2-2h6a2 2 0 0 1 2 2v12H19z"/>"##,
            gradient("roof", "#ff9c4a", "#e8701f")
        ),
        Art::ThisPc => format!(
            r##"<defs>{}</defs><path fill="#8b949f" d="M20 34h8l1.500 6h-11z"/><rect x="13" y="39" width="22" height="3" rx="1.500" fill="#a9b2bd"/><rect x="4" y="7" width="40" height="28" rx="3.500" fill="#5b6570"/><rect x="6" y="9" width="36" height="24" rx="2" fill="url(#screen)"/>"##,
            gradient("screen", "#6fd0fb", "#1173c6")
        ),
        Art::Drive => drive("#49d17d", ""),
        Art::SystemDrive => drive(
            "#49d17d",
            r##"<g fill="#1d8be0"><rect x="17" y="4" width="6.500" height="6.500"/><rect x="24.500" y="4" width="6.500" height="6.500"/><rect x="17" y="11.500" width="6.500" height="6.500"/><rect x="24.500" y="11.500" width="6.500" height="6.500"/></g>"##,
        ),
        Art::Removable => format!(
            r##"<defs>{}</defs><rect x="17" y="4" width="14" height="11" rx="1.500" fill="#b9c1cb"/><rect x="20" y="7.500" width="3" height="3.500" fill="#4d5661"/><rect x="25" y="7.500" width="3" height="3.500" fill="#4d5661"/><rect x="13" y="14" width="22" height="30" rx="4" fill="url(#u)"/><circle cx="24" cy="37" r="2" fill="#49d17d"/>"##,
            gradient("u", "#7b8794", "#4d5661")
        ),
        Art::RecycleBin | Art::RecycleBinFull => {
            let paper = if art == Art::RecycleBinFull {
                r##"<path fill="#fff" d="M13 11l7-6 6 5 6-4 5 7-3 6H14z"/><path fill="#cfd6df" d="M20 5l6 5-4 6-9-5z"/>"##
            } else {
                ""
            };
            format!(
                r##"<defs>{}</defs><path fill="#7c98b3" d="M9 11h30l-1 5H10z"/>{paper}<path fill="url(#bin)" fill-opacity=".95" d="M8 12h32l-3.700 29.400a3 3 0 0 1-3 2.600H14.700a3 3 0 0 1-3-2.600z"/><path fill="none" stroke="#1f7fd0" stroke-width="2.600" stroke-linejoin="round" stroke-linecap="round" d="M20.500 26l3.500-5.500 3.500 5.500M30 29.500l2 4.500h-6.500M18 29.500L16 34h6.500"/>"##,
                gradient("bin", "#eaf3fb", "#b3cce2")
            )
        }
        Art::Network => format!(
            r##"<defs>{}</defs><circle cx="24" cy="24" r="19" fill="url(#n)"/><g fill="none" stroke="#fff" stroke-width="2"><ellipse cx="24" cy="24" rx="8.500" ry="19"/><path d="M5 24h38M8 14.500h32M8 33.500h32"/></g>"##,
            gradient("n", "#58b8f5", "#1b76cf")
        ),
        Art::Everything => format!(
            r##"<defs>{}</defs><circle cx="20" cy="20" r="13" fill="#eaf5ff" fill-opacity=".5" stroke="url(#e)" stroke-width="5.500"/><path stroke="#e8701f" stroke-width="7" stroke-linecap="round" d="M31.500 31.500l9 9"/>"##,
            gradient("e", "#ffb15c", "#ef7a1f")
        ),
        Art::ShortcutArrow => r##"<rect x="0" y="26" width="22" height="22" rx="3" fill="#fff"/><path fill="none" stroke="#1b76cf" stroke-width="3.200" stroke-linecap="round" stroke-linejoin="round" d="M6 43c0-6 3-9.500 10-9.500M11.500 29l5 4.500-5 4.500"/>"##.to_string(),
        Art::File(kind) => file(kind),
    }
}

fn file(kind: Kind) -> String {
    match kind {
        Kind::Plain => page("#8b949f", ""),
        Kind::Text => page("#7d8894", LINES),
        Kind::Document => page("#2b6cd4", LINES),
        Kind::Code => page(
            "#6b57d2",
            r##"<path fill="none" stroke-width="2.800" stroke-linecap="round" stroke-linejoin="round" d="M19 22l-5 5.500 5 5.500M29 22l5 5.500-5 5.500M26 20l-4 15"/>"##,
        ),
        Kind::Picture => page(
            "#1b84d8",
            r##"<circle cx="30" cy="21.500" r="2.600" fill="#f5b400"/><path d="M13 37l7.700-9.500a1.500 1.500 0 0 1 2.300 0l4.500 5.200 2-2.200a1.500 1.500 0 0 1 2.200 0L35 34.500V38a1.500 1.500 0 0 1-1.500 1.500h-19A1.500 1.500 0 0 1 13 38z"/>"##,
        ),
        Kind::Audio => page(
            "#e2622f",
            &format!(r##"<g transform="translate(-1 6)">{NOTE}</g>"##),
        ),
        Kind::Video => page(
            "#8a55d7",
            &format!(r##"<g transform="translate(-1 5)">{PLAY}</g>"##),
        ),
        Kind::Archive => format!(
            "<defs>{}</defs>{FOLDER_BACK}{FOLDER_FRONT}{}",
            gradient("front", "#ffe08a", "#ffc83d"),
            r##"<g fill="#6b7480"><path d="M27 12h3v3h-3zM30 15h3v3h-3zM27 18h3v3h-3zM30 21h3v3h-3zM27 24h3v3h-3z"/><rect x="26" y="28" width="8" height="8" rx="1.500"/></g><rect x="28.500" y="31" width="3" height="3" fill="#fff"/>"##
        ),
        Kind::Pdf => page(
            "#d93025",
            r##"<path fill="none" stroke-width="2.200" stroke-linejoin="round" d="M15.500 37c4-1.500 9-9.500 8.500-17-.200-2-2.800-1.600-2.500.6.800 6 5 11.800 10.500 13 2.600.500 2.500-2.200 0-2.400-6-.400-12 1.400-16.500 4-1.600 1-1 2.400 0 1.800z"/>"##,
        ),
        Kind::Sheet => page(
            "#1f8f4e",
            r##"<path fill-rule="evenodd" d="M15.500 19h17a1.500 1.500 0 0 1 1.500 1.500v16a1.500 1.500 0 0 1-1.500 1.500h-17a1.500 1.500 0 0 1-1.500-1.500v-16a1.500 1.500 0 0 1 1.500-1.500zm.500 2v4h7v-4zm9 0v4h7v-4zm-9 6v4h7v-4zm9 0v4h7v-4zm-9 6v3h7v-3zm9 0v3h7v-3z"/>"##,
        ),
        Kind::Slides => page(
            "#d0532b",
            r##"<path d="M23 20v8.500h8.500A8.500 8.500 0 1 1 23 20z"/><path fill-opacity=".6" d="M25.500 18a8.500 8.500 0 0 1 8.500 8.500h-8.500z"/>"##,
        ),
        Kind::Program => format!(
            r##"<defs>{}</defs><rect x="5" y="8" width="38" height="32" rx="4" fill="#5b6570"/><path fill="url(#p)" d="M7 16h34v20a2 2 0 0 1-2 2H9a2 2 0 0 1-2-2z"/><path fill="#e6eaef" d="M9 10h30a2 2 0 0 1 2 2v4H7v-4a2 2 0 0 1 2-2z"/><circle cx="37" cy="13" r="1.200" fill="#5b6570"/><circle cx="33" cy="13" r="1.200" fill="#5b6570"/>"##,
            gradient("p", "#6fd0fb", "#1173c6")
        ),
        Kind::Script => format!(
            r##"<defs>{}</defs><rect x="5" y="8" width="38" height="32" rx="4" fill="url(#s)"/><path fill="none" stroke="#fff" stroke-width="3" stroke-linecap="round" stroke-linejoin="round" d="M13 17l7 6.500-7 6.500M24 31h10"/>"##,
            gradient("s", "#4a525c", "#23282e")
        ),
        Kind::Font => page(
            "#38424d",
            r##"<path fill-rule="evenodd" d="M22 18.500h4L34 38h-3.700l-1.900-5h-8.800l-1.900 5H14zm-1.300 11.500h6.600L24 21.500z"/>"##,
        ),
        Kind::Disc => format!(
            r##"<defs>{}</defs><circle cx="24" cy="24" r="19" fill="url(#disc)"/><circle cx="24" cy="24" r="6.500" fill="#f4f7fa"/><circle cx="24" cy="24" r="3" fill="#7c8794"/><path fill="#fff" fill-opacity=".5" d="M24 5a19 19 0 0 1 13.400 5.600l-8.800 8.800A6.500 6.500 0 0 0 24 17.500z"/>"##,
            gradient("disc", "#d7dee7", "#98a4b3")
        ),
        Kind::Web => page(
            "#1b84d8",
            r##"<g fill="none" stroke-width="2"><circle cx="24" cy="28.500" r="9"/><ellipse cx="24" cy="28.500" rx="4" ry="9"/><path d="M15 28.500h18"/></g>"##,
        ),
        Kind::Settings => page(
            "#66717d",
            r##"<circle cx="24" cy="28.500" r="6" fill="none" stroke-width="3.600"/><path fill="none" stroke-width="3.200" stroke-linecap="round" d="M24 19v2M24 36v2M14.500 28.500h2M31.500 28.500h2M17.300 21.800l1.400 1.400M29.300 33.800l1.400 1.400M30.700 21.800l-1.400 1.400M18.700 33.800l-1.400 1.400"/>"##,
        ),
    }
}

pub fn svg(art: Art) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48" width="48" height="48">{}</svg>"##,
        body(art)
    )
}

/* Straight-alpha RGBA of a drawing, fitted into a square of `size` pixels. */
pub fn render(svg: &[u8], size: u32) -> Option<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let mut picture = tiny_skia::Pixmap::new(size, size)?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = size as f32 / width.max(height);
    let place = tiny_skia::Transform::from_scale(scale, scale).post_translate(
        (size as f32 - width * scale) / 2.0,
        (size as f32 - height * scale) / 2.0,
    );
    resvg::render(&tree, place, &mut picture.as_mut());
    Some(
        picture
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let c = pixel.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect(),
    )
}

pub fn rgba(art: Art, size: u32) -> Option<Vec<u8>> {
    render(svg(art).as_bytes(), size)
}

/* The app's own icon as macOS draws app icons: the drawing fills 824 of every 1024 pixels,
centred, so that it lines up with the other icons in the Dock. The bundle and the running
app both use it, so the Dock shows one icon whether SExplorer runs or not. */
#[cfg(target_os = "macos")]
pub fn app_icon(size: u32) -> Option<Vec<u8>> {
    const BODY: f32 = 824.0 / 1024.0;
    let svg = svg(Art::FolderFull);
    let probe = rgba(Art::FolderFull, 480)?;
    let (mut left, mut top, mut right, mut bottom) = (480u32, 480u32, 0u32, 0u32);
    for (at, pixel) in probe.chunks(4).enumerate() {
        if pixel[3] > 0 {
            let (x, y) = (at as u32 % 480, at as u32 / 480);
            (left, top) = (left.min(x), top.min(y));
            (right, bottom) = (right.max(x + 1), bottom.max(y + 1));
        }
    }
    if right <= left || bottom <= top {
        return None;
    }
    /* The drawn part, in the drawing's own units of 48 by 48. */
    let unit = 48.0 / 480.0;
    let (x, y) = (left as f32 * unit, top as f32 * unit);
    let (width, height) = ((right - left) as f32 * unit, (bottom - top) as f32 * unit);
    let side = width.max(height) / BODY;
    let framed = svg.replacen(
        r#"viewBox="0 0 48 48""#,
        &format!(
            r#"viewBox="{} {} {side} {side}""#,
            x - (side - width) / 2.0,
            y - (side - height) / 2.0
        ),
        1,
    );
    render(framed.as_bytes(), size)
}

#[cfg(test)]
#[path = "../../../tests/unit/linux_icon_art.rs"]
mod tests;
