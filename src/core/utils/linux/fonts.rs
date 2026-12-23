use std::path::PathBuf;
use std::process::Command;
use std::sync::LazyLock;

/* Selawik has the measurements of Segoe UI, so the layout is right without Windows' font. */
const REGULAR: &[u8] = include_bytes!("../../../assets/linux/Selawik-Regular.ttf");
const SEMIBOLD: &[u8] = include_bytes!("../../../assets/linux/Selawik-Semibold.ttf");
const ICONS: &[u8] = include_bytes!("../../../assets/linux/explorer-icons.ttf");

static FAMILIES: LazyLock<Vec<String>> = LazyLock::new(|| {
    let mut names: Vec<String> = ask("fc-list", &[":", "family"])
        .lines()
        .filter_map(|line| line.split(',').next())
        .map(|name| name.replace('\\', "").trim().to_string())
        .filter(|name| !name.is_empty())
        .collect();
    names.push("Selawik".to_string());
    names.sort_by_key(|name| name.to_lowercase());
    names.dedup();
    names
});

fn ask(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .unwrap_or_default()
}

pub fn get_font_list() -> &'static [String] {
    &FAMILIES
}

/* The file of an installed font; fontconfig's nearest substitute does not count. */
fn installed(family: &str, style: &str) -> Option<PathBuf> {
    let pattern = format!(
        "{}:style={style}",
        family.replace(['\\', ':', '-', ','], "")
    );
    let answer = ask(
        "fc-match",
        &["-f", "%{family}|%{style}|%{index}|%{file}", &pattern],
    );
    let mut parts = answer.splitn(4, '|');
    let (families, styles) = (parts.next()?, parts.next()?);
    let (index, file) = (parts.next()?, parts.next()?);
    let is = |list: &str, wanted: &str| {
        list.split(',')
            .any(|name| name.trim().eq_ignore_ascii_case(wanted))
    };
    (is(families, family) && is(styles, style) && index == "0").then(|| PathBuf::from(file))
}

pub fn get_font_path(family: &str) -> Option<PathBuf> {
    ["Regular", "Book", "Normal", "Roman"]
        .into_iter()
        .find_map(|style| installed(family, style))
}

pub fn load_font_data(family: &str) -> Option<Vec<u8>> {
    get_font_path(family)
        .and_then(|path| std::fs::read(path).ok())
        .or_else(|| {
            ["Segoe UI", "Selawik"]
                .contains(&family)
                .then(|| REGULAR.to_vec())
        })
}

pub fn semibold_font() -> Option<Vec<u8>> {
    installed("Segoe UI", "Semibold")
        .or_else(|| installed("Segoe UI Semibold", "Regular"))
        .and_then(|path| std::fs::read(path).ok())
        .or_else(|| Some(SEMIBOLD.to_vec()))
}

/* The bundled one covers every symbol the window uses, whatever is installed. */
pub fn icon_font() -> Option<Vec<u8>> {
    Some(ICONS.to_vec())
}

/* Names in other scripts and with symbols, as far as this system has fonts for them. */
pub(super) fn fallback_fonts() -> Vec<(String, egui::FontData)> {
    const LANGUAGES: [&str; 12] = [
        "el", "ru", "ar", "he", "hi", "bn", "ta", "th", "ko", "zh-cn", "ka", "und-zsye",
    ];
    let mut seen: Vec<String> = Vec::new();
    let mut fonts = Vec::new();
    for language in LANGUAGES {
        let pattern = format!("sans-serif:lang={language}:style=Regular");
        let answer = ask("fc-match", &["-f", "%{index}|%{file}", &pattern]);
        let Some((index, file)) = answer.split_once('|') else {
            continue;
        };
        if file.is_empty() || seen.contains(&answer) || !file.ends_with(['f', 'c']) {
            continue;
        }
        seen.push(answer.clone());
        if let Ok(bytes) = std::fs::read(file) {
            let mut data = egui::FontData::from_owned(bytes);
            data.index = index.parse().unwrap_or(0);
            fonts.push((format!("fallback_{language}"), data));
        }
    }
    fonts
}
