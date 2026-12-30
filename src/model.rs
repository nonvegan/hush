//! The few fields the app shows, read from Spotify's much larger answers.

use serde::{Deserialize, Deserializer, Serialize};
use std::sync::Arc;

pub type Text = Arc<str>;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Named {
    pub name: Text,
    pub id: Text,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub uri: Text,
    pub name: Text,
    pub artists: Vec<Named>,
    /// The artists in one line, built once so that drawing a row costs nothing.
    pub by: Text,
    pub album: Option<Named>,
    pub cover: Option<Covers>,
    pub ms: u64,
    /// When it was added to the list it is in, ready to show. Empty if Spotify doesn't say.
    pub added: Text,
    /// When it was played or saved, in seconds since 1970. 0 if that isn't known.
    #[serde(default)]
    pub at: u64,
    /// The URI of what it was played from.
    #[serde(default)]
    pub from: Option<Text>,
    pub explicit: bool,
    /// Local files and removed songs stay visible but can't be played from here.
    pub playable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Covers {
    /// About 64, 300 and 640 pixels wide.
    pub small: Text,
    pub large: Text,
    pub full: Text,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Album,
    Artist,
    Playlist,
    /// The songs you saved. Spotify treats them as a place of their own.
    Liked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Form {
    Album,
    Single,
    Ep,
    Compilation,
}

impl Form {
    pub fn label(self) -> &'static str {
        match self {
            Self::Album => "Album",
            Self::Single => "Single",
            Self::Ep => "EP",
            Self::Compilation => "Compilation",
        }
    }
}

/// An album, artist or playlist: something to open.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelf {
    pub kind: Kind,
    pub id: Text,
    pub name: Text,
    pub detail: Text,
    pub by: Vec<Named>,
    pub cover: Option<Covers>,
    pub count: Option<usize>,
    /// Whose playlist it is. Not kept for the next start, because Spotify tells it again.
    #[serde(skip)]
    pub owner: Option<Text>,
    /// Others may change it too.
    #[serde(skip)]
    pub shared: bool,
    /// What kind of album it is.
    #[serde(default)]
    pub form: Option<Form>,
}

impl Shelf {
    /// Stands in for something Spotify lists but doesn't describe.
    pub fn missing() -> Self {
        Self {
            kind: Kind::Playlist,
            id: "".into(),
            name: "Unavailable".into(),
            detail: "".into(),
            by: vec![],
            cover: None,
            count: None,
            owner: None,
            shared: false,
            form: None,
        }
    }

    pub fn uri(&self) -> String {
        let kind = match self.kind {
            Kind::Liked => return "spotify:collection".into(),
            Kind::Album => "album",
            Kind::Artist => "artist",
            Kind::Playlist => "playlist",
        };
        format!("spotify:{kind}:{}", self.id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Item {
    Track(Track),
    Shelf(Shelf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub id: Text,
    pub name: Text,
    pub kind: Text,
    pub active: bool,
    pub volume: Option<u8>,
}

/// `spotify:track:abc` becomes the public web address of the same thing.
pub fn link(uri: &str) -> Option<String> {
    let mut parts = uri.split(':');
    let (scheme, kind, id) = (parts.next()?, parts.next()?, parts.next()?);
    let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric());
    (scheme == "spotify" && parts.next().is_none() && plain(kind) && plain(id))
        .then(|| format!("https://open.spotify.com/{kind}/{id}"))
}

/// The other way round, for what someone pastes: `playlist` and its id. Songs aren't places.
pub fn linked(text: &str) -> Option<(Kind, Text)> {
    let text = text.trim();
    let mut parts: Vec<_> = match text.strip_prefix("https://open.spotify.com/") {
        Some(path) => path.split(['?', '#']).next()?.trim_end_matches('/').split('/').collect(),
        None => text.strip_prefix("spotify:")?.split(':').collect(),
    };
    // Some links name a language first.
    if parts.first().is_some_and(|part| part.starts_with("intl-")) {
        parts.remove(0);
    }
    let [kind, raw] = parts[..] else { return None };
    let kind = match kind {
        "playlist" => Kind::Playlist,
        "album" => Kind::Album,
        "artist" => Kind::Artist,
        _ => return None,
    };
    Some((kind, id(Some(raw.to_owned()))?))
}

/// IDs end up inside request paths, so anything unusual is dropped here.
pub(crate) fn id(raw: Option<String>) -> Option<Text> {
    raw.filter(|s| !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_alphanumeric())).map(Into::into)
}

fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(d: D) -> Result<T, D::Error> {
    Option::deserialize(d).map(Option::unwrap_or_default)
}

macro_rules! raw {
    ($(#[$meta:meta])* $name:ident { $($field:ident: $ty:ty),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, Deserialize)]
        #[serde(default)]
        pub struct $name { $(#[serde(deserialize_with = "or_default")] pub $field: $ty,)* }
    };
}

raw!(RawImage { url: String, width: u32 });
raw!(RawArtist { id: Option<String>, name: String, images: Vec<RawImage> });
raw!(RawAlbum {
    id: Option<String>, name: String, images: Vec<RawImage>, artists: Vec<RawArtist>,
    release_date: String, total_tracks: Option<usize>, album_type: String, tracks: RawPage<RawTrack>,
});
raw!(RawTrack {
    uri: String, name: String, duration_ms: u64, explicit: bool, is_playable: Option<bool>, is_local: bool,
    artists: Vec<RawArtist>, album: Option<RawAlbum>, show: Option<RawAlbum>, images: Vec<RawImage>, added_at: String,
});
raw!(RawOwner { id: String, display_name: String });
raw!(RawAccount { id: String });
raw!(RawOriginal { uri: String });
raw!(RawPlace { uri: String, linked_from: Option<RawOriginal> });
raw!(RawPlaceItem { item: Option<RawPlace>, track: Option<RawPlace> });
raw!(RawCount { total: Option<usize> });
raw!(RawPlaylist {
    id: Option<String>, name: String, images: Vec<RawImage>, owner: RawOwner, collaborative: bool,
    items: RawCount, tracks: RawCount,
});
raw!(RawSavedTrack { track: Option<RawTrack>, added_at: String });
raw!(RawPlaylistItem { item: Option<RawTrack>, track: Option<RawTrack>, is_local: bool, added_at: String });
raw!(RawSavedAlbum { album: Option<RawAlbum> });
raw!(RawDevice {
    id: Option<String>, is_active: bool, is_restricted: bool, name: String, r#type: String, volume_percent: Option<u8>,
    supports_volume: Option<bool>,
});
raw!(RawDevices { devices: Vec<RawDevice> });
raw!(RawContext { uri: String });
raw!(RawPlayback {
    device: Option<RawDevice>, repeat_state: String, shuffle_state: bool, context: Option<RawContext>,
    progress_ms: u64, is_playing: bool, item: Option<RawTrack>,
});
raw!(RawPlay { track: Option<RawTrack>, played_at: String, context: Option<RawContext> });
raw!(RawPlays { items: Vec<Option<RawPlay>> });
raw!(RawQueue { queue: Vec<Option<RawTrack>> });
raw!(RawCursors { after: Option<String> });
raw!(RawFollowed { items: Vec<Option<RawArtist>>, cursors: RawCursors });
raw!(RawFollowing { artists: RawFollowed });
raw!(RawSearch {
    tracks: RawPage<RawTrack>, albums: RawPage<RawAlbum>, artists: RawPage<RawArtist>, playlists: RawPage<RawPlaylist>,
});

#[derive(Clone, Debug, Deserialize)]
#[serde(default, bound(deserialize = "T: Deserialize<'de>"))]
pub struct RawPage<T> {
    /// Entries can be null, for example a playlist Spotify won't show.
    pub items: Vec<Option<T>>,
    #[serde(deserialize_with = "total")]
    pub total: usize,
}

/// The window keeps a place for every row, so an endless list would use up the memory.
fn total<'de, D: Deserializer<'de>>(d: D) -> Result<usize, D::Error> {
    usize::deserialize(d).map(|total| total.min(100_000))
}

impl<T> Default for RawPage<T> {
    fn default() -> Self {
        Self { items: Vec::new(), total: 0 }
    }
}

fn covers(images: &[RawImage]) -> Option<Covers> {
    let pick = |wanted: u32| {
        images
            .iter()
            .filter(|i| i.width >= wanted)
            .min_by_key(|i| i.width)
            // The largest comes first, also when Spotify leaves the sizes out.
            .or_else(|| images.iter().rev().max_by_key(|i| i.width))
            .map(|i| Text::from(i.url.as_str()))
    };
    Some(Covers { small: pick(60)?, large: pick(200)?, full: pick(600)? })
}

#[derive(Deserialize)]
pub struct RawPreview {
    title: String,
    thumbnail_url: Option<String>,
}

impl RawPreview {
    pub fn playlist(self, id: &str) -> Shelf {
        let cover = self.thumbnail_url.map(|url| {
            let url = Text::from(url);
            Covers { small: url.clone(), large: url.clone(), full: url }
        });
        // The answer doesn't say who made it, but the ids of Spotify's own all begin like this.
        let detail = if id.starts_with("37i9dQZF1") { "Spotify" } else { "" };
        Shelf { id: id.into(), name: self.title.into(), detail: detail.into(), cover, ..Shelf::missing() }
    }
}

/// `2026-11-17T18:03:46Z` becomes `Nov 17, 2026`.
fn day(time: &str) -> Text {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = time.split('T').next().unwrap_or_default().splitn(3, '-').map(str::parse::<usize>);
    let (Some(Ok(year)), Some(Ok(month)), Some(Ok(day))) = (parts.next(), parts.next(), parts.next()) else {
        return "".into();
    };
    // Spotify says 1970 for songs added before it kept track.
    match MONTHS.get(month.wrapping_sub(1)) {
        Some(month) if year > 1970 => format!("{month} {day}, {year}").into(),
        _ => "".into(),
    }
}

fn people(raw: Vec<RawArtist>) -> (Vec<Named>, Text) {
    let line: Vec<_> = raw.iter().map(|a| a.name.as_str()).filter(|n| !n.is_empty()).collect();
    let line = Text::from(line.join(", "));
    let named = raw.into_iter().filter_map(|a| Some(Named { name: a.name.into(), id: id(a.id)? })).collect();
    (named, line)
}

impl From<RawTrack> for Track {
    fn from(raw: RawTrack) -> Self {
        let (artists, by) = people(raw.artists);
        let catalog = link(&raw.uri).is_some();
        let from = raw.album.or(raw.show.clone());
        let cover = from.as_ref().and_then(|a| covers(&a.images)).or_else(|| covers(&raw.images));
        let by = match &raw.show {
            Some(show) if by.is_empty() => show.name.as_str().into(),
            _ => by,
        };
        let album = match raw.show {
            Some(_) => None,
            None => from.and_then(|a| Some(Named { name: a.name.into(), id: id(a.id)? })),
        };
        Self {
            playable: catalog && !raw.is_local && raw.is_playable != Some(false),
            uri: raw.uri.into(),
            name: raw.name.into(),
            artists,
            by,
            album,
            cover,
            ms: raw.duration_ms,
            added: day(&raw.added_at),
            at: crate::recent::seconds(&raw.added_at).unwrap_or(0),
            from: None,
            explicit: raw.explicit,
        }
    }
}

impl Track {
    /// Songs inside an album come without the album itself.
    pub fn on(mut self, album: &Shelf) -> Self {
        self.album = Some(Named { name: album.name.clone(), id: album.id.clone() });
        self.cover = album.cover.clone();
        self
    }

    /// Keeps the row, so that positions in a playlist still match Spotify's.
    pub fn missing() -> Self {
        RawTrack { name: "Unavailable".into(), ..Default::default() }.into()
    }
}

impl RawAlbum {
    pub fn shelf(self) -> Option<Shelf> {
        let (by, line) = people(self.artists);
        let year = self.release_date.get(..4).unwrap_or_default();
        let detail: Vec<_> = [&*line, year].into_iter().filter(|s| !s.is_empty()).collect();
        let form = match (&*self.album_type, self.total_tracks) {
            ("album", _) => Some(Form::Album),
            ("compilation", _) => Some(Form::Compilation),
            // Spotify lists EPs among the singles. This is where it draws the line itself.
            ("single", Some(4..)) => Some(Form::Ep),
            ("single", _) => Some(Form::Single),
            _ => None,
        };
        Some(Shelf {
            kind: Kind::Album,
            id: id(self.id)?,
            name: self.name.into(),
            detail: detail.join(" · ").into(),
            by,
            cover: covers(&self.images),
            count: self.total_tracks,
            owner: None,
            shared: false,
            form,
        })
    }
}

impl RawArtist {
    pub fn shelf(self) -> Option<Shelf> {
        Some(Shelf {
            kind: Kind::Artist,
            id: id(self.id)?,
            name: self.name.into(),
            detail: "Artist".into(),
            by: Vec::new(),
            cover: covers(&self.images),
            count: None,
            owner: None,
            shared: false,
            form: None,
        })
    }
}

impl RawPlaylist {
    pub fn shelf(self) -> Option<Shelf> {
        Some(Shelf {
            kind: Kind::Playlist,
            id: id(self.id)?,
            name: self.name.into(),
            detail: self.owner.display_name.into(),
            by: Vec::new(),
            cover: covers(&self.images),
            count: self.items.total.or(self.tracks.total),
            owner: (!self.owner.id.is_empty()).then(|| self.owner.id.into()),
            shared: self.collaborative,
            form: None,
        })
    }
}

impl RawDevice {
    /// Restricted devices take no commands, so they are left out.
    pub fn device(self) -> Option<Device> {
        let id = self.id.filter(|i| !i.is_empty() && !self.is_restricted)?;
        Some(Device {
            id: id.into(),
            name: self.name.into(),
            kind: self.r#type.into(),
            active: self.is_active,
            volume: self.volume_percent.map(|v| v.min(100)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(json: &str) -> Track {
        serde_json::from_str::<RawTrack>(json).unwrap().into()
    }

    #[test]
    fn only_links_to_places_on_spotify_are_understood() {
        let found = |text: &str| linked(text).map(|(kind, id)| (kind, id.to_string()));
        let abc = |kind| Some((kind, "abc".to_owned()));
        assert_eq!(found(" https://open.spotify.com/playlist/abc?si=1 "), abc(Kind::Playlist));
        assert_eq!(found("https://open.spotify.com/intl-pt/album/abc/"), abc(Kind::Album));
        assert_eq!(found("spotify:artist:abc"), abc(Kind::Artist));
        for bad in [
            "",
            "abc",
            "https://open.spotify.com/",
            "https://open.spotify.com/track/abc",
            "https://open.spotify.com/playlist/../me",
            "https://open.spotify.com/playlist/a%2Fb",
            "https://open.spotify.com.evil.com/playlist/abc",
            "https://evil.com/https://open.spotify.com/playlist/abc",
            "http://open.spotify.com/playlist/abc",
            "spotify:playlist:a/b",
        ] {
            assert_eq!(found(bad), None, "{bad}");
        }
    }

    #[test]
    fn reads_a_song_and_ignores_the_rest() {
        let t = track(
            r#"{"uri":"spotify:track:abc","name":"Song","duration_ms":210000,"explicit":true,"popularity":null,
                "artists":[{"id":"a1","name":"One"},{"id":null,"name":"Two"}],
                "album":{"id":"al1","name":"Album","images":[{"url":"https://i.scdn.co/640","width":640},
                {"url":"https://i.scdn.co/300","width":300},{"url":"https://i.scdn.co/64","width":64}]}}"#,
        );
        assert_eq!(&*t.by, "One, Two");
        assert_eq!(t.artists.len(), 1);
        assert!(t.playable && t.explicit);
        let cover = t.cover.unwrap();
        assert_eq!((&*cover.small, &*cover.large), ("https://i.scdn.co/64", "https://i.scdn.co/300"));
    }

    #[test]
    fn days_are_easy_to_read() {
        for (time, text) in
            [("2026-11-17T18:03:46Z", "Nov 17, 2026"), ("1970-01-01T00:00:00Z", ""), ("", ""), ("2026-13-01", "")]
        {
            assert_eq!(&*day(time), text);
        }
    }

    #[test]
    fn nulls_and_local_files_do_not_break_a_list() {
        let page: RawPage<RawPlaylistItem> = serde_json::from_str(
            r#"{"total":3,"items":[null,{"item":null},{"is_local":true,"item":{"uri":"spotify:local:a:b:c:9","name":"Mine","artists":null,"album":null}}]}"#,
        )
        .unwrap();
        assert_eq!(page.items.len(), 3);
        let local: Track = page.items[2].clone().unwrap().item.unwrap().into();
        assert!(!local.playable);
    }

    #[test]
    fn ids_that_could_change_a_request_path_are_dropped() {
        let raw = |s: &str| id(Some(s.to_owned()));
        assert!(raw("4aawyAB9vmqN3uQ7FjRGTy").is_some());
        for bad in ["", "../me", "a/b", "a?b", "a%2f", "é"] {
            assert!(raw(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn links_only_come_from_well_formed_uris() {
        assert_eq!(link("spotify:track:abc").as_deref(), Some("https://open.spotify.com/track/abc"));
        for bad in ["spotify:track:", "spotify:local:a:b:c:9", "https://evil.com", "spotify:track:a/b", "x:track:a"] {
            assert_eq!(link(bad), None, "{bad}");
        }
    }
}
