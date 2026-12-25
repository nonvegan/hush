//! Looks for a newer Hush among its releases on GitHub, and installs it. Only when the user asks,
//! or turned on that Hush looks by itself.
//!
//! This uses GitHub's normal pages and not its API, which answers only 60 questions an hour for one
//! internet address, and many people can share an address.

use crate::net::{Error, Net};
use crate::secret::private_dir;
use sha2::{Digest, Sha256};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// Where the releases are, for people.
pub const PAGE: &str = "https://github.com/nonvegan/hush/releases/latest";
/// So that the start isn't any slower for it.
const FIRST: Duration = Duration::from_secs(10);
const DAY: Duration = Duration::from_secs(24 * 3600);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// Reads `0.1.0`, and nothing that looks any different.
    pub fn read(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| part.parse().ok());
        let version = Self(parts.next()??, parts.next()??, parts.next()??);
        (parts.next().is_none() && version.to_string() == text).then_some(version)
    }

    fn installer(self) -> String {
        format!("Hush-{self}-Setup.exe")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Unasked,
    Asking,
    Latest,
    Found(Version),
    Fetching(Version),
    /// The installer runs. It asks this Hush to quit and starts the new one.
    Installing(Version),
    /// With the version that couldn't be installed, or nothing if asking failed.
    Failed(String, Option<Version>),
}

#[derive(Clone)]
pub struct Updater {
    net: Net,
    folder: PathBuf,
    current: Version,
    state: Arc<Mutex<State>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    daily: Arc<AtomicBool>,
    runs: Arc<AtomicBool>,
}

impl Updater {
    /// `folder` is used for the installer, and for nothing else.
    pub fn new(net: Net, folder: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            net,
            folder,
            current: Version::read(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0)),
            state: Arc::default(),
            wake,
            daily: Arc::default(),
            runs: Arc::default(),
        }
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set(&self, state: State) {
        *self.state.lock().unwrap_or_else(|e| e.into_inner()) = state;
        (self.wake)();
    }

    /// Goes to `next` unless something is on its way already.
    fn begin(&self, next: State) -> bool {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let busy = matches!(*state, State::Asking | State::Fetching(_) | State::Installing(_));
        if !busy {
            *state = next;
        }
        !busy
    }

    pub fn look(&self) {
        let me = self.clone();
        thread::spawn(move || me.ask(false));
    }

    /// Looks after the start and then once a day, for as long as this is on.
    pub fn daily(&self, on: bool) {
        self.daily.store(on, Ordering::Relaxed);
        if !on || self.runs.swap(true, Ordering::Relaxed) {
            return;
        }
        let me = self.clone();
        thread::spawn(move || {
            thread::sleep(FIRST);
            while me.daily.load(Ordering::Relaxed) {
                me.ask(true);
                thread::sleep(DAY);
            }
            me.runs.store(false, Ordering::Relaxed);
        });
    }

    /// Nobody waits for the answer if it is `quiet`, so nobody hears of a failure.
    fn ask(&self, quiet: bool) {
        if !self.begin(State::Asking) {
            return;
        }
        self.set(match self.net.latest_release() {
            Ok(found) => match Version::read(&found) {
                Some(version) if version > self.current => State::Found(version),
                Some(_) => State::Latest,
                None => State::Failed("GitHub shows no release that Hush can read.".into(), None),
            },
            Err(_) if quiet => State::Unasked,
            Err(e) => State::Failed(told(&e), None),
        });
    }

    /// Downloads the installer, checks it and runs it.
    pub fn install(&self, version: Version) {
        if !self.begin(State::Fetching(version)) {
            return;
        }
        (self.wake)();
        let me = self.clone();
        thread::spawn(move || {
            let failed = |why| me.set(State::Failed(why, Some(version)));
            let setup = match me.fetch(version) {
                Ok(setup) => setup,
                Err(why) => return failed(why),
            };
            me.set(State::Installing(version));
            // If it succeeds, this Hush is gone before it ends.
            match run(&setup) {
                Ok(true) => {}
                Ok(false) => failed("The installer couldn't replace Hush. Nothing was changed.".into()),
                Err(e) => failed(format!("The installer didn't start: {}.", e.kind())),
            }
        });
    }

    /// The path of the installer, once it is there and is the one that was released.
    fn fetch(&self, version: Version) -> Result<PathBuf, String> {
        let name = version.installer();
        let version = version.to_string();
        let sums = self.net.release_file(&version, "SHA256SUMS").map_err(|e| told(&e))?;
        let right = checksum(&sums, &name).ok_or("This release has no checksum, so Hush doesn't install it.")?;
        let bytes = self.net.release_file(&version, &name).map_err(|e| told(&e))?;
        if hex(&Sha256::digest(&bytes)) != right {
            return Err("The download doesn't match its checksum, so it was not installed.".into());
        }
        // A new folder, because Windows also loads libraries that lie next to a program.
        self.clean();
        let kept = private_dir(&self.folder).and_then(|()| {
            let path = self.folder.join(&name);
            fs::write(&path, &bytes).map(|()| path)
        });
        kept.map_err(|e| format!("The download could not be stored: {}.", e.kind()))
    }

    /// Removes the installer of the last update.
    pub fn clean(&self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn told(error: &Error) -> String {
    match error {
        Error::Offline => "Can't reach GitHub. Check your connection.".into(),
        Error::Status(404, _) => "GitHub doesn't have it.".into(),
        Error::Status(code, _) => format!("GitHub answered with error {code}."),
        _ => "GitHub sent an answer that Hush can't use.".into(),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The checksum of `name` in lines like `1f3a…  Hush-0.1.0-Setup.exe`.
fn checksum(sums: &[u8], name: &str) -> Option<String> {
    let found = std::str::from_utf8(sums).ok()?.lines().find_map(|line| {
        let (sum, file) = line.split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name).then(|| sum.to_ascii_lowercase())
    })?;
    (found.len() == 64 && found.bytes().all(|b| b.is_ascii_hexdigit())).then_some(found)
}

/// Whether the installer put this Hush here. Any other copy would stay as it is next to a new one.
pub fn possible() -> bool {
    let folder = || Some(std::env::current_exe().ok()?.parent()?.to_owned());
    cfg!(windows) && folder().is_some_and(|folder| folder.join("Uninstall.exe").is_file())
}

/// Waits for the installer. False if it gave up.
fn run(setup: &Path) -> std::io::Result<bool> {
    let mut command = std::process::Command::new(setup);
    // Without questions, and with the new Hush at the end. Not from its own folder, which can be
    // removed then.
    command.args(["/S", "/restart"]).current_dir(std::env::temp_dir());
    Ok(command.spawn()?.wait()?.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::Mock;

    type Answer = Option<(u16, Vec<(String, String)>, Vec<u8>)>;
    const FILES: &str = "https://release-assets.githubusercontent.com/";

    fn to(address: &str) -> Answer {
        Some((302, vec![("Location".into(), address.into())], vec![]))
    }

    /// GitHub with one release, in which the installer is `program` and the checksum is that of `summed`.
    fn github(latest: &'static str, program: &'static [u8], summed: &[u8]) -> (Mock, Updater) {
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let mock = Mock::start(vec![], Duration::ZERO);
        let sums = format!("{}  Hush-9.0.0-Setup.exe\n", hex(&Sha256::digest(summed)));
        mock.script(move |r| match r.path.split('?').next()?.strip_prefix("github.com/nonvegan/hush/releases/") {
            Some("latest") => to(latest),
            Some("download/v9.0.0/SHA256SUMS") => to(&format!("{FILES}sums?sig=1")),
            Some("download/v9.0.0/Hush-9.0.0-Setup.exe") => to(&format!("{FILES}setup?sig=2")),
            Some(_) => Some((404, vec![], vec![])),
            None if r.path.contains("githubusercontent.com/sums") => Some((200, vec![], sums.clone().into_bytes())),
            None => Some((200, vec![], program.to_vec())),
        });
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("hush-update-{number}-{}", std::process::id()));
        let updater = Updater::new(Net::mock(mock.port), folder, Arc::new(|| {}));
        (mock, updater)
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        let read = |text| Version::read(text).unwrap();
        assert!(read("0.10.0") > read("0.9.9") && read("1.0.0") > read("0.99.99"));
        for wrong in ["", "1", "1.2", "1.2.3.4", "1.2.x", "v1.2.3", "1.2.3-beta", "+1.2.3", "01.2.3", "1.2.3/.."] {
            assert_eq!(Version::read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn only_a_newer_release_is_offered() {
        for (latest, state) in [
            ("https://github.com/nonvegan/hush/releases/tag/v9.0.0", State::Found(Version(9, 0, 0))),
            (concat!("https://github.com/nonvegan/hush/releases/tag/v", env!("CARGO_PKG_VERSION")), State::Latest),
            ("https://github.com/nonvegan/hush/releases/tag/v0.0.1", State::Latest),
        ] {
            let (mock, updater) = github(latest, b"", b"");
            updater.ask(false);
            assert_eq!(updater.state(), state);
            assert!(mock.seen().iter().all(|r| r.bearer.is_none()));
        }
        // Without a release GitHub leads to the list. Other places aren't Hush's.
        for latest in [
            "https://github.com/nonvegan/hush/releases",
            "https://github.com/evil/hush/releases/tag/v9.0.0",
            "https://evil.example/nonvegan/hush/releases/tag/v9.0.0",
            "https://github.com/nonvegan/hush/releases/tag/v9.0.0/../../x",
        ] {
            let (_mock, updater) = github(latest, b"", b"");
            updater.ask(false);
            assert!(matches!(updater.state(), State::Failed(_, None)), "{latest}");
        }
    }

    #[test]
    fn the_installer_is_kept_only_if_it_is_the_right_one() {
        let (_mock, updater) = github("", b"the installer", b"the installer");
        fs::create_dir_all(&updater.folder).unwrap();
        fs::write(updater.folder.join("version.dll"), "from somebody else").unwrap();
        let path = updater.fetch(Version(9, 0, 0)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"the installer");
        assert_eq!(fs::read_dir(&updater.folder).unwrap().count(), 1, "nothing else is in its folder");
        updater.clean();
        assert!(!path.exists());

        let (_mock, updater) = github("", b"something else", b"the installer");
        assert!(updater.fetch(Version(9, 0, 0)).unwrap_err().contains("checksum"));
        assert!(!updater.folder.exists());
        assert!(updater.fetch(Version(9, 0, 1)).is_err(), "not released");
    }

    #[test]
    fn a_download_from_elsewhere_is_refused() {
        let (mock, updater) = github("", b"", b"");
        for place in ["https://evil.example/setup", "http://release-assets.githubusercontent.com/x", "", "/x"] {
            mock.script(move |_| to(place));
            assert!(updater.fetch(Version(9, 0, 0)).is_err(), "{place}");
        }
        assert!(mock.seen().iter().all(|r| r.path.starts_with("github.com/nonvegan/hush/releases/")));
    }

    #[test]
    fn a_failure_is_told_only_to_somebody_who_asked() {
        let (mock, updater) = github("", b"", b"");
        mock.script(|_| Some((500, vec![], vec![])));
        updater.ask(true);
        assert_eq!(updater.state(), State::Unasked);
        updater.ask(false);
        assert!(matches!(updater.state(), State::Failed(..)));
    }

    /// Needs the internet, so it only runs when asked: `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs the internet"]
    fn the_real_release_is_there() {
        let folder = std::env::temp_dir().join(format!("hush-update-real-{}", std::process::id()));
        let mut updater = Updater::new(Net::new(), folder, Arc::new(|| {}));
        updater.current = Version(0, 0, 1);
        updater.ask(false);
        let State::Found(latest) = updater.state() else { panic!("{:?}", updater.state()) };
        let path = updater.fetch(latest).unwrap();
        assert!(fs::read(path).unwrap().starts_with(b"MZ"));
        updater.clean();
    }

    #[test]
    fn checksums_are_read_by_name() {
        let (right, other) = ("0a".repeat(32), "ff".repeat(32));
        let read = |text: String| checksum(text.as_bytes(), "a.exe");
        assert_eq!(read(format!("{other}  b.exe\n{right}  a.exe\n")).as_ref(), Some(&right));
        assert_eq!(read(format!("{} *a.exe\r\n", right.to_uppercase())).as_ref(), Some(&right));
        for wrong in [format!("{other}  b.exe"), "0a  a.exe".into(), format!("{}  a.exe", "zz".repeat(32))] {
            assert_eq!(read(wrong), None);
        }
    }
}
