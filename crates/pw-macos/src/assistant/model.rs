//! The assistant's model requests: from the panel's page to the provider, through the browser.
//!
//! The page never has a credential. It is given a **stand-in**, and sends its model requests to its own scheme
//! (`/model/<provider>/…`). Here the browser checks the stand-in, puts the real credential in its place and sends
//! the request to the provider, giving the answer back to the page piece by piece as it comes.
//!
//! What the page can reach this way is fixed here, not by the page: a provider's one address and the few paths
//! listed for it; of the page's headers only the ones listed travel; `Authorization` is always the browser's. No
//! cookies, no cache, nothing kept (an ephemeral session), and none of it in the traffic agents can see.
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
    NSOperationQueue, NSString, NSURL, NSURLResponse, NSURLSession, NSURLSessionConfiguration,
    NSURLSessionDataDelegate, NSURLSessionDataTask, NSURLSessionDelegate,
    NSURLSessionResponseDisposition, NSURLSessionTask, NSURLSessionTaskDelegate,
};
use objc2_web_kit::WKURLSchemeTask;

use super::Host;

/// A model provider as the browser reaches it.
struct Provider {
    id: &'static str,
    /// Where its requests go.
    base: &'static str,
    /// The paths the page may ask for under `/model/<id>`.
    paths: &'static [&'static str],
    /// The page's request headers that travel (lower case). `Authorization` never does: it is the browser's.
    headers: &'static [&'static str],
}

const PROVIDERS: &[Provider] = &[
    Provider {
        id: "chatgpt",
        base: "https://chatgpt.com/backend-api",
        paths: &["/codex/responses"],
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
    // OpenRouter, with the key the user gave: chat completions only (the models of pi's list that use them).
    Provider {
        id: "openrouter",
        base: "https://openrouter.ai/api/v1",
        paths: &["/chat/completions"],
        headers: &[
            "accept",
            "content-type",
            "http-referer",
            "x-title",
            "x-openrouter-title",
            "x-openrouter-categories",
            "user-agent",
        ],
    },
];

/// The claim a ChatGPT credential carries its account in.
const ACCOUNT_CLAIM: &str = "https://api.openai.com/auth";

/// Which model the panel talks to, and the credential the browser holds for it.
pub struct Setup {
    pub provider: &'static str,
    pub model: String,
    pub thinking: String,
    /// The real credential. Never leaves this module but on a request to the provider.
    key: String,
    /// The credential is the browser's sign-in with the provider (the page then offers signing out).
    signed_in: bool,
}

/// The providers the user can talk to now: signed in with, or given a key for.
fn available() -> Vec<&'static str> {
    let mut all = Vec::new();
    if super::account::known().is_some() {
        all.push("chatgpt");
    }
    if super::keys::get("openrouter").is_some() {
        all.push("openrouter");
    }
    all
}

impl Setup {
    /// What the page is told: the provider, the model, and the stand-in. Not the credential.
    pub fn json(&self) -> serde_json::Value {
        // Which providers the pickers offer (a test build's made-up one counts as its provider).
        let mut ready = available();
        if !ready.contains(&self.provider) {
            ready.push(self.provider);
        }
        serde_json::json!({
            "provider": self.provider,
            "id": self.model,
            // The one to use while the provider doesn't have that one.
            "start": default_model(self.provider),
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
        let account = claims(&self.key).and_then(|c| {
            c[ACCOUNT_CLAIM]["chatgpt_account_id"]
                .as_str()
                .map(str::to_string)
        });
        match account {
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

/// The model the panel talks to until the user chooses another.
const DEFAULT_MODEL: &str = "gpt-6.1-terra";
const DEFAULT_THINKING: &str = "medium";
/// How hard a model may be asked to think (pi's thinking levels; each model says which of them it takes).
pub const THINKING: &[&str] = &["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// Whether `id` can be a model's id: what the page sends is checked before it is kept (the provider says whether
/// there is such a model). OpenRouter's are `vendor/model`, maybe with `:variant`.
pub fn model_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'/' | b':' | b'~')
        })
}

/// Whether `id` is a provider's the browser reaches.
pub fn provider_id(id: &str) -> bool {
    PROVIDERS.iter().any(|p| p.id == id)
}

/// The model a provider starts with.
fn default_model(provider: &str) -> &'static str {
    match provider {
        "openrouter" => "openai/gpt-6.1-terra",
        _ => DEFAULT_MODEL,
    }
}

/// The user's choice of model and effort where there is one (and it is one), else `model` and `thinking`.
fn chosen(model: String, thinking: String) -> (String, String) {
    let (m, t) = crate::app::assistant_model();
    (
        m.filter(|m| model_id(m)).unwrap_or(model),
        t.filter(|t| THINKING.contains(&t.as_str()))
            .unwrap_or(thinking),
    )
}

/// A test build's model, from its environment: a provider, a model, and a made-up credential for a made-up
/// provider address.
#[cfg(feature = "test-hooks")]
fn test_setup() -> Option<Setup> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let provider = var("PUROWSER_ASSISTANT_TEST_PROVIDER")?;
    let provider = PROVIDERS.iter().find(|p| p.id == provider)?.id;
    let (model, thinking) = chosen(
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
    let provider = choice
        .as_deref()
        .filter(|p| ready.contains(p))
        .and_then(|p| PROVIDERS.iter().find(|x| x.id == p).map(|x| x.id))
        .or_else(|| ready.first().copied())?;
    // A model chosen for another provider isn't this one's.
    let (model, thinking) = if choice.as_deref() == Some(provider) {
        chosen(default_model(provider).into(), DEFAULT_THINKING.into())
    } else {
        (default_model(provider).into(), DEFAULT_THINKING.into())
    };
    let (key, signed_in) = match provider {
        "openrouter" => (super::keys::get("openrouter")?, false),
        _ => (super::account::known()?.access, true),
    };
    Some(Setup {
        provider,
        model,
        thinking,
        key,
        signed_in,
    })
}

/// The credential to put on a request to `provider` now: the sign-in's access token (renewed first if it is about
/// to end), or the key the user gave.
fn key_then(provider: &'static str, then: impl FnOnce(Option<String>) + 'static) {
    #[cfg(feature = "test-hooks")]
    if let Some(setup) = test_setup().filter(|s| s.provider == provider) {
        return then(Some(setup.key));
    }
    match provider {
        "openrouter" => then(super::keys::get("openrouter")),
        _ => super::account::with_account(move |account| then(account.map(|a| a.access))),
    }
}

/// Where a provider's requests go. A test build can point them at a made-up provider.
fn base(provider: &Provider) -> String {
    #[cfg(feature = "test-hooks")]
    if let Some(base) = std::env::var("PUROWSER_ASSISTANT_UPSTREAM")
        .ok()
        .filter(|v| !v.is_empty())
    {
        return base;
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
    provider: &'static str,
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
                    if status == 401 && forward.provider == "chatgpt" {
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
    let Some(provider) = PROVIDERS
        .iter()
        .find(|p| p.id == id)
        .filter(|p| p.paths.contains(&rest.as_str()))
    else {
        return refuse(404);
    };
    if request.HTTPMethod().is_none_or(|m| m.to_string() != "POST") {
        return refuse(405);
    }
    // Set up for this provider, and asked with the stand-in the browser gave: nothing else gets the credential.
    let Some(setup) = setup().filter(|s| s.provider == provider.id) else {
        return refuse(503);
    };
    let sent = request
        .valueForHTTPHeaderField(&NSString::from_str("Authorization"))
        .map(|v| v.to_string());
    if sent.as_deref() != Some(format!("Bearer {}", setup.stand_in()).as_str()) {
        return refuse(403);
    }
    let Some(target) =
        NSURL::URLWithString(&NSString::from_str(&format!("{}{rest}", base(provider))))
    else {
        return refuse(502);
    };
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
    key_then(provider.id, move |key| {
        // Stopped by WebKit while the credential was fetched: nothing is said to the task again.
        if !host.live(&scheme) {
            return host.finish(&scheme);
        }
        let (Some(key), Some(mtm)) = (key, MainThreadMarker::new()) else {
            host.respond(&scheme, &url, 503, "text/plain");
            return host.finish(&scheme);
        };
        out.setValue_forHTTPHeaderField(
            Some(&NSString::from_str(&format!("Bearer {key}"))),
            &NSString::from_str("Authorization"),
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
                    provider: provider.id,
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
