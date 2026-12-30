//! What the music sounds like right now, for the bars on the cover. The sound itself stays in memory, a
//! tenth of a second of it, and only while they are shown.

use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Samples a second.
pub const RATE: u32 = 44_100;
/// How many samples one look at the sound takes, a power of two.
pub const LOOK: usize = 2048;
const KEPT: usize = 2 * LOOK;
/// Nobody asked for this long, so nobody looks any more.
const FORGOTTEN: Duration = Duration::from_secs(1);
/// Without anything new for this long it is quiet.
const QUIET: Duration = Duration::from_millis(150);
/// Until the next try after a failure, and until the player is looked for again.
const PAUSE: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Inner {
    samples: VecDeque<f32>,
    asked: Option<Instant>,
    arrived: Option<Instant>,
    looked: Option<Instant>,
    /// Whose sound is being heard.
    process: Option<u32>,
    running: bool,
    failed: bool,
}

/// Listens to the player on this computer while somebody asks what it hears.
#[derive(Clone, Default)]
pub struct Ear {
    inner: Arc<Mutex<Inner>>,
    #[cfg(any(test, feature = "mock"))]
    pub made_up: bool,
}

impl Ear {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Goes on listening for a moment. To be called for every picture.
    pub fn listen(&self, player: impl FnOnce() -> Option<u32>) {
        let now = Instant::now();
        let mut inner = self.lock();
        inner.asked = Some(now);
        if inner.looked.is_some_and(|at| now - at < PAUSE) {
            return;
        }
        inner.looked = Some(now);
        // A thread that hears another player than this one ends by itself.
        inner.process = player();
        if let Some(process) = inner.process.filter(|_| !inner.running) {
            inner.running = true;
            let ear = self.clone();
            drop(inner);
            std::thread::spawn(move || {
                let failed = ear.hear(process);
                let mut inner = ear.lock();
                // Nothing of the sound outlives the picture.
                *inner = Inner {
                    failed,
                    process: inner.process,
                    asked: inner.asked,
                    looked: inner.looked,
                    ..Inner::default()
                };
            });
        }
    }

    #[cfg(windows)]
    fn hear(&self, process: u32) -> bool {
        let wanted = || {
            let inner = self.lock();
            inner.process == Some(process) && inner.asked.is_some_and(|at| at.elapsed() < FORGOTTEN)
        };
        hush_taskbar::capture::hear(process, wanted, |frames| self.take(frames)).is_err()
    }

    #[cfg(not(windows))]
    fn hear(&self, _: u32) -> bool {
        let _ = (FORGOTTEN, Self::take);
        true
    }

    fn take(&self, frames: &[[i16; 2]]) {
        let mut inner = self.lock();
        inner.arrived = Some(Instant::now());
        let extra = (inner.samples.len() + frames.len()).saturating_sub(KEPT).min(inner.samples.len());
        inner.samples.drain(..extra);
        let new = &frames[frames.len().saturating_sub(KEPT)..];
        inner.samples.extend(new.iter().map(|[l, r]| (f32::from(*l) + f32::from(*r)) / 65_536.0));
    }

    #[cfg(test)]
    pub fn asked(&self) -> bool {
        self.lock().asked.is_some()
    }

    /// Whether this system doesn't let Hush hear the player.
    pub fn deaf(&self) -> bool {
        self.lock().failed
    }

    /// The latest sound, or silence. The time only matters for sound that is made up.
    pub fn latest(&self, time: f64) -> [f32; LOOK] {
        #[cfg(any(test, feature = "mock"))]
        if self.made_up {
            return std::array::from_fn(|i| made_up(time - f64::from((LOOK - i) as u32) / f64::from(RATE)));
        }
        let _ = time;
        let mut out = [0.0; LOOK];
        let inner = self.lock();
        if inner.arrived.is_some_and(|at| at.elapsed() < QUIET) {
            for (to, from) in out.iter_mut().rev().zip(inner.samples.iter().rev()) {
                *to = *from;
            }
        }
        out
    }
}

/// A drum twice a second, a bass, four notes and some hiss.
#[cfg(any(test, feature = "mock"))]
pub fn made_up(time: f64) -> f32 {
    let wave = |hertz: f64| (time * hertz * std::f64::consts::TAU).sin();
    let since = |every: f64, begin: f64| (time - begin).rem_euclid(every);
    let drum = wave(56.0) * (-9.0 * since(0.5, 0.0)).exp();
    let bass = wave([98.0, 110.0, 82.4, 73.4][(time / 2.0).rem_euclid(4.0) as usize]) * 0.35;
    let notes = [440.0, 554.4, 659.3, 830.6, 1108.7, 1318.5];
    let note = notes[(time * 4.0).rem_euclid(6.0) as usize];
    let tune = (wave(note) + 0.4 * wave(2.0 * note) + 0.2 * wave(3.0 * note)) * (-5.0 * since(0.25, 0.0)).exp() * 0.3;
    let hiss = ((time * 91_733.7).sin() * 43_758.5).fract() * (-30.0 * since(0.25, 0.125)).exp() * 0.25;
    ((drum * 0.8 + bass + tune + hiss) * 0.4) as f32
}

pub const BANDS: usize = 32;
/// From the lowest band to the highest.
const LOWEST: f32 = 40.0;
const HIGHEST: f32 = 13_000.0;
/// What is this much quieter than the loudest isn't drawn, in decibels.
const RANGE: f32 = 42.0;
/// Below this it is silence, and not a quiet song.
const FLOOR: f32 = 2e-4;

/// How loud each band is, from 0 to 1, however loud the music is.
#[derive(Clone, Debug)]
pub struct Feel {
    /// From low to high.
    pub bands: [f32; BANDS],
    /// The loudest of the last seconds.
    loudest: f32,
}

impl Default for Feel {
    fn default() -> Self {
        Self { bands: [0.0; BANDS], loudest: FLOOR }
    }
}

impl Feel {
    /// Follows the sound for `dt` seconds.
    pub fn follow(&mut self, samples: &[f32; LOOK], dt: f32) {
        let strengths = strengths(samples);
        let loudest = strengths.iter().copied().fold(0.0, f32::max);
        // Goes up at once and comes down slowly, so that quiet parts of a song stay quiet.
        self.loudest = (self.loudest * (-dt / 8.0).exp()).max(loudest).max(FLOOR);
        for (now, strength) in self.bands.iter_mut().zip(strengths) {
            let goal = (1.0 + 20.0 * (strength / self.loudest).max(1e-6).log10() / RANGE).clamp(0.0, 1.0);
            let goal = goal.powf(1.6);
            let pace = if goal > *now { 45.0 } else { 7.0 };
            *now += (goal - *now) * (1.0 - (-pace * dt).exp());
            // Or it would never quite be gone.
            if goal == 0.0 && *now < 0.004 {
                *now = 0.0;
            }
        }
    }
}

/// How strong each band is. High notes are weaker in nearly all music, so they count for more.
fn strengths(samples: &[f32; LOOK]) -> [f32; BANDS] {
    let mut parts: Vec<[f32; 2]> = samples
        .iter()
        .enumerate()
        .map(|(i, sample)| [sample * (0.5 - 0.5 * (TAU * i as f32 / LOOK as f32).cos()), 0.0])
        .collect();
    transform(&mut parts);
    let strength = |bin: usize| (parts[bin][0].powi(2) + parts[bin][1].powi(2)).sqrt() * 4.0 / LOOK as f32;
    let bin = |hertz: f32| hertz * LOOK as f32 / RATE as f32;
    let edge = |i: usize| LOWEST * (HIGHEST / LOWEST).powf(i as f32 / BANDS as f32);
    std::array::from_fn(|i| {
        let (from, to) = (bin(edge(i)), bin(edge(i + 1)));
        let (first, last) = (from.ceil() as usize, to.floor() as usize);
        let found = match first <= last {
            true => (first..=last).map(strength).fold(0.0, f32::max),
            // Low bands are narrower than what can be told apart.
            false => {
                let at = (from + to) / 2.0;
                let below = at.floor();
                strength(below as usize) * (1.0 - (at - below)) + strength(below as usize + 1) * (at - below)
            }
        };
        found * (edge(i) / 200.0).max(0.5).powf(0.45)
    })
}

/// The Fourier transform of a power of two numbers, in place.
fn transform(x: &mut [[f32; 2]]) {
    let n = x.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            x.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        let turn: Vec<(f32, f32)> = (0..size / 2).map(|k| (-2.0 * PI * k as f32 / size as f32).sin_cos()).collect();
        for part in x.chunks_exact_mut(size) {
            let (a, b) = part.split_at_mut(size / 2);
            for ((a, b), (sin, cos)) in a.iter_mut().zip(b).zip(&turn) {
                let t = [b[0] * cos - b[1] * sin, b[0] * sin + b[1] * cos];
                *b = [a[0] - t[0], a[1] - t[1]];
                *a = [a[0] + t[0], a[1] + t[1]];
            }
        }
        size *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    fn feel(seconds: f64, sound: impl Fn(f64) -> f32) -> Feel {
        let mut feel = Feel::default();
        for frame in 0..(seconds * 60.0) as usize {
            let end = frame as f64 / 60.0 + 1.0;
            let samples = std::array::from_fn(|i| sound(end - (LOOK - i) as f64 / f64::from(RATE)));
            feel.follow(&samples, DT);
            for part in &feel.bands {
                assert!((0.0..=1.0).contains(part), "{part}");
            }
        }
        feel
    }

    fn tone(hertz: f64, loud: f64) -> impl Fn(f64) -> f32 {
        move |time| ((time * hertz * std::f64::consts::TAU).sin() * loud) as f32
    }

    #[test]
    fn a_tone_is_strongest_where_it_belongs() {
        for hertz in [60.0f32, 220.0, 1000.0, 4000.0, 9000.0] {
            let feel = feel(1.0, tone(f64::from(hertz), 0.3));
            let strongest = (0..BANDS).max_by(|a, b| feel.bands[*a].total_cmp(&feel.bands[*b])).unwrap();
            let wanted = (hertz / LOWEST).log(HIGHEST / LOWEST) * BANDS as f32;
            assert!((strongest as f32 + 0.5 - wanted).abs() < 2.0, "{hertz} Hz is in band {strongest}, not {wanted}");
            assert!(feel.bands[strongest] > 0.9);
        }
    }

    #[test]
    fn the_picture_is_the_same_at_any_volume_and_still_in_silence() {
        let at = |volume: f32| feel(3.0, move |time| made_up(time) * volume);
        let (loud, quiet) = (at(1.0), at(0.05));
        for (a, b) in loud.bands.iter().zip(quiet.bands) {
            assert!((a - b).abs() < 0.05, "{a} and {b}");
        }
        // What a sound card adds by itself is no music.
        let silence = feel(3.0, |time| made_up(time) * 1e-5);
        assert_eq!(silence.bands, [0.0; BANDS]);
    }

    #[test]
    fn the_bands_sink_when_the_music_stops() {
        let mut feel = feel(1.0, made_up);
        let loud = |feel: &Feel| feel.bands.iter().filter(|band| **band > 0.2).count();
        assert!(loud(&feel) > 3);
        feel.follow(&[0.0; LOOK], DT);
        assert!(loud(&feel) > 3, "not all at once");
        for _ in 0..120 {
            feel.follow(&[0.0; LOOK], DT);
        }
        assert_eq!(feel.bands, [0.0; BANDS]);
    }

    #[test]
    fn only_the_last_moment_is_kept_and_it_becomes_quiet_by_itself() {
        let ear = Ear::default();
        for _ in 0..100 {
            ear.take(&[[16_384, 16_384]; 441]);
        }
        ear.take(&[[-16_384, -16_384]; 10_000]);
        assert_eq!(ear.lock().samples.len(), KEPT);
        assert!(ear.latest(0.0).iter().all(|sample| *sample == -0.5));
        std::thread::sleep(QUIET + Duration::from_millis(20));
        assert!(ear.latest(0.0).iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn without_a_player_nobody_listens() {
        let ear = Ear::default();
        ear.listen(|| None);
        assert!(!ear.lock().running && !ear.deaf());
        // Not looked for with every picture.
        ear.listen(|| panic!("asked again"));
    }
}
