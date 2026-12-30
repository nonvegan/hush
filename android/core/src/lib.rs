//! The door between the Android app and what it shares with the desktop program: signing in, talking to
//! Spotify, the encrypted lists and covers, and what is playing. The app itself only draws.

use hush::api::{self, At, Source, Start, Tab};
use hush::config::{Config, Paths, valid_client_id};
use hush::engine::{self, Attention, Cmd, CoverFiles, Engine, Job, Msg};
use hush::lyrics;
use hush::model::{self, Item, Kind, Text};
use hush::net::{Error, Net};
use hush::secret::Vault;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

uniffi::setup_scaffolding!();

/// Android's keystore, as the app wraps it.
#[uniffi::export(with_foreign)]
pub trait Keychain: Send + Sync {
    fn get(&self, name: String) -> Option<String>;
    fn set(&self, name: String, value: String) -> bool;
    fn remove(&self, name: String);
}

struct Keys(Arc<dyn Keychain>);

impl hush::secret::Keychain for Keys {
    fn get(&self, name: &str) -> Option<String> {
        self.0.get(name.into())
    }

    fn set(&self, name: &str, value: &str) -> bool {
        self.0.set(name.into(), value.into())
    }

    fn remove(&self, name: &str) {
        self.0.remove(name.into());
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum Listing {
    Liked,
    Albums,
    Playlists,
    /// Where the last songs were played from.
    Recent,
    /// The same places, those with the most songs first.
    Often,
    TopSongs,
    TopArtists,
    Queue,
    Playlist {
        id: String,
    },
    Album {
        id: String,
    },
    Artist {
        id: String,
    },
    SearchSongs {
        query: String,
    },
    SearchAlbums {
        query: String,
    },
    SearchArtists {
        query: String,
    },
    SearchPlaylists {
        query: String,
    },
}

impl From<Listing> for Source {
    fn from(list: Listing) -> Self {
        match list {
            Listing::Liked => Self::Liked,
            Listing::Albums => Self::Albums,
            Listing::Playlists => Self::Playlists,
            Listing::Recent => Self::Recent,
            Listing::Often => Self::Often,
            Listing::TopSongs => Self::TopSongs,
            Listing::TopArtists => Self::TopArtists,
            Listing::Queue => Self::Queue,
            Listing::Playlist { id } => Self::Playlist(id.into()),
            Listing::Album { id } => Self::Album(id.into()),
            Listing::Artist { id } => Self::Artist(id.into()),
            Listing::SearchSongs { query } => Self::Search(query.into(), Tab::Songs),
            Listing::SearchAlbums { query } => Self::Search(query.into(), Tab::Albums),
            Listing::SearchArtists { query } => Self::Search(query.into(), Tab::Artists),
            Listing::SearchPlaylists { query } => Self::Search(query.into(), Tab::Playlists),
        }
    }
}

impl Listing {
    /// Nothing for the lists that the app doesn't show.
    fn of(source: Source) -> Option<Self> {
        Some(match source {
            Source::Liked => Self::Liked,
            Source::Albums => Self::Albums,
            Source::Playlists => Self::Playlists,
            Source::Recent => Self::Recent,
            Source::Often => Self::Often,
            Source::Played => return None,
            Source::TopSongs => Self::TopSongs,
            Source::TopArtists => Self::TopArtists,
            Source::Queue => Self::Queue,
            Source::Playlist(id) => Self::Playlist { id: id.to_string() },
            Source::Album(id) => Self::Album { id: id.to_string() },
            Source::Artist(id) => Self::Artist { id: id.to_string() },
            Source::Search(query, tab) => {
                let query = query.to_string();
                match tab {
                    Tab::Songs => Self::SearchSongs { query },
                    Tab::Albums => Self::SearchAlbums { query },
                    Tab::Artists => Self::SearchArtists { query },
                    Tab::Playlists => Self::SearchPlaylists { query },
                }
            }
        })
    }
}

/// Addresses of the same picture: about 64, 300 and 640 pixels wide.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Cover {
    pub small: String,
    pub large: String,
    pub full: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Named {
    pub name: String,
    pub id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Song {
    pub uri: String,
    pub name: String,
    pub by: String,
    pub artists: Vec<Named>,
    pub album: Option<Named>,
    pub cover: Option<Cover>,
    pub ms: u64,
    pub explicit: bool,
    pub playable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum PlaceKind {
    Album,
    Artist,
    Playlist,
    Liked,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Place {
    pub kind: PlaceKind,
    /// Empty for something that Spotify lists but doesn't describe.
    pub id: String,
    pub name: String,
    pub detail: String,
    pub cover: Option<Cover>,
    pub count: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Entry {
    Song { song: Song },
    Place { place: Place },
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Player {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Repeat {
    Off,
    All,
    One,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct Playing {
    pub song: Option<Song>,
    pub playing: bool,
    /// Where it is at the moment this was made.
    pub ms: u64,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// The name of what it comes out of.
    pub device: Option<String>,
    /// The URI of the list that plays.
    pub context: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Line {
    pub ms: u64,
    pub words: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Words {
    Timed { lines: Vec<Line> },
    Plain { lines: Vec<String> },
    Instrumental,
    Unknown,
    Failed { why: String },
}

#[derive(Clone, Debug, uniffi::Enum)]
// They live for a moment only.
#[allow(clippy::large_enum_variant)]
pub enum Event {
    /// Open this in a browser.
    SignInLink {
        url: String,
    },
    SignInFailed {
        why: String,
    },
    SignedIn,
    SignedOut,
    /// `old` was kept from an earlier time, and what Spotify says now is on its way.
    Rows {
        list: Listing,
        offset: u64,
        total: u64,
        rows: Vec<Entry>,
        old: bool,
    },
    RowsFailed {
        list: Listing,
        offset: u64,
        why: String,
        /// The user hasn't allowed this yet. Signing in again asks for it.
        permission: bool,
    },
    Now {
        now: Playing,
    },
    Players {
        players: Vec<Player>,
    },
    /// Nothing to play on.
    PickPlayer,
    Saved {
        uri: String,
        saved: bool,
        /// Why it couldn't be changed.
        trouble: Option<String>,
    },
    Queued,
    Lyrics {
        uri: String,
        words: Words,
    },
    /// The picture of an artist, after `portrait`.
    Portrait {
        id: String,
        cover: Cover,
    },
    Problem {
        why: String,
    },
}

#[derive(Clone, Debug, uniffi::Enum)]
pub enum Order {
    Resume,
    Pause,
    Next,
    Previous,
    /// One further down the queue.
    Skip {
        songs: u32,
    },
    Seek {
        ms: u64,
    },
    Shuffle {
        on: bool,
    },
    Repeat {
        repeat: Repeat,
    },
    /// Plays a whole list, from one of its songs if that is given.
    PlayList {
        list: Listing,
        song: Option<Song>,
    },
    /// Plays these, then more of the liked songs from `liked` on.
    PlaySongs {
        uris: Vec<String>,
        album: Option<String>,
        liked: Option<u64>,
    },
    Enqueue {
        uri: String,
    },
    MoveTo {
        player: String,
    },
    FindPlayers,
    Refresh,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Settings {
    pub client_id: String,
    /// Whether LRCLIB may be asked for lyrics. It isn't Spotify, so the user decides.
    pub lyrics: bool,
    /// Keeps lists and covers for the next start, encrypted.
    pub keep: bool,
}

#[derive(uniffi::Object)]
pub struct Core {
    engine: Mutex<Engine>,
    inbox: Mutex<Receiver<Msg>>,
    covers: CoverFiles,
    paths: Paths,
    config: Mutex<Config>,
    #[cfg(feature = "mock")]
    _mock: hush::mock::Mock,
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

#[uniffi::export]
impl Core {
    /// `folder` belongs to the app alone. Nothing of it may be in a backup.
    #[uniffi::constructor]
    pub fn new(folder: String, keychain: Arc<dyn Keychain>) -> Self {
        let paths = Paths::under(Path::new(&folder));
        let vault = Vault::with(paths.config.clone(), Arc::new(Keys(keychain)));
        #[cfg(feature = "mock")]
        let mock = hush::mock::Mock::start(hush::mock::covers(), Duration::ZERO);
        #[cfg(feature = "mock")]
        let net = Net::mock(mock.port);
        #[cfg(not(feature = "mock"))]
        let net = Net::new();
        let mut engine = Engine::new(net, vault, paths.clone(), || {});
        // Waiting for news must not keep everything else waiting.
        let inbox = std::mem::replace(&mut engine.inbox, mpsc::channel().1);
        Self {
            covers: engine.covers(),
            inbox: Mutex::new(inbox),
            engine: Mutex::new(engine),
            config: Mutex::new(paths.load()),
            paths,
            #[cfg(feature = "mock")]
            _mock: mock,
        }
    }

    /// Waits this long for something to happen.
    pub fn next(&self, patience_ms: u64) -> Option<Event> {
        let msg = lock(&self.inbox).recv_timeout(Duration::from_millis(patience_ms)).ok()?;
        event(msg)
    }

    /// Picks up the last session.
    pub fn resume(&self) {
        let config = lock(&self.config).clone();
        lock(&self.engine).resume(&config.client_id, !config.no_cache);
    }

    pub fn settings(&self) -> Settings {
        let config = lock(&self.config);
        Settings { client_id: config.client_id.clone(), lyrics: config.lyrics, keep: !config.no_cache }
    }

    pub fn set_lyrics(&self, on: bool) {
        self.change(|config| config.lyrics = on);
    }

    pub fn set_keep(&self, on: bool) {
        self.change(|config| config.no_cache = !on);
        lock(&self.engine).keep(on);
    }

    /// False if this can't be a Client ID.
    pub fn sign_in(&self, client_id: String) -> bool {
        let client_id = client_id.trim().to_owned();
        if !valid_client_id(&client_id) {
            return false;
        }
        self.change(|config| config.client_id.clone_from(&client_id));
        let keep = !lock(&self.config).no_cache;
        lock(&self.engine).sign_in(&client_id, keep);
        true
    }

    pub fn cancel_sign_in(&self) {
        lock(&self.engine).cancel_sign_in();
    }

    pub fn sign_out(&self) {
        lock(&self.engine).sign_out();
    }

    /// Asks for the rows of a list from `offset` on. Only the first of a page does anything.
    pub fn load(&self, list: Listing, offset: u64) {
        lock(&self.engine).load(Job::Chunk(list.into(), offset as usize));
    }

    /// How many rows come with one answer.
    pub fn page(&self, list: Listing) -> u64 {
        Source::from(list).page() as u64
    }

    pub fn ask_saved(&self, uri: String) {
        lock(&self.engine).load(Job::Saved(uri.into()));
    }

    pub fn save(&self, uri: String, saved: bool) {
        lock(&self.engine).load(Job::Save(uri.into(), saved));
    }

    pub fn lyrics(&self, song: Song) {
        lock(&self.engine).load(Job::Lyrics(Box::new(track(song))));
    }

    /// Asks for the picture of an artist. Songs only come with the name.
    pub fn portrait(&self, id: String) {
        lock(&self.engine).load(Job::Portrait(id.into()));
    }

    /// Nobody needs to know what plays while the app isn't on screen.
    pub fn seen(&self, seen: bool) {
        lock(&self.engine).attention(if seen { Attention::Focused } else { Attention::Hidden });
    }

    pub fn order(&self, order: Order) {
        let Some(cmd) = command(order) else { return };
        lock(&self.engine).send(cmd);
    }

    /// The file of a cover. Waits for the internet if it isn't kept.
    pub fn cover(&self, url: String) -> Option<Vec<u8>> {
        self.covers.get(&url).ok()
    }
}

impl Core {
    fn change(&self, how: impl FnOnce(&mut Config)) {
        let mut config = lock(&self.config);
        how(&mut config);
        let _ = self.paths.save(&config);
    }
}

fn command(order: Order) -> Option<Cmd> {
    Some(match order {
        Order::Resume => Cmd::Resume,
        Order::Pause => Cmd::Pause,
        Order::Next => Cmd::Next,
        Order::Previous => Cmd::Previous,
        Order::Skip { songs } => Cmd::Skip(songs as usize),
        Order::Seek { ms } => Cmd::Seek(ms),
        Order::Shuffle { on } => Cmd::Shuffle(on),
        Order::Repeat { repeat } => Cmd::Repeat(match repeat {
            Repeat::Off => api::Repeat::Off,
            Repeat::All => api::Repeat::All,
            Repeat::One => api::Repeat::One,
        }),
        Order::PlayList { list, song } => {
            let uri = Source::from(list).context()?;
            let album = song.as_ref().and_then(|song| song.album.as_ref()).map(|album| album.id.as_str().into());
            let at = song.map(|song| At::Song(song.uri.into()));
            Cmd::Start { start: Start::Context { uri, at }, album, more: None }
        }
        Order::PlaySongs { uris, album, liked } => Cmd::Start {
            start: Start::Songs(uris.into_iter().map(Into::into).collect()),
            album: album.map(Into::into),
            more: liked.map(|next| (Source::Liked, next as usize)),
        },
        Order::Enqueue { uri } => Cmd::Enqueue(uri.into()),
        Order::MoveTo { player } => Cmd::Transfer(player.into()),
        Order::FindPlayers => Cmd::Devices,
        Order::Refresh => Cmd::Refresh,
    })
}

fn event(msg: Msg) -> Option<Event> {
    Some(match msg {
        Msg::LoginLink(url) => Event::SignInLink { url },
        Msg::LoginFailed(why) => Event::SignInFailed { why },
        Msg::SignedIn(_) => Event::SignedIn,
        Msg::SignedOut => Event::SignedOut,
        Msg::Chunk(chunk) => Event::Rows {
            list: Listing::of(chunk.source)?,
            offset: chunk.offset as u64,
            total: chunk.total as u64,
            rows: chunk.items.into_iter().map(entry).collect(),
            old: chunk.old,
        },
        Msg::ChunkFailed(source, offset, why) => Event::RowsFailed {
            list: Listing::of(source)?,
            offset: offset as u64,
            permission: why == Error::Permission,
            why: why.to_string(),
        },
        Msg::Playing(now) => Event::Now { now: playing(now) },
        Msg::Devices(list) => Event::Players {
            players: list
                .into_iter()
                .map(|d| Player {
                    id: d.id.to_string(),
                    name: d.name.to_string(),
                    kind: d.kind.to_string(),
                    active: d.active,
                })
                .collect(),
        },
        Msg::PickDevice => Event::PickPlayer,
        Msg::Saved(uri, saved) => Event::Saved { uri: uri.to_string(), saved, trouble: None },
        Msg::SaveFailed(uri, saved, why) => {
            Event::Saved { uri: uri.to_string(), saved, trouble: Some(why.to_string()) }
        }
        Msg::Queued => Event::Queued,
        Msg::Lyrics(uri, found) => Event::Lyrics { uri: uri.to_string(), words: words(found) },
        Msg::Portrait(id, picture) => Event::Portrait { id: id.to_string(), cover: cover(picture) },
        Msg::Problem(why) => Event::Problem { why },
        // The app fetches covers itself, and there is no player of its own on a phone.
        Msg::Picture(_) | Msg::PictureFailed(..) | Msg::Player(_) => return None,
        // It can't change playlists yet.
        Msg::Account(_) | Msg::Changed(..) => return None,
    })
}

fn words(found: Result<lyrics::Lyrics, Error>) -> Words {
    match found {
        Ok(lyrics::Lyrics::Timed(lines)) => Words::Timed {
            lines: lines.into_iter().map(|line| Line { ms: line.ms, words: line.words.to_string() }).collect(),
        },
        Ok(lyrics::Lyrics::Plain(lines)) => Words::Plain { lines: lines.iter().map(Text::to_string).collect() },
        Ok(lyrics::Lyrics::Instrumental) => Words::Instrumental,
        Ok(lyrics::Lyrics::Unknown) => Words::Unknown,
        Err(why) => Words::Failed { why: why.to_string() },
    }
}

fn playing(now: engine::Playing) -> Playing {
    Playing {
        ms: now.position(),
        song: now.track.map(song),
        playing: now.playing,
        shuffle: now.shuffle,
        repeat: match now.repeat {
            api::Repeat::Off => Repeat::Off,
            api::Repeat::All => Repeat::All,
            api::Repeat::One => Repeat::One,
        },
        device: now.device.map(|name| name.to_string()),
        context: now.context.map(|uri| uri.to_string()),
    }
}

fn entry(item: Item) -> Entry {
    match item {
        Item::Track(track) => Entry::Song { song: song(track) },
        Item::Shelf(shelf) => Entry::Place {
            place: Place {
                kind: match shelf.kind {
                    Kind::Album => PlaceKind::Album,
                    Kind::Artist => PlaceKind::Artist,
                    Kind::Playlist => PlaceKind::Playlist,
                    Kind::Liked => PlaceKind::Liked,
                },
                id: shelf.id.to_string(),
                name: shelf.name.to_string(),
                detail: shelf.detail.to_string(),
                cover: shelf.cover.map(cover),
                count: shelf.count.map(|count| count as u64),
            },
        },
    }
}

fn cover(cover: model::Covers) -> Cover {
    Cover { small: cover.small.to_string(), large: cover.large.to_string(), full: cover.full.to_string() }
}

fn named(one: model::Named) -> Named {
    Named { name: one.name.to_string(), id: one.id.to_string() }
}

fn song(track: model::Track) -> Song {
    Song {
        uri: track.uri.to_string(),
        name: track.name.to_string(),
        by: track.by.to_string(),
        artists: track.artists.into_iter().map(named).collect(),
        album: track.album.map(named),
        cover: track.cover.map(cover),
        ms: track.ms,
        explicit: track.explicit,
        playable: track.playable,
    }
}

/// Enough of it to look for its lyrics.
fn track(song: Song) -> model::Track {
    let named = |one: Named| model::Named { name: one.name.into(), id: one.id.into() };
    model::Track {
        uri: song.uri.into(),
        name: song.name.into(),
        artists: song.artists.into_iter().map(named).collect(),
        by: song.by.into(),
        album: song.album.map(named),
        cover: None,
        ms: song.ms,
        added: "".into(),
        at: 0,
        from: None,
        explicit: song.explicit,
        playable: song.playable,
    }
}
