//! Bars at the foot of the large cover that move with the music, if the user wants them.

use super::{App, motion};
use crate::hearing::{BANDS, Ear, Feel, LOOK};
use eframe::egui::{Color32, Mesh, Painter, Rect, Shape, Ui, emath::GuiRounding, pos2};
use std::time::Duration;

/// On a smaller cover they would hide too much of it.
const LEAST: f32 = 90.0;
/// How much of the cover the loudest one takes, and the shade behind them.
const TALL: f32 = 0.26;
const SHADE: f32 = 0.42;
/// From the sides of the cover to the first and the last one.
const PAD: f32 = 0.05;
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
        let goal = art.and_then(|art| self.covers.accent(art)).map(|accent| accent.map(f32::from));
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
        bars(ui, cover, &pulse.feel, pulse.colour.unwrap_or([255.0; 3]));
        if (audible || seen) && !minimized {
            if focused { ui.ctx().request_repaint() } else { ui.ctx().request_repaint_after(CALM) }
        }
    }
}

/// Straight ones, which stand on the lower edge of the cover.
fn bars(ui: &Ui, cover: Rect, feel: &Feel, colour: [f32; 3]) {
    let [r, g, b] = colour.map(|part| part.round() as u8);
    let colour = Color32::from_rgba_unmultiplied(r, g, b, 230);
    let step = cover.width() * (1.0 - 2.0 * PAD) / BANDS as f32;
    let left = cover.left() + cover.width() * PAD;
    let dot = ui.pixels_per_point();
    // All are equally wide, whatever pixel they begin at.
    let wide = (step * 0.6).round_to_pixels(dot).max(1.0);
    for (i, loud) in feel.bands.iter().enumerate().filter(|(_, loud)| **loud > 0.0) {
        let x = (left + (i as f32 + 0.5) * step - wide / 2.0).round_to_pixels(dot);
        let top = cover.bottom() - cover.height() * TALL * loud;
        let bar = Rect::from_min_max(pos2(x, top), pos2(x + wide, cover.bottom()));
        ui.painter().rect_filled(bar, 0.0, colour);
    }
}

/// So that they can be seen on a white cover too. Stays inside of its round corners.
fn shade(painter: &Painter, cover: Rect, radius: f32, seen: f32) {
    if seen == 0.0 {
        return;
    }
    let tall = cover.height() * SHADE;
    let corner = |up: f32| radius - (radius.powi(2) - (radius - up).max(0.0).powi(2)).max(0.0).sqrt();
    let mut mesh = Mesh::default();
    // The corners need a few steps, above them the colour is all that changes.
    let steps = [1.0, 0.75, 0.5, 0.25].map(|part| tall * part);
    let round = (0..=8).rev().map(|i| radius * i as f32 / 8.0);
    for (row, up) in steps.into_iter().filter(|up| *up > radius).chain(round).enumerate() {
        let (inside, y) = (corner(up), cover.bottom() - up);
        let deep = (1.0 - up / tall).clamp(0.0, 1.0).powf(1.5);
        let ink = Color32::from_black_alpha((150.0 * deep * seen) as u8);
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
