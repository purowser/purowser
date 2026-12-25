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
macro_rules! policy {
    () => {
        "default-src 'none'; script-src purowser:; style-src purowser:; connect-src purowser:; img-src data:; \
         base-uri 'none'; form-action 'none'"
    };
}
const CONTENT_POLICY: &str = concat!(policy!(), "; frame-ancestors 'none'");
/// The same, in the page itself, for the game shown in place of a page (no response carries it there; a `<meta>`
/// can't say `frame-ancestors`, and that page is only ever a user's tab's main frame).
const META_POLICY: &str = policy!();

/// Pages listed at first, and added by each "Show more".
const PAGE_ROWS: usize = 300;

/// Whether `url` is one of the browser's own pages (any `purowser:` address).
pub fn is_internal(url: &str) -> bool {
    url.get(..SCHEME.len() + 1)
        .is_some_and(|s| s.eq_ignore_ascii_case("purowser:"))
}

/// One of the browser's pages: its files, its strings, and what its document may ask (POSTs, with its key).
struct PageDef {
    name: &'static str,
    html: &'static str,
    /// The page's own style and script, after the shell's (`/shell.css`, `/shell.js`).
    css: &'static str,
    js: &'static str,
    strings: fn() -> serde_json::Value,
    /// `path` under `/api/`, the request's body → the answer; `None`: no such route.
    post: fn(&str, &serde_json::Value) -> Option<serde_json::Value>,
    /// The same for what takes longer, or waits for the user: the answer is given when there is one.
    later: Option<fn(&str, &serde_json::Value, Answer)>,
}

/// Every page the browser has. The handler, the navigation guard and the tests read this one table.
static PAGES: &[PageDef] = &[
    PageDef {
        name: "history",
        html: include_str!("internal/history.html"),
        css: include_str!("internal/history.css"),
        js: include_str!("internal/history.js"),
        strings: history_strings,
        post: history_post,
        later: None,
    },
    PageDef {
        name: "workflows",
        html: include_str!("internal/workflows.html"),
        css: include_str!("internal/workflows.css"),
        js: include_str!("internal/workflows.js"),
        strings: crate::internal_workflows::strings,
        post: crate::internal_workflows::post,
        later: None,
    },
    PageDef {
        name: "journal",
        html: include_str!("internal/journal.html"),
        css: include_str!("internal/journal.css"),
        js: include_str!("internal/journal.js"),
        strings: crate::internal_journal::strings,
        post: crate::internal_journal::post,
        later: Some(crate::internal_journal::later),
    },
    PageDef {
        name: "bookmarks",
        html: include_str!("internal/bookmarks.html"),
        css: include_str!("internal/bookmarks.css"),
        js: include_str!("internal/bookmarks.js"),
        strings: crate::internal_bookmarks::strings,
        post: crate::internal_bookmarks::post,
        later: None,
    },
    PageDef {
        name: "passwords",
        html: include_str!("internal/passwords.html"),
        css: include_str!("internal/passwords.css"),
        js: include_str!("internal/passwords.js"),
        strings: crate::internal_passwords::strings,
        post: crate::internal_passwords::post,
        later: None,
    },
    PageDef {
        name: "settings",
        html: include_str!("internal/settings.html"),
        css: include_str!("internal/settings.css"),
        js: include_str!("internal/settings.js"),
        strings: crate::internal_settings::strings,
        post: crate::internal_settings::post,
        later: None,
    },
    PageDef {
        name: "about",
        html: include_str!("internal/about.html"),
        css: include_str!("internal/about.css"),
        js: include_str!("internal/about.js"),
        strings: about_strings,
        post: about_post,
        later: None,
    },
    PageDef {
        name: "usage",
        html: include_str!("internal/usage.html"),
        css: include_str!("internal/usage.css"),
        js: include_str!("internal/usage.js"),
        strings: crate::internal_usage::strings,
        post: crate::internal_usage::post,
        later: None,
    },
    // Last: where the address field has room for only some of the pages, the last ones are left out (typing more of
    // the name finds them).
    PageDef {
        name: "play",
        html: include_str!("internal/play.html"),
        css: include_str!("internal/play.css"),
        js: include_str!("internal/play.js"),
        strings: crate::internal_play::strings,
        post: crate::internal_play::post,
        later: None,
    },
];

/// The pages' names (test hooks: the guard test tries each).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn names() -> Vec<&'static str> {
    PAGES.iter().map(|p| p.name).collect()
}

fn def_of(url: &str) -> Option<&'static PageDef> {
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
    PAGES.iter().find(|p| p.name == host)
}

/// The page `url` names, if the browser has it.
fn page_of(url: &str) -> Option<&'static str> {
    def_of(url).map(|p| p.name)
}

/// Which of the browser's pages `url` is (`history`), if any.
pub fn page_name(url: &str) -> Option<&'static str> {
    page_of(url)
}

/// The browser's own pages for what is typed in the address field: every page while `purowser` is being typed (four
/// letters at least), then those whose name starts with what follows `purowser:`. Each by its page's title.
pub fn suggestions(typed: &str) -> Vec<pw_core::history::Entry> {
    let typed = typed.trim().to_ascii_lowercase();
    let name = match typed.strip_prefix("purowser:") {
        Some(rest) => rest.trim_start_matches('/').to_string(),
        None if typed.len() >= 4 && "purowser".starts_with(&typed) => String::new(),
        None => return Vec::new(),
    };
    PAGES
        .iter()
        .filter(|p| p.name.starts_with(name.as_str()))
        .map(|p| pw_core::history::Entry {
            url: format!("purowser://{}", p.name),
            title: (p.strings)()["title"]
                .as_str()
                .unwrap_or(p.name)
                .to_string(),
            visits: 0,
            last_visit: 0,
            import: None,
        })
        .collect()
}

/// Whether `url` is a page of the browser's own that a tab can show.
pub fn known(url: &str) -> bool {
    page_of(url).is_some()
}

thread_local! {
    static HANDLER: RefCell<Option<Retained<Handler>>> = const { RefCell::new(None) };
    /// Web views the browser itself is sending to one of its pages, until that navigation is decided.
    static ALLOWED: RefCell<std::collections::HashMap<usize, &'static str>> =
        RefCell::new(std::collections::HashMap::new());
    /// The key each web view's page was last served with (`__PW_KEY__`): a request that reads or changes the history
    /// must carry it. A web page can't read the browser's page, so it can't know it.
    static KEYS: RefCell<std::collections::HashMap<usize, String>> = RefCell::new(std::collections::HashMap::new());
    /// Web views whose document (the one last committed) is one of the browser's pages. A web view's address moves
    /// on as soon as another load starts; its document, and what it shows, stays until the next one commits.
    static SHOWN: RefCell<std::collections::HashSet<usize>> = RefCell::new(std::collections::HashSet::new());
    /// Web views the browser put the game in, in place of a page they couldn't reach for want of a connection
    /// (`show_game`): from the call to its commit (`GAME_COMING`), then while that document stays (`GAME`). Their
    /// address is the page that wasn't reached; their document is the game's.
    static GAME_COMING: RefCell<std::collections::HashSet<usize>> = RefCell::new(std::collections::HashSet::new());
    static GAME: RefCell<std::collections::HashSet<usize>> = RefCell::new(std::collections::HashSet::new());
}

/// The game in `webview`, in place of `failed` (a web address it couldn't reach for want of a connection; `why`,
/// what the system said). The tab stays at that address, as for any page that failed: Reload and Back try it
/// again. WebKit's own way to show a page in place of one that failed (as error pages are shown); where it is
/// missing, `false` (the error screen, as before). Call it from the failure's own callback: later, the tab's
/// forward history is lost.
pub fn show_game(webview: &WKWebView, failed: &str, why: &str) -> bool {
    let load = objc2::sel!(_loadAlternateHTMLString:baseURL:forUnreachableURL:);
    let Some(def) = PAGES.iter().find(|p| p.name == "play") else {
        return false;
    };
    if !webview.respondsToSelector(load) {
        return false;
    }
    let encode = pw_core::input::percent_encode;
    let base = NSURL::URLWithString(&NSString::from_str(&format!(
        "purowser://play?back={}&why={}",
        encode(failed),
        encode(why)
    )));
    let (Some(base), Some(unreached)) = (base, NSURL::URLWithString(&NSString::from_str(failed)))
    else {
        return false;
    };
    let key = new_key();
    let at = webview as *const WKWebView as usize;
    KEYS.with(|k| k.borrow_mut().insert(at, key.clone()));
    let html = def.html.replace("__PW_KEY__", &key).replacen(
        "<head>",
        &format!("<head>\n<meta http-equiv=\"Content-Security-Policy\" content=\"{META_POLICY}\">"),
        1,
    );
    GAME_COMING.with(|g| g.borrow_mut().insert(at));
    // SAFETY: the selector is there (checked); it takes an HTML string and two URLs, and returns nothing.
    unsafe {
        let _: () = msg_send![webview, _loadAlternateHTMLString: &*NSString::from_str(&html), baseURL: &*base, forUnreachableURL: &*unreached];
    }
    true
}

/// Whether `webview` shows the game in place of a page it couldn't reach (or is about to).
pub fn shows_game(webview: &WKWebView) -> bool {
    let at = webview as *const WKWebView as usize;
    GAME.with(|g| g.borrow().contains(&at)) || GAME_COMING.with(|g| g.borrow().contains(&at))
}

/// The address WebKit shows a page in place of, if `webview`'s document is such a page.
fn unreachable_url(webview: &WKWebView) -> Option<Retained<NSURL>> {
    let get = objc2::sel!(_unreachableURL);
    if !webview.respondsToSelector(get) {
        return None;
    }
    // SAFETY: the getter is there (checked); it returns an NSURL or nil.
    unsafe { msg_send![webview, _unreachableURL] }
}

fn webview_url(webview: &WKWebView) -> String {
    url_string(unsafe { webview.URL() })
}

/// A document committed in `webview` (its address is the committed one now): whether it is one of the pages.
pub fn committed(webview: &WKWebView) {
    let at = webview as *const WKWebView as usize;
    // The game the browser put there commits as a page in place of the address (`show_game`); any other commit
    // ends it.
    let game =
        GAME_COMING.with(|g| g.borrow_mut().remove(&at)) && unreachable_url(webview).is_some();
    GAME.with(|g| {
        if game {
            g.borrow_mut().insert(at);
        } else {
            g.borrow_mut().remove(&at);
        }
    });
    let own = game || is_internal(&webview_url(webview));
    SHOWN.with(|s| {
        if own {
            s.borrow_mut().insert(at);
        } else {
            s.borrow_mut().remove(&at);
        }
    });
}

/// Whether `webview` shows one of the browser's pages: its address says so, or its document still is one while
/// another load starts. Every guard of these pages asks this, never the address alone.
pub fn shows_own(webview: &WKWebView) -> bool {
    SHOWN.with(|s| s.borrow().contains(&(webview as *const WKWebView as usize)))
        || is_internal(&webview_url(webview))
}

/// A web view closed: what was kept for it goes. A page dropped as the process ends finds this thread's storage gone
/// already (`try_with`: no panic in a destructor, which would abort the quit).
pub fn forget(webview: &WKWebView) {
    let at = webview as *const WKWebView as usize;
    let _ = SHOWN.try_with(|s| s.borrow_mut().remove(&at));
    let _ = KEYS.try_with(|k| k.borrow_mut().remove(&at));
    let _ = ALLOWED.try_with(|a| a.borrow_mut().remove(&at));
    let _ = GAME.try_with(|g| g.borrow_mut().remove(&at));
    let _ = GAME_COMING.try_with(|g| g.borrow_mut().remove(&at));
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

/// The browser sends `webview` to its page at `url`: the web view's next main-frame navigation is let through if it
/// goes to that page (`take_allowance`, which every main-frame navigation spends). Nothing for an address that
/// isn't one of the pages.
pub fn allow_next(webview: &WKWebView, url: &str) {
    if let Some(page) = page_of(url) {
        ALLOWED.with(|a| {
            a.borrow_mut()
                .insert(webview as *const WKWebView as usize, page)
        });
    }
}

/// The browser restores `webview` from saved state (a relaunch, a woken tab): wherever that state's page is, it was
/// the browser's to show before.
pub fn allow_restore(webview: &WKWebView) {
    ALLOWED.with(|a| {
        a.borrow_mut()
            .insert(webview as *const WKWebView as usize, "*")
    });
}

/// The page the browser sent `webview` to, if it did (once): `to` must be it.
pub fn take_allowance(webview: &WKWebView, to: &str) -> bool {
    let pass = ALLOWED.with(|a| {
        a.borrow_mut()
            .remove(&(webview as *const WKWebView as usize))
    });
    match (pass, page_of(to)) {
        (Some("*"), Some(_)) => true,
        (Some(page), Some(to)) => page == to,
        _ => false,
    }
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
        fn stop(&self, _wv: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            // One that waits for its answer is never given it now. (The others had theirs in `start`.)
            WAITING.with(|w| w.borrow_mut().retain(|_, (t, _)| !std::ptr::eq(&**t, task)));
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
    // The game in place of a page: the tab's address is that page's, its document the game's.
    let game =
        page == "play" && GAME.with(|g| g.borrow().contains(&(wv as *const WKWebView as usize)));
    page_of(&document) == Some(page) && (page_of(&shown) == Some(page) || game)
}

type Waiting = (
    Retained<ProtocolObject<dyn WKURLSchemeTask>>,
    Retained<NSURL>,
);

thread_local! {
    /// The requests whose answer is still to come. (The main thread's.)
    static WAITING: RefCell<std::collections::HashMap<u64, Waiting>> = RefCell::default();
}

/// An answer still owed to a page, from any thread. One that is dropped fails its request.
pub struct Answer(u64);

impl Answer {
    fn to(task: &ProtocolObject<dyn WKURLSchemeTask>, url: &NSURL) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let waits = (objc2::Message::retain(task), objc2::Message::retain(url));
        WAITING.with(|w| w.borrow_mut().insert(id, waits));
        Self(id)
    }

    pub fn give(self, v: serde_json::Value) {
        let id = self.0;
        std::mem::forget(self);
        Self::end(id, Some(v));
    }

    fn end(id: u64, v: Option<serde_json::Value>) {
        let end = move || {
            // (The page may have gone meanwhile.)
            let Some((task, url)) = WAITING.with(|w| w.borrow_mut().remove(&id)) else {
                return;
            };
            match v {
                Some(v) => respond(&task, &url, "application/json", v.to_string().as_bytes()),
                None => fail(&task),
            }
        };
        match MainThreadMarker::new() {
            Some(_) => end(),
            None => dispatch2::DispatchQueue::main().exec_async(end),
        }
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        Self::end(self.0, None);
    }
}

fn serve(wv: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
    let request = unsafe { task.request() };
    let Some(url) = request.URL() else {
        return fail(task);
    };
    let Some(def) = def_of(&url_string(Some(url.clone()))) else {
        return fail(task);
    };
    if !may_answer(wv, task, def.name) {
        crate::log::log("internal page: a request from outside the page was refused");
        return fail(task);
    }
    let path = url.path().map(|p| p.to_string()).unwrap_or_default();
    let post = request
        .HTTPMethod()
        .is_some_and(|m| m.to_string().eq_ignore_ascii_case("POST"));
    let text = |kind: &str, s: &str| Some((kind.to_string(), s.as_bytes().to_vec()));
    let json =
        |v: serde_json::Value| Some(("application/json".to_string(), v.to_string().into_bytes()));
    let answer = if post {
        let body = request
            .HTTPBody()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b.to_vec()).ok())
            .unwrap_or_default();
        // What reads or changes the user's things: only with this document's key.
        if !key_matches(wv, &body) {
            crate::log::log("internal page: a request without the page's key was refused");
            return fail(task);
        }
        let Some(route) = path.strip_prefix("/api/") else {
            return fail(task);
        };
        match ((def.post)(route, &body), def.later) {
            (None, Some(later)) => return later(route, &body, Answer::to(task, &url)),
            (answer, _) => answer.and_then(json),
        }
    } else {
        match path.as_str() {
            "" | "/" => {
                let key = new_key();
                KEYS.with(|k| {
                    k.borrow_mut()
                        .insert(wv as *const WKWebView as usize, key.clone())
                });
                text(
                    "text/html; charset=utf-8",
                    &def.html.replace("__PW_KEY__", &key),
                )
            }
            "/shell.css" => text(
                "text/css; charset=utf-8",
                include_str!("internal/shell.css"),
            ),
            "/shell.js" => text(
                "text/javascript; charset=utf-8",
                include_str!("internal/shell.js"),
            ),
            p if p == format!("/{}.css", def.name) => text("text/css; charset=utf-8", def.css),
            p if p == format!("/{}.js", def.name) => text("text/javascript; charset=utf-8", def.js),
            "/api/strings" => json((def.strings)()),
            _ => None,
        }
    };
    match answer {
        Some((kind, bytes)) => respond(task, &url, &kind, &bytes),
        None => fail(task),
    }
}

fn history_post(route: &str, body: &serde_json::Value) -> Option<serde_json::Value> {
    match route {
        "list" => Some(history_list(body)),
        "remove" => Some(history_remove(body)),
        "icons" => Some(icons_answer(body)),
        "clear" => Some(history_clear(body)),
        _ => None,
    }
}

fn about_strings() -> serde_json::Value {
    use pw_i18n as l;
    serde_json::json!({
        "lang": l::LANGUAGE_CODE(),
        "title": l::ABOUT_TITLE(),
        "lede": l::ABOUT_LEDE(),
        "version": l::ABOUT_VERSION(),
        "build": l::ABOUT_BUILD(),
        "engine": l::ABOUT_ENGINE(),
        "safari": l::ABOUT_SAFARI(),
        "system": l::ABOUT_SYSTEM(),
        "chip": l::ABOUT_CHIP(),
        "updates": l::ABOUT_UPDATES(),
        "updates_on": l::ABOUT_UPDATES_ON(),
        "updates_off": l::ABOUT_UPDATES_OFF(),
        "check_now": l::ABOUT_CHECK_NOW(),
        "profile": l::ABOUT_PROFILE(),
        "show_in_finder": l::ABOUT_SHOW_IN_FINDER(),
        "licence": l::ABOUT_LICENCE(),
        "licence_text": l::ABOUT_LICENCE_TEXT(),
        "notices": l::ABOUT_NOTICES(),
        "copy": l::ABOUT_COPY(),
        "copied": l::ABOUT_COPIED(),
        "source": l::ABOUT_SOURCE(),
        "report": l::ABOUT_REPORT(),
    })
}

/// The profile's folder, `~` for the home folder.
fn profile_folder() -> Option<std::path::PathBuf> {
    crate::app::with_state(|s| s.profile.dir().to_path_buf())
}

fn about_post(route: &str, _body: &serde_json::Value) -> Option<serde_json::Value> {
    match route {
        "info" => {
            let bundle_version = |id: &str| {
                objc2_foundation::NSBundle::bundleWithIdentifier(&NSString::from_str(id))
                    .and_then(|b| {
                        b.objectForInfoDictionaryKey(&NSString::from_str("CFBundleVersion"))
                    })
                    .map(|v| {
                        let text: Retained<NSString> = unsafe { msg_send![&*v, description] };
                        text.to_string()
                    })
            };
            let system = objc2_foundation::NSProcessInfo::processInfo()
                .operatingSystemVersionString()
                .to_string();
            let home = std::env::var("HOME").unwrap_or_default();
            let profile = profile_folder()
                .map(|p| p.display().to_string())
                .map(|p| match p.strip_prefix(&home) {
                    Some(rest) if !home.is_empty() => format!("~{rest}"),
                    _ => p,
                })
                .unwrap_or_default();
            use base64::Engine as _;
            let icon = format!(
                "data:image/svg+xml;base64,{}",
                base64::engine::general_purpose::STANDARD
                    .encode(include_str!("../resources/icon.svg"))
            );
            Some(serde_json::json!({
                "version": pw_version::VERSION,
                "commit": pw_version::COMMIT,
                "date": pw_version::COMMIT_DATE,
                "engine": format!("WebKit {}", bundle_version("com.apple.WebKit").unwrap_or_default()),
                "safari": crate::page::installed_safari_version().unwrap_or_default(),
                "system": format!("macOS {}", system.trim_start_matches("Version ")),
                "chip": if cfg!(target_arch = "aarch64") { "apple" } else { "intel" },
                "updates": crate::updater::active(),
                "profile": profile,
                "icon": icon,
                "licence": include_str!("../../../LICENSE"),
                "notices": concat!(
                    include_str!("assistant/pi.licenses.txt"),
                    "\n",
                    include_str!("assistant/rich.licenses.txt")
                ),
                "source": "https://github.com/purowser/purowser",
                "report": "https://github.com/purowser/purowser/issues/new",
            }))
        }
        "check_updates" => Some(serde_json::json!({ "checking": crate::updater::check_now() })),
        "show_profile" => {
            let shown = profile_folder().is_some_and(|dir| {
                let url = objc2_foundation::NSURL::fileURLWithPath(&NSString::from_str(
                    &dir.to_string_lossy(),
                ));
                let urls = objc2_foundation::NSArray::from_retained_slice(&[url]);
                objc2_app_kit::NSWorkspace::sharedWorkspace()
                    .activateFileViewerSelectingURLs(&urls);
                true
            });
            Some(serde_json::json!({ "shown": shown }))
        }
        _ => None,
    }
}

fn history_strings() -> serde_json::Value {
    use pw_i18n as l;
    serde_json::json!({
        "lang": l::LANGUAGE_CODE(),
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
pub fn icons_answer(body: &serde_json::Value) -> serde_json::Value {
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

pub fn icons(sites: Vec<String>) -> serde_json::Map<String, serde_json::Value> {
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

/// The browser's own confirmation for what a page asked that widens what agents may do (a workflow step that acts
/// outside the page, sharing passwords, an approval set to Allow): a sheet on the front window (a modal alert when
/// there is none) with `message`, `informative`, `allow` and Cancel. `yes` runs on `allow`, `no` otherwise. A page's
/// request alone never widens anything: the words come from the browser, never from the request.
pub fn confirm(
    mtm: MainThreadMarker,
    message: &str,
    informative: &str,
    allow: &str,
    no: impl Fn() + 'static,
    yes: impl Fn() + 'static,
) {
    let (yes, no) = (std::rc::Rc::new(yes), std::rc::Rc::new(no));
    let (on_sheet, no_sheet) = (yes.clone(), no.clone());
    let alert = objc2_app_kit::NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(message));
    alert.setInformativeText(&NSString::from_str(informative));
    alert.addButtonWithTitle(&NSString::from_str(allow));
    alert.addButtonWithTitle(&NSString::from_str(pw_i18n::HISTORY_CANCEL()));
    let block = block2::RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
        if response == objc2_app_kit::NSAlertFirstButtonReturn {
            on_sheet();
        } else {
            no_sheet();
        }
    });
    let mut window = None;
    crate::app::in_front_window(|w| window = Some(objc2::Message::retain(w.ns_window())));
    match window {
        Some(w) if w.attachedSheet().is_none() => {
            alert.beginSheetModalForWindow_completionHandler(&w, Some(&block))
        }
        // A sheet already there (another question): this one waits for no answer, nothing changes.
        Some(_) => no(),
        None => {
            if alert.runModal() == objc2_app_kit::NSAlertFirstButtonReturn {
                yes();
            } else {
                no();
            }
        }
    }
}

/// What the browser's page `name` shows changed elsewhere: its open tabs, in every window, read it again.
pub fn changed(name: &'static str) {
    crate::window::defer(move || {
        let windows = crate::app::try_with_state(|s| s.windows.clone()).unwrap_or_default();
        for w in windows {
            if let Ok(w) = w.try_borrow() {
                w.tell_own_pages(name);
            }
        }
    });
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
        assert!(known("purowser://settings"));
        assert!(known("purowser://passwords"));
        assert!(!known("purowser://nothing"));
        assert!(!known("https://history"));
        assert!(!known("purowser-assistant://history"));
        assert!(is_internal("purowser:x"));
        assert!(!is_internal("purowser-assistant://panel"));
    }
}
