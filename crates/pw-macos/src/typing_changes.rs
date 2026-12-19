//! Changes the Mac makes to what is typed: spelling corrected, the user's text replacements, smart quotes and
//! dashes, and in the browser's own fields capitals and a period after two spaces. Off by default (Settings →
//! Typing): what is typed stays as typed. On: as the Mac's Keyboard settings say. An agent's typing is never
//! changed: while one types, the changes pause (for every page: WebKit keeps one state for all).
//!
//! WebKit and AppKit read these from the user defaults: they are set in the process's argument domain, which wins
//! over the app's own and the Mac's and is never written to disk (test builds share the app's defaults). WebKit
//! reads its keys once, so a change while running is also handed to it through a web view; WebKit then writes its
//! keys to the app's defaults, which are put back as they were at once.

use std::cell::{Cell, RefCell};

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

thread_local! {
    /// The Mac's own setting for each AppKit key, read before the argument domain hides it.
    static MAC: RefCell<Vec<(&'static str, bool)>> = const { RefCell::new(Vec::new()) };
    /// Agents typing now: while any is, nothing is changed.
    static PAUSED: Cell<u32> = const { Cell::new(0) };
    /// WebKit's keys in the app's own defaults as they were when it opened (`None`: not there).
    static KEPT: RefCell<Vec<Kept>> = const { RefCell::new(Vec::new()) };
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
    if NSBundle::mainBundle().bundleIdentifier().is_none() {
        return;
    }
    let defaults = NSUserDefaults::standardUserDefaults();
    KEPT.with(|kept| {
        for (key, value) in kept.borrow().iter() {
            let key = NSString::from_str(key);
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
    set_defaults(&values(on));
}

/// The setting is now `on`: the defaults, and WebKit's own state through `wv` (any web view: one state for all).
pub fn apply(mtm: MainThreadMarker, wv: Option<&WKWebView>, on: bool) {
    let values = values(on && PAUSED.with(Cell::get) == 0);
    set_defaults(&values);
    if let Some(wv) = wv {
        let want = |key: &str| values.iter().any(|(k, v)| *k == key && *v);
        for change in CHANGES {
            set_webkit(mtm, wv, change, want(change.web_key()));
        }
        put_back();
    }
}

/// An agent starts (`true`) or ends typing: what is typed then is never changed. `wv`: a web view to hand the change
/// to (the agent's page; any, once it ends). Nothing to do when the setting keeps the changes off anyway.
pub fn agent_typing(mtm: MainThreadMarker, wv: Option<&WKWebView>, start: bool) {
    let now = PAUSED.with(|p| {
        let n = if start {
            p.get() + 1
        } else {
            p.get().saturating_sub(1)
        };
        p.set(n);
        n
    });
    let edge = (start && now == 1) || (!start && now == 0);
    if edge && crate::app::typing_changes() {
        apply(mtm, wv, true);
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
            }
            _ => {}
        }
    }
}

/// Whether WebKit corrects spelling now, as it marks a menu item for its toggle.
fn spelling_correction(mtm: MainThreadMarker, wv: &WKWebView) -> bool {
    let item = NSMenuItem::new(mtm);
    unsafe { item.setAction(Some(sel!(toggleAutomaticSpellingCorrection:))) };
    let _: Bool = unsafe { msg_send![wv, validateUserInterfaceItem: &*item] };
    item.state() == NSControlStateValueOn
}

/// WebKit's running state, for a test build's look: each WebKit key and whether it is on.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn state(mtm: MainThreadMarker, wv: &WKWebView) -> Vec<(&'static str, bool)> {
    let view: &AnyObject = wv.as_ref();
    let mut out = vec![(Change::Spelling.web_key(), spelling_correction(mtm, wv))];
    unsafe {
        if answers(view, sel!(isAutomaticTextReplacementEnabled)) {
            let on: Bool = msg_send![wv, isAutomaticTextReplacementEnabled];
            out.push((Change::Replacement.web_key(), on.as_bool()));
        }
        if answers(view, sel!(isAutomaticQuoteSubstitutionEnabled)) {
            let on: Bool = msg_send![wv, isAutomaticQuoteSubstitutionEnabled];
            out.push((Change::Quotes.web_key(), on.as_bool()));
        }
        if answers(view, sel!(isAutomaticDashSubstitutionEnabled)) {
            let on: Bool = msg_send![wv, isAutomaticDashSubstitutionEnabled];
            out.push((Change::Dashes.web_key(), on.as_bool()));
        }
    }
    out
}
