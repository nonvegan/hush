//! The short way in of a page. It takes clicks and keys from its first frame on, and always
//! where it is drawn. The old page is gone at once, so nothing is drawn twice.
//!
//! And the bars beside what plays, the only thing here that keeps moving.

use super::Page;
use crate::api::Source;
use crate::icons::{self, Icon};
use eframe::egui::{Color32, Id, Pos2, Rect, Ui, Vec2, emath::GuiRounding, vec2};
use std::time::Duration;

/// Seconds until a page stands still.
const TIME: f64 = 0.16;
/// How far to the side it begins.
const WAY: f32 = 12.0;
/// How much its first frame is covered. Covering all of it would flash.
const VEIL: f32 = 0.7;

/// What changes in the window, and with it which part of it comes in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    /// Another page. Comes from the right, or from the left on the way back.
    Page,
    /// The large cover comes or goes, and with it all but the controls. Nothing slides.
    Cover,
    /// Between the next songs and the lyrics.
    Words,
}

#[derive(Default)]
pub(crate) struct Motion {
    /// The page of the last frame and its place in the history.
    seen: Option<(usize, Page)>,
    step: Option<Step>,
    back: bool,
    /// When the page changed last, and when it did after some rest.
    changed: f64,
    began: f64,
    /// How much of the way is left, from 1 to 0.
    left: f32,
}

impl Motion {
    /// Looks for a new page, and asks for the next frame while one is on its way.
    pub fn follow(&mut self, ui: &Ui, at: usize, page: &Page, column: bool) {
        let now = ui.input(|i| i.time);
        match &mut self.seen {
            Some((was, old)) if old.same(page) => *was = at,
            seen => {
                // Without a page before it, this one just stands there.
                if let Some((was, old)) = seen.replace((at, page.clone())) {
                    self.step = step(&old, page, was == at, column).filter(|_| !unwanted());
                    self.back = at < was;
                    // The clock runs on through quick steps. Holding a key to go back would
                    // otherwise keep the window covered.
                    if now - self.changed >= TIME {
                        self.began = now;
                    }
                    self.changed = now;
                }
            }
        }
        let left = 1.0 - ((now - self.began) / TIME).clamp(0.0, 1.0) as f32;
        if left == 0.0 {
            self.step = None;
        }
        self.left = if self.step.is_some() { left.powi(3) } else { 0.0 };
        if self.step.is_some() {
            ui.ctx().request_repaint();
        }
    }

    /// Where the page is now, seen from where it will stand.
    pub fn shift(&self, ui: &Ui) -> Vec2 {
        let way = if self.back { -WAY } else { WAY };
        let shift = if self.step == Some(Step::Page) { way * self.left } else { 0.0 };
        // Whole pixels, or the edges of covers would shimmer.
        vec2(shift.round_to_pixels(ui.pixels_per_point()), 0.0)
    }

    /// Covers a part that comes in with the colour behind it. One rectangle costs less than
    /// fading everything in it, and what lies on top of each other doesn't shine through.
    pub fn veil(&self, ui: &Ui, step: Step, rect: Rect, fill: Color32) {
        if self.step == Some(step) {
            ui.painter().rect_filled(rect, 0.0, fill.gamma_multiply(VEIL * self.left));
        }
    }

    #[cfg(test)]
    pub fn now(&self) -> Option<(Step, bool, f32)> {
        self.step.map(|step| (step, self.back, self.left))
    }
}

/// How to get from one page to another. `same` place in the history means that one replaced the
/// other, or that the history is full.
fn step(old: &Page, new: &Page, same: bool, column: bool) -> Option<Step> {
    let song = |page: &Page| matches!(page, Page::Playing | Page::Lyrics);
    let played = |page: &Page| matches!(page, Page::List(Source::Recent | Source::Played, _));
    match (song(old), song(new)) {
        (true, true) => Some(Step::Words),
        (false, false) if same && played(old) && played(new) => None,
        (from, to) if column && from != to => Some(Step::Cover),
        _ => Some(Step::Page),
    }
}

/// For what follows a click, for a cover that passes by, and for colours.
pub(super) const QUICK: f32 = 18.0;
pub(super) const CALM: f32 = 11.0;
pub(super) const SLOW: f32 = 5.0;

/// One frame closer to `goal`, fast at first. Can turn around at any time without a jump. Asks for
/// the next frame until it is there.
pub(super) fn nearer(ui: &Ui, now: f32, goal: f32, pace: f32) -> f32 {
    if now == goal || unwanted() {
        return goal;
    }
    ui.ctx().request_repaint();
    let next = goal + (now - goal) * (-pace * ui.input(|i| i.stable_dt).min(0.1)).exp();
    if (next - goal).abs() < 0.01 { goal } else { next }
}

/// The same for a colour, in parts from 0 to 255.
pub(super) fn fade(ui: &Ui, now: [f32; 3], goal: [f32; 3]) -> [f32; 3] {
    // In steps that are small enough for the smallest difference.
    std::array::from_fn(|i| nearer(ui, now[i] / 25.0, goal[i] / 25.0, SLOW) * 25.0)
}

/// Whether "Animation effects" is off in the settings of Windows. Asked for every step, so that
/// a change counts at once.
pub(super) fn unwanted() -> bool {
    #[cfg(windows)]
    if let Ok(mask) =
        windows_registry::CURRENT_USER.open(r"Control Panel\Desktop").and_then(|k| k.get_bytes("UserPreferencesMask"))
    {
        // The bit behind SPI_GETCLIENTAREAANIMATION.
        return mask.get(4).is_some_and(|byte| byte & 2 == 0);
    }
    false
}

/// Seconds between two pictures of the bars: in the window that is used, and in any other.
const BEAT: [f64; 2] = [1.0 / 30.0, 1.0 / 12.0];
/// Seconds until the settings of Windows are asked again.
const ASK: f64 = 5.0;

/// Whether nothing should keep moving. Unlike `unwanted` this can be asked for every picture.
pub(super) fn still(ui: &Ui) -> bool {
    let time = ui.input(|i| i.time);
    let asked = Id::unique("bars stand still");
    let known = ui.data(|d| d.get_temp::<(f64, bool)>(asked)).filter(|(at, _)| time - at < ASK);
    let still = known.map_or_else(unwanted, |(_, still)| still);
    if known.is_none() {
        ui.data_mut(|d| d.insert_temp(asked, (time, still)));
    }
    still
}

/// Marks what plays. Only called while it does, so nothing moves in silence.
pub(super) fn bars(ui: &Ui, center: Pos2, size: f32, color: Color32) {
    let (time, focused, minimized) = ui.input(|i| (i.time, i.focused, i.viewport().minimized == Some(true)));
    if still(ui) {
        return icons::draw(ui.painter(), Icon::Bars, center, size, color, color);
    }
    icons::bars(ui.painter(), center, size, color, heights(time));
    if !minimized {
        ui.ctx().request_repaint_after(Duration::from_secs_f64(BEAT[usize::from(!focused)]));
    }
}

/// How high the bars are, from 3 to 11. Two waves each that don't fit together, so that no
/// pattern shows.
fn heights(time: f64) -> [f32; 3] {
    [(7.3, 11.9, 0.0), (6.1, 13.7, 2.1), (8.3, 10.3, 4.4)].map(|(slow, fast, start)| {
        let wave = 0.6 * (time * slow + start).sin() + 0.4 * (time * fast + 2.0 * start).sin();
        (7.0 + 4.0 * wave) as f32
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bars_move_smoothly_and_stay_in_their_box() {
        for frame in 0..30_000 {
            let time = 1000.0 + f64::from(frame) * BEAT[0];
            for (now, next) in heights(time).into_iter().zip(heights(time + BEAT[0])) {
                assert!((3.0..=11.0).contains(&now));
                assert!((now - next).abs() < 1.7, "jumps from {now} to {next}");
            }
        }
        assert_ne!(heights(1.0), heights(1.0 + BEAT[0]));
    }

    #[test]
    fn each_change_has_its_step() {
        let list = |source| Page::List(source, None);
        for column in [true, false] {
            let cover = if column { Step::Cover } else { Step::Page };
            for (old, new, same, wanted) in [
                (Page::Home, list(Source::Liked), false, Some(Step::Page)),
                // The history is full.
                (Page::Home, list(Source::Liked), true, Some(Step::Page)),
                (Page::Home, Page::Playing, false, Some(cover)),
                (Page::Lyrics, Page::Search, false, Some(cover)),
                (Page::Playing, Page::Lyrics, true, Some(Step::Words)),
                (Page::Home, list(Source::Played), false, Some(Step::Page)),
                (list(Source::Recent), list(Source::Played), false, Some(Step::Page)),
                // Two views of the same page.
                (list(Source::Recent), list(Source::Played), true, None),
            ] {
                assert_eq!(step(&old, &new, same, column), wanted, "{old:?} to {new:?}");
            }
        }
    }
}
