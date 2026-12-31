//! Secrets: a string that wipes itself and never prints, and the one place it may be kept.

use crate::auth::random;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const ACCOUNT: &str = "spotify-session";
const CACHE: &str = "cache-key";
const FILE: &str = "session";

#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(Zeroizing::new(value))
    }

    /// The only way to read the value. Grep for `expose` to audit every use.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(…)")
    }
}

impl<'de> serde::Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d).map(Self::new)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Keychain,
    /// A file only this user can read, for systems without a running keychain.
    PrivateFile,
}

/// The keychain of the system.
mod keychain {
    use keyring_core::{Entry, Error, Result};
    use std::collections::HashMap;

    const SERVICE: &str = "hush";

    fn entry(name: &str) -> Result<Entry> {
        // Finds the store of this system, the first time. Without one there is no entry either.
        let _ = keyring::Entry::store_status();
        if cfg!(windows) {
            // Otherwise a company's network may copy it to other computers.
            return Entry::new_with_modifiers(SERVICE, name, &HashMap::from([("persistence", "Local")]));
        }
        Entry::new(SERVICE, name)
    }

    pub fn get(name: &str) -> Option<String> {
        entry(name).ok()?.get_password().ok()
    }

    /// False if it couldn't be kept.
    pub fn set(name: &str, value: &str) -> bool {
        entry(name).is_ok_and(|entry| entry.set_password(value).is_ok())
    }

    pub fn remove(name: &str) -> Result<()> {
        entry(name)?.delete_credential()
    }

    /// Whether nothing is left after this answer to `remove`. `in_file` says that it was kept in the
    /// file, as it is without a keychain.
    pub fn gone(answer: &Result<()>, in_file: bool) -> bool {
        match answer {
            Ok(()) | Err(Error::NoEntry) => true,
            Err(Error::NoDefaultStore) => in_file,
            // Locked, or the user said no.
            Err(_) => false,
        }
    }
}

/// Holds the refresh token, and nothing else.
#[derive(Clone)]
pub struct Vault {
    dir: PathBuf,
    /// Whether the system keychain may be used.
    keychain: bool,
    /// Keeps the key for the cache in a file. Tests only: a key next to what it locks is no use.
    #[cfg(any(test, feature = "mock"))]
    loose: bool,
}

impl Vault {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            keychain: true,
            #[cfg(any(test, feature = "mock"))]
            loose: false,
        }
    }

    /// Never touches the system keychain. For tests and the demo.
    pub fn file_only(dir: PathBuf) -> Self {
        Self {
            dir,
            keychain: false,
            #[cfg(any(test, feature = "mock"))]
            loose: false,
        }
    }

    #[cfg(any(test, feature = "mock"))]
    pub fn with_cache(dir: PathBuf) -> Self {
        Self { dir, keychain: false, loose: true }
    }

    /// The key for the cache, and whether it was made just now. Only a keychain may hold it.
    pub fn cache_key(&self) -> Option<(Secret, bool)> {
        #[cfg(any(test, feature = "mock"))]
        if self.loose {
            let file = self.dir.join(CACHE);
            if let Ok(key) = fs::read_to_string(&file) {
                return Some((Secret::new(key), false));
            }
            let key = Secret::new(random());
            write_private(&file, key.expose().as_bytes()).ok()?;
            return Some((key, true));
        }
        if !self.keychain {
            return None;
        }
        if let Some(key) = keychain::get(CACHE) {
            if cfg!(windows) {
                // One from an older version may still be copied to other computers.
                keychain::set(CACHE, &key);
            }
            return Some((Secret::new(key), false));
        }
        let key = Secret::new(random());
        keychain::set(CACHE, key.expose()).then_some((key, true))
    }

    pub fn forget_cache_key(&self) {
        #[cfg(any(test, feature = "mock"))]
        let _ = fs::remove_file(self.dir.join(CACHE));
        if self.keychain {
            let _ = keychain::remove(CACHE);
        }
    }

    pub fn load(&self) -> Option<(Secret, Place)> {
        // The file only exists while the keychain can't be used, so it is always the newer one.
        if let Ok(value) = fs::read_to_string(self.dir.join(FILE)).map(Zeroizing::new)
            && !value.trim().is_empty()
        {
            return Some((Secret::new(value.trim().to_owned()), Place::PrivateFile));
        }
        let value = self.keychain.then(|| keychain::get(ACCOUNT)).flatten()?;
        Some((Secret::new(value), Place::Keychain))
    }

    pub fn save(&self, secret: &Secret) -> io::Result<Place> {
        if self.keychain && keychain::set(ACCOUNT, secret.expose()) {
            // Never leave a second copy behind once the keychain works. The next start would take it for
            // the newer one.
            if removed(&self.dir.join(FILE)) {
                return Ok(Place::Keychain);
            }
        }
        write_private(&self.dir.join(FILE), secret.expose().as_bytes())?;
        Ok(Place::PrivateFile)
    }

    /// False if something may be left.
    pub fn clear(&self) -> bool {
        let file = self.dir.join(FILE);
        let in_file = file.exists();
        let gone = !self.keychain || keychain::gone(&keychain::remove(ACCOUNT), in_file);
        // The second one is there if writing the first was cut short.
        [&file, &file.with_extension("new")].map(|file| removed(file)) == [true; 2] && gone
    }
}

/// Whether the file is gone, also if it never was there.
fn removed(file: &Path) -> bool {
    fs::remove_file(file).is_ok() || matches!(file.try_exists(), Ok(false))
}

/// Creates a directory that only this user can enter.
pub fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes a file that only this user can read, replacing the old one in a single step.
pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    private_dir(dir)?;
    let temp = path.with_extension("new");
    let _ = fs::remove_file(&temp);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_never_shows_the_value() {
        let secret = Secret::new("AQAtoken".into());
        assert!(!format!("{secret:?} {:?}", Some(&secret)).contains("AQA"));
    }

    #[test]
    fn only_a_keychain_that_answers_has_deleted_something() {
        use keyring_core::Error;
        for in_file in [true, false] {
            assert!(keychain::gone(&Ok(()), in_file));
            assert!(keychain::gone(&Err(Error::NoEntry), in_file));
            assert!(!keychain::gone(&Err(Error::NoStorageAccess("locked".into())), in_file));
            assert!(!keychain::gone(&Err(Error::PlatformFailure("no answer".into())), in_file));
            assert!(!keychain::gone(&Err(Error::Ambiguous(vec![])), in_file));
        }
        // Without any keychain it can only have been in the file.
        assert!(keychain::gone(&Err(Error::NoDefaultStore), true));
        assert!(!keychain::gone(&Err(Error::NoDefaultStore), false));
    }

    #[test]
    fn file_store_round_trips_and_is_private() {
        let dir = std::env::temp_dir().join(format!("hush-vault-{}", std::process::id()));
        let vault = Vault::file_only(dir.clone());
        assert!(vault.load().is_none());
        vault.save(&Secret::new("one".into())).unwrap();
        vault.save(&Secret::new("two".into())).unwrap();
        let (secret, place) = vault.load().unwrap();
        assert_eq!((secret.expose(), place), ("two", Place::PrivateFile));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir.join(FILE)), 0o600);
            assert_eq!(mode(&dir), 0o700);
        }
        vault.clear();
        assert!(vault.load().is_none());
        fs::remove_dir_all(dir).unwrap();
    }
}
