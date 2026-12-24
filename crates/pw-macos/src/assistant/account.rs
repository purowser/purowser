//! The assistant's sign-in with a model provider, done by the browser.
//!
//! pi's own sign-in flows need Node; the browser does the provider's flow itself, as pi does it. For ChatGPT that
//! is an authorization-code flow with a proof key (PKCE): the provider's sign-in page opens in a tab of the user's,
//! and when the provider sends that tab to the flow's redirect address, the browser takes the navigation itself
//! (`redirect`: nothing is ever loaded from that address, and no port is listened on), trades the code for tokens
//! and keeps them sealed in the profile (`pw_core::assistant_account`). The access token is renewed here when it is
//! about to end. The assistant's page never sees any of it.
//!
//! Main thread only, but for the file and Keychain work, which runs off it.

use std::cell::RefCell;

use base64::Engine as _;
use objc2::rc::Retained;
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSString, NSURL, NSURLResponse,
    NSURLSession, NSURLSessionConfiguration,
};
use pw_core::assistant_account::Account;

/// The provider this sign-in is with.
pub const PROVIDER: &str = "chatgpt";
/// The public client the flow runs as: the provider's own command-line tool's, as pi uses it (a
/// known risk: that tool's provider may stop accepting it).
const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";
const AUTH: &str = "https://auth.openai.com";
/// Where the provider sends the tab when the user has signed in. Never loaded: the browser takes the navigation.
const REDIRECT: &str = "http://localhost:1455/auth/callback";
const SCOPE: &str = "openid profile email offline_access";
/// The claim an access token carries its account in.
const ACCOUNT_CLAIM: &str = "https://api.openai.com/auth";
/// An access token that ends within this long is renewed before it is used.
const RENEW_WITHIN_MS: u64 = 5 * 60 * 1000;

/// How what the user started goes: a sign-in, or a key they were asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    SignedIn,
    /// The provider gave no sign-in (the user said no there, or the code wasn't taken).
    Failed,
    /// The user closed the tab it ran in.
    Cancelled,
    /// The key they typed is being tried at this provider.
    KeyTried(&'static str),
    /// This provider says that it isn't one.
    KeyRefused(&'static str),
    /// They typed none after all.
    KeyCancelled(&'static str),
}

impl Outcome {
    /// As the panel's page is told.
    pub fn name(self) -> &'static str {
        match self {
            Outcome::SignedIn => "signed_in",
            Outcome::Failed => "failed",
            Outcome::Cancelled => "cancelled",
            Outcome::KeyTried(_) => "key_tried",
            Outcome::KeyRefused(_) => "key_refused",
            Outcome::KeyCancelled(_) => "key_cancelled",
        }
    }

    /// The provider a key is about.
    pub fn provider(self) -> Option<&'static str> {
        match self {
            Outcome::KeyTried(p) | Outcome::KeyRefused(p) | Outcome::KeyCancelled(p) => Some(p),
            _ => None,
        }
    }

    /// The sign-in the user started is over.
    pub fn ends_sign_in(self) -> bool {
        matches!(
            self,
            Outcome::SignedIn | Outcome::Failed | Outcome::Cancelled
        )
    }
}

/// A sign-in under way: what the redirect must carry, the proof key's secret half, and the tab it runs in.
struct Pending {
    state: String,
    verifier: String,
    /// The web view of the tab opened for it (its address; `0` until the tab is open). Only that tab's redirect
    /// is taken: no other page, and no agent's, can finish a sign-in.
    view: usize,
}

type Waiting = Box<dyn FnOnce(Option<Account>)>;

#[derive(Default)]
struct State {
    /// The profile's sign-in was read (it may be none).
    loaded: bool,
    loading: bool,
    account: Option<Account>,
    renewing: bool,
    /// Who waits for the read or the renewal.
    waiting: Vec<Waiting>,
    pending: Option<Pending>,
    /// Counts sign-ins begun and sign-outs: a provider's answer that comes back to an older count is dropped (a
    /// sign-out isn't undone by a code exchange that was still on its way).
    epoch: u64,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn auth_base() -> String {
    #[cfg(feature = "test-hooks")]
    if let Some(base) = std::env::var("PUROWSER_ASSISTANT_AUTH")
        .ok()
        .filter(|v| !v.is_empty())
    {
        return base;
    }
    AUTH.to_string()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn random(bytes: &mut [u8]) -> bool {
    use ring::rand::SecureRandom;
    ring::rand::SystemRandom::new().fill(bytes).is_ok()
}

fn url_safe(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

/// The sign-in the browser holds, as far as it was read: no file or Keychain work is started by asking.
pub fn known() -> Option<Account> {
    STATE.with(|s| s.borrow().account.clone())
}

/// Calls `then` with the sign-in, read from the profile if it wasn't yet and renewed if its access token is about
/// to end; `None`: not signed in (or the sign-in can't be had now). `then` runs on the main thread, later or now.
pub fn with_account(then: impl FnOnce(Option<Account>) + 'static) {
    enum Next {
        Now(Option<Account>),
        Load,
        Renew(Account),
        Wait,
    }
    let next = STATE.with(|s| {
        let mut s = s.borrow_mut();
        if !s.loaded {
            let start = !s.loading;
            s.loading = true;
            return if start { Next::Load } else { Next::Wait };
        }
        match s.account.clone() {
            Some(account) if account.ends_soon(now_ms(), RENEW_WITHIN_MS) => {
                let start = !s.renewing;
                s.renewing = true;
                if start {
                    Next::Renew(account)
                } else {
                    Next::Wait
                }
            }
            account => Next::Now(account),
        }
    });
    match next {
        Next::Now(account) => then(account),
        Next::Wait => STATE.with(|s| s.borrow_mut().waiting.push(Box::new(then))),
        Next::Load => {
            STATE.with(|s| s.borrow_mut().waiting.push(Box::new(then)));
            load();
        }
        Next::Renew(account) => {
            STATE.with(|s| s.borrow_mut().waiting.push(Box::new(then)));
            renew(account);
        }
    }
}

/// Hands what is known now to everyone waiting. (After a renewal that didn't come through the old sign-in stays as
/// it was: its callers get it, and the provider says no if it really ended.)
fn settle() {
    let (waiting, account) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        (std::mem::take(&mut s.waiting), s.account.clone())
    });
    for then in waiting {
        then(account.clone());
    }
}

fn load() {
    let read = |account: Option<Account>| {
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            // A sign-in made while the file was being read is the newer one.
            if !s.loaded {
                s.account = account;
            }
            (s.loaded, s.loading) = (true, false);
        });
        // Read, and maybe about to end: whoever waits gets it fresh.
        let waiting = STATE.with(|s| std::mem::take(&mut s.borrow_mut().waiting));
        for then in waiting {
            with_account(then);
        }
        crate::app::assistant_account_changed(None);
    };
    let Some(profile) = crate::passwords::profile() else {
        return read(None);
    };
    crate::passwords::off_main(
        // After the writes before it: a sign-in just kept is what gets read.
        true,
        move || pw_core::assistant_account::read(&profile, &crate::secret_key::keyring(&profile)),
        move |account| {
            read(account.unwrap_or_else(|e| {
                eprintln!("purowser: {e}");
                None
            }))
        },
    );
}

/// Keeps `account` as the sign-in: in memory at once, sealed in the profile off the main thread (the writes are in
/// order, and waited for when the browser quits: a renewal spends the old token, so the new one must not be lost).
fn keep(account: Account) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        (s.loaded, s.account) = (true, Some(account.clone()));
    });
    if let Some(profile) = crate::passwords::profile() {
        crate::passwords::off_main(
            true,
            move || {
                pw_core::assistant_account::write(
                    &profile,
                    &crate::secret_key::keyring(&profile),
                    &account,
                )
            },
            |written| {
                if let Err(e) = written {
                    eprintln!("purowser: {e}");
                }
            },
        );
    }
}

/// The sign-in is no more: forgotten here and in the profile.
fn forget() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        (s.loaded, s.account) = (true, None);
    });
    if let Some(profile) = crate::passwords::profile() {
        crate::passwords::off_main(
            true,
            move || pw_core::assistant_account::remove(&profile),
            |removed| {
                if let Err(e) = removed {
                    eprintln!("purowser: {e}");
                }
            },
        );
    }
}

/// Signs out: the sign-in is forgotten, and one under way is dropped.
pub fn sign_out() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.epoch += 1;
        s.pending = None;
    });
    forget();
    crate::app::assistant_account_changed(None);
}

/// The provider refused the access token on a model request (it was withdrawn before its time): it is renewed
/// before the next one.
pub fn rejected() {
    STATE.with(|s| {
        if let Some(account) = s.borrow_mut().account.as_mut() {
            account.expires_ms = 0;
        }
    });
}

/// Starts a sign-in: the address of the provider's sign-in page, for a tab of the user's (`opened` then says which
/// tab). `None`: no random numbers to make the proof key from.
pub fn begin() -> Option<String> {
    let (mut verifier, mut state) = ([0u8; 32], [0u8; 16]);
    if !random(&mut verifier) || !random(&mut state) {
        return None;
    }
    let verifier = url_safe(&verifier);
    let state: String = state.iter().map(|b| format!("{b:02x}")).collect();
    let challenge =
        url_safe(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()).as_ref());
    let query = form(&[
        ("response_type", "code"),
        ("client_id", CLIENT_ID),
        ("redirect_uri", REDIRECT),
        ("scope", SCOPE),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
        ("state", &state),
        ("id_token_add_organizations", "true"),
        ("codex_cli_simplified_flow", "true"),
        ("originator", "pi"),
    ]);
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.epoch += 1;
        s.pending = Some(Pending {
            state,
            verifier,
            view: 0,
        });
    });
    Some(format!("{}/oauth/authorize?{query}", auth_base()))
}

/// The sign-in just begun runs in the tab whose web view is `view` (its address).
pub fn opened(view: usize) {
    STATE.with(|s| {
        if let Some(pending) = s.borrow_mut().pending.as_mut() {
            pending.view = view;
        }
    });
}

/// The tab with web view `view` closed: a sign-in under way in it is given up.
pub fn closed(view: usize) {
    let ours = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let ours = s.pending.as_ref().is_some_and(|p| p.view == view);
        if ours {
            s.pending = None;
        }
        ours
    });
    if ours {
        crate::app::assistant_account_changed(Some(Outcome::Cancelled));
    }
}

/// Whether `url` is the redirect of the sign-in under way in the tab with web view `view`. Then the sign-in is
/// taken out of waiting, and what the redirect carried comes back: the code (none: the user said no at the
/// provider) and the proof key's secret half. Anything else is left alone: another address, a redirect nobody
/// waits for (the provider's own command-line tool signing in through this browser has one of its own), another
/// tab's, or one with the wrong state.
fn claim(view: usize, url: &str) -> Option<(Option<String>, String)> {
    let query = url.strip_prefix(REDIRECT)?.strip_prefix('?')?;
    let query = query.split('#').next().unwrap_or_default();
    let param = |name: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(n, _)| *n == name)
            .map(|(_, v)| percent_decode(v))
    };
    let pending = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let ours = s.pending.as_ref().is_some_and(|p| {
            p.view != 0 && p.view == view && param("state").as_deref() == Some(p.state.as_str())
        });
        if ours { s.pending.take() } else { None }
    })?;
    Some((param("code").filter(|c| !c.is_empty()), pending.verifier))
}

/// The tab with web view `view` is about to go to `url` in its main frame: if that is its sign-in's redirect, the
/// browser takes it (`true`: the navigation is to be cancelled and the tab closed) and trades the code it carries
/// for the sign-in.
pub fn redirect(view: usize, url: &str) -> bool {
    let Some((code, verifier)) = claim(view, url) else {
        return false;
    };
    let Some(code) = code else {
        crate::app::assistant_account_changed(Some(Outcome::Failed));
        return true;
    };
    let epoch = STATE.with(|s| s.borrow().epoch);
    token(
        &[
            ("grant_type", "authorization_code"),
            ("client_id", CLIENT_ID),
            ("code", &code),
            ("code_verifier", &verifier),
            ("redirect_uri", REDIRECT),
        ],
        move |answer| {
            // Signed out, or another sign-in begun, while the provider answered: this one is nobody's.
            if STATE.with(|s| s.borrow().epoch) != epoch {
                return;
            }
            let outcome = match answer {
                Answer::Account(account) => {
                    keep(*account);
                    // Maybe another account, with other models; and who the user means to talk to now.
                    super::catalog::forget(PROVIDER);
                    crate::app::set_assistant_provider(PROVIDER);
                    Outcome::SignedIn
                }
                Answer::Refused | Answer::Failed => Outcome::Failed,
            };
            crate::app::assistant_account_changed(Some(outcome));
        },
    );
    true
}

fn renew(account: Account) {
    let refresh = account.refresh;
    token(
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", &refresh.clone()),
            ("client_id", CLIENT_ID),
        ],
        move |answer| {
            // Still the sign-in that was being renewed? (Signed out, or signed in anew, meanwhile: left alone.)
            let current = STATE.with(|s| {
                let mut s = s.borrow_mut();
                s.renewing = false;
                s.account.as_ref().is_some_and(|a| a.refresh == refresh)
            });
            match answer {
                Answer::Account(renewed) if current => keep(*renewed),
                // The provider says the sign-in is over (withdrawn, or its renewing token spent): the user signs
                // in again. Holding on to it would leave the assistant signed in to nothing.
                Answer::Refused if current => {
                    forget();
                    crate::app::assistant_account_changed(None);
                }
                // No answer (the network): the sign-in stays as it was, to be tried again.
                _ => {}
            }
            settle();
        },
    );
}

/// What the provider's token address said.
enum Answer {
    Account(Box<Account>),
    /// It said no (to the code, or to the renewing token).
    Refused,
    /// It couldn't be asked, or its answer wasn't one.
    Failed,
}

/// Asks the provider's token address with `fields`; `then` gets its answer on the main thread.
fn token(fields: &[(&str, &str)], then: impl FnOnce(Answer) + 'static) {
    let Some(url) =
        NSURL::URLWithString(&NSString::from_str(&format!("{}/oauth/token", auth_base())))
    else {
        return then(Answer::Failed);
    };
    let request = NSMutableURLRequest::requestWithURL(&url);
    request.setHTTPMethod(&NSString::from_str("POST"));
    request.setValue_forHTTPHeaderField(
        Some(&NSString::from_str("application/x-www-form-urlencoded")),
        &NSString::from_str("Content-Type"),
    );
    request.setHTTPBody(Some(&NSData::with_bytes(form(fields).as_bytes())));
    request.setTimeoutInterval(30.0);
    // `then` waits on the main thread; the answer is read where it arrives and brought over.
    type Then = Box<dyn FnOnce(Answer)>;
    thread_local! {
        static THEN: RefCell<Vec<(u64, Then)>> = const { RefCell::new(Vec::new()) };
        static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }
    let id = NEXT.with(|n| {
        n.set(n.get() + 1);
        n.get()
    });
    THEN.with(|t| t.borrow_mut().push((id, Box::new(then))));
    let block = block2::RcBlock::new(
        move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
            let status = unsafe { response.as_ref() }
                .and_then(|r| r.downcast_ref::<NSHTTPURLResponse>())
                .map(|r| r.statusCode());
            let body = unsafe { data.as_ref() }
                .filter(|_| error.is_null())
                .map(|d| d.to_vec());
            let answer = read_answer(status, body.as_deref());
            dispatch2::DispatchQueue::main().exec_async(move || {
                let then = THEN.with(|t| {
                    let mut t = t.borrow_mut();
                    t.iter()
                        .position(|(i, _)| *i == id)
                        .map(|at| t.remove(at).1)
                });
                if let Some(then) = then {
                    then(answer);
                }
            });
        },
    );
    let task = unsafe { session().dataTaskWithRequest_completionHandler(&request, &block) };
    task.resume();
}

/// What a token answer means: a sign-in; the provider's own no (a 400, 401 or 403 whose body is the flow's error,
/// JSON with an `error` in it); or nothing to go by. A refusal by something in front of the provider (a proxy's
/// page, a block) is not the provider's no: the sign-in isn't forgotten for it.
fn read_answer(status: Option<isize>, body: Option<&[u8]>) -> Answer {
    let says_no = |body: &[u8]| {
        serde_json::from_slice::<serde_json::Value>(body)
            .is_ok_and(|v| v.get("error").is_some_and(|e| !e.is_null()))
    };
    match (status, body) {
        (Some(200..=299), Some(body)) => {
            parse(body).map_or(Answer::Failed, |a| Answer::Account(Box::new(a)))
        }
        (Some(400 | 401 | 403), Some(body)) if says_no(body) => Answer::Refused,
        _ => Answer::Failed,
    }
}

/// A session of its own for the provider's token address: no cookies, no cache.
fn session() -> Retained<NSURLSession> {
    thread_local! {
        static SESSION: RefCell<Option<Retained<NSURLSession>>> = const { RefCell::new(None) };
    }
    SESSION.with(|s| {
        s.borrow_mut()
            .get_or_insert_with(|| {
                NSURLSession::sessionWithConfiguration(
                    &NSURLSessionConfiguration::ephemeralSessionConfiguration(),
                )
            })
            .clone()
    })
}

/// A sign-in from the token address's answer: both tokens, how long the access token lasts, and the account the
/// access token names.
fn parse(body: &[u8]) -> Option<Account> {
    let v: serde_json::Value = serde_json::from_slice(body).ok()?;
    let access = v["access_token"].as_str()?.to_string();
    let middle = access.split('.').nth(1)?.trim_end_matches('=');
    let claims: serde_json::Value = serde_json::from_slice(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(middle)
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(middle))
            .ok()?,
    )
    .ok()?;
    Some(Account {
        provider: PROVIDER.to_string(),
        account: claims[ACCOUNT_CLAIM]["chatgpt_account_id"]
            .as_str()?
            .to_string(),
        refresh: v["refresh_token"].as_str()?.to_string(),
        expires_ms: now_ms().saturating_add((v["expires_in"].as_f64()? * 1000.0) as u64),
        access,
    })
}

/// `fields` as a form body or a query: names and values percent-encoded.
fn form(fields: &[(&str, &str)]) -> String {
    let encode = |text: &str| -> String {
        text.bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect()
    };
    fields
        .iter()
        .map(|(n, v)| format!("{}={}", encode(n), encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |at: usize| bytes.get(at).and_then(|b| (*b as char).to_digit(16));
        match (bytes[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (b'+', _, _) => {
                out.push(b' ');
                i += 1;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_and_percent_decoding_round_trip() {
        let body = form(&[("redirect_uri", REDIRECT), ("scope", SCOPE)]);
        assert_eq!(
            body,
            "redirect_uri=http%3A%2F%2Flocalhost%3A1455%2Fauth%2Fcallback&scope=openid%20profile%20email%20offline_access"
        );
        assert_eq!(percent_decode("a%2Fb%20c+d"), "a/b c d");
    }

    fn token_answer(account: &str) -> String {
        let claims = url_safe(
            format!(r#"{{"{ACCOUNT_CLAIM}":{{"chatgpt_account_id":"{account}"}}}}"#).as_bytes(),
        );
        format!(r#"{{"access_token":"h.{claims}.s","refresh_token":"r-1","expires_in":3600}}"#)
    }

    #[test]
    fn a_sign_in_is_read_from_the_token_answer() {
        let account = parse(token_answer("acct-9").as_bytes()).expect("a sign-in");
        assert_eq!(
            (account.account.as_str(), account.refresh.as_str()),
            ("acct-9", "r-1")
        );
        assert!(account.expires_ms > now_ms() + 3_500_000);
        assert!(
            parse(br#"{"access_token":"not-a-token","refresh_token":"r","expires_in":1}"#)
                .is_none()
        );
        assert!(parse(br#"{"error":"invalid_grant"}"#).is_none());
    }

    #[test]
    fn a_plain_no_is_told_from_no_answer() {
        let body = token_answer("acct-9");
        assert!(matches!(
            read_answer(Some(200), Some(body.as_bytes())),
            Answer::Account(_)
        ));
        for status in [400, 401, 403] {
            assert!(matches!(
                read_answer(Some(status), Some(br#"{"error":"invalid_grant"}"#)),
                Answer::Refused
            ));
        }
        // The network, a busy provider, an answer that isn't one: nothing to go by, the sign-in stays.
        assert!(matches!(read_answer(None, None), Answer::Failed));
        assert!(matches!(
            read_answer(Some(503), Some(b"busy")),
            Answer::Failed
        ));
        assert!(matches!(read_answer(Some(429), None), Answer::Failed));
        // A no from something in front of the provider isn't the provider's.
        assert!(matches!(
            read_answer(Some(403), Some(b"<html>blocked</html>")),
            Answer::Failed
        ));
        assert!(matches!(read_answer(Some(400), None), Answer::Failed));
        assert!(matches!(
            read_answer(
                Some(401),
                Some(br#"{"error":{"code":"refresh_token_reused","message":"used"}}"#)
            ),
            Answer::Refused
        ));
        assert!(matches!(
            read_answer(Some(200), Some(b"<html>")),
            Answer::Failed
        ));
    }

    /// The state the sign-in page was opened with, from its address.
    fn state_of(url: &str) -> String {
        url.split("state=")
            .nth(1)
            .and_then(|rest| rest.split('&').next())
            .expect("a state")
            .to_string()
    }

    #[test]
    fn only_the_sign_in_tabs_own_redirect_is_taken() {
        // Nobody waits: left alone (another program's sign-in through this browser).
        assert!(claim(7, &format!("{REDIRECT}?code=c&state=s")).is_none());
        let url = begin().expect("a sign-in");
        assert!(url.contains("code_challenge_method=S256") && url.contains("client_id=app_"));
        let state = state_of(&url);
        let redirect = format!("{REDIRECT}?code=the-code&state={state}");
        // The tab isn't open yet, another tab, another state, another address: all left alone, and still waited for.
        assert!(claim(7, &redirect).is_none());
        opened(7);
        assert!(claim(8, &redirect).is_none());
        assert!(claim(7, &format!("{REDIRECT}?code=the-code&state=other")).is_none());
        assert!(
            claim(
                7,
                &format!("http://localhost:1455/other?code=c&state={state}")
            )
            .is_none()
        );
        assert!(claim(7, &format!("{REDIRECT}x?code=c&state={state}")).is_none());
        // Its own: taken, once.
        let (code, verifier) = claim(7, &redirect).expect("taken");
        assert_eq!(code.as_deref(), Some("the-code"));
        let challenge =
            url_safe(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()).as_ref());
        assert!(
            url.contains(&format!("code_challenge={challenge}")),
            "the proof key's two halves belong together"
        );
        assert!(claim(7, &redirect).is_none(), "a redirect is taken once");

        // The user said no at the provider: taken, with no code.
        let state = state_of(&begin().expect("a sign-in"));
        opened(9);
        let (code, _) =
            claim(9, &format!("{REDIRECT}?error=access_denied&state={state}")).expect("taken");
        assert_eq!(code, None);
    }
}
