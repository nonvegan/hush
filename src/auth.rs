//! Sign-in with Authorization Code + PKCE. There is no client secret, and the password is
//! only ever typed on Spotify's own page.

use crate::net::{self, Body, Error, Method, Net};
use crate::secret::{Place, Secret, Vault};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

/// What the app may do. No email, and nothing about who follows the user.
pub const SCOPES: &str = "user-read-playback-state user-modify-playback-state \
    user-library-read user-library-modify playlist-read-private playlist-read-collaborative \
    user-read-recently-played user-top-read playlist-modify-public playlist-modify-private \
    user-follow-read user-follow-modify";

/// These came later. A session from before works without them.
pub const PLAYED: &str = "user-read-recently-played";
pub const MOST_PLAYED: &str = "user-top-read";
/// Which of the two a change needs depends on who can see the playlist, so both are asked for.
pub const CHANGE: [&str; 2] = ["playlist-modify-public", "playlist-modify-private"];
/// To see which artists the user follows, and to follow others.
pub const FOLLOW: [&str; 2] = ["user-follow-read", "user-follow-modify"];

/// Goes into the app's settings on Spotify's dashboard. With PKCE any port matches.
pub const REDIRECT: &str = "http://127.0.0.1:8989/callback";

const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";

/// How long to wait before a token that couldn't be stored is stored again.
const AGAIN: Duration = Duration::from_secs(60);

pub(crate) fn random() -> String {
    let mut bytes = [0u8; 48];
    getrandom::fill(&mut bytes).expect("the system has no source of randomness");
    base64url(&bytes)
}

fn base64url(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = u32::from_be_bytes([0, chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)]);
        for i in 0..=chunk.len() {
            out.push(SET[(n >> (18 - 6 * i)) as usize & 63] as char);
        }
    }
    out
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A sign-in that is waiting for the browser to come back.
pub struct Login {
    listener: TcpListener,
    client_id: String,
    redirect: String,
    state: String,
    verifier: Secret,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoginError {
    Cancelled,
    TimedOut,
    /// The user said no, or Spotify refused the request.
    Refused(String),
    Failed(Error),
}

impl Login {
    pub fn begin(client_id: &str) -> io::Result<Self> {
        // Loopback only, on a port nobody can guess ahead of time.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok(Self {
            listener,
            client_id: client_id.to_owned(),
            redirect: format!("http://127.0.0.1:{port}/callback"),
            state: random(),
            verifier: Secret::new(random()),
        })
    }

    pub fn url(&self) -> String {
        let challenge = base64url(&Sha256::digest(self.verifier.expose().as_bytes()));
        let query = net::form(&[
            ("client_id", &self.client_id),
            ("response_type", "code"),
            ("redirect_uri", &self.redirect),
            ("state", &self.state),
            ("scope", SCOPES),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        format!("{}/authorize?{query}", net::ACCOUNTS)
    }

    pub fn finish(self, net: &Net, cancel: &AtomicBool) -> Result<Tokens, LoginError> {
        let deadline = Instant::now() + Duration::from_secs(300);
        let code = loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(LoginError::Cancelled);
            }
            if Instant::now() > deadline {
                return Err(LoginError::TimedOut);
            }
            match self.listener.accept() {
                Ok((stream, _)) => match self.answer(stream) {
                    Some(Ok(code)) => break code,
                    Some(Err(why)) => return Err(LoginError::Refused(why)),
                    None => {}
                },
                Err(_) => std::thread::sleep(Duration::from_millis(40)),
            }
        };
        request(
            net,
            &[
                ("grant_type", "authorization_code"),
                ("code", code.expose()),
                ("redirect_uri", &self.redirect),
                ("client_id", &self.client_id),
                ("code_verifier", self.verifier.expose()),
            ],
        )
        .map_err(LoginError::Failed)
    }

    /// Returns nothing for requests that are not our callback, so that another page or
    /// program poking at the port cannot end or hijack the sign-in.
    fn answer(&self, mut stream: TcpStream) -> Option<Result<Secret, String>> {
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        stream.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
        let mut buffer = Vec::with_capacity(2048);
        let mut chunk = [0u8; 2048];
        // For all of it. Otherwise a program could hold up the sign-in, one letter at a time.
        let deadline = Instant::now() + Duration::from_secs(2);
        while !buffer.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut chunk).ok()?;
            if n == 0 || buffer.len() + n > 16 * 1024 || Instant::now() > deadline {
                return None;
            }
            buffer.extend_from_slice(&chunk[..n]);
        }
        let result = self.read(std::str::from_utf8(&buffer).ok()?);
        let (status, text) = match &result {
            Some(Ok(_)) => ("200 OK", "Signed in. You can close this tab."),
            Some(Err(_)) => ("200 OK", "Sign-in was not completed. You can close this tab."),
            None => ("404 Not Found", "Nothing here."),
        };
        let page = format!(
            "<!doctype html><meta charset=utf-8><meta name=color-scheme content=\"light dark\"><title>Hush</title>\
             <p style=\"font:16px system-ui;margin:20vh auto;text-align:center\">{text}"
        );
        let _ = write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
             Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n\
             Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\n\
             Connection: close\r\n\r\n{page}",
            page.len()
        );
        result
    }

    fn read(&self, request: &str) -> Option<Result<Secret, String>> {
        let mut lines = request.split("\r\n");
        let target = lines.next()?.strip_prefix("GET ")?.split(' ').next()?;
        let own_host = self.redirect.trim_start_matches("http://").trim_end_matches("/callback");
        let host = lines.find_map(|l| {
            let (name, value) = l.split_once(':')?;
            name.eq_ignore_ascii_case("host").then(|| value.trim())
        })?;
        if host != own_host {
            return None;
        }
        let query = target.strip_prefix("/callback?")?;
        let get = |name: &str| {
            query
                .split('&')
                .find_map(|p| p.split_once('=').filter(|(k, _)| *k == name).and_then(|(_, v)| net::decode(v)))
        };
        if !same(&get("state")?, &self.state) {
            return None;
        }
        match (get("code"), get("error")) {
            (Some(code), None) if !code.is_empty() => Some(Ok(Secret::new(code))),
            (_, Some(why)) => Some(Err(why.chars().filter(|c| c.is_ascii_graphic()).take(60).collect())),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Tokens {
    access_token: Secret,
    refresh_token: Option<Secret>,
    expires_in: u64,
    /// What the user allowed.
    scope: Option<String>,
}

fn request(net: &Net, form: &[(&str, &str)]) -> Result<Tokens, Error> {
    let answer = net.send(Method::Post, TOKEN_URL, None, Body::Form(form))?;
    match answer.status {
        200 => serde_json::from_slice(&answer.body).map_err(|_| Error::Unreadable),
        400 | 401 => Err(Error::SignedOut),
        429 => Err(Error::Slow(answer.retry_after.unwrap_or(5))),
        code => Err(Error::Status(code, String::new())),
    }
}

struct Access {
    token: Option<Secret>,
    until: Instant,
    /// Nothing until Spotify says it.
    allowed: Option<String>,
}

/// The token that outlives the program.
struct Kept {
    refresh: Secret,
    turn: Turn,
    /// When to try again, if it couldn't be stored.
    again: Option<Instant>,
}

/// Whose tokens the vault holds.
#[derive(PartialEq, Eq)]
enum Turn {
    /// Maybe still those of the session before.
    Coming,
    Ours,
    /// Those of a later session, or none.
    Over,
}

/// What becomes of a session that was just stored.
pub enum Verdict {
    Begins,
    /// The one before goes on.
    Returns,
    /// Neither: the user signed out.
    Nobody,
}

/// A signed-in user. Hands out access tokens and renews them when needed.
pub struct Session {
    net: Net,
    client_id: String,
    vault: Vault,
    access: Mutex<Access>,
    /// Guards the vault, so that a renewal still under way can't put a token back after it was
    /// erased. The keychain can keep it locked for long.
    kept: Mutex<Kept>,
    /// Where the token is now. Nothing if it couldn't be stored. Never locked for long.
    place: Mutex<Option<Place>>,
    /// No further renewal begins.
    closing: AtomicBool,
}

impl Session {
    /// Works at once, but stores nothing before `begin`.
    pub fn start(net: Net, client_id: &str, vault: Vault, tokens: Tokens) -> io::Result<Self> {
        let refresh = tokens.refresh_token.ok_or(io::ErrorKind::InvalidData)?;
        let access =
            Access { token: Some(tokens.access_token), until: expiry(tokens.expires_in), allowed: tokens.scope };
        let kept = Kept { refresh, turn: Turn::Coming, again: None };
        Ok(Self::with(net, client_id, vault, access, kept, None))
    }

    pub fn resume(net: Net, client_id: &str, vault: Vault) -> Option<(Self, Place)> {
        let (refresh, place) = vault.load()?;
        let access = Access { token: None, until: Instant::now(), allowed: None };
        let kept = Kept { refresh, turn: Turn::Ours, again: None };
        Some((Self::with(net, client_id, vault, access, kept, Some(place)), place))
    }

    fn with(net: Net, client_id: &str, vault: Vault, access: Access, kept: Kept, place: Option<Place>) -> Self {
        let (access, kept, place) = (Mutex::new(access), Mutex::new(kept), Mutex::new(place));
        let (client_id, closing) = (client_id.to_owned(), AtomicBool::new(false));
        Self { net, client_id, vault, access, kept, place, closing }
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn store(&self, kept: &mut Kept) -> io::Result<Place> {
        let done = self.vault.save(&kept.refresh);
        kept.again = done.is_err().then(|| Instant::now() + AGAIN);
        *self.place.lock().unwrap_or_else(|e| e.into_inner()) = done.as_ref().ok().copied();
        done
    }

    /// Where the token is. Nothing if it couldn't be stored, so that the next start won't find it.
    pub fn place(&self) -> Option<Place> {
        *self.place.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Stores this session where the one before was, and has `enter` decide whether it begins. If it
    /// doesn't, or can't be stored, the one before goes on as if nothing had happened. It stores
    /// nothing in the meantime.
    pub fn begin(&self, before: Option<&Self>, enter: impl FnOnce(Place) -> Verdict) -> io::Result<Verdict> {
        let mut before = before.map(|session| (session, session.kept()));
        let stored = {
            let mut kept = self.kept();
            kept.turn = Turn::Ours;
            self.store(&mut kept)
        };
        let verdict = stored.map(enter);
        if !matches!(verdict, Ok(Verdict::Begins)) {
            self.kept().turn = Turn::Over;
        }
        match (&verdict, &mut before) {
            (Ok(Verdict::Returns) | Err(_), Some((session, kept))) => drop(session.store(kept)),
            (Ok(_), Some((_, kept))) => kept.turn = Turn::Over,
            _ => {}
        }
        if matches!(verdict, Ok(Verdict::Nobody)) {
            self.vault.clear();
        }
        verdict
    }

    /// `rejected` is a token Spotify just refused, so it must not be handed out again.
    pub fn token(&self, rejected: Option<&Secret>) -> Result<Secret, Error> {
        // Held across the renewal: Spotify replaces the refresh token each time, so two
        // renewals at once would throw the session away.
        let mut access = self.access.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(token) = &access.token
            && Instant::now() < access.until
            && rejected != Some(token)
        {
            self.catch_up();
            return Ok(token.clone());
        }
        if self.closing.load(Ordering::Relaxed) {
            return Err(Error::Offline);
        }
        let refresh = {
            let kept = self.kept();
            if kept.turn == Turn::Over {
                return Err(Error::SignedOut);
            }
            kept.refresh.clone()
        };
        let tokens = request(
            &self.net,
            &[("grant_type", "refresh_token"), ("refresh_token", refresh.expose()), ("client_id", &self.client_id)],
        )?;
        if let Some(new) = tokens.refresh_token {
            let mut kept = self.kept();
            kept.refresh = new;
            match kept.turn {
                Turn::Coming => {}
                // If that fails, `place` tells, and it is tried again.
                Turn::Ours => drop(self.store(&mut kept)),
                Turn::Over => return Err(Error::SignedOut),
            }
        }
        access.allowed = tokens.scope.or(access.allowed.take());
        access.until = expiry(tokens.expires_in);
        access.token = Some(tokens.access_token.clone());
        Ok(tokens.access_token)
    }

    /// Whether this is known to be missing from what the user allowed.
    pub fn lacks(&self, scope: &str) -> bool {
        let access = self.access.lock().unwrap_or_else(|e| e.into_inner());
        access.allowed.as_ref().is_some_and(|all| !all.is_empty() && all.split(' ').all(|one| one != scope))
    }

    /// Tries again to store what couldn't be stored, but not at every request: a keychain may ask
    /// the user each time.
    fn catch_up(&self) {
        if let Ok(mut kept) = self.kept.try_lock()
            && kept.turn == Turn::Ours
            && kept.again.is_some_and(|at| Instant::now() >= at)
        {
            let _ = self.store(&mut kept);
        }
    }

    /// The last chance to store it. Can be slow, because it may ask the keychain.
    pub fn settle(&self) {
        let mut kept = self.kept();
        if kept.turn == Turn::Ours && kept.again.is_some() {
            let _ = self.store(&mut kept);
        }
    }

    /// Before the program ends: Spotify replaces the refresh token with each renewal, and one
    /// that never gets stored would cost the session.
    pub fn finish(&self, patience: Duration) {
        self.closing.store(true, Ordering::Relaxed);
        let deadline = Instant::now() + patience;
        while matches!(self.access.try_lock(), Err(TryLockError::WouldBlock)) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// False if something may be left.
    pub fn forget(&self) -> bool {
        let mut kept = self.kept();
        kept.turn = Turn::Over;
        self.vault.clear()
    }
}

fn expiry(seconds: u64) -> Instant {
    Instant::now() + Duration::from_secs(seconds.min(24 * 3600).saturating_sub(90))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_matches_the_standard() {
        for (raw, coded) in
            [("", ""), ("f", "Zg"), ("fo", "Zm8"), ("foo", "Zm9v"), ("foob", "Zm9vYg"), ("\u{fb}\u{ff}", "w7vDvw")]
        {
            assert_eq!(base64url(raw.as_bytes()), coded);
        }
        // The worked example in RFC 7636, appendix B.
        let digest = Sha256::digest(b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(base64url(&digest), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn a_token_that_could_not_be_stored_is_stored_later() {
        let dir = std::env::temp_dir().join(format!("hush-again-later-{}", std::process::id()));
        let _ = std::fs::remove_file(&dir);
        let vault = Vault::file_only(dir.clone());
        vault.save(&Secret::new("refresh-1".into())).unwrap();
        let mock = crate::mock::Mock::start(vec![], Duration::ZERO);
        let (session, _) = Session::resume(Net::mock(mock.port), "id", vault.clone()).unwrap();
        // Nothing can be written there for a while.
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::write(&dir, "").unwrap();
        session.token(None).unwrap();
        assert_eq!(session.place(), None);
        std::fs::remove_file(&dir).unwrap();
        // Not at once.
        session.token(None).unwrap();
        assert!(vault.load().is_none());
        session.kept().again = Some(Instant::now());
        session.token(None).unwrap();
        assert_eq!(session.place(), Some(Place::PrivateFile));
        assert_eq!(vault.load().unwrap().0.expose(), "refresh-2");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn random_values_are_long_enough_and_differ() {
        let (a, b) = (random(), random());
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
    }

    #[test]
    fn only_our_own_callback_is_accepted() {
        let login = Login::begin("0123456789abcdef0123456789abcdef").unwrap();
        let host = login.redirect.trim_start_matches("http://").trim_end_matches("/callback").to_owned();
        let state = login.state.clone();
        let ask = |target: &str, host: &str| login.read(&format!("GET {target} HTTP/1.1\r\nHost: {host}\r\n\r\n"));

        let good = ask(&format!("/callback?code=abc%2F1&state={state}"), &host);
        assert_eq!(good, Some(Ok(Secret::new("abc/1".into()))));
        assert_eq!(ask("/callback?code=abc&state=wrong", &host), None);
        assert_eq!(ask("/callback?code=abc", &host), None);
        assert_eq!(ask(&format!("/callback?code=&state={state}"), &host), None);
        assert_eq!(ask(&format!("/other?code=abc&state={state}"), &host), None);
        // A page that points its own domain at 127.0.0.1 shows up with its own host name.
        assert_eq!(ask(&format!("/callback?code=abc&state={state}"), "evil.com"), None);
        let refused = ask(&format!("/callback?error=access_denied&state={state}"), &host);
        assert_eq!(refused, Some(Err("access_denied".into())));
    }

    #[test]
    fn sign_in_link_carries_the_challenge_and_never_the_verifier() {
        let login = Login::begin("0123456789abcdef0123456789abcdef").unwrap();
        let url = login.url();
        assert!(url.starts_with("https://accounts.spotify.com/authorize?client_id=0123"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(!url.contains(login.verifier.expose()));
    }
}
