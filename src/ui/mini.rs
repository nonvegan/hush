//! The small player: the same window, shrunk into its corner and above all others. It shows the
//! song and its controls and, if there is room above them, the lyrics or the cover.

use super::widgets::{self, Art, Button};
use super::{Act, App, Do, Stage, region};
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use eframe::egui::viewport::{ResizeDirection, WindowLevel};
use eframe::egui::{
    self, CursorIcon, Id, Key, Modifiers, PointerButton, Pos2, Rect, Role, Sense, Stroke, Ui, Vec2, ViewportCommand,
    WidgetInfo, pos2, vec2,
};

/// The height of the song with its controls.
const STRIP: f32 = 104.0;
/// The least height that something above them is worth.
const WORTH: f32 = 90.0;
const LEAST: Vec2 = vec2(300.0, STRIP);
const MOST: Vec2 = vec2(600.0, 900.0);
/// The height with lyrics.
const TALL: f32 = 380.0;
/// How far from the edge the window can be resized.
const EDGE: f32 = 5.0;
/// From the corner that the large window had.
const GAP: f32 = 20.0;

/// The size of the window that is not small.
pub(crate) const START: Vec2 = vec2(1280.0, 800.0);
pub(crate) const SMALLEST: Vec2 = vec2(620.0, 420.0);

pub(crate) struct Mini {
    pub on: bool,
    /// Lyrics above the song, and not its cover.
    pub words: bool,
    size: Vec2,
    /// The lower right corner of it, where it was last.
    corner: Option<Pos2>,
    /// Where the large window was, and its size, while it didn't fill the screen.
    large: Option<(Pos2, Vec2)>,
    full: bool,
}

impl Default for Mini {
    fn default() -> Self {
        Self { on: false, words: false, size: vec2(380.0, STRIP), corner: None, large: None, full: false }
    }
}

impl Mini {
    /// Remembers where the window is, for the way back.
    pub fn watch(&mut self, ctx: &egui::Context) {
        let (outer, inner, max, min) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.maximized, v.minimized)
        });
        let (Some(outer), Some(inner)) = (outer, inner) else { return };
        if min == Some(true) {
            return;
        }
        if self.on {
            // The first moments after the change still tell of the large window.
            if inner.width() <= MOST.x + 1.0 {
                (self.corner, self.size) = (Some(outer.max), inner.size());
            }
        } else if max != Some(true) && inner.width() >= SMALLEST.x - 1.0 && inner.height() >= SMALLEST.y - 1.0 {
            self.large = Some((outer.min, inner.size()));
        }
    }

    fn shrink(&mut self, ctx: &egui::Context) {
        let (outer, max) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().maximized));
        self.on = true;
        self.full = max == Some(true);
        self.corner = self.corner.or(outer.map(|rect| rect.max - Vec2::splat(GAP)));
        let send = |command| ctx.send_viewport_cmd(command);
        if self.full {
            send(ViewportCommand::Maximized(false));
        }
        send(ViewportCommand::MinInnerSize(LEAST));
        send(ViewportCommand::Decorations(false));
        // Or Windows would fill the screen with it when it is dragged to the top.
        send(ViewportCommand::EnableButtons { close: true, minimized: true, maximize: false });
        self.place(ctx, self.size);
        send(ViewportCommand::MaxInnerSize(MOST));
        send(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
        tips(ctx, false);
    }

    fn grow(&mut self, ctx: &egui::Context) {
        self.on = false;
        let send = |command| ctx.send_viewport_cmd(command);
        send(ViewportCommand::WindowLevel(WindowLevel::Normal));
        send(ViewportCommand::MaxInnerSize(Vec2::INFINITY));
        send(ViewportCommand::EnableButtons { close: true, minimized: true, maximize: true });
        send(ViewportCommand::Decorations(true));
        send(ViewportCommand::InnerSize(self.large.map_or(START, |(_, size)| size)));
        if let Some((at, _)) = self.large {
            send(ViewportCommand::OuterPosition(at));
        }
        send(ViewportCommand::MinInnerSize(SMALLEST));
        if self.full {
            send(ViewportCommand::Maximized(true));
        }
        send(ViewportCommand::Focus);
        tips(ctx, true);
    }

    /// Gives the small window this size. Its corner stays where it is.
    fn place(&mut self, ctx: &egui::Context, size: Vec2) {
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        if let Some(corner) = &mut self.corner {
            let mut at = *corner - size;
            // In the upper half of the screen it grows down instead.
            let high = ctx.input(|i| i.viewport().monitor_size).is_some_and(|screen| corner.y < screen.y / 2.0);
            if high && size.y != self.size.y {
                at.y = corner.y - self.size.y;
                corner.y = at.y + size.y;
            }
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(at));
        }
        self.size = size;
    }
}

/// In a window this small they would cover what they explain.
fn tips(ctx: &egui::Context, on: bool) {
    let delay = if on { egui::style::Interaction::default().tooltip_delay } else { 1.0e6 };
    ctx.all_styles_mut(|style| style.interaction.tooltip_delay = delay);
}

/// The edge of the window that the pointer is at.
fn edge(window: Rect, at: Pos2) -> Option<(ResizeDirection, CursorIcon)> {
    let (west, east) = (at.x < window.left() + EDGE, at.x > window.right() - EDGE);
    let (north, south) = (at.y < window.top() + EDGE, at.y > window.bottom() - EDGE);
    Some(match (north, south, west, east) {
        (true, _, true, _) => (ResizeDirection::NorthWest, CursorIcon::ResizeNorthWest),
        (true, _, _, true) => (ResizeDirection::NorthEast, CursorIcon::ResizeNorthEast),
        (_, true, true, _) => (ResizeDirection::SouthWest, CursorIcon::ResizeSouthWest),
        (_, true, _, true) => (ResizeDirection::SouthEast, CursorIcon::ResizeSouthEast),
        (true, ..) => (ResizeDirection::North, CursorIcon::ResizeNorth),
        (_, true, ..) => (ResizeDirection::South, CursorIcon::ResizeSouth),
        (_, _, true, _) => (ResizeDirection::West, CursorIcon::ResizeWest),
        (.., true) => (ResizeDirection::East, CursorIcon::ResizeEast),
        _ => return None,
    })
}

impl App {
    pub(super) fn resize(&mut self, ctx: &egui::Context, small: bool) {
        if small == self.mini.on {
            return;
        }
        if small {
            self.mini.shrink(ctx)
        } else {
            self.mini.grow(ctx)
        }
        self.follow = Default::default();
        self.motion = Default::default();
    }

    /// Only the large window can show the start, a search or the devices.
    pub(super) fn outgrown(&self) -> bool {
        self.mini.on && (!matches!(self.stage, Stage::Open) || self.pick_device || self.focus_search)
    }

    /// Whether the lyrics are on screen in the small window.
    pub(super) fn mini_words(&self) -> bool {
        self.mini.on && self.mini.words && self.mini.size.y >= STRIP + WORTH
    }

    /// Shows the lyrics above the song or takes them away.
    pub(super) fn mini_lyrics(&mut self, ctx: &egui::Context) {
        let size = self.mini.size;
        self.mini.words = !self.mini_words();
        let height = if !self.mini.words { STRIP } else { size.y.max(TALL) };
        self.mini.place(ctx, vec2(size.x, height));
    }

    /// The same for the cover.
    pub(super) fn mini_cover(&mut self, ctx: &egui::Context) {
        let size = self.mini.size;
        let shown = size.y >= STRIP + WORTH && !self.mini.words;
        self.mini.words = false;
        self.mini.place(ctx, vec2(size.x, if shown { STRIP } else { size.x + STRIP }));
    }

    pub(super) fn mini_keys(&mut self, ctx: &egui::Context, acts: &mut Vec<Act>) {
        let hit = |modifiers, key| ctx.input_mut(|i| i.consume_key(modifiers, key));
        if hit(Modifiers::COMMAND, Key::K) || hit(Modifiers::COMMAND, Key::F) || hit(Modifiers::NONE, Key::Slash) {
            self.focus_search = true;
            return;
        }
        if hit(Modifiers::NONE, Key::Escape) || hit(Modifiers::NONE, Key::P) {
            acts.push(Act::Mini(false));
        }
        if hit(Modifiers::NONE, Key::K) {
            acts.push(Act::MiniLyrics);
        }
        self.volume_keys(ctx);
        self.skip_keys(ctx);
        if ctx.memory(|m| m.focused()).is_none() && self.mini_words() {
            self.lyric_keys(ctx);
        }
        self.song_keys(ctx);
    }

    pub(super) fn small(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = theme::palette(ui);
        let window = ui.max_rect();
        self.middle = window.center().x;
        // Below everything else, so that the window can be moved wherever nothing is clicked.
        let ground = ui.interact(window, Id::unique("ground"), Sense::drag());
        let (above, strip) = window.split_top_bottom_at_y(window.bottom() - STRIP);
        let room = above.height() >= WORTH;
        ui.painter().rect_filled(window, 0.0, p.side);
        if room && self.mini.words {
            let mut asked = Vec::new();
            region(ui, "mini-lyrics", above, p.side, |ui| self.lyrics(ui, &mut asked, p));
            // "Not now" means the lyrics, not the page behind them.
            acts.extend(
                asked.into_iter().map(|act| if matches!(act, Act::Do(Do::Back)) { Act::MiniLyrics } else { act }),
            );
            ui.painter().hline(strip.x_range(), strip.top(), Stroke::new(1.0, p.line));
        } else if room {
            let side = above.size().min_elem();
            let square = Rect::from_center_size(above.center(), Vec2::splat(side));
            self.mini_poster(ui, square, 0.0, "Hide the large cover", acts, p);
        }
        self.strip(ui, strip, !room || self.mini.words, acts, p);
        self.handle(ui, window, &ground);
    }

    /// Moves and resizes the window, which has no frame of its own.
    fn handle(&self, ui: &Ui, window: Rect, ground: &egui::Response) {
        let (at, from, pressed) = ui.input(|i| {
            (i.pointer.latest_pos(), i.pointer.press_origin(), i.pointer.button_pressed(PointerButton::Primary))
        });
        if let Some((direction, cursor)) = at.and_then(|at| edge(window, at)) {
            ui.ctx().set_cursor_icon(cursor);
            if pressed {
                ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(direction));
            }
        }
        if ground.drag_started_by(PointerButton::Primary) && from.is_none_or(|from| edge(window, from).is_none()) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }

    fn mini_poster(&mut self, ui: &Ui, rect: Rect, radius: f32, label: &str, acts: &mut Vec<Act>, p: Palette) {
        let Some(track) = &self.now.track else {
            ui.painter().rect_filled(rect, radius, p.hover);
            return icons::mark(ui.painter(), rect.center(), rect.width() * 0.34, p.rail);
        };
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        art.square(ui, rect, track.cover.as_ref(), radius);
        let response = widgets::press(ui, rect, Id::unique("poster"));
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        widgets::focus(ui, &response, p);
        if response.clicked() {
            acts.push(Act::MiniCover);
        }
    }

    /// The song, and the controls for it.
    fn strip(&mut self, ui: &Ui, area: Rect, cover: bool, acts: &mut Vec<Act>, p: Palette) {
        let mut left = area.left() + 14.0;
        if cover {
            let square = Rect::from_min_size(area.min + vec2(12.0, 12.0), Vec2::splat(68.0));
            self.mini_poster(ui, square, 5.0, "Show the large cover", acts, p);
            left = square.right() + 14.0;
        }
        let right = area.right() - 14.0;
        let y = area.top() + 66.0;
        let (name, by) = (pos2(left, area.top() + 20.0), pos2(left, area.top() + 37.0));
        match &self.now.track {
            Some(track) => {
                widgets::text(ui, name, &track.name, 13.5, 600.0, p.text, right - left);
                widgets::text(ui, by, &track.by, 12.5, 400.0, p.dim, right - left);
            }
            None => drop(widgets::text(ui, name, "Nothing is playing", 13.5, 550.0, p.dim, right - left)),
        }

        // The arrows begin where the words do.
        let mut tap = |x: f32, icon, size, label, idle, on, act| {
            let button = Button { icon, size, label, on };
            if widgets::tinted(ui, Id::unique(("mini", label)), pos2(x, y), &button, idle, p, p.side).clicked() {
                acts.push(act);
            }
        };
        tap(left + 6.0, Icon::Previous, 14.0, "Previous", p.text, false, Act::Do(Do::Previous));
        tap(left + 78.0, Icon::Next, 14.0, "Next", p.text, false, Act::Do(Do::Next));
        tap(right - 6.0, Icon::Large, 14.0, "Back to the large window (P)", p.dim, false, Act::Mini(false));
        tap(right - 40.0, Icon::Lyrics, 14.0, "Lyrics (K)", p.dim, self.mini_words(), Act::MiniLyrics);
        if let Some(track) = self.now.track.as_ref().filter(|t| t.playable) {
            let saved = self.saved.get(&track.uri).copied().unwrap_or(false);
            let (icon, label) =
                if saved { (Icon::Saved, "Remove from Liked Songs") } else { (Icon::Save, "Save to Liked Songs") };
            tap(right - 74.0, icon, 15.0, label, p.dim, saved, Act::Save(track.uri.clone(), !saved));
        }
        let (icon, label) = if self.now.playing { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
        if widgets::round(ui, Id::unique("toggle"), pos2(left + 42.0, y), 30.0, icon, label, p).clicked() {
            acts.push(Act::Do(Do::Toggle));
        }
        let rail = Rect::from_min_max(
            pos2(area.left() + 12.0, area.bottom() - 13.0),
            pos2(area.right() - 12.0, area.bottom() - 10.0),
        );
        self.seek(ui, rail, 5.0, acts, p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_edge_resizes_and_the_middle_does_not() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(380.0, 104.0));
        let at = |x, y| edge(window, pos2(x, y)).map(|(direction, _)| direction);
        assert_eq!(at(1.0, 1.0), Some(ResizeDirection::NorthWest));
        assert_eq!(at(379.0, 103.0), Some(ResizeDirection::SouthEast));
        assert_eq!(at(200.0, 1.0), Some(ResizeDirection::North));
        assert_eq!(at(1.0, 50.0), Some(ResizeDirection::West));
        assert_eq!(at(200.0, 50.0), None);
    }
}
