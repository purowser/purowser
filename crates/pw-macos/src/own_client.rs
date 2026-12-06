//! The browser's own HTTP requests (`net.send`, a replay, a workflow's data step), sent with the system's HTTP
//! client set up as the engine's is: a server sees the same TLS hello and HTTP/2 preface as from the engine's pages,
//! and the same loader's request headers. Another client's connection is told from a browser's before it has said a
//! word, so a request an agent learned from a page and sends again must not arrive on one.
//!
//! No cookies and no cache of its own: what a request carries is what the caller gave it (credentials only as
//! resolved placeholders). A redirect is answered as it came, not followed. A request that names no browser gets the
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
    &SESSION
        .get_or_init(|| unsafe {
            let config = NSURLSessionConfiguration::ephemeralSessionConfiguration();
            config.setHTTPShouldSetCookies(false);
            config.setHTTPCookieStorage(None);
            config.setURLCache(None);
            // The loader Safari uses on this Mac (private; a system without it keeps its one loader).
            let newer: bool = msg_send![&*config, respondsToSelector: objc2::sel!(set_usesNWLoader:)];
            if newer && safari_uses_newer_loader() == Some(true) {
                let yes = NSNumber::new_bool(true);
                let _: () = msg_send![&*config, setValue: &*yes, forKey: &*NSString::from_str("_usesNWLoader")];
            }
            let delegate: Retained<Delegate> = msg_send![Delegate::alloc(), init];
            let delegate: &AnyObject = &delegate;
            let session: Retained<NSURLSession> = msg_send![
                objc2::class!(NSURLSession),
                sessionWithConfiguration: &*config,
                delegate: delegate,
                delegateQueue: Option::<&AnyObject>::None
            ];
            Session(session)
        })
        .0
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
    let (tx, rx) = mpsc::channel::<Result<pw_net::Incoming, String>>();
    // SAFETY: Foundation's request and session calls, with the types they take.
    unsafe {
        let req = NSMutableURLRequest::requestWithURL(&url);
        req.setHTTPMethod(&NSString::from_str(&request.method));
        req.setTimeoutInterval(120.0);
        // `NSURLRequestReloadIgnoringLocalCacheData`.
        let _: () = msg_send![&*req, setCachePolicy: 1usize];
        req.setHTTPShouldHandleCookies(false);
        for (name, value) in outgoing(&request.headers) {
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
        let task = session().dataTaskWithRequest_completionHandler(&req, &done);
        // The loader writes `Priority` from these, as it does for the engine's requests.
        task.setPriority(urgency(&request.headers));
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
/// of each kind's names tried); a page's own names follow as given, as the engine adds them after its own. Its
/// `Accept-Language` is the loader's (the engine's is too), and is left to the loader, which writes it in its own
/// place.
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
        if !n.eq_ignore_ascii_case("accept-language")
            && !out.iter().any(|(have, _)| have.eq_ignore_ascii_case(n))
        {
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
                ("accept-language", "en-GB,en;q=0.9"),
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
