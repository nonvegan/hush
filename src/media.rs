//! The media keys, and the song in the system's own media controls. Only on Windows so far.
//!
//! Windows gives the keys to the program that played last, so it has to know what plays here.

use crate::engine::Playing;
use crate::model::Text;
use std::time::{Duration, Instant};

/// Milliseconds by which the position may differ from what the system works out by itself.
const DRIFT: u64 = 1500;

/// What the system was told last.
#[derive(Default)]
struct Told {
    song: Option<Text>,
    playing: bool,
    ms: u64,
    at: Option<Instant>,
}

/// What it has to be told now.
#[derive(Clone, Copy, Debug, PartialEq)]
struct News {
    song: bool,
    state: bool,
}

impl Told {
    fn news(&mut self, now: &Playing, clock: Instant) -> News {
        let song = now.track.as_ref().map(|t| &t.uri);
        let ms = now.position();
        let since = self.at.filter(|_| self.playing).map_or(Duration::ZERO, |at| clock.duration_since(at));
        let moved = ms.abs_diff(self.ms + since.as_millis() as u64) > DRIFT;
        let news = News { song: song != self.song.as_ref(), state: now.playing != self.playing || moved };
        if news.song || news.state {
            *self = Self { song: song.cloned(), playing: now.playing, ms, at: Some(clock) };
        }
        news
    }
}

#[cfg(windows)]
pub struct Media {
    controls: souvlaki::MediaControls,
    told: Told,
}

#[cfg(windows)]
impl Media {
    /// Has to be called on the thread of the window.
    pub fn new(window: &winit::window::Window, bell: &crate::window::Bell) -> Option<Self> {
        use crate::ui::Do;
        use crate::window::Signal;
        use souvlaki::{MediaControlEvent as Event, MediaControls, PlatformConfig};
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

        let RawWindowHandle::Win32(handle) = window.window_handle().ok()?.as_raw() else { return None };
        let hwnd = Some(handle.hwnd.get() as *mut std::ffi::c_void);
        let mut controls = MediaControls::new(PlatformConfig { display_name: "Hush", dbus_name: "hush", hwnd }).ok()?;
        let tell = bell.clone();
        controls
            .attach(move |event| {
                tell.ring(match event {
                    Event::Play => Signal::Play(true),
                    Event::Pause | Event::Stop => Signal::Play(false),
                    Event::Toggle => Signal::Do(Do::Toggle),
                    Event::Next => Signal::Do(Do::Next),
                    Event::Previous => Signal::Do(Do::Previous),
                    Event::SetPosition(to) => Signal::Do(Do::Seek(to.0.as_millis() as u64)),
                    _ => return,
                });
            })
            .ok()?;
        Some(Self { controls, told: Told::default() })
    }

    /// Tells the system what plays, if that is new. The cover stays out of it, because Windows would
    /// load it by itself.
    pub fn tell(&mut self, now: &Playing) {
        use souvlaki::{MediaMetadata, MediaPlayback, MediaPosition};
        let news = self.told.news(now, Instant::now());
        if news.song {
            let track = now.track.as_ref();
            let _ = self.controls.set_metadata(MediaMetadata {
                title: Some(track.map_or("", |t| &t.name)),
                artist: Some(track.map_or("", |t| &t.by)),
                album: Some(track.and_then(|t| t.album.as_ref()).map_or("", |a| &a.name)),
                cover_url: None,
                duration: track.map(|t| Duration::from_millis(t.ms)),
            });
        }
        if news.song || news.state {
            let progress = Some(MediaPosition(Duration::from_millis(now.position())));
            let _ = self.controls.set_playback(match (&now.track, now.playing) {
                (None, _) => MediaPlayback::Stopped,
                (_, true) => MediaPlayback::Playing { progress },
                (_, false) => MediaPlayback::Paused { progress },
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Track;

    #[test]
    fn only_what_changed_is_told() {
        let song = |uri: &str| Some(Track { uri: uri.into(), ms: 200_000, ..Track::missing() });
        let nothing = News { song: false, state: false };
        let start = Instant::now();
        let mut told = Told::default();
        let mut now = Playing::default();
        assert_eq!(told.news(&now, start), nothing);

        now.track = song("a");
        now.set_playing(true);
        assert_eq!(told.news(&now, start), News { song: true, state: true });
        assert_eq!(told.news(&now, start), nothing);

        // Ten seconds on, it is where it should be. The same place would be a jump back.
        let later = start + Duration::from_secs(10);
        now.move_to(10_200);
        assert_eq!(told.news(&now, later), nothing);
        now.move_to(0);
        assert_eq!(told.news(&now, later), News { song: false, state: true });
        now.move_to(90_000);
        assert_eq!(told.news(&now, later), News { song: false, state: true });
        assert_eq!(told.news(&now, later), nothing);

        now.set_playing(false);
        assert_eq!(told.news(&now, later), News { song: false, state: true });
        assert_eq!(told.news(&now, later + Duration::from_secs(60)), nothing);

        // Signed out.
        assert!(told.news(&Playing::default(), later).song);
    }
}
