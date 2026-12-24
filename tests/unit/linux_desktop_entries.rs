use super::{Typed, app_from, exec_args, quoted_for_exec, recognise, split_words, type_of};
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

fn args_of(exec: &str, file: &str) -> Vec<std::ffi::OsString> {
    let entry = format!("[Desktop Entry]\nType=Application\nName=A %f app\nExec={exec}\n");
    exec_args(
        &app_from("a.desktop", &entry).unwrap(),
        &[PathBuf::from(file)],
    )
}

#[test]
fn unusual_exec_lines_start_what_they_say() {
    assert_eq!(
        args_of(
            r#"env A=1 "/opt/My App/run" --file=%f %i --100%% %k"#,
            "/50%u.txt"
        ),
        [
            "env",
            "A=1",
            "/opt/My App/run",
            "--file=/50%u.txt",
            "--100%"
        ]
    );
    assert_eq!(
        args_of(r#"sh -c "echo \\$HOME \"x\"" %u"#, "/a b"),
        ["sh", "-c", "echo $HOME \"x\"", "/a b"]
    );
    assert_eq!(
        args_of("app --title=%c%%%f", "/x"),
        ["app", "--title=A %f app%/x"]
    );
}

#[test]
fn a_program_with_an_awkward_path_survives_its_own_desktop_file() {
    let path = r#"/opt/100% "real" $app\with`ticks/run"#;
    assert_eq!(args_of(&quoted_for_exec(path), "/x"), [path]);
}

#[test]
fn a_pipe_is_not_read_to_tell_its_type() {
    let pipe = std::env::temp_dir().join(format!("sexplorer-pipe-{}", std::process::id()));
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    let kind = type_of(&pipe);
    std::fs::remove_file(&pipe).unwrap();
    assert_eq!(kind, "application/octet-stream");
}
