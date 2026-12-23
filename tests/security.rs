//! What has to hold even if somebody else sends the answers, writes the files or sits on the port.

use hush::api::{Api, Source, Start};
use hush::auth::Session;
use hush::config::Paths;
use hush::engine::{Cmd, Engine, Msg};
use hush::mock::Mock;
use hush::net::{Net, decode};
use hush::secret::{Secret, Vault};
use hush::soloist::Status;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const ID: &str = "0123456789abcdef0123456789abcdef";

fn root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("hush-security-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn api(name: &str) -> (Mock, Api) {
    let vault = Vault::file_only(root(name));
    vault.save(&Secret::new("refresh-1".into())).unwrap();
    let mock = Mock::start(vec![], Duration::ZERO);
    let net = Net::mock(mock.port);
    let (session, _) = Session::resume(net.clone(), ID, vault).unwrap();
    (mock, Api::new(net, session))
}

#[test]
fn an_endless_wait_does_not_end_the_program() {
    let (mock, api) = api("wait");
    mock.script(|r| {
        r.path.contains("me/player").then(|| (429, vec![("Retry-After".into(), u64::MAX.to_string())], vec![]))
    });
    assert!(api.playback().is_err());
    assert!(api.playback().is_err());
}

#[test]
fn an_endless_token_does_not_end_the_program() {
    let (mock, api) = api("token");
    let tokens = format!(r#"{{"access_token":"a","refresh_token":"b","expires_in":{}}}"#, u64::MAX);
    mock.script(move |r| r.path.contains("api/token").then(|| (200, vec![], tokens.clone().into_bytes())));
    let _ = api.playback();
    assert!(mock.seen().iter().any(|r| r.path.contains("me/player")), "it went on with that token");
}

#[test]
fn an_endless_list_is_cut() {
    let (mock, api) = api("list");
    let page = format!(r#"{{"total":{},"items":[]}}"#, u64::MAX);
    mock.script(move |r| r.path.contains("me/tracks").then(|| (200, vec![], page.clone().into_bytes())));
    assert_eq!(api.chunk(&Source::Liked, 0).unwrap()[0].total, 100_000);
}

#[test]
fn a_pin_with_a_path_for_an_id_is_dropped() {
    let paths = Paths::under(&root("pins"));
    std::fs::create_dir_all(&paths.config).unwrap();
    let pin =
        |id| format!(r#"{{"kind":"Playlist","id":"{id}","name":"n","detail":"","by":[],"cover":null,"count":null}}"#);
    let text = format!(r#"{{"pinned":[{},{}]}}"#, pin("../me/albums?x="), pin("good1"));
    std::fs::write(paths.config.join("settings.json"), text).unwrap();
    let ids: Vec<_> = paths.load().pinned.iter().map(|shelf| shelf.id.to_string()).collect();
    assert_eq!(ids, ["good1"]);
}

/// Signing out while Spotify still answers the last step of a sign-in.
#[test]
fn a_cancelled_sign_in_stores_nothing() {
    let paths = Paths::under(&root("cancel"));
    let vault = Vault::file_only(paths.config.clone());
    let mock = Mock::start(vec![], Duration::from_millis(300));
    let mut engine = Engine::new(Net::mock(mock.port), vault.clone(), paths, || {});
    engine.sign_in(ID, false);
    let Msg::LoginLink(link) = engine.inbox.recv_timeout(Duration::from_secs(5)).unwrap() else { panic!() };
    let get = |name: &str| {
        let value = link.split(['?', '&']).find_map(|p| p.strip_prefix(name)?.strip_prefix('='));
        decode(value.unwrap()).unwrap()
    };
    let host = get("redirect_uri").replace("http://", "").replace("/callback", "");
    let mut browser = TcpStream::connect(&host).unwrap();
    write!(browser, "GET /callback?code=c&state={} HTTP/1.1\r\nHost: {host}\r\n\r\n", get("state")).unwrap();
    let _ = browser.read_to_string(&mut String::new());
    engine.sign_out();
    std::thread::sleep(Duration::from_secs(1));
    assert!(mock.seen().iter().any(|r| r.path.contains("api/token")), "the sign-in had come that far");
    assert!(!engine.inbox.try_iter().any(|m| matches!(m, Msg::SignedIn(_))));
    assert!(vault.load().is_none());
}

/// After a crash, the port in the old note may belong to any program.
#[test]
fn a_stranger_on_the_old_port_hears_nothing() {
    let paths = Paths::under(&root("stranger"));
    let data = paths.data.join("soloist");
    std::fs::create_dir_all(&data).unwrap();
    let stranger = TcpListener::bind("127.0.0.1:0").unwrap();
    std::fs::write(data.join("ws.port"), stranger.local_addr().unwrap().port().to_string()).unwrap();
    std::fs::write(data.join("soloist.pid"), "999999999").unwrap();
    std::fs::write(data.join("hush-key-saved"), "looks right").unwrap();
    let (tx, heard) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in stranger.incoming().flatten() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut socket = tungstenite::accept(stream).ok()?;
                let hello = r#"{"type":"auth_state","logged_in":true,"is_active":true}"#;
                socket.send(tungstenite::Message::text(hello)).ok()?;
                while let Ok(message) = socket.read() {
                    tx.send(message.to_string()).ok()?;
                }
                Some(())
            });
        }
    });
    let vault = Vault::file_only(paths.config.clone());
    vault.save(&Secret::new("refresh-1".into())).unwrap();
    let mock = Mock::start(vec![], Duration::ZERO);
    let engine = Engine::new(Net::mock(mock.port), vault, paths, || {});
    engine.resume(ID, false);
    // Not a program, so no real player starts either.
    engine.start_player(Some(PathBuf::from("Cargo.toml")));
    let end = Instant::now() + Duration::from_secs(8);
    loop {
        match engine.inbox.recv_timeout(end - Instant::now()).unwrap() {
            Msg::Player(Status::Ready) => panic!("a stranger was taken for Soloist"),
            Msg::Player(Status::Failed(_)) => break,
            _ => {}
        }
    }
    engine.send(Cmd::Start {
        start: Start::Context { uri: "spotify:playlist:private".into(), at: None },
        album: None,
        more: None,
    });
    let said = heard.recv_timeout(Duration::from_millis(700));
    assert!(said.is_err(), "it heard {said:?}");
    assert!(!data.join("ws.port").exists());
}
