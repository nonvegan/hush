//! The buttons below the preview on the taskbar: like, previous, play or pause, and next. Only on Windows.

use crate::engine::Playing;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Picture {
    Save,
    Saved,
    Previous,
    Play,
    Pause,
    Next,
}

impl Picture {
    /// How far a point is outside of the picture, in pixels. The middle is at 0, `k` is a sixteenth
    /// of the size. Edges that are straight up or across are on whole pixels, as many on each side
    /// of the middle, so that they are sharp and nothing leans to a side.
    fn edge(self, x: f32, y: f32, k: f32) -> f32 {
        let whole = |sixteenths: f32| (sixteenths * k).round().max(1.0);
        // Half the height of everything.
        let tall = whole(5.0);
        match self {
            Self::Save => {
                let ring = (x.hypot(y) - 6.0 * k).abs() - 0.75 * k;
                // Large ones look right without whole pixels.
                let (long, thick) = (whole(3.0), if k < 2.0 { whole(0.75) } else { 0.75 * k });
                let plus = block(x, y, long, thick).min(block(x, y, thick, long));
                ring.min(plus)
            }
            Self::Saved => {
                let check = [[-3.1, 0.3], [-0.9, 2.3], [3.1, -2.3]].map(|point: [f32; 2]| point.map(|v| v * k));
                let line = stretch([x, y], check[0], check[1]).min(stretch([x, y], check[1], check[2]));
                // What the check covers is cut out.
                (x.hypot(y) - 6.75 * k).max(0.85 * k - line)
            }
            Self::Pause => {
                let (gap, bar) = (whole(1.0), whole(3.0));
                block(x.abs() - gap - bar / 2.0, y, bar / 2.0, tall)
            }
            Self::Play => {
                // Its weight is on the left, so its box is a little to the right.
                let wide = tall * 0.95;
                let left = -(wide * 0.84).round();
                arrow(x - left - wide, y, wide, tall, 0.6 * k)
            }
            Self::Next | Self::Previous => {
                let x = if self == Self::Next { x } else { -x };
                let bar = whole(2.0);
                // Both together are as wide as high.
                let wide = tall - bar / 2.0;
                arrow(x + bar / 2.0, y, wide, tall, 0.6 * k).min(block(x - tall + bar / 2.0, y, bar / 2.0, tall))
            }
        }
    }

    /// As RGBA, in one colour on nothing.
    fn rgba(self, size: u32, colour: u8) -> Vec<u8> {
        let k = size as f32 / 16.0;
        let from_middle = |pixel: u32| pixel as f32 + 0.5 - size as f32 / 2.0;
        (0..size * size)
            .flat_map(|at| {
                let edge = self.edge(from_middle(at % size), from_middle(at / size), k);
                [colour, colour, colour, ((0.5 - edge).clamp(0.0, 1.0) * 255.0).round() as u8]
            })
            .collect()
    }
}

/// How far a point is outside of a box around the middle.
fn block(x: f32, y: f32, half_width: f32, half_height: f32) -> f32 {
    let (x, y) = (x.abs() - half_width, y.abs() - half_height);
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0)
}

/// How far a point is from a line between two others.
fn stretch([x, y]: [f32; 2], [ax, ay]: [f32; 2], [bx, by]: [f32; 2]) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let along = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (x - ax - dx * along).hypot(y - ay - dy * along)
}

/// How far a point is outside of a triangle that points right and just fits into the box.
fn arrow(x: f32, y: f32, half_width: f32, half_height: f32, round: f32) -> f32 {
    let (w, h) = (half_width - round, half_height - round);
    let [top, tip, foot] = [[-w, -h], [w, 0.0], [-w, h]];
    let near = stretch([x, y], top, tip).min(stretch([x, y], tip, foot)).min(stretch([x, y], foot, top));
    let inside = x > -w && y.abs() * 2.0 * w < (w - x) * h;
    if inside { -near - round } else { near - round }
}

/// What the buttons show.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Look {
    song: bool,
    can_save: bool,
    saved: bool,
    playing: bool,
    /// The taskbar is light, so that the icons have to be dark.
    light: bool,
}

impl Look {
    fn new(now: &Playing, saved: bool, light: bool) -> Self {
        let track = now.track.as_ref();
        let can_save = track.is_some_and(|t| t.playable);
        Self { song: track.is_some(), can_save, saved: can_save && saved, playing: now.playing, light }
    }

    /// The icon, the words, and whether it can be pressed.
    fn buttons(self) -> [(Picture, &'static str, bool); 4] {
        [
            if self.saved {
                (Picture::Saved, "Remove from Liked Songs", self.can_save)
            } else {
                (Picture::Save, "Save to Liked Songs", self.can_save)
            },
            (Picture::Previous, "Previous", self.song),
            if self.playing { (Picture::Pause, "Pause", self.song) } else { (Picture::Play, "Play", self.song) },
            (Picture::Next, "Next", self.song),
        ]
    }
}

#[cfg(windows)]
pub struct Buttons {
    bar: hush_taskbar::Toolbar,
    shown: Look,
}

#[cfg(windows)]
impl Buttons {
    /// Has to be called on the thread of the window.
    pub fn new(window: &winit::window::Window, bell: &crate::window::Bell, now: &Playing, saved: bool) -> Option<Self> {
        use crate::ui::Do;
        use crate::window::Signal;
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else { return None };
        let shown = Look::new(now, saved, light());
        let bell = bell.clone();
        let pressed = move |place| {
            // In the order of `Look::buttons`.
            if let Some(what) = [Do::Save, Do::Previous, Do::Toggle, Do::Next].get(place) {
                bell.ring(Signal::Do(*what));
            }
        };
        let bar = with(shown, |buttons| hush_taskbar::Toolbar::new(handle.hwnd.get(), buttons, pressed))?;
        Some(Self { bar, shown })
    }

    /// Changes what is new.
    pub fn tell(&mut self, now: &Playing, saved: bool) {
        let light = if self.bar.changed() { light() } else { self.shown.light };
        let look = Look::new(now, saved, light);
        if std::mem::replace(&mut self.shown, look) != look {
            with(look, |buttons| self.bar.set(buttons));
        }
    }
}

#[cfg(windows)]
fn with<T>(look: Look, then: impl FnOnce(&[hush_taskbar::Button<'_>]) -> T) -> T {
    let (size, colour) = (hush_taskbar::size(), if look.light { 0 } else { 255 });
    let all = look.buttons().map(|(picture, tip, enabled)| (picture.rgba(size, colour), tip, enabled));
    then(&all.each_ref().map(|(picture, tip, enabled)| hush_taskbar::Button { tip, enabled: *enabled, picture }))
}

/// Whether the taskbar is light, which is a setting apart from the one for programs.
#[cfg(windows)]
fn light() -> bool {
    windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|key| key.get_u32("SystemUsesLightTheme"))
        .is_ok_and(|light| light != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Track;

    const ALL: [Picture; 6] =
        [Picture::Save, Picture::Saved, Picture::Previous, Picture::Play, Picture::Pause, Picture::Next];
    /// What Windows asks for from 100 % to 300 %.
    const SIZES: [u32; 7] = [16, 20, 24, 28, 32, 40, 48];

    /// The columns or rows that have anything in them, as the empty space before and after.
    fn space(alpha: &[u8], size: usize, across: bool) -> (usize, usize) {
        let filled = |at: usize| (0..size).any(|i| alpha[if across { i * size + at } else { at * size + i }] > 24);
        ((0..size).position(filled).unwrap(), (0..size).rev().position(filled).unwrap())
    }

    #[test]
    fn every_icon_is_in_the_middle() {
        for size in SIZES {
            for picture in ALL {
                let alpha: Vec<u8> = picture.rgba(size, 255).as_chunks::<4>().0.iter().map(|p| p[3]).collect();
                let size = size as usize;
                let (above, below) = space(&alpha, size, false);
                assert_eq!(above, below, "{picture:?} at {size}, up and down");
                let (left, right) = space(&alpha, size, true);
                if picture == Picture::Play {
                    // Its box is right of the middle and its weight left of it, both only a little.
                    assert!(left >= right && left - right <= size / 6, "{left} and {right} at {size}");
                    let all: f32 = alpha.iter().map(|a| f32::from(*a)).sum();
                    let sum: f32 = alpha.iter().enumerate().map(|(i, a)| (i % size) as f32 * f32::from(*a)).sum();
                    let off = (sum / all + 0.5) / size as f32 - 0.5;
                    assert!(off.abs() < 0.055, "{off} at {size}");
                } else {
                    assert_eq!(left, right, "{picture:?} at {size}, left and right");
                }
                assert!(left > 0 && right > 0 && above > 0, "{picture:?} at {size} touches the edge");
            }
        }
    }

    #[test]
    fn previous_mirrors_next() {
        for size in SIZES {
            let rows = |picture: Picture| picture.rgba(size, 0).as_chunks::<4>().0.to_vec();
            let (next, previous) = (rows(Picture::Next), rows(Picture::Previous));
            for (a, b) in next.chunks(size as usize).zip(previous.chunks(size as usize)) {
                assert!(a.iter().eq(b.iter().rev()));
            }
        }
    }

    #[test]
    fn the_buttons_follow_the_song() {
        let mut now = Playing::default();
        assert!(Look::new(&now, false, false).buttons().iter().all(|(_, _, enabled)| !enabled));
        now.track = Some(Track { uri: "a".into(), playable: true, ..Track::missing() });
        now.set_playing(true);
        let words = |look: Look| look.buttons().map(|(_, words, _)| words);
        assert_eq!(words(Look::new(&now, false, false)), ["Save to Liked Songs", "Previous", "Pause", "Next"]);
        now.set_playing(false);
        assert_eq!(words(Look::new(&now, true, false)), ["Remove from Liked Songs", "Previous", "Play", "Next"]);
        // A file of the user's own can't be liked.
        now.track = Some(Track { playable: false, ..Track::missing() });
        assert_eq!(Look::new(&now, true, false).buttons().map(|(_, _, enabled)| enabled), [false, true, true, true]);
    }

    /// Draws all of them for a look at them: `HUSH_ICONS=file.png cargo test --features mock icons_to_look_at`.
    #[test]
    fn icons_to_look_at() {
        let Ok(path) = std::env::var("HUSH_ICONS") else { return };
        let (cell, zoom) = (48, 5);
        let (width, height) = (cell * zoom * ALL.len(), cell * zoom * 4);
        let mut out = vec![0x2b_u8; width * height * 3];
        for (row, (size, colour)) in [(16, 255), (20, 255), (32, 255), (16, 0)].into_iter().enumerate() {
            for (column, picture) in ALL.into_iter().enumerate() {
                let rgba = picture.rgba(size, colour);
                let scale = cell * zoom / size as usize;
                let free = (cell * zoom - scale * size as usize) / 2;
                for y in 0..cell * zoom {
                    for x in 0..cell * zoom {
                        let ground = if colour == 0 { 0xe8 } else { 0x2b };
                        let inside = |v: usize| v.checked_sub(free).map(|v| v / scale).filter(|v| *v < size as usize);
                        let alpha = match (inside(x), inside(y)) {
                            (Some(x), Some(y)) => f32::from(rgba[(y * size as usize + x) * 4 + 3]) / 255.0,
                            _ => 0.0,
                        };
                        let shade = (ground as f32 + (f32::from(colour) - ground as f32) * alpha) as u8;
                        let at = ((row * cell * zoom + y) * width + column * cell * zoom + x) * 3;
                        out[at..at + 3].fill(shade);
                    }
                }
            }
        }
        let mut file = png::Encoder::new(std::fs::File::create(path).unwrap(), width as u32, height as u32);
        file.set_color(png::ColorType::Rgb);
        file.write_header().unwrap().write_image_data(&out).unwrap();
    }
}
