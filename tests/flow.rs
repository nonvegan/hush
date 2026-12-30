//! Whole journeys through the engine against the stand-in server.

use hush::api::{At, Repeat, Source, Start, Tab};
use hush::config::Paths;
use hush::engine::{Cmd, Engine, Job, Msg};
use hush::mock::{Mock, Request, covers};
use hush::model::Item;
use hush::net::{Error, Net, decode};
use hush::secret::{Secret, Vault};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const ID: &str = "0123456789abcdef0123456789abcdef";

struct World {
    mock: Mock,
    engine: Engine,
    vault: Vault,
    root: PathBuf,
}

impl World {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("hush-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::under(&root);
        let vault = Vault::file_only(paths.config.clone());
        let art = if name == "covers" { covers() } else { vec![] };
        let mock = Mock::start(art, Duration::ZERO);
        let engine = Engine::new(Net::mock(mock.port), vault.clone(), paths, || {});
        Self { mock, engine, vault, root }
    }

    fn signed_in(name: &str) -> Self {
        let world = Self::new(name);
        world.vault.save(&Secret::new("refresh-1".into())).unwrap();
        world.engine.resume(ID, true);
        world.wait(|m| matches!(m, Msg::SignedIn(_)).then_some(()));
        world
    }

    fn wait<T>(&self, pick: impl Fn(Msg) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(5);
        while let Ok(msg) = self.engine.inbox.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            if let Some(found) = pick(msg) {
                return found;
            }
        }
        panic!("the expected message never came");
    }

    /// Signing out finishes in the background.
    fn erased(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while self.vault.load().is_some() {
            assert!(Instant::now() < deadline, "the session is still there");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn requests(&self, part: &str) -> Vec<Request> {
        self.mock.seen().into_iter().filter(|r| r.path.contains(part)).collect()
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn field(form: &str, name: &str) -> String {
    form.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('=')).and_then(decode).unwrap_or_default()
}

fn browse(host: &str, target: &str) -> String {
    let mut stream = TcpStream::connect(host).unwrap();
    write!(stream, "GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
    let mut page = String::new();
    let _ = stream.read_to_string(&mut page);
    page
}

#[test]
fn signing_in_proves_who_asked_and_keeps_only_the_refresh_token() {
    let mut world = World::new("login");
    world.engine.sign_in(ID, true);
    let link = world.wait(|m| if let Msg::LoginLink(l) = m { Some(l) } else { None });
    let query = link.split_once('?').unwrap().1;
    let redirect = field(query, "redirect_uri");
    let host = redirect.trim_start_matches("http://").trim_end_matches("/callback").to_owned();
    assert!(host.starts_with("127.0.0.1:"));

    // Someone else guessing at the port changes nothing.
    assert!(browse(&host, "/callback?code=stolen&state=guess").starts_with("HTTP/1.1 404"));
    let page = browse(&host, &format!("/callback?code=the-code&state={}", field(query, "state")));
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("default-src 'none'"));
    world.wait(|m| matches!(m, Msg::SignedIn(_)).then_some(()));

    let exchange = world.requests("api/token").remove(0);
    assert_eq!(field(&exchange.body, "code"), "the-code");
    assert_eq!(field(&exchange.body, "redirect_uri"), redirect);
    assert!(!exchange.body.contains("client_secret"));
    let digest = Sha256::digest(field(&exchange.body, "code_verifier").as_bytes());
    let challenge = field(query, "code_challenge");
    assert_eq!(challenge.len(), 43);
    assert_eq!(base64url(&digest), challenge);

    assert_eq!(world.vault.load().unwrap().0.expose(), "refresh-2");
    let disk = std::fs::read_to_string(world.root.join("config/session")).unwrap();
    assert!(!disk.contains("access-1"));
}

fn base64url(bytes: &[u8]) -> String {
    let bits: String = bytes.iter().map(|b| format!("{b:08b}")).collect();
    let set: Vec<char> = ('A'..='Z').chain('a'..='z').chain('0'..='9').chain(['-', '_']).collect();
    bits.as_bytes()
        .chunks(6)
        .map(|c| set[usize::from_str_radix(&format!("{:0<6}", std::str::from_utf8(c).unwrap()), 2).unwrap()])
        .collect()
}

#[test]
fn an_expired_token_is_renewed_once_and_the_new_one_is_stored() {
    let world = World::signed_in("renew");
    let mut refused = false;
    world.mock.script(move |r| {
        let first = r.path.contains("me/tracks") && !refused;
        refused |= first;
        first.then(|| (401, vec![], b"{}".to_vec()))
    });
    world.engine.load(Job::Chunk(Source::Liked, 0));
    let chunk = world.wait(|m| if let Msg::Chunk(c) = m { Some(c) } else { None });
    assert_eq!((chunk.total, chunk.items.len()), (1284, 50));
    assert_eq!(world.requests("me/tracks").len(), 2);
    let renewals = world.requests("api/token");
    assert_eq!(renewals.len(), 2);
    // The second renewal already uses the token that replaced the first.
    assert_eq!(field(&renewals[1].body, "refresh_token"), "refresh-2");
    assert_eq!(world.vault.load().unwrap().0.expose(), "refresh-2");
}

#[test]
fn a_revoked_session_asks_to_sign_in_again() {
    let world = World::new("revoked");
    world.vault.save(&Secret::new("old".into())).unwrap();
    world
        .mock
        .script(|r| r.path.contains("api/token").then(|| (400, vec![], br#"{"error":"invalid_grant"}"#.to_vec())));
    world.engine.resume(ID, true);
    world.engine.load(Job::Chunk(Source::Liked, 0));
    world.wait(|m| matches!(m, Msg::SignedOut).then_some(()));
}

#[test]
fn a_used_up_quota_stops_that_call_and_nothing_else() {
    let world = World::signed_in("quota");
    world.mock.script(|r| {
        r.path.contains("me/tracks").then(|| {
            let body = br#"{"error":{"status":429,"message":"Too many requests","reason":"QUOTA_EXCEEDED"}}"#;
            (429, vec![("Retry-After".into(), "600".into())], body.to_vec())
        })
    });
    for _ in 0..3 {
        world.engine.load(Job::Chunk(Source::Liked, 0));
        let error = world.wait(|m| if let Msg::ChunkFailed(_, _, e) = m { Some(e) } else { None });
        assert!(matches!(error, Error::Quota(590..=601)), "{error:?}");
    }
    assert_eq!(world.requests("me/tracks").len(), 1);
    world.engine.load(Job::Chunk(Source::Albums, 0));
    world.wait(|m| matches!(m, Msg::Chunk(c) if c.source == Source::Albums).then_some(()));
}

#[test]
fn cover_art_is_fetched_without_the_token_and_only_from_spotify() {
    let world = World::signed_in("covers");
    world.engine.picture("https://i.scdn.co/image/3x300".into());
    let picture = world.wait(|m| if let Msg::Picture(p) = m { Some(p) } else { None });
    assert_eq!((picture.size, picture.rgb.len()), ([300, 300], 300 * 300 * 3));
    assert!(world.requests("i.scdn.co").iter().all(|r| r.bearer.is_none()));

    // A cover that somebody uploaded. The stand-in has it only where all others are.
    world.engine.picture("https://image-cdn-fa.spotifycdn.com/image/5x300".into());
    let picture = world.wait(|m| if let Msg::Picture(p) = m { Some(p) } else { None });
    assert_eq!(&*picture.url, "https://image-cdn-fa.spotifycdn.com/image/5x300");

    world.engine.picture("https://tracker.example/pixel.jpg".into());
    world.wait(|m| matches!(m, Msg::PictureFailed(_, false)).then_some(()));
    assert!(world.requests("tracker").is_empty());
}

#[test]
fn one_search_fills_all_four_tabs() {
    let world = World::signed_in("search");
    let query = "röyk & co";
    world.engine.load(Job::Chunk(Source::Search(query.into(), Tab::Songs), 0));
    let mut tabs = Vec::new();
    for _ in 0..4 {
        let chunk = world.wait(|m| if let Msg::Chunk(c) = m { Some(c) } else { None });
        let Source::Search(q, tab) = chunk.source else { panic!() };
        assert_eq!(&*q, query);
        if tab == Tab::Playlists {
            // Spotify leaves holes among playlists. They must not become empty rows.
            assert_eq!((chunk.total, chunk.items.len()), (2, 2));
        }
        tabs.push(tab);
    }
    assert_eq!(tabs, Tab::ALL);
    let sent = world.requests("/search");
    assert_eq!(sent.len(), 1);
    assert_eq!(field(sent[0].path.split_once('?').unwrap().1, "q"), query);
}

#[test]
fn songs_play_inside_their_list_and_liked_songs_carry_on() {
    let world = World::signed_in("play");
    let start = Start::Context { uri: "spotify:playlist:abc".into(), at: Some(At::Row(7)) };
    world.engine.send(Cmd::Start { start, album: None, more: None });
    let start = Start::Songs(vec!["spotify:track:track49".into()]);
    world.engine.send(Cmd::Start { start, album: None, more: Some((Source::Liked, 50)) });
    world.engine.send(Cmd::Repeat(Repeat::One));
    let deadline = Instant::now() + Duration::from_secs(5);
    while world.requests("player/repeat?state=track").is_empty() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let bodies: Vec<serde_json::Value> =
        world.requests("player/play").iter().map(|r| serde_json::from_str(&r.body).unwrap()).collect();
    assert_eq!(bodies[0]["context_uri"], "spotify:playlist:abc");
    assert_eq!(bodies[0]["offset"]["position"], 7);
    let uris = bodies[1]["uris"].as_array().unwrap();
    assert_eq!(
        (uris.len(), &uris[0], &uris[1]),
        (100, &"spotify:track:track49".into(), &"spotify:track:track50".into())
    );
}

#[test]
fn a_refused_song_is_played_from_its_album_instead() {
    let world = World::signed_in("refused");
    world.mock.script(|r| {
        (r.path.contains("player/play") && r.body.contains("uris"))
            .then(|| (403, vec![], br#"{"error":{"status":403,"message":"Restriction violated"}}"#.to_vec()))
    });
    let start = Start::Songs(vec!["spotify:track:one".into()]);
    world.engine.send(Cmd::Start { start, album: Some("album9".into()), more: None });
    let deadline = Instant::now() + Duration::from_secs(5);
    while world.requests("player/play").len() < 2 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let body: serde_json::Value = serde_json::from_str(&world.requests("player/play")[1].body).unwrap();
    assert_eq!(body["context_uri"], "spotify:album:album9");
    assert_eq!(body["offset"]["uri"], "spotify:track:one");
}

#[test]
fn albums_give_their_songs_a_cover_and_a_name() {
    let world = World::signed_in("album");
    world.engine.load(Job::Chunk(Source::Album("album4".into()), 0));
    let chunk = world.wait(|m| if let Msg::Chunk(c) = m { Some(c) } else { None });
    let Item::Track(track) = &chunk.items[0] else { panic!() };
    assert_eq!(&*track.album.as_ref().unwrap().id, "album4");
    assert!(track.cover.is_some());
}

#[test]
fn signing_out_erases_the_session() {
    let mut world = World::signed_in("leave");
    let player = world.root.join("data/soloist");
    std::fs::create_dir_all(&player).unwrap();
    std::fs::write(player.join("credentials"), "x").unwrap();
    world.engine.sign_out();
    world.erased();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while player.exists() {
        assert!(std::time::Instant::now() < deadline, "the player's folder is still there");
        std::thread::sleep(Duration::from_millis(5));
    }
    world.engine.load(Job::Chunk(Source::Liked, 0));
    std::thread::sleep(Duration::from_millis(100));
    assert!(world.requests("me/tracks").is_empty());
}

#[test]
fn a_renewal_that_ends_after_signing_out_stores_nothing() {
    let mut world = World::new("late");
    world.vault.save(&Secret::new("refresh-1".into())).unwrap();
    world.mock.script(|r| {
        if r.path.contains("api/token") {
            std::thread::sleep(Duration::from_millis(150));
        }
        None
    });
    world.engine.resume(ID, true);
    world.wait(|m| matches!(m, Msg::SignedIn(_)).then_some(()));
    while world.requests("api/token").is_empty() {
        std::thread::sleep(Duration::from_millis(2));
    }
    world.engine.sign_out();
    std::thread::sleep(Duration::from_millis(300));
    assert!(world.vault.load().is_none());
}

#[test]
fn a_late_refusal_of_an_old_session_leaves_the_new_one_alone() {
    let mut world = World::signed_in("late-refusal");
    world.mock.script(|r| {
        r.path.contains("me/albums").then(|| {
            std::thread::sleep(Duration::from_millis(200));
            (401, vec![], b"{}".to_vec())
        })
    });
    world.engine.load(Job::Chunk(Source::Albums, 0));
    while world.requests("me/albums").is_empty() {
        std::thread::sleep(Duration::from_millis(2));
    }
    world.engine.sign_out();
    world.erased();
    world.vault.save(&Secret::new("refresh-9".into())).unwrap();
    world.engine.resume(ID, true);
    world.wait(|m| matches!(m, Msg::SignedIn(_)).then_some(()));
    std::thread::sleep(Duration::from_millis(500));
    assert!(!world.engine.inbox.try_iter().any(|m| matches!(m, Msg::SignedOut)));
}

/// The first answer about a list, and the first one that is new.
fn both(world: &World, source: &Source) -> (hush::api::Chunk, hush::api::Chunk) {
    let next = || world.wait(|m| if let Msg::Chunk(c) = m { (c.source == *source).then_some(c) } else { None });
    world.engine.load(Job::Chunk(source.clone(), 0));
    let first = next();
    let new = if first.old { next() } else { first.clone() };
    (first, new)
}

/// What is kept on disk, without what is just being written. That has another name until it is whole.
fn whole(paths: &Paths) -> Vec<PathBuf> {
    let all = std::fs::read_dir(paths.cache.join("library")).into_iter().flatten().flatten();
    all.map(|file| file.path()).filter(|path| path.extension().is_none()).collect()
}

/// Waits until so many things are on disk. They are written after they are shown.
fn kept(paths: &Paths, things: usize) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while whole(paths).len() < things {
        assert!(Instant::now() < deadline, "only {} of {things} things were kept", whole(paths).len());
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn the_next_start_shows_lists_and_covers_before_spotify_answers() {
    let root = std::env::temp_dir().join(format!("hush-again-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let paths = Paths::under(&root);
    let vault = Vault::with_cache(paths.config.clone());
    vault.save(&Secret::new("refresh-1".into())).unwrap();
    let mock = Mock::start(covers(), Duration::ZERO);
    let start = |keep| {
        let engine = Engine::new(Net::mock(mock.port), vault.clone(), paths.clone(), || {});
        engine.resume(ID, keep);
        let world = World { mock: mock.clone(), engine, vault: vault.clone(), root: root.join("unused") };
        world.wait(|m| matches!(m, Msg::SignedIn(_)).then_some(()));
        world
    };
    let search = Source::Search("paper".into(), Tab::Songs);
    let picture = |world: &World, url: &str| {
        world.engine.picture(url.into());
        world.wait(|m| matches!(m, Msg::Picture(_)).then_some(()));
    };

    let world = start(true);
    let (first, _) = both(&world, &Source::Playlists);
    assert!(!first.old);
    let Item::Shelf(shelf) = &first.items[0] else { panic!("playlists are shelves") };
    let cover = shelf.cover.as_ref().unwrap().large.to_string();
    picture(&world, &cover);
    both(&world, &search);
    let asked = world.requests("i.scdn.co").len();
    kept(&paths, 2);
    drop(world);

    let world = start(true);
    let (old, new) = both(&world, &Source::Playlists);
    assert!(old.old && !new.old, "shown at once, and still asked for");
    // Whose playlists they are isn't kept.
    let bare = |items: &[Item]| -> Vec<Item> {
        let bare = |item: &Item| match item {
            Item::Shelf(shelf) => Item::Shelf(hush::model::Shelf { owner: None, ..shelf.clone() }),
            other => other.clone(),
        };
        items.iter().map(bare).collect()
    };
    assert_eq!((old.total, old.items), (first.total, bare(&first.items)));
    picture(&world, &cover);
    assert_eq!(world.requests("i.scdn.co").len(), asked, "the cover came from disk");
    assert!(!both(&world, &search).0.old, "searches are never kept");

    // Signing out leaves nothing of it.
    let mut world = world;
    world.engine.sign_out();
    // Even if Hush ends right after.
    drop(world);
    assert!(!paths.cache.join("library").exists() && !paths.config.join("cache-key").exists());

    vault.save(&Secret::new("refresh-1".into())).unwrap();
    let world = start(false);
    assert!(!both(&world, &Source::Playlists).0.old);
    assert!(!paths.cache.join("library").exists(), "turned off");
    drop(world);
    // Something may still be being kept in there.
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn where_music_was_played_from_is_remembered_beyond_the_last_songs() {
    let root = std::env::temp_dir().join(format!("hush-places-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let paths = Paths::under(&root);
    let vault = Vault::with_cache(paths.config.clone());
    vault.save(&Secret::new("refresh-1".into())).unwrap();
    let mock = Mock::start(vec![], Duration::ZERO);
    let start = || {
        let engine = Engine::new(Net::mock(mock.port), vault.clone(), paths.clone(), || {});
        engine.resume(ID, true);
        let world = World { mock: mock.clone(), engine, vault: vault.clone(), root: root.join("unused") };
        world.wait(|m| matches!(m, Msg::SignedIn(_)).then_some(()));
        world
    };
    let names = |world: &World| -> Vec<String> {
        let shelf = |item| if let Item::Shelf(s) = item { s.name.to_string() } else { panic!("a song") };
        both(world, &Source::Recent).1.items.into_iter().map(shelf).collect()
    };
    let songs = |world: &World| both(world, &Source::Played).1.items;
    let world = start();
    let before = names(&world);
    assert!(before.len() > 8 && before[0] == "Late train home");
    // The API doesn't name this one, so it is asked for as anyone could.
    assert!(before.iter().any(|name| name == "Rainy Day Mix"), "{before:?}");
    let previews = world.requests("open.spotify.com/oembed");
    assert_eq!((previews.len(), &previews[0].bearer), (1, &None));
    // Read in full, although only the list of places was asked for.
    assert_eq!(world.requests("recently-played").len(), 1);
    let played = songs(&world);
    assert_eq!(played.len(), 50);
    kept(&paths, 4);
    drop(world);

    // Since then one song was played, and Spotify tells nothing older.
    mock.script(|r| {
        let body = r#"{"items":[{"played_at":"2099-01-01T10:00:00.000Z","context":{"uri":"spotify:playlist:playlist16"},
            "track":{"uri":"spotify:track:t1","name":"Song","album":{"id":"a1","name":"Album"}}}]}"#;
        r.path.contains("recently-played").then(|| (200, vec![], body.into()))
    });
    let world = start();
    let after = names(&world);
    assert_eq!(after[0], "Summer in Porto");
    assert_eq!(after.len(), before.len(), "nothing twice, nothing lost: {after:?}");
    assert_eq!(after[1], "Late train home");
    let after = songs(&world);
    assert_eq!(after.len(), 51);
    assert!(matches!(&after[0], Item::Track(song) if &*song.name == "Song"));
    let uris = |items: &[Item]| -> Vec<String> {
        items.iter().map(|i| if let Item::Track(t) = i { t.uri.to_string() } else { panic!("a place") }).collect()
    };
    assert_eq!(uris(&after[1..]), uris(&played));
    // Its name was known.
    assert_eq!(world.requests("playlists/playlist16").len(), 1);

    drop(world);

    // While nobody looks it is asked for every hour, and added to what was kept.
    let world = start();
    world.engine.load(Job::Remember);
    let total = world.wait(|m| match m {
        Msg::Chunk(chunk) if chunk.source == Source::Played => Some((chunk.old, chunk.total)),
        _ => None,
    });
    assert_eq!(total, (false, 51));

    // On disk nothing of it can be read.
    let files = whole(&paths);
    assert!(files.len() >= 4);
    for file in files {
        let bytes = std::fs::read(file).unwrap();
        assert!(!bytes.windows(10).any(|w| w == b"Late train"));
    }
    drop(world);
    // Something may still be being kept in there.
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn allowing_more_keeps_what_the_same_account_played_and_nothing_of_another() {
    let mut world = World::signed_in("more");
    let songs = |world: &World| {
        world.engine.load(Job::Chunk(Source::Played, 0));
        world.wait(|m| match m {
            Msg::Chunk(chunk) if chunk.source == Source::Played && !chunk.old => Some(chunk.total),
            _ => None,
        })
    };
    let again = |world: &mut World| {
        world.engine.sign_in(ID, true);
        let link = world.wait(|m| if let Msg::LoginLink(l) = m { Some(l) } else { None });
        let query = link.split_once('?').unwrap().1;
        let host = field(query, "redirect_uri").trim_start_matches("http://").trim_end_matches("/callback").to_owned();
        browse(&host, &format!("/callback?code=the-code&state={}", field(query, "state")));
        world.wait(|m| matches!(m, Msg::SignedIn(_)).then_some(()));
    };
    let one = |r: &Request| {
        let body = r#"{"items":[{"played_at":"2099-01-01T10:00:00.000Z","context":null,
            "track":{"uri":"spotify:track:t1","name":"Song","album":{"id":"a1","name":"Album"}}}]}"#;
        r.path.contains("recently-played").then(|| (200, vec![], body.into()))
    };
    assert_eq!(songs(&world), 50);
    world.engine.load(Job::Account);
    world.wait(|m| matches!(m, Msg::Account(_)).then_some(()));
    world.mock.script(one);
    again(&mut world);
    assert_eq!(songs(&world), 51);

    world.engine.load(Job::Account);
    world.wait(|m| matches!(m, Msg::Account(_)).then_some(()));
    world.mock.script(move |r| match r.path.ends_with("v1/me") {
        true => Some((200, vec![], br#"{"id":"somebody"}"#.to_vec())),
        false => one(r),
    });
    again(&mut world);
    assert_eq!(songs(&world), 1);
}
