//! The small player: the same window, shrunk into its corner and above all others. It shows the
//! song and its controls and, if it is tall enough, the lyrics or the cover below or above them.

use super::motion;
use super::widgets::{self, Art, Button};
use super::{Act, App, Do, Stage, region};
use crate::icons::{self, Icon};
use crate::model::{Covers, Text, Track};
use crate::theme::{self, Palette};
use eframe::egui::emath::GuiRounding;
use eframe::egui::viewport::{ResizeDirection, WindowLevel};
use eframe::egui::{
    self, Color32, CursorIcon, Id, Key, Modifiers, PointerButton, Pos2, Rect, Role, Sense, Stroke, Ui, UiBuilder, Vec2,
    ViewportCommand, WidgetInfo, pos2, vec2,
};
use std::time::Instant;

/// The height of the song with its controls.
const STRIP: f32 = 104.0;
/// The least height that lyrics or a cover are worth.
const WORTH: f32 = 90.0;
const LEAST: Vec2 = vec2(300.0, STRIP);
const MOST: Vec2 = vec2(600.0, 900.0);
/// The height with lyrics.
const TALL: f32 = 380.0;
/// How far from the edge the window can be resized.
const EDGE: f32 = 5.0;
/// From the corner that the large window had.
const GAP: f32 = 20.0;
/// How far lyrics slide while they appear.
const WAY: f32 = 28.0;
/// How long the controls stay after the pointer has left, and at first, in seconds.
const LINGER: f64 = 0.4;
const HELLO: f64 = 2.5;
/// How long a new cover may take before the old one goes anyway, in seconds.
const PATIENCE: f64 = 1.0;
/// A new song this many seconds after "Previous" comes from the left.
const RECENT: f64 = 4.0;
/// The height of the taskbar, which the window should not grow behind.
const TASKBAR: f32 = 48.0;

/// The size of the window that is not small.
pub(crate) const START: Vec2 = vec2(1280.0, 800.0);
pub(crate) const SMALLEST: Vec2 = vec2(620.0, 420.0);

pub(crate) struct Mini {
    pub on: bool,
    /// Lyrics with the song, and not its cover.
    pub words: bool,
    /// The screen that the window is on, if the system tells.
    pub screen: Option<Rect>,
    /// Lyrics and the cover are below the song and its controls, not above them.
    down: bool,
    /// How far the lyrics or the cover have come out, from 0 to 1.
    out: f32,
    /// They are on their way back, and the window folds up when they are gone.
    pub closing: bool,
    size: Vec2,
    /// The lower right corner of it, where it was last.
    corner: Option<Pos2>,
    /// Where the large window was, and its size, while it didn't fill the screen.
    large: Option<(Pos2, Vec2)>,
    full: bool,
    pub(super) show: Show,
    /// When the song was skipped, and whether back.
    skipped: Option<(Instant, bool)>,
}

/// What moves by itself.
#[derive(Default)]
pub(super) struct Show {
    /// How much of the controls can be seen, from 0 to 1, and until when they stay.
    pub awake: f32,
    until: f64,
    /// The song that is named, and how much of the name has appeared.
    song: Option<Text>,
    named: f32,
    /// The cover that is shown, the one that it pushes away, and how far it has come.
    cover: Option<Covers>,
    pub before: Option<Option<Covers>>,
    came: f32,
    pub back: bool,
    /// Since when the next cover is loading.
    waits: Option<f64>,
    /// The background as it is now.
    pub side: Option<[f32; 3]>,
}

impl Default for Mini {
    fn default() -> Self {
        Self {
            on: false,
            words: false,
            screen: None,
            down: true,
            out: 1.0,
            closing: false,
            size: vec2(380.0, STRIP),
            corner: None,
            large: None,
            full: false,
            show: Show::default(),
            skipped: None,
        }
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
        self.show = Show { awake: 1.0, until: ctx.input(|i| i.time) + HELLO, ..Show::default() };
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
        send(ViewportCommand::InnerSize(self.size));
        if let Some(corner) = self.corner {
            send(ViewportCommand::OuterPosition(corner - self.size));
        }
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

    /// A new song comes from the side that it was asked for.
    pub fn skipped(&mut self, back: bool) {
        self.skipped = Some((Instant::now(), back));
    }

    /// Whether lyrics can be seen, also while they go.
    pub fn lines(&self) -> bool {
        self.on && self.words && self.tall()
    }

    /// Takes away the lyrics or the cover, and then the room for them.
    fn close(&mut self, ctx: &egui::Context) {
        self.closing = true;
        if motion::unwanted() {
            self.fold(ctx);
        }
    }

    fn fold(&mut self, ctx: &egui::Context) {
        (self.closing, self.words, self.out) = (false, false, 1.0);
        self.stretch(ctx, STRIP);
    }

    /// Makes room for lyrics or the cover, which then come out from the song.
    fn open(&mut self, ctx: &egui::Context, words: bool, height: f32) {
        // What was about to go comes back from where it is.
        if !(self.closing && self.words == words) {
            self.out = if motion::unwanted() { 1.0 } else { 0.0 };
        }
        (self.closing, self.words) = (false, words);
        self.stretch(ctx, height);
    }

    /// The next frame of it.
    fn step(&mut self, ui: &Ui, room: bool) {
        let goal = if self.closing { 0.0 } else { 1.0 };
        // The window may need a moment to grow.
        if room && self.out != goal {
            self.out = motion::nearer(ui, self.out, goal, motion::QUICK);
        }
        if self.closing && (self.out == 0.0 || !room) {
            self.fold(ui.ctx());
        }
    }

    /// Whether the controls are wanted: while the pointer is here or the keyboard moves in them.
    fn wake(&mut self, ui: &Ui, idle: bool) {
        let show = &mut self.show;
        let (now, here) = ui.input(|i| (i.time, i.pointer.hover_pos().is_some()));
        if here || idle || ui.memory(|m| m.focused()).is_some() {
            show.until = show.until.max(now + LINGER);
        }
        let stay = show.until > now;
        show.awake = motion::nearer(ui, show.awake, if stay { 1.0 } else { 0.0 }, motion::QUICK);
        if stay {
            ui.ctx().request_repaint_after_secs((show.until - now) as f32);
        }
    }

    /// Follows the song: its name, its cover, and the colour of that.
    fn follow(&mut self, ui: &Ui, track: Option<&Track>, last: f32, art: &mut Art<'_>) -> Palette {
        let show = &mut self.show;
        let now = ui.input(|i| i.time);
        let (song, cover) = (track.map(|t| &t.uri), track.and_then(|t| t.cover.as_ref()));
        if show.song.as_ref() != song {
            // The first one just stands there.
            (show.named, show.song) = (if show.song.is_none() { 1.0 } else { 0.0 }, song.cloned());
        }
        show.named = motion::nearer(ui, show.named, 1.0, motion::CALM);
        if show.side.is_none() {
            (show.cover, show.came) = (cover.cloned(), 1.0);
        } else if show.cover.as_ref() == cover {
            show.waits = None;
        } else {
            let since = *show.waits.get_or_insert(now);
            // Not before there is something to see, or it would push the old one away with a grey square.
            if cover.is_none_or(|cover| art.load(ui, last, cover)) || now - since > PATIENCE {
                let skipped = self.skipped.take().filter(|(at, _)| at.elapsed().as_secs_f64() < RECENT);
                show.back = skipped.is_some_and(|(_, back)| back);
                show.before = Some(std::mem::replace(&mut show.cover, cover.cloned()));
                (show.came, show.waits) = (0.0, None);
            } else {
                ui.ctx().request_repaint_after_secs(0.05);
            }
        }
        show.came = motion::nearer(ui, show.came, 1.0, motion::CALM);
        if show.came == 1.0 {
            show.before = None;
        }

        let p = art.p;
        let tone = show.cover.as_ref().and_then(|cover| art.covers.tone(cover));
        // A cover that is still loading doesn't turn it grey in between.
        let loading = show.cover.is_some() && tone.is_none();
        let goal = match tone {
            Some(tone) => theme::toned(p, ui.visuals().dark_mode, tone).side,
            None => p.side,
        };
        let goal = [goal.r(), goal.g(), goal.b()].map(f32::from);
        let side = match show.side {
            Some(side) if loading => side,
            Some(side) => std::array::from_fn(|i| {
                // In steps that are small enough for the smallest difference.
                motion::nearer(ui, side[i] / 25.0, goal[i] / 25.0, motion::SLOW) * 25.0
            }),
            None => goal,
        };
        show.side = Some(side);
        let [r, g, b] = side.map(|part| part.round() as u8);
        theme::on(p, Color32::from_rgb(r, g, b))
    }

    fn tall(&self) -> bool {
        self.size.y >= STRIP + WORTH
    }

    /// Gives the small window this height. The song and its controls stay where they are on the
    /// screen, so that the same button can be clicked again.
    fn stretch(&mut self, ctx: &egui::Context, height: f32) {
        let more = height - self.size.y;
        if !self.tall() {
            self.down = self.fits_below(ctx, more);
        }
        self.size.y = height;
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(self.size));
        if let Some(corner) = &mut self.corner {
            if self.down {
                corner.y += more;
            } else {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(*corner - self.size));
            }
        }
    }

    /// Whether the window can grow down by this much, or at least better than up.
    fn fits_below(&self, ctx: &egui::Context, more: f32) -> bool {
        let first = || ctx.input(|i| i.viewport().monitor_size).map(|size| Rect::from_min_size(Pos2::ZERO, size));
        let (Some(corner), Some(screen)) = (self.corner, self.screen.or_else(first)) else { return true };
        let below = screen.bottom() - TASKBAR - corner.y;
        let above = corner.y - self.size.y - screen.top();
        below >= more || below >= above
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
        if self.mini.closing {
            self.mini.fold(ctx);
        }
        self.mini.out = 1.0;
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

    /// Whether the lyrics are on screen in the small window, to stay.
    pub(super) fn mini_words(&self) -> bool {
        self.mini.lines() && !self.mini.closing
    }

    /// Shows the lyrics or takes them away.
    pub(super) fn mini_lyrics(&mut self, ctx: &egui::Context) {
        if self.mini_words() {
            self.mini.close(ctx);
        } else {
            self.mini.open(ctx, true, self.mini.size.y.max(TALL));
        }
    }

    /// The same for the cover.
    pub(super) fn mini_cover(&mut self, ctx: &egui::Context) {
        if self.mini.tall() && !self.mini.words && !self.mini.closing {
            self.mini.close(ctx);
        } else {
            self.mini.open(ctx, false, self.mini.size.x + STRIP);
        }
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
        let (strip, rest) = if self.mini.down {
            window.split_top_bottom_at_y(window.top() + STRIP)
        } else {
            let (rest, strip) = window.split_top_bottom_at_y(window.bottom() - STRIP);
            (strip, rest)
        };
        let room = rest.height() >= WORTH;
        self.mini.step(ui, room);
        self.mini.wake(ui, self.now.track.is_none());
        let last = if room && !self.mini.words { rest.size().min_elem() } else { 68.0 };
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        let p = self.mini.follow(ui, self.now.track.as_ref(), last, &mut art);
        let (out, words) = (self.mini.out, self.mini.words);
        ui.painter().rect_filled(window, 0.0, p.side);
        // The strip's own picture of the cover, which the large one grows out of.
        let thumb = Rect::from_min_size(strip.min + vec2(12.0, 12.0), Vec2::splat(68.0));
        // The song moves over for it.
        let beside = if room && !words { 1.0 - out } else { 1.0 };
        self.strip(ui, strip, egui::lerp(strip.left() + 14.0..=thumb.right() + 14.0, beside), acts, p);
        if room && words {
            let mut asked = Vec::new();
            // They come out from behind the song.
            let way = if self.mini.down { -WAY } else { WAY } * (1.0 - out);
            let at = rest.translate(vec2(0.0, way.round_to_pixels(ui.pixels_per_point())));
            region(ui, "mini-lyrics", rest, p.side, |ui| {
                region(ui, "lines", at, p.side, |ui| self.lyrics(ui, &mut asked, p));
                ui.painter().rect_filled(rest, 0.0, p.side.gamma_multiply(1.0 - out));
            });
            // "Not now" means the lyrics, not the page behind them.
            acts.extend(
                asked.into_iter().map(|act| if matches!(act, Act::Do(Do::Back)) { Act::MiniLyrics } else { act }),
            );
            let line = if self.mini.down { strip.bottom() } else { strip.top() };
            ui.painter().hline(strip.x_range(), line, Stroke::new(1.0, p.line.gamma_multiply(out)));
            self.mini_poster(ui, thumb, thumb.width(), 5.0, "Show the large cover", acts, p);
        } else if room {
            let square = Rect::from_center_size(rest.center(), Vec2::splat(rest.size().min_elem()));
            let at = thumb.lerp_towards(&square, out);
            self.mini_poster(ui, at, square.width(), 5.0 * (1.0 - out), "Hide the large cover", acts, p);
        } else {
            self.mini_poster(ui, thumb, thumb.width(), 5.0, "Show the large cover", acts, p);
        }
        self.handle(ui, window, &ground);
    }

    /// Moves and resizes the window, which has no frame of its own.
    fn handle(&mut self, ui: &Ui, window: Rect, ground: &egui::Response) {
        let (at, from, pressed) = ui.input(|i| {
            (i.pointer.latest_pos(), i.pointer.press_origin(), i.pointer.button_pressed(PointerButton::Primary))
        });
        if let Some((direction, cursor)) = at.and_then(|at| edge(window, at)) {
            ui.ctx().set_cursor_icon(cursor);
            if pressed {
                if !self.mini.tall() {
                    // What appears does so on the side that is pulled.
                    use ResizeDirection::{North, NorthEast, NorthWest};
                    self.mini.down = !matches!(direction, North | NorthEast | NorthWest);
                }
                ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(direction));
            }
        }
        if ground.drag_started_by(PointerButton::Primary) && from.is_none_or(|from| edge(window, from).is_none()) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }

    /// The cover, on its way to a width of `last`.
    #[allow(clippy::too_many_arguments)]
    fn mini_poster(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        last: f32,
        radius: f32,
        label: &str,
        acts: &mut Vec<Act>,
        p: Palette,
    ) {
        if self.now.track.is_none() {
            ui.painter().rect_filled(rect, radius, p.hover);
            return icons::mark(ui.painter(), rect.center(), rect.width() * 0.34, p.rail);
        }
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        let show = &self.mini.show;
        ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            let way = if show.back { -rect.width() } else { rect.width() };
            let aside = |by: f32| rect.translate(vec2((way * by).round_to_pixels(ui.pixels_per_point()), 0.0));
            if let Some(before) = &show.before {
                art.growing(ui, aside(-show.came), last, before.as_ref(), radius);
            }
            art.growing(ui, aside(1.0 - show.came), last, show.cover.as_ref(), radius);
        });
        let response = widgets::press(ui, rect, Id::unique("poster"));
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        widgets::focus(ui, &response, p);
        if response.clicked() {
            acts.push(Act::MiniCover);
        }
    }

    /// The song, and the controls for it. Its words begin at `left`.
    fn strip(&mut self, ui: &mut Ui, area: Rect, left: f32, acts: &mut Vec<Act>, p: Palette) {
        let right = area.right() - 14.0;
        let y = area.top() + 66.0;
        // Without the controls the words move to the middle.
        let (awake, named) = (self.mini.show.awake, self.mini.show.named);
        let down = ((1.0 - awake) * 17.0).round_to_pixels(ui.pixels_per_point());
        let (name, by) = (pos2(left, area.top() + 20.0 + down), pos2(left, area.top() + 37.0 + down));
        match &self.now.track {
            Some(track) => {
                widgets::text(ui, name, &track.name, 13.5, 600.0, p.text.gamma_multiply(named), right - left);
                widgets::text(ui, by, &track.by, 12.5, 400.0, p.dim.gamma_multiply(named), right - left);
            }
            None => drop(widgets::text(ui, name, "Nothing is playing", 13.5, 550.0, p.dim, right - left)),
        }

        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ui.set_opacity(awake);
            self.controls(ui, left, right, y, acts, p);
        });
        let rail = Rect::from_min_max(
            pos2(area.left() + 12.0, area.bottom() - 13.0),
            pos2(area.right() - 12.0, area.bottom() - 10.0),
        );
        self.seek(ui, rail, 5.0, acts, p);
    }

    fn controls(&self, ui: &Ui, left: f32, right: f32, y: f32, acts: &mut Vec<Act>, p: Palette) {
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
