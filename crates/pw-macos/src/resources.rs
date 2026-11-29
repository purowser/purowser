//! Resource policies (D-25): an agent session can stop its tabs from loading images, fonts, media or known
//! trackers, for speed and memory. WebKit's own content blockers do it (`WKContentRuleList`), so it works for HTTPS
//! the proxy doesn't decrypt. Only agents' tabs; the user's tabs load everything.
//!
//! The tracker list is Purowser's own: well-known analytics and ad hosts, blocked when loaded as a third party.
//! Public filter lists (EasyList, EasyPrivacy) are GPL / CC BY-SA and aren't bundled.

use std::cell::RefCell;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_foundation::{NSError, NSString};
use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore};

pub const KINDS: [&str; 4] = ["image", "font", "media", "tracker"];

/// Hosts of common analytics, tag and ad services.
const TRACKERS: &[&str] = &[
    "google-analytics.com",
    "googletagmanager.com",
    "googletagservices.com",
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "connect.facebook.net",
    "analytics.tiktok.com",
    "ads-twitter.com",
    "static.ads-twitter.com",
    "bat.bing.com",
    "clarity.ms",
    "scorecardresearch.com",
    "quantserve.com",
    "hotjar.com",
    "mixpanel.com",
    "cdn.segment.com",
    "api.segment.io",
    "amplitude.com",
    "criteo.com",
    "criteo.net",
    "taboola.com",
    "outbrain.com",
    "adnxs.com",
    "adsrvr.org",
    "rubiconproject.com",
    "pubmatic.com",
    "openx.net",
    "moatads.com",
    "chartbeat.com",
    "mc.yandex.ru",
];

thread_local! {
    /// The compiled rules now in force, and for which kinds.
    static CURRENT: RefCell<Option<(Vec<String>, Retained<WKContentRuleList>)>> = const { RefCell::new(None) };
}

/// WebKit content-blocker rules for `kinds`.
pub fn rules(kinds: &[String]) -> String {
    let mut rules = vec![];
    for kind in kinds {
        match kind.as_str() {
            "image" | "font" | "media" => rules.push(serde_json::json!({
                "trigger": { "url-filter": ".*", "resource-type": [kind] },
                "action": { "type": "block" },
            })),
            "tracker" => {
                for host in TRACKERS {
                    let escaped = host.replace('.', "\\.");
                    rules.push(serde_json::json!({
                        "trigger": {
                            "url-filter": format!("^https?://([^/]*\\.)?{escaped}[/:]"),
                            "load-type": ["third-party"],
                        },
                        "action": { "type": "block" },
                    }));
                }
            }
            _ => {}
        }
    }
    serde_json::Value::Array(rules).to_string()
}

thread_local! {
    /// The rules of a light tab (`page.open` `light`): no images, fonts or media. Compiled once, when first asked for.
    static LIGHT: RefCell<Option<Retained<WKContentRuleList>>> = const { RefCell::new(None) };
}

/// The light rules, once `prepare_light` compiled them.
pub fn light() -> Option<Retained<WKContentRuleList>> {
    LIGHT.with(|l| l.borrow().clone())
}

/// Compiles the light rules if they aren't yet; `done` hears whether they are there.
pub fn prepare_light(mtm: MainThreadMarker, done: impl FnOnce(Result<(), String>) + 'static) {
    if light().is_some() {
        return done(Ok(()));
    }
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
        return done(Err("no content rule store".into()));
    };
    let kinds: Vec<String> = ["image", "font", "media"].map(String::from).to_vec();
    let encoded = rules(&kinds);
    let done = std::cell::Cell::new(Some(done));
    let block = block2::RcBlock::new(move |list: *mut WKContentRuleList, err: *mut NSError| {
        let Some(done) = done.take() else { return };
        if let Some(e) = unsafe { err.as_ref() } {
            return done(Err(e.localizedDescription().to_string()));
        }
        let Some(list) = (unsafe { Retained::retain(list) }) else {
            return done(Err("no rule list".into()));
        };
        LIGHT.with(|l| *l.borrow_mut() = Some(list));
        done(Ok(()));
    });
    unsafe {
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(&NSString::from_str("purowser-light-tab")),
            Some(&NSString::from_str(&encoded)),
            Some(&block),
        );
    }
}

/// The rules in force for agents' tabs, if any.
pub fn current() -> Option<Retained<WKContentRuleList>> {
    CURRENT.with(|c| c.borrow().as_ref().map(|(_, l)| l.clone()))
}

pub fn current_kinds() -> Vec<String> {
    CURRENT.with(|c| {
        c.borrow()
            .as_ref()
            .map(|(k, _)| k.clone())
            .unwrap_or_default()
    })
}

/// Compiles the rules for `kinds` (none: no blocking) and keeps them in force; `done` gets the list to apply.
pub fn set(
    mtm: MainThreadMarker,
    kinds: Vec<String>,
    done: impl FnOnce(Result<Option<Retained<WKContentRuleList>>, String>) + 'static,
) {
    if kinds.is_empty() {
        CURRENT.with(|c| *c.borrow_mut() = None);
        return done(Ok(None));
    }
    let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
        return done(Err("no content rule store".into()));
    };
    let id = format!("purowser-agents-{}", kinds.join("-"));
    let encoded = rules(&kinds);
    let done = std::cell::Cell::new(Some(done));
    let block = block2::RcBlock::new(move |list: *mut WKContentRuleList, err: *mut NSError| {
        let Some(done) = done.take() else { return };
        if let Some(e) = unsafe { err.as_ref() } {
            return done(Err(e.localizedDescription().to_string()));
        }
        let Some(list) = (unsafe { Retained::retain(list) }) else {
            return done(Err("no rule list".into()));
        };
        let kinds = kinds.clone();
        CURRENT.with(|c| *c.borrow_mut() = Some((kinds, list.clone())));
        done(Ok(Some(list)));
    });
    unsafe {
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(&NSString::from_str(&id)),
            Some(&NSString::from_str(&encoded)),
            Some(&block),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_cover_each_kind() {
        let r: serde_json::Value =
            serde_json::from_str(&rules(&["image".into(), "tracker".into()])).unwrap();
        let all = r.as_array().unwrap();
        assert_eq!(all[0]["trigger"]["resource-type"][0], "image");
        assert_eq!(all.len(), 1 + TRACKERS.len());
        let dc = all
            .iter()
            .find(|x| {
                x["trigger"]["url-filter"]
                    .as_str()
                    .unwrap()
                    .contains("doubleclick")
            })
            .unwrap();
        assert_eq!(dc["trigger"]["load-type"][0], "third-party");
        assert_eq!(rules(&[]), "[]");
    }
}
