use super::*;

fn key(key: Key, repeat: bool) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat,
        modifiers: egui::Modifiers::NONE,
    }
}

fn frame(ctx: &egui::Context, events: Vec<egui::Event>) -> (Option<Choice>, usize) {
    let question = Question::ChangeExtension {
        path: PathBuf::from("/tmp/a.txt"),
    };
    let mut seen = (None, 0);
    let input = egui::RawInput {
        events,
        ..Default::default()
    };
    let _ = ctx.run_ui(input, |ui| {
        let ctx = ui.ctx();
        seen.0 = draw_question(ctx, &colors(ctx), &question).map(|answer| answer.choice);
        ctx.input_mut(|input| input.events.retain(|event| !is_typed(event)));
        seen.1 = ctx.input(|input| input.events.len());
    });
    seen
}

#[test]
fn the_key_that_answers_a_question_goes_no_further() {
    let ctx = egui::Context::default();
    assert_eq!(frame(&ctx, Vec::new()), (None, 0));
    assert_eq!(
        frame(&ctx, vec![key(Key::Enter, false)]),
        (Some(Choice::Yes), 0)
    );
    assert_eq!(
        frame(&ctx, vec![key(Key::Delete, false), egui::Event::Cut]),
        (None, 0)
    );
}

#[test]
fn a_key_held_from_before_does_not_answer() {
    let ctx = egui::Context::default();
    frame(&ctx, vec![key(Key::Enter, false)]);
    assert_eq!(frame(&ctx, vec![key(Key::Enter, true)]).0, None);
}
