//! Playback on this computer, against a pretend Soloist. This program plays both parts:
//! started with Soloist's arguments it acts as Soloist, written from its documentation.

use hush::api::{At, Repeat, Start};
use hush::config::Paths;
use hush::engine::{Cmd, Engine, Msg, Playing};
use hush::mock::Mock;
use hush::net::Net;
use hush::secret::{Secret, Vault};
use hush::soloist::{Status, device};
use serde_json::{Value, json};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tungstenite::Message;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("setup-api-key") => save_key(&args),
        Some("--device-name") => pretend(&args),
        _ => {
            plays_through_the_loopback_socket();
            println!("test plays_through_the_loopback_socket ... ok");
            plays_here_and_not_on_another_computer();
            println!("test plays_here_and_not_on_another_computer ... ok");
            starts_as_loud_as_it_was();
            println!("test starts_as_loud_as_it_was ... ok");
            says_when_the_key_is_refused();
            println!("test says_when_the_key_is_refused ... ok");
            starts_over_when_the_connection_is_lost();
            println!("test starts_over_when_the_connection_is_lost ... ok");
            hides_from_web_pages();
            println!("test hides_from_web_pages ... ok");
            replaces_a_leftover_player();
            println!("test replaces_a_leftover_player ... ok");
            says_why_a_key_was_not_saved();
            println!("test says_why_a_key_was_not_saved ... ok");
            reports_an_expired_build();
            println!("test reports_an_expired_build ... ok");
        }
    }
}

fn after<'a>(args: &'a [String], name: &str) -> &'a str {
    &args[args.iter().position(|a| a == name).unwrap() + 1]
}

fn save_key(args: &[String]) {
    let mut key = String::new();
    std::io::stdin().read_line(&mut key).unwrap();
    assert!(!args.iter().any(|a| a.contains(key.trim())), "the key must not be in the command line");
    let data = Path::new(after(args, "--data-dir"));
    std::thread::sleep(Duration::from_millis(150));
    if data.join("soloist.pid").exists() {
        eprintln!("23:22:33.013 E [/f:88     ] another Soloist process is using the data directory");
        std::process::exit(1);
    }
    if key.trim() == "unsavable" {
        eprintln!("23:22:33.013 E [/f:90     ] cannot store {}: disk full", key.trim());
        eprintln!("23:22:33.014 I [/f:91     ] bye");
        std::process::exit(1);
    }
    std::fs::write(data.join("api-key"), key.trim()).unwrap();
}

fn pretend(args: &[String]) {
    let data = PathBuf::from(after(args, "--data-dir"));
    if data.join("expired").exists() {
        std::process::exit(10);
    }
    let place = after(args, "--ws");
    let address: std::net::Ipv4Addr = place.strip_suffix(":0").unwrap().parse().unwrap();
    assert!(address.is_loopback());
    // Stays behind when this is ended from outside, as on Windows.
    std::fs::write(data.join("soloist.pid"), std::process::id().to_string()).unwrap();
    if data.join("refuses-others").exists() && !address.eq(&std::net::Ipv4Addr::LOCALHOST) {
        std::process::exit(2);
    }
    if data.join("only-the-usual").exists() && !address.eq(&std::net::Ipv4Addr::LOCALHOST) {
        // As documented: it goes on without the port.
        std::thread::sleep(Duration::from_secs(60));
    }
    let listener = TcpListener::bind(place).unwrap();
    std::fs::write(data.join("ws.addr"), address.to_string()).unwrap();
    std::fs::write(data.join("ws.port"), listener.local_addr().unwrap().port().to_string()).unwrap();
    let wrong = std::fs::read_to_string(data.join("api-key")).is_ok_and(|key| key == "wrong");
    if wrong {
        // More than a pipe holds, so this hangs unless somebody reads it.
        for i in 0..4000 {
            println!("23:22:30.524 I [/f:296    ] zeroconf: received getInfo {i}");
        }
        eprintln!("23:22:32.234 I [/f:170    ] zeroconf: received addUser");
        eprintln!("23:22:33.013 E [/f:129    ] Auth code grant failed, error: session_access_denied");
        eprintln!("23:22:33.013 W [/f:572    ] login failed: make sure the API key is valid");
    }
    // An account was connected with a key that doesn't count any more.
    let lost = data.join("lost").exists();
    if lost && args.iter().any(|a| a == "--verbose") {
        eprintln!("23:22:33.013 E [/f:129    ] Auth code grant failed, error: session_access_denied");
        eprintln!("23:22:33.013 W [/f:572    ] login failed: make sure the API key is valid");
    }
    let out = wrong || lost;
    let clients: Arc<Mutex<Vec<mpsc::Sender<Value>>>> = Arc::default();
    let log = data.join("commands");
    // As documented, it starts at 40 unless told otherwise, and remembers nothing.
    let loud = args.iter().position(|a| a == "--initial-volume").map_or(40, |at| args[at + 1].parse().unwrap());
    let loud = Arc::new(Mutex::new(json!(loud)));
    for stream in listener.incoming().flatten() {
        let (clients, log, loud) = (clients.clone(), log.clone(), loud.clone());
        std::thread::spawn(move || {
            stream.set_read_timeout(Some(Duration::from_millis(1))).unwrap();
            stream.set_nodelay(true).unwrap();
            let mut socket = tungstenite::accept(stream).unwrap();
            let (tx, rx) = mpsc::channel();
            clients.lock().unwrap().push(tx);
            let hello = json!({ "type": "auth_state", "logged_in": !out, "is_active": false, "device_name": "Hush" });
            socket.send(Message::text(hello.to_string())).unwrap();
            loop {
                while let Ok(event) = rx.try_recv() {
                    if socket.send(Message::text(event.to_string())).is_err() {
                        return;
                    }
                }
                let text = match socket.read() {
                    Ok(Message::Text(text)) => text,
                    Ok(_) => continue,
                    Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock) => continue,
                    Err(_) => return,
                };
                let message: Value = serde_json::from_str(&text).unwrap();
                let mut old = std::fs::read_to_string(&log).unwrap_or_default();
                old.push_str(&format!("{message}\n"));
                std::fs::write(&log, old).unwrap();
                let name = message["command"].as_str().unwrap();
                if name == "set_volume" {
                    *loud.lock().unwrap() = message["volume"].clone();
                }
                let loud = loud.lock().unwrap().clone();
                let events = match name {
                    "play" => vec![
                        json!({ "type": "device_changed", "is_active": true, "device_name": "Hush" }),
                        state("playing", 1.0, &loud),
                    ],
                    "pause" => vec![state("paused", 0.0, &loud)],
                    "set_volume" => vec![json!({ "type": "volume_changed", "volume": loud })],
                    _ => vec![],
                };
                for event in events {
                    clients.lock().unwrap().retain(|c| c.send(event.clone()).is_ok());
                }
                socket.send(Message::text(json!({ "type": "command_result", "command": name }).to_string())).unwrap();
            }
        });
    }
}

fn state(status: &str, speed: f64, volume: &Value) -> Value {
    json!({
        "type": "playback_state", "status": status, "is_active": true, "volume": volume,
        "item": { "uri": "spotify:track:abc", "entity_type": "track", "decorations": {
            "identity": { "name": "Local Song" }, "playback": { "duration_ms": 200000, "content_ratings": [] },
            "creators": [{ "entity": { "uri": "spotify:artist:ar1", "decorations": { "identity": { "name": "Someone" } } } }],
        } },
        "position": { "position_ms": 1000, "timestamp_ms": 0, "speed": speed },
        "options": { "shuffle": false, "repeat": "off" },
    })
}

struct World {
    engine: Option<Engine>,
    mock: Mock,
    root: PathBuf,
}

impl World {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("hush-solo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::under(&root);
        let vault = Vault::file_only(paths.config.clone());
        vault.save(&Secret::new("refresh-1".into())).unwrap();
        let mock = Mock::start(vec![], Duration::ZERO);
        // Nothing plays anywhere, so this computer is free to start.
        mock.script(|r| (r.path.ends_with("v1/me/player")).then(|| (204, vec![], vec![])));
        let engine = Engine::new(Net::mock(mock.port), vault, paths, || {});
        engine.resume("0123456789abcdef0123456789abcdef", false);
        let world = Self { engine: Some(engine), mock, root };
        world.wait(|m| matches!(m, Msg::SignedIn(_)).then_some(()));
        world
    }

    fn engine(&mut self) -> &mut Engine {
        self.engine.as_mut().unwrap()
    }

    fn wait<T>(&self, pick: impl Fn(Msg) -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(10);
        let inbox = &self.engine.as_ref().unwrap().inbox;
        while let Ok(msg) = inbox.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            if let Msg::Problem(why) = &msg {
                panic!("{why}");
            }
            if let Some(found) = pick(msg) {
                return found;
            }
        }
        panic!("the expected message never came");
    }

    fn playing(&self, is: impl Fn(&Playing) -> bool) -> Playing {
        self.wait(|m| if let Msg::Playing(p) = m { Some(p).filter(&is) } else { None })
    }
}

impl Drop for World {
    fn drop(&mut self) {
        drop(self.engine.take());
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn plays_through_the_loopback_socket() {
    let mut world = World::new("play");
    let me = std::env::current_exe().unwrap();
    let data = world.root.join("data/soloist");

    world.engine().start_player(Some(me.clone()));
    world.wait(|m| matches!(m, Msg::Player(Status::NeedsKey)).then_some(()));
    world.engine().save_player_key(Some(me), Secret::new("sk-very-secret".into()));
    world.wait(|m| matches!(m, Msg::Player(Status::Ready)).then_some(()));
    assert_eq!(std::fs::read_to_string(data.join("api-key")).unwrap(), "sk-very-secret");
    // Lets the conductor hear about it before the first command.
    std::thread::sleep(Duration::from_millis(100));

    world.engine().send(Cmd::Resume);
    let now = world.playing(|p| p.playing);
    let track = now.track.as_ref().unwrap();
    assert!(now.local);
    assert_eq!((&*track.name, &*track.by, now.volume), ("Local Song", "Someone", Some(40)));

    let calls = world.mock.seen().len();
    let asked = Instant::now();
    world.engine().send(Cmd::Pause);
    world.playing(|p| !p.playing);
    println!("pause took {:?} there and back", asked.elapsed());
    world.engine().send(Cmd::Volume(12));
    world.playing(|p| p.volume == Some(12));
    world.engine().send(Cmd::Repeat(Repeat::One));
    let start = Start::Context { uri: "spotify:album:xyz".into(), at: None };
    world.engine().send(Cmd::Start { start, album: None, more: None });
    // The player doesn't name the list, but the window shows which one is playing.
    world.playing(|p| p.playing && p.context.as_deref() == Some("spotify:album:xyz"));
    assert_eq!(world.mock.seen().len(), calls, "local playback must not need the internet");

    // From the middle of a list only Spotify's servers can start it, aimed at this computer.
    let start = Start::Context { uri: "spotify:album:xyz".into(), at: Some(At::Row(3)) };
    world.engine().send(Cmd::Start { start, album: None, more: None });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !world.mock.seen().iter().any(|r| r.path.contains("player/play?device_id=dev3")) {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }

    let commands = std::fs::read_to_string(data.join("commands")).unwrap();
    let names: Vec<String> = commands
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .map(|v| {
            format!("{}{}", v["command"].as_str().unwrap(), v.get("enabled").map_or(String::new(), |e| format!(" {e}")))
        })
        .collect();
    let expected =
        ["activate", "play", "pause", "set_volume", "set_repeat_context false", "set_repeat_track true", "play"];
    assert_eq!(names, expected);

    let address = std::fs::read_to_string(data.join("ws.addr")).unwrap();
    let port = std::fs::read_to_string(data.join("ws.port")).unwrap();
    world.engine().stop_player();
    world.wait(|m| matches!(m, Msg::Player(Status::Off)).then_some(()));
    assert!(std::net::TcpStream::connect(format!("{address}:{port}")).is_err(), "the player must be gone");

    // "Play" doesn't wake up a player that was turned off.
    let calls = world.mock.seen().len();
    world.engine().send(Cmd::Resume);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !world.mock.seen()[calls..].iter().any(|r| r.path.ends_with("me/player/play")) {
        assert!(Instant::now() < deadline, "Spotify wasn't asked to play");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Hush can run on several computers, and each of them is in Spotify's list.
fn plays_here_and_not_on_another_computer() {
    let mut world = World::new("two");
    world.mock.script(|r| match r.path.rsplit('/').next()? {
        "player" => Some((204, vec![], vec![])),
        "devices" => {
            let entry = |id, name| json!({ "id": id, "name": name, "type": "Computer", "is_active": false });
            let list =
                json!({ "devices": [entry("other", "Hush (sofa)"), entry("old", "Hush"), entry("here", device())] });
            Some((200, vec![], list.to_string().into_bytes()))
        }
        _ => None,
    });
    world.engine().save_player_key(Some(std::env::current_exe().unwrap()), Secret::new("right".into()));
    world.wait(|m| matches!(m, Msg::Player(Status::Ready)).then_some(()));
    std::thread::sleep(Duration::from_millis(100));
    let start = Start::Context { uri: "spotify:album:xyz".into(), at: Some(At::Row(3)) };
    world.engine().send(Cmd::Start { start, album: None, more: None });
    let deadline = Instant::now() + Duration::from_secs(5);
    let asked = loop {
        if let Some(r) = world.mock.seen().into_iter().find(|r| r.path.contains("player/play")) {
            break r.path;
        }
        assert!(Instant::now() < deadline, "Spotify wasn't asked to play");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(asked.ends_with("device_id=here"), "{asked}");
}

/// Every update of Hush starts the player again.
fn starts_as_loud_as_it_was() {
    let mut world = World::new("loud");
    let me = std::env::current_exe().unwrap();
    let play = |world: &mut World| {
        world.wait(|m| matches!(m, Msg::Player(Status::Ready)).then_some(()));
        std::thread::sleep(Duration::from_millis(100));
        world.engine().send(Cmd::Resume);
        world.playing(|p| p.playing && p.local).volume
    };
    world.engine().save_player_key(Some(me.clone()), Secret::new("right".into()));
    assert_eq!(play(&mut world), Some(40));
    world.engine().send(Cmd::Volume(73));
    world.playing(|p| p.volume == Some(73));
    world.engine().stop_player();
    world.wait(|m| matches!(m, Msg::Player(Status::Off)).then_some(()));
    world.engine().start_player(Some(me.clone()));
    assert_eq!(play(&mut world), Some(73));

    // Whatever else is in the file is not handed on.
    world.engine().stop_player();
    world.wait(|m| matches!(m, Msg::Player(Status::Off)).then_some(()));
    std::fs::write(world.root.join("data/soloist/hush-volume"), "300").unwrap();
    world.engine().start_player(Some(me));
    assert_eq!(play(&mut world), Some(40));
}

fn says_when_the_key_is_refused() {
    let mut world = World::new("refused");
    let me = std::env::current_exe().unwrap();
    world.engine().save_player_key(Some(me.clone()), Secret::new("wrong".into()));
    let code = world.wait(|m| if let Msg::Player(Status::Refused(code)) = m { Some(code) } else { None });
    assert_eq!(code, "session_access_denied");
    // The right key is all it takes from here.
    world.engine().save_player_key(Some(me), Secret::new("right".into()));
    world.wait(|m| matches!(m, Msg::Player(Status::Ready)).then_some(()));
}

/// Without the reason nobody can help, and what the old key left behind must not spoil the new one.
fn starts_over_when_the_connection_is_lost() {
    let mut world = World::new("lost");
    let me = std::env::current_exe().unwrap();
    let data = world.root.join("data/soloist");
    std::fs::create_dir_all(&data).unwrap();
    for (name, words) in [("hush-key-saved", "looks right"), ("hush-paired", ""), ("lost", "")] {
        std::fs::write(data.join(name), words).unwrap();
    }
    world.engine().start_player(Some(me.clone()));
    world.wait(|m| matches!(m, Msg::Player(Status::NeedsPairing)).then_some(()));
    let refused = |m| if let Msg::Player(status @ Status::Refused(_)) = m { Some(status) } else { None };
    let status = world.wait(refused);
    let report = world.engine().player_report(&status);
    assert!(report.contains("session_access_denied"), "{report}");
    world.engine().save_player_key(Some(me), Secret::new("right".into()));
    world.wait(|m| matches!(m, Msg::Player(Status::Ready)).then_some(()));
    assert!(!data.join("lost").exists());
}

/// A page in the browser can try every port of the usual address.
fn hides_from_web_pages() {
    for name in ["hidden", "only-the-usual", "refuses-others"] {
        let unusual = name == "hidden";
        let mut world = World::new(name);
        let data = world.root.join("data/soloist");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("hush-key-saved"), "looks right").unwrap();
        if !unusual {
            std::fs::write(data.join(name), "").unwrap();
        }
        world.engine().start_player(Some(std::env::current_exe().unwrap()));
        world.wait(|m| matches!(m, Msg::Player(Status::Ready)).then_some(()));
        let port = std::fs::read_to_string(data.join("ws.port")).unwrap();
        let open = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).is_ok();
        assert_eq!(open, !unusual || cfg!(target_os = "macos"));
    }
}

/// Hush crashed or was ended, and its Soloist is still there.
fn replaces_a_leftover_player() {
    let mut world = World::new("leftover");
    let me = std::env::current_exe().unwrap();
    let data = world.root.join("data/soloist");
    std::fs::create_dir_all(&data).unwrap();
    let mut leftover = std::process::Command::new(&me)
        .args(["--device-name", "Hush", "--ws", "127.0.0.1:0", "--data-dir"])
        .arg(&data)
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !data.join("ws.port").exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    let clicked = Instant::now();
    world.engine().save_player_key(Some(me), Secret::new("right".into()));
    let took = clicked.elapsed();
    let end = world.wait(|m| match m {
        Msg::Player(status @ (Status::Ready | Status::Failed(_))) => Some(status),
        _ => None,
    });
    let gone = leftover.try_wait().unwrap().is_some();
    let _ = leftover.kill();
    let _ = leftover.wait();
    assert_eq!(end, Status::Ready);
    assert!(gone, "two players at once");
    assert!(took < Duration::from_millis(50), "the window stood still for {took:?}");
}

fn says_why_a_key_was_not_saved() {
    let mut world = World::new("unsaved");
    world.engine().save_player_key(Some(std::env::current_exe().unwrap()), Secret::new("unsavable".into()));
    let why = world.wait(|m| if let Msg::Player(Status::Failed(why)) = m { Some(why) } else { None });
    assert!(why.contains("disk full"), "{why}");
    assert!(!why.contains("unsavable"), "the key is on screen: {why}");
}

fn reports_an_expired_build() {
    let mut world = World::new("expired");
    let data = world.root.join("data/soloist");
    std::fs::create_dir_all(&data).unwrap();
    for name in ["hush-key-saved", "expired"] {
        std::fs::write(data.join(name), "").unwrap();
    }
    world.engine().start_player(Some(std::env::current_exe().unwrap()));
    world.wait(|m| matches!(m, Msg::Player(Status::Expired)).then_some(()));
}
