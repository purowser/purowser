//! The built-in assistant's sign-in with a model provider.
//!
//! The browser signs in for the assistant and keeps what the provider gave: an access token, the token that renews
//! it, when the access token ends, and the account. They live in the profile's `assistant-account.json`, sealed with
//! the profile's one Keychain key ([`crate::sealed`]), so the file holds nothing readable. The assistant's page
//! never gets them: it has a stand-in, and the browser puts the access token on its requests.
//!
//! Reading and writing may wait on macOS's question for the profile's key: never on the main thread.

use std::fs;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::sealed::{Keyring, OpenError, Sealed, Store};

pub const FILE: &str = "assistant-account.json";
const VERSION: u32 = 1;
/// What the account is sealed for (the sealing binds a value to a site and a name).
const NAME: &str = "sign-in";

/// A sign-in with a provider, as the provider gave it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// The provider's id (`chatgpt`).
    pub provider: String,
    pub access: String,
    pub refresh: String,
    /// When the access token ends (ms since the epoch).
    pub expires_ms: u64,
    /// The provider's account id (not a secret: it also goes in the assistant's stand-in).
    pub account: String,
}

impl Account {
    /// Whether the access token ends within `within_ms` of `now_ms`: time to renew it.
    pub fn ends_soon(&self, now_ms: u64, within_ms: u64) -> bool {
        now_ms.saturating_add(within_ms) >= self.expires_ms
    }
}

#[derive(Serialize, Deserialize)]
struct AccountFile {
    version: u32,
    sealed: Sealed,
}

/// Why the sign-in can't be had now. Nothing was written or replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoAccount {
    /// The profile's key wasn't given now.
    Refused(String),
    /// The file is there and doesn't open: damaged, or sealed with another key. It is kept.
    Unreadable(String),
    Io(String),
}

impl std::fmt::Display for NoAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoAccount::Refused(why) => {
                write!(f, "the key for the assistant's sign-in wasn't given: {why}")
            }
            NoAccount::Unreadable(why) => write!(f, "{FILE} doesn't open: {why}"),
            NoAccount::Io(why) => write!(f, "{FILE}: {why}"),
        }
    }
}

/// The profile's sign-in, if there is one.
pub fn read(dir: &Path, ring: &Keyring) -> Result<Option<Account>, NoAccount> {
    let bytes = match fs::read(dir.join(FILE)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(NoAccount::Io(e.to_string())),
    };
    let file: AccountFile =
        serde_json::from_slice(&bytes).map_err(|e| NoAccount::Unreadable(e.to_string()))?;
    let text = ring
        .open(Store::Assistant, None, "", NAME, &file.sealed)
        .map_err(|e| match e {
            OpenError::Locked(l) => NoAccount::Refused(l.to_string()),
            OpenError::Damaged => NoAccount::Unreadable(e.to_string()),
        })?;
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|e| NoAccount::Unreadable(e.to_string()))
}

/// Keeps `account` as the profile's sign-in (in place of any other).
pub fn write(dir: &Path, ring: &Keyring, account: &Account) -> Result<(), NoAccount> {
    let sealed = ring
        .seal(
            Store::Assistant,
            None,
            "",
            NAME,
            &serde_json::to_string(account).expect("serializes"),
        )
        .map_err(|l| NoAccount::Refused(l.to_string()))?;
    let file = AccountFile {
        version: VERSION,
        sealed,
    };
    crate::session::write_file(
        &dir.join(FILE),
        &serde_json::to_vec_pretty(&file).expect("serializes"),
        true,
    )
    .map_err(|e| NoAccount::Io(e.to_string()))
}

/// The keys the user gave for providers that take one (OpenRouter), by provider: kept apart from the sign-in, in
/// `assistant-keys.json`, sealed the same way.
pub const KEYS_FILE: &str = "assistant-keys.json";
const KEYS_NAME: &str = "keys";

/// The providers' keys the profile keeps (none: empty).
pub fn read_keys(
    dir: &Path,
    ring: &Keyring,
) -> Result<std::collections::BTreeMap<String, String>, NoAccount> {
    let bytes = match fs::read(dir.join(KEYS_FILE)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(e) => return Err(NoAccount::Io(e.to_string())),
    };
    let file: AccountFile =
        serde_json::from_slice(&bytes).map_err(|e| NoAccount::Unreadable(e.to_string()))?;
    let text = ring
        .open(Store::AssistantKeys, None, "", KEYS_NAME, &file.sealed)
        .map_err(|e| match e {
            OpenError::Locked(l) => NoAccount::Refused(l.to_string()),
            OpenError::Damaged => NoAccount::Unreadable(e.to_string()),
        })?;
    serde_json::from_str(&text).map_err(|e| NoAccount::Unreadable(e.to_string()))
}

/// Keeps `keys` (in place of what was kept; none: the file goes).
pub fn write_keys(
    dir: &Path,
    ring: &Keyring,
    keys: &std::collections::BTreeMap<String, String>,
) -> Result<(), NoAccount> {
    if keys.is_empty() {
        return match fs::remove_file(dir.join(KEYS_FILE)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(NoAccount::Io(e.to_string())),
        };
    }
    let sealed = ring
        .seal(
            Store::AssistantKeys,
            None,
            "",
            KEYS_NAME,
            &serde_json::to_string(keys).expect("serializes"),
        )
        .map_err(|l| NoAccount::Refused(l.to_string()))?;
    let file = AccountFile {
        version: VERSION,
        sealed,
    };
    crate::session::write_file(
        &dir.join(KEYS_FILE),
        &serde_json::to_vec_pretty(&file).expect("serializes"),
        true,
    )
    .map_err(|e| NoAccount::Io(e.to_string()))
}

/// Signs out: the profile's sign-in is forgotten.
pub fn remove(dir: &Path) -> Result<(), NoAccount> {
    match fs::remove_file(dir.join(FILE)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(NoAccount::Io(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sealed::{KeySource, Lookup};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Memory(Mutex<HashMap<String, Vec<u8>>>);

    impl KeySource for Memory {
        fn load(&self, id: &str) -> Lookup {
            match self.0.lock().unwrap().get(id) {
                Some(k) => Lookup::Found(k.clone()),
                None => Lookup::NotFound,
            }
        }

        fn create(&self, id: &str, key: &[u8]) -> Result<(), String> {
            self.0.lock().unwrap().insert(id.to_string(), key.to_vec());
            Ok(())
        }
    }

    fn test_ring(dir: &Path) -> Keyring {
        Keyring::new(dir, Arc::new(Memory::default()))
    }

    fn account() -> Account {
        Account {
            provider: "chatgpt".into(),
            access: "ACCESS-CANARY-1".into(),
            refresh: "REFRESH-CANARY-1".into(),
            expires_ms: 5_000,
            account: "acct-1".into(),
        }
    }

    #[test]
    fn kept_sealed_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let ring = test_ring(dir.path());
        assert_eq!(read(dir.path(), &ring), Ok(None), "none yet");
        write(dir.path(), &ring, &account()).unwrap();
        let on_disk = fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(
            !on_disk.contains("CANARY") && !on_disk.contains("acct-1"),
            "nothing readable in the file: {on_disk}"
        );
        assert_eq!(read(dir.path(), &ring), Ok(Some(account())));
        remove(dir.path()).unwrap();
        assert_eq!(read(dir.path(), &ring), Ok(None), "signed out");
        remove(dir.path()).unwrap();
    }

    #[test]
    fn keys_kept_sealed() {
        let dir = tempfile::tempdir().unwrap();
        let ring = test_ring(dir.path());
        assert!(read_keys(dir.path(), &ring).unwrap().is_empty());
        let mut keys = std::collections::BTreeMap::new();
        keys.insert("openrouter".to_string(), "KEY-CANARY-9".to_string());
        write_keys(dir.path(), &ring, &keys).unwrap();
        let on_disk = fs::read_to_string(dir.path().join(KEYS_FILE)).unwrap();
        assert!(!on_disk.contains("CANARY"), "{on_disk}");
        assert_eq!(read_keys(dir.path(), &ring).unwrap(), keys);
        write_keys(dir.path(), &ring, &Default::default()).unwrap();
        assert!(!dir.path().join(KEYS_FILE).exists());
    }

    #[test]
    fn ends_soon_counts_from_now() {
        let a = account();
        assert!(!a.ends_soon(1_000, 3_000));
        assert!(a.ends_soon(2_000, 3_000));
        assert!(a.ends_soon(9_000, 0));
    }
}
