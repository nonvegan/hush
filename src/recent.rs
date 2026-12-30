//! What was played recently, grouped by the playlist, album or artist it was played from.
//!
//! Spotify only tells the last 50 songs, which can all be from one playlist. So the songs and the
//! places from earlier answers are kept, and an answer replaces the part of the past that it covers.

use crate::model::{Kind, Shelf, Text, Track, id};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// How many places are remembered.
const MOST: usize = 50;
/// How many albums may stand in for places without a name.
const GUESSES: usize = 20;
/// How many songs are remembered, and for how many seconds.
pub const SONGS: usize = 1000;
const LASTING: u64 = 30 * DAY;
/// How many names are asked for at once, at most.
const LOOKUPS: usize = 12;
/// After this many seconds the name and the cover are looked up again.
const DAY: u64 = 24 * 3600;
/// After two weeks a song counts half.
const HALF: f32 = 14.0 * DAY as f32;

#[derive(Clone, Debug)]
pub struct Play {
    pub track: Track,
    /// The album of the song, which stands in for a place that has no name.
    pub album: Option<Shelf>,
    pub context: Option<Text>,
    /// Seconds since 1970.
    pub at: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recent {
    pub shelf: Shelf,
    pub at: u64,
    /// When its name was looked up.
    pub looked: u64,
    /// How many songs were played from there, as of `at`. Older ones count less and less.
    #[serde(default)]
    pub score: f32,
}

impl Recent {
    fn score(&self, now: u64) -> f32 {
        self.score * 0.5f32.powf(now.saturating_sub(self.at) as f32 / HALF)
    }

    /// An album that only stands in for a place, because one of its songs was played.
    fn guess(&self) -> bool {
        self.score == 0.0
    }
}

/// `spotify:playlist:abc`, also in the longer form that names the owner.
pub fn context(uri: &str) -> Option<Text> {
    let mut parts = uri.rsplit(':');
    let (last, kind) = (parts.next()?, parts.next()?);
    if last == "collection" {
        return Some(Shelf::liked().uri().into());
    }
    id(Some(last.to_owned())).map(|id| format!("spotify:{kind}:{id}").into())
}

/// Places whose name isn't known yet, or not since yesterday. The latest come first.
pub fn unnamed(plays: &[Play], known: &[Recent], now: u64) -> Vec<Text> {
    let mut out: Vec<Text> = Vec::new();
    for uri in plays.iter().filter_map(|p| p.context.as_ref()) {
        let named = known.iter().any(|r| *r.shelf.uri() == **uri && r.looked + DAY > now);
        let can = uri.starts_with("spotify:playlist:") || uri.starts_with("spotify:artist:");
        if can && !named && !out.contains(uri) {
            out.push(uri.clone());
        }
    }
    out.truncate(LOOKUPS);
    out
}

/// The songs that were played, the latest first, with those that Spotify no longer tells.
pub fn lengthen(plays: &[Play], known: &[Track], now: u64) -> Vec<Track> {
    let oldest = plays.last().map_or(u64::MAX, |p| p.at);
    let new = plays.iter().map(|p| Track { at: p.at, from: p.context.clone(), ..p.track.clone() });
    let old = known.iter().filter(|t| t.at < oldest && t.at + LASTING > now).cloned();
    new.chain(old).take(SONGS).map(|t| Track { added: ago(t.at, now).into(), ..t }).collect()
}

/// The songs of an artist, those played most first, and with how often that was.
pub fn heard(diary: &[Track], artist: &str) -> Vec<Track> {
    let mut songs: Vec<(usize, &Track)> = Vec::new();
    for track in diary.iter().filter(|t| t.playable && t.artists.iter().any(|by| *by.id == *artist)) {
        match songs.iter_mut().find(|(_, song)| song.uri == track.uri) {
            Some((times, _)) => *times += 1,
            None => songs.push((1, track)),
        }
    }
    // Among equals the latest stays first.
    songs.sort_by_key(|(times, _)| std::cmp::Reverse(*times));
    let often = |times| if times == 1 { "once".into() } else { format!("{times} times").into() };
    songs.into_iter().map(|(times, song)| Track { added: often(times), from: None, ..song.clone() }).collect()
}

/// `plays` has the latest first. `found` are the names that were just looked up. The places come
/// first, and then the albums of songs that were played from somewhere without a name.
pub fn gather(plays: &[Play], known: &[Recent], found: &HashMap<Text, Shelf>, now: u64) -> Vec<Recent> {
    let mut out: Vec<Recent> = Vec::new();
    // Songs up to here were counted earlier.
    let counted = known.iter().map(|r| r.at).max();
    for play in plays {
        let named = play.context.as_ref().and_then(|uri| {
            let new = |shelf: &Shelf| (shelf.clone(), now);
            if *Shelf::liked().uri() == **uri {
                return Some(new(&Shelf::liked()));
            }
            found
                .get(uri)
                .or(play.album.as_ref().filter(|a| *a.uri() == **uri))
                .map(new)
                .or_else(|| known.iter().find(|r| *r.shelf.uri() == **uri).map(|r| (r.shelf.clone(), r.looked)))
        });
        // An album that only stands in for a place wasn't chosen, so it doesn't count.
        let chosen = named.is_some();
        let Some((shelf, looked)) = named.or_else(|| Some((play.album.clone()?, now))) else { continue };
        let earlier = known.iter().find(|r| r.shelf.uri() == shelf.uri());
        // The songs of a place that has a name only now weren't counted either.
        let new = chosen && (earlier.is_none_or(Recent::guess) || counted.is_none_or(|counted| play.at > counted));
        let new = f32::from(u8::from(new));
        match out.iter_mut().find(|r| r.shelf.uri() == shelf.uri()) {
            Some(recent) => recent.score += new,
            None => {
                let score = new + earlier.map_or(0.0, |r| r.score(play.at));
                out.push(Recent { shelf, at: play.at, looked, score });
            }
        }
    }
    let oldest = plays.last().map_or(u64::MAX, |p| p.at);
    for earlier in known.iter().filter(|r| r.at < oldest) {
        if out.iter().all(|r| r.shelf.uri() != earlier.shelf.uri()) {
            out.push(earlier.clone());
        }
    }
    let (mut guesses, mut out): (Vec<_>, Vec<_>) = out.into_iter().partition(Recent::guess);
    out.truncate(MOST);
    guesses.truncate(GUESSES);
    out.append(&mut guesses);
    out
}

/// The places that were played from most, the first one most of all. A single song from an
/// album or an artist is not a habit yet.
pub fn often(recents: &[Recent], now: u64) -> Vec<Shelf> {
    let least = |kind: &Kind| if matches!(kind, Kind::Album | Kind::Artist) { 1.5 } else { 0.0 };
    let mut all: Vec<_> = recents.iter().map(|r| (r.score(now), &r.shelf)).collect();
    all.retain(|(score, shelf)| *score > least(&shelf.kind));
    // Those that are equal stay in the order they were played.
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all.into_iter().map(|(_, shelf)| shelf.clone()).collect()
}

/// `2026-12-23T14:05:11.123Z` in seconds since 1970.
pub fn seconds(time: &str) -> Option<u64> {
    let (date, clock) = time.trim_end_matches('Z').split_once('T')?;
    let three = |text: &str, by: char| -> Option<[i64; 3]> {
        let parts: Vec<i64> = text.split(by).map(|n| n.parse().ok()).collect::<Option<_>>()?;
        parts.try_into().ok()
    };
    let [year, month, day] = three(date, '-')?;
    let [hour, minute, second] = three(clock.split('.').next()?, ':')?;
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Years begin in March here, so that a leap day comes last.
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day - 1 - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

/// `12 min ago`
pub fn ago(then: u64, now: u64) -> String {
    let past = now.saturating_sub(then);
    match past {
        0..60 => "Just now".into(),
        60..3600 => format!("{} min ago", past / 60),
        3600..DAY => format!("{} hr ago", past / 3600),
        _ if past < 2 * DAY => "1 day ago".into(),
        _ => format!("{} days ago", past / DAY),
    }
}

impl Shelf {
    pub fn liked() -> Self {
        Self { kind: Kind::Liked, id: "collection".into(), name: "Liked Songs".into(), ..Self::missing() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf(kind: Kind, id: &str) -> Shelf {
        Shelf { kind, id: id.into(), name: id.into(), ..Shelf::missing() }
    }

    fn play(from: Option<&str>, album: &str, at: u64) -> Play {
        let album = Some(shelf(Kind::Album, album));
        Play { track: Track::missing(), album, context: from.and_then(context), at }
    }

    fn names(recents: &[Recent]) -> Vec<&str> {
        recents.iter().map(|r| &*r.shelf.name).collect()
    }

    #[test]
    fn songs_are_grouped_by_where_they_were_played_from() {
        let plays = [
            play(Some("spotify:playlist:mix"), "a", 90),
            play(Some("spotify:playlist:mix"), "b", 80),
            play(Some("spotify:album:c"), "c", 70),
            play(Some("spotify:user:me:collection"), "d", 60),
            // The albums of songs from a place without a name fill up the end.
            play(Some("spotify:playlist:secret"), "e", 50),
            play(Some("spotify:playlist:secret"), "f", 40),
            play(None, "g", 30),
            play(None, "h", 20),
            play(Some("spotify:playlist:mix"), "i", 10),
        ];
        assert_eq!(unnamed(&plays, &[], 100), ["spotify:playlist:mix".into(), "spotify:playlist:secret".into()]);
        let found = HashMap::from([("spotify:playlist:mix".into(), shelf(Kind::Playlist, "mix"))]);
        let recents = gather(&plays, &[], &found, 100);
        assert_eq!(names(&recents), ["mix", "c", "Liked Songs", "e", "f", "g", "h"]);
        // The name is known now.
        assert_eq!(unnamed(&plays, &recents, 100), ["spotify:playlist:secret".into()]);
        assert_eq!(unnamed(&plays, &recents, 100 + DAY).len(), 2);
    }

    #[test]
    fn what_spotify_no_longer_tells_is_remembered() {
        let old = |id: &str, at| Recent { shelf: shelf(Kind::Playlist, id), at, looked: 100, score: 1.0 };
        let known = [old("mix", 95), old("guess", 60), old("morning", 40), old("evening", 30)];
        let plays = [play(Some("spotify:playlist:evening"), "a", 99), play(Some("spotify:playlist:mix"), "b", 50)];
        // Between 50 and 99 only the new answer counts.
        let recents = gather(&plays, &known, &HashMap::new(), 100);
        assert_eq!(names(&recents), ["evening", "mix", "morning"]);
        assert_eq!(recents[0].at, 99);
        assert_eq!(names(&gather(&[], &known, &HashMap::new(), 100)), ["mix", "guess", "morning", "evening"]);
    }

    #[test]
    fn songs_that_spotify_no_longer_tells_stay_for_a_month() {
        let now = 60 * DAY;
        let known: Vec<_> = [now - 10, now - 50, now - 70, now - LASTING - 1, 0]
            .map(|at| Track { at, name: "old".into(), ..Track::missing() })
            .into();
        let plays = [play(Some("spotify:playlist:mix"), "a", now - 5), play(None, "b", now - 60)];
        let songs = lengthen(&plays, &known, now);
        assert_eq!(songs.iter().map(|t| now - t.at).collect::<Vec<_>>(), [5, 60, 70]);
        assert_eq!(songs[0].from.as_deref(), Some("spotify:playlist:mix"));
        assert_eq!((&*songs[2].name, &*songs[2].added), ("old", "1 min ago"));
        assert_eq!(lengthen(&[], &songs, now), songs);
        let many: Vec<_> = (0..2 * SONGS as u64).map(|n| Track { at: now - n, ..Track::missing() }).collect();
        assert_eq!(lengthen(&[], &many, now).len(), SONGS);
    }

    #[test]
    fn songs_of_an_artist_are_counted() {
        let song = |uri: &str, by: &str| Track {
            uri: uri.into(),
            artists: vec![crate::model::Named { name: by.into(), id: by.into() }],
            playable: true,
            ..Track::missing()
        };
        let diary = [song("a", "x"), song("b", "x"), song("c", "y"), song("b", "x"), song("d", "x")];
        let heard = heard(&diary, "x");
        let said: Vec<_> = heard.iter().map(|t| (&*t.uri, &*t.added)).collect();
        assert_eq!(said, [("b", "2 times"), ("a", "once"), ("d", "once")]);
    }

    #[test]
    fn a_place_whose_name_comes_late_counts_all_its_songs() {
        let plays = [play(Some("spotify:playlist:mix"), "a", 20), play(Some("spotify:playlist:mix"), "b", 10)];
        let first = gather(&plays, &[], &HashMap::new(), 100);
        assert_eq!((names(&first), first.iter().all(Recent::guess)), (vec!["a", "b"], true));
        let found = HashMap::from([("spotify:playlist:mix".into(), shelf(Kind::Playlist, "mix"))]);
        let recents = gather(&plays, &first, &found, 100);
        assert_eq!((names(&recents), recents[0].score.round()), (vec!["mix"], 2.0));
    }

    #[test]
    fn what_is_played_most_counts_every_song_once_and_forgets_slowly() {
        let from = |id: &str, times: std::ops::Range<u64>| -> Vec<Play> {
            times.rev().map(|at| play(Some(&format!("spotify:playlist:{id}")), id, at)).collect()
        };
        let named = |id: &str| (format!("spotify:playlist:{id}").into(), shelf(Kind::Playlist, id));
        let found = HashMap::from([named("a"), named("b"), named("c")]);
        let plays = [from("b", 20..22), from("a", 10..15)].concat();
        let first = gather(&plays, &[], &found, 100);
        let order =
            |recents: &[Recent], now| often(recents, now).iter().map(|s| s.name.to_string()).collect::<Vec<_>>();
        assert_eq!((names(&first), order(&first, 100)), (vec!["b", "a"], vec!["a".into(), "b".into()]));
        // The same answer again changes nothing.
        let again = gather(&plays, &first, &found, 100);
        assert_eq!(again.iter().map(|r| r.score.round()).collect::<Vec<_>>(), [2.0, 5.0]);
        // Two months later three songs are more than the five from back then.
        let later = 60 * DAY;
        let recents = gather(&from("c", later..later + 3), &again, &found, later + 5);
        assert_eq!(order(&recents, later + 5), ["c", "a", "b"]);

        // One song from an album isn't a habit, two are. One that stands in for a place never is.
        let album = |id: &str, at| play(Some(&format!("spotify:album:{id}")), id, at);
        let plays = [album("x", 9), album("y", 8), album("y", 7), play(None, "z", 6), play(None, "z", 5)];
        let recents = gather(&plays, &[], &found, 10);
        assert_eq!((names(&recents), order(&recents, 10)), (vec!["x", "y", "z"], vec!["y".into()]));
    }

    #[test]
    fn times_are_read_and_told() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2024-02-29T12:30:15.250Z"), Some(1_709_209_815));
        assert_eq!(seconds("2026-12-23T14:05:11Z"), Some(1_798_034_711));
        for bad in ["", "2026-12-23", "2026-13-01T00:00:00Z", "x-1-1T0:0:0Z"] {
            assert_eq!(seconds(bad), None, "{bad}");
        }
        for (past, text) in
            [(5, "Just now"), (720, "12 min ago"), (7300, "2 hr ago"), (DAY, "1 day ago"), (3 * DAY, "3 days ago")]
        {
            assert_eq!(ago(1000, 1000 + past), text);
        }
    }

    #[test]
    fn a_place_that_could_change_a_request_path_is_dropped() {
        assert_eq!(context("spotify:user:someone:playlist:abc").as_deref(), Some("spotify:playlist:abc"));
        for bad in ["", "abc", "spotify:playlist:../me", "spotify:playlist:"] {
            assert_eq!(context(bad), None, "{bad}");
        }
    }
}
