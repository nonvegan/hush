//! Turns the steps of a mouse wheel into one smooth movement: it starts and ends gently, and steps
//! that follow each other join into one. egui's own way begins with a jump.

use super::motion;
use eframe::egui::{Context, Event, MouseWheelUnit};

/// Points for one step, as in browsers.
const STEP: f32 = 100.0;
/// How quickly it gets there. With this it is over after about a quarter of a second.
const PACE: f32 = 24.0;
/// Points that count as one step, from devices that tell those.
const FINE: f32 = 40.0;

#[derive(Default)]
pub(crate) struct Wheel {
    /// Points that are still to go, and points per second.
    left: f32,
    speed: f32,
    /// Steps in this frame, for what isn't scrolled but turned.
    pub steps: f32,
    /// What the settings of Windows make of one step.
    step: Option<f32>,
}

impl Wheel {
    /// Leaves the movement of this frame where egui's lists look for it.
    pub fn turn(&mut self, ctx: &Context) {
        let (mut coarse, mut fine, mut points) = (0.0, 0.0, 0.0);
        ctx.input(|i| {
            for event in &i.events {
                let Event::MouseWheel { unit, delta, modifiers, .. } = event else { continue };
                match unit {
                    _ if modifiers.command || modifiers.shift => {}
                    MouseWheelUnit::Line if delta.y.fract() == 0.0 => coarse += delta.y,
                    // From a touchpad, which is smooth by itself.
                    MouseWheelUnit::Line => fine += delta.y,
                    MouseWheelUnit::Point => points += delta.y,
                    MouseWheelUnit::Page => {}
                }
            }
        });
        self.steps = coarse + fine + points / FINE;
        if coarse + fine == 0.0 && self.left == 0.0 {
            return;
        }
        let step = *self.step.get_or_insert_with(|| STEP * lines() / 3.0);
        let mut by = fine * step;
        if coarse != 0.0 && self.left == 0.0 && motion::unwanted() {
            by += coarse * step;
        } else {
            self.push(coarse * step);
            by += self.go(ctx.input(|i| i.stable_dt).min(0.05));
        }
        ctx.input_mut(|i| i.smooth_scroll_delta.y += by);
        if self.left != 0.0 {
            ctx.request_repaint();
        }
    }

    fn push(&mut self, by: f32) {
        // The other way counts at once.
        if by * self.left < 0.0 {
            (self.left, self.speed) = (0.0, 0.0);
        }
        self.left += by;
    }

    /// How far it moves in this time. A spring that doesn't swing, so the frame rate makes no
    /// difference.
    fn go(&mut self, time: f32) -> f32 {
        let fade = (-PACE * time).exp();
        let pull = (PACE * self.left - self.speed) * time;
        let left = (self.left + pull) * fade;
        let speed = (self.speed + PACE * pull) * fade;
        // Once it would pass the end, or is too close to see.
        if left * self.left <= 0.0 || left.abs() < 0.3 {
            self.speed = 0.0;
            return std::mem::take(&mut self.left);
        }
        let moved = self.left - left;
        (self.left, self.speed) = (left, speed);
        moved
    }
}

/// How many lines of text one step is, which people set for their mouse. 3 unless changed.
fn lines() -> f32 {
    #[cfg(windows)]
    if let Ok(lines) =
        windows_registry::CURRENT_USER.open(r"Control Panel\Desktop").and_then(|k| k.get_string("WheelScrollLines"))
    {
        // A whole page at a time is a number beyond all others.
        return lines.trim().parse().map_or(3.0, |lines: f32| if lines > 100.0 { 9.0 } else { lines.clamp(1.0, 20.0) });
    }
    3.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The movement of each frame until it stands still.
    fn roll(wheel: &mut Wheel, rate: f32) -> Vec<f32> {
        let mut out = Vec::new();
        while wheel.left != 0.0 {
            out.push(wheel.go(1.0 / rate));
        }
        out
    }

    #[test]
    fn a_step_starts_and_ends_gently_at_any_frame_rate() {
        for rate in [30.0, 60.0, 144.0, 240.0] {
            let mut wheel = Wheel::default();
            wheel.push(-100.0);
            let moves = roll(&mut wheel, rate);
            assert!((moves.iter().sum::<f32>() + 100.0).abs() < 0.01);
            assert!(moves.iter().all(|by| *by < 0.0), "never back: {moves:?}");
            let seconds = moves.len() as f32 / rate;
            assert!((0.2..0.42).contains(&seconds), "{seconds} s at {rate}");
            if rate >= 60.0 {
                let fastest = moves.iter().copied().fold(0.0, f32::min);
                assert!(moves[0] > fastest * 0.7 && moves[moves.len() - 1] > fastest * 0.2, "{moves:?}");
            }
        }
    }

    #[test]
    fn steps_join_and_the_other_way_counts_at_once() {
        let mut wheel = Wheel::default();
        wheel.push(-100.0);
        let mut moved: f32 = (0..5).map(|_| wheel.go(1.0 / 60.0)).sum();
        let before = wheel.speed;
        wheel.push(-100.0);
        assert_eq!(wheel.speed, before);
        moved += roll(&mut wheel, 60.0).iter().sum::<f32>();
        assert!((moved + 200.0).abs() < 0.01);

        wheel.push(-300.0);
        wheel.go(1.0 / 60.0);
        wheel.push(100.0);
        assert!(wheel.go(1.0 / 60.0) > 0.0);
    }
}
