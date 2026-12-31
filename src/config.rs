//! Settings on disk. Holds no secrets and nothing about what was played, except the places the
//! user pinned. Of the account it only has a fingerprint.

use crate::model::Shelf;
use crate::secret::write_private;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// The colour of the play button, and of everything that is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Main {
    /// White on dark, black on light.
    #[default]
    Plain,
    /// From the cover of the song that plays.
    Cover,
    Own([u8; 3]),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub client_id: String,
    pub theme: Theme,
    pub main: Main,
    /// Bars on the large cover that move with the music.
    pub cover_bars: bool,
    /// Play on this computer through Spotify's own headless player.
    pub local_playback: bool,
    /// Closing the window ends Hush, instead of leaving its icon next to the clock.
    pub quit_on_close: bool,
    /// Whether LRCLIB may be asked for lyrics. It isn't Spotify, so the user decides.
    pub lyrics: bool,
    /// Asks GitHub for a newer Hush after the start and once a day.
    pub updates: bool,
    /// Keeps no lists and covers for the next start.
    pub no_cache: bool,
    /// What the user keeps at the top of the home page, in this order.
    pub pinned: Vec<Shelf>,
    /// The fingerprint of the account that all this belongs to, once it is known.
    pub owner: Option<String>,
}

/// Tells one account from another without naming it.
pub fn fingerprint(account: &str) -> String {
    let digest = Sha256::new().chain_update("hush account ").chain_update(account).finalize();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Clone, Debug)]
pub struct Paths {
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl Paths {
    pub fn system() -> Option<Self> {
        let var = |name: &str| env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
        if cfg!(windows) {
            let local = var("LOCALAPPDATA")?.join("hush");
            return Some(Self {
                config: var("APPDATA")?.join("hush"),
                data: local.join("data"),
                cache: local.join("cache"),
            });
        }
        let home = var("HOME")?;
        if cfg!(target_os = "macos") {
            let support = home.join("Library/Application Support/hush");
            return Some(Self { config: support.clone(), data: support, cache: home.join("Library/Caches/hush") });
        }
        let base = |name, fallback| var(name).unwrap_or_else(|| home.join(fallback)).join("hush");
        Some(Self {
            config: base("XDG_CONFIG_HOME", ".config"),
            data: base("XDG_DATA_HOME", ".local/share"),
            cache: base("XDG_CACHE_HOME", ".cache"),
        })
    }

    pub fn under(root: &Path) -> Self {
        Self { config: root.join("config"), data: root.join("data"), cache: root.join("cache") }
    }

    fn file(&self) -> PathBuf {
        self.config.join("settings.json")
    }

    pub fn load(&self) -> Config {
        let read = fs::read(self.file()).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let mut config: Config = read.unwrap_or_default();
        // Their ids end up inside request paths.
        let good = |id: &str| crate::model::id(Some(id.to_owned())).is_some();
        config.pinned.retain(|shelf| good(&shelf.id) && shelf.by.iter().all(|by| good(&by.id)));
        config
    }

    pub fn save(&self, config: &Config) -> std::io::Result<()> {
        write_private(&self.file(), &serde_json::to_vec_pretty(config)?)
    }
}

/// A Client ID is 32 hexadecimal characters.
pub fn valid_client_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}
