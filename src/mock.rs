//! A stand-in for Spotify on this computer, with a made-up library. For tests and
//! screenshots. Not part of a normal build.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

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

fn playlist(i: usize) -> Value {
    json!({
        "id": format!("playlist{i}"), "name": PLAYLISTS[i % 18], "images": images(i + 5),
        "owner": { "display_name": "you" }, "items": { "total": 40 + i * 37 % 400 },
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
        if path == "lrclib.net/api/get" {
            let line = |i: usize| format!("[{:02}:{:02}.00] {}", i * 4 / 60, i * 4 % 60, words(i));
            let text: Vec<_> = (3..52).map(line).collect();
            return (200, vec![], json!({ "syncedLyrics": text.join("\n") }).to_string().into_bytes());
        }
        let Some(path) = path.strip_prefix("api.spotify.com/v1/") else { return (404, vec![], vec![]) };
        let body = match path.split('/').collect::<Vec<_>>().as_slice() {
            ["me", "tracks"] => page(1284, &|i| json!({ "track": track(i), "added_at": date(i) })),
            ["me", "albums"] => page(63, &|i| json!({ "album": album(i) })),
            ["me", "playlists"] => page(18, &playlist),
            ["playlists", id, "items"] => {
                let i: usize = id.trim_start_matches("playlist").parse().unwrap_or(0);
                page(40 + i * 37 % 400, &|n| json!({ "item": track(n + i * 61), "added_at": date(n * 3) }))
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
            ["artists", _, "albums"] => page(27, &album),
            ["search"] => json!({
                "tracks": page(240, &|i| track(i * 3 + 7)), "albums": page(40, &|i| album(i + 9)),
                "artists": page(11, &artist),
                "playlists": { "total": 30, "items": [null, playlist(2), null, playlist(4)] },
            }),
            ["me", "player"] if request.method == "GET" => json!({
                "device": { "id": "dev1", "name": "Living room", "type": "Speaker", "is_active": true, "volume_percent": 62 },
                "repeat_state": "off", "shuffle_state": true, "is_playing": true, "progress_ms": 83_000, "item": track(4),
                "context": { "uri": "spotify:playlist:playlist2" },
            }),
            ["me", "player", "devices"] => json!({ "devices": [
                { "id": "dev1", "name": "Living room", "type": "Speaker", "is_active": true, "volume_percent": 62 },
                { "id": "dev2", "name": "Phone", "type": "Smartphone", "is_active": false, "volume_percent": 100 },
                { "id": "dev3", "name": "Hush", "type": "Computer", "is_active": false, "volume_percent": 40 },
                { "id": "dev4", "name": "TV", "type": "TV", "is_active": false, "is_restricted": true },
            ] }),
            ["me", "player", "queue"] if request.method == "GET" => {
                json!({ "currently_playing": track(4), "queue": (5..25).map(track).collect::<Vec<_>>() })
            }
            ["me", "library", "contains"] => json!([true]),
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
