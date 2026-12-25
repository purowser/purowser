//! `purowser://passwords`: the page's strings and routes. The list carries sites and usernames, never a password.
//! Show and Copy first prove it is the user (`password_actions::authenticate`), which unlocks that document (the
//! key it was served with) for `UNLOCKED_SECS`; a reload or another document starts locked. A password read for
//! Show is held for the document that asked, handed over once (`collect`), and dropped if it isn't collected soon
//! or the unlock ends; Copy never gives the page the password (the browser puts it on the clipboard). Delete and
//! Import are the browser's sheets.

use std::cell::RefCell;
use std::collections::HashMap;

use objc2::MainThreadMarker;
use pw_core::passwords::Saved;
use pw_i18n as l;
use serde_json::{Value, json};

use crate::password_actions::{self as actions, UNLOCKED_SECS, now};

/// How long a result waits to be collected.
const HELD_SECS: f64 = 10.0;

thread_local! {
    /// Until when each document (by its key) is unlocked.
    static UNLOCKED: RefCell<HashMap<String, f64>> = RefCell::new(HashMap::new());
    /// What Show and Copy came to, waiting for the document that asked: (when, result).
    static RESULTS: RefCell<HashMap<String, Vec<(f64, Value)>>> = RefCell::new(HashMap::new());
}

pub fn strings() -> Value {
    json!({
        "lang": l::LANGUAGE_CODE(),
        "title": l::PASSWORDS_TITLE(),
        "search": l::PASSWORDS_SEARCH(),
        "empty": l::PASSWORDS_EMPTY(),
        "no_match": l::PASSWORDS_PAGE_NO_MATCH(),
        "lede": l::PASSWORDS_PAGE_LEDE(),
        "no_username": l::PASSWORDS_NO_USERNAME(),
        "show": l::PASSWORDS_SHOW(),
        "hide": l::PASSWORDS_HIDE(),
        "copy": l::PASSWORDS_COPY(),
        "copied": l::PASSWORDS_COPIED(),
        "click_to_copy": l::PASSWORDS_CLICK_TO_COPY(),
        "delete": l::PASSWORDS_DELETE(),
        "import": l::PASSWORDS_IMPORT(),
    })
}

pub fn post(route: &str, body: &Value) -> Option<Value> {
    let mtm = MainThreadMarker::new()?;
    let doc = body["key"].as_str().unwrap_or_default().to_string();
    match route {
        "list" => Some(list(body["query"].as_str().unwrap_or_default(), &doc)),
        "icons" => Some(crate::internal_pages::icons_answer(body)),
        "show" | "copy" => {
            let Some(s) = saved(body) else {
                return Some(json!({ "started": false }));
            };
            start(doc, s, route == "copy");
            Some(json!({ "started": true }))
        }
        "collect" => Some(collect(&doc)),
        "delete" => {
            let Some(s) = saved(body) else {
                return Some(json!({ "started": false }));
            };
            crate::window::defer(move || actions::ask_to_delete(mtm, s));
            Some(json!({ "started": true }))
        }
        "import" => {
            crate::window::defer(move || actions::choose_import(mtm));
            Some(json!({ "started": true }))
        }
        _ => None,
    }
}

/// The stored record a request names (by site and username), never one the request describes.
fn saved(body: &Value) -> Option<Saved> {
    let site = body["site"].as_str()?;
    let username = body["username"].as_str().unwrap_or_default();
    crate::passwords::list("")
        .into_iter()
        .find(|s| s.site == site && s.username == username)
}

fn unlocked_for(doc: &str) -> f64 {
    let until = UNLOCKED
        .with(|u| u.borrow().get(doc).copied())
        .unwrap_or(0.0);
    (until - now()).max(0.0)
}

/// `{query}` → `{"items": [{site, username, icon}], "icons", "unlocked_for"}`: no password, ever.
fn list(query: &str, doc: &str) -> Value {
    let items: Vec<Value> = crate::passwords::list(query)
        .into_iter()
        .map(|s| {
            json!({
                "site": s.site,
                "username": s.username,
                "icon": crate::favicon::key(&format!("https://{}/", s.site)),
            })
        })
        .collect();
    let sites = items
        .iter()
        .filter_map(|i| i["icon"].as_str().map(str::to_string))
        .collect();
    json!({
        "items": items,
        "icons": crate::internal_pages::icons(sites),
        "unlocked_for": unlocked_for(doc),
    })
}

/// Show or Copy for `doc`: proven first (unless the document is unlocked), then read off the main thread. The
/// page hears `pw-changed` and collects what came of it.
fn start(doc: String, s: Saved, copy: bool) {
    let open = unlocked_for(&doc) > 0.0;
    let then = move |ok: bool| {
        if !ok {
            return finish(
                &doc,
                json!({ "site": s.site, "username": s.username, "refused": true }),
            );
        }
        if unlocked_for(&doc) <= 0.0 {
            let until = now() + UNLOCKED_SECS;
            UNLOCKED.with(|u| u.borrow_mut().insert(doc.clone(), until));
            let d = doc.clone();
            // Locked again when the time is up: what wasn't collected goes, and the page hides what it shows.
            crate::window::after(UNLOCKED_SECS + 0.05, move || {
                let ended = UNLOCKED.with(|u| {
                    let mut u = u.borrow_mut();
                    let over = u.get(&d).is_some_and(|t| *t <= now());
                    if over {
                        u.remove(&d);
                    }
                    over
                });
                if ended {
                    RESULTS.with(|r| r.borrow_mut().remove(&d));
                    crate::internal_pages::changed("passwords");
                }
            });
        }
        // The user's own request: a question refused earlier is put again.
        crate::passwords::ask_again();
        let s2 = s.clone();
        crate::passwords::read_then(&s.site, &s.username, move |p| {
            let mut result = json!({ "site": s2.site, "username": s2.username });
            match p {
                Ok(p) if copy => {
                    actions::copy_concealed(&p);
                    result["copied"] = json!(true);
                }
                Ok(p) => result["password"] = json!(p),
                Err(f) => result["failed"] = json!(actions::unread_text(&s2, f.failure)),
            }
            finish(&doc, result);
        });
    };
    if open {
        then(true);
    } else {
        actions::authenticate(then);
    }
}

fn finish(doc: &str, result: Value) {
    RESULTS.with(|r| {
        let mut r = r.borrow_mut();
        let held = r.entry(doc.to_string()).or_default();
        held.retain(|(at, _)| now() - at < HELD_SECS);
        held.push((now(), result));
    });
    crate::internal_pages::changed("passwords");
}

/// `{}` → `{"results": [...], "unlocked_for"}`: what Show and Copy came to for this document, handed over once.
fn collect(doc: &str) -> Value {
    let results: Vec<Value> = RESULTS.with(|r| {
        r.borrow_mut()
            .remove(doc)
            .unwrap_or_default()
            .into_iter()
            .filter(|(at, _)| now() - at < HELD_SECS)
            .map(|(_, v)| v)
            .collect()
    });
    json!({ "results": results, "unlocked_for": unlocked_for(doc) })
}
