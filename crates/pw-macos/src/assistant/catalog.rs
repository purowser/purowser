//! The models of the provider the user talks to, asked from the provider itself (what is taken from its answer, and
//! where that is kept: `pw_core::assistant_models`).
//!
//! The browser asks, with the credential it holds and only at the address that credential belongs to; the page is
//! handed the few facts of each model. When: right after a sign-in or a new key, and when Paw is opened or used and
//! the last answer is older than `FRESH_MS`. Nothing is asked for someone who doesn't open Paw. No answer, a refusal
//! or an empty list changes nothing: the last list stays.
//!
//! Main thread only, but for the request and the file, which are done off it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, define_class, msg_send};
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSObject, NSObjectProtocol, NSString,
    NSURL, NSURLRequest, NSURLResponse, NSURLSession, NSURLSessionConfiguration,
    NSURLSessionDelegate, NSURLSessionTask, NSURLSessionTaskDelegate,
};
use pw_core::assistant_models::{self as models, List, Listed, Lists};

use super::model::{self, Provider};

/// A list older than this is asked for again.
const FRESH_MS: u64 = 6 * 60 * 60 * 1000;
/// After a try that gave no list: not again before this long.
const AGAIN_MS: u64 = 10 * 60 * 1000;

#[derive(Default)]
struct State {
    /// The profile's file was read.
    read: bool,
    lists: Lists,
    /// Who is being asked now, and when each was last tried.
    asking: HashSet<&'static str>,
    tried: HashMap<&'static str, u64>,
    /// Counts what makes an answer still on its way nobody's (signed out, a key forgotten).
    epoch: u64,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Reads the profile's lists if they weren't yet (off the main thread), then calls `then` on the main thread.
pub fn load(then: impl FnOnce() + 'static) {
    if STATE.with(|s| s.borrow().read) {
        return then();
    }
    let Some(profile) = crate::passwords::profile() else {
        STATE.with(|s| s.borrow_mut().read = true);
        return then();
    };
    crate::passwords::off_main(
        true,
        move || models::load(&profile),
        move |kept| {
            STATE.with(|s| {
                let mut s = s.borrow_mut();
                // An answer that came while the file was read is the newer one.
                for (provider, list) in kept {
                    s.lists.entry(provider).or_insert(list);
                }
                s.read = true;
            });
            then();
        },
    );
}

/// The models `provider` listed last; `None`: it never did.
pub fn known(provider: &str) -> Option<Vec<Listed>> {
    STATE.with(|s| s.borrow().lists.get(provider).map(|l| l.models.clone()))
}

/// Asks `provider` for its models if the list there is is old (or there is none). The panels hear of a new one.
pub fn refresh(provider: &'static Provider) {
    let now = now_ms();
    let epoch = STATE.with(|s| {
        let mut s = s.borrow_mut();
        // A clock set back doesn't make a list young for years.
        let young = |at: u64, for_ms: u64| at <= now && now - at < for_ms;
        let fresh = s
            .lists
            .get(provider.id)
            .is_some_and(|l| young(l.asked_ms, FRESH_MS));
        let tried = s
            .tried
            .get(provider.id)
            .is_some_and(|at| young(*at, AGAIN_MS));
        if !s.read || fresh || tried || !s.asking.insert(provider.id) {
            return None;
        }
        s.tried.insert(provider.id, now);
        Some(s.epoch)
    });
    if let Some(epoch) = epoch {
        attempt(provider, epoch, true);
    }
}

/// One try. A sign-in the provider refuses is renewed and tried once more (`again`).
fn attempt(provider: &'static Provider, epoch: u64, again: bool) {
    model::key_then(provider, move |key| {
        let Some(key) = key else {
            done(provider, epoch);
            return;
        };
        ask(provider, key, move |answer| {
            if matches!(answer, Answer::Refused) && again && provider.signs_in() {
                super::account::rejected();
                return attempt(provider, epoch, false);
            }
            if done(provider, epoch)
                && let Answer::Models(list) = answer
            {
                keep(provider, list);
            }
        });
    });
}

/// `provider` isn't being asked any more; whether its answer still counts.
fn done(provider: &Provider, epoch: u64) -> bool {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let counts = s.epoch == epoch;
        if counts {
            s.asking.remove(provider.id);
        }
        counts
    })
}

fn keep(provider: &Provider, list: Vec<Listed>) {
    let (news, lists) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let news = s.lists.get(provider.id).map(|l| &l.models) != Some(&list);
        s.tried.remove(provider.id);
        s.lists.insert(
            provider.id.to_string(),
            List {
                asked_ms: now_ms(),
                models: list,
            },
        );
        (news, s.lists.clone())
    });
    store(lists);
    if news {
        crate::app::assistant_account_changed(None);
    }
}

/// The list was an account's or a key's that is gone: forgotten, and an answer still on its way is dropped.
pub fn forget(provider: &str) {
    let lists = STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.epoch += 1;
        s.asking.clear();
        s.tried.remove(provider);
        s.lists.remove(provider);
        s.lists.clone()
    });
    store(lists);
}

fn store(lists: Lists) {
    if let Some(profile) = crate::passwords::profile() {
        crate::passwords::off_main(
            true,
            move || models::store(&profile, &lists),
            |written| {
                if let Err(e) = written {
                    eprintln!("purowser: the providers' model lists weren't kept: {e}");
                }
            },
        );
    }
}

/// Tries a key the user just gave, by asking for its models: `then` gets whether the provider said that it isn't one.
/// (No answer, or another refusal, says nothing about the key: it is kept.) The list it gives is kept.
pub fn check(provider: &'static Provider, key: String, then: impl FnOnce(bool) + 'static) {
    ask(provider, key, move |answer| match answer {
        Answer::Refused => then(true),
        Answer::Models(list) => {
            keep(provider, list);
            then(false);
        }
        Answer::Nothing => then(false),
    });
}

enum Answer {
    Models(Vec<Listed>),
    /// The provider said no to the credential itself.
    Refused,
    /// No answer, or none to go by.
    Nothing,
}

/// Asks `provider` for its models with `key`; `then` gets the answer on the main thread.
fn ask(provider: &'static Provider, key: String, then: impl FnOnce(Answer) + 'static) {
    let (url, headers) = provider.list_request(&key);
    crate::passwords::off_main(
        false,
        move || {
            let (status, body) = autoreleasepool(|_| get(&url, &headers));
            let refused = if provider.signs_in() {
                status == Some(401)
            } else {
                models::refuses_key(provider.id, status, &body)
            };
            match status {
                _ if refused => Answer::Refused,
                Some(200) => {
                    models::read(provider.id, &body).map_or(Answer::Nothing, Answer::Models)
                }
                _ => Answer::Nothing,
            }
        },
        then,
    );
}

define_class!(
    /// Keeps a request at the address it was made for: a redirect is an answer like any other, never followed with
    /// the credential.
    #[unsafe(super(NSObject))]
    #[name = "PWAssistantStaysThere"]
    struct StaysThere;

    unsafe impl NSObjectProtocol for StaysThere {}
    unsafe impl NSURLSessionDelegate for StaysThere {}
    unsafe impl NSURLSessionTaskDelegate for StaysThere {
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
);

/// What `url` answers, waited for on this thread (never the main one): its status (`None`: no answer) and its body.
fn get(url: &str, headers: &[(&'static str, String)]) -> (Option<isize>, Vec<u8>) {
    let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else {
        return (None, Vec::new());
    };
    let request = NSMutableURLRequest::requestWithURL(&url);
    request.setTimeoutInterval(20.0);
    for (name, value) in headers {
        request.setValue_forHTTPHeaderField(
            Some(&NSString::from_str(value)),
            &NSString::from_str(name),
        );
    }
    let delegate: Retained<StaysThere> = unsafe { msg_send![StaysThere::alloc(), init] };
    // No cookies, no cache, nothing on disk; let go of when its one answer is here.
    let session = unsafe {
        NSURLSession::sessionWithConfiguration_delegate_delegateQueue(
            &NSURLSessionConfiguration::ephemeralSessionConfiguration(),
            Some(ProtocolObject::from_ref(&*delegate)),
            None,
        )
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let block = block2::RcBlock::new(
        move |data: *mut NSData, response: *mut NSURLResponse, _error: *mut NSError| {
            let status = unsafe { response.as_ref() }
                .and_then(|r| r.downcast_ref::<NSHTTPURLResponse>())
                .map(|r| r.statusCode());
            let body = unsafe { data.as_ref() }.map_or_else(Vec::new, |d| d.to_vec());
            let _ = tx.send((status, body));
        },
    );
    let task = unsafe { session.dataTaskWithRequest_completionHandler(&request, &block) };
    task.resume();
    session.finishTasksAndInvalidate();
    // One that keeps trickling in isn't waited for without end.
    rx.recv_timeout(Duration::from_secs(40))
        .unwrap_or_else(|_| {
            task.cancel();
            (None, Vec::new())
        })
}
