use super::{
    HOTKEYS, HotkeyRefusal, choose_hotkey, default_hotkey_values, follow_hotkeys, hotkey_matches,
    record_hotkey,
};
use crate::gui::windows::structs::SettingsWindow;
use egui::{Event, Key, Modifiers};

const CTRL: Modifiers = Modifiers {
    ctrl: true,
    command: true,
    ..Modifiers::NONE
};
const NEW_TAB: usize = 3;
const BACK: usize = 12;
const COPY_PATH: usize = 1;
const REFRESH: usize = 7;

fn press(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn recording(index: usize) -> SettingsWindow {
    SettingsWindow {
        recording_hotkey: Some(index),
        ..SettingsWindow::default()
    }
}

/* Presses `events` with the settings open; gives back what the rest of the window sees. */
fn record(settings: &mut SettingsWindow, modifiers: Modifiers, events: Vec<Event>) -> Vec<Event> {
    let mut left = Vec::new();
    let input = egui::RawInput {
        modifiers,
        events,
        ..Default::default()
    };
    let _ = egui::Context::default().run_ui(input, |ui| {
        record_hotkey(ui.ctx(), settings);
        left = ui.input(|i| i.events.clone());
    });
    left
}

fn followed(values: &[String], modifiers: Modifiers, events: Vec<Event>) -> egui::RawInput {
    let mut input = egui::RawInput {
        modifiers,
        events,
        ..Default::default()
    };
    follow_hotkeys(&mut input, values);
    input
}

fn pressed_keys(input: &egui::RawInput) -> Vec<(Key, Modifiers)> {
    let presses = input.events.iter().filter_map(|event| match event {
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => Some((*key, *modifiers)),
        _ => None,
    });
    presses.collect()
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

#[test]
fn every_shortcut_that_can_be_changed_names_real_keys() {
    for (text, name, can_change) in HOTKEYS {
        let found = !super::combinations(text).is_empty();
        assert!(found || !can_change, "{name}: {text}");
    }
    assert!(hotkey_matches(
        "Alt+Left Arrow (Backspace)",
        Key::ArrowLeft,
        Modifiers::ALT
    ));
    /* As written by older versions. */
    assert!(hotkey_matches(
        "Alt+Arrow Left",
        Key::ArrowLeft,
        Modifiers::ALT
    ));
    assert!(!hotkey_matches("Home / End", Key::Home, Modifiers::NONE));
}

#[test]
fn escape_ends_the_recording_and_nothing_else() {
    let mut settings = recording(NEW_TAB);
    let left = record(
        &mut settings,
        Modifiers::NONE,
        vec![press(Key::Escape, Modifiers::NONE)],
    );
    assert_eq!(settings.recording_hotkey, None);
    assert!(left.is_empty());
    assert_eq!(
        settings.current_settings.hotkey_values,
        default_hotkey_values()
    );
}

#[test]
fn keys_that_are_recorded_are_saved_the_way_they_are_matched() {
    for (key, held) in [
        (Key::K, CTRL),
        (Key::Num0, CTRL),
        (Key::ArrowDown, Modifiers::ALT),
        (Key::F6, Modifiers::NONE),
        (Key::Period, CTRL | Modifiers::SHIFT),
    ] {
        let mut settings = recording(NEW_TAB);
        let ctrl = press(Key::ControlLeft, held);
        record(&mut settings, held, vec![ctrl]);
        assert_eq!(settings.recording_hotkey, Some(NEW_TAB));
        record(&mut settings, held, vec![press(key, held)]);
        let saved = &settings.current_settings.hotkey_values[NEW_TAB];
        assert!(hotkey_matches(saved, key, held), "{key:?} became {saved}");
        assert_eq!(settings.recording_hotkey, None);
    }
}

#[test]
fn a_shortcut_that_is_in_use_is_refused() {
    let defaults = default_hotkey_values();
    for (keys, by) in [
        ("Ctrl+W", Some(2)),
        ("F5", Some(REFRESH)),
        ("Alt+Left Arrow", Some(BACK)),
        ("Ctrl+C", None),
        ("Ctrl+7", None),
    ] {
        let mut settings = recording(NEW_TAB);
        assert!(!choose_hotkey(&mut settings, NEW_TAB, keys.to_string()));
        let refusal = settings.refused_hotkey.map(|(_, _, refusal)| refusal);
        assert_eq!(refusal, Some(HotkeyRefusal::Taken(by)), "{keys}");
        assert_eq!(settings.current_settings.hotkey_values, defaults);
    }
    let mut settings = recording(NEW_TAB);
    assert!(!choose_hotkey(&mut settings, NEW_TAB, "K".to_string()));
    let refusal = settings.refused_hotkey.map(|(_, _, refusal)| refusal);
    assert_eq!(refusal, Some(HotkeyRefusal::NeedsModifier));
}

#[test]
fn a_shortcut_goes_back_to_its_default_only_while_that_is_free() {
    let mut settings = SettingsWindow::default();
    let own = |keys: &str| keys.to_string();
    assert!(choose_hotkey(&mut settings, NEW_TAB, own("Ctrl+K")));
    assert!(choose_hotkey(&mut settings, 19, own("Ctrl+T")));
    assert!(!choose_hotkey(&mut settings, NEW_TAB, own("Ctrl+T")));
    assert_eq!(settings.current_settings.hotkey_values[NEW_TAB], "Ctrl+K");
    assert!(choose_hotkey(&mut settings, 19, own("Ctrl+Shift+D")));
    assert!(choose_hotkey(&mut settings, NEW_TAB, own("Ctrl+T")));
    assert_eq!(
        settings.current_settings.hotkey_values,
        default_hotkey_values()
    );
    /* One key of a default pair stands for the pair. */
    assert!(choose_hotkey(&mut settings, REFRESH, own("F9")));
    assert!(choose_hotkey(&mut settings, REFRESH, own("F5")));
    assert_eq!(
        settings.current_settings.hotkey_values[REFRESH],
        "Ctrl+R (F5)"
    );
}

#[test]
fn a_changed_shortcut_reaches_what_only_knows_the_default() {
    let mut values = default_hotkey_values();
    values[BACK] = "Ctrl+K".to_string();
    let text = Event::Text("k".to_string());
    let input = followed(&values, CTRL, vec![press(Key::K, CTRL), text]);
    assert_eq!(pressed_keys(&input), [(Key::ArrowLeft, Modifiers::ALT)]);
    assert_eq!(input.modifiers, Modifiers::ALT);
    assert!(!input.events.iter().any(|e| matches!(e, Event::Text(_))));
    /* The keys it had before do nothing now. */
    for (key, held) in [
        (Key::ArrowLeft, Modifiers::ALT),
        (Key::Backspace, Modifiers::NONE),
    ] {
        assert!(
            followed(&values, held, vec![press(key, held)])
                .events
                .is_empty()
        );
    }
}

#[test]
fn keys_nobody_changed_pass_untouched() {
    let values = default_hotkey_values();
    let events = vec![
        press(Key::ArrowLeft, Modifiers::ALT),
        press(Key::F5, Modifiers::NONE),
        Event::Text("x".to_string()),
        Event::Copy,
    ];
    let input = followed(&values, Modifiers::NONE, events.clone());
    assert_eq!(input.events, events);
}

#[test]
fn ctrl_shift_c_is_the_copy_path_shortcut_and_not_a_copy() {
    let held = CTRL | Modifiers::SHIFT;
    let mut values = default_hotkey_values();
    let input = followed(&values, held, vec![Event::Copy]);
    assert_eq!(pressed_keys(&input), [(Key::C, held)]);
    values[COPY_PATH] = "F8".to_string();
    assert!(followed(&values, held, vec![Event::Copy]).events.is_empty());
}

#[test]
fn closing_the_settings_drops_what_was_half_done() {
    let mut settings = recording(NEW_TAB);
    settings.open = true;
    settings.show_reset_confirmation = true;
    settings.current_settings.hotkey_values[NEW_TAB] = "Ctrl+K".to_string();
    settings.close();
    assert!(!settings.open && !settings.show_reset_confirmation);
    assert_eq!(settings.recording_hotkey, None);
    assert_eq!(settings.current_settings.hotkey_values[NEW_TAB], "Ctrl+K");
}
