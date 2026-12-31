//! Makes sure that Hush runs once. Starting it again shows the window that is already there.
//!
//! Two at once would be worse than confusing: both would renew the session, and Spotify
//! ends a session whose old token is used twice.

use crate::auth::random;
use crate::secret::{private_dir, write_private};
use std::fs::{File, TryLockError};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

const LOCK: &str = "running.lock";
/// The port and the password for it. Only this user can read the file.
const DOOR: &str = "running";
const PATIENCE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Open,
    Quit,
}

impl Ask {
    const ALL: [Self; 2] = [Self::Open, Self::Quit];

    fn word(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Quit => "quit",
        }
    }
}

pub struct Instance {
    lock: File,
    listener: TcpListener,
    password: String,
}

pub enum Claim {
    /// Nothing inside if this can't be found out here. Hush then runs without it.
    First(Option<Instance>),
    Taken,
}

fn lock(dir: &Path) -> Option<Result<File, TryLockError>> {
    private_dir(dir).ok()?;
    let file = File::options().create(true).truncate(false).write(true).open(dir.join(LOCK)).ok()?;
    Some(file.try_lock().map(|()| file))
}

pub fn claim(dir: &Path) -> Claim {
    let lock = match lock(dir) {
        Some(Ok(lock)) => lock,
        Some(Err(TryLockError::WouldBlock)) => return Claim::Taken,
        _ => return Claim::First(None),
    };
    let open = || {
        // Loopback only, so other computers can't reach it.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
        let password = random();
        let door = format!("{} {password}", listener.local_addr().ok()?.port());
        write_private(&dir.join(DOOR), door.as_bytes()).ok()?;
        Some((listener, password))
    };
    Claim::First(open().map(|(listener, password)| Instance { lock, listener, password }))
}

impl Instance {
    /// Listens for as long as the program runs.
    pub fn serve(self, tell: impl Fn(Ask) + Send + 'static) {
        std::thread::spawn(move || {
            let _held = self.lock;
            for stream in self.listener.incoming() {
                let Ok(stream) = stream else {
                    // It can go on failing, for example while too many files are open.
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                };
                if let Some(ask) = hear(stream, &self.password) {
                    tell(ask);
                }
            }
        });
    }
}

/// Takes the same time wherever they differ, so that nobody can guess the password bit by bit.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |all, (x, y)| all | (x ^ y)) == 0
}

fn hear(mut stream: TcpStream, password: &str) -> Option<Ask> {
    stream.set_write_timeout(Some(PATIENCE)).ok()?;
    // Both words have the same length, so exactly this much has to come.
    let mut said = vec![0; password.len() + 1 + Ask::Open.word().len()];
    let mut read = 0;
    // For all of it. Otherwise a program could keep others waiting, one letter at a time.
    let end = Instant::now() + PATIENCE;
    while read < said.len() {
        // Without any time left this fails.
        stream.set_read_timeout(Some(end.saturating_duration_since(Instant::now()))).ok()?;
        match stream.read(&mut said[read..]).ok()? {
            0 => return None,
            n => read += n,
        }
    }
    let ask = Ask::ALL.into_iter().find(|a| same(&said, format!("{password} {}", a.word()).as_bytes()))?;
    let _ = stream.write_all(b"ok");
    Some(ask)
}

/// Tells the Hush that runs already. False if it doesn't answer.
pub fn ask(dir: &Path, ask: Ask) -> bool {
    let once = || {
        let door = std::fs::read_to_string(dir.join(DOOR)).ok()?;
        let (port, password) = door.split_once(' ')?;
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port.parse().ok()?));
        let mut stream = TcpStream::connect_timeout(&address, PATIENCE).ok()?;
        stream.set_read_timeout(Some(PATIENCE)).ok()?;
        stream.write_all(format!("{password} {}", ask.word()).as_bytes()).ok()?;
        let mut answer = [0; 2];
        stream.read_exact(&mut answer).ok().filter(|()| &answer == b"ok")
    };
    // It may have started a moment ago and not listen yet.
    let end = Instant::now() + Duration::from_secs(2);
    loop {
        if once().is_some() {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Asks the running Hush to quit and waits until it has. True if none runs any more.
pub fn quit(dir: &Path, patience: Duration) -> bool {
    let free = || !matches!(lock(dir), Some(Err(TryLockError::WouldBlock)));
    if free() {
        return true;
    }
    ask(dir, Ask::Quit);
    let end = Instant::now() + patience;
    while Instant::now() < end {
        if free() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn the_second_one_wakes_the_first() {
        let dir = std::env::temp_dir().join(format!("hush-instance-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(quit(&dir, Duration::ZERO), "nothing runs yet");
        let Claim::First(Some(first)) = claim(&dir) else { panic!("nobody else is there") };
        assert!(matches!(claim(&dir), Claim::Taken));
        let address = first.listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        first.serve(move |ask| tx.send(ask).unwrap());

        // Without the password nothing happens.
        let mut stranger = TcpStream::connect(address).unwrap();
        stranger.write_all(format!("{} quit", "0".repeat(64)).as_bytes()).unwrap();
        assert_eq!(stranger.read(&mut [0; 2]).unwrap_or(0), 0);

        assert!(ask(&dir, Ask::Open));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(Ask::Open));
        assert!(!quit(&dir, Duration::from_millis(100)), "it still runs");
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(Ask::Quit));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_slow_stranger_keeps_nobody_waiting() {
        let dir = std::env::temp_dir().join(format!("hush-instance-slow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let Claim::First(Some(first)) = claim(&dir) else { panic!("nobody else is there") };
        let mut stranger = TcpStream::connect(first.listener.local_addr().unwrap()).unwrap();
        first.serve(|_| {});
        std::thread::spawn(move || {
            while stranger.write_all(b"0").is_ok() {
                std::thread::sleep(PATIENCE / 5);
            }
        });
        let heard = ask(&dir, Ask::Open);
        std::fs::remove_dir_all(dir).unwrap();
        assert!(heard);
    }

    #[test]
    fn the_password_is_compared_as_a_whole() {
        assert!(same(b"secret open", b"secret open"));
        for wrong in ["", "secret", "Secret open", "secret opeN", "secret open "] {
            assert!(!same(wrong.as_bytes(), b"secret open"), "{wrong}");
        }
    }
}
