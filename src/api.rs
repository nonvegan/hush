//! Spotify Web API calls. Only endpoints that the Personal tier allows.

use crate::auth::{self, Session, Verdict};
use crate::model::*;
use crate::net::{self, Body, Error, Method, Net};
use crate::recent::{self, Play, Recent};
use crate::secret::Place;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Songs,
    Albums,
    Artists,
    Playlists,
}

impl Tab {
    pub const ALL: [Self; 4] = [Self::Songs, Self::Albums, Self::Artists, Self::Playlists];

    pub fn label(self) -> &'static str {
        match self {
            Self::Songs => "Songs",
            Self::Albums => "Albums",
            Self::Artists => "Artists",
            Self::Playlists => "Playlists",
        }
    }
}

/// How many pages of followed artists are asked for, at most.
const FOLLOWED: usize = 20;

/// What an artist has made, in the groups that Spotify knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Release {
    /// All of their own. Spotify lists the albums first.
    Own,
    Albums,
    Singles,
    Compilations,
    /// Albums of others, with a song or more by the artist.
    Guest,
}

impl Release {
    pub const ALL: [Self; 5] = [Self::Own, Self::Albums, Self::Singles, Self::Compilations, Self::Guest];

    pub fn label(self) -> &'static str {
        match self {
            Self::Own => "Discography",
            Self::Albums => "Albums",
            Self::Singles => "Singles and EPs",
            Self::Guest => "Appears on",
            Self::Compilations => "Compilations",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Own => "album,single,compilation",
            Self::Albums => "album",
            Self::Singles => "single",
            Self::Guest => "appears_on",
            Self::Compilations => "compilation",
        }
    }
}

/// Where a list comes from. Also the key it is remembered under while the app runs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    Liked,
    Albums,
    Playlists,
    /// Where the last songs were played from.
    Recent,
    /// The same places, those with the most songs first.
    Often,
    /// The last songs themselves.
    Played,
    /// Played most in the last four weeks.
    TopSongs,
    TopArtists,
    Queue,
    Playlist(Text),
    Album(Text),
    /// A few songs of an artist, and the page that shows them with everything else.
    Artist(Named),
    Releases(Text, Release),
    /// The artists that the user follows, by name.
    Following,
    Search(Text, Tab),
}

impl Source {
    /// The largest page Spotify allows for each list.
    pub fn page(&self) -> usize {
        match self {
            Self::Playlist(_) => 100,
            Self::Artist(_) | Self::Releases(..) | Self::Search(..) => 10,
            // Always all of it, put together from what Spotify tells and what is remembered.
            Self::Recent | Self::Often | Self::Played => recent::SONGS,
            Self::Following => 50 * FOLLOWED,
            _ => 50,
        }
    }

    /// Whether it may be kept for the next start. Searches and what comes next may not.
    pub fn lasting(&self) -> bool {
        !matches!(self, Self::Queue | Self::Search(..))
    }

    /// The URI to play a list by, for the kinds Spotify accepts as a whole.
    pub fn context(&self) -> Option<String> {
        match self {
            Self::Playlist(id) => Some(format!("spotify:playlist:{id}")),
            Self::Album(id) => Some(format!("spotify:album:{id}")),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Chunk {
    pub source: Source,
    pub offset: usize,
    pub total: usize,
    pub items: Vec<Item>,
    /// Kept from an earlier time. What Spotify says now is on its way.
    pub old: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::All => "context",
            Self::One => "track",
        }
    }

    pub fn parse(word: &str) -> Self {
        match word {
            "context" => Self::All,
            "track" => Self::One,
            _ => Self::Off,
        }
    }
}

/// Where to begin in a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum At {
    Row(usize),
    /// Right even if the list has changed since it was fetched.
    Song(Text),
}

/// What to start playing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    Context { uri: String, at: Option<At> },
    Songs(Vec<Text>),
}

/// Who is signed in, and what they allowed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: Text,
    /// Whether Hush may change playlists.
    pub changes: bool,
    /// Whether it may follow artists.
    pub follows: bool,
}

/// What can be done to a playlist. Places are counted from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// At the end, if there is no place.
    Add {
        to: Text,
        song: Text,
        at: Option<usize>,
    },
    Remove {
        from: Text,
        song: Text,
        at: usize,
    },
    /// `to` is the place that it has afterwards.
    Move {
        list: Text,
        song: Text,
        from: usize,
        to: usize,
    },
    Rename {
        list: Text,
        name: Text,
    },
    Create {
        name: Text,
    },
}

impl Change {
    /// The playlist that it is about, if there is one already.
    pub fn list(&self) -> Option<&Text> {
        match self {
            Self::Add { to: list, .. }
            | Self::Remove { from: list, .. }
            | Self::Move { list, .. }
            | Self::Rename { list, .. } => Some(list),
            Self::Create { .. } => None,
        }
    }
}

#[derive(Default)]
struct Holds {
    /// Short pause for every call after "too many requests".
    all: Option<Instant>,
    /// Quota per group of endpoints. Calls in a group stop until its time is up.
    groups: HashMap<String, Instant>,
}

pub struct Api {
    net: Net,
    session: Session,
    holds: Mutex<Holds>,
    recents: Mutex<Vec<Recent>>,
    /// The songs that were played, the latest first.
    diary: Mutex<Vec<Track>>,
    /// Playlists that Spotify doesn't show to other apps, so that it isn't asked over and over.
    unreadable: Mutex<HashSet<Text>>,
    /// The id of the account, once it was asked for.
    who: Mutex<Option<Text>>,
}

impl Api {
    pub fn new(net: Net, session: Session) -> Self {
        Self {
            net,
            session,
            holds: Mutex::default(),
            recents: Mutex::default(),
            diary: Mutex::default(),
            unreadable: Mutex::default(),
            who: Mutex::default(),
        }
    }

    /// False if something may be left.
    pub fn forget(&self) -> bool {
        self.session.forget()
    }

    pub fn begin(&self, before: Option<&Self>, enter: impl FnOnce(Place) -> Verdict) -> io::Result<Verdict> {
        self.session.begin(before.map(|before| &before.session), enter)
    }

    pub fn place(&self) -> Option<Place> {
        self.session.place()
    }

    pub fn settle(&self) {
        self.session.settle();
    }

    pub fn finish(&self, patience: Duration) {
        self.session.finish(patience);
    }

    fn call(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Vec<u8>, Error> {
        let group = group(method, path);
        let url = format!("{}/{path}", net::API);
        let mut rejected = None;
        for attempt in 0.. {
            self.wait(&group)?;
            let token = self.session.token(rejected.as_ref())?;
            let answer = self.net.send(method, &url, Some(&token), body.map_or(Body::None, Body::Json))?;
            let why = || problem(&answer.body);
            return match answer.status {
                200..=299 => Ok(answer.body),
                // Not an end of the session, although Spotify sometimes gives it the same number.
                401 | 403 if not_allowed(&why().message) => Err(Error::Permission),
                401 if rejected.is_none() => {
                    rejected = Some(token);
                    continue;
                }
                401 => Err(Error::SignedOut),
                403 => Err(Error::Forbidden(why().message)),
                404 if path.starts_with("me/player") => Err(Error::NoDevice),
                429 => {
                    let mut holds = self.holds.lock().unwrap_or_else(|e| e.into_inner());
                    if why().reason == "QUOTA_EXCEEDED" {
                        let wait = answer.retry_after.unwrap_or(3600);
                        holds.groups.insert(group, Instant::now() + Duration::from_secs(wait));
                        return Err(Error::Quota(wait));
                    }
                    let wait = answer.retry_after.unwrap_or(2).max(1);
                    holds.all = Some(Instant::now() + Duration::from_secs(wait));
                    if attempt < 2 && wait <= 3 {
                        continue;
                    }
                    Err(Error::Slow(wait))
                }
                500..=599 if attempt < 1 && method == Method::Get => {
                    std::thread::sleep(Duration::from_millis(300));
                    continue;
                }
                code => Err(Error::Status(code, why().message)),
            };
        }
        unreachable!()
    }

    fn wait(&self, group: &str) -> Result<(), Error> {
        let now = Instant::now();
        let (all, quota) = {
            let holds = self.holds.lock().unwrap_or_else(|e| e.into_inner());
            let left = |until: Option<&Instant>| until.and_then(|u| u.checked_duration_since(now));
            (left(holds.all.as_ref()), left(holds.groups.get(group)))
        };
        if let Some(left) = quota {
            return Err(Error::Quota(left.as_secs() + 1));
        }
        match all {
            Some(left) if left > Duration::from_secs(3) => Err(Error::Slow(left.as_secs() + 1)),
            Some(left) => {
                std::thread::sleep(left);
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Error> {
        serde_json::from_slice(&self.call(Method::Get, path, None)?).map_err(|_| Error::Unreadable)
    }

    /// For what the user may not have allowed. Then nothing is sent.
    fn get_allowed<T: DeserializeOwned>(&self, scope: &str, path: &str) -> Result<T, Error> {
        self.session.token(None)?;
        if self.session.lacks(scope) {
            return Err(Error::Permission);
        }
        self.get(path)
    }

    fn act(&self, method: Method, path: &str, body: Option<Value>) -> Result<(), Error> {
        self.call(method, path, body.as_ref()).map(drop)
    }

    /// One page of a list. A new search brings the first page of all four kinds at once,
    /// so switching between them needs no further request.
    pub fn chunk(&self, source: &Source, offset: usize) -> Result<Vec<Chunk>, Error> {
        let limit = source.page();
        let one = |total, items| Ok(vec![Chunk { source: source.clone(), offset, total, items, old: false }]);
        match source {
            Source::Liked => {
                let page: RawPage<RawSavedTrack> = self.get(&format!("me/tracks?limit={limit}&offset={offset}"))?;
                one(page.total, songs(page.items, |s| s.track.map(|t| RawTrack { added_at: s.added_at, ..t })))
            }
            Source::Albums => {
                let page: RawPage<RawSavedAlbum> = self.get(&format!("me/albums?limit={limit}&offset={offset}"))?;
                one(page.total, shelves(page.items, |a| a.album?.shelf()))
            }
            Source::Playlists => {
                let page: RawPage<RawPlaylist> = self.get(&format!("me/playlists?limit={limit}&offset={offset}"))?;
                one(page.total, shelves(page.items, RawPlaylist::shelf))
            }
            Source::Playlist(id) => {
                // Asking for these fields only makes the answer many times smaller.
                let song = "uri,name,duration_ms,explicit,is_playable,artists(id,name),album(id,name,images),show(name,images)";
                let fields = net::encode(&format!("total,items(added_at,is_local,item({song}),track({song}))"));
                let path = format!("playlists/{id}/items?limit={limit}&offset={offset}&fields={fields}");
                let page: RawPage<RawPlaylistItem> = match self.get(&path) {
                    // Spotify keeps its own editorial playlists out of the Web API.
                    Err(Error::Status(404, _)) => {
                        return Err(Error::Status(404, "Spotify doesn't let other apps list this playlist.".into()));
                    }
                    other => other?,
                };
                one(
                    page.total,
                    songs(page.items, |i| {
                        let song = i.item.or(i.track)?;
                        Some(RawTrack { is_local: i.is_local, added_at: i.added_at, ..song })
                    }),
                )
            }
            Source::Album(id) if offset == 0 => {
                let mut raw: RawAlbum = self.get(&format!("albums/{id}"))?;
                let page = std::mem::take(&mut raw.tracks);
                let shelf = raw.shelf().ok_or(Error::Unreadable)?;
                one(page.total, on_album(songs(page.items, Some), &shelf))
            }
            Source::Album(id) => {
                let page: RawPage<RawTrack> = self.get(&format!("albums/{id}/tracks?limit={limit}&offset={offset}"))?;
                one(page.total, songs(page.items, Some))
            }
            Source::Artist(artist) => {
                // Spotify no longer tells which songs of an artist are played most. A search puts them
                // in much the same order, but also finds others with that name.
                let q = net::encode(&format!("artist:\"{}\"", artist.name.replace('"', " ")));
                let raw: RawSearch = self.get(&format!("search?q={q}&type=track&limit={limit}"))?;
                let mut names = HashSet::new();
                let songs = raw.tracks.items.into_iter().flatten().map(Track::from).filter(|song| {
                    // The single and the album have the same song.
                    song.artists.iter().any(|by| by.id == artist.id) && names.insert(song.name.to_lowercase())
                });
                let songs: Vec<_> = songs.map(Item::Track).collect();
                one(songs.len(), songs)
            }
            Source::Following => {
                let mut artists = Vec::new();
                let mut after = String::new();
                // Spotify gives a mark for the next page here, so they can only be asked for in order.
                for _ in 0..FOLLOWED {
                    let path = format!("me/following?type=artist&limit=50{after}");
                    let raw: RawFollowing = self.get_allowed(auth::FOLLOW[0], &path)?;
                    artists.extend(raw.artists.items.into_iter().flatten().filter_map(RawArtist::shelf));
                    match raw.artists.cursors.after.filter(|mark| !mark.is_empty()) {
                        Some(mark) => after = format!("&after={}", net::encode(&mark)),
                        None => break,
                    }
                }
                artists.sort_by_cached_key(|artist| artist.name.to_lowercase());
                one(artists.len(), artists.into_iter().map(Item::Shelf).collect())
            }
            Source::Releases(id, release) => {
                let group = release.word();
                let path = format!("artists/{id}/albums?include_groups={group}&limit={limit}&offset={offset}");
                let page: RawPage<RawAlbum> = self.get(&path)?;
                one(page.total, shelves(page.items, RawAlbum::shelf))
            }
            Source::Search(query, _) if let Some((kind, id)) = linked(query) => {
                let shelf = self.shelf(&Shelf { kind, id, ..Shelf::missing() }.uri())?;
                let tab = match shelf.kind {
                    Kind::Artist => Tab::Artists,
                    Kind::Album => Tab::Albums,
                    Kind::Playlist | Kind::Liked => Tab::Playlists,
                };
                let chunk = |t: Tab| {
                    let items: Vec<_> = (t == tab).then(|| Item::Shelf(shelf.clone())).into_iter().collect();
                    Chunk { source: Source::Search(query.clone(), t), offset: 0, total: items.len(), items, old: false }
                };
                Ok(Tab::ALL.into_iter().map(chunk).collect())
            }
            Source::Search(query, tab) => {
                let kinds = match tab {
                    _ if offset == 0 => "track,album,artist,playlist",
                    Tab::Songs => "track",
                    Tab::Albums => "album",
                    Tab::Artists => "artist",
                    Tab::Playlists => "playlist",
                };
                let q = net::encode(query);
                let raw: RawSearch = self.get(&format!("search?q={q}&type={kinds}&limit={limit}&offset={offset}"))?;
                let kinds = [
                    (Tab::Songs, raw.tracks.total, songs(raw.tracks.items, Some)),
                    (Tab::Albums, raw.albums.total, found(raw.albums.items, RawAlbum::shelf)),
                    (Tab::Artists, raw.artists.total, found(raw.artists.items, RawArtist::shelf)),
                    (Tab::Playlists, raw.playlists.total, found(raw.playlists.items, RawPlaylist::shelf)),
                ];
                Ok(kinds
                    .into_iter()
                    .filter(|(t, ..)| offset == 0 || t == tab)
                    .map(|(t, total, items)| {
                        // Spotify serves the first 1000 results, and leaves holes among playlists.
                        let short = items.len() < limit;
                        let total = if short { offset + items.len() } else { total.min(1000) };
                        Chunk { source: Source::Search(query.clone(), t), offset, total, items, old: false }
                    })
                    .collect())
            }
            Source::TopSongs => {
                let path = format!("me/top/tracks?time_range=short_term&limit={limit}&offset={offset}");
                let page: RawPage<RawTrack> = self.get_allowed(auth::MOST_PLAYED, &path)?;
                one(page.total, songs(page.items, Some))
            }
            Source::TopArtists => {
                let path = format!("me/top/artists?time_range=short_term&limit={limit}&offset={offset}");
                let page: RawPage<RawArtist> = self.get_allowed(auth::MOST_PLAYED, &path)?;
                one(page.total, shelves(page.items, RawArtist::shelf))
            }
            Source::Recent | Source::Often | Source::Played => {
                let raw: RawPlays = self.get_allowed(auth::PLAYED, "me/player/recently-played?limit=50")?;
                let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let plays = plays(raw);
                let recents = self.gather(&plays, now)?;
                let songs = {
                    let mut diary = self.diary.lock().unwrap_or_else(|e| e.into_inner());
                    *diary = recent::lengthen(&plays, &diary, now);
                    diary.clone().into_iter().map(Item::Track)
                };
                let often = recent::often(&recents, now).into_iter().map(Item::Shelf);
                // One answer is enough for all of them.
                let all = [
                    (Source::Often, often.collect()),
                    (Source::Recent, recents.into_iter().map(|r| Item::Shelf(r.shelf)).collect::<Vec<_>>()),
                    (Source::Played, songs.collect()),
                ];
                let chunk = |(source, items): (Source, Vec<Item>)| Chunk {
                    source,
                    offset: 0,
                    total: items.len(),
                    items,
                    old: false,
                };
                Ok(all.into_iter().map(chunk).collect())
            }
            Source::Queue => {
                let raw: RawQueue = self.get("me/player/queue")?;
                let items = songs(raw.queue, Some);
                one(items.len(), items)
            }
        }
    }

    /// Finds out where these songs were played from, and remembers it.
    fn gather(&self, plays: &[Play], now: u64) -> Result<Vec<Recent>, Error> {
        let known = self.recents();
        let mut names = recent::unnamed(plays, &known, now);
        {
            let unreadable = self.unreadable.lock().unwrap_or_else(|e| e.into_inner());
            names.retain(|uri| !unreadable.contains(uri));
        }
        let mut found = HashMap::new();
        // A few at a time: one after the other takes long, all at once is rude.
        for some in names.chunks(4) {
            let answers: Vec<_> = thread::scope(|scope| {
                let asked: Vec<_> = some.iter().map(|uri| scope.spawn(|| self.shelf(uri))).collect();
                asked.into_iter().map(|a| a.join().unwrap_or(Err(Error::Unreadable))).collect()
            });
            for (uri, answer) in some.iter().zip(answers) {
                match answer {
                    Ok(shelf) => drop(found.insert(uri.clone(), shelf)),
                    Err(Error::SignedOut) => return Err(Error::SignedOut),
                    Err(e) if e.pause(0).is_some() => {}
                    Err(_) => {
                        self.unreadable.lock().unwrap_or_else(|e| e.into_inner()).insert(uri.clone());
                    }
                }
            }
        }
        let recents = recent::gather(plays, &known, &found, now);
        self.recents.lock().unwrap_or_else(|e| e.into_inner()).clone_from(&recents);
        Ok(recents)
    }

    /// The name and the cover of a playlist, an album or an artist.
    pub fn shelf(&self, uri: &str) -> Result<Shelf, Error> {
        let shelf = if let Some(id) = uri.strip_prefix("spotify:playlist:") {
            let fields = net::encode("id,name,images,collaborative,owner(id,display_name),items(total),tracks(total)");
            match self.get::<RawPlaylist>(&format!("playlists/{id}?fields={fields}")).map(RawPlaylist::shelf) {
                Ok(Some(shelf)) if !shelf.name.is_empty() => Some(shelf),
                // Spotify's own mixes, which the API pretends not to know.
                Ok(_) | Err(Error::Status(400..=499, _) | Error::Unreadable) => {
                    let raw: RawPreview =
                        serde_json::from_slice(&self.net.preview(uri)?).map_err(|_| Error::Unreadable)?;
                    Some(raw.playlist(id))
                }
                Err(e) => return Err(e),
            }
        } else if let Some(id) = uri.strip_prefix("spotify:artist:") {
            self.get::<RawArtist>(&format!("artists/{id}"))?.shelf()
        } else if let Some(id) = uri.strip_prefix("spotify:album:") {
            self.get::<RawAlbum>(&format!("albums/{id}"))?.shelf()
        } else {
            None
        };
        shelf.filter(|s| !s.name.is_empty()).ok_or(Error::Unreadable)
    }

    pub fn recents(&self) -> Vec<Recent> {
        self.recents.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Takes over what was remembered at the last start, unless this run knows more.
    pub fn recall(&self, places: Vec<Recent>, songs: Vec<Item>) {
        let mut recents = self.recents.lock().unwrap_or_else(|e| e.into_inner());
        if recents.is_empty() {
            *recents = places;
        }
        let mut diary = self.diary.lock().unwrap_or_else(|e| e.into_inner());
        if diary.is_empty() {
            let song = |item| if let Item::Track(track) = item { Some(track) } else { None };
            *diary = songs.into_iter().filter_map(song).collect();
        }
    }

    /// Whether Spotify told what was played, now or at an earlier start.
    pub fn remembers(&self) -> bool {
        !self.diary.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    pub fn playback(&self) -> Result<Option<RawPlayback>, Error> {
        let body = self.call(Method::Get, "me/player", None)?;
        if body.is_empty() {
            return Ok(None);
        }
        serde_json::from_slice(&body).map(Some).map_err(|_| Error::Unreadable)
    }

    pub fn devices(&self) -> Result<Vec<Device>, Error> {
        let raw: RawDevices = self.get("me/player/devices")?;
        Ok(raw.devices.into_iter().filter_map(RawDevice::device).collect())
    }

    pub fn start(&self, start: &Start, device: Option<&str>) -> Result<(), Error> {
        let body = match start {
            Start::Context { uri, at: Some(At::Row(row)) } => {
                json!({ "context_uri": uri, "offset": { "position": row } })
            }
            Start::Context { uri, at: Some(At::Song(song)) } => {
                json!({ "context_uri": uri, "offset": { "uri": &**song } })
            }
            Start::Context { uri, at: None } => json!({ "context_uri": uri }),
            Start::Songs(uris) => json!({ "uris": uris.iter().map(|u| &**u).collect::<Vec<_>>() }),
        };
        self.act(Method::Put, &with_device("me/player/play", device), Some(body))
    }

    /// Plays a song from inside its album, for players that refuse a bare song.
    pub fn start_in_album(&self, song: &str, album: &str, device: Option<&str>) -> Result<(), Error> {
        let body = json!({ "context_uri": format!("spotify:album:{album}"), "offset": { "uri": song } });
        self.act(Method::Put, &with_device("me/player/play", device), Some(body))
    }

    pub fn resume(&self, device: Option<&str>) -> Result<(), Error> {
        self.act(Method::Put, &with_device("me/player/play", device), None)
    }

    pub fn pause(&self) -> Result<(), Error> {
        self.act(Method::Put, "me/player/pause", None)
    }

    pub fn next(&self) -> Result<(), Error> {
        self.act(Method::Post, "me/player/next", None)
    }

    pub fn previous(&self) -> Result<(), Error> {
        self.act(Method::Post, "me/player/previous", None)
    }

    pub fn seek(&self, ms: u64) -> Result<(), Error> {
        self.act(Method::Put, &format!("me/player/seek?position_ms={ms}"), None)
    }

    pub fn volume(&self, percent: u8) -> Result<(), Error> {
        self.act(Method::Put, &format!("me/player/volume?volume_percent={}", percent.min(100)), None)
    }

    pub fn shuffle(&self, on: bool) -> Result<(), Error> {
        self.act(Method::Put, &format!("me/player/shuffle?state={on}"), None)
    }

    pub fn repeat(&self, mode: Repeat) -> Result<(), Error> {
        self.act(Method::Put, &format!("me/player/repeat?state={}", mode.word()), None)
    }

    pub fn transfer(&self, device: &str) -> Result<(), Error> {
        self.act(Method::Put, "me/player", Some(json!({ "device_ids": [device] })))
    }

    pub fn account(&self) -> Result<Account, Error> {
        let raw: RawAccount = self.get("me")?;
        if raw.id.is_empty() {
            return Err(Error::Unreadable);
        }
        let id = Text::from(raw.id);
        *self.who.lock().unwrap_or_else(|e| e.into_inner()) = Some(id.clone());
        Ok(Account { id, changes: self.may_change(), follows: self.may_follow() })
    }

    fn may_change(&self) -> bool {
        !auth::CHANGE.iter().any(|scope| self.session.lacks(scope))
    }

    fn may_follow(&self) -> bool {
        !auth::FOLLOW.iter().any(|scope| self.session.lacks(scope))
    }

    /// Goes on with what an earlier session of the same account knew, if both were asked whose they are.
    pub fn succeed(&self, before: &Self) {
        let who = |api: &Self| api.who.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if who(before).is_some() && who(before) == who(self) {
            let diary = before.diary.lock().unwrap_or_else(|e| e.into_inner()).clone();
            self.recall(before.recents(), diary.into_iter().map(Item::Track).collect());
        }
    }

    /// Carries out a change. A new playlist is returned.
    pub fn change(&self, change: &Change) -> Result<Option<Shelf>, Error> {
        self.session.token(None)?;
        if !self.may_change() {
            return Err(Error::Permission);
        }
        match change {
            Change::Add { to, song, at } => {
                let mut body = json!({ "uris": [&**song] });
                if let Some(at) = at {
                    body["position"] = json!(at);
                }
                self.act(Method::Post, &format!("playlists/{to}/items"), Some(body))?;
            }
            Change::Remove { from, song, at } => {
                let song = self.there(from, song, *at)?;
                // With its place, or every copy of it would go.
                let body = json!({ "items": [{ "uri": song, "positions": [at] }] });
                self.act(Method::Delete, &format!("playlists/{from}/items"), Some(body))?;
            }
            Change::Move { list, song, from, to } => {
                self.there(list, song, *from)?;
                // Spotify counts the place before the song is taken away.
                let before = if to > from { to + 1 } else { *to };
                let body = json!({ "range_start": from, "range_length": 1, "insert_before": before });
                self.act(Method::Put, &format!("playlists/{list}/items"), Some(body))?;
            }
            Change::Rename { list, name } => {
                self.act(Method::Put, &format!("playlists/{list}"), Some(json!({ "name": &**name })))?;
            }
            Change::Create { name } => {
                let body = json!({ "name": &**name, "public": false });
                let raw: RawPlaylist = serde_json::from_slice(&self.call(Method::Post, "me/playlists", Some(&body))?)
                    .map_err(|_| Error::Unreadable)?;
                return raw.shelf().map(Some).ok_or(Error::Unreadable);
            }
        }
        Ok(None)
    }

    /// Makes sure that the song still has this place, because the playlist may have been changed on
    /// another device. Returns the name that the playlist knows it by, which is another one if Spotify
    /// plays a different copy in this country.
    fn there(&self, list: &str, song: &str, at: usize) -> Result<String, Error> {
        let fields = net::encode("items(item(uri,linked_from(uri)),track(uri,linked_from(uri)))");
        let page: RawPage<RawPlaceItem> =
            self.get(&format!("playlists/{list}/items?limit=1&offset={at}&fields={fields}"))?;
        let found = page.items.into_iter().flatten().next().and_then(|raw| raw.item.or(raw.track));
        match found {
            Some(found) if found.uri == song => Ok(found.linked_from.map_or(found.uri, |original| original.uri)),
            _ => Err(Error::Changed),
        }
    }

    pub fn enqueue(&self, uri: &str) -> Result<(), Error> {
        self.act(Method::Post, &format!("me/player/queue?uri={}", net::encode(uri)), None)
    }

    pub fn save(&self, uri: &str, saved: bool) -> Result<(), Error> {
        if uri.starts_with("spotify:artist:") {
            self.session.token(None)?;
            if !self.may_follow() {
                return Err(Error::Permission);
            }
        }
        let method = if saved { Method::Put } else { Method::Delete };
        self.act(method, &format!("me/library?uris={}", net::encode(uri)), None)
    }

    pub fn saved(&self, uri: &str) -> Result<bool, Error> {
        let answer: Vec<bool> = self.get(&format!("me/library/contains?uris={}", net::encode(uri)))?;
        answer.first().copied().ok_or(Error::Unreadable)
    }
}

fn with_device(path: &str, device: Option<&str>) -> String {
    device.map_or_else(|| path.to_owned(), |d| format!("{path}?device_id={}", net::encode(d)))
}

/// Endpoints that plausibly share a quota: `albums/x/tracks` counts as `GET albums`.
fn group(method: Method, path: &str) -> String {
    let path = path.split('?').next().unwrap_or(path);
    let depth = if path.starts_with("me/") { 3 } else { 1 };
    let name: Vec<_> = path.split('/').take(depth).collect();
    format!("{method:?} {}", name.join("/"))
}

/// The latest first.
fn plays(raw: RawPlays) -> Vec<Play> {
    let mut plays: Vec<_> = raw
        .items
        .into_iter()
        .flatten()
        .filter_map(|play| {
            let track = play.track?;
            Some(Play {
                album: track.album.clone().and_then(RawAlbum::shelf),
                track: track.into(),
                context: play.context.and_then(|c| recent::context(&c.uri)),
                at: recent::seconds(&play.played_at)?,
            })
        })
        .collect();
    plays.sort_by_key(|play| std::cmp::Reverse(play.at));
    plays
}

/// How Spotify says that the user hasn't allowed something.
fn not_allowed(why: &str) -> bool {
    let why = why.to_ascii_lowercase();
    why.contains("client scope") || why.contains("permissions missing")
}

fn songs<T>(raw: Vec<Option<T>>, pick: impl Fn(T) -> Option<RawTrack>) -> Vec<Item> {
    raw.into_iter().map(|r| Item::Track(r.and_then(&pick).map_or_else(Track::missing, Track::from))).collect()
}

fn on_album(items: Vec<Item>, album: &Shelf) -> Vec<Item> {
    items
        .into_iter()
        .map(|item| match item {
            Item::Track(track) => Item::Track(track.on(album)),
            other => other,
        })
        .collect()
}

/// Holes become a row that says so. Dropping them would leave the list short, and its last
/// rows would look as if they were still loading.
fn shelves<T>(raw: Vec<Option<T>>, shelf: impl Fn(T) -> Option<Shelf>) -> Vec<Item> {
    raw.into_iter().map(|r| Item::Shelf(r.and_then(&shelf).unwrap_or_else(Shelf::missing))).collect()
}

/// For search results, where a hole means nothing.
fn found<T>(raw: Vec<Option<T>>, shelf: impl Fn(T) -> Option<Shelf>) -> Vec<Item> {
    raw.into_iter().flatten().filter_map(shelf).map(Item::Shelf).collect()
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Problem {
    message: String,
    reason: String,
}

fn problem(body: &[u8]) -> Problem {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Outer {
        error: Problem,
    }
    let mut problem = serde_json::from_slice::<Outer>(body).unwrap_or_default().error;
    problem.message = problem.message.chars().filter(|c| !c.is_control()).take(140).collect();
    problem
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_groups_keep_unrelated_calls_working() {
        assert_eq!(group(Method::Get, "albums/abc/tracks?limit=50"), "Get albums");
        assert_eq!(group(Method::Put, "me/player/volume?volume_percent=3"), "Put me/player/volume");
        assert_eq!(group(Method::Get, "me/tracks?limit=50"), "Get me/tracks");
        assert_ne!(group(Method::Get, "me/library"), group(Method::Put, "me/library"));
    }

    #[test]
    fn problems_are_read_and_cleaned() {
        let p = problem(br#"{"error":{"status":429,"message":"Too\u0007 many","reason":"QUOTA_EXCEEDED"}}"#);
        assert_eq!((p.message.as_str(), p.reason.as_str()), ("Too many", "QUOTA_EXCEEDED"));
        assert_eq!(problem(b"<html>").message, "");
    }
}
