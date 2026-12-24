/* Draws what `core::file_dialogs` asks: name conflicts, deletions, progress and errors, in
the look of Explorer's own dialogs. */

use crate::core::desktop_entries::{self as desktop, App};
use crate::core::file_dialogs::{self as dialogs, Answer, Choice, Question};
use crate::gui::explorer_style::{self as xs, ExplorerColors};
use eframe::egui;
use egui::{Align, Color32, Key, Layout, RichText, Stroke, vec2};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/* The user chose to close the window although files were still being copied. */
static CLOSE_ANYWAY: AtomicBool = AtomicBool::new(false);

pub fn closes_anyway() -> bool {
    CLOSE_ANYWAY.load(Ordering::Acquire)
}

pub fn colors(ctx: &egui::Context) -> ExplorerColors {
    xs::colors(ctx.global_style().visuals.dark_mode)
}

pub fn button(ui: &mut egui::Ui, c: &ExplorerColors, label: &str, main: bool) -> bool {
    let (fill, text) = if main {
        (c.accent, c.on_icon_accent())
    } else {
        (c.input, c.text)
    };
    ui.add(
        egui::Button::new(RichText::new(label).color(text).size(13.0))
            .fill(fill)
            .stroke(Stroke::new(1.0, c.divider))
            .corner_radius(4.0)
            .min_size(vec2(96.0, 30.0)),
    )
    .clicked()
}

fn modal<R>(
    ctx: &egui::Context,
    c: &ExplorerColors,
    id: &str,
    width: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::Modal::new(egui::Id::new(id))
        .backdrop_color(Color32::from_black_alpha(90))
        .frame(window_frame(c))
        .show(ctx, |ui| {
            ui.set_width(width.min((ctx.content_rect().width() - 60.0).max(0.0)));
            show_box_edges(ui, c);
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            add(ui)
        })
        .inner
}

pub fn show_box_edges(ui: &mut egui::Ui, c: &ExplorerColors) {
    /* Without an edge nobody sees a box that is not ticked. */
    let widgets = &mut ui.visuals_mut().widgets;
    for state in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
    ] {
        state.bg_fill = c.input;
        state.bg_stroke = Stroke::new(1.0, c.text_secondary);
        state.fg_stroke.color = c.text;
    }
}

pub fn window_frame(c: &ExplorerColors) -> egui::Frame {
    egui::Frame::new()
        .fill(c.nav_row)
        .stroke(Stroke::new(1.0, c.divider))
        .corner_radius(8.0)
        .inner_margin(20.0)
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(110),
        })
}

fn heading(ui: &mut egui::Ui, c: &ExplorerColors, text: &str) {
    ui.label(RichText::new(text).size(18.0).color(c.text));
}

fn body(ui: &mut egui::Ui, c: &ExplorerColors, text: &str) {
    ui.label(RichText::new(text).size(13.0).color(c.text_detail));
}

fn buttons(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(8.0);
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 32.0),
        Layout::right_to_left(Align::Center),
        add,
    );
}

fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

fn describe(path: &Path) -> String {
    let Ok(meta) = std::fs::metadata(path).or_else(|_| std::fs::symlink_metadata(path)) else {
        return String::new();
    };
    let time = crate::core::fs::filetime_from(meta.modified())
        .and_then(|raw| {
            crate::core::fs::filetime_to_string(raw, crate::core::fs::DateStyle::default(), false)
        })
        .unwrap_or_default();
    format!(
        "{time}   {}",
        crate::core::utils::files::format_size(meta.len())
    )
}

fn pressed_anew(input: &egui::InputState, wanted: Key) -> bool {
    input.events.iter().any(|event| {
        matches!(event, egui::Event::Key { key, pressed: true, repeat: false, .. } if *key == wanted)
    })
}

/* A question is drawn before the rest of the window and leaves no key for it: the Enter that
answers must not open the file behind, nor may Delete or Alt+Left reach the list. */
fn is_typed(event: &egui::Event) -> bool {
    use egui::Event;
    matches!(
        event,
        Event::Key { .. }
            | Event::Text(_)
            | Event::Ime(_)
            | Event::Copy
            | Event::Cut
            | Event::Paste(_)
    )
}

pub fn keep_back_buttons(input: &mut egui::RawInput) {
    use egui::{Event, PointerButton};
    if dialogs::current().is_some() {
        input.events.retain(|event| {
            !matches!(
                event,
                Event::PointerButton {
                    button: PointerButton::Extra1 | PointerButton::Extra2,
                    ..
                }
            )
        });
    }
}

pub fn draw(ctx: &egui::Context) {
    draw_operations(ctx);
    let Some(question) = dialogs::current() else {
        return;
    };
    let c = colors(ctx);
    let answered = match &question {
        Question::OpenWith { paths } => draw_open_with(ctx, &c, paths),
        Question::ShortcutTarget { dir } => draw_shortcut(ctx, &c, dir),
        _ => draw_question(ctx, &c, &question),
    };
    ctx.input_mut(|input| input.events.retain(|event| !is_typed(event)));
    if let Some(answer) = answered {
        if question == Question::CloseWhileBusy && answer.choice == Choice::Yes {
            for operation in dialogs::operations() {
                operation.cancel.store(true, Ordering::Relaxed);
            }
            CLOSE_ANYWAY.store(true, Ordering::Release);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        dialogs::answer(answer);
        ctx.request_repaint();
    }
}

fn draw_question(ctx: &egui::Context, c: &ExplorerColors, question: &Question) -> Option<Answer> {
    let all_id = egui::Id::new("sx_question_for_all");
    let mut for_all = ctx.data(|d| d.get_temp::<bool>(all_id)).unwrap_or(false);
    /* (label, choice), the main one first. */
    let (title, text, choices): (String, String, Vec<(&str, Choice)>) = match question {
        Question::Conflict { source, target } => {
            let place = target.parent().map(name_of).unwrap_or_default();
            (
                "Replace or Skip Files".into(),
                format!(
                    "The destination \"{place}\" already has a file named \"{}\".\n\n\
                     New:   {}\nExisting:   {}",
                    name_of(target),
                    describe(source),
                    describe(target),
                ),
                vec![
                    ("Replace", Choice::Replace),
                    ("Skip", Choice::Skip),
                    ("Keep both", Choice::KeepBoth),
                    ("Cancel", Choice::Cancel),
                ],
            )
        }
        Question::DeletePermanently { paths } => (
            if paths.len() == 1 {
                "Delete File".into()
            } else {
                "Delete Multiple Items".into()
            },
            match paths.as_slice() {
                [path] => format!(
                    "Are you sure you want to permanently delete \"{}\"?",
                    name_of(path)
                ),
                paths => format!(
                    "Are you sure you want to permanently delete these {} items?",
                    paths.len()
                ),
            },
            vec![("Yes", Choice::Yes), ("No", Choice::Cancel)],
        ),
        Question::CannotRecycle { path, reason } => (
            "Delete File".into(),
            format!(
                "\"{}\" cannot go to the Recycle Bin: {reason}\n\nDelete it permanently?",
                name_of(path)
            ),
            vec![
                ("Yes", Choice::Yes),
                ("Skip", Choice::Skip),
                ("Cancel", Choice::Cancel),
            ],
        ),
        Question::EmptyRecycleBin { count } => (
            "Delete Multiple Items".into(),
            match count {
                1 => "Are you sure you want to permanently delete this item?".into(),
                count => {
                    format!("Are you sure you want to permanently delete these {count} items?")
                }
            },
            vec![("Yes", Choice::Yes), ("No", Choice::Cancel)],
        ),
        Question::Failed { path, reason } => (
            "Something went wrong".into(),
            format!("{}\n\n{reason}", path.display()),
            vec![
                ("Try again", Choice::Retry),
                ("Skip", Choice::Skip),
                ("Cancel", Choice::Cancel),
            ],
        ),
        Question::Message { title, text } => {
            (title.clone(), text.clone(), vec![("OK", Choice::Cancel)])
        }
        Question::CloseWhileBusy => (
            "Files are still being processed".into(),
            "Closing this window stops the operation. What is finished stays as it is.".into(),
            vec![
                ("Stop and close", Choice::Yes),
                ("Keep open", Choice::Cancel),
            ],
        ),
        Question::ChangeExtension { path } => (
            "Rename".into(),
            format!(
                "If you change the extension of \"{}\", the file might become unusable.\n\n\
                 Are you sure you want to change it?",
                name_of(path)
            ),
            vec![("Yes", Choice::Yes), ("No", Choice::Cancel)],
        ),
        Question::OpenWith { .. } | Question::ShortcutTarget { .. } => return None,
    };
    let repeats = matches!(
        question,
        Question::Conflict { .. } | Question::Failed { .. } | Question::CannotRecycle { .. }
    );
    let mut chosen = modal(ctx, c, "sx_question", 440.0, |ui| {
        heading(ui, c, &title);
        egui::ScrollArea::vertical()
            .max_height(260.0)
            .show(ui, |ui| body(ui, c, &text));
        if repeats {
            ui.checkbox(
                &mut for_all,
                RichText::new("Do this for all current items")
                    .size(13.0)
                    .color(c.text),
            );
        }
        let mut chosen = None;
        buttons(ui, |ui| {
            for (at, (label, choice)) in choices.iter().enumerate().rev() {
                if button(ui, c, label, at == 0) {
                    chosen = Some(*choice);
                }
            }
        });
        chosen
    });
    let (enter, escape) = ctx.input(|i| (pressed_anew(i, Key::Enter), i.key_pressed(Key::Escape)));
    if escape {
        chosen = Some(Choice::Cancel);
    } else if enter {
        /* Enter never deletes for good or overwrites by accident on a held key. */
        chosen = chosen.or_else(|| choices.first().map(|(_, choice)| *choice));
    }
    ctx.data_mut(|d| match chosen {
        Some(_) => {
            d.remove::<bool>(all_id);
        }
        None => {
            d.insert_temp(all_id, for_all);
        }
    });
    chosen.map(|choice| Answer {
        choice,
        for_all: for_all && repeats,
    })
}

fn draw_shortcut(ctx: &egui::Context, c: &ExplorerColors, dir: &Path) -> Option<Answer> {
    let id = egui::Id::new("sx_shortcut_target");
    let mut target = ctx.data(|d| d.get_temp::<String>(id)).unwrap_or_default();
    let done = modal(ctx, c, "sx_shortcut", 460.0, |ui| {
        heading(ui, c, "Create Shortcut");
        body(ui, c, "Type the location of the item:");
        let field = ui.add(
            egui::TextEdit::singleline(&mut target)
                .desired_width(f32::INFINITY)
                .margin(vec2(8.0, 7.0)),
        );
        if ctx.memory(|m| m.focused().is_none()) {
            field.request_focus();
        }
        let mut done = None;
        buttons(ui, |ui| {
            if button(ui, c, "Cancel", false) {
                done = Some(false);
            }
            if button(ui, c, "Create", true) {
                done = Some(true);
            }
        });
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            done = Some(false);
        } else if ui.input(|i| i.key_pressed(Key::Enter)) {
            done = Some(true);
        }
        done
    });
    match done {
        None => {
            ctx.data_mut(|d| d.insert_temp(id, target));
            None
        }
        Some(create) => {
            ctx.data_mut(|d| d.remove::<String>(id));
            if create && !target.trim().is_empty() {
                match crate::core::shell_settings::create_shortcut(dir, &target) {
                    Ok(_) => dialogs::request_reload(),
                    Err(err) => dialogs::tell("Could not create the shortcut", err.to_string()),
                }
            }
            Some(Answer::once(Choice::Cancel))
        }
    }
}

#[derive(Clone, Default)]
struct OpenWithState {
    apps: std::sync::Arc<Vec<App>>,
    kind: String,
    filter: String,
    chosen: Option<String>,
    always: bool,
}

fn draw_open_with(ctx: &egui::Context, c: &ExplorerColors, paths: &[PathBuf]) -> Option<Answer> {
    let id = egui::Id::new("sx_open_with");
    let mut state = ctx
        .data(|d| d.get_temp::<OpenWithState>(id))
        .unwrap_or_else(|| {
            let kind = paths
                .first()
                .map(|p| desktop::type_of(p))
                .unwrap_or_default();
            let mut apps = desktop::apps_for_type(&kind);
            let suggested: Vec<String> = apps.iter().map(|app| app.id.clone()).collect();
            let mut others: Vec<App> = desktop::apps()
                .into_iter()
                .filter(|app| !app.hidden && !suggested.contains(&app.id))
                .collect();
            others.sort_by_key(|app| app.name.to_lowercase());
            apps.extend(others);
            OpenWithState {
                chosen: apps.first().map(|app| app.id.clone()),
                apps: std::sync::Arc::new(apps),
                kind,
                ..OpenWithState::default()
            }
        });
    let done = modal(ctx, c, "sx_open_with_window", 400.0, |ui| {
        heading(ui, c, "Select an app to open this file");
        ui.add(
            egui::TextEdit::singleline(&mut state.filter)
                .hint_text("Search apps")
                .desired_width(f32::INFINITY)
                .margin(vec2(8.0, 7.0)),
        );
        let wanted = state.filter.to_lowercase();
        let mut done = None;
        egui::ScrollArea::vertical()
            .max_height(300.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for app in state
                    .apps
                    .iter()
                    .filter(|app| app.name.to_lowercase().contains(&wanted))
                {
                    let (rect, row) = ui.allocate_exact_size(
                        vec2(ui.available_width(), 32.0),
                        egui::Sense::click(),
                    );
                    if state.chosen.as_ref() == Some(&app.id) {
                        ui.painter().rect_filled(rect, 4.0, c.row_selected);
                    } else if row.hovered() {
                        ui.painter().rect_filled(rect, 4.0, c.hover_on(c.nav_row));
                    }
                    ui.painter().text(
                        rect.left_center() + vec2(12.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        &app.name,
                        egui::FontId::proportional(13.0),
                        c.text,
                    );
                    if row.clicked() {
                        state.chosen = Some(app.id.clone());
                    }
                    if row.double_clicked() {
                        done = Some(true);
                    }
                }
            });
        ui.checkbox(
            &mut state.always,
            RichText::new(format!("Always use this app for {} files", state.kind))
                .size(13.0)
                .color(c.text),
        );
        buttons(ui, |ui| {
            if button(ui, c, "Cancel", false) {
                done = Some(false);
            }
            if button(ui, c, "Open", true) {
                done = Some(true);
            }
        });
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            done = Some(false);
        }
        done
    });
    let Some(open) = done else {
        ctx.data_mut(|d| d.insert_temp(id, state));
        return None;
    };
    ctx.data_mut(|d| d.remove::<OpenWithState>(id));
    if open
        && let Some(app) = state
            .apps
            .iter()
            .find(|app| Some(&app.id) == state.chosen.as_ref())
    {
        if state.always {
            let set = std::process::Command::new("xdg-mime")
                .args(["default", &app.id, &state.kind])
                .status();
            if !set.is_ok_and(|status| status.success()) {
                dialogs::tell("Open with", "The choice could not be remembered.");
            }
        }
        if let Err(err) = desktop::start_app(app, paths) {
            dialogs::tell(&format!("Could not start {}", app.name), err.to_string());
        }
    }
    Some(Answer::once(Choice::Cancel))
}

fn draw_operations(ctx: &egui::Context) {
    /* Most operations are over before a window would have been readable. */
    const PATIENCE: Duration = Duration::from_millis(400);
    let operations = dialogs::operations();
    if operations.is_empty() {
        return;
    }
    let c = colors(ctx);
    let mut offset = 0.0;
    for (at, operation) in operations.iter().enumerate() {
        let elapsed = operation.started.elapsed();
        if elapsed < PATIENCE {
            continue;
        }
        let shown = egui::Window::new(&operation.title)
            .id(egui::Id::new(("sx_operation", at)))
            .title_bar(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_BOTTOM, vec2(-16.0, -40.0 - offset))
            .frame(window_frame(&c).inner_margin(14.0))
            .show(ctx, |ui| {
                ui.set_width(340.0);
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.add(
                    egui::Label::new(RichText::new(&operation.title).size(13.0).color(c.text))
                        .truncate(),
                );
                let fraction = operation.fraction();
                let (rect, _) = ui.allocate_exact_size(vec2(340.0, 6.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 3.0, c.divider);
                let mut done = rect;
                done.set_width(rect.width() * fraction);
                ui.painter().rect_filled(done, 3.0, c.accent);
                let current = operation
                    .current
                    .lock()
                    .map(|name| name.clone())
                    .unwrap_or_default();
                let bytes = operation.done_bytes.load(Ordering::Relaxed);
                let speed = bytes as f64 / elapsed.as_secs_f64().max(0.001);
                let mut detail = format!("{:.0}% complete", fraction * 100.0);
                if bytes > 0 {
                    detail += &format!(
                        "   {}/s",
                        crate::core::utils::files::format_size(speed as u64)
                    );
                }
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(230.0);
                        ui.label(RichText::new(detail).size(12.0).color(c.text_detail));
                        ui.add(
                            egui::Label::new(
                                RichText::new(current).size(12.0).color(c.text_secondary),
                            )
                            .truncate(),
                        );
                    });
                    let label = if operation.cancelled() {
                        "Stopping"
                    } else {
                        "Cancel"
                    };
                    if button(ui, &c, label, false) {
                        operation.cancel.store(true, Ordering::Relaxed);
                    }
                });
            });
        offset += shown.map_or(0.0, |shown| shown.response.rect.height() + 8.0);
    }
    /* Shown time and speed go on while the worker is busy with one large file. */
    ctx.request_repaint_after(Duration::from_millis(100));
}

#[cfg(test)]
#[path = "../../../../tests/unit/linux_file_dialogs.rs"]
mod tests;
