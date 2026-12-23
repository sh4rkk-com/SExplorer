use super::{Typed, app_from, exec_args, recognise, split_words};
use std::path::{Path, PathBuf};

#[test]
fn field_codes_become_files_and_never_shell_text() {
    let entry = "[Desktop Entry]\nType=Application\nName=Player\nExec=player --open %F\n\
                 MimeType=video/mp4;\n[Desktop Action x]\nName=Other\nExec=bad\n";
    let app = app_from("player.desktop", entry).unwrap();
    assert_eq!(app.name, "Player");
    let args = exec_args(
        &app,
        &[PathBuf::from("/a b/$(rm).mp4"), PathBuf::from("/c")],
    );
    assert_eq!(args, ["player", "--open", "/a b/$(rm).mp4", "/c"]);
}

#[test]
fn quotes_keep_words_together() {
    assert_eq!(
        split_words(r#"echo "a b" 'c d' e\ f"#),
        ["echo", "a b", "c d", "e f"]
    );
}

#[test]
fn the_address_bar_tells_commands_from_mistyped_folders() {
    let dir = Path::new("/");
    assert!(matches!(recognise("ls -la", dir), Some(Typed::InTerminal)));
    assert!(matches!(
        recognise("ls | sort", dir),
        Some(Typed::InTerminal)
    ));
    assert!(matches!(recognise("cmd", dir), Some(Typed::Terminal)));
    assert!(recognise("no-such-program-here x", dir).is_none());
    assert!(recognise("/no/such/folder", dir).is_none());
    assert!(recognise("/no/such/folder -x", dir).is_none());
}

#[test]
fn a_line_with_options_opens_a_terminal_even_if_the_program_is_unknown() {
    let dir = Path::new("/");
    let line = "no-such-converter -i input.png output.jpg";
    assert!(matches!(recognise(line, dir), Some(Typed::InTerminal)));
    assert!(recognise("My Documents - old", dir).is_none());
}

#[test]
fn commands_only_the_shell_knows_are_commands() {
    /* A builtin, so no program of that name is on the PATH. */
    assert!(matches!(
        recognise("export", Path::new("/")),
        Some(Typed::InTerminal)
    ));
}
