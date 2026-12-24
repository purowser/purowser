//! Moving a session's site data to another machine (D-15, D-17): cookies (HttpOnly included) from the data
//! store's cookie store, and each origin's localStorage and IndexedDB, read and written by a hidden page loaded at that
//! origin without touching the network (`loadHTMLString` with the origin as base URL). sessionStorage is per tab and
//! doesn't travel; nor do IndexedDB values that can't be cloned into JSON (Blob, File, CryptoKey…: counted as
//! partial). The blob is JSON sealed with AES-256-GCM.
//!
//! The functions block their (connection) thread and do the WebKit work on the main thread.

use std::collections::BTreeMap;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, Message};
use objc2_app_kit::NSWindow;
use objc2_foundation::{NSArray, NSDate, NSDictionary, NSHTTPCookie, NSSet, NSString, NSURL};
use objc2_web_kit::WKWebsiteDataStore;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAGIC: &[u8; 4] = b"PWX1";
const FORMAT: &str = "purowser-site-data";
const STEP: Duration = Duration::from_secs(30);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub cookies: u32,
    pub origins: u32,
    pub records: u32,
    pub partial: u32,
}

#[derive(Serialize, Deserialize)]
struct Blob {
    format: String,
    version: u32,
    created: u64,
    cookies: Vec<Cookie>,
    origins: BTreeMap<String, OriginData>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Cookie {
    name: String,
    value: String,
    domain: String,
    path: String,
    /// Seconds since the epoch; absent for a session cookie.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires: Option<f64>,
    secure: bool,
    http_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    same_site: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct OriginData {
    #[serde(default)]
    local_storage: BTreeMap<String, String>,
    /// localStorage's `[key, value]` pairs of which one isn't whole characters (`units` in `ENC_JS`), tagged. An older
    /// build doesn't know them, and leaves them out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    packed: Vec<Value>,
    /// As written by `DUMP_JS` (databases → stores → `[key, value]` records, values tagged where JSON can't hold them).
    #[serde(default)]
    indexed_db: Vec<Value>,
    #[serde(default)]
    partial: u32,
}

impl OriginData {
    fn is_empty(&self) -> bool {
        self.local_storage.is_empty() && self.packed.is_empty() && self.indexed_db.is_empty()
    }

    fn records(&self) -> u32 {
        let idb: usize = self
            .indexed_db
            .iter()
            .flat_map(|d| d["stores"].as_array().cloned().unwrap_or_default())
            .map(|s| s["records"].as_array().map_or(0, Vec::len))
            .sum();
        (self.local_storage.len() + self.packed.len() + idb) as u32
    }
}

// ── Encryption ──────────────────────────────────────────────────────────────────────────────────────────────

pub fn new_key() -> Result<[u8; 32], String> {
    let mut k = [0u8; 32];
    SystemRandom::new()
        .fill(&mut k)
        .map_err(|_| "no randomness".to_string())?;
    Ok(k)
}

fn seal(key: &[u8; 32], plain: &[u8]) -> Result<Vec<u8>, String> {
    let mut nonce = [0u8; 12];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| "no randomness".to_string())?;
    let k = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).map_err(|_| "bad key")?);
    let mut buf = plain.to_vec();
    k.seal_in_place_append_tag(
        Nonce::assume_unique_for_key(nonce),
        Aad::from(MAGIC),
        &mut buf,
    )
    .map_err(|_| "sealing failed")?;
    Ok([&MAGIC[..], &nonce, &buf].concat())
}

fn open(key: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>, String> {
    if blob.len() < 4 + 12 + 16 || &blob[..4] != MAGIC {
        return Err("not a Purowser site data blob".into());
    }
    let nonce = Nonce::try_assume_unique_for_key(&blob[4..16]).map_err(|_| "bad nonce")?;
    let k = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key).map_err(|_| "bad key")?);
    let mut buf = blob[16..].to_vec();
    let plain = k
        .open_in_place(nonce, Aad::from(MAGIC), &mut buf)
        .map_err(|_| "wrong key, or the blob was changed")?;
    Ok(plain.to_vec())
}

// ── Main-thread plumbing ────────────────────────────────────────────────────────────────────────────────────

/// Runs `f` on the main thread and waits for what it sends (at most `STEP`).
fn on_main<T: Send + 'static>(
    f: impl FnOnce(MainThreadMarker, mpsc::Sender<T>) + Send + 'static,
) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    dispatch2::DispatchQueue::main()
        .exec_async(move || f(MainThreadMarker::new().expect("main thread"), tx));
    rx.recv_timeout(STEP)
        .map_err(|_| "the browser did not answer in time".to_string())
}

fn store(mtm: MainThreadMarker) -> Option<Retained<WKWebsiteDataStore>> {
    let config = crate::app::with_state(|s| crate::page::PageConfig::for_profile(&s.profile))?;
    Some(config.data_store(mtm))
}

thread_local! {
    /// The hidden page (and its window) used to reach origins' storage, while an export or import runs.
    static WORKER: std::cell::RefCell<Option<(Rc<crate::page::Page>, Retained<NSWindow>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Opens the hidden page; its load events go to the returned channel.
fn start_worker() -> Result<mpsc::Receiver<bool>, String> {
    on_main(|mtm, tx| {
        let (loaded_tx, loaded_rx) = mpsc::channel();
        let Some(config) =
            crate::app::with_state(|s| crate::page::PageConfig::for_profile(&s.profile))
        else {
            return;
        };
        let sink: crate::page::Sink = Rc::new(move |e| {
            let done = match e {
                crate::page::PageEvent::Finished => Some(true),
                crate::page::PageEvent::Failed { .. } => Some(false),
                _ => None,
            };
            if let Some(d) = done {
                let _ = loaded_tx.send(d);
            }
        });
        let page = Rc::new(crate::page::Page::new(mtm, &config, sink));
        page.keep_running_when_occluded();
        // In a browser window's content area, hidden, like any page: the cookie store ignores API writes while the
        // only web views on the data store live elsewhere (agent stage, an offscreen window).
        let Some(window) = crate::app::with_state(|s| s.windows.first().cloned()).flatten() else {
            return;
        };
        let Ok(w) = window.try_borrow() else { return };
        w.host_helper_view(page.webview());
        let window = w.ns_window().retain();
        drop(w);
        WORKER.with(|w| *w.borrow_mut() = Some((page, window)));
        let _ = tx.send(loaded_rx);
    })
}

fn stop_worker() {
    let _ = on_main(|_, tx: mpsc::Sender<()>| {
        if let Some((page, window)) = WORKER.with(|w| w.borrow_mut().take()) {
            page.webview().removeFromSuperview();
            // Released outside this callback.
            crate::window::defer(move || drop((page, window)));
        }
        let _ = tx.send(());
    });
}

/// Loads an empty document at `origin` (no network) and runs `body` in Purowser's world there.
/// Owner of the short-lived tab cookies are loaded in; no agent can name it (agent names are given by clients,
/// and this one has a character `hello` tokens can't carry).
const IMPORT_OWNER: &str = "purowser import";

/// Work on a browser window, run on the main thread.
type WindowCall = Box<dyn FnOnce(&mut crate::window::BrowserWindow) -> Option<bool> + Send>;

/// Loads `url` in a short-lived background tab and waits for it.
fn load_at(url: &str) -> Result<(), String> {
    let url = url.to_string();
    let opened = on_main(move |_, tx| {
        let windows = crate::app::with_state(|s| s.windows.clone()).unwrap_or_default();
        let r = windows.first().and_then(|w| {
            let mut w = w.try_borrow_mut().ok()?;
            let tab = w.open_tab(
                pw_core::tabs::Owner::Agent(IMPORT_OWNER.into()),
                Some(&url),
                false,
            );
            Some((w.id(), tab))
        });
        let _ = tx.send(r);
    })?
    .ok_or("no browser window")?;
    let with_window = move |f: WindowCall| {
        on_main(move |_, tx| {
            let windows = crate::app::with_state(|s| s.windows.clone()).unwrap_or_default();
            let r = windows
                .iter()
                .find(|w| w.try_borrow().is_ok_and(|w| w.id() == opened.0))
                .and_then(|w| f(&mut *w.try_borrow_mut().ok()?));
            let _ = tx.send(r);
        })
    };
    let deadline = std::time::Instant::now() + STEP;
    let mut done = false;
    while !done && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        done = with_window(Box::new(move |w| w.tab_loaded(opened.1)))? == Some(true);
    }
    let _ = with_window(Box::new(move |w| {
        w.close_tab(opened.1);
        None
    }));
    if done {
        Ok(())
    } else {
        Err("the load did not finish".into())
    }
}

fn run_at(origin: &str, loaded: &mpsc::Receiver<bool>, body: String) -> Result<String, String> {
    while loaded.try_recv().is_ok() {}
    let base = if origin.contains("://") {
        format!("{origin}/")
    } else {
        origin.to_string()
    };
    on_main(move |_, tx| {
        let ok = WORKER.with(|w| {
            let w = w.borrow();
            let Some((page, _)) = w.as_ref() else {
                return false;
            };
            let Some(url) = NSURL::URLWithString(&NSString::from_str(&base)) else {
                return false;
            };
            unsafe {
                page.webview().loadHTMLString_baseURL(
                    &NSString::from_str(
                        "<!doctype html><meta charset=utf-8><title>purowser</title>",
                    ),
                    Some(&url),
                )
            };
            true
        });
        let _ = tx.send(ok);
    })?
    .then_some(())
    .ok_or("the worker page is gone")?;
    match loaded.recv_timeout(STEP) {
        Ok(true) => {}
        _ => return Err(format!("{origin}: the worker page did not load")),
    }
    let r = on_main(move |_, tx| {
        WORKER.with(|w| {
            let w = w.borrow();
            match w.as_ref() {
                Some((page, _)) => page.call_isolated(&body, move |r| {
                    let _ = tx.send(r);
                }),
                None => {
                    let _ = tx.send(Err("the worker page is gone".into()));
                }
            }
        })
    })?;
    r.map_err(|e| format!("{origin}: {e}"))
}

// ── Cookies ─────────────────────────────────────────────────────────────────────────────────────────────────

fn is_loopback(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]") || host.starts_with("127.")
}

/// `Thu, 01 Jan 1970 00:00:00 GMT`.
fn http_date(secs: f64) -> String {
    let secs = secs.max(0.0) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = {
        // H. Hinnant's civil-from-days.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        (yoe + era * 400 + i64::from(m <= 2), m, d)
    };
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{}, {d:02} {} {y} {:02}:{:02}:{:02} GMT",
        DAYS[days.rem_euclid(7) as usize],
        MONTHS[(m - 1) as usize],
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// The cookie's attributes after `name=value`.
fn attributes(c: &Cookie, http_only: bool) -> String {
    let mut a = format!("; Path={}", c.path);
    if c.domain.starts_with('.') {
        a.push_str(&format!("; Domain={}", c.domain.trim_start_matches('.')));
    }
    if let Some(t) = c.expires {
        a.push_str(&format!("; Expires={}", http_date(t)));
    }
    if c.secure {
        a.push_str("; Secure");
    }
    if http_only && c.http_only {
        a.push_str("; HttpOnly");
    }
    match c.same_site.as_deref() {
        Some("lax") => a.push_str("; SameSite=Lax"),
        Some("strict") => a.push_str("; SameSite=Strict"),
        Some("none") if c.secure => a.push_str("; SameSite=None"),
        _ => {}
    }
    a
}

/// Writes cookies the way sites do. The proxy stages a `Set-Cookie` response for a one-off URL on the cookie's host;
/// the worker page, loaded at that origin, fetches it, and the engine takes the cookies as from any site (HttpOnly
/// and Secure included). Loopback hosts never go through the proxy: their cookies are set by script, and HttpOnly
/// ones there can't travel (counted as partial). Returns (written, partial).
/// With `loaded` (the worker page's loads), only loopback hosts' cookies; without, only the others.
fn write_cookies(
    cookies: &[Cookie],
    origins: &[String],
    loaded: Option<&mpsc::Receiver<bool>>,
) -> Result<(u32, u32), String> {
    let Some(proxy) = crate::net::proxy() else {
        return write_cookies_api(cookies.to_vec()).map(|n| (n, 0));
    };
    // Grouped by the origin to set them from: secure cookies from https, others from the origin the page used.
    let mut groups: BTreeMap<String, Vec<&Cookie>> = BTreeMap::new();
    for c in cookies {
        let host = c.domain.trim_start_matches('.').to_string();
        let known = origins.iter().find(|o| {
            crate::net::host_of_origin(o) == Some(host.as_str())
                && (!c.secure || o.starts_with("https://"))
        });
        let origin = match known {
            Some(o) => o.clone(),
            None => format!("{}://{host}", if c.secure { "https" } else { "http" }),
        };
        groups.entry(origin).or_default().push(c);
    }
    let (mut written, mut partial) = (0u32, 0u32);
    for (origin, group) in groups {
        let host = crate::net::host_of_origin(&origin)
            .unwrap_or_default()
            .to_string();
        if is_loopback(&host) != loaded.is_some() {
            continue;
        }
        if let Some(loaded) = loaded {
            let mut js = String::new();
            for c in &group {
                if c.http_only {
                    partial += 1;
                    continue;
                }
                let line = format!("{}={}{}", c.name, c.value, attributes(c, false));
                js.push_str(&format!(
                    "document.cookie = {};\n",
                    serde_json::to_string(&line).unwrap_or_default()
                ));
                written += 1;
            }
            run_at(&origin, loaded, format!("{js}return 'ok'"))?;
            continue;
        }
        let token = new_key().map(|k| k.iter().map(|b| format!("{b:02x}")).collect::<String>())?;
        let path = format!("/.well-known/purowser-cookies/{token}");
        let url = format!("{origin}{path}");
        let headers = group
            .iter()
            .map(|c| {
                pw_protocol::net::Header::new(
                    "Set-Cookie",
                    format!("{}={}{}", c.name, c.value, attributes(c, true)),
                )
            })
            .collect();
        proxy.stage(
            &url,
            pw_protocol::net::Mock {
                status: 200,
                headers,
                body: Some("<!doctype html><title>cookies</title>".into()),
                body_base64: None,
            },
        );
        // An ordinary page load through the proxy, in a short-lived tab.
        let r = load_at(&url);
        proxy.unstage(&url);
        match r {
            Ok(()) => written += group.len() as u32,
            other => {
                crate::log::log(format!("import: cookies for {origin} not set: {other:?}"));
                partial += group.len() as u32;
            }
        }
    }
    Ok((written, partial))
}

fn read_cookies() -> Result<Vec<Cookie>, String> {
    on_main(|mtm, tx| {
        let Some(store) = store(mtm) else { return };
        let tx = std::cell::Cell::new(Some(tx));
        let keep = store.clone();
        let block = block2::RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
            let _ = &keep;
            let cookies = unsafe { cookies.as_ref() };
            let out: Vec<Cookie> = cookies
                .iter()
                .map(|c| Cookie {
                    name: c.name().to_string(),
                    value: c.value().to_string(),
                    domain: c.domain().to_string(),
                    path: c.path().to_string(),
                    expires: c.expiresDate().map(|d| d.timeIntervalSince1970()),
                    secure: c.isSecure(),
                    http_only: c.isHTTPOnly(),
                    same_site: c
                        .sameSitePolicy()
                        .map(|p| p.to_string().to_ascii_lowercase()),
                })
                .collect();
            if let Some(tx) = tx.take() {
                let _ = tx.send(out);
            }
        });
        unsafe { store.httpCookieStore().getAllCookies(&block) };
    })
}

/// WebKit's cookie API: only a fallback (no proxy). Its writes are dropped silently while the profile has no user
/// tab with a page (seen on headless hosts, whose tabs all belong to agents), and gone with them.
fn write_cookies_api(cookies: Vec<Cookie>) -> Result<u32, String> {
    on_main(move |_, tx| {
        // The store as the worker page uses it.
        let Some(store) = WORKER.with(|w| {
            w.borrow()
                .as_ref()
                .map(|(page, _)| unsafe { page.webview().configuration().websiteDataStore() })
        }) else {
            return;
        };
        let made: Vec<Retained<NSHTTPCookie>> = cookies.iter().filter_map(ns_cookie).collect();
        let n = made.len() as u32;
        if made.is_empty() {
            let _ = tx.send(0);
            return;
        }
        // One at a time; the store (and its cookie store) stay alive until the last one is written.
        let cookie_store = unsafe { store.httpCookieStore() };
        let left = Rc::new(std::cell::Cell::new(made.len()));
        let tx = Rc::new(std::cell::Cell::new(Some(tx)));
        for c in &made {
            let (left, tx, keep) = (
                left.clone(),
                tx.clone(),
                (store.clone(), cookie_store.clone()),
            );
            let block = block2::RcBlock::new(move || {
                let _ = &keep;
                left.set(left.get() - 1);
                if left.get() == 0
                    && let Some(tx) = tx.take()
                {
                    let _ = tx.send(n);
                }
            });
            unsafe { cookie_store.setCookie_completionHandler(c, Some(&block)) };
        }
    })
}

fn ns_cookie(c: &Cookie) -> Option<Retained<NSHTTPCookie>> {
    use objc2_foundation::{
        NSHTTPCookieDomain, NSHTTPCookieExpires, NSHTTPCookieName, NSHTTPCookieOriginURL,
        NSHTTPCookiePath, NSHTTPCookieSameSiteLax, NSHTTPCookieSameSitePolicy,
        NSHTTPCookieSameSiteStrict, NSHTTPCookieSecure, NSHTTPCookieValue,
    };
    let s = |v: &str| -> Retained<AnyObject> {
        Retained::into_super(Retained::into_super(NSString::from_str(v)))
    };
    // A domain cookie's domain starts with a dot; one without was host-only, and is recreated as one from an origin
    // (a `Domain` makes a domain cookie, which can't be set for an IP address and would widen its scope).
    let (scope_key, scope) = match c.domain.starts_with('.') {
        true => (unsafe { NSHTTPCookieDomain }, c.domain.clone()),
        false => (
            unsafe { NSHTTPCookieOriginURL },
            format!(
                "{}://{}/",
                if c.secure { "https" } else { "http" },
                c.domain
            ),
        ),
    };
    let mut keys: Vec<&NSString> = unsafe {
        vec![
            NSHTTPCookieName,
            NSHTTPCookieValue,
            scope_key,
            NSHTTPCookiePath,
        ]
    };
    let mut values = vec![s(&c.name), s(&c.value), s(&scope), s(&c.path)];
    if let Some(t) = c.expires {
        keys.push(unsafe { NSHTTPCookieExpires });
        values.push(Retained::into_super(Retained::into_super(
            NSDate::dateWithTimeIntervalSince1970(t),
        )));
    }
    if c.secure {
        keys.push(unsafe { NSHTTPCookieSecure });
        values.push(s("TRUE"));
    }
    // Not in Foundation's named keys, but how `properties` reports HttpOnly, and honoured when creating one.
    let http_only = NSString::from_str("HttpOnly");
    if c.http_only {
        keys.push(&http_only);
        values.push(s("TRUE"));
    }
    match c.same_site.as_deref() {
        Some("lax") => {
            keys.push(unsafe { NSHTTPCookieSameSitePolicy });
            values.push(s(&unsafe { NSHTTPCookieSameSiteLax }.to_string()));
        }
        Some("strict") => {
            keys.push(unsafe { NSHTTPCookieSameSitePolicy });
            values.push(s(&unsafe { NSHTTPCookieSameSiteStrict }.to_string()));
        }
        _ => {}
    }
    let dict = NSDictionary::from_retained_objects(&keys, &values);
    unsafe { NSHTTPCookie::cookieWithProperties(&dict) }
}

// ── Origins ─────────────────────────────────────────────────────────────────────────────────────────────────

/// Registrable domains WebKit holds localStorage / IndexedDB for.
fn data_domains() -> Result<Vec<String>, String> {
    on_main(|mtm, tx| {
        let Some(store) = store(mtm) else { return };
        let types = unsafe {
            NSSet::from_slice(&[
                objc2_web_kit::WKWebsiteDataTypeLocalStorage,
                objc2_web_kit::WKWebsiteDataTypeIndexedDBDatabases,
            ])
        };
        let tx = std::cell::Cell::new(Some(tx));
        let block = block2::RcBlock::new(
            move |records: NonNull<NSArray<objc2_web_kit::WKWebsiteDataRecord>>| {
                let names = unsafe { records.as_ref() }
                    .iter()
                    .map(|r| unsafe { r.displayName() }.to_string().to_ascii_lowercase())
                    .collect();
                if let Some(tx) = tx.take() {
                    let _ = tx.send(names);
                }
            },
        );
        unsafe { store.fetchDataRecordsOfTypes_completionHandler(&types, &block) };
    })
}

/// Origins to visit: those opened in the profile under a domain with data (first), then guesses for the domain's
/// plain https origins (not for IP addresses or `localhost`). Returns (origin, seen).
fn candidate_origins(domains: &[String]) -> Result<Vec<(String, bool)>, String> {
    let seen: Vec<String> = on_main(|_, tx| {
        let list = crate::app::with_state(|s| s.origins.iter().map(str::to_string).collect())
            .unwrap_or_default();
        let _ = tx.send(list);
    })?;
    let mut out: Vec<(String, bool)> = Vec::new();
    let has = |out: &[(String, bool)], o: &str| out.iter().any(|(x, _)| x == o);
    for d in domains {
        let host_matches = |o: &str| {
            let host = o.split_once("://").map_or(o, |(_, h)| h);
            let host = host
                .rsplit_once(':')
                .filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit()))
                .map_or(host, |(h, _)| h);
            host == d || host.ends_with(&format!(".{d}"))
        };
        for o in seen.iter().filter(|o| host_matches(o)) {
            if !has(&out, o) {
                out.push((o.clone(), true));
            }
        }
        let ip = d.parse::<std::net::IpAddr>().is_ok() || d.starts_with('['); // io-ok: parsing only
        if ip || d == "localhost" {
            continue;
        }
        for o in [format!("https://{d}"), format!("https://www.{d}")] {
            if !has(&out, &o) {
                out.push((o, false));
            }
        }
    }
    Ok(out)
}

// ── Export / import ─────────────────────────────────────────────────────────────────────────────────────────

const ENC_JS: &str = r#"
const b64 = u => { let s = ''; for (let i = 0; i < u.length; i++) s += String.fromCharCode(u[i]); return btoa(s); };
const unb64 = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));
// A string that isn't whole characters (a site packed data into text) travels as its 16-bit units: read as JSON it would
// lose them.
const units = s => ({$units: b64(new Uint8Array(Uint16Array.from({length: s.length}, (_, i) => s.charCodeAt(i)).buffer))});
const enc = v => {
  if (typeof v === 'string') return v.isWellFormed() ? v : units(v);
  if (v === null || v === undefined || typeof v === 'boolean') return v === undefined ? {$undef: 1} : v;
  if (typeof v === 'number') return Number.isFinite(v) ? v : {$num: String(v)};
  if (typeof v === 'bigint') return {$bigint: v.toString()};
  if (v instanceof Date) return {$date: v.getTime()};
  if (v instanceof ArrayBuffer) return {$bytes: b64(new Uint8Array(v)), $type: 'ArrayBuffer'};
  if (ArrayBuffer.isView(v)) return {$bytes: b64(new Uint8Array(v.buffer, v.byteOffset, v.byteLength)), $type: v.constructor.name};
  if (Array.isArray(v)) return v.map(enc);
  if (v instanceof Map) return {$map: [...v].map(([k, x]) => [enc(k), enc(x)])};
  if (v instanceof Set) return {$set: [...v].map(enc)};
  if (v instanceof RegExp) return {$re: [v.source, v.flags]};
  if (Object.getPrototypeOf(v) === Object.prototype || Object.getPrototypeOf(v) === null) {
    if (!Object.keys(v).every(k => k.isWellFormed())) return {$pairs: Object.entries(v).map(([k, x]) => [enc(k), enc(x)])};
    const o = {}; for (const k of Object.keys(v)) o[k] = enc(v[k]);
    return Object.keys(o).some(k => k.startsWith('$')) ? {$obj: o} : o;
  }
  throw new Error('untransferable');
};
const dec = v => {
  if (v === null || typeof v !== 'object') return v;
  if (Array.isArray(v)) return v.map(dec);
  if ('$undef' in v) return undefined;
  if ('$units' in v) { let s = ''; for (const u of new Uint16Array(unb64(v.$units).buffer)) s += String.fromCharCode(u); return s; }
  if ('$pairs' in v) return Object.fromEntries(v.$pairs.map(([k, x]) => [dec(k), dec(x)]));
  if ('$num' in v) return Number(v.$num);
  if ('$bigint' in v) return BigInt(v.$bigint);
  if ('$date' in v) return new Date(v.$date);
  if ('$bytes' in v) { const u = unb64(v.$bytes); return v.$type === 'ArrayBuffer' ? u.buffer : new globalThis[v.$type](u.buffer); }
  if ('$map' in v) return new Map(v.$map.map(([k, x]) => [dec(k), dec(x)]));
  if ('$set' in v) return new Set(v.$set.map(dec));
  if ('$re' in v) return new RegExp(v.$re[0], v.$re[1]);
  const src = '$obj' in v ? v.$obj : v; const o = {};
  for (const k of Object.keys(src)) o[k] = dec(src[k]);
  return o;
};
const req = r => new Promise((res, rej) => { r.onsuccess = () => res(r.result); r.onerror = () => rej(r.error); });
"#;

const DUMP_JS: &str = r#"
const out = {local_storage: {}, packed: [], indexed_db: [], partial: 0};
for (let i = 0; i < localStorage.length; i++) {
  const k = localStorage.key(i), v = localStorage.getItem(k);
  if (k.isWellFormed() && v.isWellFormed()) out.local_storage[k] = v; else out.packed.push([enc(k), enc(v)]);
}
const dbs = indexedDB.databases ? await indexedDB.databases() : [];
for (const info of dbs) {
  const db = await req(indexedDB.open(info.name));
  const d = {name: info.name, version: db.version, stores: []};
  for (const name of db.objectStoreNames) {
    const st = db.transaction(name).objectStore(name);
    const s = {name, key_path: st.keyPath, auto_increment: st.autoIncrement, indexes: [], records: []};
    for (const ix of st.indexNames) { const i = st.index(ix); s.indexes.push({name: ix, key_path: i.keyPath, unique: i.unique, multi_entry: i.multiEntry}); }
    const keys = await req(st.getAllKeys()); const values = await req(st.getAll());
    for (let i = 0; i < keys.length; i++) { try { s.records.push([enc(keys[i]), enc(values[i])]); } catch (e) { out.partial++; } }
    d.stores.push(s);
  }
  db.close();
  out.indexed_db.push(d);
}
return JSON.stringify(out);
"#;

const WRITE_JS: &str = r#"
let records = 0;
for (const [k, v] of Object.entries(data.local_storage)) { localStorage.setItem(k, v); records++; }
for (const [k, v] of data.packed) { localStorage.setItem(dec(k), dec(v)); records++; }
for (const d of data.indexed_db) {
  await req(indexedDB.deleteDatabase(d.name));
  const open = indexedDB.open(d.name, Math.max(1, d.version));
  open.onupgradeneeded = () => {
    for (const s of d.stores) {
      const opts = {autoIncrement: s.auto_increment};
      if (s.key_path !== null) opts.keyPath = s.key_path;
      const st = open.result.createObjectStore(s.name, opts);
      for (const ix of s.indexes) st.createIndex(ix.name, ix.key_path, {unique: ix.unique, multiEntry: ix.multi_entry});
    }
  };
  const db = await req(open);
  for (const s of d.stores) {
    const tx = db.transaction(s.name, 'readwrite'); const st = tx.objectStore(s.name);
    for (const [k, v] of s.records) { if (s.key_path === null) st.put(dec(v), dec(k)); else st.put(dec(v)); records++; }
    await new Promise((res, rej) => { tx.oncomplete = res; tx.onerror = () => rej(tx.error); tx.onabort = () => rej(tx.error); });
  }
  db.close();
}
return JSON.stringify({records});
"#;

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Collects and seals the session's site data. Blocks the calling (non-main) thread.
pub fn export(key: &[u8; 32]) -> Result<(Vec<u8>, Counts), String> {
    let cookies = read_cookies()?;
    let domains = data_domains()?;
    let candidates = candidate_origins(&domains)?;
    let mut origins = BTreeMap::new();
    let mut counts = Counts {
        cookies: cookies.len() as u32,
        ..Default::default()
    };
    if !candidates.is_empty() {
        let loaded = start_worker()?;
        for (origin, seen) in &candidates {
            // A guessed origin that can't hold storage is just skipped; a page's own origin that fails is
            // counted as data left behind.
            let text = match run_at(origin, &loaded, format!("{ENC_JS}{DUMP_JS}")) {
                Ok(t) => t,
                Err(e) if *seen => {
                    crate::log::log(format!("export: {e}"));
                    counts.partial += 1;
                    continue;
                }
                Err(_) => continue,
            };
            let data: OriginData = match serde_json::from_str(&text) {
                Ok(d) => d,
                // A name that isn't whole characters: a database can't be made under another one.
                Err(e) => {
                    crate::log::log(format!("export: {origin}: {e}"));
                    counts.partial += 1;
                    continue;
                }
            };
            counts.partial += data.partial;
            if !data.is_empty() {
                counts.records += data.records();
                origins.insert(origin.clone(), data);
            }
        }
        stop_worker();
    }
    counts.origins = origins.len() as u32;
    let blob = Blob {
        format: FORMAT.into(),
        version: 1,
        created: now_ms(),
        cookies,
        origins,
    };
    let plain = serde_json::to_vec(&blob).map_err(|e| e.to_string())?;
    Ok((seal(key, &plain)?, counts))
}

/// Opens a blob and writes its site data into this session. Blocks the calling (non-main) thread.
pub fn import(key: &[u8; 32], sealed: &[u8]) -> Result<Counts, String> {
    let plain = open(key, sealed)?;
    let blob: Blob = serde_json::from_slice(&plain).map_err(|e| format!("damaged blob: {e}"))?;
    if blob.format != FORMAT || blob.version != 1 {
        return Err(format!(
            "unsupported blob ({} v{})",
            blob.format, blob.version
        ));
    }
    let mut counts = Counts {
        origins: blob.origins.len() as u32,
        ..Default::default()
    };
    // Cookies set while no web view uses the store are dropped silently (seen on a headless host started without a
    // page): the worker page is up and has loaded a document first.
    let origin_list: Vec<String> = blob.origins.keys().cloned().collect();
    // Through the network first (short-lived tabs); then, with the worker page, loopback cookies and storage.
    let (written, partial) = write_cookies(&blob.cookies, &origin_list, None)?;
    counts.cookies = written;
    counts.partial += partial;
    let loaded = start_worker()?;
    let result = (|| {
        let (written, partial) = write_cookies(&blob.cookies, &origin_list, Some(&loaded))?;
        counts.cookies += written;
        counts.partial += partial;
        {
            for (origin, data) in &blob.origins {
                counts.partial += data.partial;
                let json = serde_json::to_string(&serde_json::json!({
                    "local_storage": data.local_storage, "packed": data.packed, "indexed_db": data.indexed_db,
                }))
                .map_err(|e| e.to_string())?;
                let text = run_at(
                    origin,
                    &loaded,
                    format!("{ENC_JS}const data = {json};{WRITE_JS}"),
                )?;
                let r: Value = serde_json::from_str(&text).map_err(|e| format!("{origin}: {e}"))?;
                counts.records += r["records"].as_u64().unwrap_or(0) as u32;
            }
        }
        Ok::<_, String>(())
    })();
    stop_worker();
    result?;
    // Origins written here are origins of this profile now (a later export finds them).
    let names: Vec<String> = blob.origins.keys().cloned().collect();
    let _ = on_main(move |_, tx| {
        crate::app::with_state(|s| {
            for o in &names {
                if s.origins.record(o) {
                    s.origins_dirty = true;
                }
            }
        });
        let _ = tx.send(());
    });
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_blobs_open_only_with_their_key_and_unchanged() {
        let key = new_key().unwrap();
        let sealed = seal(&key, b"site data").unwrap();
        assert_eq!(open(&key, &sealed).unwrap(), b"site data");
        assert!(open(&new_key().unwrap(), &sealed).is_err(), "other key");
        let mut changed = sealed.clone();
        *changed.last_mut().unwrap() ^= 1;
        assert!(open(&key, &changed).is_err(), "tampered");
        assert!(open(&key, b"PWX1short").is_err());
    }
}
