//! The key WebKit wraps sites' stored `CryptoKey`s with, from the profile.
//!
//! WebKit asks its navigation delegate for the key (`PageDelegate`); the answer comes from here. The key is the
//! profile's (`pw_core::web_keys`), sealed with its one Keychain key, read off the main thread the first time a page
//! needs it and kept for the process. A profile that has none takes over WebKit's own Keychain item once, in the
//! user's own browser; a browser nobody watches never reads that item's value, and makes a new key only where
//! there is no such item.
//!
//! No key now (refused, unreadable) is remembered for the launch: the page's store or read of a `CryptoKey` fails, as
//! it does when macOS's question about WebKit's item is refused, and nothing asks again by itself.

use std::path::Path;
use std::sync::Mutex;

use pw_core::web_keys::Legacy;

/// The key, once read.
static KEY: Mutex<Option<Vec<u8>>> = Mutex::new(None);
/// Why there is none for this launch.
static REFUSED: Mutex<Option<String>> = Mutex::new(None);
/// One lookup at a time: two pages needing the key at once ask the user once.
static LOOKUP: Mutex<()> = Mutex::new(());

fn cached() -> Option<Vec<u8>> {
    KEY.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn refused() -> bool {
    REFUSED.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// Runs `then` on the main thread with the profile's key, or `None` when there is none now. Called on the main
/// thread; reading the key (macOS may ask the user first) happens off it.
pub fn key_then(then: impl FnOnce(Option<Vec<u8>>) + 'static) {
    if let Some(key) = cached() {
        return then(Some(key));
    }
    let profile = crate::passwords::profile().filter(|_| !refused());
    let Some(profile) = profile else {
        return then(None);
    };
    crate::passwords::off_main(false, move || lookup(&profile), then);
}

fn lookup(profile: &Path) -> Option<Vec<u8>> {
    let _one = LOOKUP.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(key) = cached() {
        return Some(key);
    }
    if refused() {
        return None;
    }
    match pw_core::web_keys::key(profile, &crate::secret_key::keyring(profile), legacy) {
        Ok(key) => {
            *KEY.lock().unwrap_or_else(|e| e.into_inner()) = Some(key.clone());
            Some(key)
        }
        Err(e) => {
            // In the profile's log too: a site that keeps keys (an encrypted chat) fails to store them all launch,
            // and that is where it shows.
            crate::log::log(format!("web crypto key: none this launch: {e}"));
            *REFUSED.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.to_string());
            None
        }
    }
}

/// WebKit's own key for this app, for a profile that has none yet: its Keychain item, read once, in the user's own
/// browser. A new key is made only where there is no such item: a profile whose sites stored keys under WebKit's
/// would lose them to a new one.
/// - A headless host or a background run has nobody to answer macOS's question, so it only looks whether the item
///   is there (its attributes: no question). There: no key for this launch and none made, and the user's own
///   browser takes the item over at its next launch.
/// - Tests never look at the real Keychain: their profiles start with a new key.
fn legacy() -> Legacy {
    if cfg!(feature = "test-hooks") && std::env::var_os("PUROWSER_TEST_KEYS").is_some() {
        return Legacy::NotFound;
    }
    let Some(bundle) = objc2_foundation::NSBundle::mainBundle().bundleIdentifier() else {
        return Legacy::NotFound;
    };
    use security_framework::item::{ItemClass, ItemSearchOptions, SearchResult};
    /// `errSecItemNotFound`.
    const ITEM_NOT_FOUND: i32 = -25300;
    let account = format!("com.apple.WebKit.WebCrypto.master+{bundle}");
    let read = !crate::unseen::on();
    let found = ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .account(&account)
        .load_data(read)
        .load_attributes(!read)
        .limit(1)
        .search();
    match found {
        Err(e) if e.code() == ITEM_NOT_FOUND => Legacy::NotFound,
        Err(e) => Legacy::Unavailable(e.to_string()),
        Ok(results) if results.is_empty() => Legacy::NotFound,
        Ok(_) if !read => Legacy::Unavailable(
            "the engine's old key is taken over by the browser's own window, at its next launch"
                .into(),
        ),
        // There, and its value didn't come: never a reason for a new key.
        Ok(results) => results
            .into_iter()
            .find_map(|r| match r {
                SearchResult::Data(data) => Some(data),
                _ => None,
            })
            .map_or_else(
                || Legacy::Unavailable("the engine's old key gave no value".into()),
                Legacy::Found,
            ),
    }
}
