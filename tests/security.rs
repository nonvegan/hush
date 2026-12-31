//! What has to hold even if somebody else sends the answers, writes the files or sits on the port.

use hush::api::{Api, Source, Start};
use hush::auth::Session;
use hush::config::{Config, Paths, fingerprint};
use hush::engine::{Cmd, Engine, Job, Msg};
use hush::mock::{Mock, Request};
use hush::net::{Net, decode};
use hush::secret::{Place, Secret, Vault};
use hush::soloist::Status;
use keyring_core::api::{Credential, CredentialApi, CredentialStoreApi};
use std::any::Any;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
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
    let pin = |id, by| {
        let by = format!(r#"[{{"name":"a","id":"{by}"}}]"#);
        format!(r#"{{"kind":"Playlist","id":"{id}","name":"n","detail":"","by":{by},"cover":null,"count":null}}"#)
    };
    let bad = "../me/albums?x=";
    let text = format!(r#"{{"pinned":[{},{},{}]}}"#, pin(bad, "a1"), pin("bad1", bad), pin("good1", "a1"));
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
    browser(&engine);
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

fn wait<T>(engine: &Engine, pick: impl Fn(Msg) -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let msg = engine.inbox.recv_timeout(end.saturating_duration_since(Instant::now())).expect("it never came");
        if let Some(found) = pick(msg) {
            return found;
        }
    }
}

fn signed_in(engine: &Engine) {
    wait(engine, |m| matches!(m, Msg::SignedIn(_)).then_some(()));
}

fn until(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Says yes on Spotify's page.
fn browser(engine: &Engine) {
    let link = wait(engine, |m| if let Msg::LoginLink(link) = m { Some(link) } else { None });
    let get = |name: &str| {
        let value = link.split(['?', '&']).find_map(|p| p.strip_prefix(name)?.strip_prefix('='));
        decode(value.unwrap()).unwrap()
    };
    let host = get("redirect_uri").replace("http://", "").replace("/callback", "");
    let mut browser = TcpStream::connect(&host).unwrap();
    write!(browser, "GET /callback?code=c&state={} HTTP/1.1\r\nHost: {host}\r\n\r\n", get("state")).unwrap();
    let _ = browser.read_to_string(&mut String::new());
}

type Answer = Option<(u16, Vec<(String, String)>, Vec<u8>)>;

fn ok(body: &str) -> Answer {
    Some((200, vec![], body.as_bytes().to_vec()))
}

/// Tokens that say which session they belong to: "new" to one from signing in, and "old" to the one
/// before. None lasts, so that each request renews them.
fn tokens(r: &Request) -> Answer {
    let new = ["authorization_code", "refresh_token=new"].iter().any(|part| r.body.contains(part));
    let name = if new { "new" } else { "old" };
    let body = format!(r#"{{"access_token":"{name}","refresh_token":"{name}","expires_in":0}}"#);
    r.path.contains("api/token").then(|| ok(&body)).flatten()
}

fn held(vault: &Vault) -> Option<String> {
    vault.load().map(|(secret, _)| secret.expose().to_owned())
}

/// An engine that is signed in, and what it works with.
fn world(name: &str, vault: impl Fn(PathBuf) -> Vault) -> (Engine, Mock, Vault, Paths) {
    let paths = Paths::under(&root(name));
    let vault = vault(paths.config.clone());
    vault.save(&Secret::new("refresh-1".into())).unwrap();
    let mock = Mock::start(vec![], Duration::ZERO);
    mock.script(tokens);
    let engine = Engine::new(Net::mock(mock.port), vault.clone(), paths.clone(), || {});
    engine.resume(ID, false);
    signed_in(&engine);
    (engine, mock, vault, paths)
}

/// A keychain in memory, in place of the one of the system. It can be locked, and slow.
#[derive(Default)]
struct Chain {
    items: Mutex<HashMap<String, Vec<u8>>>,
    locked: AtomicBool,
    /// How many milliseconds it takes to store something.
    slow: AtomicUsize,
    /// What it was asked to store last, also if it isn't done with that.
    asked: Mutex<String>,
}

struct ChainStore(Arc<Chain>);

struct ChainEntry(Arc<Chain>, String);

impl Chain {
    fn open(&self) -> keyring_core::Result<MutexGuard<'_, HashMap<String, Vec<u8>>>> {
        if self.locked.load(Ordering::SeqCst) {
            return Err(keyring_core::Error::NoStorageAccess("locked".into()));
        }
        Ok(self.items.lock().unwrap())
    }

    /// Only one test at a time can have it.
    fn install() -> (MutexGuard<'static, ()>, Arc<Self>) {
        static ONE: Mutex<()> = Mutex::new(());
        let guard = ONE.lock().unwrap_or_else(|e| e.into_inner());
        // The one of the system comes first, once, and is never touched after that.
        let _ = keyring::Entry::store_status();
        let chain = Arc::new(Self::default());
        keyring_core::set_default_store(Arc::new(ChainStore(chain.clone())));
        assert_eq!(keyring_core::get_default_store().unwrap().vendor(), "test");
        (guard, chain)
    }
}

impl CredentialStoreApi for ChainStore {
    fn vendor(&self) -> String {
        "test".into()
    }

    fn id(&self) -> String {
        "test".into()
    }

    fn build(&self, _: &str, user: &str, _: Option<&HashMap<&str, &str>>) -> keyring_core::Result<keyring_core::Entry> {
        Ok(keyring_core::Entry::new_with_credential(Arc::new(ChainEntry(self.0.clone(), user.into()))))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl CredentialApi for ChainEntry {
    fn set_secret(&self, secret: &[u8]) -> keyring_core::Result<()> {
        *self.0.asked.lock().unwrap() = String::from_utf8(secret.to_vec()).unwrap();
        std::thread::sleep(Duration::from_millis(self.0.slow.load(Ordering::SeqCst) as u64));
        self.0.open()?.insert(self.1.clone(), secret.to_vec());
        Ok(())
    }

    fn get_secret(&self) -> keyring_core::Result<Vec<u8>> {
        self.0.open()?.get(&self.1).cloned().ok_or(keyring_core::Error::NoEntry)
    }

    fn delete_credential(&self) -> keyring_core::Result<()> {
        self.0.open()?.remove(&self.1).map(drop).ok_or(keyring_core::Error::NoEntry)
    }

    fn get_credential(&self) -> keyring_core::Result<Option<Arc<Credential>>> {
        Ok(None)
    }

    fn get_specifiers(&self) -> Option<(String, String)> {
        None
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Has Spotify take long to say whose session a new one is, and counts how often it is asked.
fn slow_to_say(mock: &Mock) -> Arc<AtomicUsize> {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    mock.script(move |r| {
        if r.path.ends_with("v1/me") {
            count.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(400));
        }
        tokens(r)
    });
    asked
}

/// Nobody is signed in, and nothing brings the session back.
fn stays_signed_out(engine: &Engine, mock: &Mock, vault: &Vault) {
    std::thread::sleep(Duration::from_millis(1200));
    assert!(!engine.inbox.try_iter().any(|m| matches!(m, Msg::SignedIn(_))));
    assert_eq!(held(vault), None);
    let before = mock.seen().len();
    engine.load(Job::Account);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(mock.seen().len(), before);
    assert_eq!(held(vault), None);
}

#[test]
fn signing_out_ends_a_sign_in_that_still_asks_whose_it_is() {
    let (mut engine, mock, vault, _) = world("late-out", Vault::file_only);
    let asked = slow_to_say(&mock);
    engine.sign_in(ID, false);
    browser(&engine);
    until("the question", || asked.load(Ordering::SeqCst) > 0);
    engine.sign_out();
    stays_signed_out(&engine, &mock, &vault);
}

#[test]
fn signing_out_ends_a_sign_in_that_is_just_being_stored() {
    let (_guard, chain) = Chain::install();
    let (mut engine, mock, vault, paths) = world("late-store", Vault::new);
    mock.script(tokens);
    chain.slow.store(400, Ordering::SeqCst);
    engine.sign_in(ID, true);
    browser(&engine);
    until("the keychain is asked", || *chain.asked.lock().unwrap() == "new");
    let before = Instant::now();
    engine.sign_out();
    assert!(before.elapsed() < Duration::from_millis(200), "the window waited for the keychain");
    stays_signed_out(&engine, &mock, &vault);
    assert!(chain.items.lock().unwrap().is_empty() && !paths.cache.join("library").exists());
}

#[test]
fn cancelling_leaves_the_session_that_was_there() {
    let (_guard, chain) = Chain::install();
    let (mut engine, mock, vault, _) = world("cancel-more", Vault::new);
    let works = |engine: &Engine| {
        engine.load(Job::Account);
        wait(engine, |m| match m {
            Msg::Account(_) => Some(()),
            Msg::SignedIn(_) | Msg::SignedOut | Msg::Another => panic!("the session changed"),
            _ => None,
        });
    };
    // While Spotify is asked whose it is.
    let asked = slow_to_say(&mock);
    engine.sign_in(ID, false);
    browser(&engine);
    until("the question", || asked.load(Ordering::SeqCst) > 0);
    engine.cancel_sign_in();
    std::thread::sleep(Duration::from_millis(600));
    assert_ne!(held(&vault).as_deref(), Some("new"));
    works(&engine);
    assert_eq!(held(&vault).as_deref(), Some("old"));

    // While the keychain is asked.
    mock.script(tokens);
    chain.slow.store(300, Ordering::SeqCst);
    engine.sign_in(ID, false);
    browser(&engine);
    until("the keychain is asked", || *chain.asked.lock().unwrap() == "new");
    engine.cancel_sign_in();
    until("the keychain is asked again", || *chain.asked.lock().unwrap() == "old");
    chain.slow.store(0, Ordering::SeqCst);
    until("the old token is back", || held(&vault).as_deref() == Some("old"));
    let requests = mock.seen().len();
    works(&engine);
    assert!(mock.seen()[requests..].iter().any(|r| r.body.contains("refresh_token=old")));
}

/// The end of the program doesn't wait for Spotify, and the session is still there at the next start.
#[test]
fn quitting_during_a_sign_in_is_quick() {
    let (mut engine, mock, vault, _) = world("quit", Vault::file_only);
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    mock.script(move |r| {
        if r.path.ends_with("v1/me") {
            count.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_secs(8));
        }
        tokens(r)
    });
    engine.sign_in(ID, false);
    browser(&engine);
    until("the question", || asked.load(Ordering::SeqCst) > 0);
    let before = Instant::now();
    drop(engine);
    assert!(before.elapsed() < Duration::from_secs(7), "it took {:?}", before.elapsed());
    assert!(held(&vault).is_some_and(|token| token != "new"));
}

#[test]
fn signing_in_right_after_signing_out_works() {
    let (mut engine, mock, vault, _) = world("again", Vault::file_only);
    let asked = slow_to_say(&mock);
    engine.sign_in(ID, false);
    browser(&engine);
    until("the question", || asked.load(Ordering::SeqCst) > 0);
    engine.sign_out();
    engine.sign_in(ID, false);
    browser(&engine);
    signed_in(&engine);
    std::thread::sleep(Duration::from_millis(600));
    assert!(!engine.inbox.try_iter().any(|m| matches!(m, Msg::SignedIn(_) | Msg::SignedOut)));
    assert!(held(&vault).is_some());
    engine.load(Job::Account);
    wait(&engine, |m| matches!(m, Msg::Account(_)).then_some(()));
}

#[test]
fn a_sign_in_that_cannot_be_stored_leaves_the_old_session() {
    let (mut engine, mock, vault, _) = world("unstored", Vault::file_only);
    mock.script(|r| match r.body.contains("authorization_code") {
        true => ok(r#"{"access_token":"a","expires_in":3600}"#),
        false => tokens(r),
    });
    engine.sign_in(ID, false);
    browser(&engine);
    wait(&engine, |m| matches!(m, Msg::LoginFailed(_)).then_some(()));
    engine.load(Job::Account);
    wait(&engine, |m| match m {
        Msg::SignedOut => panic!("the old session ended"),
        m => matches!(m, Msg::Account(_)).then_some(()),
    });
    assert_eq!(held(&vault).as_deref(), Some("old"));
}

#[test]
fn a_full_disk_during_a_sign_in_leaves_the_old_session() {
    let (mut engine, mock, vault, paths) = world("full", Vault::file_only);
    mock.script(tokens);
    // Nothing can be written there.
    std::fs::remove_dir_all(&paths.config).unwrap();
    std::fs::write(&paths.config, "").unwrap();
    engine.sign_in(ID, false);
    browser(&engine);
    wait(&engine, |m| matches!(m, Msg::LoginFailed(_)).then_some(()));
    std::fs::remove_file(&paths.config).unwrap();
    engine.load(Job::Account);
    wait(&engine, |m| match m {
        Msg::SignedOut => panic!("the old session ended"),
        m => matches!(m, Msg::Account(_)).then_some(()),
    });
    assert_eq!(held(&vault).as_deref(), Some("old"));
}

/// Signs in after the session of "you" has ended by itself. Returns whether that counts as another
/// account, and whether the player on this computer is still paired. Spotify says `who` it is.
fn next_account(name: &str, before: Option<&str>, who: Option<&'static str>) -> (bool, bool, usize) {
    let paths = Paths::under(&root(name));
    let config = Config { owner: before.map(fingerprint), ..Config::default() };
    paths.save(&config).unwrap();
    let paired = paths.data.join("soloist/credentials");
    std::fs::create_dir_all(paired.parent().unwrap()).unwrap();
    std::fs::write(&paired, "of the one before").unwrap();
    let mock = Mock::start(vec![], Duration::ZERO);
    mock.script(move |r| {
        let me = r.path.ends_with("v1/me");
        me.then(|| match who {
            Some(id) => ok(&format!(r#"{{"id":"{id}"}}"#)),
            None => Some((400, vec![], b"{}".to_vec())),
        })?
    });
    let mut engine = Engine::new(Net::mock(mock.port), Vault::file_only(paths.config.clone()), paths, || {});
    engine.sign_in(ID, false);
    browser(&engine);
    let other = std::cell::Cell::new(false);
    wait(&engine, |m| {
        other.set(other.get() || matches!(m, Msg::Another));
        matches!(m, Msg::SignedIn(_)).then_some(())
    });
    let asked = mock.seen().iter().filter(|r| r.path.ends_with("v1/me")).count();
    // It has done everything it was told to by then.
    drop(engine);
    (other.get(), paired.exists(), asked)
}

#[test]
fn another_account_does_not_get_the_player_of_the_one_before() {
    assert_eq!(next_account("other", Some("you"), Some("somebody")), (true, false, 1));
    assert_eq!(next_account("same", Some("you"), Some("you")), (false, true, 1));
    // From before Hush knew whose things these are.
    assert_eq!(next_account("first", None, Some("somebody")), (false, true, 1));
    // Asked once more, and then it could be anybody.
    assert_eq!(next_account("unknown", Some("you"), None), (true, false, 2));
}

#[test]
fn an_account_that_becomes_known_later_counts_as_the_one_before() {
    let (mut engine, mock, _, paths) = world("known", Vault::file_only);
    let paired = paths.data.join("soloist/credentials");
    std::fs::create_dir_all(paired.parent().unwrap()).unwrap();
    std::fs::write(&paired, "of the one before").unwrap();
    engine.load(Job::Account);
    wait(&engine, |m| matches!(m, Msg::Account(_)).then_some(()));
    mock.script(|r| r.path.ends_with("v1/me").then(|| ok(r#"{"id":"somebody"}"#)).flatten());
    // Allowing more, but as somebody else in the browser.
    engine.sign_in(ID, false);
    browser(&engine);
    wait(&engine, |m| match m {
        Msg::SignedIn(_) => panic!("nobody was told that it is another account"),
        m => matches!(m, Msg::Another).then_some(()),
    });
    signed_in(&engine);
    until("the player is unpaired", || !paired.exists());
}

#[test]
fn what_one_account_liked_is_not_saved_for_the_next() {
    let (mut engine, mock, _, _) = world("wishes", Vault::file_only);
    let who = |r: &Request| {
        let name = if r.body.contains("authorization_code") { "B" } else { "A" };
        let body = format!(r#"{{"access_token":"{name}","refresh_token":"r","expires_in":3600}}"#);
        r.path.contains("api/token").then(|| ok(&body)).flatten()
    };
    // The first one has to wait, and the second waits behind it.
    let mut busy = true;
    mock.script(move |r| {
        if r.path.contains("first") && std::mem::take(&mut busy) {
            return Some((429, vec![("Retry-After".into(), "2".into())], vec![]));
        }
        who(r)
    });
    let saves = || mock.seen().into_iter().filter(|r| r.path.contains("me/library?")).collect::<Vec<_>>();
    engine.load(Job::Save("spotify:track:first".into(), true));
    until("the first one", || !saves().is_empty());
    engine.load(Job::Save("spotify:track:second".into(), true));
    engine.load(Job::Save("spotify:track:third".into(), false));
    engine.sign_out();
    engine.sign_in(ID, false);
    browser(&engine);
    signed_in(&engine);
    // The same song as before, but wanted by the one who is there now.
    engine.load(Job::Save("spotify:track:third".into(), true));
    let third = || saves().iter().any(|r| r.path.ends_with("third"));
    until("the last one", third);
    std::thread::sleep(Duration::from_millis(300));
    let seen: Vec<_> = saves().into_iter().map(|r| (r.bearer.unwrap(), r.method, r.path)).collect();
    let (first, rest): (Vec<_>, Vec<_>) = seen.iter().partition(|(.., path)| path.ends_with("first"));
    assert!(first.iter().all(|(who, ..)| who == "A"), "{seen:?}");
    assert_eq!(rest.len(), 1, "{seen:?}");
    assert!(rest[0].0 == "B" && rest[0].1 == "PUT" && rest[0].2.ends_with("third"), "{seen:?}");
}

#[test]
fn a_locked_keychain_is_no_successful_sign_out() {
    let (_guard, chain) = Chain::install();
    let (mut engine, _mock, vault, _) = world("locked", Vault::new);
    assert_eq!(engine.place(), Some(Place::Keychain));
    chain.locked.store(true, Ordering::SeqCst);
    engine.sign_out();
    let why = wait(&engine, |m| if let Msg::Problem(why) = m { Some(why) } else { None });
    assert!(why.contains("could not be deleted"), "{why}");

    // Without a lock it goes without a word.
    chain.locked.store(false, Ordering::SeqCst);
    engine.resume(ID, false);
    signed_in(&engine);
    engine.sign_out();
    until("the token is gone", || held(&vault).is_none());
    std::thread::sleep(Duration::from_millis(100));
    assert!(!engine.inbox.try_iter().any(|m| matches!(m, Msg::Problem(_))));
}

#[test]
fn it_is_known_where_a_renewed_token_went() {
    let (_guard, chain) = Chain::install();
    let (engine, mock, vault, paths) = world("where", Vault::new);
    mock.script(tokens);
    let renew = || {
        engine.load(Job::Account);
        wait(&engine, |m| matches!(m, Msg::Account(_)).then_some(()));
    };
    renew();
    assert_eq!(engine.place(), Some(Place::Keychain));
    chain.locked.store(true, Ordering::SeqCst);
    renew();
    assert_eq!(engine.place(), Some(Place::PrivateFile));
    assert_eq!(std::fs::read_to_string(paths.config.join("session")).unwrap(), "old");

    // Nor can the file be written.
    std::fs::remove_dir_all(&paths.config).unwrap();
    std::fs::write(&paths.config, "").unwrap();
    renew();
    assert_eq!(engine.place(), None);

    // Before the end of the program it is tried once more.
    std::fs::remove_file(&paths.config).unwrap();
    chain.locked.store(false, Ordering::SeqCst);
    chain.items.lock().unwrap().clear();
    drop(engine);
    assert_eq!(vault.load().map(|(s, place)| (s.expose().to_owned(), place)), Some(("old".into(), Place::Keychain)));
}
