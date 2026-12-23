//! Lyrics from LRCLIB, an open database. Spotify doesn't give its own to other apps.
//!
//! Only used after the user agreed, because LRCLIB learns which songs are looked up. It gets
//! the song's name, artist, album and length, and nothing about the user or the account.

use crate::model::{Text, Track};
use crate::net::{self, Error, Net};
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// When it is sung.
    pub ms: u64,
    /// Empty where only music plays.
    pub words: Text,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lyrics {
    Timed(Vec<Line>),
    /// Without times, so they can't follow the song.
    Plain(Vec<Text>),
    Instrumental,
    Unknown,
}

pub fn fetch(net: &Net, track: &Track) -> Result<Lyrics, Error> {
    let Some(artist) = track.artists.first().map(|a| &*a.name).filter(|a| !a.is_empty()) else {
        return Ok(Lyrics::Unknown);
    };
    let length = (track.ms / 1000).to_string();
    let ask = |name: &str, album: Option<&str>| {
        let mut pairs = vec![("track_name", name), ("artist_name", artist), ("duration", &*length)];
        pairs.extend(album.map(|album| ("album_name", album)));
        net.lyrics(&net::form(&pairs))
    };
    let answer = match ask(&track.name, track.album.as_ref().map(|a| &*a.name))? {
        Some(answer) => Some(answer),
        // Names of other editions are often not known there.
        None => ask(plain_name(&track.name), None)?,
    };
    answer.map_or(Ok(Lyrics::Unknown), |bytes| read(&bytes))
}

/// `Song - Remastered 2011` and `Song (feat. Somebody)` without the addition.
fn plain_name(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    let extra = ["remaster", "live", "feat. ", "with ", "mono", "stereo", "edit", "version", "deluxe"];
    for (mark, _) in lower.match_indices(" - ").chain(lower.match_indices(" (")) {
        if mark > 0 && extra.iter().any(|e| lower[mark..].contains(e)) {
            return &name[..mark];
        }
    }
    name
}

fn read(bytes: &[u8]) -> Result<Lyrics, Error> {
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Record {
        instrumental: bool,
        plain_lyrics: Option<String>,
        synced_lyrics: Option<String>,
    }
    let record: Record = serde_json::from_slice(bytes).map_err(|_| Error::Unreadable)?;
    let timed = timed(record.synced_lyrics.as_deref().unwrap_or_default());
    if timed.iter().any(|l| !l.words.is_empty()) {
        return Ok(Lyrics::Timed(timed));
    }
    let plain = record.plain_lyrics.unwrap_or_default();
    Ok(if !plain.trim().is_empty() {
        Lyrics::Plain(plain.trim().lines().take(LINES).map(|l| short(l.trim())).collect())
    } else if record.instrumental {
        Lyrics::Instrumental
    } else {
        Lyrics::Unknown
    })
}

/// Anyone can add lyrics to LRCLIB. No song has more lines, longer ones or a line that comes back
/// more often than this.
const LINES: usize = 2000;
const LETTERS: usize = 500;
const TIMES: usize = 100;

fn short(words: &str) -> Text {
    words.chars().take(LETTERS).collect::<String>().into()
}

/// Reads `[01:23.45] words`. A line can carry several times, and comes back once for each.
fn timed(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let (mut rest, mut times) = (line.trim(), Vec::new());
        while let Some((time, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            // Anything else in brackets is about the file, such as `[ar:Somebody]`.
            let Some(ms) = moment(time).filter(|_| times.len() < TIMES) else { break };
            times.push(ms);
            rest = after.trim_start();
        }
        // One copy of the words for all of them.
        let words = short(rest);
        lines.extend(times.into_iter().map(|ms| Line { ms, words: words.clone() }));
        if lines.len() >= LINES {
            lines.truncate(LINES);
            break;
        }
    }
    lines.sort_by_key(|l| l.ms);
    lines
}

fn moment(time: &str) -> Option<u64> {
    let (minutes, seconds) = time.split_once(':')?;
    let (minutes, seconds): (u32, f64) = (minutes.parse().ok()?, seconds.parse().ok()?);
    (0.0..60.0).contains(&seconds).then(|| u64::from(minutes) * 60_000 + (seconds * 1000.0).round() as u64)
}

/// The line that is being sung.
pub fn current(lines: &[Line], ms: u64) -> Option<usize> {
    lines.partition_point(|l| l.ms <= ms).checked_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_and_put_in_order() {
        let lines =
            timed("[ar:Queen]\n[00:10.50] second\n[00:02.00][01:00.123]twice\n[00:05.00]\nnone\n[00:99.00] bad");
        let lines: Vec<_> = lines.iter().map(|l| (l.ms, &*l.words)).collect();
        assert_eq!(lines, [(2000, "twice"), (5000, ""), (10500, "second"), (60123, "twice")]);
    }

    #[test]
    fn the_current_line_is_the_last_that_began() {
        let lines = timed("[00:02.00] a\n[00:05.00] b");
        assert_eq!(
            [0, 2000, 4999, 5000, 90000].map(|ms| current(&lines, ms)),
            [None, Some(0), Some(0), Some(1), Some(1)]
        );
    }

    #[test]
    fn every_kind_of_answer_is_understood() {
        let kind = |json: &str| read(json.as_bytes());
        assert!(matches!(kind(r#"{"syncedLyrics":"[00:01.00] la","plainLyrics":"la"}"#), Ok(Lyrics::Timed(_))));
        let plain = kind(r#"{"syncedLyrics":null,"plainLyrics":"\none\n\ntwo\n"}"#);
        assert_eq!(plain, Ok(Lyrics::Plain(vec!["one".into(), "".into(), "two".into()])));
        assert_eq!(kind(r#"{"instrumental":true,"syncedLyrics":null}"#), Ok(Lyrics::Instrumental));
        assert_eq!(kind("{}"), Ok(Lyrics::Unknown));
        assert_eq!(kind("<html>"), Err(Error::Unreadable));
    }

    #[test]
    fn additions_to_a_name_are_dropped_and_real_names_kept() {
        for (name, plain) in [
            ("Paper Tide - Remastered 2011", "Paper Tide"),
            ("Paper Tide (feat. Mara Quill)", "Paper Tide"),
            ("Ação (Ao Vivo) - Live", "Ação (Ao Vivo)"),
            ("Alive", "Alive"),
            ("Song 2 (Everything)", "Song 2 (Everything)"),
        ] {
            assert_eq!(plain_name(name), plain);
        }
    }

    #[test]
    fn lyrics_cannot_fill_the_memory() {
        let text = "[0:0]".repeat(20_000) + &"x".repeat(100_000);
        let Ok(Lyrics::Timed(lines)) = read(serde_json::json!({ "syncedLyrics": text }).to_string().as_bytes()) else {
            panic!()
        };
        assert!(lines.len() <= TIMES && lines.iter().all(|l| std::sync::Arc::ptr_eq(&l.words, &lines[0].words)));
        assert_eq!(lines[0].words.chars().count(), LETTERS);
        let many = "[0:1] a\n".repeat(50_000);
        assert_eq!(timed(&many).len(), LINES);
    }
}
