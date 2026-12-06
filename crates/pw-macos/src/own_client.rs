//! The browser's own HTTP requests (`net.send`, a replay, a workflow's data step), sent with the system's HTTP
//! client set up as the engine's is: a server sees the same TLS hello and HTTP/2 preface as from the engine's pages,
//! and the same loader's request headers. Another client's connection is told from a browser's before it has said a
//! word, so a request an agent learned from a page and sends again must not arrive on one.
//!
//! No cookies and no cache of its own: what a request carries is what the caller gave it (credentials only as
//! resolved placeholders). A request's cookies are handed to the loader through a store of its own for that one
//! request, so that they leave where the engine's leave. A redirect is answered as it came, not followed. A request that names no browser gets the
//! user agent the engine's pages send: the system's client would otherwise name this app.
//!
//! The response's headers come as the system keeps them: one value per name, repeats joined with commas. Cookies
//! are taken apart again (`split_cookies`), since each is hidden from an agent on its own.

use std::sync::OnceLock;
use std::sync::mpsc;
use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{
    NSData, NSDictionary, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSNumber, NSObject,
    NSObjectProtocol, NSString, NSURL, NSURLRequest, NSURLResponse, NSURLSession,
    NSURLSessionConfiguration, NSURLSessionTask,
};

/// Whether Safari gets the system's newer HTTP loader on this Mac (the system's own switch for it): WebKit gives
/// that loader to Safari by name only while the switch is on. `None`: this macOS has no such switch.
pub fn safari_uses_newer_loader() -> Option<bool> {
    // SAFETY: a lookup by name in the images already loaded; null when the system has no such function.
    let switch = unsafe {
        libc::dlsym(
            libc::RTLD_DEFAULT,
            c"nw_settings_get_unified_http_enabled".as_ptr(),
        )
    };
    if switch.is_null() {
        return None;
    }
    // SAFETY: the system's function takes nothing and answers a bool.
    Some(unsafe {
        std::mem::transmute::<*mut libc::c_void, extern "C" fn() -> bool>(switch)
    }())
}

define_class!(
    /// The session's delegate: a redirect is the answer, not a request to follow it.
    #[unsafe(super(NSObject))]
    #[name = "PWOwnClientDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    impl Delegate {
        #[unsafe(method(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:))]
        fn redirect(
            &self,
            _session: &NSURLSession,
            _task: &NSURLSessionTask,
            _response: &NSHTTPURLResponse,
            _request: &NSURLRequest,
            done: &block2::DynBlock<dyn Fn(*mut NSURLRequest)>,
        ) {
            done.call((std::ptr::null_mut(),));
        }
    }
);

struct Session(Retained<NSURLSession>);
// SAFETY: `NSURLSession` is documented thread-safe; this one is made once and only used to start tasks.
unsafe impl Send for Session {}
unsafe impl Sync for Session {}

fn session() -> &'static NSURLSession {
    static SESSION: OnceLock<Session> = OnceLock::new();
    &SESSION.get_or_init(|| Session(make_session(false))).0
}

/// A session set up as the engine's loader is. `cookies`: with a cookie store of its own, which the loader reads
/// itself (`CookieSession`); else none.
fn make_session(cookies: bool) -> Retained<NSURLSession> {
    // SAFETY: Foundation's configuration and session calls, with the types they take.
    unsafe {
        let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();
        if cookies {
            config.setHTTPShouldSetCookies(true);
            config.setHTTPCookieAcceptPolicy(objc2_foundation::NSHTTPCookieAcceptPolicy::Always);
        } else {
            config.setHTTPShouldSetCookies(false);
            config.setHTTPCookieStorage(None);
        }
        config.setURLCache(None);
        // The loader Safari uses on this Mac (private; a system without it keeps its one loader).
        let newer: bool = msg_send![&*config, respondsToSelector: objc2::sel!(set_usesNWLoader:)];
        if newer && safari_uses_newer_loader() == Some(true) {
            let yes = NSNumber::new_bool(true);
            let _: () =
                msg_send![&*config, setValue: &*yes, forKey: &*NSString::from_str("_usesNWLoader")];
        }
        let delegate: Retained<Delegate> = msg_send![Delegate::alloc(), init];
        let delegate: &AnyObject = &delegate;
        msg_send![
            objc2::class!(NSURLSession),
            sessionWithConfiguration: &*config,
            delegate: delegate,
            delegateQueue: Option::<&AnyObject>::None
        ]
    }
}

/// A session for a request that carries cookies. The engine's loader adds a page's cookies from its store, after
/// its own headers; a `Cookie` set on a request by hand lands among the others wherever it is set (measured: every
/// place tried). So the request's cookies go into this session's own store, which the loader reads as the engine's
/// does, for that one request: one request at a time per session (its store is never another's), emptied after
/// (the answer's cookies with it). A few, so that requests side by side don't wait on one another, each keeping its
/// own connections.
struct CookieSession {
    session: Retained<NSURLSession>,
    store: Retained<objc2_foundation::NSHTTPCookieStorage>,
}
// SAFETY: as `Session`; the store is only touched under the session's lock.
unsafe impl Send for CookieSession {}

const COOKIE_SESSIONS: usize = 4;

fn cookie_sessions() -> &'static [std::sync::Mutex<CookieSession>] {
    static SESSIONS: OnceLock<Vec<std::sync::Mutex<CookieSession>>> = OnceLock::new();
    SESSIONS.get_or_init(|| {
        (0..COOKIE_SESSIONS)
            .filter_map(|_| {
                let session = make_session(true);
                let store = session.configuration().HTTPCookieStorage()?;
                Some(std::sync::Mutex::new(CookieSession { session, store }))
            })
            .collect()
    })
}

/// A free cookie session, or the next one to come free.
fn cookie_session() -> Option<std::sync::MutexGuard<'static, CookieSession>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let all = cookie_sessions();
    if all.is_empty() {
        return None;
    }
    for s in all {
        if let Ok(guard) = s.try_lock() {
            return Some(guard);
        }
    }
    let i = NEXT.fetch_add(1, Ordering::Relaxed) % all.len();
    Some(all[i].lock().unwrap_or_else(|e| e.into_inner()))
}

/// Puts the cookies of a request's `Cookie` value into `store`, for `url`, so that the loader writes exactly that
/// value: each as a host-only cookie for the request's site. `false` (and the store left empty): a value the store
/// wouldn't give back byte for byte (a name twice, a part without a name), sent by hand instead.
fn fill_store(store: &objc2_foundation::NSHTTPCookieStorage, url: &NSURL, value: &str) -> bool {
    use objc2_foundation::{
        NSDate, NSHTTPCookie, NSHTTPCookieName, NSHTTPCookieOriginURL, NSHTTPCookiePath,
        NSHTTPCookieSecure, NSHTTPCookieValue,
    };
    // Why a value went by hand, in the log: never the value (it is a credential).
    let by_hand = |why: &str| {
        crate::log::log(format!(
            "a request's cookies went set by hand ({why}; {} of them)",
            value.split("; ").count()
        ));
        false
    };
    let Some((scheme, host)) = url.scheme().zip(url.host()) else {
        return by_hand("an address without a site");
    };
    let secure = scheme.to_string() == "https";
    let origin = format!("{scheme}://{host}/");
    let s = |v: &str| -> Retained<AnyObject> {
        Retained::into_super(Retained::into_super(NSString::from_str(v)))
    };
    let mut parts = Vec::new();
    for part in value.split("; ") {
        let Some((name, v)) = part.split_once('=').filter(|(name, _)| !name.is_empty()) else {
            return by_hand("a part without a name");
        };
        parts.push((name, v));
    }
    // The engine writes a site's cookies longest path first, then by name (byte order): where a name doesn't follow
    // the one before in that order, the path got shorter. Each such run gets a path of this address, the last run
    // `/`, the ones before it longer ones, so that the store gives them back in the order given.
    let mut runs = vec![0usize];
    for w in parts.windows(2) {
        let run = runs[runs.len() - 1] + usize::from(w[1].0.as_bytes() <= w[0].0.as_bytes());
        runs.push(run);
    }
    let levels = runs.last().map_or(1, |r| r + 1);
    let paths = path_levels(&url.path().map(|p| p.to_string()).unwrap_or_default());
    if levels > paths.len() {
        return by_hand("more path levels than the address has");
    }
    let mut made = Vec::new();
    for ((name, v), run) in parts.into_iter().zip(runs) {
        let path = &paths[levels - 1 - run];
        // On a secure site each is a secure cookie: what `__Secure-` and `__Host-` names ask for, and the same on
        // the wire for any other.
        let mut keys: Vec<&NSString> = unsafe {
            vec![
                NSHTTPCookieName,
                NSHTTPCookieValue,
                NSHTTPCookieOriginURL,
                NSHTTPCookiePath,
            ]
        };
        let mut values = vec![s(name), s(v), s(&origin), s(path)];
        if secure {
            keys.push(unsafe { NSHTTPCookieSecure });
            values.push(s("TRUE"));
        }
        let props = NSDictionary::from_retained_objects(&keys, &values);
        let Some(cookie) = (unsafe { NSHTTPCookie::cookieWithProperties(&props) }) else {
            return by_hand("a cookie the system wouldn't make");
        };
        made.push(cookie);
    }
    for c in &made {
        store.setCookie(c);
    }
    // What the loader will write for this address, from the store: the value given, or nothing from the store.
    let back = store
        .cookiesForURL(url)
        .map(|list| NSHTTPCookie::requestHeaderFieldsWithCookies(&list))
        .and_then(|fields| fields.objectForKey(&NSString::from_str("Cookie")))
        .map(|v| v.to_string());
    if back.as_deref() != Some(value) {
        store.removeCookiesSinceDate(&NSDate::distantPast());
        return by_hand("the store gives them back otherwise");
    }
    true
}

/// The paths a cookie can have and still go with a request for `path`, shortest first: `/`, then each of its
/// prefixes up to a `/` (with and without it), then the path itself.
fn path_levels(path: &str) -> Vec<String> {
    let mut levels = vec!["/".to_string()];
    for (i, _) in path.match_indices('/').skip(1) {
        levels.push(path[..i].to_string());
        levels.push(path[..=i].to_string());
    }
    if path.len() > 1 && !levels.iter().any(|l| l == path) {
        levels.push(path.to_string());
    }
    levels
}

/// Headers the loader writes itself, as it does for the engine's requests.
fn loaders_own(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "host" | "content-length" | "accept-encoding" | "connection" | "priority"
    )
}

/// A header name as the engine writes it on the wire, where only its lower-case form is known (a name the engine
/// knows has one spelling; another stays as it came).
fn wire_name(name: &str) -> String {
    const KNOWN: [&str; 27] = [
        "Accept",
        "Accept-Charset",
        "Accept-Language",
        "Access-Control-Request-Headers",
        "Access-Control-Request-Method",
        "Authorization",
        "Cache-Control",
        "Content-Type",
        "Cookie",
        "DNT",
        "If-Match",
        "If-Modified-Since",
        "If-None-Match",
        "If-Range",
        "If-Unmodified-Since",
        "Origin",
        "Pragma",
        "Purpose",
        "Range",
        "Referer",
        "Sec-Fetch-Dest",
        "Sec-Fetch-Mode",
        "Sec-Fetch-Site",
        "Sec-Fetch-User",
        "Upgrade-Insecure-Requests",
        "User-Agent",
        "X-Requested-With",
    ];
    if name.bytes().any(|b| b.is_ascii_uppercase()) {
        return name.to_string();
    }
    KNOWN
        .iter()
        .find(|k| k.eq_ignore_ascii_case(name))
        .map_or_else(|| name.to_string(), |k| (*k).to_string())
}

/// Sends `request` and waits for the whole response. Any thread but the main one.
pub fn send(request: &pw_net::Outgoing) -> Result<pw_net::Incoming, String> {
    let url = NSURL::URLWithString(&NSString::from_str(&request.url))
        .ok_or_else(|| format!("not a URL: {}", request.url))?;
    // Cookies through a store the loader reads (`CookieSession`), where their value comes back byte for byte.
    let cookie = request
        .headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("cookie"))
        .map(|(_, v)| v.clone());
    let with_store = cookie
        .as_ref()
        .and_then(|value| cookie_session().filter(|held| fill_store(&held.store, &url, value)));
    let headers: Vec<(String, String)> = match with_store {
        Some(_) => request
            .headers
            .iter()
            .filter(|(n, _)| !n.eq_ignore_ascii_case("cookie"))
            .cloned()
            .collect(),
        None => request.headers.clone(),
    };
    let answer = match &with_store {
        Some(held) => send_on(request, &url, &headers, &held.session, true),
        None => send_on(request, &url, &headers, session(), false),
    };
    if let Some(held) = &with_store {
        held.store
            .removeCookiesSinceDate(&objc2_foundation::NSDate::distantPast());
    }
    answer
}

/// Sends `request` (with `headers`) on `session` and waits for the whole response; `cookies`: the session's store
/// holds its cookies.
fn send_on(
    request: &pw_net::Outgoing,
    url: &NSURL,
    headers: &[(String, String)],
    session: &NSURLSession,
    cookies: bool,
) -> Result<pw_net::Incoming, String> {
    let (tx, rx) = mpsc::channel::<Result<pw_net::Incoming, String>>();
    // SAFETY: Foundation's request and session calls, with the types they take.
    unsafe {
        let req = NSMutableURLRequest::requestWithURL(url);
        req.setHTTPMethod(&NSString::from_str(&request.method));
        req.setTimeoutInterval(120.0);
        // `NSURLRequestReloadIgnoringLocalCacheData`.
        let _: () = msg_send![&*req, setCachePolicy: 1usize];
        req.setHTTPShouldHandleCookies(cookies);
        for (name, value) in outgoing(headers) {
            req.setValue_forHTTPHeaderField(
                Some(&NSString::from_str(&value)),
                &NSString::from_str(&wire_name(&name)),
            );
        }
        if !request.body.is_empty() {
            req.setHTTPBody(Some(&NSData::with_bytes(&request.body)));
        }
        let done = block2::RcBlock::new(
            move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
                let answer = match (response.as_ref(), error.as_ref()) {
                    (_, Some(e)) => Err(failure(&e.domain().to_string(), e.code())),
                    (Some(r), None) => match r.downcast_ref::<NSHTTPURLResponse>() {
                        Some(http) => Ok(incoming(http, data.as_ref())),
                        None => Err("not an HTTP response".to_string()),
                    },
                    (None, None) => Err("no response".to_string()),
                };
                let _ = tx.send(answer);
            },
        );
        let task = session.dataTaskWithRequest_completionHandler(&req, &done);
        // The loader writes `Priority` from these, as it does for the engine's requests.
        task.setPriority(urgency(headers));
        task.setPrefersIncrementalDelivery(true);
        task.resume();
    }
    rx.recv_timeout(Duration::from_secs(125))
        .map_err(|_| "timed out waiting for the response".to_string())?
}

fn incoming(http: &NSHTTPURLResponse, data: Option<&NSData>) -> pw_net::Incoming {
    let body = data.map(|d| d.to_vec()).unwrap_or_default();
    let fields: Retained<NSDictionary<AnyObject, AnyObject>> = http.allHeaderFields();
    let text = |o: &AnyObject| -> String {
        let s: Retained<NSString> = unsafe { msg_send![o, description] };
        s.to_string()
    };
    let mut headers = Vec::new();
    for key in fields.allKeys().iter() {
        let Some(value) = fields.objectForKey(&key) else {
            continue;
        };
        // Lower case, as the names travel in HTTP/2 and as this crate's own client gives them.
        let name = text(&key).to_ascii_lowercase();
        // The body arrives with its content coding undone: the headers say what it is now.
        match name.as_str() {
            "content-encoding" => {}
            "content-length" => headers.push((name, body.len().to_string())),
            "set-cookie" => {
                for cookie in split_cookies(&text(&value)) {
                    headers.push((name.clone(), cookie));
                }
            }
            _ => headers.push((name, text(&value))),
        }
    }
    headers.sort();
    pw_net::Incoming {
        status: u16::try_from(http.statusCode()).unwrap_or(0),
        headers,
        body: body.into(),
    }
}

/// The headers to set on a request, in the order to set them: what its caller gave (without the ones the loader
/// writes), the engine's user agent where none is named (the system's client would name this app), and, where the
/// caller says nothing of how the request is made (no `Sec-Fetch-*`), what the browser sends for an address typed
/// into it. A request shaped as a page's own (a replay, a workflow's step learned from one) keeps its shape.
///
/// The order matters: the loader sends headers in the order of a table of its own, where names that fall together
/// leave in an order that depends on which was set first. `TYPED` is an order of setting that leaves as the
/// browser's own navigation does (found by trying them all). A page's request (a replay) comes with its names in no
/// useful order: they are set in `SHAPED`'s, which leaves as the engine's own does for a navigation, a fetch, an XHR,
/// a fetch's post, a fetch with credentials and a form's submission alike (found against a local server, every order
/// of each kind's names tried); a page's own names follow as given, as the engine adds them after its own. A
/// captured `Accept-Language` never comes here (the loader writes it, as for the engine's requests: `pw-net`).
fn outgoing(given: &[(String, String)]) -> Vec<(String, String)> {
    const SHAPED: [&str; 10] = [
        "accept",
        "authorization",
        "content-type",
        "origin",
        "referer",
        "sec-fetch-dest",
        "upgrade-insecure-requests",
        "sec-fetch-mode",
        "sec-fetch-site",
        "user-agent",
    ];
    const TYPED: [(&str, &str); 6] = [
        ("Sec-Fetch-Dest", "document"),
        ("Upgrade-Insecure-Requests", "1"),
        ("User-Agent", ""),
        (
            "Accept",
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        ),
        ("Sec-Fetch-Site", "none"),
        ("Sec-Fetch-Mode", "navigate"),
    ];
    let given: Vec<&(String, String)> = given.iter().filter(|(n, _)| !loaders_own(n)).collect();
    let value = |name: &str| {
        given
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    };
    let mut out: Vec<(String, String)> = Vec::new();
    if !given
        .iter()
        .any(|(n, _)| n.to_ascii_lowercase().starts_with("sec-fetch-"))
    {
        for (name, typed) in TYPED {
            let v = value(name).unwrap_or_else(|| match name {
                "User-Agent" => crate::page::user_agent(),
                _ => typed.to_string(),
            });
            out.push((name.to_string(), v));
        }
        for (n, v) in given {
            if !out.iter().any(|(have, _)| have.eq_ignore_ascii_case(n)) {
                out.push((n.clone(), v.clone()));
            }
        }
        return out;
    }
    if value("user-agent").is_none() {
        out.push(("User-Agent".into(), crate::page::user_agent()));
    }
    for (n, v) in given {
        if !out.iter().any(|(have, _)| have.eq_ignore_ascii_case(n)) {
            out.push((n.clone(), v.clone()));
        }
    }
    // Stable: names outside `SHAPED` keep their order, after it.
    let place = |n: &str| {
        SHAPED
            .iter()
            .position(|s| s.eq_ignore_ascii_case(n))
            .unwrap_or(SHAPED.len())
    };
    out.sort_by_key(|(n, _)| place(n));
    out
}

/// A request's place in the queue, from which the loader writes its `Priority` header: the urgency its caller
/// named (`u=0` … `u=7`, as a page's request carries it), else a navigation's for a request that is one or says
/// nothing of how it is made, else a fetch's.
fn urgency(given: &[(String, String)]) -> f32 {
    let value = |name: &str| {
        given
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    };
    let named = value("priority").and_then(|v| {
        v.split(',')
            .find_map(|part| part.trim().strip_prefix("u="))
            .and_then(|u| u.trim().parse::<u8>().ok())
    });
    let shaped = given
        .iter()
        .any(|(n, _)| n.to_ascii_lowercase().starts_with("sec-fetch-"));
    match named {
        Some(0) => 1.0,
        Some(1 | 2) => 0.75,
        Some(3 | 4) => 0.5,
        Some(5 | 6) => 0.25,
        Some(_) => 0.0,
        None if !shaped || value("sec-fetch-mode") == Some("navigate") => 1.0,
        None => 0.5,
    }
}

/// The cookies of a `Set-Cookie` value the system joined with commas. A comma starts a new cookie where a name and
/// `=` follow it before any `;` or `,`; the comma inside a date (`Expires=Wed, 21 Oct …`) has neither.
fn split_cookies(joined: &str) -> Vec<String> {
    let mut cookies = Vec::new();
    let mut start = 0;
    for (at, _) in joined.match_indices(',') {
        let after = joined[at + 1..].trim_start();
        let name = after
            .find(['=', ';', ','])
            .map(|end| (&after[..end], &after[end..end + 1]));
        let new_cookie =
            matches!(name, Some((n, "=")) if !n.is_empty() && !n.contains(char::is_whitespace));
        if new_cookie {
            cookies.push(joined[start..at].trim().to_string());
            start = at + 1;
        }
    }
    cookies.push(joined[start..].trim().to_string());
    cookies.retain(|c| !c.is_empty());
    cookies
}

/// Why a request failed, in words of our own (the system's are in the user's language).
fn failure(domain: &str, code: isize) -> String {
    let what = match (domain, code) {
        ("NSURLErrorDomain", -1001) => "timed out",
        ("NSURLErrorDomain", -1003) => "no such host",
        ("NSURLErrorDomain", -1004) => "could not connect to the server",
        ("NSURLErrorDomain", -1005) => "the connection was lost",
        ("NSURLErrorDomain", -1009) => "not connected to the network",
        ("NSURLErrorDomain", -1022) => "the system refused a connection without TLS",
        ("NSURLErrorDomain", -1200) => "a secure connection could not be made",
        ("NSURLErrorDomain", -1206..=-1201) => "the server's certificate was not accepted",
        ("NSURLErrorDomain", -1000 | -1002) => "not a URL that can be loaded",
        ("NSURLErrorDomain", -999) => "cancelled",
        _ => "the request failed",
    };
    format!("{what} ({domain} {code})")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One request at a local listener, as it arrived (head only); the answer sets a cookie of its own.
    fn arrives(request: pw_net::Outgoing) -> (String, Result<pw_net::Incoming, String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = request
            .url
            .replace("PORT", &listener.local_addr().unwrap().port().to_string());
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut head = Vec::new();
            let mut byte = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && s.read(&mut byte).unwrap() == 1 {
                head.push(byte[0]);
            }
            s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nSet-Cookie: back=1; Path=/\r\nConnection: close\r\n\r\nok")
                .unwrap();
            String::from_utf8_lossy(&head).into_owned()
        });
        let answer = send(&pw_net::Outgoing { url, ..request });
        (server.join().unwrap(), answer)
    }

    fn names(head: &str) -> Vec<String> {
        head.lines()
            .skip(1)
            .take_while(|l| !l.is_empty())
            .filter_map(|l| l.split_once(':').map(|(n, _)| n.to_string()))
            .collect()
    }

    #[test]
    fn a_cookies_path_levels_are_the_addresses_prefixes() {
        assert_eq!(path_levels("/"), ["/"]);
        assert_eq!(path_levels(""), ["/"]);
        assert_eq!(path_levels("/c"), ["/", "/c"]);
        assert_eq!(
            path_levels("/k/sub/probe"),
            ["/", "/k", "/k/", "/k/sub", "/k/sub/", "/k/sub/probe"]
        );
        assert_eq!(path_levels("/a/"), ["/", "/a", "/a/"]);
    }

    #[test]
    fn cookies_as_sites_send_them_come_back_from_the_store_as_given() {
        let session = make_session(true);
        let store = session.configuration().HTTPCookieStorage().unwrap();
        // As the engine writes them: longest path first, then by name in byte order.
        let many: Vec<String> = (0..18).map(|i| format!("c{i:02}=v{}", 17 - i)).collect();
        let cases = [
            (
                "https://site.test/",
                "__Host-sid=abc123; __Secure-pref=dark".to_string(),
            ),
            ("https://site.test/", many.join("; ")),
            ("https://site.test/k/sub/probe", format!("deep=1; mid=1; {}", many.join("; "))),
            ("http://127.0.0.1:8765/x/y", "a=1; a=2".to_string()),
            (
                "https://site.test/",
                "1num=1; Ab=1; Alpha=1; B2=1; _ga=1; a-b=1; a.b=1; aB=1; a_b=1; alpha=1; b1=1; zeta=1; ~x=1"
                    .to_string(),
            ),
            (
                "https://site.test/a/b",
                "token=a=b==; q=\"quoted\"; empty=; z=1".to_string(),
            ),
            ("http://127.0.0.1:8765/", "a=1; b=two".to_string()),
            (
                "https://site.test/",
                "_ga=GA1.1.123.456; _gid=GA1.2.789; consent={\"a\":true}".to_string(),
            ),
        ];
        for (url, value) in cases {
            let u = NSURL::URLWithString(&NSString::from_str(url)).unwrap();
            assert!(fill_store(&store, &u, &value), "{url}: {value}");
            store.removeCookiesSinceDate(&objc2_foundation::NSDate::distantPast());
        }
        // What can't come back byte for byte is told, and leaves the store empty.
        let u = NSURL::URLWithString(&NSString::from_str("https://site.test/")).unwrap();
        // (At `/` there is one path level only: a name twice needs two.)
        for value in ["a=1; a=2", "nameless; b=2", "b=1; a=1"] {
            assert!(!fill_store(&store, &u, value), "{value}");
            assert!(store.cookies().is_none_or(|c| c.is_empty()), "{value}");
        }
    }

    #[test]
    fn a_requests_cookies_leave_where_the_engines_do() {
        let request = |cookie: &str| pw_net::Outgoing {
            method: "GET".into(),
            url: "http://127.0.0.1:PORT/c".into(),
            headers: pairs(&[
                ("Accept", "*/*"),
                ("Sec-Fetch-Site", "same-origin"),
                ("Sec-Fetch-Mode", "cors"),
                ("Sec-Fetch-Dest", "empty"),
                ("Cookie", cookie),
            ]),
            body: Default::default(),
        };
        // From the store: after the loader's own headers, the value as given.
        let (head, answer) = arrives(request("a=1; b=two"));
        assert!(answer.is_ok(), "{:?}", answer.err());
        let n = names(&head);
        let at = |name: &str| n.iter().position(|x| x == name);
        assert!(at("Cookie") > at("Accept-Encoding"), "{head}");
        assert!(head.contains("\r\nCookie: a=1; b=two\r\n"), "{head}");
        // The answer's cookie stays with that request; a plain one after carries none.
        let (head, _) = arrives(request("a=1"));
        assert!(head.contains("\r\nCookie: a=1\r\n"), "{head}");
        let plain = pw_net::Outgoing {
            headers: pairs(&[("Accept", "*/*")]),
            ..request("")
        };
        let (head, _) = arrives(plain);
        assert!(!head.contains("Cookie"), "{head}");
        // A value a store can't give back byte for byte still goes out as given (by hand).
        let (head, _) = arrives(request("a=1; a=2"));
        assert!(head.contains("\r\nCookie: a=1; a=2\r\n"), "{head}");
    }

    fn pairs(given: &[(&str, &str)]) -> Vec<(String, String)> {
        given
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn a_bare_request_goes_as_a_typed_address() {
        let names = |given: &[(&str, &str)]| -> Vec<String> {
            outgoing(&pairs(given))
                .into_iter()
                .map(|(n, _)| n)
                .collect()
        };
        let typed = [
            "Sec-Fetch-Dest",
            "Upgrade-Insecure-Requests",
            "User-Agent",
            "Accept",
            "Sec-Fetch-Site",
            "Sec-Fetch-Mode",
        ];
        assert_eq!(names(&[]), typed);
        // The caller's own values stay, in the typed address's places; its other headers follow.
        let out = outgoing(&pairs(&[
            ("accept", "application/json"),
            ("X-One", "1"),
            ("user-agent", "x"),
        ]));
        assert_eq!(
            out.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(),
            [&typed[..], &["X-One"]].concat()
        );
        assert_eq!(out[2].1, "x");
        assert_eq!(out[3].1, "application/json");
        // A request shaped as a page's own gets nothing but a missing user agent; what the loader writes is left out.
        assert_eq!(
            names(&[
                ("Sec-Fetch-Mode", "cors"),
                ("user-agent", "x"),
                ("Priority", "u=3, i"),
                ("Host", "h")
            ]),
            ["Sec-Fetch-Mode", "user-agent"]
        );
        assert_eq!(
            names(&[("sec-fetch-site", "same-origin")]),
            ["sec-fetch-site", "User-Agent"]
        );
    }

    #[test]
    fn a_pages_request_is_set_in_the_order_that_leaves_as_the_engines() {
        let names = |given: &[(&str, &str)]| -> Vec<String> {
            outgoing(&pairs(given))
                .into_iter()
                .map(|(n, _)| n)
                .collect()
        };
        // A captured fetch, its names in the capture's (alphabetical) order.
        assert_eq!(
            names(&[
                ("accept", "*/*"),
                ("accept-encoding", "gzip, deflate, br"),
                ("connection", "keep-alive"),
                ("priority", "u=3, i"),
                ("referer", "https://a.test/"),
                ("sec-fetch-dest", "empty"),
                ("sec-fetch-mode", "cors"),
                ("sec-fetch-site", "same-origin"),
                ("user-agent", "x"),
                ("x-token", "t"),
            ]),
            [
                "accept",
                "referer",
                "sec-fetch-dest",
                "sec-fetch-mode",
                "sec-fetch-site",
                "user-agent",
                "x-token"
            ]
        );
        // A form's post.
        assert_eq!(
            names(&[
                ("Accept", "*/*"),
                ("Content-Length", "7"),
                ("Content-Type", "application/json"),
                ("Origin", "https://a.test"),
                ("Referer", "https://a.test/"),
                ("Sec-Fetch-Dest", "empty"),
                ("Sec-Fetch-Mode", "cors"),
                ("Sec-Fetch-Site", "same-origin"),
                ("User-Agent", "x"),
            ]),
            [
                "Accept",
                "Content-Type",
                "Origin",
                "Referer",
                "Sec-Fetch-Dest",
                "Sec-Fetch-Mode",
                "Sec-Fetch-Site",
                "User-Agent"
            ]
        );
    }

    #[test]
    fn known_names_are_spelled_as_the_engine_writes_them() {
        assert_eq!(wire_name("sec-fetch-dest"), "Sec-Fetch-Dest");
        assert_eq!(wire_name("dnt"), "DNT");
        assert_eq!(wire_name("x-custom"), "x-custom");
        assert_eq!(wire_name("X-Custom"), "X-Custom");
    }

    #[test]
    fn urgency_follows_the_request() {
        assert_eq!(urgency(&pairs(&[])), 1.0);
        assert_eq!(urgency(&pairs(&[("Sec-Fetch-Mode", "navigate")])), 1.0);
        assert_eq!(urgency(&pairs(&[("Sec-Fetch-Mode", "cors")])), 0.5);
        assert_eq!(
            urgency(&pairs(&[
                ("priority", "u=5, i"),
                ("Sec-Fetch-Mode", "no-cors")
            ])),
            0.25
        );
        assert_eq!(urgency(&pairs(&[("Priority", "u=7, i")])), 0.0);
        assert_eq!(urgency(&pairs(&[("Priority", "i")])), 1.0);
    }

    #[test]
    fn joined_cookies_come_apart() {
        assert_eq!(split_cookies("a=1; Path=/"), ["a=1; Path=/"]);
        assert_eq!(
            split_cookies("a=1; Path=/, b=2; HttpOnly,c=3"),
            ["a=1; Path=/", "b=2; HttpOnly", "c=3"]
        );
        // A date's comma is no cookie's start.
        assert_eq!(
            split_cookies(
                "sid=x; Expires=Wed, 21 Oct 2026 07:28:00 GMT; Path=/, t=y; Expires=Thu, 22 Oct 2026 07:28:00 GMT"
            ),
            [
                "sid=x; Expires=Wed, 21 Oct 2026 07:28:00 GMT; Path=/",
                "t=y; Expires=Thu, 22 Oct 2026 07:28:00 GMT"
            ]
        );
        // A value with a comma and no name after it stays whole.
        assert_eq!(split_cookies("a=1,2; Path=/"), ["a=1,2; Path=/"]);
        assert!(split_cookies("").is_empty());
    }

    #[test]
    fn failures_are_said_in_our_words() {
        assert_eq!(
            failure("NSURLErrorDomain", -1003),
            "no such host (NSURLErrorDomain -1003)"
        );
        assert_eq!(
            failure("NSURLErrorDomain", -1202),
            "the server's certificate was not accepted (NSURLErrorDomain -1202)"
        );
        assert_eq!(failure("Other", 7), "the request failed (Other 7)");
    }

    #[test]
    fn the_loader_writes_its_own_headers() {
        for name in [
            "Host",
            "content-length",
            "Accept-Encoding",
            "Connection",
            "Priority",
        ] {
            assert!(loaders_own(name), "{name}");
        }
        for name in [
            "Accept",
            "User-Agent",
            "Sec-Fetch-Mode",
            "Authorization",
            "Cookie",
        ] {
            assert!(!loaders_own(name), "{name}");
        }
    }
}
