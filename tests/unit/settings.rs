use super::{escape_closes_settings, hotkey_matches, truncate_path_tail};
use crate::gui::windows::structs::SettingsWindow;

#[test]
fn truncate_path_tail_keeps_short_strings() {
    assert_eq!(truncate_path_tail("C:/data", 40), "C:/data");
    let exact = "a".repeat(40);
    assert_eq!(truncate_path_tail(&exact, 40), exact);
}

#[test]
fn truncate_path_tail_keeps_last_chars_of_long_ascii() {
    let s = format!("C:/{}/end", "x".repeat(60));
    let out = truncate_path_tail(&s, 40);
    assert_eq!(out, format!("...{}", &s[s.len() - 40..]));
    assert!(out.ends_with("/end"));
}

#[test]
fn truncate_path_tail_does_not_split_multibyte_chars() {
    let s = format!("C:/{}", "日本語のフォルダ".repeat(6));
    let chars: Vec<char> = s.chars().collect();
    let tail: String = chars[chars.len() - 40..].iter().collect();
    assert_eq!(truncate_path_tail(&s, 40), format!("...{tail}"));
}

#[test]
fn escape_closes_settings_only_without_an_open_confirmation_or_recording() {
    assert!(escape_closes_settings(true, false, false));
    assert!(!escape_closes_settings(true, true, false));
    assert!(!escape_closes_settings(true, false, true));
    assert!(!escape_closes_settings(false, false, false));
    assert!(!escape_closes_settings(false, true, false));
}

#[test]
fn customized_hotkeys_round_trip_with_app_settings() {
    let mut settings = SettingsWindow::default().current_settings;
    settings.hotkey_values[2] = "Alt+T".to_string();

    let encoded = postcard::to_allocvec(&settings).expect("settings should serialize");
    let decoded: crate::gui::windows::structs::AppSettings =
        postcard::from_bytes(&encoded).expect("settings should deserialize");

    assert_eq!(decoded.hotkey_values[2], "Alt+T");
}

#[test]
fn customized_hotkey_matching_uses_the_saved_binding() {
    let modifiers = egui::Modifiers {
        alt: true,
        ..Default::default()
    };

    assert!(hotkey_matches("Alt+T", egui::Key::T, modifiers));
    assert!(!hotkey_matches(
        "Alt+T",
        egui::Key::T,
        egui::Modifiers::NONE
    ));
    assert!(!hotkey_matches("Alt+T", egui::Key::R, modifiers));
}

#[test]
fn ctrl_shortcuts_match_what_egui_reports_for_the_ctrl_key() {
    let ctrl = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let ctrl_shift = egui::Modifiers {
        shift: true,
        ..ctrl
    };
    assert!(hotkey_matches("Ctrl+T", egui::Key::T, ctrl));
    assert!(hotkey_matches("Ctrl+R (F5)", egui::Key::R, ctrl));
    assert!(hotkey_matches("Ctrl+Shift+Tab", egui::Key::Tab, ctrl_shift));
    assert!(!hotkey_matches("Ctrl+Tab", egui::Key::Tab, ctrl_shift));
    assert!(!hotkey_matches("T", egui::Key::T, ctrl));
}

#[test]
fn a_shortcut_with_the_mac_command_key_needs_that_key() {
    let command = egui::Modifiers {
        command: true,
        ..Default::default()
    };
    assert!(hotkey_matches("Cmd+T", egui::Key::T, command));
    assert!(!hotkey_matches("Ctrl+T", egui::Key::T, command));
}

#[test]
fn shortcuts_saved_by_an_older_version_keep_the_users_choices() {
    let defaults = super::default_hotkey_values();
    let mut saved = defaults[..18].to_vec();
    saved[3] = "Alt+T".to_string();
    let completed = super::complete_hotkey_values(saved);
    assert_eq!(completed.len(), defaults.len());
    assert_eq!(completed[3], "Alt+T");
    assert_eq!(completed[18..], defaults[18..]);
}

#[test]
fn no_two_default_shortcuts_are_the_same() {
    let mut defaults = super::default_hotkey_values();
    defaults.sort();
    let count = defaults.len();
    defaults.dedup();
    assert_eq!(defaults.len(), count);
}

#[test]
fn a_saved_full_screen_key_gains_the_one_other_programs_use() {
    let completed = super::complete_hotkey_values(vec!["F1".to_string()]);
    for key in [egui::Key::F1, egui::Key::F11] {
        assert!(hotkey_matches(&completed[0], key, egui::Modifiers::NONE));
    }
    let own = super::complete_hotkey_values(vec!["Ctrl+M".to_string()]);
    assert_eq!(own[0], "Ctrl+M");
}
