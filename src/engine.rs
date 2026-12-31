//! Background work. The interface never waits: it sends a command and draws the answer
//! when it arrives.
//!
//! One thread owns playback, so commands keep their order. Lists and pictures load on
//! their own threads, newest request first, so the page you just opened never queues
//! behind the one you left.

use crate::api::{Account, Api, Change, Chunk, Repeat, Source, Start};
use crate::auth::{Login, LoginError, Session, Tokens, Verdict};
use crate::cache::Cache;
use crate::config::{Paths, fingerprint};
use crate::lyrics::{self, Lyrics};
use crate::model::*;
use crate::net::{Error, Net};
use crate::requests::Entry;
use crate::secret::{Place, Secret, Vault};
use crate::soloist::{self, Event, Heard, Status};
use serde_json::json;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const LOADERS: usize = 3;
const PAINTERS: usize = 4;
/// More covers than fit on a large screen.
const WAITING: usize = 80;
/// How many songs to hand over when a list can't be played as a whole.
const RUN: usize = 100;
/// How long the end of the program waits for something that must be stored.
const LAST_WAIT: Duration = Duration::from_secs(3);

/// Spotify forgets all but the last 50 songs, which is a bit more than two hours of music.
const REMEMBER: Duration = Duration::from_secs(3600);

/// Where songs were played from, with the time, under this name in the cache.
const RECENTS: &str = "recents 2";

#[derive(Clone, Debug)]
pub struct Playing {
    pub track: Option<Track>,
    pub playing: bool,
    pub ms: u64,
    pub at: Instant,
    pub shuffle: bool,
    pub repeat: Repeat,
    pub volume: Option<u8>,
    /// The device tells its volume but takes no other, as many phones do.
    pub fixed: bool,
    pub device: Option<Text>,
    /// Coming out of this computer, so commands skip the internet.
    pub local: bool,
    pub context: Option<Text>,
}

impl Default for Playing {
    fn default() -> Self {
        Self {
            track: None,
            playing: false,
            ms: 0,
            at: Instant::now(),
            shuffle: false,
            repeat: Repeat::Off,
            volume: None,
            fixed: false,
            device: None,
            local: false,
            context: None,
        }
    }
}

impl Playing {
    pub fn position(&self) -> u64 {
        let moved = if self.playing { self.at.elapsed().as_millis() as u64 } else { 0 };
        let end = self.track.as_ref().map_or(u64::MAX, |t| t.ms);
        (self.ms + moved).min(end)
    }

    pub fn move_to(&mut self, ms: u64) {
        self.ms = ms;
        self.at = Instant::now();
    }

    pub fn set_playing(&mut self, playing: bool) {
        self.move_to(self.position());
        self.playing = playing;
    }
}

#[derive(Clone, Debug)]
pub enum Cmd {
    Resume,
    Pause,
    Next,
    /// As many songs ahead, to one further down the queue.
    Skip(usize),
    Previous,
    Seek(u64),
    Volume(u8),
    Shuffle(bool),
    Repeat(Repeat),
    /// `more` says where further songs of the same list are, if `start` ran out of loaded ones.
    Start {
        start: Start,
        album: Option<Text>,
        more: Option<(Source, usize)>,
    },
    Enqueue(Text),
    Transfer(Text),
    Devices,
    Refresh,
    Local(Event),
    SignedIn,
    SignedOut,
}

#[derive(Clone, Debug)]
pub enum Job {
    Chunk(Source, usize),
    Saved(Text),
    Save(Text, bool),
    Change(Change),
    /// Who is signed in, and what they allowed.
    Account,
    Lyrics(Box<Track>),
    /// The picture of an artist. Songs and albums only come with the name.
    Portrait(Text),
    /// Writes down what was played, before Spotify forgets it.
    Remember,
}

pub struct Picture {
    pub url: Text,
    pub size: [usize; 2],
    pub rgb: Vec<u8>,
}

pub enum Msg {
    LoginLink(String),
    LoginFailed(String),
    /// Somebody else than before is about to be signed in, or somebody unknown.
    Another,
    SignedIn(Place),
    /// The fingerprint of who just signed in.
    Owner(String),
    SignedOut,
    Chunk(Chunk),
    ChunkFailed(Source, usize, Error),
    Playing(Playing),
    Devices(Vec<Device>),
    PickDevice,
    Saved(Text, bool),
    SaveFailed(Text, bool, Error),
    Account(Account),
    /// With the playlist, if it is a new one.
    Changed(Change, Result<Option<Shelf>, Error>),
    Queued,
    Lyrics(Text, Result<Lyrics, Error>),
    /// The picture of the artist with this id.
    Portrait(Text, Covers),
    Picture(Picture),
    /// True if trying again later may help.
    PictureFailed(Text, bool),
    Player(Status),
    Problem(String),
}

/// Last in, first out.
struct Stack<T> {
    items: Mutex<(Vec<T>, bool)>,
    ready: Condvar,
}

impl<T> Stack<T> {
    fn new() -> Arc<Self> {
        Arc::new(Self { items: Mutex::new((Vec::new(), true)), ready: Condvar::new() })
    }

    fn push(&self, item: T) {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).0.push(item);
        self.ready.notify_one();
    }

    fn pop(&self) -> Option<T> {
        let guard = self.items.lock().unwrap_or_else(|e| e.into_inner());
        let mut guard =
            self.ready.wait_while(guard, |(items, open)| items.is_empty() && *open).unwrap_or_else(|e| e.into_inner());
        if guard.1 { guard.0.pop() } else { None }
    }

    fn drop_oldest(&self, keep: usize) -> Option<T> {
        let mut items = self.items.lock().unwrap_or_else(|e| e.into_inner());
        (items.0.len() > keep).then(|| items.0.remove(0))
    }

    fn clear(&self) {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).0.clear();
    }

    fn close(&self) {
        self.items.lock().unwrap_or_else(|e| e.into_inner()).1 = false;
        self.ready.notify_all();
    }
}

type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone)]
struct Out {
    tx: Sender<Msg>,
    wake: Wake,
    api: Shared,
    /// The fingerprint of the account that Hush is used with, or was used with last. Only changed
    /// while `api` is locked.
    owner: Arc<Mutex<Option<String>>>,
}

impl Out {
    fn send(&self, msg: Msg) {
        if self.tx.send(msg).is_ok() {
            (self.wake)();
        }
    }

    /// For what belongs to an account. Drops it if that account was left meanwhile. The lock
    /// makes sure that nothing arrives after `Engine::sign_out` returned.
    fn tell(&self, api: &Arc<Api>, msg: Msg) {
        let now = self.api.read().unwrap_or_else(|e| e.into_inner());
        if now.as_ref().is_some_and(|now| Arc::ptr_eq(now, api)) {
            self.send(msg);
        }
    }

    /// Notes whose session this is, and tells it.
    fn known(&self, api: &Arc<Api>, account: Account) {
        let now = self.api.read().unwrap_or_else(|e| e.into_inner());
        if now.as_ref().is_some_and(|now| Arc::ptr_eq(now, api)) {
            self.belongs(Some(fingerprint(&account.id)));
            self.send(Msg::Account(account));
        }
    }

    fn owner(&self) -> Option<String> {
        self.owner.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn belongs(&self, owner: Option<String>) {
        *self.owner.lock().unwrap_or_else(|e| e.into_inner()) = owner;
    }

    fn fail(&self, api: &Arc<Api>, error: Error) {
        match error {
            Error::SignedOut => self.ended(api),
            other => self.tell(api, Msg::Problem(other.to_string())),
        }
    }

    /// Leaves a session that ended and reports it, once. A late answer to an old session must
    /// not close a new one.
    fn ended(&self, api: &Arc<Api>) {
        let mut now = self.api.write().unwrap_or_else(|e| e.into_inner());
        if now.take_if(|now| Arc::ptr_eq(now, api)).is_some() {
            self.send(Msg::SignedOut);
        }
    }
}

/// Work on the keychain and the cache, one after the other: signing in must not overtake the
/// sign-out before it. Nothing ends the thread.
type Chore = Option<Box<dyn FnOnce() + Send>>;

type Shared = Arc<RwLock<Option<Arc<Api>>>>;

/// A song or a place to save, or no longer, for the account that asked for it.
type Wish = (Arc<Api>, Text, bool);

fn current(api: &Shared) -> Option<Arc<Api>> {
    api.read().unwrap_or_else(|e| e.into_inner()).clone()
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Attention {
    Hidden,
    Visible,
    Focused,
}

pub struct Engine {
    pub inbox: Receiver<Msg>,
    commands: Sender<Cmd>,
    jobs: Arc<Stack<Job>>,
    pictures: Arc<Stack<Text>>,
    api: Shared,
    attention: Arc<AtomicU8>,
    out: Out,
    net: Net,
    vault: Vault,
    paths: Paths,
    cache: Cache,
    login: Option<Arc<AtomicBool>>,
    chores: Sender<Chore>,
    chores_done: Receiver<()>,
    saves: Sender<Wish>,
    changes: Sender<(Arc<Api>, Change)>,
    player: Sender<Order>,
    keeper: Option<JoinHandle<()>>,
    notes: soloist::Notes,
    /// Ends whatever the keeper is waiting for.
    closing: Arc<AtomicBool>,
    /// Ends the hourly look at what was played.
    _hours: Sender<()>,
}

/// What the player on this computer should do. Carried out one after the other, away from the
/// window: starting and stopping a program can take a second.
enum Order {
    Start(Option<PathBuf>),
    Save(Option<PathBuf>, Secret),
    Stop,
    Erase,
    /// The program ends. Nothing after it counts.
    End,
}

struct Keeper {
    home: soloist::Home,
    notes: soloist::Notes,
    out: Out,
    commands: Sender<Cmd>,
    closing: Arc<AtomicBool>,
    running: Option<(Arc<AtomicBool>, JoinHandle<()>)>,
}

impl Keeper {
    fn run(mut self, orders: &Receiver<Order>) {
        while let Ok(order) = orders.recv() {
            match order {
                Order::Start(chosen) => {
                    self.stop();
                    self.start(chosen);
                }
                Order::Save(chosen, key) => {
                    self.tell(Status::Saving);
                    self.stop();
                    self.tell(Status::Saving);
                    match soloist::find(chosen.as_deref()) {
                        None => self.tell(Status::NotFound),
                        Some(program) => match self.home.save_key(&program, key.expose(), &self.closing) {
                            Ok(()) => self.start(chosen),
                            Err(status) => self.tell(status),
                        },
                    }
                }
                Order::Stop => self.stop(),
                Order::End => break,
                Order::Erase => {
                    self.stop();
                    if let Some(left) = self.home.erase() {
                        self.out.send(Msg::Problem(format!("Please delete this folder yourself: {}", left.display())));
                    }
                }
            }
        }
        self.stop();
    }

    fn tell(&self, status: Status) {
        self.out.send(Msg::Player(status));
    }

    fn start(&mut self, chosen: Option<PathBuf>) {
        if self.closing.load(Ordering::Relaxed) {
            return;
        }
        let Some(program) = soloist::find(chosen.as_deref()) else { return self.tell(Status::NotFound) };
        if !self.home.has_key() {
            return self.tell(Status::NeedsKey);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let home = soloist::Home { data: self.home.data.clone(), cache: self.home.cache.clone() };
        let (flag, out, commands) = (stop.clone(), self.out.clone(), self.commands.clone());
        let notes = self.notes.clone();
        let handle = thread::spawn(move || {
            soloist::run(
                &home,
                &program,
                &notes,
                &flag,
                |status| out.send(Msg::Player(status)),
                |event| drop(commands.send(Cmd::Local(event))),
            );
        });
        self.running = Some((stop, handle));
    }

    fn stop(&mut self) {
        if let Some((stop, handle)) = self.running.take() {
            stop.store(true, Ordering::Relaxed);
            let _ = handle.join();
        }
    }
}

impl Engine {
    pub fn new(net: Net, vault: Vault, paths: Paths, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tx, inbox) = mpsc::channel();
        let (commands, orders) = mpsc::channel();
        let api = Shared::default();
        let owner = Arc::new(Mutex::new(paths.load().owner));
        let out = Out { tx, wake: Arc::new(wake), api: api.clone(), owner };
        let (player, player_orders) = mpsc::channel();
        let (chores, list) = mpsc::channel::<Chore>();
        let (done, chores_done) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(Some(chore)) = list.recv() {
                chore();
            }
            let _ = done.send(());
        });
        let (saves, hearts) = mpsc::channel();
        let (hours, over) = mpsc::channel::<()>();
        let jobs = Stack::new();
        let hourly = jobs.clone();
        thread::spawn(move || {
            while over.recv_timeout(REMEMBER) == Err(RecvTimeoutError::Timeout) {
                hourly.push(Job::Remember);
            }
        });
        let theirs = out.clone();
        thread::spawn(move || save(&hearts, &theirs));
        let (changes, asked) = mpsc::channel();
        let theirs = out.clone();
        thread::spawn(move || change(&asked, &theirs));
        let mut engine = Self {
            inbox,
            commands,
            jobs,
            pictures: Stack::new(),
            api,
            attention: Arc::new(AtomicU8::new(Attention::Focused as u8)),
            out,
            net,
            vault,
            cache: Cache::new(paths.cache.join("library")),
            paths,
            login: None,
            chores,
            chores_done,
            saves,
            changes,
            player,
            keeper: None,
            notes: soloist::Notes::default(),
            closing: Arc::default(),
            _hours: hours,
        };
        let keeper = Keeper {
            home: engine.home(),
            notes: engine.notes.clone(),
            out: engine.out.clone(),
            commands: engine.commands.clone(),
            closing: engine.closing.clone(),
            running: None,
        };
        engine.keeper = Some(thread::spawn(move || keeper.run(&player_orders)));
        let conductor = Conductor {
            api: engine.api.clone(),
            out: engine.out.clone(),
            attention: engine.attention.clone(),
            home: engine.home(),
            now: Playing::default(),
            local_ready: false,
            device_id: None,
            polls: Vec::new(),
            trouble: 0,
        };
        thread::spawn(move || conductor.run(&orders));
        for _ in 0..LOADERS {
            let (jobs, api, out) = (engine.jobs.clone(), engine.api.clone(), engine.out.clone());
            let (cache, net) = (engine.cache.clone(), engine.net.clone());
            thread::spawn(move || {
                while let Some(job) = jobs.pop() {
                    if let Job::Lyrics(track) = job {
                        let found = lyrics::fetch(&net, &track);
                        out.send(Msg::Lyrics(track.uri, found));
                    } else if let Some(api) = current(&api) {
                        load(&api, job, &out, &cache);
                    }
                }
            });
        }
        for _ in 0..PAINTERS {
            let (pictures, net, out) = (engine.pictures.clone(), engine.net.clone(), engine.out.clone());
            let cache = engine.cache.clone();
            thread::spawn(move || {
                while let Some(url) = pictures.pop() {
                    let name = cover_name(&url);
                    if let Some(picture) = cache.get(&name).and_then(|bytes| paint(url.clone(), &bytes)) {
                        out.send(Msg::Picture(picture));
                        continue;
                    }
                    out.send(match net.image(&url) {
                        Ok(bytes) => match paint(url.clone(), &bytes) {
                            Some(picture) => {
                                cache.put(&name, &bytes);
                                Msg::Picture(picture)
                            }
                            None => {
                                net.requests.add("READ", &url, Err("not a picture".into()), Duration::ZERO);
                                Msg::PictureFailed(url, false)
                            }
                        },
                        Err(e) => Msg::PictureFailed(url, e.pause(0).is_some()),
                    });
                }
            });
        }
        engine
    }

    fn home(&self) -> soloist::Home {
        soloist::Home { data: self.paths.data.join("soloist"), cache: self.paths.cache.join("soloist") }
    }

    pub fn send(&self, cmd: Cmd) {
        let _ = self.commands.send(cmd);
    }

    /// The latest requests, newest first.
    pub fn requests(&self) -> Vec<Entry> {
        self.net.requests.recent()
    }

    pub fn load(&self, job: Job) {
        match job {
            // Both are for the account that is there now, and no later one.
            Job::Save(uri, saved) => {
                if let Some(api) = current(&self.api) {
                    let _ = self.saves.send((api, uri, saved));
                }
            }
            Job::Change(change) => {
                if let Some(api) = current(&self.api) {
                    let _ = self.changes.send((api, change));
                }
            }
            job => self.jobs.push(job),
        }
    }

    fn chore(&self, chore: impl FnOnce() + Send + 'static) {
        let _ = self.chores.send(Some(Box::new(chore)));
    }

    /// The latest is fetched first. Returns the one given up for it, if too many are waiting:
    /// after a fast scroll the oldest are long out of sight.
    pub fn picture(&self, url: Text) -> Option<Text> {
        self.pictures.push(url);
        self.pictures.drop_oldest(WAITING)
    }

    pub fn updater(&self) -> crate::update::Updater {
        crate::update::Updater::new(self.net.clone(), self.paths.cache.join("update"), self.out.wake.clone())
    }

    pub fn attention(&self, now: Attention) {
        let before = self.attention.swap(now as u8, Ordering::Relaxed);
        let hidden = Attention::Hidden as u8;
        if before != now as u8 && now as u8 != hidden && (now == Attention::Focused || before == hidden) {
            self.send(Cmd::Refresh);
        }
    }

    /// Picks up the last session, away from the first frame: a locked keychain can be slow.
    pub fn resume(&self, client_id: &str, keep: bool) {
        let (net, vault, client_id) = (self.net.clone(), self.vault.clone(), client_id.to_owned());
        let (shared, out, commands) = (self.api.clone(), self.out.clone(), self.commands.clone());
        let cache = self.cache.clone();
        self.chore(move || match Session::resume(net.clone(), &client_id, vault.clone()) {
            Some((session, place)) => {
                if keep {
                    cache.open(&vault);
                }
                {
                    let mut now = shared.write().unwrap_or_else(|e| e.into_inner());
                    *now = Some(Arc::new(Api::new(net, session)));
                    // Before anything can arrive that belongs to this account.
                    out.send(Msg::SignedIn(place));
                }
                let _ = commands.send(Cmd::SignedIn);
            }
            None => out.send(Msg::SignedOut),
        });
    }

    pub fn sign_in(&mut self, client_id: &str, keep: bool) {
        self.cancel_sign_in();
        let cancel = Arc::new(AtomicBool::new(false));
        self.login = Some(cancel.clone());
        let (net, client_id, chores) = (self.net.clone(), client_id.to_owned(), self.chores.clone());
        let arrival = Arrival {
            net: net.clone(),
            client_id: client_id.clone(),
            keep,
            cancel: cancel.clone(),
            vault: self.vault.clone(),
            cache: self.cache.clone(),
            out: self.out.clone(),
            commands: self.commands.clone(),
            player: self.player.clone(),
        };
        let out = self.out.clone();
        thread::spawn(move || {
            let failed = |why: String| out.send(Msg::LoginFailed(why));
            let login = match Login::begin(&client_id) {
                Ok(login) => login,
                Err(e) => return failed(format!("Could not wait for the browser: {}", e.kind())),
            };
            out.send(Msg::LoginLink(login.url()));
            match login.finish(&net, &cancel) {
                Ok(tokens) => drop(chores.send(Some(Box::new(move || arrival.run(tokens))))),
                Err(LoginError::Cancelled) => {}
                Err(LoginError::TimedOut) => failed("The browser didn't come back within five minutes.".into()),
                Err(LoginError::Refused(why)) if why == "access_denied" => failed("You declined the request.".into()),
                Err(LoginError::Refused(why)) => failed(format!("Spotify refused the sign-in: {why}")),
                Err(LoginError::Failed(Error::SignedOut)) => {
                    failed("Spotify didn't accept the sign-in. Check the Client ID.".into());
                }
                Err(LoginError::Failed(e)) => failed(e.to_string()),
            }
        });
    }

    pub fn cancel_sign_in(&mut self) {
        if let Some(cancel) = self.login.take() {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    /// Forgets the session, the local player's session and everything still queued.
    pub fn sign_out(&mut self) {
        self.cancel_sign_in();
        self.order(Order::Erase);
        self.jobs.clear();
        self.pictures.clear();
        let api = {
            let mut now = self.api.write().unwrap_or_else(|e| e.into_inner());
            self.out.belongs(None);
            // What arrived already is about the account too, or a sign-in that just ended.
            self.inbox.try_iter().for_each(drop);
            now.take()
        };
        let (cache, vault, out) = (self.cache.clone(), self.vault.clone(), self.out.clone());
        self.chore(move || {
            let gone = match api {
                Some(api) => api.forget(),
                None => vault.clear(),
            };
            cache.erase(&vault);
            if !gone {
                let how = "To be safe, remove Hush on your Spotify account page.";
                out.send(Msg::Problem(format!("The session could not be deleted from this computer. {how}")));
            }
        });
        self.send(Cmd::SignedOut);
    }

    /// Keeps lists and covers for the next start, or throws them away.
    pub fn keep(&self, keep: bool) {
        let (cache, vault) = (self.cache.clone(), self.vault.clone());
        self.chore(move || if keep { cache.open(&vault) } else { cache.erase(&vault) });
    }

    /// Where the session is kept. Nothing if it couldn't be stored.
    pub fn place(&self) -> Option<Place> {
        current(&self.api).and_then(|api| api.place())
    }

    fn order(&self, order: Order) {
        let _ = self.player.send(order);
    }

    pub fn start_player(&self, chosen: Option<PathBuf>) {
        self.order(Order::Start(chosen));
    }

    /// The player on this computer while it runs.
    pub fn player_process(&self) -> Option<u32> {
        self.home().process()
    }

    /// Whether the key given to Soloist looked like one from its page. Nothing if that isn't known.
    pub fn player_key_looks_right(&self) -> Option<bool> {
        self.home().key_looks_right()
    }

    /// How connecting an account went, to show to somebody who can help.
    pub fn player_report(&self, status: &Status) -> String {
        let key = match self.player_key_looks_right() {
            Some(true) => "starts with spak_, as it should",
            Some(false) => "does not start with spak_",
            None => "unknown",
        };
        let (version, system) = (env!("CARGO_PKG_VERSION"), std::env::consts::OS);
        format!(
            "Hush {version} on {system}\nState: {:?}\nKey: {key}\n\n{}",
            soloist::discreet(status),
            self.notes.text()
        )
    }

    pub fn stop_player(&self) {
        self.order(Order::Stop);
    }

    /// Unpairs the player on this computer and deletes its folders.
    pub fn erase_player(&self) {
        self.order(Order::Erase);
    }

    pub fn save_player_key(&self, chosen: Option<PathBuf>, key: Secret) {
        self.order(Order::Save(chosen, key));
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.cancel_sign_in();
        self.jobs.close();
        self.pictures.close();
        self.closing.store(true, Ordering::Relaxed);
        if let Some(api) = current(&self.api) {
            api.finish(LAST_WAIT);
            self.chore(move || api.settle());
        }
        let _ = self.chores.send(None);
        // A keychain can be locked, and then nobody waits for it for long.
        let _ = self.chores_done.recv_timeout(LAST_WAIT);
        // Stops the player as well.
        self.order(Order::End);
        if let Some(keeper) = self.keeper.take() {
            let _ = keeper.join();
        }
    }
}

/// A sign-in after the browser came back. The session that is there goes on until the new one is
/// stored, and nothing holds up the window meanwhile.
struct Arrival {
    net: Net,
    client_id: String,
    /// Whether lists and covers are kept.
    keep: bool,
    /// Set when the user cancels or signs out.
    cancel: Arc<AtomicBool>,
    vault: Vault,
    cache: Cache,
    out: Out,
    commands: Sender<Cmd>,
    player: Sender<Order>,
}

impl Arrival {
    fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn failed(&self, error: &std::io::Error) {
        if !self.cancelled() {
            self.out.send(Msg::LoginFailed(format!("Could not store the session: {}", error.kind())));
        }
    }

    fn open_cache(&self) {
        if self.keep {
            self.cache.open(&self.vault);
        }
    }

    fn run(self, tokens: Tokens) {
        if self.cancelled() {
            return;
        }
        let session = match Session::start(self.net.clone(), &self.client_id, self.vault.clone(), tokens) {
            Ok(session) => session,
            Err(e) => return self.failed(&e),
        };
        let api = Arc::new(Api::new(self.net.clone(), session));
        // Asked for more permissions while signed in.
        let before = current(&self.out.api);
        let known = self.out.owner();
        let mut account = api.account().ok();
        if account.is_none() && known.is_some() && !self.cancelled() {
            account = api.account().ok();
        }
        // While Spotify was still answering.
        if self.cancelled() {
            return;
        }
        let owner = account.map(|account| fingerprint(&account.id));
        let same = known.is_some() && known == owner;
        if same {
            if let Some(before) = &before {
                api.succeed(before);
            }
            self.open_cache();
        } else {
            // What is there may belong to another account.
            self.cache.erase(&self.vault);
        }
        let other = known.is_some() && !same;
        let done = api.begin(before.as_deref(), |place| self.enter(&api, before.as_ref(), place, owner, other));
        match done {
            Ok(Verdict::Begins) => {
                // Not earlier: the session before could still have put its lists there.
                self.open_cache();
                let _ = self.commands.send(Cmd::SignedIn);
            }
            Ok(Verdict::Returns) => self.open_cache(),
            Ok(Verdict::Nobody) => self.cache.erase(&self.vault),
            Err(e) => {
                if before.is_some() {
                    self.open_cache();
                }
                self.failed(&e);
            }
        }
    }

    /// Puts the new session in its place. Signing out sets `cancel` before it waits for this lock, so
    /// it either is noticed here or finds the new session.
    fn enter(
        &self,
        api: &Arc<Api>,
        before: Option<&Arc<Api>>,
        place: Place,
        owner: Option<String>,
        other: bool,
    ) -> Verdict {
        let mut now = self.out.api.write().unwrap_or_else(|e| e.into_inner());
        if self.cancelled() {
            let there = now.as_ref().zip(before).is_some_and(|(now, before)| Arc::ptr_eq(now, before));
            return if there { Verdict::Returns } else { Verdict::Nobody };
        }
        if other {
            // The player here is still signed in as the one before.
            let _ = self.player.send(Order::Erase);
            let _ = self.commands.send(Cmd::SignedOut);
            self.out.send(Msg::Another);
        }
        *now = Some(api.clone());
        self.out.belongs(owner.clone());
        // Before anything can arrive that belongs to this account.
        self.out.send(Msg::SignedIn(place));
        if let Some(owner) = owner {
            self.out.send(Msg::Owner(owner));
        }
        Verdict::Begins
    }
}

/// Saves and removes songs in the order it was asked for. Of several wishes for one song only the
/// last counts. Those of a session that is over are dropped.
fn save(wishes: &Receiver<Wish>, out: &Out) {
    let mut waiting: VecDeque<Wish> = VecDeque::new();
    while let Some((api, uri, saved)) = waiting.pop_front().or_else(|| wishes.recv().ok()) {
        let again = |waiting: &VecDeque<Wish>| {
            waiting.iter().any(|(whose, later, _)| Arc::ptr_eq(whose, &api) && *later == uri)
        };
        waiting.extend(wishes.try_iter());
        if again(&waiting) || !current(&out.api).is_some_and(|now| Arc::ptr_eq(&now, &api)) {
            continue;
        }
        let done = api.save(&uri, saved);
        waiting.extend(wishes.try_iter());
        let changed = again(&waiting);
        match done {
            Err(Error::SignedOut) => out.ended(&api),
            _ if changed => {}
            Ok(()) => out.tell(&api, Msg::Saved(uri, saved)),
            Err(e) => out.tell(&api, Msg::SaveFailed(uri, !saved, e)),
        }
    }
}

/// Changes playlists, one change after the other: each counts places as the one before left them.
fn change(asked: &Receiver<(Arc<Api>, Change)>, out: &Out) {
    while let Ok((api, change)) = asked.recv() {
        match api.change(&change) {
            Err(Error::SignedOut) => out.ended(&api),
            done => out.tell(&api, Msg::Changed(change, done)),
        }
    }
}

fn load(api: &Arc<Api>, job: Job, out: &Out, cache: &Cache) {
    match job {
        Job::Chunk(source, offset) => {
            // All come with one answer. Once they are here, what was kept is no news.
            let with: &[Source] = match source {
                Source::Recent if api.remembers() => &[],
                Source::Recent => &[Source::Often, Source::Recent, Source::Played],
                _ => std::slice::from_ref(&source),
            };
            for source in with {
                if let Some(bytes) = name(source, offset).and_then(|name| cache.get(&name))
                    && let Ok((total, items)) = serde_json::from_slice(&bytes)
                {
                    out.tell(api, Msg::Chunk(Chunk { source: source.clone(), offset, total, items, old: true }));
                }
            }
            if matches!(source, Source::Recent | Source::Played) {
                recall(api, cache);
            }
            match api.chunk(&source, offset) {
                Ok(chunks) => deliver(api, chunks, out, cache),
                Err(Error::SignedOut) => out.ended(api),
                Err(e) => out.tell(api, Msg::ChunkFailed(source, offset, e)),
            }
        }
        // Quiet as well, and only if it worked before: nothing may be waiting for it.
        Job::Remember => {
            recall(api, cache);
            if api.remembers() {
                match api.chunk(&Source::Recent, 0) {
                    Ok(chunks) => deliver(api, chunks, out, cache),
                    Err(Error::SignedOut) => out.ended(api),
                    Err(_) => {}
                }
            }
        }
        // Only fills in the heart, so a failure stays quiet.
        Job::Saved(uri) => {
            if let Ok(saved) = api.saved(&uri) {
                out.tell(api, Msg::Saved(uri, saved));
            }
        }
        // Without one, the page shows the stand-in that it began with.
        Job::Portrait(id) => {
            if let Ok(Shelf { cover: Some(cover), .. }) = api.shelf(&format!("spotify:artist:{id}")) {
                out.tell(api, Msg::Portrait(id, cover));
            }
        }
        // Without an answer playlists just can't be changed, until it is asked for again.
        Job::Account => {
            if let Ok(account) = api.account() {
                out.known(api, account);
            }
        }
        // These have their own ways.
        Job::Save(..) | Job::Change(_) | Job::Lyrics(_) => {}
    }
}

fn cover_name(url: &str) -> String {
    format!("cover {url}")
}

/// The name of a part of a list in the cache.
fn name(source: &Source, offset: usize) -> Option<String> {
    source.lasting().then(|| format!("list 1 {source:?} {offset}"))
}

/// Brings back what was played, as it was at the end of the last start.
fn recall(api: &Api, cache: &Cache) {
    if !api.remembers() {
        let places = cache.get(RECENTS).and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let songs = name(&Source::Played, 0).and_then(|name| cache.get(&name));
        let songs = songs.and_then(|bytes| serde_json::from_slice::<(usize, _)>(&bytes).ok());
        api.recall(places.unwrap_or_default(), songs.unwrap_or_default().1);
    }
}

/// Hands an answer to the window, and keeps it for the next start.
fn deliver(api: &Arc<Api>, chunks: Vec<Chunk>, out: &Out, cache: &Cache) {
    let keep = |name: &str, bytes: &[u8]| {
        cache.put_if(name, bytes, || current(&out.api).is_some_and(|now| Arc::ptr_eq(&now, api)));
    };
    for chunk in chunks {
        let name = name(&chunk.source, chunk.offset);
        let bytes = name.is_some().then(|| serde_json::to_vec(&(chunk.total, &chunk.items)));
        if chunk.source == Source::Recent
            && let Ok(bytes) = serde_json::to_vec(&api.recents())
        {
            keep(RECENTS, &bytes);
        }
        out.tell(api, Msg::Chunk(chunk));
        if let (Some(name), Some(Ok(bytes))) = (name, bytes) {
            keep(&name, &bytes);
        }
    }
}

/// The longest side that a cover may have, in pixels.
const LARGEST: usize = 2048;

/// Decodes a cover. Most are JPEG, but Spotify sends some that people uploaded as WebP.
fn paint(url: Text, bytes: &[u8]) -> Option<Picture> {
    let webp = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP");
    let (size, rgb) = if webp { read_webp(bytes)? } else { read_jpeg(bytes)? };
    (rgb.len() == size[0] * size[1] * 3 && !rgb.is_empty()).then_some(Picture { url, size, rgb })
}

/// The size and the colours. Oversized pictures are refused before they take up memory.
fn read_webp(bytes: &[u8]) -> Option<([usize; 2], Vec<u8>)> {
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    let (width, height) = decoder.dimensions();
    let size = [width as usize, height as usize];
    if size[0].max(size[1]) > LARGEST {
        return None;
    }
    let mut pixels = vec![0; decoder.output_buffer_size()?];
    decoder.read_image(&mut pixels).ok()?;
    if decoder.has_alpha() {
        // What is see-through becomes black.
        let on_black = |p: &[u8; 4]| [p[0], p[1], p[2]].map(|c| (u16::from(c) * u16::from(p[3]) / 255) as u8);
        pixels = pixels.as_chunks::<4>().0.iter().flat_map(on_black).collect();
    }
    Some((size, pixels))
}

fn read_jpeg(bytes: &[u8]) -> Option<([usize; 2], Vec<u8>)> {
    use zune_jpeg::JpegDecoder;
    use zune_jpeg::zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions};
    let options = DecoderOptions::default()
        .set_max_width(LARGEST)
        .set_max_height(LARGEST)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let rgb = decoder.decode().ok()?;
    let info = decoder.info()?;
    Some(([info.width as usize, info.height as usize], rgb))
}

/// Owns the truth about what is playing.
struct Conductor {
    api: Shared,
    out: Out,
    attention: Arc<AtomicU8>,
    home: soloist::Home,
    now: Playing,
    local_ready: bool,
    /// Spotify's id for the player on this computer.
    device_id: Option<Text>,
    /// Moments to ask Spotify what is playing.
    polls: Vec<Instant>,
    trouble: u32,
}

impl Conductor {
    fn run(mut self, orders: &Receiver<Cmd>) {
        let mut waiting: Option<Cmd> = None;
        loop {
            let next = self.polls.iter().min().copied();
            let order = match (waiting.take(), next) {
                (Some(cmd), _) => Ok(cmd),
                (None, Some(at)) => orders.recv_timeout(at.saturating_duration_since(Instant::now())),
                (None, None) => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match order {
                Ok(cmd) => {
                    // Dragging a slider sends many values. Only the last one matters.
                    let mut cmd = cmd;
                    while let Ok(later) = orders.try_recv() {
                        match (&cmd, &later) {
                            (Cmd::Volume(_), Cmd::Volume(_)) | (Cmd::Seek(_), Cmd::Seek(_)) => cmd = later,
                            _ => {
                                waiting = Some(later);
                                break;
                            }
                        }
                    }
                    self.handle(cmd);
                }
                Err(RecvTimeoutError::Timeout) => self.poll(),
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Local(event) => return self.hear(event),
            Cmd::Refresh | Cmd::SignedIn => return self.poll_in(&[0]),
            Cmd::SignedOut => {
                self.polls.clear();
                self.device_id = None;
                self.local_ready = false;
                self.now = Playing::default();
                return self.publish();
            }
            _ => {}
        }
        let Some(api) = current(&self.api) else { return };
        if matches!(cmd, Cmd::Devices) {
            return match api.devices() {
                Ok(list) => self.out.tell(&api, Msg::Devices(list)),
                Err(e) => self.out.fail(&api, e),
            };
        }
        let queued = matches!(cmd, Cmd::Enqueue(_));
        // The player on this computer doesn't say which list it plays from, so it is noted here.
        let before = self.now.context.clone();
        if let Cmd::Start { start, .. } = &cmd {
            self.now.context = match start {
                Start::Context { uri, .. } => Some(uri.as_str().into()),
                Start::Songs(_) => None,
            };
        }
        let done = match self.over_loopback(&cmd) {
            Some(result) => result.map_err(|why| Error::Status(0, why)),
            None => self.over_internet(&api, &cmd),
        };
        if done.is_err() && matches!(cmd, Cmd::Start { .. }) {
            self.now.context = before;
            if self.now.local {
                self.publish();
            }
        }
        match done {
            Ok(()) if queued => self.out.send(Msg::Queued),
            Ok(()) => {}
            Err(Error::NoDevice) => self.ask_for_device(&api),
            Err(Error::Status(0, why)) => self.out.send(Msg::Problem(why)),
            Err(e) => self.out.fail(&api, e),
        }
        if !self.now.local {
            // Spotify takes a moment to agree with itself.
            self.poll_in(&[500, 2500]);
        }
    }

    /// Commands for the player on this computer. Returns nothing if it isn't the one
    /// playing, or if the command needs Spotify's servers.
    fn over_loopback(&mut self, cmd: &Cmd) -> Option<Result<(), String>> {
        // With nothing else active, "play" wakes up this computer.
        let idle = self.now.device.is_none() && self.local_ready;
        if !(self.now.local || idle && matches!(cmd, Cmd::Resume)) {
            return None;
        }
        let send = |name: &str, fields| self.home.command(name, fields);
        Some(match cmd {
            Cmd::Resume => {
                if idle {
                    let _ = send("activate", json!({}));
                }
                send("play", json!({}))
            }
            Cmd::Pause => send("pause", json!({})),
            Cmd::Next => send("skip_next", json!({})),
            Cmd::Skip(songs) => (0..*songs).try_for_each(|_| send("skip_next", json!({}))),
            Cmd::Previous => send("skip_prev", json!({})),
            Cmd::Seek(ms) => send("seek", json!({ "position_ms": ms })),
            Cmd::Volume(v) => send("set_volume", json!({ "volume": v })),
            Cmd::Shuffle(on) => send("set_shuffle", json!({ "enabled": on })),
            Cmd::Enqueue(uri) => send("add_to_queue", json!({ "uri": &**uri })),
            Cmd::Repeat(mode) => {
                let track = ("set_repeat_track", *mode == Repeat::One);
                let all = ("set_repeat_context", *mode == Repeat::All);
                let order = if *mode == Repeat::One { [all, track] } else { [track, all] };
                order.into_iter().try_for_each(|(name, on)| send(name, json!({ "enabled": on })))
            }
            Cmd::Start { start: Start::Context { uri, at: None }, .. } => send("play", json!({ "uri": &**uri })),
            _ => return None,
        })
    }

    fn over_internet(&mut self, api: &Arc<Api>, cmd: &Cmd) -> Result<(), Error> {
        match cmd {
            Cmd::Resume => api.resume(None),
            Cmd::Pause => api.pause(),
            Cmd::Next => api.next(),
            Cmd::Skip(songs) => (0..*songs).try_for_each(|_| api.next()),
            Cmd::Previous => api.previous(),
            Cmd::Seek(ms) => api.seek(*ms),
            Cmd::Volume(v) => api.volume(*v),
            Cmd::Shuffle(on) => api.shuffle(*on),
            Cmd::Repeat(mode) => api.repeat(*mode),
            Cmd::Enqueue(uri) => api.enqueue(uri),
            Cmd::Transfer(id) => api.transfer(id),
            Cmd::Start { start, album, more } => self.start(api, start, album.as_deref(), more.clone()),
            _ => Ok(()),
        }
    }

    fn start(
        &mut self,
        api: &Arc<Api>,
        start: &Start,
        album: Option<&str>,
        more: Option<(Source, usize)>,
    ) -> Result<(), Error> {
        let start = match (start, more) {
            (Start::Songs(songs), Some((source, next))) if songs.len() < RUN => {
                Start::Songs(extend(api, songs.clone(), &source, next))
            }
            (other, _) => other.clone(),
        };
        let device = self.target(api)?;
        let go = |device: Option<&str>| match (api.start(&start, device), &start, album) {
            // Some players refuse a bare song but play the same song from its album.
            (Err(Error::Forbidden(_)), Start::Songs(songs), Some(album)) if !songs.is_empty() => {
                api.start_in_album(&songs[0], album, device)
            }
            (result, ..) => result,
        };
        match go(device.as_deref()) {
            Err(Error::NoDevice) => {
                self.device_id = None;
                let devices = api.devices()?;
                match devices.as_slice() {
                    [only] => go(Some(&only.id)),
                    _ => Err(Error::NoDevice),
                }
            }
            result => result,
        }
    }

    /// The device to name in a request: this computer when it plays or nothing else does.
    fn target(&mut self, api: &Arc<Api>) -> Result<Option<Text>, Error> {
        if !(self.now.local || self.local_ready && self.now.device.is_none()) {
            return Ok(None);
        }
        if self.device_id.is_none() {
            self.device_id = api.devices()?.into_iter().find(|d| &*d.name == soloist::device()).map(|d| d.id);
        }
        Ok(self.device_id.clone())
    }

    fn ask_for_device(&self, api: &Arc<Api>) {
        match api.devices() {
            Ok(list) => {
                self.out.tell(api, Msg::Devices(list));
                self.out.tell(api, Msg::PickDevice);
            }
            Err(e) => self.out.fail(api, e),
        }
    }

    fn hear(&mut self, event: Event) {
        match event {
            Event::SignedIn(yes) => {
                self.local_ready = yes;
                return;
            }
            Event::Active(active) => {
                let was = std::mem::replace(&mut self.now.local, active);
                if active {
                    self.now.device = Some(soloist::device().into());
                    self.now.fixed = false;
                    self.polls.clear();
                } else if was {
                    self.now.device = None;
                    self.now.set_playing(false);
                    self.poll_in(&[600]);
                } else {
                    return;
                }
            }
            // Reports from a player that isn't in charge say nothing about what is playing.
            _ if !self.now.local => return,
            Event::State { track, playing, position, volume, shuffle, repeat } => {
                if let Some(track) = track {
                    self.now.track = Some(track.into());
                }
                self.now.playing = playing && position.moving;
                self.now.move_to(position.ms);
                self.now.volume = Some(volume);
                self.home.keep_volume(volume);
                self.now.shuffle = shuffle;
                self.now.repeat = Repeat::parse(&repeat);
            }
            Event::Position(position) => {
                self.now.playing = position.moving;
                self.now.move_to(position.ms);
            }
            Event::Volume(volume) => {
                self.now.volume = Some(volume);
                self.home.keep_volume(volume);
            }
            Event::Options { shuffle, repeat } => {
                self.now.shuffle = shuffle;
                self.now.repeat = Repeat::parse(&repeat);
            }
        }
        self.publish();
    }

    fn poll(&mut self) {
        let now = Instant::now();
        self.polls.retain(|at| *at > now);
        if self.now.local {
            return self.polls.clear();
        }
        let Some(api) = current(&self.api) else { return self.polls.clear() };
        match api.playback() {
            Ok(state) => {
                self.trouble = 0;
                self.now = state.map(playing).unwrap_or_default();
                self.publish();
            }
            Err(Error::SignedOut) => return self.out.ended(&api),
            Err(Error::Quota(wait) | Error::Slow(wait)) => {
                self.polls = self.pause().map(|_| now + Duration::from_secs(wait)).into_iter().collect();
                return;
            }
            Err(_) => self.trouble = (self.trouble + 1).min(5),
        }
        if self.polls.is_empty()
            && let Some(wait) = self.pause()
        {
            self.polls.push(Instant::now() + wait);
        }
    }

    /// How long until the next question. Asks less when you aren't looking, and never when
    /// the window is hidden.
    fn pause(&self) -> Option<Duration> {
        let attention = self.attention.load(Ordering::Relaxed);
        if attention == Attention::Hidden as u8 {
            return None;
        }
        let focused = attention == Attention::Focused as u8;
        let mut wait = Duration::from_secs(match (self.now.playing, focused) {
            (true, true) => 5,
            (true, false) => 20,
            (false, true) => 12,
            (false, false) => 60,
        });
        if let (true, Some(track)) = (self.now.playing, &self.now.track) {
            let left = track.ms.saturating_sub(self.now.position());
            wait = wait.min(Duration::from_millis(left + 600));
        }
        Some(wait * 2u32.pow(self.trouble))
    }

    fn poll_in(&mut self, millis: &[u64]) {
        let now = Instant::now();
        self.polls = millis.iter().map(|ms| now + Duration::from_millis(*ms)).collect();
    }

    fn publish(&self) {
        self.out.send(Msg::Playing(self.now.clone()));
    }
}

/// Adds the songs that follow in the same list.
fn extend(api: &Arc<Api>, mut songs: Vec<Text>, source: &Source, mut next: usize) -> Vec<Text> {
    let page = source.page();
    while songs.len() < RUN {
        let start = next - next % page;
        let Ok(chunks) = api.chunk(source, start) else { break };
        let Some(chunk) = chunks.into_iter().next() else { break };
        songs.extend(chunk.items.iter().skip(next - start).filter_map(|item| match item {
            Item::Track(t) if t.playable => Some(t.uri.clone()),
            _ => None,
        }));
        next = start + page;
        if next >= chunk.total {
            break;
        }
    }
    songs.truncate(RUN);
    songs
}

fn playing(raw: RawPlayback) -> Playing {
    let device = raw.device.unwrap_or_default();
    Playing {
        track: raw.item.map(Track::from),
        playing: raw.is_playing,
        ms: raw.progress_ms,
        at: Instant::now(),
        shuffle: raw.shuffle_state,
        repeat: Repeat::parse(&raw.repeat_state),
        volume: device.volume_percent.map(|v| v.min(100)),
        fixed: device.supports_volume == Some(false),
        device: (!device.name.is_empty()).then(|| device.name.into()),
        local: false,
        context: raw.context.map(|c| c.uri.into()),
    }
}

impl From<Heard> for Track {
    fn from(heard: Heard) -> Self {
        let id = |uri: &str| uri.rsplit(':').next().filter(|_| link(uri).is_some()).map(Text::from);
        let named = |(uri, name): (String, String)| Some(Named { id: id(&uri)?, name: name.into() });
        let by: Vec<_> = heard.artists.iter().map(|(_, name)| name.as_str()).collect();
        let by = by.join(", ").into();
        let cover = |sizes: [&str; 4]| {
            sizes
                .iter()
                .find_map(|s| heard.covers.iter().find(|(size, _)| size == s))
                .map(|(_, url)| Text::from(url.as_str()))
        };
        let cover = cover(["small", "default", "large", "xlarge"])
            .zip(cover(["default", "large", "xlarge", "small"]))
            .zip(cover(["xlarge", "large", "default", "small"]))
            .map(|((small, large), full)| Covers { small, large, full });
        Self {
            playable: link(&heard.uri).is_some(),
            uri: heard.uri.into(),
            name: heard.name.into(),
            artists: heard.artists.into_iter().filter_map(named).collect(),
            by,
            album: heard.album.and_then(named),
            cover,
            ms: heard.ms,
            added: "".into(),
            at: 0,
            from: None,
            explicit: heard.explicit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image_webp::{ColorType, WebPEncoder};

    fn webp(pixels: &[u8], width: u32, height: u32, color: ColorType) -> Vec<u8> {
        let mut out = Vec::new();
        WebPEncoder::new(&mut out).encode(pixels, width, height, color).unwrap();
        out
    }

    #[test]
    fn covers_may_be_webp() {
        let rgb = [200, 10, 20, 30, 220, 40];
        let picture = paint("a".into(), &webp(&rgb, 2, 1, ColorType::Rgb8)).unwrap();
        assert_eq!((picture.size, &picture.rgb[..]), ([2, 1], &rgb[..]));

        let clear = [200, 10, 20, 255, 200, 10, 20, 0];
        let picture = paint("a".into(), &webp(&clear, 2, 1, ColorType::Rgba8)).unwrap();
        assert_eq!((picture.size, &picture.rgb[..]), ([2, 1], &[200, 10, 20, 0, 0, 0][..]));
    }

    #[test]
    fn broken_and_oversized_covers_are_refused() {
        let whole = webp(&[90; 32 * 32 * 3], 32, 32, ColorType::Rgb8);
        for end in 0..whole.len() - 1 {
            // Some are cut so late that all colours are there. None may bring the app down.
            let _ = paint("a".into(), &whole[..end]);
        }
        assert!(paint("a".into(), &whole[..whole.len() / 2]).is_none());
        assert!(paint("a".into(), b"RIFF\0\0\0\0WEBP").is_none());
        assert!(paint("a".into(), b"<html>").is_none());
        assert!(paint("a".into(), b"").is_none());
        let wide = LARGEST + 1;
        assert!(paint("a".into(), &webp(&vec![0; wide * 3], wide as u32, 1, ColorType::Rgb8)).is_none());
    }
}
