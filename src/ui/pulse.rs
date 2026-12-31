//! Bars at the foot of the large cover that move with the music, if the user wants them.

use super::{App, motion};
use crate::hearing::{BANDS, Ear, Feel, LOOK};
use crate::theme::Look;
use eframe::egui::{self, Color32, Mesh, Painter, Rect, Shape, Ui, emath::GuiRounding, pos2};
use std::time::Duration;

/// On a smaller cover they would hide too much of it.
const LEAST: f32 = 90.0;
/// How much of the cover the loudest one takes.
const TALL: f32 = 0.26;
/// The shade behind them: how dark it is at the foot, and how much of the cover it takes.
const DARK: f32 = 0.59;
const SHADE: f32 = 0.42;
/// How much of its room each one takes.
const WIDE: f32 = 0.6;
/// They are like frosted glass: how much of their own colour they have at the top and at the foot. The rest is
/// the blurred cover.
const TINT: [f32; 2] = [0.68, 0.28];
/// The light around them: how strong it is beside them, and how far it reaches, in gaps between two of them.
const GLOW: f32 = 0.24;
const REACH: f32 = 0.36;
/// Enough steps from top to bottom for the blurred cover.
const ROWS: u32 = 16;
/// While another window is used, this is enough.
const CALM: Duration = Duration::from_millis(33);

#[derive(Default)]
pub(crate) struct Pulse {
    pub ear: Ear,
    pub feel: Feel,
    /// How much of the shade can be seen.
    shade: f32,
    /// The colour of the bars, which comes from the cover.
    pub colour: Option<[f32; 3]>,
}

impl App {
    /// Music that needs no sound card, for tests and pictures.
    #[cfg(any(test, feature = "mock"))]
    pub fn make_up_music(&mut self) {
        self.pulse.ear.made_up = true;
    }

    /// For pictures, as if it was turned on in the settings.
    #[cfg(feature = "mock")]
    pub fn show_bars(&mut self) {
        self.config.cover_bars = true;
    }

    /// Whether there is something to hear: only what this computer plays.
    fn audible(&self) -> bool {
        #[cfg(any(test, feature = "mock"))]
        if self.pulse.ear.made_up {
            return self.now.playing;
        }
        self.now.playing && self.now.local
    }

    /// Draws them on a cover with round corners. Without anything to hear they sink and are gone.
    pub(super) fn pulse(&mut self, ui: &Ui, cover: Rect, radius: f32) {
        if !self.config.cover_bars || cover.width() < LEAST || motion::still(ui) {
            return;
        }
        let audible = self.audible();
        let (time, dt, focused, minimized) =
            ui.input(|i| (i.time, i.stable_dt.clamp(0.0, 0.1), i.focused, i.viewport().minimized == Some(true)));
        let art = self.now.track.as_ref().and_then(|track| track.cover.as_ref());
        let look = art.and_then(|art| self.covers.look(art));
        let goal = look.map(|look| look.accent.map(f32::from));
        let pulse = &mut self.pulse;
        pulse.colour = match (pulse.colour, goal) {
            (Some(now), Some(goal)) => Some(motion::fade(ui, now, goal)),
            // While the next cover loads, the last colour stays.
            (now, goal) => goal.or(now),
        };
        let samples = if audible {
            let engine = &self.engine;
            pulse.ear.listen(|| engine.player_process());
            pulse.ear.latest(time)
        } else {
            [0.0; LOOK]
        };
        pulse.feel.follow(&samples, dt);
        let seen = pulse.feel.bands.iter().any(|loud| *loud > 0.0);
        pulse.shade = motion::nearer(ui, pulse.shade, if seen { 1.0 } else { 0.0 }, motion::SLOW);
        shade(ui.painter(), cover, radius, pulse.shade);
        glow(ui, cover, radius, pulse);
        bars(ui, cover, radius, pulse, look);
        if (audible || seen) && !minimized {
            if focused { ui.ctx().request_repaint() } else { ui.ctx().request_repaint_after(CALM) }
        }
    }
}

/// How far the round corners reach in, this far from the edge.
fn corner(radius: f32, from: f32) -> f32 {
    radius - (radius.powi(2) - (radius - from).max(0.0).powi(2)).max(0.0).sqrt()
}

/// Where the cover ends at the bottom, which is higher up in a round corner.
fn floor(cover: Rect, radius: f32, x: f32) -> f32 {
    cover.bottom() - corner(radius, (x - cover.left()).min(cover.right() - x).max(0.0))
}

/// The sides of one of them. The first and the last touch the sides of the cover.
fn sides(cover: Rect, i: usize, dot: f32) -> (f32, f32) {
    // All are equally wide, whatever pixel they begin at.
    let wide = (cover.width() / BANDS as f32 * WIDE * dot).floor().max(1.0) / dot;
    let left = cover.left() + (cover.width() - wide) * i as f32 / (BANDS - 1) as f32;
    let left = left.round_to_pixels(dot);
    (left, left + wide)
}

/// Straight ones, which stand on the lower edge of the cover and stay inside of its round corners.
fn bars(ui: &Ui, cover: Rect, radius: f32, pulse: &Pulse, look: Option<&Look>) {
    let (shade, colour) = (pulse.shade, pulse.colour.unwrap_or([255.0; 3]));
    let dot = ui.pixels_per_point();
    // `down` is how far down the bar it is, from 0 to 1.
    let ink = |x: f32, y: f32, down: f32| {
        let at = (pos2(x, y) - cover.min) / cover.size();
        let tint = egui::lerp(TINT[0]..=TINT[1], down);
        match look.map(|look| look.blurred(at.x, at.y)) {
            Some(behind) => {
                let lit = 1.0 - dark(1.0 - at.y) * shade;
                let [r, g, b] = std::array::from_fn(|i| egui::lerp(behind[i] * lit..=colour[i], tint).round() as u8);
                Color32::from_rgb(r, g, b)
            }
            None => {
                let [r, g, b] = colour.map(|part| part.round() as u8);
                Color32::from_rgba_unmultiplied(r, g, b, (tint * 255.0) as u8)
            }
        }
    };
    let mut mesh = Mesh::default();
    for (i, loud) in pulse.feel.bands.iter().enumerate().filter(|(_, loud)| **loud > 0.0) {
        let (left, right) = sides(cover, i, dot);
        let top = cover.bottom() - cover.height() * TALL * loud;
        // A corner needs more columns.
        let round = left < cover.left() + radius || right > cover.right() - radius;
        let columns = if round { 8 } else { 2 };
        for column in 0..=columns {
            let x = egui::lerp(left..=right, column as f32 / columns as f32);
            let floor = floor(cover, radius, x);
            let top = top.min(floor);
            let first = mesh.vertices.len() as u32;
            // Its upper edge is soft, so that it moves by less than a pixel.
            mesh.colored_vertex(pos2(x, top - 0.5 / dot), Color32::TRANSPARENT);
            for row in 0..=ROWS {
                let down = row as f32 / ROWS as f32;
                let y = egui::lerp((top + 0.5 / dot).min(floor)..=floor, down);
                mesh.colored_vertex(pos2(x, y), ink(x, y, down));
            }
            if column > 0 {
                let before = first - ROWS - 2;
                for row in 0..=ROWS {
                    mesh.add_triangle(before + row, before + row + 1, first + row);
                    mesh.add_triangle(before + row + 1, first + row, first + row + 1);
                }
            }
        }
    }
    ui.painter().add(Shape::mesh(mesh));
}

/// A soft light around the bars, which fades like a Gaussian blur of them would.
fn glow(ui: &Ui, cover: Rect, radius: f32, pulse: &Pulse) {
    let dot = ui.pixels_per_point();
    let [r, g, b] = pulse.colour.unwrap_or([255.0; 3]).map(|part| part.round() as u8);
    let sigma = cover.width() / BANDS as f32 * (1.0 - WIDE) * REACH;
    // From three sigmas away to the bar itself.
    let steps = [3.0, 2.25, 1.5, 1.0, 0.5, 0.0];
    let mut mesh = Mesh::default();
    for (i, loud) in pulse.feel.bands.iter().enumerate().filter(|(_, loud)| **loud > 0.0) {
        let (left, right) = sides(cover, i, dot);
        let top = cover.bottom() - cover.height() * TALL * loud;
        let across = steps.map(|far| (left - far * sigma, far)).into_iter();
        let across: Vec<_> = across.chain(steps.map(|far| (right + far * sigma, far)).into_iter().rev()).collect();
        let down = steps.map(|far| (top - far * sigma, far)).into_iter().chain([(cover.bottom(), 0.0)]);
        // Hardly there above a bar that is hardly there.
        let strong = GLOW * (cover.height() * TALL * loud / sigma).min(1.0);
        let first = mesh.vertices.len() as u32;
        let wide = across.len() as u32;
        for (row, (y, above)) in (0_u32..).zip(down) {
            for (column, (x, beside)) in (0_u32..).zip(&across) {
                let floor = floor(cover, radius, *x);
                let far = above * above + beside * beside;
                // Nothing at all where it ends.
                let seen = if far >= 9.0 { 0.0 } else { strong * (-0.5 * far).exp() };
                let ink = Color32::from_rgba_unmultiplied(r, g, b, (seen * 255.0) as u8);
                mesh.colored_vertex(pos2(*x, y.min(floor)), ink);
                if row > 0 && column > 0 {
                    let at = first + row * wide + column;
                    mesh.add_triangle(at - wide - 1, at - wide, at - 1);
                    mesh.add_triangle(at - wide, at - 1, at);
                }
            }
        }
    }
    ui.painter().with_clip_rect(cover.intersect(ui.clip_rect())).add(Shape::mesh(mesh));
}

/// How dark the shade is, this far up the cover.
fn dark(up: f32) -> f32 {
    DARK * (1.0 - up / SHADE).clamp(0.0, 1.0).powf(1.5)
}

/// So that they can be seen on a white cover too. Stays inside of its round corners.
fn shade(painter: &Painter, cover: Rect, radius: f32, seen: f32) {
    if seen == 0.0 {
        return;
    }
    let tall = cover.height() * SHADE;
    let mut mesh = Mesh::default();
    // The corners need a few steps, above them the colour is all that changes.
    let steps = [1.0, 0.75, 0.5, 0.25].map(|part| tall * part);
    let round = (0..=8).rev().map(|i| radius * i as f32 / 8.0);
    for (row, up) in steps.into_iter().filter(|up| *up > radius).chain(round).enumerate() {
        let (inside, y) = (corner(radius, up), cover.bottom() - up);
        let ink = Color32::from_black_alpha((255.0 * dark(up / cover.height()) * seen) as u8);
        mesh.colored_vertex(pos2(cover.left() + inside, y), ink);
        mesh.colored_vertex(pos2(cover.right() - inside, y), ink);
        if row > 0 {
            let at = 2 * row as u32;
            mesh.add_triangle(at - 2, at - 1, at);
            mesh.add_triangle(at - 1, at, at + 1);
        }
    }
    painter.add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::vec2;

    #[test]
    fn the_bars_fill_the_cover_from_side_to_side() {
        for (width, dot) in [(90.0, 1.0), (300.0, 2.0), (999.0, 1.0), (640.0, 1.25)] {
            let cover = Rect::from_min_size(pos2(8.0, 0.0), vec2(width, width));
            let all: Vec<_> = (0..BANDS).map(|i| sides(cover, i, dot)).collect();
            assert!((all[0].0 - cover.left()).abs() < 0.01 && (all[BANDS - 1].1 - cover.right()).abs() < 0.01);
            assert!(all.windows(2).all(|two| two[0].1 < two[1].0), "they touch at {width}");
        }
    }
}
