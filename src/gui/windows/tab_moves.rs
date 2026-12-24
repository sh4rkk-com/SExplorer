/* Tabs that leave one window for another.

A tab pulled out of the strip gets its own window at once, and that window follows the mouse
until the button is let go: over a tab strip it goes in there, anywhere else it stays a
window. The window the tab came from keeps the mouse the whole time, so it does the moving
and decides where the tab ends up. */

use std::path::PathBuf;

use eframe::egui;

use crate::core::window_family::{self, FloatingWindow, Request, TabHandoff, ViewHandoff};
use crate::core::window_handle::HWND;
use crate::gui::explorer_style as xs;
use crate::gui::windows::containers::explorer_chrome::{TAB_RECTS, TabRects, tab_insertion};
use crate::gui::windows::containers::structs::{SplitSide, TabState, TabView};
use crate::gui::windows::mainwindow::MainWindow;
use crate::gui::windows::mainwindow_imp::{
    active_tab_after_close, apply_directory_snapshot, directory_settings_snapshot_for_view,
    persist_directory_settings_snapshot,
};
use crate::gui::windows::structs::Navigation;
use crate::gui::windows::windowsoverrides as native;

/* A tab being pulled out, and where in the tab the mouse holds it. */
#[derive(Clone, Copy)]
pub struct TabPull {
    pub id: u64,
    pub grab: egui::Vec2,
}

pub struct FloatingTab {
    /* Kept whole, so a tab put back into its own window is as it was. */
    tab: TabState,
    window: FloatingWindow,
    /* From the outer corner of the window to the mouse, in pixels. */
    hold: (i32, i32),
    pointer: (i32, i32),
    /* Held with a real mouse, and not by touch, pen or a program that sends the input. */
    by_mouse: bool,
    over: Option<HWND>,
}

fn hand_off_view(view: &TabView) -> ViewHandoff {
    ViewHandoff {
        settings: directory_settings_snapshot_for_view(view),
        back: view.nav.back.clone(),
        forward: view.nav.forward.clone(),
        selected: view.explorer_state.selected_paths.iter().cloned().collect(),
        search: view.item_viewer_filter_state.query.clone(),
    }
}

pub(crate) fn hand_off_tab(tab: &TabState) -> TabHandoff {
    TabHandoff {
        primary: hand_off_view(&tab.primary_view),
        split: tab.split_view.as_ref().map(hand_off_view),
    }
}

fn received_view(handoff: ViewHandoff) -> TabView {
    let settings = handoff.settings;
    let nav = Navigation {
        current: settings.directory.clone(),
        back: handoff.back,
        forward: handoff.forward,
    };
    let mut view = TabView::new(nav, settings.sort_column, settings.sort_ascending);
    apply_directory_snapshot(&mut view, settings);
    if !handoff.selected.is_empty() {
        view.explorer_state.pending_selection_paths = Some(handoff.selected);
    }
    view.item_viewer_filter_state.active = !handoff.search.is_empty();
    view.item_viewer_filter_state.query = handoff.search;
    view.item_viewer_filter_state.dirty = true;
    view
}

pub(crate) fn received_tab(id: u64, handoff: TabHandoff) -> TabState {
    TabState {
        id,
        primary_view: received_view(handoff.primary),
        split_view: handoff.split.map(received_view),
    }
}

impl MainWindow {
    /* Takes a tab out of this window. The caller keeps at least one. */
    pub(crate) fn remove_tab(&mut self, index: usize) -> TabState {
        let tab = self.tabs.remove(index);
        for view in std::iter::once(&tab.primary_view).chain(tab.split_view.as_ref()) {
            let _ = persist_directory_settings_snapshot(
                &mut self.settings_window.current_settings,
                directory_settings_snapshot_for_view(view),
            );
        }
        let was_active = index == self.active_tab;
        self.active_tab = active_tab_after_close(self.active_tab, index, self.tabs.len());
        self.pending_tab_scroll_id = self.tabs.get(self.active_tab).map(|tab| tab.id);
        self.mark_tab_infos_dirty();
        if was_active {
            self.focused_split = SplitSide::Primary;
            self.load_path();
        }
        self.save_remembered_tabs_if_enabled();
        tab
    }

    pub(crate) fn insert_tab(&mut self, index: usize, tab: TabState) {
        let index = index.min(self.tabs.len());
        self.pending_tab_scroll_id = Some(tab.id);
        self.tabs.insert(index, tab);
        self.active_tab = index;
        self.show_active_tab();
    }

    fn show_active_tab(&mut self) {
        self.focused_split = SplitSide::Primary;
        self.load_view(SplitSide::Primary);
        if self.active_tab().split_view.is_some() {
            self.load_view(SplitSide::Secondary);
        }
        self.mark_tab_infos_dirty();
        self.save_remembered_tabs_if_enabled();
    }

    pub(crate) fn new_tab_id(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        id
    }

    /* This window was opened for one tab of another window. */
    pub(crate) fn become_window_of(&mut self, handoff: TabHandoff) {
        let id = self.new_tab_id();
        self.tabs = vec![received_tab(id, handoff)];
        self.active_tab = 0;
        self.show_active_tab();
    }

    pub(crate) fn add_received_tab(
        &mut self,
        ctx: &egui::Context,
        handoff: TabHandoff,
        screen_x: i32,
    ) {
        let index = self.insertion_at(ctx, screen_x);
        let id = self.new_tab_id();
        self.insert_tab(index, received_tab(id, handoff));
    }

    fn insertion_at(&self, ctx: &egui::Context, screen_x: i32) -> usize {
        let rects: TabRects = ctx
            .data(|data| data.get_temp(egui::Id::new(TAB_RECTS)))
            .unwrap_or_default();
        /* Tabs scrolled out of the strip on the left. */
        let before = rects
            .first()
            .and_then(|(id, _)| self.tabs.iter().position(|tab| tab.id == *id))
            .unwrap_or(0);
        self.strip_x(ctx, screen_x)
            .map_or(self.tabs.len(), |x| before + tab_insertion(&rects, x))
    }

    fn strip_x(&self, ctx: &egui::Context, screen_x: i32) -> Option<f32> {
        let (left, _) = native::client_origin(self.hwnd?)?;
        Some((screen_x - left) as f32 / ctx.pixels_per_point())
    }

    /* Where the tab strip shows that a tab held over it would go. */
    pub(crate) fn incoming_tab_x(&self, ctx: &egui::Context) -> Option<f32> {
        let own = self
            .floating_tab
            .as_ref()
            .filter(|floating| floating.over.is_some() && floating.over == self.hwnd)
            .map(|floating| floating.pointer.0);
        self.strip_x(ctx, own.or_else(native::tab_held_over_strip)?)
    }

    pub(crate) fn follow_pulled_tab(&mut self, ctx: &egui::Context) {
        if let Some(pull) = self.tab_pull.take()
            && self.floating_tab.is_none()
        {
            self.floating_tab = self.pull_out(ctx, pull);
        }
        let Some(mut floating) = self.floating_tab.take() else {
            return;
        };
        /* Once the mouse is over another window, its messages are not certain to arrive
        here, so a real mouse is asked directly. */
        let now = if floating.by_mouse {
            ctx.request_repaint();
            native::mouse_held_at()
        } else {
            self.pointer_on_screen(ctx)
        };
        floating.pointer = now.unwrap_or(floating.pointer);
        let held = if floating.by_mouse {
            now.is_some()
        } else {
            ctx.input(|input| input.pointer.any_down())
        };
        let (x, y) = floating.pointer;
        let over = native::tab_strip_at(x, y, floating.window.window());
        if let Some(left) = floating.over
            && Some(left) != over
            && Some(left) != self.hwnd
        {
            native::announce_tab_over_strip(left, None);
        }
        floating.over = over;

        if held {
            if let Some(target) = over.filter(|target| Some(*target) != self.hwnd) {
                native::announce_tab_over_strip(target, Some(x));
            }
            floating.window.set_hidden(over.is_some());
            floating
                .window
                .move_to(x - floating.hold.0, y - floating.hold.1);
            self.floating_tab = Some(floating);
            return;
        }
        self.let_go(ctx, floating);
    }

    fn let_go(&mut self, ctx: &egui::Context, floating: FloatingTab) {
        let (x, y) = floating.pointer;
        match floating.over {
            Some(target) if Some(target) == self.hwnd => {
                let index = self.insertion_at(ctx, x);
                self.insert_tab(index, floating.tab);
                floating.window.discard();
            }
            Some(target) if give_tab_to(target, &floating.tab, x) => floating.window.discard(),
            _ => {
                floating
                    .window
                    .move_to(x - floating.hold.0, y - floating.hold.1);
                floating.window.set_hidden(false);
                floating.window.land();
            }
        }
        ctx.request_repaint();
    }

    fn pull_out(&mut self, ctx: &egui::Context, pull: TabPull) -> Option<FloatingTab> {
        if self.tabs.len() < 2 {
            return None;
        }
        let index = self.tabs.iter().position(|tab| tab.id == pull.id)?;
        let pointer = self.pointer_on_screen(ctx)?;
        let (mut bounds, inset) = native::normal_bounds(self.hwnd?)?;
        let held =
            (pull.grab + egui::vec2(xs::TAB_STRIP_LEFT, xs::TAB_TOP)) * ctx.pixels_per_point();
        let hold = (
            inset.0 + held.x.round() as i32,
            inset.1 + held.y.round() as i32,
        );
        (bounds.x, bounds.y) = (pointer.0 - hold.0, pointer.1 - hold.1);
        let tab = self.remove_tab(index);
        /* The new window reads the folder views from disk. */
        self.save_app_settings_to_disk();
        Some(FloatingTab {
            window: FloatingWindow::open(hand_off_tab(&tab), bounds),
            tab,
            hold,
            pointer,
            by_mouse: native::mouse_held_at().is_some(),
            over: None,
        })
    }

    fn pointer_on_screen(&self, ctx: &egui::Context) -> Option<(i32, i32)> {
        let (left, top) = native::client_origin(self.hwnd?)?;
        let position = ctx.input(|input| input.pointer.latest_pos())? * ctx.pixels_per_point();
        Some((
            left + position.x.round() as i32,
            top + position.y.round() as i32,
        ))
    }

    /* This window was moved by its only tab and let go over the strip of another one. */
    pub(crate) fn join_window_below(&mut self) {
        if let Some((target, screen_x)) = native::take_drop_on_strip()
            && self.tabs.len() == 1
            && give_tab_to(target, &self.tabs[0], screen_x)
        {
            self.request_window_close();
        }
    }
}

fn give_tab_to(target: HWND, tab: &TabState, screen_x: i32) -> bool {
    let request = Request::AddTab {
        tab: hand_off_tab(tab),
        screen_x,
    };
    window_family::send(target, &request)
}

pub(crate) fn open_in_new_window(path: PathBuf) {
    std::thread::spawn(move || window_family::open_window(vec![path]));
}

#[cfg(test)]
#[path = "../../../tests/unit/tab_moves.rs"]
mod tests;
