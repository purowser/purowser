//! The assistant's model requests: from the panel's page to the provider, through the browser.
//!
//! The page never has a credential. It is given a **stand-in**, and sends its model requests to its own scheme
//! (`/model/<provider>/…`). Here the browser checks the stand-in, puts the real credential in its place and sends
//! the request to the provider, giving the answer back to the page piece by piece as it comes.
//!
//! What the page can reach this way is fixed here, not by the page: a provider's one address and the few paths
//! listed for it, with the query they need and no other; of the page's headers only the ones listed travel; the
//! credential is always the browser's, in the header its provider takes it in, and a redirect is never followed with
//! it. No cookies, no cache, nothing kept (an ephemeral session), and none of it in the traffic agents can see.
//!
//! The system's URL loading does the sending. Its callbacks are asked for on the main queue: a scheme task may only
//! be answered there, and never after WebKit stopped it.

use std::cell::RefCell;
use std::collections::HashMap;

use base64::Engine as _;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, MainThreadMarker, Message, define_class, msg_send};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSObject, NSObjectProtocol,
    NSOperationQueue, NSString, NSURL, NSURLRequest, NSURLResponse, NSURLSession,
    NSURLSessionConfiguration, NSURLSessionDataDelegate, NSURLSessionDataTask,
    NSURLSessionDelegate, NSURLSessionResponseDisposition, NSURLSessionTask,
    NSURLSessionTaskDelegate,
};
use objc2_web_kit::WKURLSchemeTask;

use super::{Host, catalog};

/// What a provider is asked with.
enum Credential {
    /// The browser's own sign-in with it.
    SignIn,
    /// A key the user gave, made at this address of the provider's.
    Key { made_at: &'static str },
}

/// A model provider as the browser reaches it.
pub(super) struct Provider {
    pub(super) id: &'static str,
    credential: Credential,
    /// The header the credential travels in, and what stands before it there.
    carrier: (&'static str, &'static str),
    /// Where its requests go.
    base: &'static str,
    /// What the page may ask for under `/model/<id>`, and where that is at the provider. `*` is one model's id.
    paths: &'static [(&'static str, &'static str)],
    /// The page's request headers that travel (lower case). One a credential can be in is never among them.
    headers: &'static [&'static str],
    /// Where it says which models it has, and the headers it wants there beside the credential.
    list: &'static str,
    list_headers: &'static [(&'static str, &'static str)],
    /// The model it starts with.
    start: &'static str,
}

/// The headers a kind of request can carry its credential in: the page's stand-in is read from any of them, and none
/// of them travels as the page wrote it.
const CARRIERS: &[&str] = &["authorization", "x-api-key", "x-goog-api-key"];

const PROVIDERS: &[Provider] = &[
    Provider {
        id: "chatgpt",
        credential: Credential::SignIn,
        carrier: ("Authorization", "Bearer "),
        base: "https://chatgpt.com/backend-api",
        paths: &[("/codex/responses", "/codex/responses")],
        // It lists what a client of the version named can use: named high, so that no model is left out in silence.
        list: "/codex/models?client_version=99.99.99",
        list_headers: &[("originator", "pi")],
        start: "gpt-6.1-terra",
        headers: &[
            "accept",
            "content-type",
            "content-encoding",
            "openai-beta",
            "originator",
            "session-id",
            "x-client-request-id",
            "chatgpt-account-id",
            "user-agent",
        ],
    },
    Provider {
        id: "openai",
        credential: Credential::Key {
            made_at: "https://platform.openai.com/api-keys",
        },
        carrier: ("Authorization", "Bearer "),
        base: "https://api.openai.com/v1",
        paths: &[("/responses", "/responses")],
        list: "/models",
        list_headers: &[],
        start: "gpt-6.1-terra",
        headers: &[
            "accept",
            "content-type",
            "openai-beta",
            "session-id",
            "x-client-request-id",
            "user-agent",
        ],
    },
    Provider {
        id: "anthropic",
        credential: Credential::Key {
            made_at: "https://platform.claude.com/settings/keys",
        },
        carrier: ("x-api-key", ""),
        base: "https://api.anthropic.com/v1",
        paths: &[("/v1/messages", "/messages?beta=true")],
        list: "/models?limit=1000",
        list_headers: &[("anthropic-version", "2023-06-01")],
        start: "claude-opus-5-6",
        headers: &[
            "accept",
            "content-type",
            "anthropic-version",
            "anthropic-beta",
            "user-agent",
        ],
    },
    Provider {
        id: "google",
        credential: Credential::Key {
            made_at: "https://aistudio.google.com/api-keys",
        },
        carrier: ("x-goog-api-key", ""),
        base: "https://generativelanguage.googleapis.com/v1beta",
        paths: &[(
            "/models/*:streamGenerateContent",
            "/models/*:streamGenerateContent?alt=sse",
        )],
        list: "/models?pageSize=1000",
        list_headers: &[],
        start: "gemini-helium",
        headers: &["accept", "content-type", "x-goog-api-client", "user-agent"],
    },
    // Its Claude models are asked with Anthropic's kind of request, the others with chat completions.
    Provider {
        id: "openrouter",
        credential: Credential::Key {
            made_at: "https://openrouter.ai/settings/keys",
        },
        carrier: ("Authorization", "Bearer "),
        base: "https://openrouter.ai/api/v1",
        paths: &[
            ("/chat/completions", "/chat/completions"),
            ("/v1/messages", "/messages?beta=true"),
        ],
        list: "/models/user",
        list_headers: &[],
        start: "openai/gpt-6.1-terra",
        headers: &[
            "accept",
            "content-type",
            "http-referer",
            "x-title",
            "x-openrouter-title",
            "x-openrouter-categories",
            "x-session-id",
            "anthropic-version",
            "anthropic-beta",
            "user-agent",
        ],
    },
];

impl Provider {
    pub(super) fn find(id: &str) -> Option<&'static Provider> {
        PROVIDERS.iter().find(|p| p.id == id)
    }

    /// The provider `id`, if it takes a key of the user's.
    pub(super) fn keyed(id: &str) -> Option<&'static Provider> {
        Provider::find(id).filter(|p| !p.signs_in())
    }

    /// Its credential is the browser's sign-in with it, not a key.
    pub(super) fn signs_in(&self) -> bool {
        matches!(self.credential, Credential::SignIn)
    }

    /// The credential the browser holds for it now, if any.
    fn held(&self) -> Option<String> {
        match self.credential {
            Credential::SignIn => super::account::known().map(|a| a.access),
            Credential::Key { .. } => super::keys::get(self.id),
        }
    }

    /// Where `path` (the page's, under `/model/<id>`) is at the provider, if the page may ask for it.
    fn target(&self, path: &str) -> Option<String> {
        self.paths.iter().find_map(|(asked, at)| {
            let Some((before, after)) = asked.split_once('*') else {
                return (*asked == path).then(|| at.to_string());
            };
            let id = path.strip_prefix(before)?.strip_suffix(after)?;
            let plain = !id.is_empty()
                && id.len() <= 96
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
            plain.then(|| at.replace('*', id))
        })
    }

    /// The credential as a header of a request to the provider.
    fn carried(&self, key: &str) -> (&'static str, String) {
        (self.carrier.0, format!("{}{key}", self.carrier.1))
    }

    /// The request for its models: where it goes, and its headers.
    pub(super) fn list_request(&self, key: &str) -> (String, Vec<(&'static str, String)>) {
        let mut headers = vec![
            self.carried(key),
            ("Accept", "application/json".to_string()),
        ];
        headers.extend(self.list_headers.iter().map(|(n, v)| (*n, v.to_string())));
        if let Some(account) = account_of(key) {
            headers.push(("chatgpt-account-id", account));
        }
        (format!("{}{}", base(self), self.list), headers)
    }
}

/// The providers the user can give a key for, and where each lets one be made: what the page offers.
pub fn key_providers() -> serde_json::Value {
    PROVIDERS
        .iter()
        .filter_map(|p| match p.credential {
            Credential::SignIn => None,
            Credential::Key { made_at } => {
                Some(serde_json::json!({ "id": p.id, "made_at": made_at }))
            }
        })
        .collect()
}

/// The claim a ChatGPT credential carries its account in.
const ACCOUNT_CLAIM: &str = "https://api.openai.com/auth";

/// Which model the panel talks to, and the credential the browser holds for it.
pub struct Setup {
    provider: &'static Provider,
    pub model: String,
    pub thinking: String,
    /// The real credential. Never leaves this module but on a request to the provider.
    key: String,
    /// The credential is the browser's sign-in with the provider (the page then offers signing out).
    signed_in: bool,
}

/// The providers the user can talk to now: signed in with, or given a key for.
fn available() -> Vec<&'static Provider> {
    PROVIDERS.iter().filter(|p| p.held().is_some()).collect()
}

impl Setup {
    /// The provider's list of models is asked for, if the last one is old.
    pub fn refresh_list(&self) {
        catalog::refresh(self.provider);
    }

    /// What the page is told: the provider, the model, and the stand-in. Not the credential.
    pub fn json(&self) -> serde_json::Value {
        // Which providers the pickers offer (a test build's made-up one counts as its provider).
        let mut ready: Vec<&str> = available().iter().map(|p| p.id).collect();
        if !ready.contains(&self.provider.id) {
            ready.push(self.provider.id);
        }
        serde_json::json!({
            "provider": self.provider.id,
            "id": self.model,
            // The one to use while the provider doesn't have that one.
            "start": self.provider.start,
            // What the provider itself says it has, once it was asked.
            "models": catalog::known(self.provider.id),
            "thinking": self.thinking,
            "stand_in": self.stand_in(),
            "signed_in": self.signed_in,
            "available": ready,
        })
    }

    /// What the page sends in place of the credential. It works nowhere but in this browser's scheme handler, for
    /// this launch. A ChatGPT credential's stand-in is shaped like one and carries the account (which the page's
    /// code reads from it) and nothing else.
    fn stand_in(&self) -> String {
        let mark = format!("pw-standin-{}", nonce());
        match account_of(&self.key) {
            Some(account) => {
                let part = |v: serde_json::Value| {
                    base64::engine::general_purpose::STANDARD_NO_PAD.encode(v.to_string())
                };
                format!(
                    "{}.{}.{mark}",
                    part(serde_json::json!({ "alg": "none" })),
                    part(serde_json::json!({ ACCOUNT_CLAIM: { "chatgpt_account_id": account } }))
                )
            }
            None => mark,
        }
    }
}

/// The account a ChatGPT credential names; none in any other.
fn account_of(key: &str) -> Option<String> {
    claims(key)?[ACCOUNT_CLAIM]["chatgpt_account_id"]
        .as_str()
        .map(str::to_string)
}

/// The claims of a token-shaped credential (`a.b.c`, the middle part base64 JSON).
fn claims(key: &str) -> Option<serde_json::Value> {
    let mut parts = key.split('.');
    let (_, middle, _) = (parts.next()?, parts.next()?, parts.next()?);
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(middle.trim_end_matches('='))
        .or_else(|_| {
            base64::engine::general_purpose::STANDARD_NO_PAD.decode(middle.trim_end_matches('='))
        })
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Random for this launch: what makes a stand-in this browser's own.
fn nonce() -> &'static str {
    static NONCE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NONCE.get_or_init(|| {
        use ring::rand::SecureRandom;
        let mut bytes = [0u8; 16];
        // Without random numbers there is no stand-in worth the name: the process's own address noise then.
        if ring::rand::SystemRandom::new().fill(&mut bytes).is_err() {
            bytes = (&bytes as *const _ as usize as u128).to_le_bytes();
        }
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    })
}

const DEFAULT_THINKING: &str = "medium";
/// How hard a model may be asked to think (pi's thinking levels; each model says which of them it takes).
pub use pw_core::assistant_models::LEVELS as THINKING;
/// Whether an id the page sends can be a model's: checked before it is kept (the provider says whether there is one).
pub use pw_core::assistant_models::model_id;

/// The user's choice of model and effort at `provider` where there is one (and it is one), else `model` and
/// `thinking`.
fn chosen(provider: &Provider, model: String, thinking: String) -> (String, String) {
    let there = crate::app::assistant_choice(provider.id);
    (
        there.model.filter(|m| model_id(m)).unwrap_or(model),
        there
            .thinking
            .filter(|t| THINKING.contains(&t.as_str()))
            .unwrap_or(thinking),
    )
}

/// A test build's model, from its environment: a provider, a model, and a made-up credential for a made-up
/// provider address.
#[cfg(feature = "test-hooks")]
fn test_setup() -> Option<Setup> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let provider = Provider::find(&var("PUROWSER_ASSISTANT_TEST_PROVIDER")?)?;
    let (model, thinking) = chosen(
        provider,
        var("PUROWSER_ASSISTANT_TEST_MODEL")?,
        var("PUROWSER_ASSISTANT_TEST_THINKING").unwrap_or_else(|| DEFAULT_THINKING.into()),
    );
    Some(Setup {
        provider,
        model,
        thinking,
        key: var("PUROWSER_ASSISTANT_TEST_KEY")?,
        signed_in: false,
    })
}

/// The panel's model, if one is set up: the provider the user chose, if it can be reached (signed in with, or a key
/// given), else the one that can; and the model.
pub fn setup() -> Option<Setup> {
    #[cfg(feature = "test-hooks")]
    if let Some(setup) = test_setup() {
        return Some(setup);
    }
    let ready = available();
    let choice = crate::app::assistant_provider();
    let provider = ready
        .iter()
        .find(|p| choice.as_deref() == Some(p.id))
        .or(ready.first())
        .copied()?;
    let (model, thinking) = chosen(provider, provider.start.into(), DEFAULT_THINKING.into());
    Some(Setup {
        provider,
        model,
        thinking,
        key: provider.held()?,
        signed_in: provider.signs_in(),
    })
}

/// The credential to put on a request to `provider` now: the sign-in's access token (renewed first if it is about
/// to end), or the key the user gave.
pub(super) fn key_then(provider: &'static Provider, then: impl FnOnce(Option<String>) + 'static) {
    #[cfg(feature = "test-hooks")]
    if let Some(setup) = test_setup().filter(|s| s.provider.id == provider.id) {
        return then(Some(setup.key));
    }
    match provider.credential {
        Credential::Key { .. } => then(super::keys::get(provider.id)),
        Credential::SignIn => {
            super::account::with_account(move |account| then(account.map(|a| a.access)));
        }
    }
}

/// Where a provider's requests go. A test build can point them at made-up providers: one address, and under it one
/// place for each (`<address>/<provider>`).
fn base(provider: &Provider) -> String {
    #[cfg(feature = "test-hooks")]
    if let Some(all) = std::env::var("PUROWSER_ASSISTANT_UPSTREAM")
        .ok()
        .filter(|v| !v.is_empty())
    {
        return format!("{all}/{}", provider.id);
    }
    provider.base.to_string()
}

/// A request on its way: the page's task and the browser's task to the provider.
struct Forward {
    scheme: Retained<ProtocolObject<dyn WKURLSchemeTask>>,
    url: Retained<NSURL>,
    host: Retained<Host>,
    task: Retained<NSURLSessionDataTask>,
    /// Whether the page's task was given its response head.
    answered: bool,
    /// Whose credential went on it.
    provider: &'static Provider,
}

thread_local! {
    /// Requests on their way, by the provider task's number. Main thread only.
    static FORWARDS: RefCell<HashMap<usize, Forward>> = RefCell::new(HashMap::new());
    static SESSION: RefCell<Option<Retained<NSURLSession>>> = const { RefCell::new(None) };
}

define_class!(
    /// Takes the provider's answer for the system's URL loading. It keeps nothing itself (what it needs is in
    /// `FORWARDS`), and its session calls it on the main queue.
    #[unsafe(super(NSObject))]
    #[name = "PWAssistantModelDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl NSURLSessionDelegate for Delegate {}

    unsafe impl NSURLSessionTaskDelegate for Delegate {
        #[unsafe(method(URLSession:task:didCompleteWithError:))]
        fn did_complete(
            &self,
            _session: &NSURLSession,
            task: &NSURLSessionTask,
            error: Option<&NSError>,
        ) {
            let Some(forward) = FORWARDS.with(|f| f.borrow_mut().remove(&task.taskIdentifier()))
            else {
                return;
            };
            match error {
                // No answer at all: the page's request fails. One that broke off after it began just ends.
                Some(_) if !forward.answered => forward.host.fail(&forward.scheme),
                _ => forward.host.finish(&forward.scheme),
            }
        }

        /// The credential is for the provider's one address: a redirect is given to the page as the answer it is.
        #[unsafe(method(URLSession:task:willPerformHTTPRedirection:newRequest:completionHandler:))]
        fn redirected(
            &self,
            _session: &NSURLSession,
            _task: &NSURLSessionTask,
            _response: &NSHTTPURLResponse,
            _request: &NSURLRequest,
            completion: &block2::DynBlock<dyn Fn(*mut NSURLRequest)>,
        ) {
            completion.call((std::ptr::null_mut(),));
        }
    }

    unsafe impl NSURLSessionDataDelegate for Delegate {
        #[unsafe(method(URLSession:dataTask:didReceiveResponse:completionHandler:))]
        fn did_receive_response(
            &self,
            _session: &NSURLSession,
            task: &NSURLSessionDataTask,
            response: &NSURLResponse,
            completion: &block2::DynBlock<dyn Fn(NSURLSessionResponseDisposition)>,
        ) {
            FORWARDS.with(|f| {
                if let Some(forward) = f.borrow_mut().get_mut(&task.taskIdentifier()) {
                    let http = response.downcast_ref::<NSHTTPURLResponse>();
                    let status = http.map_or(200, |h| h.statusCode());
                    // The provider took the access token back before its time: renewed before the next request.
                    if status == 401 && forward.provider.signs_in() {
                        super::account::rejected();
                    }
                    let kind = http
                        .and_then(|h| {
                            h.valueForHTTPHeaderField(&NSString::from_str("Content-Type"))
                        })
                        .map_or_else(|| "application/octet-stream".to_string(), |k| k.to_string());
                    forward
                        .host
                        .respond(&forward.scheme, &forward.url, status, &kind);
                    forward.answered = true;
                }
            });
            completion.call((NSURLSessionResponseDisposition::Allow,));
        }

        #[unsafe(method(URLSession:dataTask:didReceiveData:))]
        fn did_receive_data(
            &self,
            _session: &NSURLSession,
            task: &NSURLSessionDataTask,
            data: &NSData,
        ) {
            FORWARDS.with(|f| {
                if let Some(forward) = f.borrow().get(&task.taskIdentifier())
                    && forward.host.live(&forward.scheme)
                {
                    unsafe { forward.scheme.didReceiveData(data) };
                }
            });
        }
    }
);

// SAFETY: the delegate has no state of its own.
unsafe impl Send for Delegate {}
unsafe impl Sync for Delegate {}

fn session(_mtm: MainThreadMarker) -> Retained<NSURLSession> {
    SESSION.with(|s| {
        s.borrow_mut()
            .get_or_insert_with(|| {
                let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(), init] };
                // Ephemeral: no cookies, no cache, nothing on disk. Called back on the main queue.
                unsafe {
                    NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
                        &NSURLSessionConfiguration::ephemeralSessionConfiguration(),
                        Some(ProtocolObject::from_ref(&*delegate)),
                        Some(&NSOperationQueue::mainQueue()),
                    )
                }
            })
            .clone()
    })
}

/// A request of the page's under `/model/`: sent on to the provider with the real credential, or refused.
pub(super) fn forward(
    host: &Host,
    scheme: &ProtocolObject<dyn WKURLSchemeTask>,
    url: &NSURL,
    path: &str,
) {
    let refuse = |status: isize| {
        host.respond(scheme, url, status, "text/plain");
        host.finish(scheme);
    };
    let request = unsafe { scheme.request() };
    let rest = path.strip_prefix("/model/").unwrap_or_default();
    let (id, rest) = rest
        .split_once('/')
        .map_or((rest, String::new()), |(id, rest)| (id, format!("/{rest}")));
    let Some((provider, at)) = Provider::find(id).and_then(|p| p.target(&rest).map(|at| (p, at)))
    else {
        return refuse(404);
    };
    if request.HTTPMethod().is_none_or(|m| m.to_string() != "POST") {
        return refuse(405);
    }
    // Set up for this provider, and asked with the stand-in the browser gave: nothing else gets the credential.
    let Some(setup) = setup().filter(|s| s.provider.id == provider.id) else {
        return refuse(503);
    };
    let stand_in = setup.stand_in();
    let sent = CARRIERS.iter().any(|name| {
        request
            .valueForHTTPHeaderField(&NSString::from_str(name))
            .is_some_and(|v| {
                let v = v.to_string();
                v.strip_prefix("Bearer ").unwrap_or(&v) == stand_in
            })
    });
    if !sent {
        return refuse(403);
    }
    let Some(target) =
        NSURL::URLWithString(&NSString::from_str(&format!("{}{at}", base(provider))))
    else {
        return refuse(502);
    };
    // Paw is in use: a day-long conversation gets its provider's new models too.
    setup.refresh_list();
    let out = NSMutableURLRequest::requestWithURL(&target);
    out.setHTTPMethod(&NSString::from_str("POST"));
    out.setTimeoutInterval(300.0);
    if let Some(headers) = request.allHTTPHeaderFields() {
        for name in headers.allKeys().iter() {
            if provider
                .headers
                .contains(&name.to_string().to_ascii_lowercase().as_str())
                && let Some(value) = headers.objectForKey(&name)
            {
                out.setValue_forHTTPHeaderField(Some(&value), &name);
            }
        }
    }
    out.setHTTPBody(Some(&body(&request)));
    // The credential goes on last, and fresh: a sign-in about to end is renewed first, which takes a moment.
    let (host, scheme, url) = (host.retain(), scheme.retain(), url.retain());
    key_then(provider, move |key| {
        // Stopped by WebKit while the credential was fetched: nothing is said to the task again.
        if !host.live(&scheme) {
            return host.finish(&scheme);
        }
        let (Some(key), Some(mtm)) = (key, MainThreadMarker::new()) else {
            host.respond(&scheme, &url, 503, "text/plain");
            return host.finish(&scheme);
        };
        let (name, value) = provider.carried(&key);
        out.setValue_forHTTPHeaderField(
            Some(&NSString::from_str(&value)),
            &NSString::from_str(name),
        );
        let task = session(mtm).dataTaskWithRequest(&out);
        FORWARDS.with(|f| {
            f.borrow_mut().insert(
                task.taskIdentifier(),
                Forward {
                    scheme,
                    url,
                    host,
                    task: task.clone(),
                    answered: false,
                    provider,
                },
            )
        });
        task.resume();
    });
}

/// The page's request body: given whole, or as a stream for a large one.
fn body(request: &objc2_foundation::NSURLRequest) -> Retained<NSData> {
    if let Some(data) = request.HTTPBody() {
        return data;
    }
    let mut bytes = Vec::new();
    if let Some(stream) = request.HTTPBodyStream() {
        stream.open();
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let n = unsafe {
                stream.read_maxLength(
                    std::ptr::NonNull::new(buffer.as_mut_ptr()).expect("a buffer"),
                    buffer.len(),
                )
            };
            if n <= 0 {
                break;
            }
            bytes.extend_from_slice(&buffer[..n as usize]);
        }
        stream.close();
    }
    NSData::with_bytes(&bytes)
}

/// WebKit stopped the page's task: if it was a request on its way to a provider, that is dropped with it (and
/// `true` comes back: nothing will answer the task again).
pub(super) fn stopped(scheme: &ProtocolObject<dyn WKURLSchemeTask>) -> bool {
    let key = super::key(scheme);
    FORWARDS.with(|f| {
        let mut forwards = f.borrow_mut();
        let ids: Vec<usize> = forwards
            .iter()
            .filter(|(_, fw)| super::key(&fw.scheme) == key)
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            if let Some(forward) = forwards.remove(id) {
                forward.task.cancel();
            }
        }
        !ids.is_empty()
    })
}

/// The panel closed: its requests on the way are dropped. At quit the requests may be gone before the panel is
/// (the thread's storage is torn down in no set order): nothing then to drop.
pub(super) fn closed(host: &Host) {
    let _ = FORWARDS.try_with(|f| {
        f.borrow_mut().retain(|_, forward| {
            let theirs = std::ptr::eq(&*forward.host, host);
            if theirs {
                forward.task.cancel();
            }
            !theirs
        })
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_reaches_only_what_is_listed_for_a_provider() {
        let at = |id: &str, path: &str| Provider::find(id).unwrap().target(path);
        assert_eq!(
            at("chatgpt", "/codex/responses").as_deref(),
            Some("/codex/responses")
        );
        assert_eq!(
            at("anthropic", "/v1/messages").as_deref(),
            Some("/messages?beta=true")
        );
        assert_eq!(
            at("google", "/models/gemini-3.5-flash:streamGenerateContent").as_deref(),
            Some("/models/gemini-3.5-flash:streamGenerateContent?alt=sse")
        );
        for (id, path) in [
            ("chatgpt", "/accounts"),
            ("chatgpt", "/codex/responses/x"),
            ("openai", "/files"),
            ("openai", "/v1/messages"),
            ("anthropic", "/v1/files"),
            ("google", "/models/:streamGenerateContent"),
            ("google", "/models/a/b:streamGenerateContent"),
            ("google", "/models/a?key=1:streamGenerateContent"),
            ("google", "/models/a%2Fb:streamGenerateContent"),
            ("google", "/files/a:streamGenerateContent"),
            ("google", "/models/a:generateContent"),
            ("openrouter", "/keys"),
        ] {
            assert_eq!(at(id, path), None, "{id} {path}");
        }
    }

    #[test]
    fn no_header_that_can_carry_a_credential_is_passed_on() {
        for p in PROVIDERS {
            assert!(CARRIERS.contains(&p.carrier.0.to_ascii_lowercase().as_str()));
            for carrier in CARRIERS {
                assert!(!p.headers.contains(carrier), "{} {carrier}", p.id);
            }
        }
    }

    #[test]
    fn a_list_is_asked_with_the_providers_own_header() {
        let asked = |id: &str| Provider::find(id).unwrap().list_request("KEY");
        let (url, headers) = asked("anthropic");
        assert_eq!(url, "https://api.anthropic.com/v1/models?limit=1000");
        assert!(headers.contains(&("x-api-key", "KEY".into())));
        assert!(headers.contains(&("anthropic-version", "2023-06-01".into())));
        assert!(headers.iter().all(|(name, _)| *name != "Authorization"));
        let (_, headers) = asked("google");
        assert!(headers.contains(&("x-goog-api-key", "KEY".into())));
        let (_, headers) = asked("openai");
        assert!(headers.contains(&("Authorization", "Bearer KEY".into())));
        // The account goes with the sign-in it is named in.
        let part = |v: serde_json::Value| {
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string())
        };
        let token = format!(
            "h.{}.s",
            part(serde_json::json!({ ACCOUNT_CLAIM: { "chatgpt_account_id": "acct-1" } }))
        );
        let (_, headers) = Provider::find("chatgpt").unwrap().list_request(&token);
        assert!(headers.contains(&("chatgpt-account-id", "acct-1".into())));
    }
}
