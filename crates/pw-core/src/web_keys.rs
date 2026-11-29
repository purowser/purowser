//! The key the engine wraps sites' stored `CryptoKey`s with.
//!
//! A site may keep a `CryptoKey` in IndexedDB. The engine doesn't store it bare: it wraps it with a master key, and
//! asks the browser for that key. Left to itself the engine keeps its own in the Keychain, a second item macOS asks
//! about after every update. Here the key is the profile's: 16 bytes in `webcrypto-key.json`, sealed with the
//! profile's one Keychain key ([`crate::sealed`]), so one item and one question cover everything.
//!
//! A profile that has none yet takes over the engine's old key where there is one (keys sites stored stay readable),
//! else gets a new random one. Nothing is ever written over: a key that can't be read locks the store for now.

use std::fs;
use std::io;
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

use crate::sealed::{Keyring, OpenError, Sealed, Store};

pub const FILE: &str = "webcrypto-key.json";
const VERSION: u32 = 1;
/// A new key's length. An old one may be any AES key length.
const KEY_LEN: usize = 16;
/// What the key is sealed for (the sealing binds a value to a site and a name; this one has neither).
const NAME: &str = "master";

#[derive(Serialize, Deserialize)]
struct KeyFile {
    version: u32,
    sealed: Sealed,
}

/// The engine's own key, for a profile that has none yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Legacy {
    /// As the engine stored it (the key's bytes, or their base64).
    Found(Vec<u8>),
    /// The engine never made one: no site stored a key.
    NotFound,
    /// It couldn't be read now (the user refused macOS's question, a locked keychain): nothing is made in its place.
    Unavailable(String),
}

/// Why there is no key now. Nothing was written or replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoKey {
    /// The profile's key, or the engine's old one, wasn't given now. The next launch asks again.
    Refused(String),
    /// The file is there and doesn't open: damaged, or sealed with another key. It is kept.
    Unreadable(String),
    /// Reading or writing the file failed.
    Io(String),
}

impl std::fmt::Display for NoKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoKey::Refused(why) => write!(f, "the key for sites' stored keys wasn't given: {why}"),
            NoKey::Unreadable(why) => write!(f, "{FILE} doesn't open: {why}"),
            NoKey::Io(why) => write!(f, "{FILE}: {why}"),
        }
    }
}

/// The profile's key. Read from its file; where there is none, made (`legacy`'s when it finds one, else random) and
/// written. May wait on macOS's question for the profile's Keychain key: never on the main thread.
pub fn key(dir: &Path, ring: &Keyring, legacy: impl FnOnce() -> Legacy) -> Result<Vec<u8>, NoKey> {
    let path = dir.join(FILE);
    match fs::read(&path) {
        Ok(bytes) => {
            let file: KeyFile =
                serde_json::from_slice(&bytes).map_err(|e| NoKey::Unreadable(e.to_string()))?;
            let text = ring
                .open(Store::WebKeys, None, "", NAME, &file.sealed)
                .map_err(|e| match e {
                    OpenError::Locked(l) => NoKey::Refused(l.to_string()),
                    OpenError::Damaged => NoKey::Unreadable(e.to_string()),
                })?;
            decode(text.as_bytes()).ok_or_else(|| NoKey::Unreadable("not a key".into()))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let key = match legacy() {
                Legacy::Found(stored) => decode(&stored).ok_or_else(|| {
                    NoKey::Refused("the engine's old key isn't one that can be read".into())
                })?,
                Legacy::NotFound => {
                    let mut key = vec![0u8; KEY_LEN];
                    SystemRandom::new()
                        .fill(&mut key)
                        .map_err(|_| NoKey::Io("no random numbers".into()))?;
                    key
                }
                Legacy::Unavailable(why) => return Err(NoKey::Refused(why)),
            };
            let sealed = ring
                .seal(Store::WebKeys, None, "", NAME, &B64.encode(&key))
                .map_err(|l| NoKey::Refused(l.to_string()))?;
            let file = KeyFile {
                version: VERSION,
                sealed,
            };
            crate::session::write_file(
                &path,
                &serde_json::to_vec_pretty(&file).expect("serializes"),
                true,
            )
            .map_err(|e| NoKey::Io(e.to_string()))?;
            Ok(key)
        }
        Err(e) => Err(NoKey::Io(e.to_string())),
    }
}

/// A key from how it was stored: base64 of an AES key's bytes (how the engine keeps its own, and how the file holds
/// it), or the bytes themselves.
fn decode(stored: &[u8]) -> Option<Vec<u8>> {
    let aes = |k: &[u8]| matches!(k.len(), 16 | 24 | 32);
    let text = std::str::from_utf8(stored).ok().map(str::trim);
    if let Some(key) = text.and_then(|t| B64.decode(t).ok()).filter(|k| aes(k)) {
        return Some(key);
    }
    aes(stored).then(|| stored.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sealed::{KeySource, Lookup};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Memory {
        keys: Mutex<HashMap<String, Vec<u8>>>,
        deny: AtomicBool,
    }

    impl KeySource for Memory {
        fn load(&self, id: &str) -> Lookup {
            if self.deny.load(Ordering::SeqCst) {
                return Lookup::Unavailable("denied".into());
            }
            match self.keys.lock().unwrap().get(id) {
                Some(k) => Lookup::Found(k.clone()),
                None => Lookup::NotFound,
            }
        }

        fn create(&self, id: &str, key: &[u8]) -> Result<(), String> {
            self.keys
                .lock()
                .unwrap()
                .insert(id.to_string(), key.to_vec());
            Ok(())
        }
    }

    fn setup() -> (tempfile::TempDir, Arc<Memory>) {
        (tempfile::tempdir().unwrap(), Arc::new(Memory::default()))
    }

    /// A process's keyring: a fresh one has nothing in memory.
    fn ring(dir: &tempfile::TempDir, source: &Arc<Memory>) -> Keyring {
        Keyring::new(dir.path(), source.clone())
    }

    fn file(dir: &tempfile::TempDir) -> Option<String> {
        fs::read_to_string(dir.path().join(FILE)).ok()
    }

    #[test]
    fn a_new_profile_gets_a_key_and_keeps_it() {
        let (dir, source) = setup();
        let first = key(dir.path(), &ring(&dir, &source), || Legacy::NotFound).unwrap();
        assert_eq!(first.len(), KEY_LEN);
        let saved = file(&dir).expect("written");
        assert!(
            saved.contains("sealed") && !saved.contains(&B64.encode(&first)),
            "{saved}"
        );
        // Another launch: the same key, and the engine's old one isn't looked for again.
        let again = key(dir.path(), &ring(&dir, &source), || panic!("not asked")).unwrap();
        assert_eq!(again, first);
        // Another profile gets another.
        let (other, source2) = setup();
        let second = key(other.path(), &ring(&other, &source2), || Legacy::NotFound).unwrap();
        assert_ne!(second, first);
    }

    #[test]
    fn the_engines_old_key_is_taken_over() {
        let old: Vec<u8> = (0u8..16).collect();
        // As the engine stores it (base64), and as plain bytes.
        for stored in [B64.encode(&old).into_bytes(), old.clone()] {
            let (dir, source) = setup();
            let got = key(dir.path(), &ring(&dir, &source), || {
                Legacy::Found(stored.clone())
            });
            assert_eq!(got, Ok(old.clone()));
            let again = key(dir.path(), &ring(&dir, &source), || panic!("not asked"));
            assert_eq!(again, Ok(old.clone()));
        }
    }

    #[test]
    fn nothing_is_made_in_place_of_a_key_that_was_not_given() {
        let (dir, source) = setup();
        // The engine's old key refused, or not a key: no key now, and no file.
        for legacy in [
            Legacy::Unavailable("user canceled".into()),
            Legacy::Found(b"not a key at all".repeat(3)),
        ] {
            let got = key(dir.path(), &ring(&dir, &source), || legacy.clone());
            assert!(matches!(got, Err(NoKey::Refused(_))), "{got:?}");
            assert_eq!(file(&dir), None);
        }
        // The profile's own key refused when the file is to be sealed: the same.
        source.deny.store(false, Ordering::SeqCst);
        let made = key(dir.path(), &ring(&dir, &source), || Legacy::NotFound).unwrap();
        let saved = file(&dir);
        source.deny.store(true, Ordering::SeqCst);
        let got = key(dir.path(), &ring(&dir, &source), || panic!("not asked"));
        assert!(matches!(got, Err(NoKey::Refused(_))), "{got:?}");
        assert_eq!(file(&dir), saved, "kept as it was");
        source.deny.store(false, Ordering::SeqCst);
        assert_eq!(
            key(dir.path(), &ring(&dir, &source), || panic!("not asked")),
            Ok(made)
        );
    }

    #[test]
    fn a_damaged_file_is_kept_not_replaced() {
        let (dir, source) = setup();
        key(dir.path(), &ring(&dir, &source), || Legacy::NotFound).unwrap();
        for damaged in [
            "not json",
            r#"{"version":1,"sealed":{"nonce":"AAAAAAAAAAAAAAAA","data":"AAAA"}}"#,
        ] {
            fs::write(dir.path().join(FILE), damaged).unwrap();
            let got = key(dir.path(), &ring(&dir, &source), || panic!("not asked"));
            assert!(matches!(got, Err(NoKey::Unreadable(_))), "{got:?}");
            assert_eq!(file(&dir).as_deref(), Some(damaged));
        }
    }
}
