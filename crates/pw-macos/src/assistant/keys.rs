//! The keys the user gave Paw's providers that take one (OpenAI, Anthropic, Google, OpenRouter). Asked for in the
//! browser's own bar (never in the panel's page), kept sealed in the profile
//! (`pw_core::assistant_account::write_keys`), put on requests by the browser: the page has a stand-in and the model
//! never sees a key.
//!
//! Main thread only, but for the file and Keychain work, which runs off it.

use std::cell::RefCell;
use std::collections::BTreeMap;

thread_local! {
    /// What the profile keeps, once read (`None`: not read yet).
    static KEYS: RefCell<Option<BTreeMap<String, String>>> = const { RefCell::new(None) };
}

/// The key for `provider`, as far as the keys were read.
pub fn get(provider: &str) -> Option<String> {
    KEYS.with(|k| k.borrow().as_ref().and_then(|k| k.get(provider).cloned()))
}

/// Reads the profile's keys if they weren't yet (off the main thread), then calls `then` on the main thread.
pub fn load(then: impl FnOnce() + 'static) {
    if KEYS.with(|k| k.borrow().is_some()) {
        return then();
    }
    let Some(profile) = crate::passwords::profile() else {
        KEYS.with(|k| *k.borrow_mut() = Some(BTreeMap::new()));
        return then();
    };
    crate::passwords::off_main(
        true,
        move || {
            pw_core::assistant_account::read_keys(&profile, &crate::secret_key::keyring(&profile))
        },
        move |read| {
            let keys = read.unwrap_or_else(|e| {
                eprintln!("purowser: {e}");
                BTreeMap::new()
            });
            KEYS.with(|k| {
                let mut k = k.borrow_mut();
                // A key given while the file was read is the newer one.
                let mut all = keys;
                if let Some(now) = k.take() {
                    all.extend(now);
                }
                *k = Some(all);
            });
            then();
        },
    );
}

/// Keeps `key` for `provider` (`None`: forgets it): in memory at once, sealed in the profile off the main thread.
pub fn set(provider: &str, key: Option<String>) {
    let all = KEYS.with(|k| {
        let mut k = k.borrow_mut();
        let all = k.get_or_insert_with(BTreeMap::new);
        match key {
            Some(key) => {
                all.insert(provider.to_string(), key);
            }
            None => {
                all.remove(provider);
            }
        }
        all.clone()
    });
    if let Some(profile) = crate::passwords::profile() {
        crate::passwords::off_main(
            true,
            move || {
                pw_core::assistant_account::write_keys(
                    &profile,
                    &crate::secret_key::keyring(&profile),
                    &all,
                )
            },
            |written| {
                if let Err(e) = written {
                    eprintln!("purowser: {e}");
                }
            },
        );
    }
}
