#[cfg(windows)]
#[path = "windows/fonts.rs"]
mod native;
#[cfg(not(windows))]
#[path = "linux/fonts.rs"]
mod native;
#[allow(unused_imports)]
pub use native::*;

pub fn apply_custom_font_definitions(fonts: &mut egui::FontDefinitions) {
    // Japanese Font (adds to ALL families as a fallback)
    let japanese_font = "japanese_font".to_owned();
    fonts.font_data.insert(
        japanese_font.clone(),
        egui::FontData::from_static(include_bytes!("../../assets/NotoSansJP-Regular.ttf")).into(),
    );

    for (name, data) in native::fallback_fonts() {
        fonts.font_data.insert(name.clone(), data.into());
        for family in fonts.families.values_mut() {
            family.push(name.clone());
        }
    }

    for family in fonts.families.values_mut() {
        if !family.contains(&japanese_font) {
            family.push(japanese_font.clone());
        }
    }
}

#[cfg(all(test, windows))]
#[path = "../../../tests/unit/fonts.rs"]
mod tests;
