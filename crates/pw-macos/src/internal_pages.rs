//! The browser's own pages, in the user's tabs: `purowser://history`. Served by one scheme handler on every tab's
//! configuration (a tab can only show a page whose scheme its configuration knew from the start), and guarded from
//! the browser's own state, never from what a page says:
//!
//! - A tab goes to one only when the browser sends it there (`allow_next`: the address field, History → Show All
//!   History, a restored tab), or back, forward or a reload to it. A link, a redirect, a script, a frame or a popup of
//!   a web page never gets there; an agent's page never does.
//! - What the page asks for (its files, the history, a removal) is answered only to a user's tab whose main frame
//!   shows that page, for a request of that page's own document; a removal only as a POST.
//! - The page's visits aren't history (only web pages are). Its text comes from web pages' titles and addresses: it
//!   is set as text, under a content policy that lets nothing in but the page's own files.

use std::cell::RefCell;
use std::collections::HashSet;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{
    NSData, NSDictionary, NSError, NSHTTPURLResponse, NSObject, NSObjectProtocol, NSString, NSURL,
};
use objc2_web_kit::{WKURLSchemeHandler, WKURLSchemeTask, WKWebView, WKWebViewConfiguration};

pub const SCHEME: &str = "purowser";
pub const HISTORY: &str = "purowser://history";

/// What the page may load and talk to: its own files and routes, nothing else (no frames, no forms, no remote
/// images: a page's icon would tell its site that the user opened their history).
const CONTENT_POLICY: &str = "default-src 'none'; script-src purowser:; style-src purowser:; connect-src purowser:; \
     img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Pages listed at first, and added by each "Show more".
const PAGE_ROWS: usize = 300;

/// Whether `url` is one of the browser's own pages (any `purowser:` address).
pub fn is_internal(url: &str) -> bool {
    url.get(..SCHEME.len() + 1)
        .is_some_and(|s| s.eq_ignore_ascii_case("purowser:"))
}

/// The page `url` names, if the browser has it.
fn page_of(url: &str) -> Option<&'static str> {
    if !is_internal(url) {
        return None;
    }
    let rest = &url[SCHEME.len() + 1..];
    let host = rest
        .trim_start_matches('/')
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match host.as_str() {
        "history" => Some("history"),
        _ => None,
    }
}

/// Which of the browser's pages `url` is (`history`), if any.
pub fn page_name(url: &str) -> Option<&'static str> {
    page_of(url)
}

/// Whether `url` is a page of the browser's own that a tab can show.
pub fn known(url: &str) -> bool {
    page_of(url).is_some()
}

thread_local! {
    static HANDLER: RefCell<Option<Retained<Handler>>> = const { RefCell::new(None) };
    /// Web views the browser itself is sending to one of its pages, until that navigation is decided.
    static ALLOWED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    /// The key each web view's page was last served with (`__PW_KEY__`): a request that reads or changes the history
    /// must carry it. A web page can't read the browser's page, so it can't know it.
    static KEYS: RefCell<std::collections::HashMap<usize, String>> = RefCell::new(std::collections::HashMap::new());
}

fn new_key() -> String {
    let mut bytes = [0u8; 16];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn key_matches(webview: &WKWebView, body: &serde_json::Value) -> bool {
    let given = body["key"].as_str().unwrap_or_default();
    KEYS.with(|k| {
        k.borrow()
            .get(&(webview as *const WKWebView as usize))
            .is_some_and(|key| !given.is_empty() && key.as_str() == given)
    })
}

/// The browser sends `webview` to one of its pages: its next main-frame navigation is let through there
/// (`take_allowance`, which every main-frame navigation spends).
pub fn allow_next(webview: &WKWebView) {
    ALLOWED.with(|a| a.borrow_mut().insert(webview as *const WKWebView as usize));
}

/// Whether the browser sent `webview` to its page (once).
pub fn take_allowance(webview: &WKWebView) -> bool {
    ALLOWED.with(|a| {
        a.borrow_mut()
            .remove(&(webview as *const WKWebView as usize))
    })
}

/// Puts the browser's pages on a tab's configuration (not a private window's: its tabs show none).
pub fn register(mtm: MainThreadMarker, config: &WKWebViewConfiguration) {
    let handler = HANDLER.with(|h| {
        h.borrow_mut()
            .get_or_insert_with(|| {
                let this = Handler::alloc(mtm).set_ivars(());
                unsafe { msg_send![super(this), init] }
            })
            .clone()
    });
    unsafe {
        config.setURLSchemeHandler_forURLScheme(
            Some(ProtocolObject::from_ref(&*handler)),
            &NSString::from_str(SCHEME),
        );
    }
}

define_class!(
    /// Serves `purowser:` to the tabs that may have it.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWInternalPages"]
    #[ivars = ()]
    struct Handler;

    unsafe impl NSObjectProtocol for Handler {}

    unsafe impl WKURLSchemeHandler for Handler {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start(&self, wv: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            serve(wv, task);
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop(&self, _wv: &WKWebView, _task: &ProtocolObject<dyn WKURLSchemeTask>) {
            // Every answer is given at once, in `start`: nothing is left to stop.
        }
    }
);

fn url_string(url: Option<Retained<NSURL>>) -> String {
    url.and_then(|u| u.absoluteString())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// Whether this request may be answered: a user's tab whose main frame shows the page the request is for, asking
/// for that document's own needs.
fn may_answer(wv: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>, page: &str) -> bool {
    if crate::page::is_agent_view(wv) {
        return false;
    }
    let request = unsafe { task.request() };
    let shown = url_string(unsafe { wv.URL() });
    let document = url_string(request.mainDocumentURL());
    page_of(&shown) == Some(page) && page_of(&document) == Some(page)
}

fn serve(wv: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
    let request = unsafe { task.request() };
    let Some(url) = request.URL() else {
        return fail(task);
    };
    let Some(page) = page_of(&url_string(Some(url.clone()))) else {
        return fail(task);
    };
    if !may_answer(wv, task, page) {
        crate::log::log("internal page: a request from outside the page was refused");
        return fail(task);
    }
    let path = url.path().map(|p| p.to_string()).unwrap_or_default();
    let post = request
        .HTTPMethod()
        .is_some_and(|m| m.to_string().eq_ignore_ascii_case("POST"));
    let body = request
        .HTTPBody()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b.to_vec()).ok())
        .unwrap_or_default();
    let text = |kind: &str, s: &str| Some((kind.to_string(), s.as_bytes().to_vec()));
    let json =
        |v: serde_json::Value| Some(("application/json".to_string(), v.to_string().into_bytes()));
    // What reads or changes the history: only with this document's key.
    if post && !key_matches(wv, &body) {
        crate::log::log("internal page: a request without the page's key was refused");
        return fail(task);
    }
    let answer = match (page, path.as_str(), post) {
        ("history", "" | "/", false) => {
            let key = new_key();
            KEYS.with(|k| {
                k.borrow_mut()
                    .insert(wv as *const WKWebView as usize, key.clone())
            });
            Some((
                "text/html; charset=utf-8".to_string(),
                include_str!("internal/history.html")
                    .replace("__PW_KEY__", &key)
                    .into_bytes(),
            ))
        }
        ("history", "/history.css", false) => text(
            "text/css; charset=utf-8",
            include_str!("internal/history.css"),
        ),
        ("history", "/history.js", false) => text(
            "text/javascript; charset=utf-8",
            include_str!("internal/history.js"),
        ),
        ("history", "/api/strings", false) => json(history_strings()),
        ("history", "/api/list", true) => json(history_list(&body)),
        ("history", "/api/remove", true) => json(history_remove(&body)),
        ("history", "/api/icons", true) => json(history_icons(&body)),
        ("history", "/api/clear", true) => json(history_clear(&body)),
        _ => None,
    };
    match answer {
        Some((kind, bytes)) => respond(task, &url, &kind, &bytes),
        None => fail(task),
    }
}

fn history_strings() -> serde_json::Value {
    use pw_i18n as l;
    serde_json::json!({
        "lang": l::language(),
        "title": l::HISTORY_TITLE(),
        "search": l::HISTORY_SEARCH(),
        "clear": l::HISTORY_CLEAR(),
        "today": l::HISTORY_TODAY(),
        "yesterday": l::HISTORY_YESTERDAY(),
        "empty": l::HISTORY_EMPTY(),
        "no_match": l::HISTORY_NO_MATCH(),
        "remove": l::HISTORY_REMOVE(),
        "more": l::HISTORY_MORE(),
        "range_hour": l::HISTORY_RANGE_HOUR(),
        "range_day": l::HISTORY_RANGE_DAY(),
        "range_week": l::HISTORY_RANGE_WEEK(),
        "range_all": l::HISTORY_RANGE_ALL(),
        "clear_note": l::HISTORY_CLEAR_NOTE(),
        "clear_go": l::HISTORY_CLEAR_GO(),
        "cancel": l::HISTORY_CANCEL(),
    })
}

/// `{"query", "limit"}` → the pages, the latest visit first: `{"pages": [{url, title, visits, last}], "more"}`.
fn history_list(body: &serde_json::Value) -> serde_json::Value {
    let query = body["query"].as_str().unwrap_or_default().to_string();
    let limit = body["limit"]
        .as_u64()
        .map_or(PAGE_ROWS, |n| (n as usize).clamp(1, 5000));
    let pages = crate::app::with_state(|s| s.history.recent(&query, limit + 1)).unwrap_or_default();
    let more = pages.len() > limit;
    let pages: Vec<serde_json::Value> = pages
        .into_iter()
        .take(limit)
        .map(|e| {
            serde_json::json!({
                "url": e.url,
                "title": e.title,
                "visits": e.visits,
                "last": e.last_visit,
                "site": crate::favicon::key(&e.url),
            })
        })
        .collect();
    let sites: Vec<String> = pages
        .iter()
        .filter_map(|p| p["site"].as_str().map(str::to_string))
        .collect();
    serde_json::json!({ "pages": pages, "more": more, "icons": icons(sites) })
}

/// `{"sites": [...]}` → `{"icons": {site: data address}}`: the icons the browser keeps for those sites, from the
/// profile, never fetched from the network (a request for a site's icon would tell it the user opened their history).
fn history_icons(body: &serde_json::Value) -> serde_json::Value {
    let sites = body["sites"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .take(500)
                .collect()
        })
        .unwrap_or_default();
    serde_json::json!({ "icons": icons(sites) })
}

fn icons(sites: Vec<String>) -> serde_json::Map<String, serde_json::Value> {
    let mut out = serde_json::Map::new();
    for site in sites {
        if out.contains_key(&site) {
            continue;
        }
        if let Some(url) = crate::favicon::png_data_url(&site) {
            out.insert(site, serde_json::Value::String(url));
        }
    }
    out
}

/// `{"url"}` → `{"removed": bool}`.
fn history_remove(body: &serde_json::Value) -> serde_json::Value {
    let url = body["url"].as_str().unwrap_or_default().to_string();
    let removed = crate::app::with_state(|s| {
        let gone = s.history.remove(&url);
        if gone {
            s.history_dirty = true;
        }
        gone
    })
    .unwrap_or(false);
    serde_json::json!({ "removed": removed })
}

/// `{"range": "hour" | "today" | "week" | "all"}` → `{"cleared": bool}`.
fn history_clear(body: &serde_json::Value) -> serde_json::Value {
    let Some(range) = body["range"]
        .as_str()
        .and_then(crate::clear_data::Range::parse)
    else {
        return serde_json::json!({ "cleared": false });
    };
    crate::clear_data::clear_history(range);
    serde_json::json!({ "cleared": true })
}

fn respond(task: &ProtocolObject<dyn WKURLSchemeTask>, url: &NSURL, kind: &str, bytes: &[u8]) {
    let names = [
        "Content-Type",
        "Cache-Control",
        "Content-Security-Policy",
        "X-Content-Type-Options",
        "Referrer-Policy",
    ];
    let values = [kind, "no-store", CONTENT_POLICY, "nosniff", "no-referrer"];
    let names: Vec<Retained<NSString>> = names.iter().map(|n| NSString::from_str(n)).collect();
    let values: Vec<Retained<NSString>> = values.iter().map(|v| NSString::from_str(v)).collect();
    let headers = NSDictionary::from_slices(
        &names.iter().map(|n| &**n).collect::<Vec<_>>(),
        &values.iter().map(|v| &**v).collect::<Vec<_>>(),
    );
    let response = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
        NSHTTPURLResponse::alloc(),
        url,
        200,
        Some(&NSString::from_str("HTTP/1.1")),
        Some(&headers),
    );
    unsafe {
        if let Some(response) = response {
            task.didReceiveResponse(&response);
        }
        task.didReceiveData(&NSData::with_bytes(bytes));
        task.didFinish();
    }
}

fn fail(task: &ProtocolObject<dyn WKURLSchemeTask>) {
    unsafe {
        let error = NSError::errorWithDomain_code_userInfo(
            &NSString::from_str("NSURLErrorDomain"),
            -1100,
            None::<&NSDictionary<NSString, AnyObject>>,
        );
        task.didFailWithError(&error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_browsers_own_pages_are_known() {
        assert!(known("purowser://history"));
        assert!(known("PUROWSER://History/"));
        assert!(known("purowser://history/api/list"));
        assert!(!known("purowser://settings"));
        assert!(!known("https://history"));
        assert!(!known("purowser-assistant://history"));
        assert!(is_internal("purowser:x"));
        assert!(!is_internal("purowser-assistant://panel"));
    }
}
