//! The session's network proxy in the macOS host (D-14).
//!
//! - Starts `pw-net` for the profile and points the profile's data store at it (`proxyConfigurations`, macOS 14+).
//! - Trusts its CA in the pages' navigation delegate, and nowhere else.
//! - Attributes requests to pages.
//! - Turns proxy events into journal entries and agent events.
//!
//! Decryption is on by default in headless sessions, and off in the user's browser until they turn it on (menu, or
//! an agent's request they allow).

use std::collections::HashMap;
use std::ffi::{CString, c_char, c_void};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{msg_send, sel};
use objc2_foundation::{NSArray, NSString};
use objc2_web_kit::WKWebsiteDataStore;
use pw_net::{Attribution, Config, Hooks, NetEvent, Proxy, RequestMeta};
use pw_protocol::types::{ActionId, PageId};

/// Present in the profile while the user wants HTTPS decrypted in their browser.
const DECRYPT_FILE: &str = "network-decrypt";
/// Present while the user lets agents read the network contents of their own tabs.
const CONTENTS_FILE: &str = "network-contents";
/// Agents may read the HTTPS contents of their own tabs, from the engine (D-40; decryption stays off, so sites
/// keep talking to WebKit itself: the compatibility survey). On by default in headless sessions.
static CONTENTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Requests that start this long after an action ended still count as caused by it (D-10 window).
pub(crate) const ACTION_TAIL: Duration = Duration::from_millis(1500);

static PROXY: OnceLock<Proxy> = OnceLock::new();
static PROFILE: OnceLock<PathBuf> = OnceLock::new();

thread_local! {
    static MENU_ITEM: std::cell::RefCell<Option<Retained<objc2_app_kit::NSMenuItem>>> =
        const { std::cell::RefCell::new(None) };
}

#[link(name = "Network", kind = "framework")]
unsafe extern "C" {
    fn nw_endpoint_create_host(hostname: *const c_char, port: *const c_char) -> *mut AnyObject;
    fn nw_proxy_config_create_http_connect(
        endpoint: *mut AnyObject,
        tls: *mut AnyObject,
    ) -> *mut AnyObject;
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecCertificateCreateWithData(alloc: *const c_void, data: *const c_void) -> *const c_void;
    fn SecTrustSetAnchorCertificates(trust: *const c_void, certs: *const c_void) -> i32;
    fn SecTrustSetAnchorCertificatesOnly(trust: *const c_void, only: u8) -> i32;
    fn SecTrustEvaluateWithError(trust: *const c_void, error: *mut *const c_void) -> bool;
    fn SecTrustCopyCertificateChain(trust: *const c_void) -> *const c_void;
    fn SecTrustCopyPolicies(trust: *const c_void, policies: *mut *const c_void) -> i32;
    fn SecTrustCreateWithCertificates(
        certs: *const c_void,
        policies: *const c_void,
        trust: *mut *const c_void,
    ) -> i32;
    fn SecTrustSetNetworkFetchAllowed(trust: *const c_void, allowed: u8) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDataCreate(alloc: *const c_void, bytes: *const u8, len: isize) -> *const c_void;
    fn CFArrayCreate(
        alloc: *const c_void,
        values: *const *const c_void,
        n: isize,
        cb: *const c_void,
    ) -> *const c_void;
    fn CFRelease(p: *const c_void);
    static kCFTypeArrayCallBacks: c_void;
}

// ── Start, settings ─────────────────────────────────────────────────────────────────────────────────────────

/// Starts the proxy for `profile`. Call once, before the first page is created.
pub fn start(profile: &Path) {
    let _ = PROFILE.set(profile.to_path_buf());
    let headless = crate::app::headless();
    let mut config = Config::new(profile.join("network"));
    // Off unless asked for: decrypting puts the proxy's own TLS client in front of the site, which bot checks and
    // some sites refuse. Agents read contents from the engine instead (`contents`).
    config.decrypt = profile.join(DECRYPT_FILE).exists();
    CONTENTS.store(
        headless || profile.join(CONTENTS_FILE).exists(),
        std::sync::atomic::Ordering::Relaxed,
    );
    config.bodies = headless;
    #[cfg(feature = "test-hooks")]
    test_overrides(&mut config);
    match Proxy::start(config, Arc::new(HostHooks)) {
        Ok(p) => {
            crate::log::log(format!(
                "network proxy on 127.0.0.1:{} (decrypt {})",
                p.port(),
                p.decrypt()
            ));
            let _ = PROXY.set(p);
        }
        Err(e) => crate::log::log(format!("network proxy failed to start: {e}")),
    }
}

/// Test builds: `PUROWSER_NET_HOSTS=host:port=127.0.0.1:port,…` resolves made-up hosts (loopback pages bypass the
/// proxy), `PUROWSER_NET_ROOTS=<file.der>,…` trusts test servers' CAs upstream.
#[cfg(feature = "test-hooks")]
fn test_overrides(config: &mut Config) {
    if let Ok(hosts) = std::env::var("PUROWSER_NET_HOSTS") {
        for pair in hosts.split(',').filter(|p| !p.is_empty()) {
            if let Some((from, to)) = pair.split_once('=')
                && let Ok(addr) = to.parse()
            {
                config.host_overrides.insert(from.to_string(), addr);
            }
        }
    }
    if let Ok(roots) = std::env::var("PUROWSER_NET_ROOTS") {
        for f in roots.split(',').filter(|p| !p.is_empty()) {
            // io-ok: test builds only, once at launch before the run loop.
            if let Ok(der) = std::fs::read(f) {
                config.extra_roots.push(der);
            }
        }
    }
}

/// Test builds: `PUROWSER_TEST_PAGE_ROOTS=<file.der>,…` are CAs pages trust, so a test server's HTTPS loads in a
/// page through a tunnel the proxy doesn't decrypt (the engine's own route, as a real site's).
#[cfg(feature = "test-hooks")]
fn test_page_roots() -> &'static [Vec<u8>] {
    static ROOTS: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    ROOTS.get_or_init(|| {
        std::env::var("PUROWSER_TEST_PAGE_ROOTS")
            .unwrap_or_default()
            .split(',')
            .filter(|p| !p.is_empty())
            // io-ok: test builds only, once, small files.
            .filter_map(|f| std::fs::read(f).ok())
            .collect()
    })
}

#[cfg(not(feature = "test-hooks"))]
fn test_page_roots() -> &'static [Vec<u8>] {
    &[]
}

pub fn proxy() -> Option<&'static Proxy> {
    PROXY.get()
}

pub fn decrypt() -> bool {
    PROXY.get().is_some_and(Proxy::decrypt)
}

/// Whether agents may read the network contents of their own tabs.
pub fn contents() -> bool {
    CONTENTS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Lets agents read their tabs' contents, or stops it; remembered for the user's browser.
pub fn set_contents(on: bool) {
    CONTENTS.store(on, std::sync::atomic::Ordering::Relaxed);
    if !on {
        crate::control::end_all_watches();
    }
    if let Some(profile) = PROFILE.get()
        && !crate::app::headless()
    {
        let file = profile.join(CONTENTS_FILE);
        if on {
            let _ = std::fs::write(&file, b""); // io-ok: tiny marker file, on a user action
        } else {
            let _ = std::fs::remove_file(&file); // io-ok: tiny marker file, on a user action
        }
    }
    crate::log::log(format!(
        "agents reading their tabs' network contents: {}",
        if on { "on" } else { "off" }
    ));
}

/// Turns decryption on or off; remembered for the user's browser.
pub fn set_decrypt(on: bool) {
    let Some(p) = PROXY.get() else { return };
    p.set_decrypt(on);
    if let Some(profile) = PROFILE.get()
        && !crate::app::headless()
    {
        // An empty marker file, touched only when the user or an allowed agent flips the switch.
        let file = profile.join(DECRYPT_FILE);
        if on {
            let _ = std::fs::write(&file, b""); // io-ok: tiny marker file, on a user action
        } else {
            let _ = std::fs::remove_file(&file); // io-ok: tiny marker file, on a user action
        }
    }
    MENU_ITEM.with(|m| {
        if let Some(item) = m.borrow().as_ref() {
            item.setState(if on { 1 } else { 0 });
        }
    });
    crate::log::log(format!(
        "network decryption {}",
        if on { "on" } else { "off" }
    ));
}

pub fn set_menu_item(item: Retained<objc2_app_kit::NSMenuItem>) {
    item.setState(if decrypt() { 1 } else { 0 });
    MENU_ITEM.with(|m| *m.borrow_mut() = Some(item));
}

/// A value the user typed for an agent (`act.fill_secret`): redacted from everything agents see of the traffic.
pub fn add_secret(value: &str) {
    // A very short value would mask that substring in everything agents see (and make `workflow.save` refuse
    // innocent text): passwords and codes shorter than this aren't masked.
    if value.chars().count() < MIN_SECRET {
        return;
    }
    if let Some(p) = PROXY.get() {
        p.add_secret(value);
    }
    let mut typed = TYPED.lock().unwrap_or_else(|e| e.into_inner());
    if !typed.iter().any(|v| v == value) {
        typed.push(value.to_string());
    }
}

const MIN_SECRET: usize = 4;

/// The digits of a card number: 14 to 19 of them, between spaces, dots or dashes at most, the check digit right.
fn card_digits(value: &str) -> Option<String> {
    let digits: String = value
        .chars()
        .filter(|c| !matches!(c, ' ' | '.' | '-'))
        .collect();
    if !(14..=19).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let sum: u32 = digits
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, b)| {
            let d = u32::from(b - b'0');
            match (i % 2, d * 2) {
                (0, _) => d,
                (_, twice) if twice > 9 => twice - 9,
                (_, twice) => twice,
            }
        })
        .sum();
    sum.is_multiple_of(10).then_some(digits)
}

/// Numbers an agent typed itself: it knows them, and they are no secret from it (a parcel's number, a barcode).
static AGENT_TYPED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Text an agent types into a page: a number of a card's shape in it is its own, not the user's card.
pub fn agent_typed(text: &str) {
    let Some(digits) = card_digits(text.trim()) else {
        return;
    };
    let mut typed = AGENT_TYPED.lock().unwrap_or_else(|e| e.into_inner());
    if !typed.contains(&digits) {
        if typed.len() >= 64 {
            typed.remove(0);
        }
        typed.push(digits);
    }
}

/// A card number a page holds that no agent typed (`card_watch.js`: the user typed it, or the page kept it): masked
/// in everything agents read, in the forms a request carries it in.
pub fn add_card(value: &str) {
    let value = value.trim();
    let Some(digits) = card_digits(value) else {
        return;
    };
    if AGENT_TYPED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&digits)
    {
        return;
    }
    // As typed, bare, and in groups of four as a form or a script would send them.
    let groups = |between: &str| {
        digits
            .as_bytes()
            .chunks(4)
            .map(|c| String::from_utf8_lossy(c).into_owned())
            .collect::<Vec<_>>()
            .join(between)
    };
    for form in [
        value.to_string(),
        value.replace(' ', "+"),
        value.replace(' ', "%20"),
        groups(" "),
        groups("+"),
        groups("%20"),
        groups("-"),
        digits.clone(),
    ] {
        add_secret(&form);
    }
}

/// Secrets the browser typed into pages (saved passwords, the user's secrets for agents): never in what an agent
/// reads of a page either.
static TYPED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// `text` (a page helper's JSON answer) with every typed secret shown as `⟦pw:secret⟧`, wherever the page put it
/// (a field the site swapped for a text box, a copy in a span).
/// `text` with no credential in it: the values the browser knows as secrets (cookies, credential headers, tokens
/// in addresses, what it typed as a secret) and token-shaped values become placeholders. For page text on its way
/// to a model: no credential reaches one, in any case.
pub fn mask_text(text: String) -> String {
    let text = mask_typed(text);
    match PROXY.get() {
        Some(p) => p.mask_text(&text),
        // No proxy (it failed to start): no secret it saw to mask, token-shaped values all the same.
        None => pw_net::mask_tokens(&text),
    }
}

/// An address as a model may see it: credentials in its query (a token, a signature) as their slot's placeholder,
/// the rest as `mask_text` masks text.
pub fn mask_url(url: String) -> String {
    let url = mask_typed(url);
    match PROXY.get() {
        Some(p) => p.mask_url(&url),
        None => pw_net::mask_tokens(&url),
    }
}

/// Every string of `v` as `mask_text` masks text (the secrets the browser typed, those the session saw, token-shaped
/// values), keys and addresses' queries left as they are: an answer, an event or a journal entry an agent may read.
/// A string with nothing to mask is left untouched.
pub fn mask_json(v: &mut serde_json::Value) {
    {
        let typed = TYPED.lock().unwrap_or_else(|e| e.into_inner());
        if !typed.is_empty() {
            mask_typed_json(v, &typed);
        }
    }
    match PROXY.get() {
        Some(p) => p.mask_json(v),
        None => tokens_json(v),
    }
}

fn mask_typed_json(v: &mut serde_json::Value, typed: &[String]) {
    use serde_json::Value;
    match v {
        Value::String(s) => {
            for secret in typed {
                if !secret.is_empty() && s.contains(secret.as_str()) {
                    *s = s.replace(secret.as_str(), "⟦pw:secret⟧");
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|i| mask_typed_json(i, typed)),
        Value::Object(map) => map.values_mut().for_each(|i| mask_typed_json(i, typed)),
        _ => {}
    }
}

fn tokens_json(v: &mut serde_json::Value) {
    use serde_json::Value;
    match v {
        Value::String(s) => {
            let masked = pw_net::mask_tokens(s);
            if masked != *s {
                *s = masked;
            }
        }
        Value::Array(items) => items.iter_mut().for_each(tokens_json),
        Value::Object(map) => map.values_mut().for_each(tokens_json),
        _ => {}
    }
}

pub fn mask_typed(text: String) -> String {
    let typed = TYPED.lock().unwrap_or_else(|e| e.into_inner());
    if typed.is_empty() {
        return text;
    }
    let mut out = text;
    for secret in typed.iter() {
        // As JSON writes it inside a string.
        let escaped = serde_json::to_string(secret).unwrap_or_default();
        let escaped = escaped.trim_start_matches('"').trim_end_matches('"');
        if !escaped.is_empty() && out.contains(escaped) {
            out = out.replace(escaped, "⟦pw:secret⟧");
        }
    }
    out
}

// ── WebKit side ─────────────────────────────────────────────────────────────────────────────────────────────

/// Points a data store object at the proxy (`PageConfig::data_store` keeps the one object every page uses).
pub fn configure_store(store: &WKWebsiteDataStore) {
    let Some(p) = PROXY.get() else { return };
    let selector = sel!(setProxyConfigurations:);
    let supported: bool = unsafe { msg_send![store, respondsToSelector: selector] };
    if !supported {
        crate::log::log("network proxy: this macOS has no data store proxy configurations");
        return;
    }
    let host = CString::new("127.0.0.1").expect("no NUL");
    let port = CString::new(p.port().to_string()).expect("no NUL");
    unsafe {
        let endpoint = nw_endpoint_create_host(host.as_ptr(), port.as_ptr());
        let Some(config) = Retained::from_raw(nw_proxy_config_create_http_connect(
            endpoint,
            std::ptr::null_mut(),
        )) else {
            return;
        };
        let configs = NSArray::from_retained_slice(&[config]);
        let _: () = msg_send![store, setProxyConfigurations: &*configs];
    }
}

/// `objc_msgSend` without objc2's debug-build check: WebKit's challenge object forwards `protectionSpace` at run
/// time, which the check reports as a missing method, and `SecTrustRef` arguments don't match its encodings.
unsafe fn send0(obj: *const c_void, sel: Sel) -> *const c_void {
    let f: unsafe extern "C" fn(*const c_void, Sel) -> *const c_void =
        unsafe { std::mem::transmute(objc2::ffi::objc_msgSend as *const ()) };
    unsafe { f(obj, sel) }
}

unsafe fn send1(obj: *const c_void, sel: Sel, arg: *const c_void) -> *const c_void {
    let f: unsafe extern "C" fn(*const c_void, Sel, *const c_void) -> *const c_void =
        unsafe { std::mem::transmute(objc2::ffi::objc_msgSend as *const ()) };
    unsafe { f(obj, sel, arg) }
}

/// Answers a server-trust challenge for a certificate minted by the session CA: `Some((UseCredential,
/// credential))`. Anything else (`None`) gets WebKit's default handling: real certificates of tunnels that aren't
/// decrypted are checked by the system as usual.
pub fn trust_challenge(challenge: &AnyObject) -> Option<*const c_void> {
    let p = PROXY.get()?;
    unsafe {
        let space = send0(
            challenge as *const AnyObject as *const c_void,
            sel!(protectionSpace),
        );
        if space.is_null() {
            return None;
        }
        let method = send0(space, sel!(authenticationMethod)) as *const NSString;
        if method.is_null() || (*method).to_string() != "NSURLAuthenticationMethodServerTrust" {
            return None;
        }
        let trust = send0(space, sel!(serverTrust));
        if trust.is_null() {
            return None;
        }
        // Checked on a copy, offline: this runs on the main thread, and a check that may fetch (revocation, a
        // missing intermediate) held it half a second. The challenge's own trust is left as it came unless the
        // certificate is the browser's (then it is anchored as checked), so a site's real one is checked by the
        // system as usual.
        let chain = SecTrustCopyCertificateChain(trust);
        if chain.is_null() {
            return None;
        }
        let mut policies: *const c_void = std::ptr::null();
        SecTrustCopyPolicies(trust, &mut policies);
        let mut copy: *const c_void = std::ptr::null();
        let made =
            SecTrustCreateWithCertificates(chain, policies, &mut copy) == 0 && !copy.is_null();
        CFRelease(chain);
        if !policies.is_null() {
            CFRelease(policies);
        }
        if !made {
            return None;
        }
        SecTrustSetNetworkFetchAllowed(copy, 0);
        let anchor = |trust: *const c_void, der: &[u8]| {
            let data = CFDataCreate(std::ptr::null(), der.as_ptr(), der.len() as isize);
            let cert = SecCertificateCreateWithData(std::ptr::null(), data);
            let ok = !cert.is_null() && {
                let certs =
                    CFArrayCreate(std::ptr::null(), &cert, 1, &raw const kCFTypeArrayCallBacks);
                SecTrustSetAnchorCertificates(trust, certs);
                SecTrustSetAnchorCertificatesOnly(trust, 1);
                let ok = SecTrustEvaluateWithError(trust, std::ptr::null_mut());
                CFRelease(certs);
                ok
            };
            if !cert.is_null() {
                CFRelease(cert);
            }
            CFRelease(data);
            ok
        };
        let ca = p.ca_der();
        let root = std::iter::once(ca.as_slice())
            .chain(test_page_roots().iter().map(Vec::as_slice))
            .find(|der| anchor(copy, der));
        CFRelease(copy);
        let root = root?;
        // The credential carries the challenge's trust: anchored as the copy was, offline too.
        SecTrustSetNetworkFetchAllowed(trust, 0);
        if !anchor(trust, root) {
            return None;
        }
        let class =
            objc2::class!(NSURLCredential) as *const objc2::runtime::AnyClass as *const c_void;
        let credential = send1(class, sel!(credentialForTrust:), trust);
        (!credential.is_null()).then_some(credential)
    }
}

// ── Attribution ─────────────────────────────────────────────────────────────────────────────────────────────

struct PageNet {
    page: PageId,
    /// The agent that owns the page (`None`: the user's tab).
    owner: Option<String>,
    /// An agent allowed to work in the user's tab.
    grantee: Option<String>,
    url: Option<String>,
    /// Main-frame navigation decided but maybe not committed yet.
    pending: Option<String>,
    action: Option<(ActionId, Option<Instant>)>,
}

/// Keyed by the page's web view address (the navigation delegate only knows its web view).
static PAGES: Mutex<Option<HashMap<usize, PageNet>>> = Mutex::new(None);

fn with_pages<T>(f: impl FnOnce(&mut HashMap<usize, PageNet>) -> T) -> T {
    let mut g = PAGES.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

/// What the host knows about a page now (call when it opens and when its URL, owner or grant changes).
pub fn page_seen(
    view: usize,
    page: PageId,
    owner: Option<String>,
    grantee: Option<String>,
    url: Option<String>,
) {
    with_pages(|p| {
        let e = p.entry(view).or_insert_with(|| PageNet {
            page: page.clone(),
            owner: None,
            grantee: None,
            url: None,
            pending: None,
            action: None,
        });
        e.page = page;
        e.owner = owner;
        e.grantee = grantee;
        if url.is_some() && url != e.url {
            // The URL changes when a navigation starts, sometimes before its request reaches the proxy: keep
            // the decided navigation until another replaces it, so that request is still the page's.
            if e.pending.as_deref().map(without_fragment) != url.as_deref().map(without_fragment) {
                e.pending = None;
            }
            e.url = url;
        }
    });
}

/// Whether the web view at `view` shows an agent's own page.
pub fn agent_view(view: usize) -> bool {
    with_pages(|p| p.get(&view).is_some_and(|e| e.owner.is_some()))
}

/// Whether the web view at `view` is known to be an agent's page, or a user's tab an agent was granted.
pub fn agents_or_granted_view(view: usize) -> bool {
    with_pages(|p| {
        p.get(&view)
            .is_some_and(|e| e.owner.is_some() || e.grantee.is_some())
    })
}

/// Whether `agent` has a page of its own open.
pub fn owns_pages(agent: &str) -> bool {
    with_pages(|p| p.values().any(|e| e.owner.as_deref() == Some(agent)))
}

/// Whether the web view at `view` shows a page of the user's own that no agent holds: a page the browser knows, of
/// no agent, lent to none. Anything else (a view it doesn't know of) is not.
pub fn users_own_view(view: usize) -> bool {
    with_pages(|p| {
        p.get(&view)
            .is_some_and(|e| e.owner.is_none() && e.grantee.is_none())
    })
}

pub fn page_gone(view: usize) {
    with_pages(|p| p.remove(&view));
}

/// From `decidePolicyForNavigationAction` (main frame): the request is about to leave.
pub fn navigation_decided(view: usize, url: String) {
    with_pages(|p| {
        if let Some(e) = p.get_mut(&view) {
            e.pending = Some(url);
        }
    });
}

pub fn action_started(page: &PageId, action: &ActionId) {
    with_pages(|p| {
        if let Some(e) = p.values_mut().find(|e| &e.page == page) {
            e.action = Some((action.clone(), None));
        }
    });
}

pub fn action_ended(page: &PageId) {
    with_pages(|p| {
        if let Some((_, end)) = p
            .values_mut()
            .find(|e| &e.page == page)
            .and_then(|e| e.action.as_mut())
        {
            *end = Some(Instant::now());
        }
    });
}

fn without_fragment(u: &str) -> &str {
    u.split('#').next().unwrap_or(u)
}

fn origin(u: &str) -> Option<&str> {
    let rest = u.split_once("://")?.1;
    let end = rest.find('/').unwrap_or(rest.len());
    Some(&u[..u.len() - rest.len() + end])
}

/// The host of an origin or URL (`https://a.test:8443/x` → `a.test`).
pub fn host_of_origin(u: &str) -> Option<&str> {
    host_of(u)
}

fn host_of(u: &str) -> Option<&str> {
    let o = origin(u)?;
    let h = o.split_once("://")?.1;
    Some(
        h.rsplit_once(':')
            .filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit()))
            .map_or(h, |(h, _)| h),
    )
}

/// Which page made a request: the main-frame navigation it decided, otherwise by `Referer` (exact page URL, then
/// origin) or `Origin`. Ambiguous matches name the agent when all candidates are its pages, and no page.
/// (`Sec-Fetch-*` would help, but browsers send it only to secure origins.)
fn attribute(r: &RequestMeta<'_>) -> Attribution {
    let header = |n: &str| r.headers.get(n).and_then(|v| v.to_str().ok());
    let navigation = header("sec-fetch-mode") == Some("navigate")
        && header("sec-fetch-dest") == Some("document");
    let url = without_fragment(r.url);
    with_pages(|pages| {
        let all: Vec<&PageNet> = pages.values().collect();
        let mut found: Vec<&PageNet> = all
            .iter()
            .copied()
            .filter(|p| p.pending.as_deref().map(without_fragment) == Some(url))
            .collect();
        if found.is_empty() && navigation {
            // A reload: the page's own URL.
            found = all
                .iter()
                .copied()
                .filter(|p| p.url.as_deref().map(without_fragment) == Some(url))
                .collect();
        }
        if found.is_empty()
            && let Some(referer) = header("referer").map(without_fragment)
        {
            found = all
                .iter()
                .copied()
                .filter(|p| p.url.as_deref().map(without_fragment) == Some(referer))
                .collect();
            if found.is_empty() {
                found = all
                    .iter()
                    .copied()
                    .filter(|p| {
                        p.url.as_deref().and_then(origin).is_some()
                            && p.url.as_deref().and_then(origin) == origin(referer)
                    })
                    .collect();
            }
        }
        if found.is_empty()
            && let Some(o) = header("origin")
        {
            found = all
                .iter()
                .copied()
                .filter(|p| p.url.as_deref().and_then(origin) == Some(o))
                .collect();
        }
        // A tunnel that isn't decrypted: only its host is known.
        if found.is_empty() && r.method == "CONNECT" {
            let host = host_of(r.url);
            found = all
                .iter()
                .copied()
                .filter(|p| p.url.as_deref().and_then(host_of) == host)
                .collect();
        }
        match found.as_slice() {
            [] => Attribution::default(),
            [p] => Attribution {
                page: Some(p.page.clone()),
                owner: p.owner.clone(),
                action: p.action.as_ref().and_then(|(id, end)| {
                    end.is_none_or(|e| e.elapsed() < ACTION_TAIL)
                        .then(|| id.clone())
                }),
            },
            many => {
                let owner = many[0].owner.clone();
                Attribution {
                    page: None,
                    owner: many
                        .iter()
                        .all(|p| p.owner == owner)
                        .then_some(owner)
                        .flatten(),
                    action: None,
                }
            }
        }
    })
}

/// The caller's traffic and that of a tab currently lent to it, including headless.
pub fn may_see(agent: &str, a: &Attribution) -> bool {
    if a.owner.as_deref() == Some(agent) {
        return true;
    }
    let Some(page) = &a.page else { return false };
    with_pages(|p| {
        p.values()
            .any(|e| &e.page == page && e.grantee.as_deref() == Some(agent))
    })
}

struct HostHooks;

impl Hooks for HostHooks {
    fn attribute(&self, r: &RequestMeta<'_>) -> Attribution {
        attribute(r)
    }

    fn send(&self, request: &pw_net::Outgoing) -> Option<Result<pw_net::Incoming, String>> {
        Some(crate::own_client::send(request))
    }

    /// Held requests and WebSockets go to the owning agent's events; finished exchanges of agent pages to its
    /// journal. Starts aren't recorded (`net.list` shows pending requests); a page load can make hundreds.
    fn event(&self, e: NetEvent) {
        if e.kind == "net.request" {
            return;
        }
        let Some(agent) = e.owner.as_deref() else {
            return;
        };
        let data = serde_json::to_value(&e.summary).unwrap_or_default();
        match (&e.summary.page, e.kind) {
            (Some(page), "net.held" | "net.ws") => {
                crate::events::publish(agent, page.clone(), e.kind, data)
            }
            (page, _) => crate::journal::record(
                agent,
                page.as_ref(),
                e.kind,
                e.summary.action.as_ref(),
                &data,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    /// A card number is known by its digits alone: 14 to 19, the check digit right, however it is grouped.
    #[test]
    fn a_card_number_is_known_by_its_digits() {
        for card in [
            "5555555555554444",
            "4242 4242 4242 4242",
            "3782-822463-10005",
            "6011.1111.1111.1117",
        ] {
            assert!(super::card_digits(card).is_some(), "{card}");
        }
        for other in [
            "4242 4242 4242 4241",
            "9780306406157",
            "1234567890123",
            "42424242424242424242",
            "4242 4242 4242 424x",
            "",
        ] {
            assert!(super::card_digits(other).is_none(), "{other}");
        }
    }

    use super::*;

    #[test]
    fn origins_and_hosts() {
        assert_eq!(origin("https://a.test/x?y"), Some("https://a.test"));
        assert_eq!(origin("http://a.test:8080"), Some("http://a.test:8080"));
        assert_eq!(host_of("https://a.test:8443/p"), Some("a.test"));
        assert_eq!(host_of("https://[::1]:8443/p"), Some("[::1]"));
    }

    #[test]
    fn requests_are_attributed_by_navigation_referer_and_origin() {
        let mut h = http::HeaderMap::new();
        page_seen(
            1,
            PageId("p1.1".into()),
            Some("a1".into()),
            None,
            Some("https://shop.test/cart".into()),
        );
        page_seen(
            2,
            PageId("p1.2".into()),
            None,
            Some("a2".into()),
            Some("https://news.test/".into()),
        );
        navigation_decided(1, "https://shop.test/checkout".into());
        h.insert("sec-fetch-mode", "navigate".parse().unwrap());
        h.insert("sec-fetch-dest", "document".parse().unwrap());
        let nav = attribute(&RequestMeta {
            method: "GET",
            url: "https://shop.test/checkout#top",
            headers: &h,
        });
        assert_eq!(nav.page, Some(PageId("p1.1".into())));
        assert_eq!(nav.owner.as_deref(), Some("a1"));

        let mut h = http::HeaderMap::new();
        h.insert("referer", "https://news.test/".parse().unwrap());
        let sub = attribute(&RequestMeta {
            method: "GET",
            url: "https://cdn.test/a.js",
            headers: &h,
        });
        assert_eq!(sub.page, Some(PageId("p1.2".into())));
        assert_eq!(sub.owner, None, "the user's tab");
        assert!(may_see("a2", &sub), "granted to a2");
        assert!(!may_see("a1", &sub));

        let mut h = http::HeaderMap::new();
        h.insert("origin", "https://shop.test".parse().unwrap());
        let api = attribute(&RequestMeta {
            method: "POST",
            url: "https://api.test/pay",
            headers: &h,
        });
        assert_eq!(api.page, Some(PageId("p1.1".into())));

        action_started(&PageId("p1.1".into()), &ActionId("x7".into()));
        let during = attribute(&RequestMeta {
            method: "POST",
            url: "https://api.test/pay",
            headers: &h,
        });
        assert_eq!(during.action, Some(ActionId("x7".into())));
        action_ended(&PageId("p1.1".into()));
        page_gone(1);
        page_gone(2);
    }

    #[test]
    fn a_navigation_whose_url_changed_first_is_still_the_pages() {
        let page = PageId("p9.1".into());
        page_seen(
            91,
            page.clone(),
            Some("a9".into()),
            None,
            Some("http://site.test/a".into()),
        );
        navigation_decided(91, "http://site.test/b".into());
        // The web view's URL changes before the request reaches the proxy (plain HTTP: no `Sec-Fetch-*`).
        page_seen(
            91,
            page.clone(),
            Some("a9".into()),
            None,
            Some("http://site.test/b".into()),
        );
        action_started(&page, &ActionId("x9".into()));
        let nav = attribute(&RequestMeta {
            method: "GET",
            url: "http://site.test/b",
            headers: &http::HeaderMap::new(),
        });
        assert_eq!(nav.page, Some(page.clone()));
        assert_eq!(nav.action, Some(ActionId("x9".into())));
        action_ended(&page);
        page_gone(91);
    }
}
