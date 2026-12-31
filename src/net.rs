//! The only door to the internet. Every request leaves through here, over HTTPS, without
//! redirects or cookies, to a fixed set of Spotify hosts, to LRCLIB if lyrics are on, and to GitHub
//! if the user looks for updates.

use crate::requests::Requests;
use crate::secret::Secret;
use std::fmt;
use std::time::{Duration, Instant};
use ureq::http::{Request, Uri};
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

pub const API: &str = "https://api.spotify.com/v1";
/// Names what the API leaves out: Spotify's own playlists and mixes. Made for link previews.
const PREVIEW: &str = "https://open.spotify.com/oembed?url=";
/// Only asked if the user turned lyrics on.
const LYRICS: &str = "https://lrclib.net/api/get?";
/// Only asked when looking for updates.
const RELEASES: &str = "https://github.com/nonvegan/hush/releases";
pub const ACCOUNTS: &str = "https://accounts.spotify.com";

const JSON_LIMIT: u64 = 8 * 1024 * 1024;
const IMAGE_LIMIT: u64 = 2 * 1024 * 1024;
/// The installer has about 5 MB.
const RELEASE_LIMIT: u64 = 64 * 1024 * 1024;
/// How long it may take on a slow connection.
const RELEASE_TIME: Duration = Duration::from_secs(600);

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
    /// The user hasn't allowed this yet. Signing in again asks for it.
    Permission,
    NoDevice,
    /// Too many requests. Seconds to wait.
    Slow(u64),
    /// The developer account's quota is used up. Seconds to wait.
    Quota(u64),
    Status(u16, String),
    /// The playlist isn't what it was when this was asked for. Nothing was done.
    Changed,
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
            Self::Permission => f.write_str("Spotify needs your permission for this."),
            Self::NoDevice => f.write_str("Nothing to play on. Pick a device first."),
            Self::Slow(s) => write!(f, "Spotify asked to slow down. Try again in {s} s."),
            Self::Quota(s) => write!(
                f,
                "Your developer quota is used up. Spotify allows more in {}.",
                span(*s)
            ),
            Self::Status(code, why) if why.is_empty() => write!(f, "Spotify answered with error {code}."),
            Self::Status(code, why) => write!(f, "Spotify answered with error {code}: {why}"),
            Self::Changed => f.write_str("The playlist was changed somewhere else. Try again."),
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
        let retry_after = retry_after(answer.headers());
        let body = answer.body_mut().with_config().limit(JSON_LIMIT).read_to_vec().map_err(|_| Error::Offline)?;
        Ok(Response { status: answer.status().as_u16(), retry_after, body })
    }

    /// The name and the cover of a playlist, as anyone sees them. Sent without the access token.
    pub fn preview(&self, uri: &str) -> Result<Vec<u8>, Error> {
        let url = format!("{PREVIEW}{}", encode(uri));
        let request = Request::builder().uri(self.route(&url)).body(()).map_err(|_| Error::Blocked)?;
        let started = Instant::now();
        let mut answer = self.noted("GET", &url, started, self.agent.run(request))?;
        let wait = retry_after(answer.headers());
        match answer.status().as_u16() {
            200 => answer.body_mut().with_config().limit(IMAGE_LIMIT).read_to_vec().map_err(|_| Error::Offline),
            429 | 503 => Err(Error::Slow(wait.unwrap_or(30))),
            code => Err(Error::Status(code, String::new())),
        }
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
        let wait = retry_after(answer.headers());
        match answer.status().as_u16() {
            200 => {
                answer.body_mut().with_config().limit(IMAGE_LIMIT).read_to_vec().map(Some).map_err(|_| Error::Offline)
            }
            404 => Ok(None),
            429 | 503 => Err(Error::Slow(wait.unwrap_or(30))),
            code => Err(Error::Status(code, String::new())),
        }
    }

    /// The version of the latest release, as GitHub writes it. Its page is only a redirect to that.
    pub fn latest_release(&self) -> Result<String, Error> {
        let to = self.leads_to(&format!("{RELEASES}/latest"))?;
        let version = to.strip_prefix(RELEASES).and_then(|rest| rest.strip_prefix("/tag/v"));
        version.map(str::to_owned).ok_or(Error::Unreadable)
    }

    /// A file of a release. GitHub keeps them on another server and says where.
    pub fn release_file(&self, version: &str, name: &str) -> Result<Vec<u8>, Error> {
        let url = self.leads_to(&format!("{RELEASES}/download/v{version}/{name}"))?;
        if !release_allowed(&url) {
            return Err(Error::Blocked);
        }
        let request = Request::builder().uri(self.route(&url)).body(()).map_err(|_| Error::Blocked)?;
        let request = self.agent.configure_request(request).timeout_global(Some(RELEASE_TIME)).build();
        let started = Instant::now();
        let mut answer = self.noted("GET", &url, started, self.agent.run(request))?;
        match answer.status().as_u16() {
            200 => answer.body_mut().with_config().limit(RELEASE_LIMIT).read_to_vec().map_err(|_| Error::Offline),
            code => Err(Error::Status(code, String::new())),
        }
    }

    fn leads_to(&self, url: &str) -> Result<String, Error> {
        let request = Request::builder().uri(self.route(url)).body(()).map_err(|_| Error::Blocked)?;
        let started = Instant::now();
        let answer = self.noted("GET", url, started, self.agent.run(request))?;
        match answer.status().as_u16() {
            302 => {
                let to = answer.headers().get("location").and_then(|to| to.to_str().ok());
                to.map(str::to_owned).ok_or(Error::Unreadable)
            }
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
        // Some networks don't reach the servers for covers that people upload themselves. The one for
        // all other covers has them too.
        if let Some(Ok(bytes)) = usual_server(url).map(|url| self.download(&url)) {
            return Ok(bytes);
        }
        self.download(url)
    }

    fn download(&self, url: &str) -> Result<Vec<u8>, Error> {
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

/// How long to wait, in seconds. A day at most: adding an endless time to a moment would panic.
fn retry_after(headers: &ureq::http::HeaderMap) -> Option<u64> {
    let seconds: u64 = headers.get("retry-after")?.to_str().ok()?.trim().parse().ok()?;
    Some(seconds.min(24 * 3600))
}

/// Cover art comes from Spotify's own image servers and nowhere else.
pub fn image_allowed(url: &str) -> bool {
    https_from(url, &[".scdn.co", ".spotifycdn.com"])
}

/// Where GitHub keeps the files of releases. Its other servers have files that anybody can put there.
fn release_allowed(url: &str) -> bool {
    https_from(url, &["release-assets.githubusercontent.com", "objects.githubusercontent.com"])
}

/// A host that begins with a dot stands for all servers below it.
fn https_from(url: &str, hosts: &[&str]) -> bool {
    let Ok(uri) = url.parse::<Uri>() else { return false };
    let Some(authority) = uri.authority() else { return false };
    let host = authority.host();
    let known = |one: &&str| host == *one || one.starts_with('.') && host.ends_with(*one);
    uri.scheme_str() == Some("https") && authority.as_str() == host && hosts.iter().any(known)
}

fn usual_server(url: &str) -> Option<String> {
    let (server, picture) = url.strip_prefix("https://")?.split_once("/image/")?;
    let id = !picture.is_empty() && picture.bytes().all(|b| b.is_ascii_alphanumeric());
    (id && server.ends_with(".spotifycdn.com")).then(|| format!("https://i.scdn.co/image/{picture}"))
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
        let usual = usual_server("https://image-cdn-ak.spotifycdn.com/image/ab67");
        assert_eq!(usual.as_deref(), Some("https://i.scdn.co/image/ab67"));
        for other in ["https://i.scdn.co/image/ab67", "https://a.spotifycdn.com/image/../x", "https://a.b/image/ab67"] {
            assert_eq!(usual_server(other), None);
        }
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
    fn only_the_servers_for_releases_pass() {
        assert!(release_allowed(
            "https://release-assets.githubusercontent.com/github-production-release-asset/1?sig=2"
        ));
        assert!(release_allowed("https://objects.githubusercontent.com/github-production-release-asset/1?sig=2"));
        for bad in [
            "https://githubusercontent.com/x",
            "https://raw.githubusercontent.com/x",
            "https://gist.githubusercontent.com/x",
            "https://evil-release-assets.githubusercontent.com/x",
            "https://evil.objects.githubusercontent.com/x",
            "https://objects.githubusercontent.com@evil.com/x",
            "http://objects.githubusercontent.com/x",
        ] {
            assert!(!release_allowed(bad), "{bad}");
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
