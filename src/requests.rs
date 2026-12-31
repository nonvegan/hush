//! A short memory of recent requests, to see what is slow or failing. Kept in memory only,
//! and without anything that says what you play, search for or own.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const KEPT: usize = 40;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Such as `GET me/tracks`.
    pub what: String,
    /// The status Spotify answered with, or why there was no answer.
    pub result: Result<u16, String>,
    pub took: Duration,
}

impl Entry {
    pub fn failed(&self) -> bool {
        !matches!(self.result, Ok(200..=299))
    }

    pub fn line(&self) -> String {
        let result = match &self.result {
            Ok(status) => status.to_string(),
            Err(why) => why.clone(),
        };
        format!("{:>5} ms  {result:<4} {}", self.took.as_millis(), self.what)
    }
}

#[derive(Clone, Default)]
pub struct Requests {
    recent: Arc<Mutex<VecDeque<Entry>>>,
    print: bool,
}

impl Requests {
    /// Also writes each request to the terminal.
    pub fn printed() -> Self {
        Self { print: true, ..Self::default() }
    }

    pub fn add(&self, method: &str, url: &str, result: Result<u16, String>, took: Duration) {
        let entry = Entry { what: format!("{method} {}", name(url)), result, took };
        if self.print {
            eprintln!("{}", entry.line());
        }
        let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        if recent.len() == KEPT {
            recent.pop_front();
        }
        recent.push_back(entry);
    }

    /// The newest first.
    pub fn recent(&self) -> Vec<Entry> {
        self.recent.lock().unwrap_or_else(|e| e.into_inner()).iter().rev().cloned().collect()
    }
}

/// The address without its query, and with every id replaced: `playlists/*/items`.
fn name(url: &str) -> String {
    let url = url.split(['?', '#']).next().unwrap_or_default();
    let Some(path) = url.strip_prefix("https://api.spotify.com/v1/") else {
        let kinds = [
            ("https://accounts.spotify.com/", "sign-in"),
            ("https://open.spotify.com/", "playlist name"),
            ("https://lrclib.net/", "lyrics"),
            ("https://github.com/", "update"),
            ("https://release-assets.githubusercontent.com/", "update"),
            ("https://objects.githubusercontent.com/", "update"),
        ];
        return kinds.iter().find(|(start, _)| url.starts_with(start)).map_or("cover art", |(_, kind)| kind).into();
    };
    let known = |part: &str| part.len() < 16 && part.bytes().all(|b| b.is_ascii_lowercase());
    path.split('/').map(|part| if known(part) { part } else { "*" }).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_never_say_what_was_asked_for() {
        for (url, expected) in [
            ("https://api.spotify.com/v1/search?q=secret&type=track", "search"),
            ("https://api.spotify.com/v1/playlists/37i9dQZF1DXcBWIGoYBM5M/items?limit=100", "playlists/*/items"),
            ("https://api.spotify.com/v1/me/library/contains?uris=spotify%3Atrack%3Aabc", "me/library/contains"),
            ("https://accounts.spotify.com/api/token", "sign-in"),
            ("https://i.scdn.co/image/ab67616d0000b273", "cover art"),
            ("https://open.spotify.com/oembed?url=spotify%3Aplaylist%3Aabc", "playlist name"),
            ("https://lrclib.net/api/get?track_name=secret", "lyrics"),
            ("https://release-assets.githubusercontent.com/a/b?sig=secret", "update"),
            ("https://objects.githubusercontent.com/a/b?sig=secret", "update"),
        ] {
            assert_eq!(name(url), expected);
        }
    }

    #[test]
    fn only_the_latest_are_kept() {
        let requests = Requests::default();
        for i in 0..100 {
            requests.add("GET", "https://api.spotify.com/v1/me/player", Ok(200), Duration::from_millis(i));
        }
        let recent = requests.recent();
        assert_eq!((recent.len(), recent[0].took), (KEPT, Duration::from_millis(99)));
    }
}
