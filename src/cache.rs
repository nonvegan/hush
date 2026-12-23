//! Lists and covers from last time, so that a start doesn't have to wait for Spotify.
//!
//! Everything is encrypted, names included. The key is in the system keychain, and without
//! a keychain nothing is kept. A file that was changed or cut short counts as missing.

use crate::secret::{Secret, Vault, private_dir};
use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};

const LIMIT: u64 = 100 * 1024 * 1024;
const DAY: Duration = Duration::from_secs(24 * 3600);
const OLDEST: Duration = DAY.saturating_mul(30);

struct Open {
    key: RandomizedNonceKey,
    names: Sha256,
    size: AtomicU64,
    trimmed: Mutex<SystemTime>,
}

/// Closed until a key is there. Then it finds nothing and keeps nothing.
#[derive(Clone)]
pub struct Cache {
    dir: PathBuf,
    open: Arc<RwLock<Option<Open>>>,
}

impl Cache {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir, open: Arc::default() }
    }

    /// Can be slow, because it asks the keychain.
    pub fn open(&self, vault: &Vault) {
        let mut open = self.open.write().unwrap_or_else(|e| e.into_inner());
        if open.is_some() {
            return;
        }
        let Some((secret, new)) = vault.cache_key() else { return };
        if new {
            // Nobody can read what is left from an older key.
            let _ = fs::remove_dir_all(&self.dir);
        }
        *open = unlock(&secret).filter(|_| private_dir(&self.dir).is_ok());
        if let Some(open) = &*open {
            open.size.store(trim(&self.dir, LIMIT), Ordering::Relaxed);
        }
    }

    /// Throws away the key first, so that nothing can be read even if a file stays behind.
    pub fn erase(&self, vault: &Vault) {
        let mut open = self.open.write().unwrap_or_else(|e| e.into_inner());
        *open = None;
        vault.forget_cache_key();
        let _ = fs::remove_dir_all(&self.dir);
    }

    pub fn get(&self, what: &str) -> Option<Vec<u8>> {
        let open = self.open.read().unwrap_or_else(|e| e.into_inner());
        let open = open.as_ref()?;
        let path = self.dir.join(name(open, what));
        let kept = fs::metadata(&path).and_then(|about| about.modified()).ok()?;
        if SystemTime::now().duration_since(kept).is_ok_and(|age| age > OLDEST) {
            let _ = fs::remove_file(path);
            return None;
        }
        let mut bytes = fs::read(path).ok()?;
        let (nonce, sealed) = bytes.split_at_mut_checked(NONCE_LEN)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
        open.key.open_in_place(nonce, Aad::from(what), sealed).ok().map(|plain| plain.to_vec())
    }

    pub fn put(&self, what: &str, bytes: &[u8]) {
        self.put_if(what, bytes, || true);
    }

    /// `wanted` is asked at a moment when nothing can erase the rest. What isn't wanted any more
    /// then would have been erased.
    pub fn put_if(&self, what: &str, bytes: &[u8], wanted: impl Fn() -> bool) {
        let open = self.open.read().unwrap_or_else(|e| e.into_inner());
        let Some(open) = open.as_ref().filter(|_| wanted()) else { return };
        let mut sealed = bytes.to_vec();
        let Ok(nonce) = open.key.seal_in_place_append_tag(Aad::from(what), &mut sealed) else { return };
        let file = [&nonce.as_ref()[..], &sealed].concat();
        let path = self.dir.join(name(open, what));
        // Two threads may keep the same thing at once. Each needs a file of its own until then.
        let temp = path.with_extension(format!("{:?}", std::thread::current().id()).replace(['(', ')'], ""));
        if fs::write(&temp, &file).and_then(|()| fs::rename(&temp, path)).is_err() {
            let _ = fs::remove_file(temp);
            return;
        }
        let full = open.size.fetch_add(file.len() as u64, Ordering::Relaxed) > LIMIT;
        // Hush can run for weeks, so its start isn't enough to remove what is too old.
        let late = {
            let mut trimmed = open.trimmed.lock().unwrap_or_else(|e| e.into_inner());
            let late = trimmed.elapsed().is_ok_and(|since| since > DAY);
            if full || late {
                *trimmed = SystemTime::now();
            }
            late
        };
        if full || late {
            open.size.store(trim(&self.dir, if full { LIMIT / 4 * 3 } else { LIMIT }), Ordering::Relaxed);
        }
    }
}

fn unlock(secret: &Secret) -> Option<Open> {
    let derive = |purpose: &str| Sha256::new().chain_update(purpose).chain_update(secret.expose());
    Some(Open {
        key: RandomizedNonceKey::new(&AES_256_GCM, &derive("hush cache content ").finalize()).ok()?,
        names: derive("hush cache names "),
        size: AtomicU64::new(0),
        trimmed: Mutex::new(SystemTime::now()),
    })
}

fn name(open: &Open, what: &str) -> String {
    open.names.clone().chain_update([0]).chain_update(what).finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Removes what is too old, then the oldest until the rest fits. Returns the size of the rest.
fn trim(dir: &Path, limit: u64) -> u64 {
    let Ok(files) = fs::read_dir(dir) else { return 0 };
    let now = SystemTime::now();
    let mut files: Vec<_> = files
        .flatten()
        .filter_map(|f| {
            let about = f.metadata().ok().filter(|m| m.is_file())?;
            Some((now.duration_since(about.modified().ok()?).unwrap_or_default(), about.len(), f.path()))
        })
        .collect();
    files.sort();
    let mut size = 0;
    for (age, length, path) in files {
        if age > OLDEST || size + length > limit {
            let _ = fs::remove_file(path);
        } else {
            size += length;
        }
    }
    size
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache(name: &str) -> (Cache, Vault, PathBuf) {
        let root = std::env::temp_dir().join(format!("hush-cache-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let vault = Vault::with_cache(root.join("config"));
        let cache = Cache::new(root.join("cache"));
        cache.open(&vault);
        (cache, vault, root)
    }

    fn files(cache: &Cache) -> Vec<PathBuf> {
        fs::read_dir(&cache.dir).map(|d| d.flatten().map(|f| f.path()).collect()).unwrap_or_default()
    }

    #[test]
    fn keeps_things_but_not_readably() {
        let (cache, vault, root) = cache("round");
        cache.put("Playlist(\"abc\") 0", b"Rain on the window");
        cache.put("Playlist(\"abc\") 0", b"Rain on the roof");
        assert_eq!(cache.get("Playlist(\"abc\") 0").as_deref(), Some(&b"Rain on the roof"[..]));
        assert_eq!(cache.get("Playlist(\"abc\") 100"), None);

        let [file] = files(&cache).try_into().unwrap();
        assert!(!file.to_string_lossy().contains("Playlist"));
        let raw = fs::read(&file).unwrap();
        assert!(!raw.windows(4).any(|w| w == b"Rain"));

        // The next start finds it with the same key.
        let again = Cache::new(cache.dir.clone());
        assert_eq!(again.get("Playlist(\"abc\") 0"), None);
        again.open(&vault);
        assert_eq!(again.get("Playlist(\"abc\") 0").as_deref(), Some(&b"Rain on the roof"[..]));

        // Changed, moved to another name, or cut short.
        let mut bad = raw.clone();
        *bad.last_mut().unwrap() ^= 1;
        fs::write(&file, bad).unwrap();
        assert_eq!(cache.get("Playlist(\"abc\") 0"), None);
        fs::write(cache.dir.join(name(cache.open.read().unwrap().as_ref().unwrap(), "other")), &raw).unwrap();
        assert_eq!(cache.get("other"), None);
        fs::write(&file, &raw[..5]).unwrap();
        assert_eq!(cache.get("Playlist(\"abc\") 0"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn erasing_leaves_nothing_and_stays_off() {
        let (cache, vault, root) = cache("erase");
        cache.put("a", b"1");
        cache.erase(&vault);
        cache.put("b", b"2");
        assert!(files(&cache).is_empty());
        cache.open(&vault);
        assert_eq!(cache.get("a"), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn makes_room_by_dropping_the_oldest() {
        let (cache, _, root) = cache("trim");
        for (what, age) in [("new", 1), ("middle", 2), ("old", 3), ("ancient", 40)] {
            cache.put(what, &[0; 100]);
            let path = cache.dir.join(name(cache.open.read().unwrap().as_ref().unwrap(), what));
            let then = SystemTime::now() - Duration::from_secs(age * 24 * 3600);
            fs::File::options().write(true).open(path).unwrap().set_modified(then).unwrap();
        }
        assert_eq!(cache.get("ancient"), None);
        assert_eq!(files(&cache).len(), 3);
        cache.put("ancient", &[0; 100]);
        let path = cache.dir.join(name(cache.open.read().unwrap().as_ref().unwrap(), "ancient"));
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - 31 * DAY).unwrap();
        assert_eq!(trim(&cache.dir, LIMIT), 3 * 128);
        assert_eq!(trim(&cache.dir, 300), 2 * 128);
        assert!(cache.get("new").is_some() && cache.get("middle").is_some() && cache.get("old").is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn without_a_keychain_nothing_is_kept() {
        let root = std::env::temp_dir().join(format!("hush-cache-none-{}", std::process::id()));
        let cache = Cache::new(root.join("cache"));
        cache.open(&Vault::file_only(root.join("config")));
        cache.put("a", b"1");
        assert!(cache.get("a").is_none() && !root.exists());
    }
}
