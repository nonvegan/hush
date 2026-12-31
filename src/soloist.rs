//! Playback on this computer through Spotify Soloist, Spotify's own headless player.
//!
//! Soloist decrypts and plays the music and keeps its own session. This module starts it,
//! listens to its events and sends it commands, all over a loopback socket.

use crate::secret::{private_dir, write_private};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tungstenite::protocol::WebSocketConfig;
use tungstenite::{Message, WebSocket};
use zeroize::Zeroizing;

/// What this computer is called in Spotify's list of devices. Only the name tells which of them it is,
/// and Hush can run on several.
pub fn device() -> &'static str {
    static NAME: LazyLock<String> = LazyLock::new(|| called(&host()));
    &NAME
}

fn host() -> String {
    // The same in all tests and pictures.
    if cfg!(any(test, feature = "mock")) {
        return "desk".into();
    }
    #[cfg(unix)]
    return rustix::system::uname().nodename().to_string_lossy().into_owned();
    #[cfg(not(unix))]
    std::env::var("COMPUTERNAME").unwrap_or_default()
}

fn called(host: &str) -> String {
    // Without the name of the network, as in "desk.local".
    let host = host.split('.').next().unwrap_or_default().trim();
    let host: String = host.chars().filter(|c| !c.is_control()).take(40).collect();
    let system = match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "Mac",
        _ => "Linux",
    };
    format!("Hush ({})", if ["", "localhost"].contains(&&*host) { system } else { &host })
}

pub const DOWNLOAD: &str = "https://developer.spotify.com/documentation/soloist/reference/downloads-and-updates";
pub const KEY_PAGE: &str = "https://developer.spotify.com/dashboard/soloist";

const PROGRAM: &str = if cfg!(windows) { "soloist.exe" } else { "soloist" };
/// The folder to suggest for the program. `find` looks there too.
pub const PLACE: &str = if cfg!(windows) { r"%LOCALAPPDATA%\Programs\Soloist" } else { "~/.local/bin" };
const CACHE_MB: &str = "1024";
/// An account that is connected signs in by itself within this time after the start.
const LOST: Duration = Duration::from_secs(5);
/// Signing in takes a second or two once an app has chosen this player.
const PATIENCE: Duration = Duration::from_secs(15);
/// How every key from Spotify's Soloist page starts. Spotify's documentation doesn't say so, but
/// other players rely on it, so a different one is questioned and not refused.
pub const KEY_START: &str = "spak_";
/// How a build older than 90 days ends.
const EXPIRED: i32 = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    Off,
    NotFound,
    NeedsKey,
    Saving,
    Starting,
    /// Running, but no Spotify account has been connected yet.
    NeedsPairing,
    /// A Spotify app chose this player, but nothing came of it.
    PairingStuck,
    /// Soloist could not sign in, nearly always because of the key. With Spotify's error code, if any.
    Refused(String),
    Ready,
    /// Spotify's builds stop working after 90 days.
    Expired,
    Failed(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Position {
    pub ms: u64,
    pub moving: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    SignedIn(bool),
    Active(bool),
    State { track: Option<Heard>, playing: bool, position: Position, volume: u8, shuffle: bool, repeat: String },
    Position(Position),
    Volume(u8),
    Options { shuffle: bool, repeat: String },
}

/// A song as Soloist describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    pub uri: String,
    pub name: String,
    pub artists: Vec<(String, String)>,
    pub album: Option<(String, String)>,
    pub covers: Vec<(String, String)>,
    pub ms: u64,
    pub explicit: bool,
}

/// Soloist lets anybody in who finds its port, and web pages may connect to this computer too. They
/// could try all ports of 127.0.0.1 in seconds. But everything that starts with 127 is this computer, so
/// one of 16 million other addresses takes them years. Macs only answer on the usual one.
fn hidden_address() -> Ipv4Addr {
    let mut bytes = [0; 3];
    if getrandom::fill(&mut bytes).is_err() {
        return Ipv4Addr::LOCALHOST;
    }
    let [a, b, c] = bytes;
    let address = Ipv4Addr::new(127, a.clamp(1, 254), b, c.clamp(1, 254));
    if TcpListener::bind((address, 0)).is_ok() { address } else { Ipv4Addr::LOCALHOST }
}

/// How long Soloist gets to open its port at an unusual address, before the usual one is tried.
const OPENING: Duration = Duration::from_secs(if cfg!(feature = "mock") { 1 } else { 10 });

pub struct Home {
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Home {
    pub fn has_key(&self) -> bool {
        self.data.join(KEY_SAVED).exists()
    }

    /// Whether an account was connected, as far as is known.
    fn paired(&self) -> bool {
        self.data.join(PAIRED).exists()
    }

    /// Whether the saved key looked like one from the Soloist page. The key itself is not read.
    pub fn key_looks_right(&self) -> Option<bool> {
        match fs::read_to_string(self.data.join(KEY_SAVED)).ok()?.as_str() {
            "looks right" => Some(true),
            "looks wrong" => Some(false),
            _ => None,
        }
    }

    /// How loud it was last.
    fn volume(&self) -> Option<u8> {
        fs::read_to_string(self.data.join(VOLUME)).ok()?.trim().parse().ok().filter(|volume| *volume <= 100)
    }

    /// Soloist doesn't remember how loud it was, so this is for its next start.
    pub fn keep_volume(&self, volume: u8) {
        if self.volume() != Some(volume) {
            // Fails once the folder has been erased, and then nothing should be kept.
            let _ = fs::write(self.data.join(VOLUME), volume.to_string());
        }
    }

    /// Hands the key to Soloist through a pipe. It never appears in a command line, and
    /// this app keeps no copy. Soloist only stores it: whether Spotify accepts the key shows
    /// when an account is connected.
    pub fn save_key(&self, program: &Path, key: &str, stop: &AtomicBool) -> Result<(), Status> {
        let failed = |why: &str| Status::Failed(format!("Soloist couldn't save the key: {why}"));
        let broken = |e: io::Error| failed(&e.to_string());
        private_dir(&self.data).map_err(broken)?;
        // It refuses while another one uses the same folder.
        self.evict();
        // A key is only asked for while no account is connected, so nothing is lost by a clean start.
        // What an earlier key left behind could spoil the next attempt.
        let _ = fs::remove_dir_all(&self.data);
        let _ = fs::remove_dir_all(&self.cache);
        private_dir(&self.data).map_err(broken)?;
        let mut command = Command::new(program);
        command.arg("setup-api-key").arg("--data-dir").arg(&self.data).current_dir(&self.data);
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        quiet(&mut command);
        let mut child = command.spawn().map_err(broken)?;
        let (tx, read) = mpsc::channel();
        let (out, err) = (Said::default(), Said::default());
        if let Some(log) = child.stdout.take() {
            watch(log, tx.clone(), out.clone(), Notes::default());
        }
        if let Some(log) = child.stderr.take() {
            watch(log, tx, err.clone(), Notes::default());
        }
        // If it is gone already, how it ended says more than the broken pipe.
        if let Some(mut pipe) = child.stdin.take() {
            let _ = pipe.write_all(Zeroizing::new(format!("{}\n", key.trim())).as_bytes());
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        let code = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() < deadline && !stop.load(Ordering::Relaxed) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(failed("it didn't answer."));
                }
            }
        };
        if code.success() {
            let looks = if key.trim().starts_with(KEY_START) { "looks right" } else { "looks wrong" };
            return fs::write(self.data.join(KEY_SAVED), looks).map_err(broken);
        }
        if code.code() == Some(EXPIRED) {
            return Err(Status::Expired);
        }
        // Both logs are read to their end, or for as long as it is worth waiting.
        while read.recv_timeout(Duration::from_millis(300)).is_ok() {}
        let why = [err, out].iter().map(last_words).find(|words| !words.is_empty());
        let why = why.unwrap_or_else(|| format!("it stopped with {code}."));
        Err(failed(&why.replace(key.trim(), "…")))
    }

    /// Removes Soloist's key, Spotify session and cached audio. Returns the folder that stayed.
    pub fn erase(&self) -> Option<&Path> {
        self.evict();
        // Windows deletes nothing that is still open, and an ended program lets go a little later.
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let left = [&self.data, &self.cache].into_iter().find(|dir| {
                let _ = fs::remove_dir_all(dir);
                dir.exists()
            });
            if left.is_none() || Instant::now() > deadline {
                return left.map(|dir| &**dir);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn address(&self) -> Option<SocketAddr> {
        let port: u16 = fs::read_to_string(self.data.join("ws.port")).ok()?.trim().parse().ok()?;
        let address = fs::read_to_string(self.data.join(ADDRESS)).ok().and_then(|a| a.parse::<Ipv4Addr>().ok());
        Some((address.filter(Ipv4Addr::is_loopback).unwrap_or(Ipv4Addr::LOCALHOST), port).into())
    }

    /// The number of the process that Soloist left in this folder.
    pub fn process(&self) -> Option<u32> {
        let pid = fs::read_to_string(self.data.join("soloist.pid")).ok()?;
        pid.split_whitespace().next()?.parse().ok()
    }

    /// Ends a Soloist that a crashed or closed Hush left behind in this folder. It would keep
    /// the folder to itself, and nothing could turn it off.
    fn evict(&self) {
        let answers = || self.address().is_some_and(|a| connect(a, Duration::from_millis(300)).is_ok());
        if let Some(pid) = self.process()
            && end_leftover(pid)
        {
            let deadline = Instant::now() + Duration::from_secs(2);
            while answers() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        // Whoever still answers there is not a Soloist of this folder. The number of a port soon
        // belongs to another program, and that one must not hear what is played.
        self.tidy();
    }

    /// Removes the notes of a Soloist that has ended without doing it itself.
    fn tidy(&self) {
        for stale in ["soloist.pid", "ws.port", "ws.addr", ADDRESS] {
            let _ = fs::remove_file(self.data.join(stale));
        }
    }

    fn start(&self, program: &Path, address: Ipv4Addr) -> io::Result<Child> {
        private_dir(&self.data)?;
        private_dir(&self.cache)?;
        write_private(&self.data.join(ADDRESS), address.to_string().as_bytes())?;
        let mut command = Command::new(program);
        command
            .args(["--device-name", device(), "--ws", &format!("{address}:0"), "--cache-size", CACHE_MB])
            .arg("--data-dir")
            .arg(&self.data)
            .arg("--cache-dir")
            .arg(&self.cache)
            // Windows also looks for missing libraries in the current folder, which can be Downloads.
            .current_dir(&self.data)
            .stdin(Stdio::null())
            // Only its log says why signing in fails. `watch` picks that out and drops the rest,
            // because the log can also name what is being played.
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // By itself it starts at 40 every time.
        if let Some(volume) = self.volume() {
            command.args(["--initial-volume", &volume.to_string()]);
        }
        if !self.paired() {
            command.arg("--verbose");
        }
        quiet(&mut command);
        command.spawn()
    }

    /// Sends one command and waits for Soloist to accept it.
    pub fn command(&self, name: &str, fields: Value) -> Result<(), String> {
        let gone = || "The player on this computer isn't running.".to_owned();
        let mut socket = self.address().and_then(|a| connect(a, Duration::from_secs(3)).ok()).ok_or_else(gone)?;
        let mut message = json!({ "type": "command", "command": name });
        if let (Some(message), Value::Object(fields)) = (message.as_object_mut(), fields) {
            message.extend(fields);
        }
        socket.send(Message::text(message.to_string())).map_err(|_| gone())?;
        let deadline = Instant::now() + Duration::from_secs(3);
        // It also reports what happens meanwhile, without end.
        while Instant::now() < deadline {
            let Message::Text(text) = socket.read().map_err(|_| gone())? else { continue };
            let answer: Value = serde_json::from_str(&text).unwrap_or_default();
            match answer["type"].as_str() {
                Some("command_result") if answer["command"] == name => return Ok(()),
                Some("error") => {
                    let why = answer["message"].as_str().unwrap_or("unknown reason");
                    return Err(format!("The player on this computer refused: {why}"));
                }
                _ => {}
            }
        }
        Err("The player on this computer doesn't answer.".into())
    }
}

/// Keeps Windows from opening a console window for it.
fn quiet(command: &mut Command) {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000);
    #[cfg(not(windows))]
    let _ = command;
}

/// Ends the process with this number if it is a Soloist. The number may belong to another
/// program by now. Returns whether there was one.
fn end_leftover(pid: u32) -> bool {
    #[cfg(windows)]
    {
        let Some(windows) = std::env::var_os("WINDIR") else { return false };
        let mut command = Command::new(PathBuf::from(windows).join(r"System32\taskkill.exe"));
        command.arg("/F").args(["/FI", &format!("PID eq {pid}")]).args(["/FI", &format!("IMAGENAME eq {PROGRAM}")]);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        quiet(&mut command);
        command.status().is_ok_and(|s| s.success())
    }
    #[cfg(unix)]
    {
        let name = if cfg!(target_os = "linux") {
            fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default()
        } else {
            // The whole path, on a Mac.
            let said = Command::new("/bin/ps").args(["-o", "comm=", "-p", &pid.to_string()]).output();
            let path = said.map(|said| String::from_utf8_lossy(&said.stdout).trim().to_owned()).unwrap_or_default();
            path.rsplit('/').next().unwrap_or_default().to_owned()
        };
        let pid = i32::try_from(pid).ok().filter(|_| name.starts_with(PROGRAM));
        let pid = pid.and_then(rustix::process::Pid::from_raw);
        pid.is_some_and(|pid| rustix::process::kill_process(pid, rustix::process::Signal::TERM).is_ok())
    }
}

/// Left in Soloist's folder once it has a key.
const KEY_SAVED: &str = "hush-key-saved";
/// The address that Soloist was told to listen on.
const ADDRESS: &str = "hush-address";
/// Left in Soloist's folder once an account has been connected.
const PAIRED: &str = "hush-paired";

/// How loud Soloist was last, from 0 to 100.
const VOLUME: &str = "hush-volume";

/// What Soloist's log says about signing in.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sign {
    /// A Spotify app chose this player.
    Chosen,
    Code(String),
    Failed,
}

fn sign(line: &str) -> Option<Sign> {
    if line.contains("received addUser") {
        return Some(Sign::Chosen);
    }
    if line.contains("login failed") {
        return Some(Sign::Failed);
    }
    let (_, code) = line.split_once("error: session_")?;
    let code = code.split(|c: char| !(c.is_ascii_lowercase() || c == '_')).next()?;
    Some(Sign::Code(format!("session_{code}")))
}

/// The latest warning or error in a log.
type Said = Arc<Mutex<String>>;

fn last_words(said: &Said) -> String {
    said.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// What a log line says, without its time and place. Nothing if it is only information.
fn complaint(line: &str) -> Option<String> {
    let mut words = line.trim();
    if let Some((front, rest)) = words.split_once("] ")
        && let Some((_, level)) = front.split_once('[').and_then(|(before, _)| before.trim().rsplit_once(' '))
    {
        if !matches!(level, "W" | "E" | "F" | "C") {
            return None;
        }
        words = rest.trim();
    }
    let words: String = words.chars().filter(|c| !c.is_control()).take(200).collect();
    (!words.is_empty()).then_some(words)
}

/// What Soloist said about connecting an account, to pass on when it doesn't work. In memory only,
/// without names, ids, public addresses or anything about music.
#[derive(Clone, Default)]
pub struct Notes(Arc<Mutex<VecDeque<(String, String, usize)>>>);

impl Notes {
    const KEPT: usize = 60;
    const TOPICS: [&str; 14] = [
        "soloist ",
        "expires",
        "Reachability",
        "discovery",
        "ZeroConf",
        "zeroconf",
        "mdns",
        "ready,",
        "session",
        "Session",
        "login",
        "Login",
        "denied",
        "Auth",
    ];

    fn add(&self, line: &str) {
        let Some((front, words)) = line.trim().split_once("] ") else { return };
        let about = Self::TOPICS.iter().any(|topic| words.contains(topic));
        if !about || words.contains("spotify:") || words.contains("logged in as") {
            return;
        }
        // Anything else could be a name or an address.
        let time = front.split_whitespace().next().filter(|word| is_time(word));
        let time = time.map(|word| format!("{word} ")).unwrap_or_default();
        let words = anonymous(words.trim());
        let mut lines = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // Apps look every few seconds. Once is enough to know.
        if let Some(same) = lines.iter_mut().rev().take(2).find(|(_, before, _)| *before == words) {
            same.2 += 1;
            return;
        }
        if lines.len() == Self::KEPT {
            lines.pop_front();
        }
        lines.push_back((time, words, 1));
    }

    pub fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    pub fn text(&self) -> String {
        let lines = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let line = |(time, words, times): &(String, String, usize)| match times {
            1 => format!("{time}{words}\n"),
            _ => format!("{time}{words} (x{times})\n"),
        };
        lines.iter().map(line).collect()
    }
}

/// A status without what a log may have put into it.
pub fn discreet(status: &Status) -> Status {
    match status {
        Status::Failed(why) if why.contains("spotify:") => Status::Failed("…".into()),
        Status::Failed(why) => Status::Failed(anonymous(why)),
        other => other.clone(),
    }
}

/// Like `23:22:24` or `23:22:24.246`.
fn is_time(word: &str) -> bool {
    let fits = |(at, byte): (usize, u8)| match at {
        2 | 5 => byte == b':',
        8 => byte == b'.',
        _ => byte.is_ascii_digit(),
    };
    (8..=15).contains(&word.len()) && word.bytes().enumerate().all(fits)
}

/// Leaves out ids, public addresses, the name of this computer and those of folders.
fn anonymous(words: &str) -> String {
    let host = device().trim_start_matches("Hush (").trim_end_matches(')');
    let words = words.replace(device(), "Hush");
    let hide = |word: &str| {
        let bare = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ':');
        let home = match bare.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => return !(ip.is_private() || ip.is_link_local() || ip.is_loopback()),
            Ok(IpAddr::V6(ip)) => return !ip.is_loopback(),
            Err(_) => word.contains(['/', '\\']) && word.len() > 4,
        };
        let id = |part: &str| part.len() >= 16 && part.chars().any(|c| c.is_ascii_digit());
        let private = |part: &str| id(part) || part.eq_ignore_ascii_case(host);
        home || word.split(|c: char| !c.is_ascii_alphanumeric() && c != '-').any(private)
    };
    let mut before = "";
    let words = words.split(' ').map(|word| {
        // What follows "ID:" is an account. A version can look like an address.
        let secret = match std::mem::replace(&mut before, word) {
            "ID:" => true,
            "soloist" => false,
            _ => hide(word),
        };
        match (secret, word.split_once('=')) {
            (true, Some((name, _))) => format!("{name}=…"),
            (true, None) => "…".into(),
            _ => word.to_owned(),
        }
    });
    words.collect::<Vec<_>>().join(" ").chars().take(300).collect()
}

/// Reads the log to its end. If nobody did, Soloist would stop once the pipe is full.
fn watch(log: impl Read + Send + 'static, tx: Sender<Sign>, said: Said, notes: Notes) {
    std::thread::spawn(move || {
        let mut log = BufReader::new(log);
        let mut line = Vec::new();
        while log.by_ref().take(16 * 1024).read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
            let text = String::from_utf8_lossy(&line);
            if let Some(sign) = sign(&text) {
                let _ = tx.send(sign);
            }
            notes.add(&text);
            if let Some(words) = complaint(&text) {
                *said.lock().unwrap_or_else(|e| e.into_inner()) = words;
            }
            line.clear();
        }
    });
}

/// How far connecting an account has come.
#[derive(Default)]
struct Pairing {
    chosen: Option<Instant>,
    code: Option<String>,
    failed: bool,
    done: bool,
}

impl Pairing {
    fn hear(&mut self, sign: Sign, now: Instant) {
        match sign {
            Sign::Chosen => drop(self.chosen.get_or_insert(now)),
            // The first one is the reason. Later tries fail for having failed before.
            Sign::Code(code) => drop(self.code.get_or_insert(code)),
            Sign::Failed => self.failed = true,
        }
    }

    fn signed_in(&mut self, yes: bool) {
        if yes {
            *self = Self { done: true, ..Self::default() };
        } else {
            self.done = false;
        }
    }

    fn status(&self, now: Instant) -> Status {
        if self.done {
            Status::Ready
        } else if self.failed {
            Status::Refused(self.code.clone().unwrap_or_default())
        } else if self.chosen.is_some_and(|at| now.duration_since(at) > PATIENCE) {
            Status::PairingStuck
        } else {
            Status::NeedsPairing
        }
    }
}

/// Runs until `stop` is set or Soloist ends. Reports everything through `status` and `event`.
pub fn run(
    home: &Home,
    program: &Path,
    notes: &Notes,
    stop: &AtomicBool,
    status: impl Fn(Status),
    event: impl Fn(Event),
) {
    status(Status::Starting);
    notes.clear();
    home.evict();
    let mut address = hidden_address();
    let ended = loop {
        let paired = home.paired();
        let mut child = match home.start(program, address) {
            Ok(child) => child,
            Err(e) => return status(Status::Failed(format!("Could not start Soloist: {}", e.kind()))),
        };
        let (tx, signs) = mpsc::channel();
        let said = Said::default();
        if let Some(log) = child.stdout.take() {
            watch(log, tx.clone(), said.clone(), notes.clone());
        }
        if let Some(log) = child.stderr.take() {
            watch(log, tx, said.clone(), notes.clone());
        }
        let patience = (address != Ipv4Addr::LOCALHOST).then_some(OPENING);
        let ended = listen(home, &mut child, &signs, &said, stop, patience, &status, &event);
        end(&mut child);
        home.tidy();
        match ended {
            Some(ended) => break ended,
            // This time it says why.
            None if paired && !home.paired() => {}
            None => address = Ipv4Addr::LOCALHOST,
        }
    };
    event(Event::Active(false));
    event(Event::SignedIn(false));
    status(ended);
}

/// Has the volume mixer of Windows show Soloist's sound as Hush, which it belongs to. Otherwise it
/// stands there as "soloist", without an icon.
struct Mixer {
    process: u32,
    next: Option<Instant>,
    tries: u8,
}

impl Mixer {
    fn new(process: u32) -> Self {
        Self { process, next: None, tries: 0 }
    }

    /// Begins again with every song, because another device begins without a name.
    fn hear(&mut self, event: &Event, now: Instant) {
        if let Event::State { playing, .. } = event {
            (self.next, self.tries) = (playing.then(|| now + Duration::from_millis(300)), 0);
        }
    }

    /// Windows knows of the sound only once there is some, and what is there first can be gone again
    /// when the song begins. So this doesn't stop at the first success.
    fn work(&mut self, now: Instant, mut name: impl FnMut(u32)) {
        if self.next.is_none_or(|next| now < next) {
            return;
        }
        name(self.process);
        self.tries += 1;
        self.next = (self.tries < 15).then(|| now + Duration::from_secs(1));
    }
}

/// Gives the sound of a process its name. The name lasts as long as what this returns.
#[cfg(windows)]
fn namer() -> impl FnMut(u32) {
    let icon = std::env::current_exe().unwrap_or_default();
    let mut label = hush_taskbar::sound::Label::new("Hush", &icon.to_string_lossy());
    move |process| label.give(process)
}

#[cfg(not(windows))]
fn namer() -> impl FnMut(u32) {
    |_| ()
}

/// Returns nothing if Soloist has to start again: if it opens no port within `patience`, or ends without
/// having opened one, or if the account that was connected no longer is.
#[allow(clippy::too_many_arguments)]
fn listen(
    home: &Home,
    child: &mut Child,
    signs: &Receiver<Sign>,
    said: &Said,
    stop: &AtomicBool,
    patience: Option<Duration>,
    status: &impl Fn(Status),
    event: &impl Fn(Event),
) -> Option<Status> {
    let mut pairing = Pairing::default();
    let mut told = Status::Starting;
    let mut mixer = Mixer::new(child.id());
    let mut name = namer();
    let mut exited = || {
        let code = child.try_wait().ok()??;
        Some(match code.code() {
            Some(EXPIRED) => Status::Expired,
            Some(0) => Status::Off,
            _ => {
                // Its last line may still be on the way.
                std::thread::sleep(Duration::from_millis(100));
                Status::Failed(match last_words(said) {
                    words if words.is_empty() => format!("Soloist stopped with {code}."),
                    words => format!("Soloist stopped: {words}"),
                })
            }
        })
    };
    'connect: loop {
        let started = Instant::now();
        let mut socket = loop {
            if stop.load(Ordering::Relaxed) {
                return Some(Status::Off);
            }
            if let Some(end) = exited() {
                // It may also refuse such an address.
                let again = patience.is_some() && home.address().is_none() && matches!(end, Status::Failed(_));
                return (!again).then_some(end);
            }
            if let Some(socket) = home.address().and_then(|a| connect(a, Duration::from_millis(500)).ok()) {
                break socket;
            }
            if patience.is_some_and(|patience| started.elapsed() > patience) && home.address().is_none() {
                return None;
            }
            if started.elapsed() > Duration::from_secs(30) {
                return Some(Status::Failed("Soloist started but doesn't answer.".into()));
            }
            std::thread::sleep(Duration::from_millis(30));
        };
        let mut connected = false;
        let mut lost = home.paired().then(Instant::now);
        loop {
            if stop.load(Ordering::Relaxed) {
                return Some(Status::Off);
            }
            signs.try_iter().for_each(|sign| pairing.hear(sign, Instant::now()));
            let now = pairing.status(Instant::now());
            if connected && now != told {
                if now == Status::Ready {
                    let _ = fs::write(home.data.join(PAIRED), b"");
                }
                told = now.clone();
                status(now);
            }
            if pairing.done {
                lost = None;
            } else if connected && lost.is_some_and(|since| since.elapsed() > LOST) {
                let _ = fs::remove_file(home.data.join(PAIRED));
                return None;
            }
            mixer.work(Instant::now(), &mut name);
            match socket.read() {
                Ok(Message::Text(text)) => {
                    for e in parse(&text) {
                        mixer.hear(&e, Instant::now());
                        if let Event::SignedIn(yes) = e {
                            pairing.signed_in(yes);
                            connected = true;
                        }
                        event(e);
                    }
                }
                Ok(Message::Close(_)) => continue 'connect,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e))
                    if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
                {
                    if let Some(end) = exited() {
                        return Some(end);
                    }
                }
                Err(_) => {
                    std::thread::sleep(Duration::from_millis(100));
                    match exited() {
                        Some(end) => return Some(end),
                        None if home.address().is_none() => return Some(Status::Off),
                        None => continue 'connect,
                    }
                }
            }
        }
    }
}

fn end(child: &mut Child) {
    // Ask first, so that Soloist can tell Spotify it is gone and tidy up its files.
    #[cfg(unix)]
    if let Some(pid) = i32::try_from(child.id()).ok().and_then(rustix::process::Pid::from_raw) {
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::TERM);
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn connect(address: SocketAddr, timeout: Duration) -> Result<WebSocket<TcpStream>, ()> {
    let stream = TcpStream::connect_timeout(&address, Duration::from_millis(300)).map_err(drop)?;
    stream.set_nodelay(true).map_err(drop)?;
    stream.set_read_timeout(Some(timeout)).map_err(drop)?;
    stream.set_write_timeout(Some(timeout)).map_err(drop)?;
    let limits = WebSocketConfig::default().max_message_size(Some(4 << 20)).max_frame_size(Some(4 << 20));
    let (socket, _) =
        tungstenite::client::client_with_config(format!("ws://{address}/"), stream, Some(limits)).map_err(drop)?;
    Ok(socket)
}

/// `PLACE` on this computer. Not the downloads folder: a web page could have put a program there.
fn folder() -> Option<PathBuf> {
    let (base, rest) = if cfg!(windows) { ("LOCALAPPDATA", r"Programs\Soloist") } else { ("HOME", ".local/bin") };
    let base = PathBuf::from(std::env::var_os(base)?);
    base.is_absolute().then(|| base.join(rest))
}

/// Shows that folder in the system's file manager.
pub fn open_folder() -> io::Result<()> {
    let folder = folder().ok_or(io::ErrorKind::NotFound)?;
    fs::create_dir_all(&folder)?;
    let manager = if cfg!(windows) {
        PathBuf::from(std::env::var_os("WINDIR").ok_or(io::ErrorKind::NotFound)?).join("explorer.exe")
    } else if cfg!(target_os = "macos") {
        "/usr/bin/open".into()
    } else {
        "xdg-open".into()
    };
    let mut child =
        Command::new(manager).arg(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Windows unpacks an archive into a folder of its own, one level down. The latest comes first,
/// because a new copy may sit next to an expired one.
fn unpacked(folder: &Path) -> Vec<PathBuf> {
    let inside = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let mut found: Vec<_> =
        inside.filter_map(|dir| Some((fs::metadata(dir.join(PROGRAM)).ok()?.modified().ok()?, dir))).collect();
    found.sort();
    found.into_iter().rev().map(|(_, dir)| dir).collect()
}

/// The first program on `path` that not everybody on this computer could have put there or changed.
#[cfg(unix)]
fn on_path(path: &OsStr) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let closed = |place: &Path| fs::metadata(place).is_ok_and(|about| about.permissions().mode() & 0o002 == 0);
    // Also where it really is, if it is a link.
    let safe = |dir: &Path| {
        let real = dir.join(PROGRAM).canonicalize().ok().filter(|real| real.is_file())?;
        (closed(dir) && closed(&real) && closed(real.parent()?)).then(|| dir.join(PROGRAM))
    };
    // A relative entry would run whatever sits in the current folder.
    std::env::split_paths(path).filter(|dir| dir.is_absolute()).find_map(|dir| safe(&dir))
}

/// Nothing on Windows: every user of the computer can often write to folders on PATH there, like
/// `C:\tools`, and nobody is told to put Soloist into one.
#[cfg(not(unix))]
fn on_path(_: &OsStr) -> Option<PathBuf> {
    None
}

/// Looks only in the chosen place, if there is one. Otherwise in Hush's own place, and then where
/// packages install programs.
pub fn find(chosen: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = chosen {
        let path = if path.is_dir() { path.join(PROGRAM) } else { path.to_owned() };
        return path.is_file().then_some(path);
    }
    let usual = folder();
    let inside = usual.as_deref().filter(|_| cfg!(windows)).map(unpacked).unwrap_or_default();
    // The program also gets the key, so Hush's own place, which belongs to the user, comes before PATH.
    let own = usual.into_iter().chain(inside).map(|dir| dir.join(PROGRAM)).find(|p| p.is_file());
    own.or_else(|| on_path(&std::env::var_os("PATH")?))
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Entity {
    uri: String,
    decorations: Decorations,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Decorations {
    identity: Identity,
    visual_identity: Visual,
    parent: Option<Holder>,
    creators: Vec<Holder>,
    playback: Playable,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Identity {
    name: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Visual {
    cover: Vec<Picture>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Picture {
    url: String,
    size: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Holder {
    entity: Box<Entity>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Playable {
    duration_ms: f64,
    content_ratings: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Anchor {
    position_ms: f64,
    timestamp_ms: f64,
    speed: f64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Options {
    shuffle: bool,
    repeat: String,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Wire {
    AuthState {
        logged_in: bool,
        #[serde(default)]
        is_active: bool,
    },
    PlaybackState {
        status: String,
        #[serde(default)]
        item: Option<Entity>,
        #[serde(default)]
        position: Anchor,
        #[serde(default)]
        volume: f64,
        #[serde(default)]
        is_active: bool,
        #[serde(default)]
        options: Options,
    },
    DeviceChanged {
        is_active: bool,
    },
    PositionSync {
        position: Anchor,
    },
    VolumeChanged {
        volume: f64,
    },
    OptionsChanged {
        options: Options,
    },
    #[serde(other)]
    Other,
}

fn parse(text: &str) -> Vec<Event> {
    let Ok(wire) = serde_json::from_str::<Wire>(text) else { return Vec::new() };
    match wire {
        Wire::AuthState { logged_in, is_active } => vec![Event::SignedIn(logged_in), Event::Active(is_active)],
        Wire::PlaybackState { status, item, position, volume, is_active, options } => vec![
            Event::Active(is_active),
            Event::State {
                track: item.filter(|i| !i.uri.is_empty()).map(heard),
                playing: status == "playing" || status == "buffering",
                position: now(&position),
                volume: percent(volume),
                shuffle: options.shuffle,
                repeat: options.repeat,
            },
        ],
        Wire::DeviceChanged { is_active } => vec![Event::Active(is_active)],
        Wire::PositionSync { position } => vec![Event::Position(now(&position))],
        Wire::VolumeChanged { volume } => vec![Event::Volume(percent(volume))],
        Wire::OptionsChanged { options } => {
            vec![Event::Options { shuffle: options.shuffle, repeat: options.repeat }]
        }
        Wire::Other => Vec::new(),
    }
}

fn percent(volume: f64) -> u8 {
    volume.clamp(0.0, 100.0).round() as u8
}

/// Soloist says where it was at some moment. This says where it is now.
fn now(anchor: &Anchor) -> Position {
    let clock = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as f64;
    let since = if anchor.timestamp_ms > 0.0 { (clock - anchor.timestamp_ms).clamp(0.0, 86_400_000.0) } else { 0.0 };
    Position { ms: (anchor.position_ms + since * anchor.speed).max(0.0) as u64, moving: anchor.speed > 0.0 }
}

fn heard(entity: Entity) -> Heard {
    let d = entity.decorations;
    let named = |e: Entity| (e.uri, e.decorations.identity.name);
    Heard {
        uri: entity.uri,
        name: d.identity.name,
        artists: d.creators.into_iter().map(|c| named(*c.entity)).collect(),
        album: d.parent.map(|p| named(*p.entity)),
        covers: d.visual_identity.cover.into_iter().map(|c| (c.size, c.url)).collect(),
        ms: d.playback.duration_ms.max(0.0) as u64,
        explicit: d.playback.content_ratings.iter().any(|r| r == "explicit"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sound_gets_its_name_once_there_is_some() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let state = |playing| Event::State {
            track: None,
            playing,
            position: Position::default(),
            volume: 40,
            shuffle: false,
            repeat: "off".into(),
        };
        let asked = std::cell::Cell::new(0);
        let name = |process| {
            assert_eq!(process, 7);
            asked.set(asked.get() + 1);
        };
        let mut mixer = Mixer::new(7);
        mixer.hear(&state(false), at(0));
        mixer.work(at(5000), name);
        assert_eq!(asked.get(), 0, "nothing plays");
        mixer.hear(&state(true), at(5000));
        mixer.work(at(5100), name);
        assert_eq!(asked.get(), 0, "too early");
        mixer.work(at(5400), name);
        mixer.work(at(5500), name);
        assert_eq!(asked.get(), 1, "once a second");
        mixer.work(at(6500), name);
        assert_eq!(asked.get(), 2, "what was there first may be gone");
        mixer.hear(&state(false), at(6600));
        mixer.work(at(9000), name);
        assert_eq!(asked.get(), 2, "it is paused");
        // With the next song again, but not forever.
        mixer.hear(&state(true), at(10_000));
        for second in 11..60 {
            mixer.work(at(second * 1000), name);
        }
        assert_eq!(asked.get(), 17);
    }

    #[test]
    fn each_computer_has_its_own_name() {
        assert_eq!(device(), "Hush (desk)");
        for (host, name) in [("DESKTOP-4F5G", "DESKTOP-4F5G"), ("Studio.local", "Studio"), ("a\u{7}b\n", "ab")] {
            assert_eq!(called(host), format!("Hush ({name})"));
        }
        assert_eq!(called(&"x".repeat(300)).len(), 47);
        // Better than nothing.
        for host in ["", " ", "localhost", "localhost.localdomain"] {
            assert!(["Hush (Windows)", "Hush (Mac)", "Hush (Linux)"].contains(&&*called(host)), "{host}");
        }
    }

    #[test]
    fn the_notes_say_nothing_about_who_you_are() {
        let notes = Notes::default();
        for line in [
            "23:22:24.246 I [/f:262      ] soloist 2.0.0.37 build 1797530526 (20261217) (g9ed23c064a) (windows/x86_64)",
            r"23:22:24.252 I [/f:24       ] storage_path: C:\Users\someone\AppData\Local\hush\data\soloist",
            "23:22:24.342 I [/f:315      ] Reachability changed from unknown (IP [], roaming false) to ethernet (IP [192.168.0.2, 10.0.0.1, 2001:db8:85a3::7334, 81.2.69.142, fe80::1], roaming false)",
            "23:22:24.347 I [/f:472      ] ready, device_name=Hush (desk) device_id=00000000-1111-2222-3333-444444444444",
            "23:22:24.350 I [/f:296      ] zeroconf: announced as DESK.local",
            "23:22:25.406 I [/f:480      ] getAuthInfo: success",
            "23:22:25.406 I [/f:296      ] zeroconf: received getInfo",
            "23:22:30.524 I [/f:480      ] getAuthInfo: success",
            "23:22:30.524 I [/f:296      ] zeroconf: received getInfo",
            "23:22:33.013 E [/f:129      ] Auth code grant failed, error: session_access_denied",
            "23:22:36.287 E [/f:92       ] Auth info not found for ID: someone",
            "23:22:36.300 I [/f:92       ] logged in as someone",
            "23:22:36.400 I [/f:92       ] Session plays spotify:track:4uLU6hMCjMI75M1A2tKUQC",
        ] {
            notes.add(line);
        }
        let expected = "\
23:22:24.246 soloist 2.0.0.37 build 1797530526 (20261217) (g9ed23c064a) …
23:22:24.342 Reachability changed from unknown (IP [], roaming false) to ethernet (IP [192.168.0.2, 10.0.0.1, … … … roaming false)
23:22:24.347 ready, device_name=Hush device_id=…
23:22:24.350 zeroconf: announced as …
23:22:25.406 getAuthInfo: success (x2)
23:22:25.406 zeroconf: received getInfo (x2)
23:22:33.013 Auth code grant failed, error: session_access_denied
23:22:36.287 Auth info not found for ID: …
";
        assert_eq!(notes.text(), expected);
    }

    #[test]
    fn the_notes_begin_with_a_time_or_with_nothing() {
        for front in ["someone@example.com", "81.2.69.142", "81.2.69.1:80", "2001:470:1:2::3", "5551234567", "/home/x"]
        {
            let notes = Notes::default();
            notes.add(&format!("{front} E [/f:129      ] login failed"));
            assert_eq!(notes.text(), "login failed\n", "{front}");
        }
        for front in ["23:22:24", "23:22:24.246", "23:22:24.246813"] {
            let notes = Notes::default();
            notes.add(&format!("{front} E [/f:129      ] login failed"));
            assert_eq!(notes.text(), format!("{front} login failed\n"));
        }
    }

    #[test]
    fn only_complaints_are_repeated() {
        let line = "23:22:33.013 E [/f:88     ] the data directory is in use\r\n";
        assert_eq!(complaint(line).as_deref(), Some("the data directory is in use"));
        assert_eq!(complaint("23:22:33.014 I [/f:91     ] loading spotify:track:abc"), None);
        assert_eq!(complaint("Invalid API key.\n").as_deref(), Some("Invalid API key."));
        assert_eq!(complaint("  \n"), None);
    }

    #[test]
    fn the_log_says_why_signing_in_fails() {
        let mut pairing = Pairing::default();
        let start = Instant::now();
        // From a real log, with the ids removed.
        for line in [
            "23:22:24.348 I [/f:485   ] waiting for login — connect to \"Hush\" from your Spotify app",
            "23:22:31.984 I [/f:296   ] zeroconf: received getInfo",
            "23:22:32.234 I [/f:170   ] zeroconf: received addUser",
            "23:22:33.013 E [/f:129   ] Auth code grant failed, error: session_access_denied",
            "23:22:33.013 E [/f:94    ] Session creation via Connect failed, error: session_auth_code_grant_failure",
            "23:22:33.013 W [/f:572   ] login failed: make sure the API key is valid",
            "23:22:36.287 E [/f:94    ] Session creation via Connect failed, error: session_auth_info_not_found",
        ] {
            sign(line).into_iter().for_each(|s| pairing.hear(s, start));
        }
        assert_eq!(pairing.status(start), Status::Refused("session_access_denied".into()));
        pairing.signed_in(true);
        assert_eq!(pairing.status(start), Status::Ready);
    }

    #[test]
    fn being_chosen_without_a_sign_in_is_noticed() {
        let mut pairing = Pairing::default();
        let start = Instant::now();
        assert_eq!(pairing.status(start + PATIENCE * 9), Status::NeedsPairing);
        pairing.hear(Sign::Chosen, start);
        // Spotify's app asks again every few seconds. That must not start the wait over.
        pairing.hear(Sign::Chosen, start + PATIENCE);
        assert_eq!(pairing.status(start + PATIENCE / 2), Status::NeedsPairing);
        assert_eq!(pairing.status(start + PATIENCE + Duration::from_secs(1)), Status::PairingStuck);
    }

    #[test]
    fn the_latest_unpacked_copy_is_used() {
        let root = std::env::temp_dir().join(format!("hush-unpacked-{}", std::process::id()));
        for (name, age) in [("b-old", 90), ("a-new", 1), ("c-older", 180)] {
            fs::create_dir_all(root.join(name)).unwrap();
            let program = fs::File::create(root.join(name).join(PROGRAM)).unwrap();
            program.set_modified(std::time::SystemTime::now() - Duration::from_secs(age * 86400)).unwrap();
        }
        fs::create_dir_all(root.join("d-empty")).unwrap();
        let found = unpacked(&root);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, ["a-new", "b-old", "c-older"].map(|n| root.join(n)));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_that_anybody_could_have_planted_is_not_used() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = std::env::temp_dir().join(format!("hush-path-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let make = |name: &str, folder: u32, program: u32| {
            let dir = root.join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(PROGRAM), "").unwrap();
            fs::set_permissions(dir.join(PROGRAM), fs::Permissions::from_mode(program)).unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(folder)).unwrap();
            dir
        };
        let link = |name: &str, to: &Path| {
            let dir = root.join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
            symlink(to.join(PROGRAM), dir.join(PROGRAM)).unwrap();
            dir
        };
        let (open, sticky) = (make("open", 0o777, 0o755), make("sticky", 0o1777, 0o755));
        let (changeable, normal) = (make("changeable", 0o755, 0o757), make("normal", 0o755, 0o755));
        let (astray, linked) = (link("astray", &open), link("linked", &normal));
        symlink(&open, root.join("alias")).unwrap();
        let look = |dirs: &[&Path]| on_path(&std::env::join_paths(dirs).unwrap());
        let alias = root.join("alias");
        let refused = [&*open, &sticky, &changeable, &astray, &alias, Path::new("relative"), &root];
        let alone = refused.map(|dir| look(&[dir]));
        let after = look(&[&refused[..], &[&*normal]].concat());
        let through = look(&[&linked]);
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(alone, [const { None }; 7]);
        assert_eq!(after, Some(normal.join(PROGRAM)));
        assert_eq!(through, Some(linked.join(PROGRAM)));
    }

    #[test]
    fn reads_the_documented_playback_state() {
        let events = parse(
            r#"{"type":"playback_state","status":"playing","audio_quality":{"tier":"lossless","source_bit_depth":24},
            "item":{"uri":"spotify:track:abc","entity_type":"track","decorations":{"identity":{"name":"My Song"},
            "visual_identity":{"cover":[{"url":"https://i.scdn.co/image/x","size":"large"}]},
            "parent":{"entity":{"uri":"spotify:album:al","entity_type":"album","decorations":{"identity":{"name":"Album"}}}},
            "creators":[{"entity":{"uri":"spotify:artist:ar","decorations":{"identity":{"name":"Artist"}}}}],
            "playback":{"duration_ms":210000,"content_ratings":["explicit"]}}},
            "position":{"position_ms":45000,"timestamp_ms":0,"speed":1.0},"volume":65,"is_active":true,
            "options":{"shuffle":true,"repeat":"context","playback_speed":1.0,"modes":{}},"available_actions":{"pause":{}}}"#,
        );
        assert_eq!(events[0], Event::Active(true));
        let Event::State { track: Some(track), playing, position, volume, shuffle, repeat } = &events[1] else {
            panic!("{events:?}")
        };
        assert_eq!((track.name.as_str(), track.ms, track.explicit), ("My Song", 210_000, true));
        assert_eq!(track.artists, [("spotify:artist:ar".to_owned(), "Artist".to_owned())]);
        assert_eq!(track.album.as_ref().unwrap().1, "Album");
        assert_eq!((*playing, position.ms, *volume, *shuffle, repeat.as_str()), (true, 45_000, 65, true, "context"));
    }

    #[test]
    fn position_moves_with_the_clock_only_while_playing() {
        let clock = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as f64;
        let at = |speed| now(&Anchor { position_ms: 1000.0, timestamp_ms: clock - 5000.0, speed }).ms;
        assert!((5990..6200).contains(&at(1.0)));
        assert_eq!(at(0.0), 1000);
    }

    #[test]
    fn unknown_or_broken_messages_are_ignored() {
        for text in ["", "{}", "[]", r#"{"type":"new_thing","x":1}"#, r#"{"type":"command_result","command":"pause"}"#]
        {
            assert!(parse(text).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_failure_to_pass_on_names_no_song_and_no_folder() {
        let shown = |why: &str| match discreet(&Status::Failed(why.into())) {
            Status::Failed(why) => why,
            _ => panic!(),
        };
        assert_eq!(shown(r"cannot open C:\Users\somebody\data"), "cannot open …");
        assert_eq!(shown("cannot play spotify:track:abc"), "…");
        assert_eq!(discreet(&Status::Expired), Status::Expired);
    }
}
