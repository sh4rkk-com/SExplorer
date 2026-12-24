use super::{Command, cg, pixels};

#[test]
fn commands_between_windows_come_out_as_they_went_in() {
    let all = [
        Command::Move(-1440, 25),
        Command::Size(1600, 900),
        Command::Maximize(true),
        Command::Maximize(false),
        Command::FullScreen(true),
        Command::Minimize,
        Command::Hide(true),
        Command::Float(false),
        Command::Activate,
        Command::TabOver(Some(812)),
        Command::TabOver(None),
    ];
    for command in all {
        assert_eq!(Command::parse(&command.line()), Some(command));
    }
    assert_eq!(Command::parse("move 1"), None);
    assert_eq!(Command::parse("jump 1 2"), None);
}

#[test]
fn points_become_pixels_of_the_main_screen() {
    let scale = super::startup_scale();
    assert!(scale >= 1.0);
    let rect = pixels(cg::CGRect {
        origin: cg::CGPoint { x: 10.0, y: 20.0 },
        size: cg::CGPoint { x: 100.0, y: 50.0 },
    });
    assert_eq!(
        (rect.left, rect.top),
        ((10.0 * scale) as i32, (20.0 * scale) as i32)
    );
    assert_eq!(rect.width(), (100.0 * scale) as i32);
    assert_eq!(rect.height(), (50.0 * scale) as i32);
}
