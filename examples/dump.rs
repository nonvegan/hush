//! Saves everything that Spotify's Web API tells Hush about your account to one file, as it
//! comes. It only reads. The file says a lot about you and isn't encrypted, so delete it when
//! you are done. It never holds a token.
//!
//!     cargo run --release --example dump -- spotify-api.json
//!
//! Hush has to close for it: both would renew the same session and lose it.

use hush::auth::Session;
use hush::config::Paths;
use hush::instance::{self, Claim};
use hush::net::{API, Body, Method, Net};
use hush::secret::Vault;
use serde_json::{Map, Value, json};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

/// Spotify doesn't say how much is too much, so this stays far below a normal day.
const REQUESTS: usize = 200;
/// Of one list. With 50 on each that is enough for a thousand.
const PAGES: usize = 20;

struct Dump {
    net: Net,
    session: Session,
    asked: usize,
    out: Map<String, Value>,
}

impl Dump {
    /// One answer, and the way to the next page. An error is worth saving too.
    fn get(&mut self, path: &str) -> Option<Value> {
        for attempt in 0..2 {
            if self.asked >= REQUESTS {
                println!("  --  {path}  (left out, that would be too many requests)");
                return None;
            }
            self.asked += 1;
            std::thread::sleep(Duration::from_millis(120));
            let answer = self
                .session
                .token(None)
                .and_then(|token| self.net.send(Method::Get, &format!("{API}/{path}"), Some(&token), Body::None));
            let answer = match answer {
                Ok(answer) => answer,
                Err(e) => {
                    println!("  --  {path}  {e}");
                    self.out.insert(path.into(), json!({ "failed": e.to_string() }));
                    return None;
                }
            };
            if answer.status == 429 {
                let wait = answer.retry_after.unwrap_or(5);
                if attempt == 0 && wait <= 20 {
                    println!("      Spotify asks to wait {wait} s");
                    std::thread::sleep(Duration::from_secs(wait));
                    continue;
                }
                println!("  429 {path}  Spotify wants a pause of {wait} s, so this ends here");
                self.asked = REQUESTS;
            }
            let body: Value = serde_json::from_slice(&answer.body).unwrap_or(Value::Null);
            let many = items(&body).map(|(items, total)| format!("{} of {total}", items.len()));
            let why = body["error"]["message"].as_str().map(str::to_owned);
            println!("  {} {path}  {}", answer.status, many.or(why).unwrap_or_default());
            let good = answer.status == 200;
            let saved = if good { body.clone() } else { json!({ "status": answer.status, "answer": body }) };
            self.out.insert(path.into(), saved);
            return good.then_some(body);
        }
        None
    }

    /// Every page of a list.
    fn all(&mut self, path: &str, limit: usize) -> Vec<Value> {
        let mut found = Vec::new();
        for page in 0..PAGES {
            let mark = if path.contains('?') { '&' } else { '?' };
            let Some(body) = self.get(&format!("{path}{mark}limit={limit}&offset={}", page * limit)) else { break };
            let Some((items, total)) = items(&body) else { break };
            found.extend_from_slice(items);
            if items.is_empty() || (page + 1) * limit >= total {
                break;
            }
        }
        found
    }
}

/// Some answers have the list one level down, such as `{"artists": {"items": …}}`.
fn items(body: &Value) -> Option<(&[Value], usize)> {
    let list = body.as_object()?.values().find(|v| v["items"].is_array()).filter(|_| !body["items"].is_array());
    let list = list.unwrap_or(body);
    let items = list["items"].as_array()?;
    Some((items, list["total"].as_u64().map_or(items.len(), |n| n as usize)))
}

fn main() {
    let done = run();
    if let Err(why) = &done {
        eprintln!("dump: {why}");
    }
    std::process::exit(i32::from(done.is_err()));
}

fn run() -> Result<(), String> {
    let file = std::env::args().nth(1).ok_or("say where to save it, such as spotify-api.json")?;
    let (net, vault, paths) = world()?;
    if !instance::quit(&paths.data, Duration::from_secs(15)) {
        return Err("Hush is open and doesn't close".into());
    }
    // Held to the end, so that Hush can't start meanwhile.
    let Claim::First(_held) = instance::claim(&paths.data) else { return Err("Hush is open".into()) };
    let id = paths.load().client_id;
    let (session, _) = Session::resume(net.clone(), &id, vault).ok_or("sign in with Hush first")?;
    session.token(None).map_err(|e| e.to_string())?;
    let mut dump = Dump { net, session, asked: 0, out: Map::new() };

    println!("What Spotify answers:");
    // Hush doesn't ask for the right to see who you follow, so that one is refused.
    for path in [
        "me",
        "me/player",
        "me/player/currently-playing",
        "me/player/queue",
        "me/player/devices",
        "me/player/recently-played?limit=50",
        "me/following?type=artist&limit=50",
    ] {
        dump.get(path);
    }
    for what in ["tracks", "artists"] {
        for time in ["short_term", "medium_term", "long_term"] {
            dump.get(&format!("me/top/{what}?time_range={time}&limit=50"));
        }
    }
    let playlists = dump.all("me/playlists", 50);
    // The places songs were played from, which needn't be in the library.
    let played = dump.out.get("me/player/recently-played?limit=50").cloned().unwrap_or_default();
    let mut places: Vec<String> = Vec::new();
    for uri in items(&played).map(|(items, _)| items).unwrap_or_default().iter().map(|i| &i["context"]["uri"]) {
        let mut parts = uri.as_str().unwrap_or_default().rsplit(':');
        if let (Some(id), Some(kind @ ("playlist" | "album" | "artist"))) = (parts.next(), parts.next()) {
            let path = format!("{kind}s/{id}");
            if plain(id) && !places.contains(&path) {
                places.push(path);
            }
        }
    }
    for path in &places {
        dump.get(path);
    }
    for path in ["me/albums", "me/shows", "me/episodes", "me/audiobooks", "me/tracks"] {
        dump.all(path, 50);
    }
    for id in playlists.iter().filter_map(|p| p["id"].as_str()).filter(|id| plain(id)) {
        dump.all(&format!("playlists/{id}/items"), 50);
    }

    let text = serde_json::to_vec_pretty(&dump.out).map_err(|e| e.to_string())?;
    let mut options = std::fs::OpenOptions::new();
    // A new file, because an old one would keep the rights it has.
    let _ = std::fs::remove_file(&file);
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let saved = options.open(Path::new(&file)).and_then(|mut f| f.write_all(&text));
    saved.map_err(|e| format!("can't save {file}: {e}"))?;
    println!("\n{} requests, {} kB, saved in {file}", dump.asked, text.len() / 1000);
    Ok(())
}

/// Ids come from answers and go into paths.
fn plain(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

#[cfg(not(feature = "mock"))]
fn world() -> Result<(Net, Vault, Paths), String> {
    let paths = Paths::system().ok_or("can't tell where your home folder is")?;
    Ok((Net::new(), Vault::new(paths.config.clone()), paths))
}

/// The made-up library, to try it out.
#[cfg(feature = "mock")]
fn world() -> Result<(Net, Vault, Paths), String> {
    use hush::{config::Config, mock::Mock, secret::Secret};
    let paths = Paths::under(&std::env::temp_dir().join(format!("hush-dump-{}", std::process::id())));
    let vault = Vault::file_only(paths.config.clone());
    paths.save(&Config { client_id: "0".repeat(32), ..Config::default() }).map_err(|e| e.to_string())?;
    vault.save(&Secret::new("made-up".into())).map_err(|e| e.to_string())?;
    Ok((Net::mock(Mock::start(vec![], Duration::ZERO).port), vault, paths))
}
