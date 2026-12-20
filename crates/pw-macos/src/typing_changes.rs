//! Changes the Mac makes to what is typed: spelling corrected, the user's text replacements, smart quotes and
//! dashes, and in the browser's own fields capitals and a period after two spaces. Off by default (Settings →
//! Typing): what is typed stays as typed. On: pages follow the Mac's Keyboard settings. An agent's typing is never
//! changed: while one types, the changes pause in its page.
//!
//! WebKit and AppKit read these from the user defaults: they are set in the process's argument domain, which wins
//! over the app's own and the Mac's and is never written to disk (test builds share the app's defaults). WebKit
//! reads its keys once, and keeps the running state in the app and a copy in each page's process, which it sends
//! a page's process only when the state changes through that page: a change while running is handed to every page
//! (flipped there and back where the app's state is already the new one). WebKit then writes its keys to the app's
//! defaults, which are put back as they were at once.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject, Sel};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::{NSControlStateValueOn, NSMenuItem};
use objc2_foundation::{
    NSArgumentDomain, NSBundle, NSMutableDictionary, NSNumber, NSString, NSUserDefaults,
};
use objc2_web_kit::WKWebView;

/// A change: WebKit's key for it, and the AppKit key that holds the Mac's own setting for it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Spelling,
    Replacement,
    Quotes,
    Dashes,
}

const CHANGES: [Change; 4] = [
    Change::Spelling,
    Change::Replacement,
    Change::Quotes,
    Change::Dashes,
];

impl Change {
    fn web_key(self) -> &'static str {
        match self {
            Change::Spelling => "WebAutomaticSpellingCorrectionEnabled",
            Change::Replacement => "WebAutomaticTextReplacementEnabled",
            Change::Quotes => "WebAutomaticQuoteSubstitutionEnabled",
            Change::Dashes => "WebAutomaticDashSubstitutionEnabled",
        }
    }

    fn appkit_key(self) -> &'static str {
        match self {
            Change::Spelling => "NSAutomaticSpellingCorrectionEnabled",
            Change::Replacement => "NSAutomaticTextReplacementEnabled",
            Change::Quotes => "NSAutomaticQuoteSubstitutionEnabled",
            Change::Dashes => "NSAutomaticDashSubstitutionEnabled",
        }
    }
}

/// One of WebKit's keys in the app's own defaults, and its value there (`None`: not there).
type Kept = (&'static str, Option<Retained<AnyObject>>);

/// Changes only AppKit's text fields make (the address field, the find bar, notes).
const APPKIT_ONLY: [&str; 2] = [
    "NSAutomaticCapitalizationEnabled",
    "NSAutomaticPeriodSubstitutionEnabled",
];

/// The setting, for threads that ask before going to the main one (an agent's typing: nothing to pause when off).
static ON: AtomicBool = AtomicBool::new(false);

/// Whether the setting lets the Mac change what is typed (any thread).
pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

thread_local! {
    /// The Mac's own setting for each AppKit key, read before the argument domain hides it.
    static MAC: RefCell<Vec<(&'static str, bool)>> = const { RefCell::new(Vec::new()) };
    /// Agents typing now, by the page they type in (its web view's address): nothing is changed there meanwhile.
    static TYPING: RefCell<HashMap<usize, u32>> = RefCell::new(HashMap::new());
    /// WebKit's keys in the app's own defaults as they were when it opened (`None`: not there).
    static KEPT: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
    /// Whether WebKit corrects spelling, as last known (`spelling_correction`): WebKit has no getter for it, and the
    /// menu item it validates says it only while a page has an editable selection.
    static SPELLING: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Whether `target` answers `selector`.
fn answers(target: &AnyObject, selector: Sel) -> bool {
    unsafe { msg_send![target, respondsToSelector: selector] }
}

/// The Mac's own setting for an AppKit key, from its global defaults (System Settings → Keyboard writes them there):
/// on where it says nothing, as the Mac starts. Read there, not from `NSSpellChecker`, which would keep what it read
/// before the argument domain is set.
fn mac_setting(key: &str) -> bool {
    let global = NSUserDefaults::standardUserDefaults()
        .persistentDomainForName(&NSString::from_str("NSGlobalDomain"));
    global
        .and_then(|g| g.objectForKey(&NSString::from_str(key)))
        .and_then(|v| v.downcast::<NSNumber>().ok())
        .is_none_or(|n| n.boolValue())
}

/// What each key is to be: off, or (`on`) as the Mac has it.
fn values(on: bool) -> Vec<(&'static str, bool)> {
    let mac = |key: &str| {
        on && MAC.with(|m| {
            m.borrow()
                .iter()
                .find(|(k, _)| *k == key)
                .is_none_or(|(_, v)| *v)
        })
    };
    let mut out = Vec::new();
    for change in CHANGES {
        out.push((change.web_key(), mac(change.appkit_key())));
        out.push((change.appkit_key(), mac(change.appkit_key())));
    }
    for key in APPKIT_ONLY {
        out.push((key, mac(key)));
    }
    out
}

/// Puts `values` in the process's argument domain, keeping what is there already (the command line's).
fn set_defaults(values: &[(&str, bool)]) {
    let defaults = NSUserDefaults::standardUserDefaults();
    unsafe {
        let domain = NSMutableDictionary::<NSString, AnyObject>::new();
        domain.addEntriesFromDictionary(&defaults.volatileDomainForName(NSArgumentDomain));
        for (key, on) in values {
            domain.setObject_forKey(
                &*NSNumber::new_bool(*on),
                ProtocolObject::from_ref(&*NSString::from_str(key)),
            );
        }
        defaults.setVolatileDomain_forName(&domain, NSArgumentDomain);
    }
}

/// The app's own defaults (its persistent domain), if it runs as a bundle.
fn app_domain() -> Option<Retained<objc2_foundation::NSDictionary<NSString, AnyObject>>> {
    let id = NSBundle::mainBundle().bundleIdentifier()?;
    NSUserDefaults::standardUserDefaults().persistentDomainForName(&id)
}

/// Puts WebKit's keys in the app's own defaults back as they were when it opened: WebKit writes them when its state
/// is set, and test builds share these defaults with the app the user runs.
fn put_back() {
    let Some(now) = app_domain() else {
        return;
    };
    let defaults = NSUserDefaults::standardUserDefaults();
    KEPT.with(|kept| {
        for (key, value) in kept.borrow().iter() {
            let key = NSString::from_str(key);
            let there = now.objectForKey(&key);
            // Written only where WebKit changed it.
            let same = match (&there, value) {
                (None, None) => true,
                (Some(a), Some(b)) => unsafe { msg_send![&**a, isEqual: &**b] },
                _ => false,
            };
            if same {
                continue;
            }
            match value {
                Some(value) => unsafe { defaults.setObject_forKey(Some(&**value), &key) },
                None => defaults.removeObjectForKey(&key),
            }
        }
    });
}

/// Before WebKit or AppKit read them (the app's start, before any window): the setting's values.
pub fn apply_at_launch(on: bool) {
    let domain = app_domain();
    let kept = CHANGES
        .iter()
        .map(|c| {
            let value = domain
                .as_ref()
                .and_then(|d| d.objectForKey(&NSString::from_str(c.web_key())));
            (c.web_key(), value)
        })
        .collect();
    KEPT.with(|k| *k.borrow_mut() = kept);
    let mac: Vec<(&'static str, bool)> = CHANGES
        .iter()
        .map(|c| c.appkit_key())
        .chain(APPKIT_ONLY)
        .map(|key| (key, mac_setting(key)))
        .collect();
    MAC.with(|m| *m.borrow_mut() = mac);
    ON.store(on, Ordering::Relaxed);
    let values = values(on);
    // WebKit reads its spelling correction from these defaults when it first needs it.
    let spelling = values
        .iter()
        .find(|(k, _)| *k == Change::Spelling.web_key())
        .map(|(_, v)| *v);
    SPELLING.with(|s| s.set(spelling));
    set_defaults(&values);
}

/// The setting is now `on`: the defaults, and every page's process (the pages an agent types in stay as they are
/// until it is done).
pub fn apply(mtm: MainThreadMarker, on: bool) {
    ON.store(on, Ordering::Relaxed);
    let wanted = values(on);
    set_defaults(&wanted);
    let typing = |wv: &WKWebView| TYPING.with(|t| t.borrow().get(&key(wv)).is_some_and(|n| *n > 0));
    // The pages an agent types in first: the app's own state ends as the setting's, which a new process starts with.
    let mut views = crate::app::all_webviews();
    views.sort_by_key(|wv| !typing(wv));
    for wv in &views {
        let here = if typing(wv) {
            values(false)
        } else {
            wanted.clone()
        };
        hand_over(mtm, wv, &here);
    }
    put_back();
}

/// A menu of `wv`'s page closed: a choice it made about these changes (WebKit's own items) is undone there.
pub fn reassert(mtm: MainThreadMarker, wv: &WKWebView) {
    let typing = TYPING.with(|t| t.borrow().get(&key(wv)).is_some_and(|n| *n > 0));
    hand_over(mtm, wv, &values(on() && !typing));
    put_back();
}

/// An agent starts (`true`) or ends typing in the page whose web view's address is `page` (`wv`: the web view, while
/// it is there): what it types is never changed. Nothing to do while the setting keeps the changes off.
pub fn agent_typing(mtm: MainThreadMarker, page: usize, wv: Option<&WKWebView>, start: bool) {
    let now = TYPING.with(|t| {
        let mut t = t.borrow_mut();
        let n = t.entry(page).or_insert(0);
        *n = if start { *n + 1 } else { n.saturating_sub(1) };
        let now = *n;
        if now == 0 {
            t.remove(&page);
        }
        now
    });
    let edge = (start && now == 1) || (!start && now == 0);
    if let (true, true, Some(wv)) = (edge, on(), wv) {
        hand_over(mtm, wv, &values(!start));
        put_back();
    }
}

/// A web view's address: what the pages agents type in are known by.
pub fn key(wv: &WKWebView) -> usize {
    wv as *const WKWebView as usize
}

/// Sets `values` in WebKit's running state through `wv`, so that its page's process hears them: a change WebKit's
/// own state has already is set the other way first (it sends a page's process only what changes through it).
fn hand_over(mtm: MainThreadMarker, wv: &WKWebView, values: &[(&str, bool)]) {
    for change in CHANGES {
        let want = values.iter().any(|(k, v)| *k == change.web_key() && *v);
        if current(mtm, wv, change) == Some(want) {
            set_webkit(mtm, wv, change, !want);
        }
        set_webkit(mtm, wv, change, want);
    }
}

/// WebKit's running state of one change (`None`: this WebKit can't say).
fn current(mtm: MainThreadMarker, wv: &WKWebView, change: Change) -> Option<bool> {
    let view: &AnyObject = wv.as_ref();
    unsafe {
        let on: Bool = match change {
            Change::Spelling if answers(view, sel!(toggleAutomaticSpellingCorrection:)) => {
                return Some(spelling_correction(mtm, wv));
            }
            Change::Replacement if answers(view, sel!(isAutomaticTextReplacementEnabled)) => {
                msg_send![wv, isAutomaticTextReplacementEnabled]
            }
            Change::Quotes if answers(view, sel!(isAutomaticQuoteSubstitutionEnabled)) => {
                msg_send![wv, isAutomaticQuoteSubstitutionEnabled]
            }
            Change::Dashes if answers(view, sel!(isAutomaticDashSubstitutionEnabled)) => {
                msg_send![wv, isAutomaticDashSubstitutionEnabled]
            }
            _ => return None,
        };
        Some(on.as_bool())
    }
}

/// Sets one change in WebKit's running state.
fn set_webkit(mtm: MainThreadMarker, wv: &WKWebView, change: Change, on: bool) {
    let view: &AnyObject = wv.as_ref();
    let flag = Bool::new(on);
    unsafe {
        match change {
            Change::Replacement if answers(view, sel!(setAutomaticTextReplacementEnabled:)) => {
                let _: () = msg_send![wv, setAutomaticTextReplacementEnabled: flag];
            }
            Change::Quotes if answers(view, sel!(setAutomaticQuoteSubstitutionEnabled:)) => {
                let _: () = msg_send![wv, setAutomaticQuoteSubstitutionEnabled: flag];
            }
            Change::Dashes if answers(view, sel!(setAutomaticDashSubstitutionEnabled:)) => {
                let _: () = msg_send![wv, setAutomaticDashSubstitutionEnabled: flag];
            }
            // Spelling correction has a toggle only: what it is now is what WebKit says of a menu item for it.
            Change::Spelling
                if answers(view, sel!(toggleAutomaticSpellingCorrection:))
                    && spelling_correction(mtm, wv) != on =>
            {
                let _: () =
                    msg_send![wv, toggleAutomaticSpellingCorrection: std::ptr::null::<AnyObject>()];
                SPELLING.with(|s| s.set(Some(on)));
            }
            _ => {}
        }
    }
}

/// Whether WebKit corrects spelling now: as it marks a menu item for its toggle while the page lets it say (the item
/// is enabled only with an editable selection, and then shows off whatever the setting is), else as last known: the
/// value set at launch, and each toggle since (WebKit's setting is one for the whole app).
fn spelling_correction(mtm: MainThreadMarker, wv: &WKWebView) -> bool {
    let item = NSMenuItem::new(mtm);
    unsafe { item.setAction(Some(sel!(toggleAutomaticSpellingCorrection:))) };
    let says: Bool = unsafe { msg_send![wv, validateUserInterfaceItem: &*item] };
    if says.as_bool() {
        let on = item.state() == NSControlStateValueOn;
        SPELLING.with(|s| s.set(Some(on)));
        on
    } else {
        SPELLING.with(Cell::get).unwrap_or(false)
    }
}

/// WebKit's running state, for a test build's look: each WebKit key and whether it is on.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn state(mtm: MainThreadMarker, wv: &WKWebView) -> Vec<(&'static str, bool)> {
    CHANGES
        .iter()
        .filter_map(|c| Some((c.web_key(), current(mtm, wv, *c)?)))
        .collect()
}
