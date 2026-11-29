//! Values sealed with the profile's key (Storage): the user's saved passwords and the agents' vault (D-41).
//!
//! - **One key per profile.** It is 32 random bytes, kept by a [`KeySource`] (the macOS Keychain) and named by a random
//!   id. The profile's `secret-key.json` holds that id and a check value derived from the key, never the key.
//! - **Sealing.** A value is sealed with AES-256-GCM under its store's subkey (HKDF-SHA256 of the key), with a fresh
//!   random nonce. The associated data binds it to the key id, its store, its owner (in the vault: an agent, or none
//!   for the shared vault), its site and its username.
//! - **Only [`Lookup::NotFound`] means "no key".** Every other state locks ([`Locked`]): nothing is made or rewritten.
//!   A key is made at the first seal, and only when the profile has no key file and nothing sealed.
//! - **Two processes.** The app and a host that shares the user's passwords both write these files: [`rewrite`] reads a
//!   file again under its lock before changing it.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use ring::rand::{SecureRandom, SystemRandom};
use ring::{aead, hkdf, hmac};
use serde::{Deserialize, Serialize};

/// The profile's key file: the key's id and check value, never the key.
pub const KEY_FILE: &str = "secret-key.json";
/// The agents' vault's records (D-41), next to `passwords.json`.
pub const VAULT_FILE: &str = "credentials.json";
const KEY_FILE_VERSION: u32 = 1;
const KEY_LEN: usize = 32;
const SALT: &[u8] = b"purowser sealed v1";
const CHECK: &[u8] = b"purowser key check v1";

/// A sealed value, as its record stores it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sealed {
    pub nonce: String,
    pub data: String,
}

impl fmt::Debug for Sealed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Sealed(..)")
    }
}

/// The store a value belongs to: each has its own subkey, and a value sealed for one doesn't open in the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    /// The user's saved passwords.
    Passwords,
    /// The agents' vault (D-41).
    Vault,
    /// The key the engine wraps sites' stored `CryptoKey`s with.
    WebKeys,
    /// The built-in assistant's sign-in with a model provider.
    Assistant,
    /// The keys the user gave the assistant's providers.
    AssistantKeys,
}

impl Store {
    const ALL: [Store; 5] = [
        Store::Passwords,
        Store::Vault,
        Store::WebKeys,
        Store::Assistant,
        Store::AssistantKeys,
    ];

    fn name(self) -> &'static str {
        match self {
            Store::Passwords => "passwords",
            Store::Vault => "vault",
            Store::WebKeys => "web keys",
            Store::Assistant => "assistant",
            Store::AssistantKeys => "assistant keys",
        }
    }

    fn file(self) -> &'static str {
        match self {
            Store::Passwords => crate::passwords::FILE,
            Store::Vault => VAULT_FILE,
            Store::WebKeys => crate::web_keys::FILE,
            Store::Assistant => crate::assistant_account::FILE,
            Store::AssistantKeys => crate::assistant_account::KEYS_FILE,
        }
    }
}

/// What a key source says about a key.
#[derive(Debug)]
pub enum Lookup {
    Found(Vec<u8>),
    /// The source has no key by that id. This is the only answer that means "no key".
    NotFound,
    /// Anything else: denied, cancelled, a locked keychain, an error. Nothing can be said about the key.
    Unavailable(String),
}

/// Where the key lives: the Keychain, or a stand-in in tests.
pub trait KeySource: Send + Sync {
    fn load(&self, id: &str) -> Lookup;
    /// Keeps a new key under a new id.
    fn create(&self, id: &str, key: &[u8]) -> Result<(), String>;
}

/// Why sealed values can't be opened or made now. Nothing was made or rewritten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Locked {
    /// The source didn't give the key now (denied, cancelled, locked). Nothing asks again by itself: the user's next
    /// own use does (`Keyring::ask_again`).
    Unavailable(String),
    /// The key file names a key the source doesn't have.
    KeyMissing,
    /// The source's key isn't the one the key file was made for.
    WrongKey,
    /// Sealed records exist, but the key file is missing or damaged.
    KeyFileMissing,
    /// Making a key failed.
    Create(String),
}

impl fmt::Display for Locked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Locked::Unavailable(why) => write!(
                f,
                "the saved passwords are locked: macOS didn't give Purowser their key ({why}); it asks again when you \
                 fill, save or show a saved password"
            ),
            Locked::KeyMissing => {
                f.write_str("the saved passwords are locked: their key is no longer in the Keychain")
            }
            Locked::WrongKey => f.write_str(
                "the saved passwords are locked: the Keychain holds another key than the one they were sealed with",
            ),
            Locked::KeyFileMissing => {
                write!(f, "the saved passwords are locked: {KEY_FILE} is missing or damaged")
            }
            Locked::Create(why) => write!(f, "couldn't make a key for saved passwords: {why}"),
        }
    }
}

/// Why a sealed value didn't open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    Locked(Locked),
    /// The record doesn't open with the key: it was changed, moved to another site or store, or damaged. It is kept.
    Damaged,
}

impl From<Locked> for OpenError {
    fn from(l: Locked) -> Self {
        OpenError::Locked(l)
    }
}

impl fmt::Display for OpenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpenError::Locked(l) => l.fmt(f),
            OpenError::Damaged => {
                f.write_str("the saved password doesn't open: its record is damaged")
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
struct KeyFile {
    version: u32,
    id: String,
    check: String,
}

#[derive(Clone)]
struct Key {
    id: String,
    bytes: Vec<u8>,
}

/// A profile's key: read the first time it is needed, then kept for the process.
pub struct Keyring {
    dir: PathBuf,
    source: Arc<dyn KeySource>,
    key: Mutex<Option<Key>>,
    /// The source refused the key (the user's Deny on macOS's question, a locked keychain): why. Kept, so that
    /// nothing asks again by itself: a page with a sign-in form is enough to need the key, and every such need put
    /// the question up again. `ask_again` clears it.
    refused: Mutex<Option<String>>,
}

impl Keyring {
    /// The keyring of the profile at `dir`. Nothing is read or made until a value is sealed or opened.
    pub fn new(dir: &Path, source: Arc<dyn KeySource>) -> Self {
        Self {
            dir: dir.to_path_buf(),
            source,
            key: Mutex::new(None),
            refused: Mutex::new(None),
        }
    }

    /// The user asked for something that needs the key (to fill, save or show a password): the source is asked
    /// again, whatever it answered before.
    pub fn ask_again(&self) {
        *self.refused.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Seals `value` of `username` on `site` in `store`, for `owner` (an agent in the vault; `None` for the shared vault
    /// and the user's passwords). Makes the profile's key when it has none and nothing is sealed.
    pub fn seal(
        &self,
        store: Store,
        owner: Option<&str>,
        site: &str,
        username: &str,
        value: &str,
    ) -> Result<Sealed, Locked> {
        let key = self.key_or_make()?;
        let mut nonce = [0u8; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| Locked::Create("no random numbers".into()))?;
        let mut data = value.as_bytes().to_vec();
        subkey(&key, store)
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(aad(&key.id, store, owner, site, username)),
                &mut data,
            )
            .map_err(|_| Locked::Create("sealing failed".into()))?;
        Ok(Sealed {
            nonce: B64.encode(nonce),
            data: B64.encode(data),
        })
    }

    /// Opens a value sealed for `username` on `site` in `store`, for `owner`.
    pub fn open(
        &self,
        store: Store,
        owner: Option<&str>,
        site: &str,
        username: &str,
        sealed: &Sealed,
    ) -> Result<String, OpenError> {
        let key = self.key()?.ok_or(Locked::KeyFileMissing)?;
        let nonce: [u8; 12] = B64
            .decode(&sealed.nonce)
            .ok()
            .and_then(|n| n.try_into().ok())
            .ok_or(OpenError::Damaged)?;
        let mut data = B64.decode(&sealed.data).map_err(|_| OpenError::Damaged)?;
        let plain = subkey(&key, store)
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(aad(&key.id, store, owner, site, username)),
                &mut data,
            )
            .map_err(|_| OpenError::Damaged)?;
        String::from_utf8(plain.to_vec()).map_err(|_| OpenError::Damaged)
    }

    /// The key, when the profile has one; `None` when it has none and nothing is sealed. Held while the source answers,
    /// so two callers never ask the user twice.
    fn key(&self) -> Result<Option<Key>, Locked> {
        let mut cached = self.key.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(k) = cached.as_ref() {
            return Ok(Some(k.clone()));
        }
        if let Some(why) = self
            .refused
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Err(Locked::Unavailable(why));
        }
        let bytes = match fs::read(self.dir.join(KEY_FILE)) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return if any_sealed(&self.dir) {
                    Err(Locked::KeyFileMissing)
                } else {
                    Ok(None)
                };
            }
            Err(e) => return Err(Locked::Unavailable(e.to_string())),
        };
        let file: KeyFile = serde_json::from_slice(&bytes).map_err(|_| Locked::KeyFileMissing)?;
        let check = B64
            .decode(&file.check)
            .map_err(|_| Locked::KeyFileMissing)?;
        let bytes = match self.source.load(&file.id) {
            Lookup::Found(b) => b,
            Lookup::NotFound => return Err(Locked::KeyMissing),
            Lookup::Unavailable(why) => {
                *self.refused.lock().unwrap_or_else(|e| e.into_inner()) = Some(why.clone());
                return Err(Locked::Unavailable(why));
            }
        };
        if bytes.len() != KEY_LEN
            || hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256, &bytes), CHECK, &check).is_err()
        {
            return Err(Locked::WrongKey);
        }
        let key = Key { id: file.id, bytes };
        *cached = Some(key.clone());
        Ok(Some(key))
    }

    /// The key, made first when the profile has none (under the key file's lock: two processes never both make one).
    fn key_or_make(&self) -> Result<Key, Locked> {
        if let Some(k) = self.key.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            return Ok(k.clone());
        }
        with_lock(&self.dir.join(KEY_FILE), || {
            if let Some(k) = self.key()? {
                return Ok(k);
            }
            let rng = SystemRandom::new();
            let mut bytes = vec![0u8; KEY_LEN];
            let mut id = [0u8; 16];
            rng.fill(&mut bytes)
                .and_then(|()| rng.fill(&mut id))
                .map_err(|_| Locked::Create("no random numbers".into()))?;
            let id: String = id.iter().map(|b| format!("{b:02x}")).collect();
            // The key first, then the file that names it. A crash between leaves a key no file names: harmless.
            self.source.create(&id, &bytes).map_err(Locked::Create)?;
            let check = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, &bytes), CHECK);
            let file = KeyFile {
                version: KEY_FILE_VERSION,
                id: id.clone(),
                check: B64.encode(check.as_ref()),
            };
            crate::session::write_file(
                &self.dir.join(KEY_FILE),
                &serde_json::to_vec_pretty(&file).expect("serializes"),
                true,
            )
            .map_err(|e| Locked::Create(e.to_string()))?;
            let key = Key { id, bytes };
            *self.key.lock().unwrap_or_else(|e| e.into_inner()) = Some(key.clone());
            Ok(key)
        })
        .map_err(|e| Locked::Unavailable(format!("the key file's lock: {e}")))?
    }
}

fn subkey(key: &Key, store: Store) -> aead::LessSafeKey {
    let prk = hkdf::Salt::new(hkdf::HKDF_SHA256, SALT).extract(&key.bytes);
    let info = [store.name().as_bytes()];
    let okm = prk
        .expand(&info, &aead::AES_256_GCM)
        .expect("AES-256-GCM's key length is valid for HKDF-SHA256");
    aead::LessSafeKey::new(aead::UnboundKey::from(okm))
}

/// What a sealed value is bound to: the key, the store, the owner, the site and the username. No owner is JSON's
/// `null`, apart from every name.
fn aad(id: &str, store: Store, owner: Option<&str>, site: &str, username: &str) -> Vec<u8> {
    serde_json::to_vec(&(
        "purowser sealed v1",
        id,
        store.name(),
        owner,
        site,
        username,
    ))
    .expect("serializes")
}

/// Whether the profile holds any sealed value. A store file that doesn't parse counts as holding one: a key is never
/// made over records that might need the old one.
fn any_sealed(dir: &Path) -> bool {
    fn has(v: &serde_json::Value) -> bool {
        match v {
            serde_json::Value::Object(m) => m
                .iter()
                .any(|(k, v)| (k == "sealed" && !v.is_null()) || has(v)),
            serde_json::Value::Array(a) => a.iter().any(has),
            _ => false,
        }
    }
    Store::ALL
        .iter()
        .any(|s| match fs::read(dir.join(s.file())) {
            Ok(b) => serde_json::from_slice::<serde_json::Value>(&b).map_or(true, |v| has(&v)),
            Err(e) => e.kind() != io::ErrorKind::NotFound,
        })
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    s.into()
}

/// Runs `f` holding an exclusive lock on `<path>.lock`, across processes and threads.
pub fn with_lock<R>(path: &Path, f: impl FnOnce() -> R) -> io::Result<R> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(with_suffix(path, ".lock"))?;
    file.lock()?;
    let r = f();
    // Closing the file releases the lock.
    drop(file);
    Ok(r)
}

/// Rewrites `path` under its lock. `change` gets what the file holds now (`None` when there is no file) and returns
/// the new contents, or `None` to leave it as it is. The previous contents stay in `<path>.bak`; the new ones replace
/// the file atomically (fsynced, readable only by the user).
pub fn rewrite(
    path: &Path,
    change: impl FnOnce(Option<&[u8]>) -> Result<Option<Vec<u8>>, String>,
) -> Result<(), String> {
    with_lock(path, || {
        let now = match fs::read(path) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        let Some(next) = change(now.as_deref())? else {
            return Ok(());
        };
        if now.is_some() {
            fs::copy(path, with_suffix(path, ".bak")).map_err(|e| e.to_string())?;
        }
        crate::session::write_file(path, &next, true).map_err(|e| e.to_string())
    })
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    /// A key source in memory; `deny` answers as a user who pressed Deny.
    #[derive(Default)]
    struct Memory {
        keys: Mutex<HashMap<String, Vec<u8>>>,
        deny: AtomicBool,
        made: AtomicUsize,
        /// How often the key was asked for (each one a question to the user, on macOS).
        asked: AtomicUsize,
    }

    impl KeySource for Memory {
        fn load(&self, id: &str) -> Lookup {
            self.asked.fetch_add(1, Ordering::SeqCst);
            if self.deny.load(Ordering::SeqCst) {
                return Lookup::Unavailable("denied".into());
            }
            match self.keys.lock().unwrap().get(id) {
                Some(k) => Lookup::Found(k.clone()),
                None => Lookup::NotFound,
            }
        }

        fn create(&self, id: &str, key: &[u8]) -> Result<(), String> {
            self.made.fetch_add(1, Ordering::SeqCst);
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

    /// A process's keyring: a fresh one has no key in memory.
    fn ring(dir: &tempfile::TempDir, source: &Arc<Memory>) -> Keyring {
        Keyring::new(dir.path(), source.clone())
    }

    /// Seals a password and stores it as the passwords file would.
    fn save(dir: &tempfile::TempDir, source: &Arc<Memory>) -> Sealed {
        let s = ring(dir, source)
            .seal(Store::Passwords, None, "a.test", "ann", "PW_one")
            .unwrap();
        let file = serde_json::json!({ "version": 2, "saved": [{ "site": "a.test", "username": "ann", "sealed": s }] });
        fs::write(dir.path().join(crate::passwords::FILE), file.to_string()).unwrap();
        s
    }

    fn key_file(dir: &tempfile::TempDir) -> Option<Vec<u8>> {
        fs::read(dir.path().join(KEY_FILE)).ok()
    }

    #[test]
    fn a_value_opens_in_another_process_and_the_key_file_holds_no_key() {
        let (dir, source) = setup();
        assert!(
            key_file(&dir).is_none(),
            "nothing is made before the first seal"
        );
        let s = save(&dir, &source);
        assert_eq!(
            ring(&dir, &source).open(Store::Passwords, None, "a.test", "ann", &s),
            Ok("PW_one".into())
        );
        assert_eq!(source.made.load(Ordering::SeqCst), 1);
        let key = source.keys.lock().unwrap().values().next().unwrap().clone();
        let text = String::from_utf8(key_file(&dir).unwrap()).unwrap();
        assert!(!text.contains(&B64.encode(&key)));
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        assert!(!text.contains(&hex));
    }

    #[test]
    fn a_value_is_bound_to_its_store_site_and_username() {
        let (dir, source) = setup();
        let r = ring(&dir, &source);
        let s = r
            .seal(Store::Passwords, None, "a.test", "ann", "PW_one")
            .unwrap();
        assert_eq!(
            r.open(Store::Passwords, None, "b.test", "ann", &s),
            Err(OpenError::Damaged)
        );
        assert_eq!(
            r.open(Store::Passwords, None, "a.test", "bob", &s),
            Err(OpenError::Damaged)
        );
        assert_eq!(
            r.open(Store::Vault, None, "a.test", "ann", &s),
            Err(OpenError::Damaged)
        );
        let mut bad = s.clone();
        bad.data = B64.encode(b"not what was sealed, not at all");
        assert_eq!(
            r.open(Store::Passwords, None, "a.test", "ann", &bad),
            Err(OpenError::Damaged)
        );
        assert_eq!(
            r.open(Store::Passwords, None, "a.test", "ann", &s),
            Ok("PW_one".into())
        );
    }

    #[test]
    fn a_vault_value_is_bound_to_its_owner() {
        let (dir, source) = setup();
        let r = ring(&dir, &source);
        let s = r
            .seal(Store::Vault, Some("claude"), "a.test", "ann", "PW_one")
            .unwrap();
        assert_eq!(
            r.open(Store::Vault, Some("codex"), "a.test", "ann", &s),
            Err(OpenError::Damaged),
            "moved to another agent"
        );
        assert_eq!(
            r.open(Store::Vault, None, "a.test", "ann", &s),
            Err(OpenError::Damaged),
            "moved to the shared vault"
        );
        let shared = r
            .seal(Store::Vault, None, "a.test", "ann", "PW_two")
            .unwrap();
        assert_eq!(
            r.open(Store::Vault, Some("claude"), "a.test", "ann", &shared),
            Err(OpenError::Damaged),
            "taken from the shared vault"
        );
        assert_eq!(
            r.open(Store::Vault, Some("claude"), "a.test", "ann", &s),
            Ok("PW_one".into())
        );
    }

    #[test]
    fn every_seal_has_a_fresh_nonce() {
        let (dir, source) = setup();
        let r = ring(&dir, &source);
        let a = r
            .seal(Store::Passwords, None, "a.test", "ann", "PW_one")
            .unwrap();
        let b = r
            .seal(Store::Passwords, None, "a.test", "ann", "PW_one")
            .unwrap();
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.data, b.data);
    }

    #[test]
    fn sealed_records_without_the_key_file_lock_and_nothing_is_made() {
        let (dir, source) = setup();
        let s = save(&dir, &source);
        fs::remove_file(dir.path().join(KEY_FILE)).unwrap();
        let r = ring(&dir, &source);
        assert_eq!(
            r.seal(Store::Vault, None, "b.test", "bob", "PW_two"),
            Err(Locked::KeyFileMissing)
        );
        assert_eq!(
            r.open(Store::Passwords, None, "a.test", "ann", &s),
            Err(OpenError::Locked(Locked::KeyFileMissing))
        );
        assert_eq!(source.made.load(Ordering::SeqCst), 1, "no second key");
        assert!(key_file(&dir).is_none());
    }

    #[test]
    fn a_damaged_store_file_counts_as_sealed() {
        let (dir, source) = setup();
        fs::write(dir.path().join(VAULT_FILE), b"{ damaged").unwrap();
        assert_eq!(
            ring(&dir, &source).seal(Store::Passwords, None, "a.test", "ann", "PW_one"),
            Err(Locked::KeyFileMissing)
        );
        assert_eq!(source.made.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_key_gone_from_the_source_locks_and_keeps_the_key_file() {
        let (dir, source) = setup();
        let s = save(&dir, &source);
        let before = key_file(&dir);
        source.keys.lock().unwrap().clear();
        let r = ring(&dir, &source);
        assert_eq!(
            r.open(Store::Passwords, None, "a.test", "ann", &s),
            Err(OpenError::Locked(Locked::KeyMissing))
        );
        assert_eq!(
            r.seal(Store::Passwords, None, "a.test", "ann", "PW_new"),
            Err(Locked::KeyMissing)
        );
        assert_eq!(key_file(&dir), before);
        assert_eq!(source.made.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_denied_key_locks_for_now_only() {
        let (dir, source) = setup();
        let s = save(&dir, &source);
        source.deny.store(true, Ordering::SeqCst);
        let r = ring(&dir, &source);
        assert_eq!(
            r.open(Store::Passwords, None, "a.test", "ann", &s),
            Err(OpenError::Locked(Locked::Unavailable("denied".into())))
        );
        assert_eq!(
            r.seal(Store::Passwords, None, "a.test", "bob", "PW_two"),
            Err(Locked::Unavailable("denied".into()))
        );
        assert_eq!(
            source.made.load(Ordering::SeqCst),
            1,
            "a denial is never taken for no key"
        );
        // Refused once, the source isn't asked again by itself: each ask is a question on the user's screen.
        assert_eq!(source.asked.load(Ordering::SeqCst), 1, "asked once");
        source.deny.store(false, Ordering::SeqCst);
        assert_eq!(
            r.open(Store::Passwords, None, "a.test", "ann", &s),
            Err(OpenError::Locked(Locked::Unavailable("denied".into()))),
            "still locked: nothing asked again"
        );
        assert_eq!(source.asked.load(Ordering::SeqCst), 1);
        // The user's own use asks again.
        r.ask_again();
        assert_eq!(
            r.open(Store::Passwords, None, "a.test", "ann", &s),
            Ok("PW_one".into()),
            "the user's next use asks again"
        );
        assert_eq!(source.asked.load(Ordering::SeqCst), 2);
        // Another process (a relaunch) starts without the refusal.
        source.deny.store(true, Ordering::SeqCst);
        let again = ring(&dir, &source);
        assert!(
            again
                .open(Store::Passwords, None, "a.test", "ann", &s)
                .is_err()
        );
        assert_eq!(source.asked.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn another_key_locks() {
        let (dir, source) = setup();
        let s = save(&dir, &source);
        for k in source.keys.lock().unwrap().values_mut() {
            *k = vec![7u8; KEY_LEN];
        }
        assert_eq!(
            ring(&dir, &source).open(Store::Passwords, None, "a.test", "ann", &s),
            Err(OpenError::Locked(Locked::WrongKey))
        );
    }

    #[test]
    fn a_damaged_key_file_locks_and_stays() {
        let (dir, source) = setup();
        save(&dir, &source);
        fs::write(dir.path().join(KEY_FILE), b"garbage").unwrap();
        assert_eq!(
            ring(&dir, &source).seal(Store::Passwords, None, "a.test", "bob", "PW_two"),
            Err(Locked::KeyFileMissing)
        );
        assert_eq!(key_file(&dir).as_deref(), Some(&b"garbage"[..]));
    }

    #[test]
    fn a_key_no_file_names_is_harmless() {
        // A crash between keeping the key and writing the key file.
        let (dir, source) = setup();
        source
            .keys
            .lock()
            .unwrap()
            .insert("0123".into(), vec![1u8; KEY_LEN]);
        let s = ring(&dir, &source)
            .seal(Store::Passwords, None, "a.test", "ann", "PW_one")
            .unwrap();
        assert_eq!(
            ring(&dir, &source).open(Store::Passwords, None, "a.test", "ann", &s),
            Ok("PW_one".into())
        );
    }

    #[test]
    fn one_key_however_many_callers() {
        let (dir, source) = setup();
        let sealed: Vec<Sealed> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|i| {
                    let (dir, source) = (&dir, &source);
                    scope.spawn(move || {
                        ring(dir, source)
                            .seal(Store::Vault, None, "a.test", &format!("u{i}"), "PW_x")
                            .unwrap()
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert_eq!(source.made.load(Ordering::SeqCst), 1);
        let r = ring(&dir, &source);
        for (i, s) in sealed.iter().enumerate() {
            assert_eq!(
                r.open(Store::Vault, None, "a.test", &format!("u{i}"), s),
                Ok("PW_x".into())
            );
        }
    }

    #[test]
    fn rewrite_keeps_the_previous_copy_and_leaves_the_file_on_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.json");
        rewrite(&path, |now| {
            assert!(now.is_none());
            Ok(Some(b"one".to_vec()))
        })
        .unwrap();
        rewrite(&path, |now| {
            assert_eq!(now, Some(&b"one"[..]));
            Ok(Some(b"two".to_vec()))
        })
        .unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(fs::read(dir.path().join("f.json.bak")).unwrap(), b"one");
        assert!(rewrite(&path, |_| Err("damaged".into())).is_err());
        rewrite(&path, |_| Ok(None)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
    }
}
