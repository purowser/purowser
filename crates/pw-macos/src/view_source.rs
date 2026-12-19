//! `view-source:<address>`: a document's source as the server sends it, shown as a page of its own
//! (`pw_core::source_view`). The tab's address is the `view-source:` one, Reload fetches the source again, and the
//! links in it open their own sources. Served by the browser on the user's tabs: from what View → View Source
//! fetched already (`hand_over`), else fetched with the tab's own session (its cookies and the HTTP cache), as a
//! download no one sees.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_foundation::{
    NSData, NSDictionary, NSError, NSHTTPURLResponse, NSObject, NSObjectProtocol, NSString, NSURL,
    NSURLRequest,
};
use objc2_web_kit::{
    WKDownload, WKURLSchemeHandler, WKURLSchemeTask, WKWebView, WKWebViewConfiguration,
};
use pw_core::source_view::{self, SCHEME};

/// A source View → View Source fetched is kept for the tab it opens this long.
const READY_KEEP: Duration = Duration::from_secs(30);
/// The most a fetched source may be.
const SOURCE_LIMIT: u64 = 32 * 1024 * 1024;

type Task = ProtocolObject<dyn WKURLSchemeTask>;

thread_local! {
    static HANDLER: RefCell<Option<Retained<Handler>>> = const { RefCell::new(None) };
    /// Sources fetched already, by address: the next viewer of that address takes its own, once.
    static READY: RefCell<HashMap<String, (Instant, String)>> = RefCell::new(HashMap::new());
    /// The viewer's loads still waiting for their source (a fetch takes time): one WebKit stopped is never answered.
    static LIVE: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    /// The keys of the viewers shown: what their wrap switch sends to be remembered.
    static KEYS: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// The viewer the browser sends a web view to next (the address field, View Source), by web view: let through
    /// once (`may_go`).
    static ALLOWED: RefCell<HashMap<usize, String>> = RefCell::new(HashMap::new());
}

/// The browser sends `webview` to the viewer at `address` (typed, or View → View Source).
pub fn allow_next(webview: &WKWebView, address: &str) {
    ALLOWED.with(|a| {
        a.borrow_mut()
            .insert(webview as *const WKWebView as usize, address.to_string())
    });
}

/// Whether a main-frame navigation of a user's tab to the viewer at `address` may go: the browser sent it (once),
/// the tab goes back, forward or reloads, or it is a link in a viewer itself. Never a web page's: its link, script,
/// redirect, frame or popup would have the browser fetch another site's page with the user's cookies.
pub fn may_go(webview: &WKWebView, address: &str, again: bool, from_viewer: bool) -> bool {
    let sent = ALLOWED.with(|a| {
        let mut a = a.borrow_mut();
        let key = webview as *const WKWebView as usize;
        let ok = a.get(&key).is_some_and(|to| to == address);
        if ok {
            a.remove(&key);
        }
        ok
    });
    sent || again || from_viewer
}

/// The source of the document at `url`, fetched by the page that shows it (with its cookies, from the HTTP cache):
/// the viewer opened next for `url` shows it instead of fetching it again.
pub fn hand_over(url: &str, source: String) {
    READY.with(|r| {
        let mut r = r.borrow_mut();
        r.retain(|_, (at, _)| at.elapsed() < READY_KEEP);
        r.insert(url.to_string(), (Instant::now(), source));
    });
}

fn take_ready(url: &str) -> Option<String> {
    READY
        .with(|r| r.borrow_mut().remove(url))
        .filter(|(at, _)| at.elapsed() < READY_KEEP)
        .map(|(_, s)| s)
}

/// Puts the viewer on a tab's configuration, where this WebKit leaves the scheme to the app.
pub fn register(mtm: MainThreadMarker, config: &WKWebViewConfiguration) {
    if unsafe { WKWebView::handlesURLScheme(&NSString::from_str(SCHEME), mtm) } {
        return;
    }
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
    /// Serves `view-source:` to the user's tabs.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWViewSource"]
    #[ivars = ()]
    struct Handler;

    unsafe impl NSObjectProtocol for Handler {}

    unsafe impl WKURLSchemeHandler for Handler {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start(&self, wv: &WKWebView, task: &Task) {
            serve(wv, task);
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop(&self, _wv: &WKWebView, task: &Task) {
            LIVE.with(|l| l.borrow_mut().remove(&task_id(task)));
        }
    }
);

fn task_id(task: &Task) -> usize {
    task as *const Task as *const () as usize
}

fn url_string(url: Option<Retained<NSURL>>) -> String {
    url.and_then(|u| u.absoluteString())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn serve(wv: &WKWebView, task: &Task) {
    // An agent's page never shows the viewer (its source is read with its tools).
    if crate::page::is_agent_view(wv) {
        return fail(task);
    }
    let request = unsafe { task.request() };
    let Some(url) = request.URL() else {
        return fail(task);
    };
    let address = url_string(Some(url.clone()));
    // The wrap switch of a viewer the browser showed: remembered.
    if let Some(query) = address.strip_prefix(&format!("{SCHEME}:?")) {
        let document = url_string(request.mainDocumentURL());
        let param = |name: &str| {
            query
                .split('&')
                .find_map(|kv| kv.strip_prefix(name)?.strip_prefix('='))
        };
        let known = param("key").is_some_and(|k| KEYS.with(|keys| keys.borrow().contains(k)));
        if !document.starts_with(&format!("{SCHEME}:")) || !known {
            crate::log::log("view source: a request from outside the viewer was refused");
            return fail(task);
        }
        if let Some(on) = param("wrap") {
            crate::app::set_source_wrap(on == "1");
        }
        return respond(task, &url, "text/plain", b"");
    }
    let Some(target) = source_view::target(&address).map(str::to_string) else {
        return fail(task);
    };
    // Only as a tab's own document (the navigation was let through, `may_go`): never a frame's, nor what a page
    // fetches.
    if url_string(request.mainDocumentURL()) != address {
        crate::log::log("view source: a load that isn't a tab's own document was refused");
        return fail(task);
    }
    if let Some(source) = take_ready(&target) {
        return answer(task, &url, &target, &source);
    }
    let id = task_id(task);
    LIVE.with(|l| l.borrow_mut().insert(id));
    let (task, url_owned, asked) = (task.retain(), url.clone(), target.clone());
    fetch(wv, &asked, move |fetched| {
        if !LIVE.with(|l| l.borrow_mut().remove(&id)) {
            return;
        }
        match fetched {
            Ok(source) => answer(&task, &url_owned, &target, &source),
            Err(why) => {
                let text = pw_i18n::fill(
                    pw_i18n::SOURCE_FAILED(),
                    &[("url", target.as_str()), ("why", why.as_str())],
                );
                let mut html = String::from(
                    "<!doctype html><meta charset=utf-8><meta name=color-scheme content='light dark'>\
                     <body style='font:13px -apple-system,system-ui,sans-serif;margin:24px'><p>",
                );
                for c in text.chars() {
                    match c {
                        '&' => html.push_str("&amp;"),
                        '<' => html.push_str("&lt;"),
                        '>' => html.push_str("&gt;"),
                        c => html.push(c),
                    }
                }
                respond(
                    &task,
                    &url_owned,
                    "text/html; charset=utf-8",
                    html.as_bytes(),
                );
            }
        }
    });
}

/// The viewer for `target`'s `source`, with a key of its own.
fn answer(task: &Task, url: &NSURL, target: &str, source: &str) {
    let key = new_key();
    KEYS.with(|k| k.borrow_mut().insert(key.clone()));
    let title = pw_i18n::fill(pw_i18n::SOURCE_TITLE(), &[("url", target)]);
    let wrap = pw_i18n::SOURCE_WRAP();
    let strings = source_view::Strings {
        title: &title,
        wrap,
    };
    let html = source_view::page(target, source, crate::app::source_wrap(), &key, &strings);
    respond(task, url, "text/html; charset=utf-8", html.as_bytes());
}

fn new_key() -> String {
    let mut bytes = [0u8; 16];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Fetches `url` with `wv`'s session (its cookies, the HTTP cache) as a download into a folder of the browser's own,
/// reads it and lets it go; `done` gets the text.
fn fetch(wv: &WKWebView, url: &str, done: impl FnOnce(Result<String, String>) + 'static) {
    let Some(u) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return done(Err(format!("not a web address: {url}")));
    };
    let dir = std::env::temp_dir().join("purowser-source");
    let save = crate::requests::SaveTo {
        dir,
        name: Some(format!("{}.txt", new_key())),
        limit: SOURCE_LIMIT,
        done: Box::new(move |saved: Result<crate::requests::Saved, String>| {
            done(saved.and_then(|s| {
                // io-ok: a source of a few MB at most, read once on the main thread for the task's answer.
                let bytes = std::fs::read(&s.path).map_err(|e| e.to_string());
                // io-ok: the fetched copy goes at once.
                let _ = std::fs::remove_file(&s.path);
                bytes.map(|b| String::from_utf8_lossy(&b).into_owned())
            }));
        }),
    };
    let request = NSURLRequest::requestWithURL(&u);
    let mtm = wv.mtm();
    let save = std::cell::Cell::new(Some(save));
    let block = block2::RcBlock::new(move |download: std::ptr::NonNull<WKDownload>| {
        if let Some(save) = save.take() {
            let quiet: crate::page::Sink = std::rc::Rc::new(|_| {});
            crate::requests::track_save(mtm, unsafe { download.as_ref() }, quiet, save);
        }
    });
    unsafe { wv.startDownloadUsingRequest_completionHandler(&request, &block) };
}

fn respond(task: &Task, url: &NSURL, kind: &str, bytes: &[u8]) {
    let names = [
        "Content-Type",
        "Cache-Control",
        "X-Content-Type-Options",
        "Referrer-Policy",
    ];
    let values = [kind, "no-store", "nosniff", "no-referrer"];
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

fn fail(task: &Task) {
    unsafe {
        let error = NSError::errorWithDomain_code_userInfo(
            &NSString::from_str("NSURLErrorDomain"),
            -1100,
            None::<&NSDictionary<NSString, AnyObject>>,
        );
        task.didFailWithError(&error);
    }
}
