use super::{density_for, double_clicked, nav_pane_width_from};
use eframe::egui;

#[test]
fn compact_view_tightens_every_list() {
    let (normal, compact) = (density_for(false), density_for(true));
    assert!(compact.details_row < normal.details_row);
    assert!(compact.nav_row < normal.nav_row);
    assert!(compact.recent_row < normal.recent_row);
}

#[test]
fn navigation_pane_width_follows_explorer() {
    assert_eq!(
        nav_pane_width_from(&[0xbe, 0, 0, 0, 1, 0, 0, 0]),
        Some(190.0)
    );
    assert_eq!(nav_pane_width_from(&[0, 0, 0, 0]), None);
    assert_eq!(nav_pane_width_from(&[0xff; 4]), None);
    assert_eq!(nav_pane_width_from(&[0xbe]), None);
}

/* Presses at these times and places; how often something was double-clicked. */
fn double_clicks(presses: &[(f64, egui::Pos2)]) -> usize {
    let ctx = egui::Context::default();
    let mut count = 0;
    let mut frame = |time: f64, events: Vec<egui::Event>| {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 400.0),
            )),
            time: Some(time),
            events,
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| {
            for (at, top) in [0.0, 200.0].into_iter().enumerate() {
                let row = egui::Rect::from_min_size(egui::pos2(0.0, top), egui::vec2(400.0, 100.0));
                let resp = ui.interact(row, egui::Id::new(("row", at)), egui::Sense::click());
                count += usize::from(double_clicked(&resp));
            }
        });
    };
    frame(0.0, Vec::new());
    for (time, pos) in presses {
        let button = |pressed| egui::Event::PointerButton {
            pos: *pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(*time, vec![egui::Event::PointerMoved(*pos), button(true)]);
        frame(*time + 0.02, vec![button(false)]);
    }
    count
}

#[test]
fn a_double_click_counts_once_also_right_after_a_click_elsewhere() {
    let (top, bottom) = (egui::pos2(50.0, 50.0), egui::pos2(50.0, 250.0));
    assert_eq!(double_clicks(&[(1.0, top)]), 0);
    assert_eq!(double_clicks(&[(1.0, top), (1.15, top)]), 1);
    assert_eq!(double_clicks(&[(1.0, bottom), (1.15, top), (1.3, top)]), 1);
    assert_eq!(double_clicks(&[(1.0, top), (1.15, top), (1.3, top)]), 1);
}

/* Every icon of the bundled font sits in the middle of its square. */
#[cfg(not(windows))]
#[test]
fn the_bundled_icons_are_centred() {
    use super::{fluent_font, glyph, register_fluent_icons};
    let ctx = egui::Context::default();
    let mut fonts = egui::FontDefinitions::default();
    assert!(register_fluent_icons(&mut fonts));
    ctx.set_fonts(fonts);
    let _ = ctx.run_ui(egui::RawInput::default(), |_| {});
    for icon in [
        glyph::BACK,
        glyph::REFRESH,
        glyph::CHEVRON_RIGHT,
        glyph::CHEVRON_DOWN,
        glyph::SEARCH,
        glyph::ADD,
        glyph::NEW,
        glyph::CUT,
        glyph::DELETE,
        glyph::PREVIEW,
        glyph::CLOSE,
        glyph::MINIMIZE,
        glyph::MAXIMIZE,
        glyph::RESTORE,
        glyph::SETTINGS,
    ] {
        let size = 64.0;
        let drawn = ctx.fonts_mut(|fonts| {
            fonts.layout_no_wrap(icon.to_string(), fluent_font(size), egui::Color32::WHITE)
        });
        let away = drawn.mesh_bounds.center() - egui::Pos2::new(size / 2.0, size / 2.0);
        assert!(
            away.abs().max_elem() < size / 16.0,
            "{:04X} is {away:?} off",
            icon as u32
        );
    }
}
