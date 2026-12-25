//! The words of the song, moving along with it.

use super::lists::{EDGE, note, waiting};
use super::{Act, App, Do, widgets};
use crate::lyrics::{Line, Lyrics, current};
use crate::model::Text;
use crate::theme::{self, Palette};
use eframe::egui::{
    self, Align2, FontId, Frame, Galley, Id, Key, Modifiers, Rect, RichText, Role, ScrollArea, Ui, WidgetInfo, pos2,
    vec2,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

const WIDEST: f32 = 680.0;
const MARGIN: f32 = EDGE + 4.0;
/// Where the current line stands, as a part of the height.
const EYE: f32 = 0.38;
/// A line counts as sung this much early, so that it can be read in time.
const EARLY: u64 = 120;
const GLIDE: Duration = Duration::from_millis(180);
/// Scrolling that began on another page can still be rolling out when the lyrics open.
const ROLL: Duration = Duration::from_millis(450);
const FRAME: Duration = Duration::from_millis(16);

/// How far the page has moved with the song.
#[derive(Default)]
pub(crate) struct Follow {
    uri: Option<Text>,
    size: egui::Vec2,
    pub offset: f32,
    goal: f32,
    glide: Option<(f32, Instant)>,
    /// When these lyrics appeared.
    opened: Option<Instant>,
    /// Off after scrolling by hand.
    pub on: bool,
}

impl Follow {
    /// Where to scroll to in this frame. Moves to a near line and jumps to a far one.
    fn step(&mut self, goal: f32, now: Instant) -> f32 {
        if (goal - self.goal).abs() > 0.5 {
            self.glide = ((goal - self.offset).abs() <= self.size.y).then_some((self.offset, now));
            self.goal = goal;
        }
        let Some((from, since)) = self.glide else { return goal };
        let left = 1.0 - (now - since).as_secs_f32() / GLIDE.as_secs_f32();
        if left <= 0.0 {
            self.glide = None;
            return goal;
        }
        goal + (from - goal) * left.powi(3)
    }
}

impl App {
    pub(super) fn lyrics(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        if !self.config.lyrics {
            return self.offer_lyrics(ui, acts, p);
        }
        let Some(track) = self.now.track.clone() else { return note(ui, "Nothing is playing.", p) };
        self.want_words();
        let Some(words) = self.words.take_if(|w| w.uri == track.uri) else { return };
        match &words.found {
            None => waiting(ui, words.asked, "Looking for lyrics…", p),
            Some(Ok(Lyrics::Timed(lines))) => self.timed(ui, &words.uri, lines, acts, p),
            Some(Ok(Lyrics::Plain(lines))) => plain(ui, &words.uri, lines, self.mini.on, p),
            Some(Ok(Lyrics::Instrumental)) => note(ui, "Instrumental. This song has no words.", p),
            Some(Ok(Lyrics::Unknown)) => {
                note(ui, "No lyrics for this song.", p);
                let at = pos2(ui.max_rect().left() + MARGIN, ui.max_rect().top() + 46.0);
                widgets::text(ui, at, "LRCLIB doesn't have them.", 12.5, 400.0, p.faint, 300.0);
            }
            Some(Err(_)) => {
                note(ui, "Can't reach LRCLIB.", p);
                ui.add_space(44.0);
                ui.horizontal(|ui| {
                    ui.add_space(MARGIN);
                    if ui.button("Try again").clicked() {
                        acts.push(Act::Words);
                    }
                });
            }
        }
        self.words = Some(words);
    }

    /// For the screenshots.
    #[cfg(feature = "mock")]
    pub fn paint_with(&mut self, main: crate::config::Main) {
        self.config.main = main;
    }

    pub fn allow_lyrics(&mut self) {
        self.config.lyrics = true;
        self.store();
    }

    /// Asks before the first song is looked up.
    fn offer_lyrics(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        ScrollArea::vertical().id_salt("offer").auto_shrink(false).show(ui, |ui| {
            Frame::NONE.inner_margin(egui::Margin::symmetric(MARGIN as i8, 20)).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(520.0));
                ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
                let width = ui.available_width();
                ui.label(theme::line("Show lyrics?", 19.0, 700.0, p.text, width));
                for words in [
                    "Spotify doesn't give Hush any lyrics, so they come from LRCLIB, a free and open collection.",
                    "While this view is open, Hush sends LRCLIB the title, artist, album and length of each song that plays. Like any website, LRCLIB also sees your internet address. It learns nothing about your Spotify account.",
                    "You can turn this off in Settings.",
                ] {
                    ui.label(RichText::new(words).color(p.dim));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(widgets::primary("Show lyrics", p)).clicked() {
                        self.allow_lyrics();
                    }
                    if ui.button("Not now").clicked() {
                        acts.push(Act::Do(Do::Back));
                    }
                });
            });
        });
    }

    fn timed(&mut self, ui: &mut Ui, uri: &Text, lines: &[Line], acts: &mut Vec<Act>, p: Palette) {
        let area = ui.max_rect();
        let small = area.width() < 600.0 || area.height() < 380.0;
        let (size, row, gap) = match small {
            _ if self.mini.on => (17.0, 23.0, 9.0),
            true => (20.0, 27.0, 10.0),
            false => (24.0, 32.0, 14.0),
        };
        let (left, width) = column(area, self.mini.on);
        // egui keeps the shapes of the letters, so that this costs little in later frames.
        let mut y = area.height() * EYE;
        let laid: Vec<(f32, Option<Arc<Galley>>, f32)> = lines
            .iter()
            .map(|line| {
                let galley = (!line.words.is_empty())
                    .then(|| ui.painter().layout_job(theme::lines(&line.words, size, 650.0, row, width)));
                let (top, height) = (y, galley.as_ref().map_or(row, |g| g.size().y));
                y += height + gap;
                (top, galley, height)
            })
            .collect();
        let credit = y - gap + 24.0;
        let height = credit + area.height() * (1.0 - EYE);

        let position = self.now.position() + EARLY;
        let at = current(lines, position);
        let follow = &mut self.follow;
        let goal = at.map_or(0.0, |i| laid[i].0 + laid[i].2 / 2.0 - area.height() * EYE).max(0.0);
        if follow.uri.as_ref() != Some(uri) {
            *follow = Follow {
                uri: Some(uri.clone()),
                size: area.size(),
                offset: goal,
                goal,
                glide: None,
                opened: Some(Instant::now()),
                on: true,
            };
        } else if follow.size != area.size() {
            (follow.size, follow.goal, follow.glide) = (area.size(), goal, None);
        }
        let mut scroll = ScrollArea::vertical().id_salt(("lyrics", uri)).auto_shrink(false);
        let set = follow.on.then(|| follow.step(goal, Instant::now()));
        if let Some(offset) = set {
            scroll = scroll.vertical_scroll_offset(offset);
        }
        let mut chosen = None;
        let out = scroll.show_viewport(ui, |ui, view| {
            ui.set_height(height);
            let origin = ui.max_rect().top();
            for (index, (line, (top, galley, tall))) in lines.iter().zip(&laid).enumerate() {
                if top + tall < view.min.y || *top > view.max.y {
                    continue;
                }
                let color = match at {
                    Some(at) if index < at => p.faint,
                    Some(at) if index == at => p.text,
                    _ => p.dim,
                };
                let y = origin + top;
                let Some(galley) = galley else {
                    for dot in 0..3 {
                        let center = pos2(left + 3.0 + dot as f32 * 12.0, y + tall / 2.0);
                        ui.painter().circle_filled(center, 2.5, color);
                    }
                    continue;
                };
                let rect = Rect::from_min_size(pos2(left, y), vec2(width, *tall));
                let response = widgets::press(ui, rect, Id::unique(("lyric", index)));
                response.widget_info(|| WidgetInfo::selected(Role::Button, true, at == Some(index), &*line.words));
                let color = if response.hovered() || response.has_focus() { p.text } else { color };
                ui.painter().galley(rect.min, galley.clone(), color);
                if response.clicked() {
                    chosen = Some(line.ms);
                }
            }
            source(ui, pos2(left, origin + credit), p);
        });
        follow.offset = out.state.clamped_offset().y;
        let new = follow.opened.is_some_and(|at| at.elapsed() < ROLL);
        if !new && set.is_some_and(|set| (follow.offset - set).abs() > 1.0) {
            follow.on = false;
            follow.glide = None;
        }
        if !follow.on && pill(ui, area, p) {
            follow.on = true;
        }
        if let Some(ms) = chosen {
            follow.on = true;
            acts.push(Act::Do(Do::Seek(ms)));
        }
        if follow.glide.is_some() {
            ui.ctx().request_repaint_after(FRAME);
        } else if let Some(next) = lines.get(at.map_or(0, |i| i + 1)).filter(|_| self.now.playing) {
            ui.ctx().request_repaint_after(Duration::from_millis(next.ms.saturating_sub(position) + 1));
        }
    }

    /// Up and down go from line to line.
    pub(super) fn lyric_keys(&mut self, ctx: &egui::Context) {
        let Some(track) = &self.now.track else { return };
        let Some(words) = self.words.as_ref().filter(|w| w.uri == track.uri && self.config.lyrics) else { return };
        let Some(Ok(Lyrics::Timed(lines))) = &words.found else { return };
        let hit = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let at = current(lines, self.now.position() + EARLY);
        let mut target = None;
        if hit(Key::ArrowDown) {
            target = lines.iter().skip(at.map_or(0, |i| i + 1)).find(|l| !l.words.is_empty());
        }
        if hit(Key::ArrowUp) {
            target = lines.iter().take(at.unwrap_or(0)).rfind(|l| !l.words.is_empty());
        }
        if let Some(ms) = target.map(|l| l.ms) {
            self.follow.on = true;
            self.act(Do::Seek(ms));
        }
    }
}

/// Where the words begin, which is below the tabs, and how wide they can be.
fn column(area: Rect, small: bool) -> (f32, f32) {
    // In the small window they stand in line with the song below.
    let margin = if small { 14.0 } else { MARGIN };
    (area.left() + margin, (area.width() - 2.0 * margin).min(WIDEST))
}

fn source(ui: &Ui, at: egui::Pos2, p: Palette) {
    ui.painter().text(at, Align2::LEFT_TOP, "Lyrics from LRCLIB", FontId::proportional(12.0), p.faint);
}

fn plain(ui: &mut Ui, uri: &Text, lines: &[Text], small: bool, p: Palette) {
    let area = ui.max_rect();
    let (left, width) = column(area, small);
    let laid: Vec<_> = lines
        .iter()
        .map(|line| (!line.is_empty()).then(|| ui.painter().layout_job(theme::lines(line, 16.0, 450.0, 25.0, width))))
        .collect();
    let tall = |line: &Option<Arc<Galley>>| line.as_ref().map_or(12.0, |g| g.size().y);
    let height = 64.0 + laid.iter().map(tall).sum::<f32>() + 24.0 + 40.0;
    ScrollArea::vertical().id_salt(("lyrics", uri)).auto_shrink(false).show(ui, |ui| {
        ui.set_height(height);
        let mut at = pos2(left, ui.max_rect().top() + 64.0);
        let words = "These lyrics have no times, so they don't follow the song.";
        widgets::text(ui, pos2(left, at.y - 32.0), words, 12.5, 400.0, p.dim, width);
        for line in &laid {
            if let Some(galley) = line {
                ui.painter().galley(at, galley.clone(), p.text);
            }
            at.y += tall(line);
        }
        source(ui, at + vec2(0.0, 24.0), p);
    });
}

fn pill(ui: &Ui, area: Rect, p: Palette) -> bool {
    let words = "Follow the song";
    let galley = ui.painter().layout_job(theme::line(words, 13.0, 500.0, p.text, 300.0));
    let size = vec2(galley.size().x + 28.0, 32.0);
    let rect = Rect::from_center_size(pos2(area.center().x, area.bottom() - 36.0), size);
    let response = widgets::press(ui, rect, Id::unique("follow"));
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, words));
    ui.painter().rect_filled(rect, 16.0, if response.hovered() { p.rail } else { p.chosen });
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, p.text);
    widgets::focus(ui, &response, p);
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_lines_glide_and_far_ones_jump() {
        let start = Instant::now();
        let mut follow = Follow { size: vec2(600.0, 500.0), on: true, ..Default::default() };
        assert_eq!(follow.step(46.0, start), 0.0);
        let half = follow.step(46.0, start + GLIDE / 2);
        assert!(half > 23.0 && half < 46.0, "{half}");
        assert_eq!(follow.step(46.0, start + GLIDE), 46.0);
        assert!(follow.glide.is_none());
        follow.offset = 46.0;
        assert_eq!(follow.step(2000.0, start + GLIDE), 2000.0);
    }
}
