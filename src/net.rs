//! The only door to the internet. Every request leaves through here, over HTTPS, without
//! redirects or cookies, to a fixed set of Spotify hosts, and to LRCLIB if lyrics are on.

use crate::requests::Requests;
use crate::secret::Secret;
use std::fmt;
use std::time::{Duration, Instant};
use ureq::http::{Request, Uri};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

pub const API: &str = "https://api.spotify.com/v1";
/// Only asked if the user turned lyrics on.
const LYRICS: &str = "https://lrclib.net/api/get?";
pub const ACCOUNTS: &str = "https://accounts.spotify.com";

const JSON_LIMIT: u64 = 8 * 1024 * 1024;
const IMAGE_LIMIT: u64 = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Put,
    Post,
    Delete,
}

impl Method {
    fn name(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Put => "PUT",
            Self::Post => "POST",
            Self::Delete => "DELETE",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// Could not reach Spotify.
    Offline,
    /// The sign-in is gone. Only signing in again helps.
    SignedOut,
    Forbidden(String),
    NoDevice,
    /// Too many requests. Seconds to wait.
    Slow(u64),
    /// The developer account's quota is used up. Seconds to wait.
    Quota(u64),
    Status(u16, String),
    /// Spotify answered with something this app does not understand.
    Unreadable,
    /// The address is not one of Spotify's. Nothing was sent.
    Blocked,
}

impl Error {
    /// Whether the same request may well work later. If so, how long to wait after this
    /// many failures in a row.
    pub fn pause(&self, tries: u32) -> Option<Duration> {
        let seconds = match self {
            Self::Slow(s) | Self::Quota(s) => (*s).max(1),
            Self::Offline | Self::Status(500..=599, _) => 1 << tries.min(6),
            _ => return None,
        };
        Some(Duration::from_secs(seconds))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Offline => f.write_str("Can't reach Spotify. Check your connection."),
            Self::SignedOut => f.write_str("Your Spotify session ended. Sign in again."),
            Self::Forbidden(why) if why.is_empty() => f.write_str(
                "Spotify refused this. It needs Premium, and your account must be allowed in the app's User Management.",
            ),
            Self::Forbidden(why) => write!(f, "Spotify refused this: {why}"),
            Self::NoDevice => f.write_str("Nothing to play on. Pick a device first."),
            Self::Slow(s) => write!(f, "Spotify asked to slow down. Try again in {s} s."),
            Self::Quota(s) => write!(
                f,
                "Your developer quota is used up. Spotify allows more in {}.",
                span(*s)
            ),
            Self::Status(code, why) if why.is_empty() => write!(f, "Spotify answered with error {code}."),
            Self::Status(code, why) => write!(f, "Spotify answered with error {code}: {why}"),
            Self::Unreadable => f.write_str("Spotify sent an answer this app can't read."),
            Self::Blocked => f.write_str("Blocked a request to an address that isn't Spotify's."),
        }
    }
}

fn span(seconds: u64) -> String {
    match seconds {
        0..=90 => format!("{seconds} s"),
        91..=5400 => format!("{} min", seconds.div_ceil(60)),
        _ => format!("{} h", seconds.div_ceil(3600)),
    }
}

pub struct Response {
    pub status: u16,
    pub retry_after: Option<u64>,
    pub body: Vec<u8>,
}

pub enum Body<'a> {
    None,
    Json(&'a serde_json::Value),
    Form(&'a [(&'a str, &'a str)]),
}

#[derive(Clone)]
pub struct Net {
    agent: ureq::Agent,
    pub requests: Requests,
    /// Demo and tests only: send everything to a stand-in server on this computer.
    #[cfg(any(test, feature = "mock"))]
    mock: Option<u16>,
}

impl Default for Net {
    fn default() -> Self {
        Self::new()
    }
}

impl Net {
    pub fn new() -> Self {
        Self {
            agent: agent(true),
            requests: Requests::default(),
            #[cfg(any(test, feature = "mock"))]
            mock: None,
        }
    }

    #[cfg(any(test, feature = "mock"))]
    pub fn mock(port: u16) -> Self {
        Self { agent: agent(false), requests: Requests::default(), mock: Some(port) }
    }

    pub fn send(&self, method: Method, url: &str, bearer: Option<&Secret>, body: Body<'_>) -> Result<Response, Error> {
        if !(url.starts_with("https://api.spotify.com/v1/") || url == "https://accounts.spotify.com/api/token") {
            return Err(Error::Blocked);
        }
        let mut request = Request::builder().method(method.name()).uri(self.route(url));
        if let Some(token) = bearer {
            request = request.header("Authorization", format!("Bearer {}", token.expose()));
        }
        let bytes = match body {
            // Spotify's player endpoints want a length even when there is no body.
            Body::None => Vec::new(),
            Body::Json(value) => {
                request = request.header("Content-Type", "application/json");
                value.to_string().into_bytes()
            }
            Body::Form(pairs) => {
                request = request.header("Content-Type", "application/x-www-form-urlencoded");
                form(pairs).into_bytes()
            }
        };
        let started = Instant::now();
        let answer = if method == Method::Get {
            self.agent.run(request.body(()).map_err(|_| Error::Blocked)?)
        } else {
            self.agent.run(request.body(bytes).map_err(|_| Error::Blocked)?)
        };
        let mut answer = self.noted(method.name(), url, started, answer)?;
        let retry_after = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()?.trim().parse().ok());
        let body = answer.body_mut().with_config().limit(JSON_LIMIT).read_to_vec().map_err(|_| Error::Offline)?;
        Ok(Response { status: answer.status().as_u16(), retry_after, body })
    }

    /// Asks LRCLIB about a song. Sent without the access token or anything about the user.
    /// Returns nothing if it doesn't know the song.
    pub fn lyrics(&self, query: &str) -> Result<Option<Vec<u8>>, Error> {
        let url = format!("{LYRICS}{query}");
        let request = Request::builder()
            .uri(self.route(&url))
            .header("User-Agent", concat!("Hush/", env!("CARGO_PKG_VERSION")))
            .body(())
            .map_err(|_| Error::Blocked)?;
        let started = Instant::now();
        let mut answer = self.noted("GET", &url, started, self.agent.run(request))?;
        let wait = answer.headers().get("retry-after").and_then(|v| v.to_str().ok()?.trim().parse().ok());
        match answer.status().as_u16() {
            200 => {
                answer.body_mut().with_config().limit(IMAGE_LIMIT).read_to_vec().map(Some).map_err(|_| Error::Offline)
            }
            404 => Ok(None),
            429 | 503 => Err(Error::Slow(wait.unwrap_or(30))),
            code => Err(Error::Status(code, String::new())),
        }
    }

    fn noted<B>(
        &self,
        method: &str,
        url: &str,
        started: Instant,
        answer: Result<ureq::http::Response<B>, ureq::Error>,
    ) -> Result<ureq::http::Response<B>, Error> {
        let result = answer.as_ref().map(|a| a.status().as_u16()).map_err(ToString::to_string);
        self.requests.add(method, url, result, started.elapsed());
        answer.map_err(|_| Error::Offline)
    }

    /// Cover art. Sent without the access token or anything else that identifies the user.
    pub fn image(&self, url: &str) -> Result<Vec<u8>, Error> {
        if !image_allowed(url) {
            // Names the server, so that a new one of Spotify's can be told from a mistake.
            let host = url.parse::<Uri>().ok().and_then(|u| u.host().map(str::to_owned)).unwrap_or_default();
            self.requests.add("GET", url, Err(format!("blocked, unknown server {host}")), Duration::ZERO);
            return Err(Error::Blocked);
        }
        let request = Request::builder().uri(self.route(url)).body(()).map_err(|_| Error::Blocked)?;
        let started = Instant::now();
        let mut answer = self.noted("GET", url, started, self.agent.run(request))?;
        if answer.status() != 200 {
            return Err(Error::Status(answer.status().as_u16(), String::new()));
        }
        answer.body_mut().with_config().limit(IMAGE_LIMIT).read_to_vec().map_err(|e| match e {
            ureq::Error::BodyExceedsLimit(_) => Error::Unreadable,
            // Cut off on the way.
            _ => Error::Offline,
        })
    }

    #[cfg(any(test, feature = "mock"))]
    fn route(&self, url: &str) -> String {
        match self.mock {
            Some(port) => format!("http://127.0.0.1:{port}/{}", url.trim_start_matches("https://")),
            None => url.to_owned(),
        }
    }

    #[cfg(not(any(test, feature = "mock")))]
    fn route<'a>(&self, url: &'a str) -> &'a str {
        url
    }
}

/// Puts IPv4 addresses first. They are tried one after another, and with IPv6 that is set up
/// but doesn't work, every new connection would first wait seconds for nothing.
#[derive(Debug, Default)]
struct Ipv4First(DefaultResolver);

impl Resolver for Ipv4First {
    fn resolve(
        &self,
        uri: &Uri,
        config: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut found = self.0.resolve(uri, config, timeout)?;
        found.sort_by_key(|address| address.is_ipv6());
        Ok(found)
    }
}

fn agent(https_only: bool) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .https_only(https_only)
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent("hush")
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_global(Some(Duration::from_secs(20)))
        // Keep connections warm, so a click does not wait for a TLS handshake.
        .max_idle_connections(12)
        .max_idle_connections_per_host(4)
        .max_idle_age(Duration::from_secs(55))
        .build();
    ureq::Agent::with_parts(config, DefaultConnector::default(), Ipv4First::default())
}

/// Cover art comes from Spotify's own image servers and nowhere else.
pub fn image_allowed(url: &str) -> bool {
    let Ok(uri) = url.parse::<Uri>() else { return false };
    let Some(authority) = uri.authority() else { return false };
    let host = authority.host();
    uri.scheme_str() == Some("https")
        && authority.as_str() == host
        && (host.ends_with(".scdn.co") || host.ends_with(".spotifycdn.com"))
}

pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'+' => b' ',
            b'%' => {
                let hex = [bytes.next()?, bytes.next()?];
                u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?
            }
            _ => b,
        });
    }
    String::from_utf8(out).ok()
}

pub fn form(pairs: &[(&str, &str)]) -> String {
    let parts: Vec<_> = pairs.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect();
    parts.join("&")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_spotify_image_hosts_pass() {
        assert!(image_allowed("https://i.scdn.co/image/ab67"));
        assert!(image_allowed("https://image-cdn-ak.spotifycdn.com/image/ab67"));
        for bad in [
            "http://i.scdn.co/image/ab67",
            "https://evil.com/i.scdn.co",
            "https://scdn.co.evil.com/x",
            "https://evilscdn.co/x",
            "https://i.scdn.co@evil.com/x",
            "https://user@i.scdn.co/x",
            "https://i.scdn.co:8443/x",
            "https://127.0.0.1/x",
            "file:///etc/passwd",
            "",
        ] {
            assert!(!image_allowed(bad), "{bad}");
        }
    }

    #[test]
    fn api_requests_to_other_hosts_are_never_sent() {
        let net = Net::new();
        let token = Secret::new("t".into());
        for bad in [
            "https://api.spotify.com.evil.com/v1/me",
            "https://api.spotify.com@evil.com/v1/me",
            "http://api.spotify.com/v1/me",
            "https://accounts.spotify.com/api/token/../../x",
        ] {
            let got = net.send(Method::Get, bad, Some(&token), Body::None);
            assert_eq!(got.err(), Some(Error::Blocked), "{bad}");
        }
    }

    #[test]
    fn encoding_round_trips() {
        let text = "Sigur Rós & co/100% +1";
        assert_eq!(decode(&encode(text)).as_deref(), Some(text));
        assert_eq!(encode("a b&c"), "a%20b%26c");
        assert_eq!(decode("%zz"), None);
        assert_eq!(decode("%4"), None);
    }

    /// Needs the internet, so it only runs when asked: `cargo test -- --ignored`.
    /// Sends made-up credentials. A clean refusal proves that TLS and the addresses work.
    #[test]
    #[ignore = "needs the internet"]
    fn the_real_spotify_answers() {
        let net = Net::new();
        let token = Secret::new("made-up".into());
        let me = net.send(Method::Get, "https://api.spotify.com/v1/me/player", Some(&token), Body::None).unwrap();
        assert_eq!(me.status, 401);
        let pairs = [("grant_type", "refresh_token"), ("refresh_token", "made-up"), ("client_id", "made-up")];
        let refused =
            net.send(Method::Post, "https://accounts.spotify.com/api/token", None, Body::Form(&pairs)).unwrap();
        assert_eq!(refused.status, 400, "{}", String::from_utf8_lossy(&refused.body));
    }
}
