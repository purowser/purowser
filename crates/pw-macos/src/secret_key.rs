//! The profile's key for sealed passwords (Storage): one Keychain item per profile, "Purowser Passwords
//! Key", named by the id in the profile's `secret-key.json`. The user's saved passwords and the agents' vault are
//! sealed with it ([`pw_core::sealed`]).
//!
//! Until Purowser is signed officially, macOS asks the user once per item after every update: with one item, once.
//! Test builds keep the key in the test profile instead (`PUROWSER_TEST_KEYS`), so tests never make or read a real
//! Keychain item.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use pw_core::sealed::{KeySource, Keyring, Lookup};

const SERVICE: &str = "Purowser Passwords Key";
/// `errSecItemNotFound`: the only Keychain answer that means "no key".
const ITEM_NOT_FOUND: i32 = -25300;

struct Keychain;

impl KeySource for Keychain {
    fn load(&self, id: &str) -> Lookup {
        lookup(
            security_framework::passwords::get_generic_password(SERVICE, id)
                .map_err(|e| (e.code(), e.to_string())),
        )
    }

    fn create(&self, id: &str, key: &[u8]) -> Result<(), String> {
        // The id is new and random: this never replaces an item.
        security_framework::passwords::set_generic_password(SERVICE, id, key)
            .map_err(|e| format!("Keychain: {e}"))
    }
}

/// A Keychain answer as a lookup: denied, cancelled or locked is never "no key".
fn lookup(answer: Result<Vec<u8>, (i32, String)>) -> Lookup {
    match answer {
        Ok(key) => Lookup::Found(key),
        Err((ITEM_NOT_FOUND, _)) => Lookup::NotFound,
        Err((_, why)) => Lookup::Unavailable(why),
    }
}

static RINGS: LazyLock<Mutex<HashMap<PathBuf, Arc<Keyring>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The keyring of the profile at `dir`: one per process, so its key is read (and macOS asks) once.
pub fn keyring(dir: &Path) -> Arc<Keyring> {
    RINGS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(dir.to_path_buf())
        .or_insert_with(|| Arc::new(Keyring::new(dir, source(dir))))
        .clone()
}

fn source(dir: &Path) -> Arc<dyn KeySource> {
    #[cfg(feature = "test-hooks")]
    if std::env::var_os("PUROWSER_TEST_KEYS").is_some() {
        return Arc::new(TestKeys {
            dir: dir.join("test-keys"),
        });
    }
    let _ = dir;
    Arc::new(Keychain)
}

/// The tests' stand-in: keys as files in the test profile.
#[cfg(feature = "test-hooks")]
struct TestKeys {
    dir: PathBuf,
}

/// Tests: the stand-in answers as a user who pressed Deny on macOS's question.
#[cfg(feature = "test-hooks")]
static DENY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tests: how often the stand-in was asked for a key (each one a question on the user's screen, with the Keychain).
#[cfg(feature = "test-hooks")]
static ASKED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(feature = "test-hooks")]
pub fn test_asked() -> usize {
    ASKED.load(std::sync::atomic::Ordering::SeqCst)
}

/// Tests: from now on the key is denied (or given again), and no keyring remembers one, as after a relaunch.
#[cfg(feature = "test-hooks")]
pub fn test_deny(on: bool) {
    DENY.store(on, std::sync::atomic::Ordering::SeqCst);
    RINGS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

#[cfg(feature = "test-hooks")]
impl KeySource for TestKeys {
    fn load(&self, id: &str) -> Lookup {
        ASKED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if DENY.load(std::sync::atomic::Ordering::SeqCst) {
            return Lookup::Unavailable("denied (test)".into());
        }
        match std::fs::read(self.dir.join(id)) {
            Ok(key) => Lookup::Found(key),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Lookup::NotFound,
            Err(e) => Lookup::Unavailable(e.to_string()),
        }
    }

    fn create(&self, id: &str, key: &[u8]) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        pw_core::session::write_file(&self.dir.join(id), key, true).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_item_not_found_means_no_key() {
        assert!(matches!(lookup(Ok(vec![1])), Lookup::Found(_)));
        assert!(matches!(
            lookup(Err((ITEM_NOT_FOUND, "not found".into()))),
            Lookup::NotFound
        ));
        // User canceled, authorization failed, interaction not allowed (a locked keychain), anything else.
        for code in [-128, -25293, -25308, -25291, -50] {
            assert!(
                matches!(lookup(Err((code, "e".into()))), Lookup::Unavailable(_)),
                "{code}"
            );
        }
    }
}
