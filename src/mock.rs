//! A stand-in for Spotify on this computer, with a made-up library. For tests and
//! screenshots. Not part of a normal build.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, SystemTime};

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub bearer: Option<String>,
    pub body: String,
}

type Script = Box<dyn FnMut(&Request) -> Option<(u16, Vec<(String, String)>, Vec<u8>)> + Send>;

#[derive(Clone)]
pub struct Mock {
    pub port: u16,
    seen: Arc<Mutex<Vec<Request>>>,
    script: Arc<Mutex<Script>>,
    covers: Arc<Vec<Vec<u8>>>,
    delay: Duration,
    /// The number of the song that plays.
    song: Arc<AtomicUsize>,
    /// What was changed in the library.
    edits: Arc<Mutex<Edits>>,
}

#[derive(Default)]
struct Edits {
    /// The songs of a playlist that isn't as it was made up.
    songs: HashMap<String, Vec<usize>>,
    names: HashMap<String, String>,
    made: Vec<String>,
    gone: Vec<String>,
}

impl Edits {
    fn songs(&self, id: &str) -> Vec<usize> {
        let made_up = || {
            let i = number_of(id);
            (0..40 + i * 37 % 400).map(|n| n + i * 61).collect()
        };
        self.songs.get(id).cloned().unwrap_or_else(made_up)
    }

    fn playlist(&self, id: &str) -> Value {
        let mut list = playlist(number_of(id));
        list["id"] = id.into();
        list["items"]["total"] = self.songs(id).len().into();
        if self.made.iter().any(|made| made == id) {
            list["images"] = json!([]);
        }
        if let Some(name) = self.names.get(id) {
            list["name"] = name.as_str().into();
        }
        list
    }

    /// Everything in the library, the newest first.
    fn all(&self) -> Vec<String> {
        let made_up = (0..18).map(|i| format!("playlist{i}"));
        self.made.iter().rev().cloned().chain(made_up).filter(|id| !self.gone.contains(id)).collect()
    }

    /// Does what was asked for as Spotify would. Nothing if it isn't about a playlist, and an error for
    /// what Spotify refuses.
    fn change(&mut self, request: &Request, path: &[&str], query: &str) -> Option<Result<Value, ()>> {
        let body: Value = serde_json::from_str(&request.body).unwrap_or_default();
        let song = |uri: &Value| uri.as_str().unwrap_or_default().rsplit(':').next().map_or(0, number_of);
        let number = |name: &str| body[name].as_u64().map(|n| n as usize);
        Some(match (request.method.as_str(), path) {
            ("POST", ["me", "playlists"]) => {
                let id = format!("made{}", self.made.len());
                self.names.insert(id.clone(), body["name"].as_str()?.to_owned());
                self.songs.insert(id.clone(), vec![]);
                self.made.push(id.clone());
                Ok(self.playlist(&id))
            }
            ("PUT", ["playlists", id]) => {
                self.names.insert((*id).to_owned(), body["name"].as_str()?.to_owned());
                Ok(json!({}))
            }
            ("DELETE", ["me", "library"]) => {
                self.gone.push(crate::net::decode(query)?.rsplit_once("spotify:playlist:")?.1.to_owned());
                Ok(json!({}))
            }
            (method, ["playlists", id, "items"]) if method != "GET" => {
                let mut songs = self.songs(id);
                match method {
                    "POST" => {
                        let at = number("position").unwrap_or(songs.len());
                        let new: Vec<_> = body["uris"].as_array()?.iter().map(song).collect();
                        if at > songs.len() {
                            return Some(Err(()));
                        }
                        songs.splice(at..at, new);
                    }
                    "DELETE" => {
                        let item = &body["items"][0];
                        let at = item["positions"][0].as_u64()? as usize;
                        if songs.get(at) != Some(&song(&item["uri"])) {
                            return Some(Err(()));
                        }
                        songs.remove(at);
                    }
                    _ => {
                        let (from, before) = (number("range_start")?, number("insert_before")?);
                        if from >= songs.len() || before > songs.len() {
                            return Some(Err(()));
                        }
                        let moved = songs.remove(from);
                        songs.insert(if before > from { before - 1 } else { before }, moved);
                    }
                }
                self.songs.insert((*id).to_owned(), songs);
                Ok(json!({ "snapshot_id": "next" }))
            }
            _ => return None,
        })
    }
}

/// The number at the end of an id.
fn number_of(id: &str) -> usize {
    id.trim_start_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0)
}

const FIRST: [&str; 16] = [
    "Paper", "Slow", "Northern", "Glass", "Second", "Quiet", "Salt", "Hollow", "Early", "Copper", "Open", "Winter",
    "Lower", "Distant", "Plain", "Velvet",
];
const LAST: [&str; 15] = [
    "Harbour", "Light", "Rooms", "Machine", "Letters", "Field", "Signal", "Tide", "Window", "Orchard", "Static",
    "Avenue", "Weather", "Garden", "Hours",
];
const ARTISTS: [&str; 11] = [
    "Mara Quill",
    "The Low Rooms",
    "Otto & June",
    "Kestrel Avenue",
    "Ines Valdoro",
    "Pale Meridian",
    "Tomo Hayashida",
    "Saltworks",
    "Nadia Brandt",
    "Fjordlys",
    "Early Transit",
];
const PLAYLISTS: [&str; 18] = [
    "Morning, slowly",
    "Deep work",
    "Late train home",
    "Kitchen",
    "Rain on the window",
    "2019",
    "Running",
    "Piano only",
    "For Marta",
    "Sunday records",
    "New to me",
    "Focus, no words",
    "Dinner",
    "Long drives",
    "Old favourites",
    "Loud",
    "Summer in Porto",
    "Sleep",
];

/// Made-up lyrics, with a pause now and then.
fn words(i: usize) -> String {
    let (first, last) = (FIRST[i * 5 % 16].to_lowercase(), LAST[i * 7 % 15].to_lowercase());
    match i % 12 {
        11 => String::new(),
        0 | 5 => format!("And all the {first} {last} we never thought we would leave behind"),
        1 | 7 => format!("Oh, {first} {last}"),
        _ => format!("I keep the {first} {last} for you"),
    }
}

fn title(i: usize) -> String {
    format!("{} {}", FIRST[i * 7 % 16], LAST[(i * 11 + i / 16) % 15])
}

fn images(i: usize) -> Value {
    json!(
        [640, 300, 64]
            .map(|w| json!({ "url": format!("https://i.scdn.co/image/{}x{w}", i % 24), "width": w, "height": w }))
    )
}

fn artist(i: usize) -> Value {
    json!({ "id": format!("artist{}", i % 11), "name": ARTISTS[i % 11], "type": "artist", "images": images(i) })
}

fn album(i: usize) -> Value {
    json!({
        "id": format!("album{i}"), "name": title(i * 3 + 5), "type": "album", "album_type": "album",
        "images": images(i), "artists": [artist(i)], "release_date": format!("{}-03-01", 1998 + i * 5 % 28), "total_tracks": 11,
    })
}

fn track(i: usize) -> Value {
    let mut artists = vec![artist(i / 3)];
    if i % 5 == 2 {
        artists.push(artist(i / 3 + 4));
    }
    json!({
        "id": format!("track{i}"), "uri": format!("spotify:track:track{i}"), "name": title(i), "type": "track",
        "duration_ms": 131_000 + i * 7919 % 190_000, "explicit": i % 9 == 4, "artists": artists, "album": album(i / 3),
    })
}

fn date(i: usize) -> String {
    format!("{}-{:02}-{:02}T10:00:00Z", 2026 - i / 336, 12 - i / 28 % 12, 28 - i % 28)
}

/// So many seconds before the first question, the way Spotify writes it. What was played then stays
/// played then, however often it is asked for.
fn earlier(seconds: u64) -> String {
    static FIRST_ASKED: OnceLock<u64> = OnceLock::new();
    let first =
        *FIRST_ASKED.get_or_init(|| SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs());
    let now = first - seconds;
    let (days, clock) = ((now / 86_400) as i64 + 719_468, now % 86_400);
    let era = days / 146_097;
    let day = days % 146_097;
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let rest = day - (365 * year + year / 4 - year / 100);
    let month = (5 * rest + 2) / 153;
    let (d, m) = (rest - (153 * month + 2) / 5 + 1, if month < 10 { month + 3 } else { month - 9 });
    let y = era * 400 + year + i64::from(m <= 2);
    format!("{y}-{m:02}-{d:02}T{:02}:{:02}:{:02}.250Z", clock / 3600, clock / 60 % 60, clock % 60)
}

/// What was played, from all kinds of places.
fn played(n: usize) -> Value {
    let from = [
        "playlist:playlist2",
        "playlist:playlist2",
        "playlist:playlist2",
        "album:album9",
        "album:album9",
        "playlist:playlist13",
        "artist:artist3",
        "user:you:collection",
        "user:you:collection",
        "playlist:playlist6",
        "album:album20",
        "playlist:secret",
        "playlist:playlist0",
        "artist:artist7",
        "album:album31",
        "playlist:playlist16",
    ];
    let place = from[(n / 2).min(from.len() - 1)];
    let mut song = track(n * 13 + 4);
    if let Some(i) = place.strip_prefix("album:album") {
        song["album"] = album(i.parse().unwrap());
        song["artists"] = song["album"]["artists"].clone();
    }
    json!({ "track": song, "played_at": earlier((n * n * 60 + n * 200 + 100) as u64), "context": { "uri": format!("spotify:{place}") } })
}

/// Fifty songs that say little: some from nowhere, and all others from one playlist.
pub fn one_sided() -> Vec<u8> {
    let play = |n: usize| {
        let mut play = played(n);
        play["context"] = if n < 20 { Value::Null } else { json!({ "uri": "spotify:playlist:playlist2" }) };
        play["played_at"] = earlier(n as u64 * 170 + 60).into();
        play
    };
    json!({ "items": (0..50).map(play).collect::<Vec<_>>() }).to_string().into_bytes()
}

fn playlist(i: usize) -> Value {
    json!({
        "id": format!("playlist{i}"), "name": PLAYLISTS[i % 18], "images": images(i + 5),
        // The last one belongs to somebody else.
        "owner": { "id": if i % 18 == 17 { "somebody" } else { "you" }, "display_name": "you" }, "items": { "total": 40 + i * 37 % 400 },
    })
}

impl Mock {
    pub fn start(covers: Vec<Vec<u8>>, delay: Duration) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mock = Self {
            port: listener.local_addr().unwrap().port(),
            seen: Arc::default(),
            script: Arc::new(Mutex::new(Box::new(|_| None))),
            covers: Arc::new(covers),
            delay,
            song: Arc::new(AtomicUsize::new(4)),
            edits: Arc::default(),
        };
        let shared = mock.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mock = shared.clone();
                thread::spawn(move || mock.serve(stream));
            }
        });
        mock
    }

    /// Answers requests before the made-up library does.
    pub fn script(&self, f: impl FnMut(&Request) -> Option<(u16, Vec<(String, String)>, Vec<u8>)> + Send + 'static) {
        *self.script.lock().unwrap() = Box::new(f);
    }

    /// Changes a playlist as another device would.
    pub fn edit(&self, id: &str, songs: Vec<usize>) {
        self.edits.lock().unwrap().songs.insert(id.to_owned(), songs);
    }

    pub fn seen(&self) -> Vec<Request> {
        self.seen.lock().unwrap().clone()
    }

    fn serve(&self, stream: TcpStream) -> Option<()> {
        stream.set_nodelay(true).ok()?;
        let mut writer = stream.try_clone().ok()?;
        let mut reader = BufReader::new(stream);
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).ok().filter(|n| *n > 0)?;
            let mut parts = line.split_whitespace();
            let (method, path) = (parts.next()?.to_owned(), parts.next()?.trim_start_matches('/').to_owned());
            let (mut length, mut bearer) = (0, None);
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).ok()?;
                let Some((name, value)) = header.trim().split_once(':') else { break };
                match name.to_ascii_lowercase().as_str() {
                    "content-length" => length = value.trim().parse().ok()?,
                    "authorization" => bearer = value.trim().strip_prefix("Bearer ").map(str::to_owned),
                    _ => {}
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).ok()?;
            let request = Request { method, path, bearer, body: String::from_utf8_lossy(&body).into_owned() };
            self.seen.lock().unwrap().push(request.clone());
            thread::sleep(self.delay);
            let scripted = (self.script.lock().unwrap())(&request);
            let (status, headers, body) = scripted.unwrap_or_else(|| self.answer(&request));
            let mut head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n", body.len());
            for (name, value) in headers {
                head.push_str(&format!("{name}: {value}\r\n"));
            }
            head.push_str("\r\n");
            writer.write_all(head.as_bytes()).ok()?;
            writer.write_all(&body).ok()?;
        }
    }

    fn answer(&self, request: &Request) -> (u16, Vec<(String, String)>, Vec<u8>) {
        let (path, query) = request.path.split_once('?').unwrap_or((&request.path, ""));
        let number = |name: &str, default: usize| {
            query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('=')?.parse().ok()).unwrap_or(default)
        };
        let (limit, offset) = (number("limit", 20), number("offset", 0));
        let song = self.song.load(Ordering::Relaxed);
        let page = |total: usize, make: &dyn Fn(usize) -> Value| {
            let items: Vec<_> = (offset..(offset + limit).min(total)).map(make).collect();
            json!({ "items": items, "total": total, "limit": limit, "offset": offset })
        };
        if path == "accounts.spotify.com/api/token" {
            let body = json!({ "access_token": "access-1", "refresh_token": "refresh-2", "expires_in": 3600 });
            return (200, vec![], body.to_string().into_bytes());
        }
        if let Some(name) = path.strip_prefix("i.scdn.co/image/") {
            let index: usize = name.split('x').next().and_then(|n| n.parse().ok()).unwrap_or(0);
            return match self.covers.get(index % self.covers.len().max(1)) {
                Some(cover) => (200, vec![], cover.clone()),
                None => (404, vec![], vec![]),
            };
        }
        // The one playlist that the API doesn't know.
        if path == "open.spotify.com/oembed" && query.ends_with("secret") {
            let body = json!({ "title": "Rainy Day Mix", "thumbnail_url": "https://i.scdn.co/image/5x300" });
            return (200, vec![], body.to_string().into_bytes());
        }
        if path == "lrclib.net/api/get" {
            let line = |i: usize| format!("[{:02}:{:02}.00] {}", i * 4 / 60, i * 4 % 60, words(i));
            let text: Vec<_> = (3..52).map(line).collect();
            return (200, vec![], json!({ "syncedLyrics": text.join("\n") }).to_string().into_bytes());
        }
        let Some(path) = path.strip_prefix("api.spotify.com/v1/") else { return (404, vec![], vec![]) };
        let parts: Vec<_> = path.split('/').collect();
        let mut edits = self.edits.lock().unwrap();
        match edits.change(request, &parts, query) {
            Some(Ok(done)) => return (200, vec![], done.to_string().into_bytes()),
            Some(Err(())) => {
                let no = json!({ "error": { "status": 400, "message": "Index out of bounds" } });
                return (400, vec![], no.to_string().into_bytes());
            }
            None => {}
        }
        let body = match parts.as_slice() {
            ["me"] => json!({ "id": "you", "display_name": "you" }),
            ["me", "tracks"] => {
                page(1284, &|i| json!({ "track": track(i), "added_at": earlier(9_000 + i as u64 * 40_000) }))
            }
            ["me", "albums"] => page(63, &|i| json!({ "album": album(i) })),
            ["me", "playlists"] => {
                let all = edits.all();
                page(all.len(), &|i| edits.playlist(&all[i]))
            }
            ["playlists", id, "items"] => {
                let songs = edits.songs(id);
                page(songs.len(), &|n| json!({ "item": track(songs[n]), "added_at": date(n * 3) }))
            }
            ["albums", id] => {
                let i: usize = id.trim_start_matches("album").parse().unwrap_or(0);
                let mut body = album(i);
                let songs = (0..11).map(|n| track(i * 3 + n * 17)).map(|mut t| {
                    t["album"] = Value::Null;
                    t["artists"] = json!([artist(i)]);
                    t
                });
                body["tracks"] = json!({ "items": songs.collect::<Vec<_>>(), "total": 11 });
                body
            }
            ["playlists", id] if id.starts_with("playlist") || id.starts_with("made") => edits.playlist(id),
            ["artists", id] => artist(id.trim_start_matches("artist").parse().unwrap_or(0)),
            ["me", "player", "recently-played"] => json!({ "items": (0..50).map(played).collect::<Vec<_>>() }),
            ["me", "top", "tracks"] => page(50, &|i| track(i * 29 + 4)),
            ["me", "top", "artists"] => page(11, &|i| artist(i * 3 + 1)),
            ["artists", id, "albums"] => {
                // Every eleventh album is by the same artist.
                let by = number_of(id);
                let (total, first) = match query.split('&').find_map(|p| p.strip_prefix("include_groups=")) {
                    Some("album,single,compilation") => (30, 0),
                    Some("album") => (3, 0),
                    Some("single") => (27, 3),
                    Some("appears_on") => (14, 30),
                    _ => (0, 0),
                };
                page(total, &|i| {
                    let mut album = album(by + (first + i) * 11 + usize::from(first == 30));
                    if (3..30).contains(&(first + i)) {
                        album["album_type"] = "single".into();
                        album["total_tracks"] = (if (first + i) % 4 == 0 { 5 } else { 1 }).into();
                    }
                    album
                })
            }
            ["search"] if query.starts_with("q=artist%3A") => {
                let name = crate::net::decode(query).unwrap_or_default();
                let by = ARTISTS.iter().position(|artist| name.contains(artist)).unwrap_or(0);
                // The last one is by somebody else with the same name.
                json!({ "tracks": page(10, &|i| track(if i == 9 { by * 3 + 4 } else { (by + i * 11) * 3 })) })
            }
            ["search"] => json!({
                "tracks": page(240, &|i| track(i * 3 + 7)), "albums": page(40, &|i| album(i + 9)),
                "artists": page(11, &artist),
                "playlists": { "total": 30, "items": [null, playlist(2), null, playlist(4)] },
            }),
            ["me", "player"] if request.method == "GET" => json!({
                "device": { "id": "dev1", "name": "Living room", "type": "Speaker", "is_active": true, "volume_percent": 62 },
                "repeat_state": "off", "shuffle_state": true, "is_playing": true, "progress_ms": 83_000, "item": track(song),
                "context": { "uri": "spotify:playlist:playlist2" },
            }),
            ["me", "player", "devices"] => json!({ "devices": [
                { "id": "dev1", "name": "Living room", "type": "Speaker", "is_active": true, "volume_percent": 62 },
                { "id": "dev2", "name": "Phone", "type": "Smartphone", "is_active": false, "volume_percent": 100 },
                { "id": "dev3", "name": crate::soloist::device(), "type": "Computer", "is_active": false, "volume_percent": 40 },
                { "id": "dev4", "name": "TV", "type": "TV", "is_active": false, "is_restricted": true },
            ] }),
            ["me", "player", "queue"] if request.method == "GET" => {
                json!({ "currently_playing": track(song), "queue": (song + 1..song + 21).map(track).collect::<Vec<_>>() })
            }
            ["me", "following"] if query.contains("after=") => {
                json!({ "artists": { "items": [artist(8)], "total": 4, "cursors": { "after": null } } })
            }
            ["me", "following"] => json!({ "artists": {
                "items": [artist(1), artist(3), artist(7)], "total": 4, "cursors": { "after": "artist7" },
            } }),
            ["me", "library", "contains"] => json!([true]),
            ["me", "player", "next"] => {
                self.song.store(song + 1, Ordering::Relaxed);
                return (204, vec![], vec![]);
            }
            ["me", "player", "previous"] => {
                self.song.store(song.saturating_sub(1), Ordering::Relaxed);
                return (204, vec![], vec![]);
            }
            ["me", ..] if request.method != "GET" => return (204, vec![], vec![]),
            _ => {
                return (
                    404,
                    vec![],
                    json!({ "error": { "status": 404, "message": "Not found" } }).to_string().into_bytes(),
                );
            }
        };
        (200, vec![("Content-Type".into(), "application/json".into())], body.to_string().into_bytes())
    }
}

/// Made-up cover art: two shapes on a coloured ground.
pub fn covers() -> Vec<Vec<u8>> {
    let colours: [[f32; 3]; 8] = [
        [196.0, 84.0, 58.0],
        [44.0, 84.0, 110.0],
        [226.0, 178.0, 84.0],
        [70.0, 98.0, 74.0],
        [52.0, 48.0, 66.0],
        [186.0, 150.0, 140.0],
        [120.0, 60.0, 84.0],
        [88.0, 134.0, 150.0],
    ];
    let one = |n: usize| {
        const S: usize = 300;
        let (ground, a, b) = (colours[n % 8], colours[(n * 3 + 2) % 8], colours[(n * 5 + 5) % 8]);
        let mut rgb = Vec::with_capacity(S * S * 3);
        for i in 0..S * S {
            let (x, y) = ((i % S) as f32 / S as f32, (i / S) as f32 / S as f32);
            let disc =
                ((x - 0.3 - (n % 4) as f32 * 0.13).powi(2) + (y - 0.42).powi(2)).sqrt() < 0.22 + (n % 3) as f32 * 0.05;
            let slope = y > 0.62 + (n % 5) as f32 * 0.05 - x * ((n % 3) as f32 - 1.0) * 0.3;
            let c = if slope {
                b
            } else if disc {
                a
            } else {
                ground
            };
            rgb.extend(c.map(|v| (v * (1.04 - 0.16 * y)).min(255.0) as u8));
        }
        let mut out = Vec::new();
        jpeg_encoder::Encoder::new(&mut out, 88)
            .encode(&rgb, S as u16, S as u16, jpeg_encoder::ColorType::Rgb)
            .unwrap();
        out
    };
    (0..24).map(one).collect()
}
