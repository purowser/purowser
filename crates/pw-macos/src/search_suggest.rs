//! Search suggestions: what Google would complete the address field's text to, shown under the history
//! matches. On by default, as in other browsers; Purowser → Show Search Suggestions turns them off. Only text the user
//! types is sent, and only in a window someone looks at: never for agents, never in background mode, never an address
//! (a URL, a host, a local path).
//!
//! Fast: the connection opens when the field gets focus, each keystroke asks at once (a new request cancels the one
//! before), answers are kept for the run, and the answer for a shorter text shows at once, filtered, while the request
//! for the longer one runs.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::NSMenuItem;
use objc2_foundation::{
    NSData, NSError, NSString, NSURL, NSURLResponse, NSURLSession, NSURLSessionDataTask,
};

/// Present in the profile when the user turned suggestions off.
const OFF_FILE: &str = "search-suggestions-off";
const ENDPOINT: &str =
    "https://suggestqueries.google.com/complete/search?client=firefox&ie=utf-8&oe=utf-8&q=";
/// Suggestions shown at most.
pub const MAX: usize = 5;
/// Answers kept before the cache starts over.
const CACHE_LIMIT: usize = 500;

static OFF: AtomicBool = AtomicBool::new(false);

type Arrived = Box<dyn Fn(&str, &[String])>;

thread_local! {
    /// Answers by lowercased text.
    static CACHE: RefCell<HashMap<String, Vec<String>>> = RefCell::new(HashMap::new());
    static TASK: RefCell<Option<Retained<NSURLSessionDataTask>>> = const { RefCell::new(None) };
    /// Who gets the next answer (the field being typed in).
    static ARRIVED: RefCell<Option<Arrived>> = const { RefCell::new(None) };
    static MENU_ITEM: RefCell<Option<Retained<NSMenuItem>>> = const { RefCell::new(None) };
    static WARMED: Cell<Option<Instant>> = const { Cell::new(None) };
}

pub fn load(profile: &Path) {
    OFF.store(profile.join(OFF_FILE).exists(), Ordering::SeqCst); // io-ok: once at launch
}

pub fn enabled() -> bool {
    !OFF.load(Ordering::SeqCst)
}

/// The menu toggle.
pub fn toggle() {
    let on = !enabled();
    OFF.store(!on, Ordering::SeqCst);
    if let Some(profile) = crate::app::with_state(|s| s.profile.dir().to_path_buf()) {
        let file = profile.join(OFF_FILE);
        let saved = if on {
            std::fs::remove_file(&file) // io-ok: one empty file, on the user's choice
        } else {
            std::fs::write(&file, b"") // io-ok: one empty file, on the user's choice
        };
        if let Err(e) = saved
            && e.kind() != std::io::ErrorKind::NotFound
        {
            crate::log::log(format!(
                "could not save the search suggestions setting: {e}"
            ));
        }
    }
    MENU_ITEM.with(|m| {
        if let Some(item) = m.borrow().as_ref() {
            item.setState(if on { 1 } else { 0 });
        }
    });
}

pub fn set_menu_item(item: Retained<NSMenuItem>) {
    item.setState(if enabled() { 1 } else { 0 });
    MENU_ITEM.with(|m| *m.borrow_mut() = Some(item));
}

/// Whether `text` may be sent: words the user typed, not an address.
pub fn wanted(text: &str) -> bool {
    let t = text.trim();
    enabled()
        && !crate::app::background_mode()
        && !t.is_empty()
        && t.chars().count() <= 120
        && !matches!(
            pw_core::input::resolve(t, pw_core::input::DEFAULT_SEARCH),
            Some(pw_core::input::Resolved::Url(_))
        )
}

fn key(text: &str) -> String {
    text.trim().to_lowercase()
}

/// Whether the run already has the answer for `text`.
pub fn answered(text: &str) -> bool {
    CACHE.with(|c| c.borrow().contains_key(&key(text)))
}

/// What can show for `text` right now: its own answer, else the answer for the longest shorter text whose
/// suggestions still start with it.
pub fn known(text: &str) -> Vec<String> {
    let key = key(text);
    CACHE.with(|c| {
        let c = c.borrow();
        if let Some(list) = c.get(&key) {
            return list.clone();
        }
        let mut prefix = key.as_str();
        while let Some((end, _)) = prefix.char_indices().last() {
            prefix = &prefix[..end];
            if prefix.is_empty() {
                break;
            }
            if let Some(list) = c.get(prefix) {
                let still: Vec<String> = list
                    .iter()
                    .filter(|s| s.to_lowercase().starts_with(&key))
                    .cloned()
                    .collect();
                if !still.is_empty() {
                    return still;
                }
            }
        }
        Vec::new()
    })
}

/// Asks for `text` now; the request before it is cancelled. `arrived` runs on the main thread with the text and
/// its suggestions.
pub fn fetch(text: &str, arrived: impl Fn(&str, &[String]) + 'static) {
    ARRIVED.with(|a| *a.borrow_mut() = Some(Box::new(arrived)));
    let query = text.trim().to_owned();
    send(&query, true);
}

/// Opens the connection before the first keystroke, at most once a minute (an empty query, answered with nothing).
pub fn warm() {
    if !enabled() || crate::app::background_mode() {
        return;
    }
    if WARMED.with(|w| {
        w.get()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(60))
    }) {
        return;
    }
    WARMED.with(|w| w.set(Some(Instant::now())));
    send("", false);
}

fn send(query: &str, answer: bool) {
    let Some(url) = NSURL::URLWithString(&NSString::from_str(&format!(
        "{ENDPOINT}{}",
        pw_core::input::percent_encode(query)
    ))) else {
        return;
    };
    let q = query.to_owned();
    let block = RcBlock::new(
        move |data: *mut NSData, _resp: *mut NSURLResponse, _err: *mut NSError| {
            // On a URLSession queue: parse here, hand over on the main thread.
            if !answer {
                return;
            }
            let Some(list) = (unsafe { data.as_ref() }).and_then(|d| parse(&d.to_vec())) else {
                return;
            };
            let q = q.clone();
            dispatch2::DispatchQueue::main().exec_async(move || {
                CACHE.with(|c| {
                    let mut c = c.borrow_mut();
                    if c.len() >= CACHE_LIMIT {
                        c.clear();
                    }
                    c.insert(key(&q), list.clone());
                });
                ARRIVED.with(|a| {
                    if let Some(f) = a.borrow().as_ref() {
                        f(&q, &list);
                    }
                });
            });
        },
    );
    let task =
        unsafe { NSURLSession::sharedSession().dataTaskWithURL_completionHandler(&url, &block) };
    task.resume();
    if answer && let Some(old) = TASK.with(|t| t.borrow_mut().replace(task)) {
        old.cancel();
    }
}

/// `["text", ["suggestion", ...], ...]`.
fn parse(bytes: &[u8]) -> Option<Vec<String>> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    Some(
        value
            .get(1)?
            .as_array()?
            .iter()
            .filter_map(|s| s.as_str().map(str::to_owned))
            .take(MAX)
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_the_answer() {
        let list =
            super::parse(br#"["cat",["cat","cat food","catalyst"],[],{"google:suggesttype":[]}]"#);
        assert_eq!(list.unwrap(), vec!["cat", "cat food", "catalyst"]);
        assert_eq!(super::parse(b"<html>"), None);
    }

    #[test]
    fn addresses_are_never_sent() {
        assert!(!super::wanted("https://example.com/a"));
        assert!(!super::wanted("example.com"));
        assert!(!super::wanted("localhost:8080"));
        assert!(!super::wanted("   "));
    }
}
