//! `view-source:<address>`: a document's source as the server sends it, shown as a page of its own
//! (`pw_core::source_view`). The tab's address is the `view-source:` one, Reload fetches the source again, and the
//! links in it open their own sources. Served by the browser on the user's tabs: from what View → View Source
//! fetched already (`hand_over`), else fetched with the tab's own session (its cookies and the HTTP cache), as a
//! download no one sees; a private window's into memory with its own cookies, so its pages never touch the disk.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSError, NSHTTPCookie, NSHTTPURLResponse, NSMutableURLRequest,
    NSObject, NSObjectProtocol, NSString, NSURL, NSURLRequest, NSURLResponse, NSURLSession,
    NSURLSessionConfiguration,
};
use objc2_web_kit::{
    WKDownload, WKURLSchemeHandler, WKURLSchemeTask, WKWebView, WKWebViewConfiguration,
};
use pw_core::source_view::{self, SCHEME};

/// A source View → View Source fetched is kept for the tab it opens this long.
const READY_KEEP: Duration = Duration::from_secs(30);
/// The most a fetched source may be.
const SOURCE_LIMIT: u64 = 32 * 1024 * 1024;
/// The viewers whose wrap switch is heard: the latest shown (an older one's switch still wraps, unremembered).
const KEYS_KEPT: usize = 256;
/// What a private window's fetch asks for, as a page's navigation does.
const ACCEPT: &str = "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8";

/// The number of the next fetch into memory.
static FETCHES: AtomicU64 = AtomicU64::new(0);

type Task = ProtocolObject<dyn WKURLSchemeTask>;
/// A viewer's load waiting for its page: the task to answer, and its address.
type Waiting = (Retained<Task>, Retained<NSURL>);
/// Who hears what a fetch brought.
type Fetched = Box<dyn FnOnce(Result<Source, String>)>;

thread_local! {
    static HANDLER: RefCell<Option<Retained<Handler>>> = const { RefCell::new(None) };
    /// Sources fetched already, by address: the next viewer of that address takes its own, once.
    static READY: RefCell<HashMap<String, (Instant, String)>> = RefCell::new(HashMap::new());
    /// The viewer's loads still waiting for their page (a fetch, and making the page, take time): one WebKit
    /// stopped is never answered.
    static LIVE: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    /// The loads whose page is being made off the main thread, by id: answered when it is ready.
    static MAKING: RefCell<HashMap<usize, Waiting>> = RefCell::new(HashMap::new());
    /// The keys of the latest viewers shown (`KEYS_KEPT`): what their wrap switch sends to be remembered.
    static KEYS: RefCell<VecDeque<String>> = const { RefCell::new(VecDeque::new()) };
    /// The viewer the browser sends a web view to next (the address field, View Source), by web view: for its next
    /// main-frame navigation only (`take_allowance`).
    static ALLOWED: RefCell<HashMap<usize, String>> = RefCell::new(HashMap::new());
    /// Who hears what a fetch into memory brought, by its number (the answer comes on another thread).
    static FETCHING: RefCell<HashMap<u64, Fetched>> = RefCell::new(HashMap::new());
}

/// The browser sends `webview` to the viewer at `address` (typed, or View → View Source).
pub fn allow_next(webview: &WKWebView, address: &str) {
    ALLOWED.with(|a| {
        a.borrow_mut()
            .insert(webview as *const WKWebView as usize, address.to_string())
    });
}

/// Whether the browser sent `webview`'s main-frame navigation to `to` (the viewer at that address): asked of every
/// main-frame navigation, which uses the pass up whatever it is, so one never waits for a later navigation.
pub fn take_allowance(webview: &WKWebView, to: &str) -> bool {
    ALLOWED
        .with(|a| {
            a.borrow_mut()
                .remove(&(webview as *const WKWebView as usize))
        })
        .is_some_and(|sent| sent == to)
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
        let known = param("key")
            .is_some_and(|k| KEYS.with(|keys| keys.borrow().iter().any(|kept| kept == k)));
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
    // Only as a tab's own document (its navigation was let through: the page's navigation policy): never a frame's,
    // nor what a page fetches.
    if url_string(request.mainDocumentURL()) != address {
        crate::log::log("view source: a load that isn't a tab's own document was refused");
        return fail(task);
    }
    let id = task_id(task);
    LIVE.with(|l| l.borrow_mut().insert(id));
    if let Some(source) = take_ready(&target) {
        return answer(task, &url, &target, Source::Text(source));
    }
    let (task, url_owned, asked) = (task.retain(), url.clone(), target.clone());
    fetch(wv, &asked, move |fetched| {
        if !LIVE.with(|l| l.borrow().contains(&id)) {
            // WebKit stopped the load meanwhile: a fetched copy goes all the same.
            if let Ok(Source::Saved { path, .. }) = fetched {
                // io-ok: one file removed, once, as a load that was stopped ends.
                let _ = std::fs::remove_file(path);
            }
            return;
        }
        match fetched {
            Ok(source) => answer(&task, &url_owned, &target, source),
            Err(why) => {
                LIVE.with(|l| l.borrow_mut().remove(&id));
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

/// A source to show.
enum Source {
    /// Text already (View → View Source read it in the page's own encoding).
    Text(String),
    /// A fetched copy in a file, with its type and the encoding its server named: read, then removed.
    Saved {
        path: PathBuf,
        mime: String,
        encoding: Option<String>,
    },
    /// Fetched into memory (a private window's), with its type and the encoding its server named.
    Fetched {
        bytes: Vec<u8>,
        mime: String,
        encoding: Option<String>,
    },
}

impl Source {
    /// The source as text, in the encoding a browser would read it in (off the main thread).
    fn text(self) -> Result<String, String> {
        match self {
            Source::Text(text) => Ok(text),
            Source::Saved {
                path,
                mime,
                encoding,
            } => {
                // io-ok: the viewer's own thread.
                let bytes = std::fs::read(&path).map_err(|e| e.to_string());
                // io-ok: the fetched copy goes at once, read or not.
                let _ = std::fs::remove_file(&path);
                Ok(crate::charset::decode(
                    &bytes?,
                    encoding.as_deref(),
                    mime.contains("html"),
                ))
            }
            Source::Fetched {
                bytes,
                mime,
                encoding,
            } => Ok(crate::charset::decode(
                &bytes,
                encoding.as_deref(),
                mime.contains("html"),
            )),
        }
    }
}

/// Answers the load `task` (in `LIVE`) with the viewer for `target`'s `source`, with a key of its own. The page is
/// made off the main thread (a source of megabytes takes a while to read, decode, colour and escape), and sent
/// from it unless WebKit stopped the load meanwhile.
fn answer(task: &Task, url: &NSURL, target: &str, source: Source) {
    let id = task_id(task);
    let key = new_key();
    KEYS.with(|k| {
        let mut k = k.borrow_mut();
        k.push_back(key.clone());
        while k.len() > KEYS_KEPT {
            k.pop_front();
        }
    });
    MAKING.with(|m| m.borrow_mut().insert(id, (task.retain(), url.retain())));
    let title = pw_i18n::fill(pw_i18n::SOURCE_TITLE(), &[("url", target)]);
    let (wrap, wrap_label) = (crate::app::source_wrap(), pw_i18n::SOURCE_WRAP());
    let target = target.to_string();
    std::thread::spawn(move || {
        let html = source.text().map(|text| {
            let strings = source_view::Strings {
                title: &title,
                wrap: wrap_label,
            };
            source_view::page(&target, &text, wrap, &key, &strings)
        });
        dispatch2::DispatchQueue::main().exec_async(move || {
            let Some((task, url)) = MAKING.with(|m| m.borrow_mut().remove(&id)) else {
                return;
            };
            if !LIVE.with(|l| l.borrow_mut().remove(&id)) {
                return;
            }
            match html {
                Ok(html) => respond(&task, &url, "text/html; charset=utf-8", html.as_bytes()),
                Err(why) => {
                    crate::log::log(format!(
                        "view source: the fetched copy couldn't be read: {why}"
                    ));
                    fail(&task);
                }
            }
        });
    });
}

fn new_key() -> String {
    let mut bytes = [0u8; 16];
    let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Fetches `url` with `wv`'s session: a private window's into memory (`fetch_in_memory`), else as a download.
fn fetch(wv: &WKWebView, url: &str, done: impl FnOnce(Result<Source, String>) + 'static) {
    let private = unsafe { !wv.configuration().websiteDataStore().isPersistent() };
    if private {
        return fetch_in_memory(wv, url, done);
    }
    download(wv, url, move |saved| {
        done(saved.map(|saved| Source::Saved {
            path: saved.path,
            mime: saved.mime,
            encoding: saved.encoding,
        }))
    });
}

/// Fetches `url` into memory with `wv`'s cookies and the user agent the browser's pages send: a private window's
/// source, which a download would write to a file, if only for a moment. A private window's HTTP cache is out of
/// reach, so the source comes from the server again. A source past `SOURCE_LIMIT` is refused once it has come.
fn fetch_in_memory(wv: &WKWebView, url: &str, done: impl FnOnce(Result<Source, String>) + 'static) {
    let Some(u) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return done(Err(format!("not a web address: {url}")));
    };
    crate::log::log("view source: a private window's source, fetched into memory");
    let id = FETCHES.fetch_add(1, Ordering::Relaxed);
    FETCHING.with(|f| f.borrow_mut().insert(id, Box::new(done)));
    let cookies = unsafe { wv.configuration().websiteDataStore().httpCookieStore() };
    let with_cookies = block2::RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
        // A session of its own, in memory, holding the window's cookies; gone when its one request is.
        let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();
        if let Some(jar) = config.HTTPCookieStorage() {
            for cookie in unsafe { cookies.as_ref() }.iter() {
                jar.setCookie(&cookie);
            }
        }
        let request = NSMutableURLRequest::requestWithURL(&u);
        for (name, value) in [
            ("User-Agent", crate::page::user_agent()),
            ("Accept", ACCEPT.to_string()),
        ] {
            request.setValue_forHTTPHeaderField(
                Some(&NSString::from_str(&value)),
                &NSString::from_str(name),
            );
        }
        let session = NSURLSession::sessionWithConfiguration(&config);
        // The answer comes on the session's own thread: only what may cross threads goes on to the main one.
        let answered = block2::RcBlock::new(
            move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
                let fetched = unsafe { fetched(data.as_ref(), response.as_ref(), error.as_ref()) };
                dispatch2::DispatchQueue::main().exec_async(move || {
                    if let Some(done) = FETCHING.with(|f| f.borrow_mut().remove(&id)) {
                        done(fetched);
                    }
                });
            },
        );
        let request: &NSURLRequest = &request;
        let task = unsafe { session.dataTaskWithRequest_completionHandler(request, &answered) };
        task.resume();
        session.finishTasksAndInvalidate();
    });
    unsafe { cookies.getAllCookies(&with_cookies) };
}

/// What a fetch into memory brought, as a source (any thread).
fn fetched(
    data: Option<&NSData>,
    response: Option<&NSURLResponse>,
    error: Option<&NSError>,
) -> Result<Source, String> {
    if let Some(e) = error {
        return Err(e.localizedDescription().to_string());
    }
    let response = response.ok_or("the server gave no answer")?;
    if let Some(http) = response.downcast_ref::<NSHTTPURLResponse>() {
        let status = http.statusCode();
        if !(200..300).contains(&status) {
            return Err(format!("the server answered {status}"));
        }
    }
    let bytes = data.map(|d| d.to_vec()).unwrap_or_default();
    if bytes.len() as u64 > SOURCE_LIMIT {
        return Err(format!(
            "{} bytes is over the {SOURCE_LIMIT}-byte limit",
            bytes.len()
        ));
    }
    Ok(Source::Fetched {
        bytes,
        mime: response
            .MIMEType()
            .map(|m| m.to_string())
            .unwrap_or_default(),
        encoding: response.textEncodingName().map(|e| e.to_string()),
    })
}

/// Fetches `url` with `wv`'s session (its cookies, the HTTP cache) as a download into a folder of the browser's own;
/// `done` gets the file (its reader removes it).
fn download(
    wv: &WKWebView,
    url: &str,
    done: impl FnOnce(Result<crate::requests::Saved, String>) + 'static,
) {
    let Some(u) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return done(Err(format!("not a web address: {url}")));
    };
    let dir = std::env::temp_dir().join("purowser-source");
    let save = crate::requests::SaveTo {
        dir,
        name: Some(format!("{}.txt", new_key())),
        limit: SOURCE_LIMIT,
        done: Box::new(done),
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
