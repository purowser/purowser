//! workflow++ (plan): the remaining items of a task, handed to the browser.
//!
//! An agent that did the same steps for item 2 of N spawns a workflow (a draft or a saved one) for the rest, and goes
//! on. The browser runs the items in the background, a few tabs at a time: a deterministic engine under the agent's
//! control, not a second agent.
//!
//! - **Not `workflow.run` per item.** That call belongs to saved workflows (it counts their runs and divergences, and
//!   lets their declared side effects through). A spawned run checks a draft as `workflow.save` would and runs the
//!   spec item by item with its own state; side effects never go through.
//! - **Read only (v1),** checked on the spec and its sub-workflows at spawn (no `act`, no `input`, `data` only GET,
//!   HEAD or a GraphQL query, no known side-effect address), and on every navigation and data request while it runs:
//!   none leaves the run's site.
//! - **Trust before scale.** A draft needs two items the agent did by hand (`done`): they run first, one at a time,
//!   and must give its results; then one item nobody has done; only then the rest, in parallel.
//! - **On disk** (`workflow-batches.json`, a week). A run that was going when the browser stopped is `interrupted`;
//!   `workflow.resume` goes on, and an item that was running runs again (reads at least once).
//! - **Load on a site** is the browser's, across all runs: one origin's requests from spawned runs start at least the
//!   interval apart, and an agent's runs share its tabs. It covers their own navigations and data requests, not what
//!   pages then load.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex};
use std::time::{Duration, Instant};

use pw_protocol::Method;
use pw_protocol::types::PageId;
use pw_protocol::workflow::{
    BatchItem, BatchState, BatchStatus, RunOutcome, RunState, SpawnParams, Step, WorkflowSpec,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{AgentId, ErrorKind, Exec, Rpc, RpcError, m};

const FILE: &str = "workflow-batches.json";
/// How long a finished or stopped run stays for `workflow.status`.
const KEEP_MS: u128 = 7 * 24 * 3600 * 1000;
/// Most items one run takes.
const MAX_ITEMS: usize = 500;
/// The items of the agent's a draft needs , and the most it may hand over.
const NEED_DONE: usize = 2;
const MAX_DONE: usize = 5;
/// The longest a status call waits.
const MAX_WAIT_MS: u64 = 60_000;
/// One item's longest run.
const ITEM_TIMEOUT_MS: u64 = 120_000;
/// The longest interval an agent may ask for between requests.
const MAX_INTERVAL_MS: u64 = 10_000;
/// How much of a value a reason quotes.
const QUOTE_CHARS: usize = 120;

/// The user's limits for spawned runs (D-42: settings, not fixed). The agent may ask for fewer tabs or more time
/// between requests, never the other way.
pub(super) struct Limits {
    /// Tabs an agent's runs use at once.
    pub tabs: u32,
    /// The time between requests to one origin, once the burst is spent.
    pub interval_ms: u64,
    /// Requests to one origin that may go without waiting (as amended 2026-11-27): a short list
    /// isn't made to wait for a rate that only matters over many requests. One more every `interval_ms`.
    pub burst: u32,
}

pub(super) fn limits() -> Limits {
    // Test builds: other limits, for measuring what a site is asked to carry.
    let over = |key: &str| -> Option<u64> {
        cfg!(feature = "test-hooks")
            .then(|| std::env::var(key).ok()?.parse().ok())
            .flatten()
    };
    Limits {
        tabs: over("PUROWSER_RUN_TABS").map_or(3, |v| v as u32),
        interval_ms: over("PUROWSER_RUN_INTERVAL_MS").unwrap_or(300),
        burst: over("PUROWSER_RUN_BURST").map_or(6, |v| v as u32),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Item {
    params: BTreeMap<String, Value>,
    /// The result the agent got for it by hand: the item is run again first and must give the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    own: Option<Value>,
    state: BatchState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    page: Option<PageId>,
    /// The run's change counter when this item last changed (`workflow.status` cursors).
    #[serde(default)]
    changed: u64,
}

impl Item {
    fn new(params: BTreeMap<String, Value>, own: Option<Value>) -> Self {
        Self {
            params,
            own,
            state: BatchState::Queued,
            result: None,
            reason: None,
            page: None,
            changed: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Record {
    run: String,
    agent: String,
    spec: WorkflowSpec,
    version: u32,
    items: Vec<Item>,
    state: BatchState,
    tabs: u32,
    interval_ms: u64,
    /// The site every item stays on (`pw_core::site_notes::site_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    site: Option<String>,
    /// The workflows it runs (`run` steps), as checked at spawn: one saved later doesn't change the run.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    subs: BTreeMap<String, WorkflowSpec>,
    created_ms: u128,
    /// Bumped on every change; items carry the value of their last one.
    seq: u64,
}

impl Record {
    /// Items that must finish, one at a time, before the rest start: the agent's own, then one it never did.
    fn gate(&self) -> usize {
        self.items.iter().filter(|i| i.own.is_some()).count() + 1
    }

    fn done(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.state == BatchState::Done)
            .count()
    }

    fn status(&self, since: Option<u64>) -> BatchStatus {
        BatchStatus {
            run: self.run.clone(),
            state: self.state,
            total: self.items.len(),
            done: self.done(),
            items: self
                .items
                .iter()
                .enumerate()
                .filter(|(_, i)| since.is_none_or(|s| i.changed > s))
                .map(|(index, i)| BatchItem {
                    index,
                    state: i.state,
                    result: i.result.clone(),
                    reason: i.reason.clone(),
                    page: i.page.clone(),
                })
                .collect(),
            cursor: self.seq,
        }
    }

    fn touch(&mut self, index: usize) {
        self.seq += 1;
        if let Some(i) = self.items.get_mut(index) {
            i.changed = self.seq;
        }
    }

    /// The run's state changes (and is announced when it needs the agent).
    fn become_(&mut self, agent: &AgentId, state: BatchState) {
        if self.state != state {
            self.state = state;
            self.seq += 1;
            publish(agent, self);
        }
    }

    fn running(&self) -> bool {
        matches!(self.state, BatchState::Queued | BatchState::Running)
    }
}

struct Batch {
    rec: Mutex<Record>,
    changed: Condvar,
    cancelled: AtomicBool,
    /// Script workers running its items now: stopped by `workflow.cancel`.
    scripts: Mutex<Vec<String>>,
}

impl Batch {
    fn new(rec: Record) -> Arc<Self> {
        Arc::new(Self {
            rec: Mutex::new(rec),
            changed: Condvar::new(),
            cancelled: AtomicBool::new(false),
            scripts: Mutex::new(Vec::new()),
        })
    }

    fn rec(&self) -> std::sync::MutexGuard<'_, Record> {
        self.rec.lock().unwrap_or_else(|e| e.into_inner())
    }
}

static BATCHES: LazyLock<Mutex<HashMap<String, Arc<Batch>>>> = LazyLock::new(Default::default);
static PROFILE: Mutex<Option<PathBuf>> = Mutex::new(None);
/// One write at a time, in order.
static WRITE: Mutex<()> = Mutex::new(());

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Reads the profile's runs: those that were going are interrupted (their running items go back to the queue).
pub(super) fn open(profile: &std::path::Path) {
    *PROFILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(profile.to_path_buf());
    let records: Vec<Record> = std::fs::read(profile.join(FILE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let now = now_ms();
    let mut map = BATCHES.lock().unwrap_or_else(|e| e.into_inner());
    for mut r in records {
        if now.saturating_sub(r.created_ms) > KEEP_MS {
            continue;
        }
        if r.running() {
            r.state = BatchState::Interrupted;
            for i in 0..r.items.len() {
                if r.items[i].state == BatchState::Running {
                    r.items[i].state = BatchState::Queued;
                    r.touch(i);
                }
            }
        }
        map.insert(r.run.clone(), Batch::new(r));
    }
}

/// Writes every run to the profile (on each change, in order).
fn save() {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(profile) = PROFILE.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return;
    };
    let records: Vec<Record> = BATCHES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .map(|b| b.rec().clone())
        .collect();
    let bytes = serde_json::to_vec(&records).unwrap_or_default();
    if let Err(e) = pw_core::session::write_file(&profile.join(FILE), &bytes, true) {
        eprintln!("purowser: saving spawned workflow runs failed: {e}");
    }
}

fn batch(agent: &AgentId, run: &str) -> Rpc<Arc<Batch>> {
    BATCHES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(run)
        .filter(|b| b.rec().agent == agent.0)
        .cloned()
        .ok_or_else(|| {
            RpcError::new(
                ErrorKind::InvalidRequest,
                format!("no spawned run `{run}` of yours (they are kept a week)"),
            )
        })
}

// ── Load on a site ──────────────────────────────────────────────────────────────────────────────────────────────

/// What spawned runs may still send to one origin without waiting: `tokens` requests as of `at` (a token bucket: up
/// to the burst, one more every interval).
struct Bucket {
    tokens: f64,
    at: Instant,
    /// How many times slower than asked this origin is taken, since it refused a request (`slow_down`): 1, 2, 4 …
    slower: u32,
    /// When it last refused one.
    refused_at: Option<Instant>,
    /// Nothing goes there before this (the wait it asked for).
    hold: Option<Instant>,
}

type Gate = Arc<Mutex<Option<Bucket>>>;

/// Per origin, what spawned runs and scripts may send there. Shared by every run (every agent's), so several can't
/// add up to more than one may; held while a request waits its turn, so a wake-up delay never shortens a wait.
static GATES: LazyLock<Mutex<HashMap<String, Gate>>> = LazyLock::new(Default::default);

/// The slowest an origin is taken after refusals: this many times the pace asked for (4.8 s at 300 ms).
const SLOWEST: u32 = 16;
/// The wait after a refusal that named none, and the longest one kept to.
const REFUSAL_WAIT: Duration = Duration::from_secs(1);
const REFUSAL_WAIT_MAX: Duration = Duration::from_secs(10);
/// An origin that refused nothing for this long is taken at the pace asked for again.
const FORGIVEN_AFTER: Duration = Duration::from_secs(600);

fn gate_of(origin: &str) -> Gate {
    GATES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(origin.to_string())
        .or_default()
        .clone()
}

/// The site at `origin` refused a request (429 or 503: a page, or a page's own data request) that was asked for at
/// `asked`. Whatever its limit is, the pace was over it: from now on requests there go half as fast (down to
/// `SLOWEST`), none in a burst, and none before the wait it asked for. The pace never goes above what was
/// asked for.
///
/// A request already on its way when the origin was last slowed down went out at the old pace: its refusal says
/// nothing about the new one, and only renews the wait.
pub(super) fn slow_down(origin: &str, retry_after_s: Option<u32>, asked: Instant) {
    let gate = gate_of(origin);
    let mut gate = gate.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let bucket = gate.get_or_insert(Bucket {
        tokens: 0.0,
        at: now,
        slower: 1,
        refused_at: None,
        hold: None,
    });
    let fresh = bucket.refused_at.is_none_or(|t| asked > t);
    if fresh {
        bucket.slower = (bucket.slower * 2).min(SLOWEST);
    }
    bucket.refused_at = Some(now);
    bucket.tokens = 0.0;
    bucket.at = now;
    let wait = retry_after_s
        .map_or(REFUSAL_WAIT, |s| Duration::from_secs(u64::from(s)))
        .min(REFUSAL_WAIT_MAX);
    bucket.hold = Some(bucket.hold.map_or(now + wait, |h| h.max(now + wait)));
}

#[cfg(feature = "test-hooks")]
pub(super) fn forget_refusals() {
    GATES.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// How many times slower than asked `origin` is taken now (1: as asked).
#[cfg(test)]
fn slowed(origin: &str) -> u32 {
    let gate = gate_of(origin);
    let gate = gate.lock().unwrap_or_else(|e| e.into_inner());
    gate.as_ref().map_or(1, |b| b.slower)
}

/// Takes a turn at `origin`: at once while the burst lasts, else once the next one is due (one every `interval`).
/// False: `stop` said to give up meanwhile.
fn wait_turn(origin: &str, interval: Duration, burst: u32, stop: &dyn Fn() -> bool) -> bool {
    let gate = gate_of(origin);
    let mut gate = gate.lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    let bucket = gate.get_or_insert(Bucket {
        tokens: f64::from(burst.max(1)),
        at: now,
        slower: 1,
        refused_at: None,
        hold: None,
    });
    if bucket
        .refused_at
        .is_some_and(|t| now.duration_since(t) > FORGIVEN_AFTER)
    {
        bucket.slower = 1;
        bucket.refused_at = None;
    }
    // An origin that refused a request is taken slower, and one at a time.
    let full = if bucket.slower > 1 {
        1.0
    } else {
        f64::from(burst.max(1))
    };
    let every = (interval.as_secs_f64() * f64::from(bucket.slower)).max(0.001);
    bucket.tokens = (bucket.tokens + now.duration_since(bucket.at).as_secs_f64() / every).min(full);
    bucket.at = now;
    let held = bucket.hold.take().filter(|h| *h > now);
    if bucket.tokens < 1.0 || held.is_some() {
        let due = now + Duration::from_secs_f64((1.0 - bucket.tokens).max(0.0) * every);
        let due = held.map_or(due, |h| h.max(due));
        loop {
            if stop() {
                return false;
            }
            let now = Instant::now();
            if now >= due {
                break;
            }
            std::thread::sleep((due - now).min(Duration::from_millis(50)));
        }
        bucket.tokens = 1.0;
        bucket.at = Instant::now();
    }
    if stop() {
        return false;
    }
    bucket.tokens -= 1.0;
    true
}

/// A turn at `origin` for a page asked for again after the site refused it: at the pace its origin now gets, after
/// the wait it asked for. False: `stop` said to give up meanwhile.
pub(super) fn wait_again(origin: &str, stop: &dyn Fn() -> bool) -> bool {
    let Limits {
        interval_ms, burst, ..
    } = limits();
    wait_turn(origin, Duration::from_millis(interval_ms), burst, stop)
}

/// Tabs each agent's spawned runs, and its scripts' navigations, use now.
static ACTIVE: LazyLock<Mutex<HashMap<String, u32>>> = LazyLock::new(Default::default);

/// One of an agent's tabs for spawned runs and scripts' navigations, given back when dropped.
pub(super) struct Slot(String);

impl Slot {
    fn take(agent: &str, max: u32) -> Option<Self> {
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        let n = active.entry(agent.to_string()).or_insert(0);
        if *n >= max {
            return None;
        }
        *n += 1;
        Some(Self(agent.to_string()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if let Some(n) = ACTIVE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&self.0)
        {
            *n = n.saturating_sub(1);
        }
    }
}

/// Whether this thread serves a spawned run (its calls are paced and guarded by `pace`).
pub(super) fn serving() -> bool {
    SERVING.with(|s| s.borrow().is_some())
}

/// A script's navigation, outside a spawned run: it waits for one of the agent's tabs for such work and for its
/// origin's turn, as a run's item does. So a script that opens a list of pages at once (`Promise.all`) loads them a
/// few at a time, at the pace a run would. The slot is held while the page loads. A script that opens its
/// pages one after another never waits here: a page takes longer than a turn.
pub(super) fn turn(agent: &AgentId, method: &str, params: &Value) -> Rpc<Option<Slot>> {
    if serving() || !matches!(method, "page.open" | "page.navigate") {
        return Ok(None);
    }
    let Some(url) = params.get("url").and_then(Value::as_str) else {
        return Ok(None);
    };
    let stopped = || RpcError::new(ErrorKind::ScriptFailed, "the script was cancelled");
    let Limits {
        tabs,
        interval_ms,
        burst,
    } = limits();
    let slot = loop {
        if let Some(slot) = Slot::take(&agent.0, tabs) {
            break slot;
        }
        if super::script_cancelled() {
            return Err(stopped());
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    if !wait_turn(
        &origin_of(url),
        Duration::from_millis(interval_ms),
        burst,
        &super::script_cancelled,
    ) {
        return Err(stopped());
    }
    Ok(Some(slot))
}

pub(super) fn origin_of(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    format!("{scheme}://{host}")
}

thread_local! {
    /// The run this worker thread serves.
    static SERVING: RefCell<Option<Arc<Batch>>> = const { RefCell::new(None) };
    /// The tabs the current item opened: closed when it ends, whatever its end (one that diverged keeps its own).
    static ITEM_PAGES: RefCell<Vec<PageId>> = const { RefCell::new(Vec::new()) };
    /// The script workers the current item started.
    static ITEM_SCRIPTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Called before a script's call goes out. For a spawned run (its guard while it runs, whatever the steps said at
/// spawn): nothing goes out once it was cancelled; nothing acts on a page; a data request only reads (GET, HEAD, a
/// GraphQL query); no navigation or data request leaves the run's site or reaches a known side-effect address; the rest
/// wait their origin's turn.
pub(super) fn pace(method: &str, params: &Value) -> Rpc<()> {
    let Some(b) = SERVING.with(|s| s.borrow().clone()) else {
        return Ok(());
    };
    let cancelled = || b.cancelled.load(Ordering::SeqCst);
    let stopped = || RpcError::new(ErrorKind::InvalidRequest, "the run was cancelled");
    let refused = |why: String| Err(RpcError::new(ErrorKind::Forbidden, super::masked(&why)));
    if cancelled() {
        return Err(stopped());
    }
    if method.starts_with("act.") {
        return refused(format!(
            "`{method}` acts on the page: a spawned run only reads"
        ));
    }
    if matches!(method, "net.send" | "net.fetch") {
        let verb = params
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("GET")
            .to_ascii_uppercase();
        let query = params
            .get("body")
            .and_then(Value::as_str)
            .and_then(pw_protocol::workflow::graphql_operation)
            == Some("query");
        if !(verb == "GET" || verb == "HEAD" || query) {
            return refused(format!(
                "a {verb} request may change something: a spawned run sends only GET, HEAD or a GraphQL query"
            ));
        }
    }
    let paced = matches!(
        method,
        "page.open" | "page.navigate" | "net.send" | "net.fetch"
    );
    let Some(url) = params.get("url").and_then(Value::as_str).filter(|_| paced) else {
        return Ok(());
    };
    if let Some(w) = side_effect_word(url) {
        return refused(format!(
            "{url} has `{w}`, which usually changes something: a spawned run doesn't go there"
        ));
    }
    let (site, interval) = {
        let rec = b.rec();
        (rec.site.clone(), rec.interval_ms)
    };
    if let Some(site) = site
        && pw_core::site_notes::site_of(url).as_deref() != Some(site.as_str())
    {
        return Err(RpcError::new(
            ErrorKind::Forbidden,
            super::masked(&format!(
                "{url} is off the run's site ({site}): a spawned run stays on one site"
            )),
        ));
    }
    if !wait_turn(
        &origin_of(url),
        Duration::from_millis(interval),
        limits().burst,
        &cancelled,
    ) {
        return Err(stopped());
    }
    Ok(())
}

/// Called before a script's call goes out: a spawned run's tabs are opened light (`page.open` `light`). They are read
/// for their text, so images, fonts and media would only make each item wait for them, and ask the site for more.
pub(super) fn lighten(method: &str, params: &mut Value) {
    if method == "page.open"
        && SERVING.with(|s| s.borrow().is_some())
        && let Some(o) = params.as_object_mut()
    {
        o.insert("light".into(), Value::Bool(true));
    }
}

/// Called after a script's call answered: a tab a spawned run's item opened is noted, to close when the item ends.
pub(super) fn opened(method: &str, result: &Rpc<Value>) {
    if method != "page.open" || SERVING.with(|s| s.borrow().is_none()) {
        return;
    }
    if let Ok(v) = result
        && let Some(page) = v.get("page").and_then(Value::as_str)
    {
        ITEM_PAGES.with(|p| p.borrow_mut().push(PageId(page.to_string())));
    }
}

/// Called when a script worker starts: a spawned run's are listed, so `workflow.cancel` can stop them.
pub(super) fn script_started(id: &str) {
    SERVING.with(|s| {
        if let Some(b) = s.borrow().as_ref() {
            b.scripts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(id.to_string());
            ITEM_SCRIPTS.with(|m| m.borrow_mut().push(id.to_string()));
        }
    });
}

// ── Spawning ────────────────────────────────────────────────────────────────────────────────────────────────────

/// Path segments (and `action=` values) that change something when asked for: a run that would reach one is refused.
/// Wider than the hold's own list (`pw_protocol::sends::address_acts`, asked too): a run meant only to read also
/// leaves likes, follows and votes alone.
/// A heuristic: a GET can change state anyway, so a spawned run is "meant to read", never called
/// side-effect-free.
const SIDE_EFFECT_WORDS: &[&str] = &[
    "logout",
    "log-out",
    "signout",
    "sign-out",
    "delete",
    "remove",
    "destroy",
    "unsubscribe",
    "add-to-cart",
    "addtocart",
    "checkout",
    "like",
    "unlike",
    "favorite",
    "favourite",
    "follow",
    "unfollow",
    "vote",
    "upvote",
    "downvote",
    "retweet",
    "repost",
];

/// A known side-effect address in `url`, if any.
fn side_effect_word(url: &str) -> Option<&'static str> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let path = path.split_once('/').map_or("", |(_, p)| p);
    let mut words: Vec<String> = path.split('/').map(str::to_ascii_lowercase).collect();
    words.extend(
        query
            .split('&')
            .filter_map(|kv| kv.split_once('='))
            .filter(|(k, _)| k.eq_ignore_ascii_case("action"))
            .map(|(_, v)| v.to_ascii_lowercase()),
    );
    SIDE_EFFECT_WORDS
        .iter()
        .copied()
        .find(|w| words.iter().any(|seg| seg == w))
        // And whatever the hold on sends calls an address that acts (`?do=trash`, `/revoke`).
        .or_else(|| pw_protocol::sends::address_acts(url))
}

/// `{name}` replaced by the item's parameters (other references stay: they are known only while it runs).
fn fill(template: &str, params: &BTreeMap<String, Value>) -> String {
    let mut out = template.to_string();
    for (k, v) in params {
        let text = match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        };
        out = out.replace(&format!("{{{k}}}"), &text);
    }
    out
}

/// The addresses a step reaches, as templates.
fn step_urls(step: &Step) -> Vec<&str> {
    match step {
        Step::Open { url } | Step::Navigate { url } => vec![url],
        Step::Read { url: Some(url), .. } => vec![url],
        Step::Data(d) => vec![&d.url],
        _ => vec![],
    }
}

/// Why one step of `spec` (the run's own, or a sub-workflow's: `of`) doesn't only read, filled with each of
/// `items`' parameters (a sub-workflow's are known only while it runs: its templates are checked as they are).
fn not_read_only(
    spec: &WorkflowSpec,
    of: Option<&str>,
    items: &[&BTreeMap<String, Value>],
) -> Option<String> {
    let none = BTreeMap::new();
    let items: Vec<&BTreeMap<String, Value>> = if of.is_some() || items.is_empty() {
        vec![&none]
    } else {
        items.to_vec()
    };
    let at = |i: usize| match of {
        Some(name) => format!("workflow `{name}` step {}", i + 1),
        None => format!("step {}", i + 1),
    };
    for (i, step) in spec.steps.iter().enumerate() {
        match step {
            Step::Act { .. } => {
                return Some(format!(
                    "{}: `act` changes the page; a spawned run only reads (v1). Do those items by hand, or run the \
                     saved workflow with `workflow.run`",
                    at(i)
                ));
            }
            Step::Input { .. } => {
                return Some(format!(
                    "{}: `input` asks the caller; a spawned run doesn't stop for each item",
                    at(i)
                ));
            }
            Step::Data(d) => {
                let method = d.method.as_deref().unwrap_or("GET").to_ascii_uppercase();
                let query = d
                    .body
                    .as_deref()
                    .and_then(pw_protocol::workflow::graphql_operation)
                    == Some("query");
                if !(method == "GET" || method == "HEAD" || (d.read && query)) {
                    return Some(format!(
                        "{}: a `data` step with {method} may change something; a spawned run sends only GET, HEAD or \
                         a GraphQL query",
                        at(i)
                    ));
                }
            }
            _ => {}
        }
        for url in step_urls(step) {
            for p in &items {
                if let Some(w) = side_effect_word(&fill(url, p)) {
                    return Some(format!(
                        "{}: its address has `{w}`, which usually changes something: refused",
                        at(i)
                    ));
                }
            }
        }
    }
    None
}

/// Every address the steps build from the items' parameters alone is on one site: the run stays on it.
fn one_site(
    spec: &WorkflowSpec,
    items: &[&BTreeMap<String, Value>],
) -> Result<Option<String>, String> {
    let mut site: Option<String> = None;
    for step in &spec.steps {
        for url in step_urls(step) {
            for p in items {
                let url = fill(url, p);
                if url.contains('{') {
                    continue;
                }
                let Some(here) = pw_core::site_notes::site_of(&url) else {
                    return Err(format!("an item's address isn't on a web site: {url}"));
                };
                match &site {
                    None => site = Some(here),
                    Some(s) if *s != here => {
                        return Err(format!(
                            "the items reach more than one site ({s}, {here}): a spawned run stays on one; spawn one \
                             per site"
                        ));
                    }
                    _ => {}
                }
            }
        }
    }
    Ok(site)
}

fn params_match(spec: &WorkflowSpec, p: &BTreeMap<String, Value>) -> Result<(), String> {
    let missing: Vec<&String> = spec.params.iter().filter(|n| !p.contains_key(*n)).collect();
    if !missing.is_empty() {
        return Err(format!("an item lacks parameters {missing:?}"));
    }
    let unknown: Vec<&String> = p.keys().filter(|k| !spec.params.contains(k)).collect();
    if !unknown.is_empty() {
        return Err(format!(
            "the workflow has no parameter {unknown:?}; its parameters: {:?}",
            spec.params
        ));
    }
    Ok(())
}

fn random_id() -> Rpc<String> {
    let mut id = [0u8; 8];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut id)
        .map_err(|_| RpcError::new(ErrorKind::EngineCrashed, "no random numbers"))?;
    Ok(id.iter().map(|b| format!("{b:02x}")).collect())
}

/// `workflow.spawn`.
pub(super) fn spawn(agent: &AgentId, p: SpawnParams) -> Rpc<m::WorkflowSpawnResult> {
    let bad = |m: String| RpcError::new(ErrorKind::InvalidRequest, m);
    let (spec, version, draft) = match (p.spec, &p.name) {
        (Some(spec), None) => {
            // As `workflow.save` would take it: it is kept on disk with the run.
            super::check_spec(agent, &spec)?;
            (spec, 0, true)
        }
        (None, Some(name)) => {
            let w =
                crate::workflows::in_use(&agent.0, name).ok_or_else(|| super::no_workflow(name))?;
            // Proven: one of its runs went to the end. Until then it is checked as a draft.
            let proven = w.runs > w.divergences;
            (w.spec, w.version, !proven)
        }
        _ => {
            return Err(bad(
                "pass either `spec` (a draft) or `name` (a saved workflow)".into(),
            ));
        }
    };
    if p.items.is_empty() {
        return Err(bad("no items to run".into()));
    }
    if p.items.len() > MAX_ITEMS || p.done.len() > MAX_DONE {
        return Err(bad(format!(
            "at most {MAX_ITEMS} items and {MAX_DONE} done ones in one run"
        )));
    }
    let all: Vec<&BTreeMap<String, Value>> = p
        .done
        .iter()
        .map(|d| &d.params)
        .chain(p.items.iter())
        .collect();
    for item in &all {
        params_match(&spec, item).map_err(bad)?;
    }
    let subs = super::sub_workflows(agent, &spec)?;
    let refused = not_read_only(&spec, None, &all).or_else(|| {
        subs.iter()
            .find_map(|(name, sub)| not_read_only(sub, Some(name), &[]))
    });
    if let Some(why) = refused {
        return Err(RpcError::new(ErrorKind::Forbidden, why));
    }
    if draft && p.done.len() < NEED_DONE {
        return Err(bad(format!(
            "a draft (or a saved workflow that never ran to the end) needs the {NEED_DONE} items you did by hand, \
             with what you got (`done`): they run again first, and what you got must be in their results, before the \
             rest start"
        )));
    }
    if let Some(source) = &spec.expect {
        expectations(source, None).map_err(|e| bad(format!("expect doesn't compile: {e}")))?;
    }
    let site = one_site(&spec, &all).map_err(bad)?;
    let Limits {
        tabs: max_tabs,
        interval_ms: min_interval,
        ..
    } = limits();
    let tabs = p.tabs.unwrap_or(max_tabs).clamp(1, max_tabs);
    let interval_ms = p
        .interval_ms
        .unwrap_or(min_interval)
        .clamp(min_interval, MAX_INTERVAL_MS.max(min_interval));
    let run = random_id()?;
    let mut items: Vec<Item> = p
        .done
        .into_iter()
        .map(|d| Item::new(d.params, Some(d.result)))
        .collect();
    items.extend(p.items.into_iter().map(|params| Item::new(params, None)));
    let count = items.len();
    let b = Batch::new(Record {
        run: run.clone(),
        agent: agent.0.clone(),
        spec,
        version,
        items,
        state: BatchState::Running,
        tabs,
        interval_ms,
        site,
        subs,
        created_ms: now_ms(),
        seq: 0,
    });
    BATCHES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(run.clone(), b.clone());
    save();
    start(agent, &b);
    Ok(m::WorkflowSpawnResult { run, items: count })
}

/// Starts the run's worker threads (one per tab it may use).
fn start(agent: &AgentId, b: &Arc<Batch>) {
    let tabs = b.rec().tabs;
    for _ in 0..tabs {
        let (agent, b) = (agent.clone(), b.clone());
        let _ = std::thread::Builder::new()
            .name("pw-workflow-batch".into())
            .spawn(move || work(&agent, &b));
    }
}

/// The next item a worker may take, in order. First the agent's own items, which may run together (each is the same
/// check: its result against the agent's). Then, once they all held, one item nobody has done, alone. Only after it
/// the rest, together. `None` when there is nothing it may take now.
fn take(rec: &mut Record) -> Option<usize> {
    if rec.state != BatchState::Running {
        return None;
    }
    let gate = rec.gate();
    let own = gate - 1;
    let next = rec
        .items
        .iter()
        .position(|i| i.state == BatchState::Queued)?;
    let done = |n: usize| {
        rec.items
            .iter()
            .take(n)
            .all(|i| i.state == BatchState::Done)
    };
    let running = rec.items.iter().any(|i| i.state == BatchState::Running);
    let may = if next < own {
        // One of the agent's own: alongside the others of its own.
        true
    } else if next < gate {
        // The first unseen item: after the agent's own held, alone.
        done(own) && !running
    } else {
        done(gate)
    };
    if !may {
        return None;
    }
    rec.items[next].state = BatchState::Running;
    rec.touch(next);
    Some(next)
}

/// At most `QUOTE_CHARS` of a value, for a reason.
fn quote(v: &Value) -> String {
    let text = v.to_string();
    match text.char_indices().nth(QUOTE_CHARS) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text,
    }
}

/// Text as compared: runs of whitespace as one space, trimmed.
fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where `part` is in `hay` at or after `from`, as whole words (no letter or digit right before or after it): the
/// byte offset just past it.
fn find_words(hay: &str, part: &str, from: usize) -> Option<usize> {
    let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    hay.get(from..)?.match_indices(part).find_map(|(i, _)| {
        let start = from + i;
        let end = start + part.len();
        (!word(hay[..start].chars().next_back()) && !word(hay[end..].chars().next())).then_some(end)
    })
}

/// What the agent got for an item it did by hand isn't all in the run's result: the first value missing (dotted path),
/// or `None` when every value it gave is there. "There" means: an object's every key, with what it holds; a list's
/// entries, in order; a text inside the run's text (whitespace aside), or, when the agent joined several values with
/// `|`, a tab or a line break, each of them in the run's text as whole words and in order (the run may keep the
/// page's table layout and labels between them); a value given as text where the run has a number. Extra fields and
/// text in the run's result are fine: the agent rarely copies all of a page.
fn not_covered(path: &str, want: &Value, got: &Value) -> Option<String> {
    let name = |p: &str| {
        if p.is_empty() {
            "the result".to_string()
        } else {
            format!("`{p}`")
        }
    };
    let join = |k: &str| {
        if path.is_empty() {
            k.to_string()
        } else {
            format!("{path}.{k}")
        }
    };
    match (want, got) {
        (Value::Object(a), Value::Object(b)) => a.iter().find_map(|(k, v)| match b.get(k) {
            None => Some(format!("`{}` is missing", join(k))),
            Some(w) => not_covered(&join(k), v, w),
        }),
        (Value::Array(a), Value::Array(b)) if a.len() > b.len() => Some(format!(
            "{} has {} entries, fewer than your {}",
            name(path),
            b.len(),
            a.len()
        )),
        (Value::Array(a), Value::Array(b)) => a
            .iter()
            .zip(b)
            .enumerate()
            .find_map(|(i, (x, y))| not_covered(&format!("{path}[{i}]"), x, y)),
        // What the agent read out of a page, against the page's text the run read.
        (Value::Object(_) | Value::Array(_), Value::String(_)) => {
            let mut leaves = vec![];
            fn collect<'a>(v: &'a Value, out: &mut Vec<&'a Value>) {
                match v {
                    Value::Object(o) => o.values().for_each(|x| collect(x, out)),
                    Value::Array(a) => a.iter().for_each(|x| collect(x, out)),
                    other => out.push(other),
                }
            }
            collect(want, &mut leaves);
            leaves.into_iter().find_map(|l| not_covered(path, l, got))
        }
        (Value::String(a), Value::String(b)) => {
            let whole = squeeze(a);
            let hay = squeeze(b);
            if whole.is_empty() || hay.contains(&whole) {
                return None;
            }
            // Values the agent joined with a separator no value holds ("SKU-1 | In stock: 4 units"), against a
            // run that kept the page's own layout (a Markdown table): each value, as whole words, in order.
            let parts: Vec<String> = a
                .split(['|', '\t', '\n'])
                .map(squeeze)
                .filter(|p| !p.is_empty() && !p.chars().all(|c| matches!(c, '-' | ':' | ' ')))
                .collect();
            let hay = squeeze(&b.replace('|', " "));
            let mut from = 0;
            for part in &parts {
                match find_words(&hay, part, from) {
                    Some(end) if parts.len() > 1 => from = end,
                    _ => {
                        let missing = if parts.len() > 1 { part.clone() } else { whole };
                        return Some(format!(
                            "{} doesn't have {}",
                            name(path),
                            quote(&Value::String(missing))
                        ));
                    }
                }
            }
            None
        }
        (Value::String(a), b @ (Value::Number(_) | Value::Bool(_))) => {
            // As text: a number written "13" is the number 13 (comparing with the Value would compare kinds).
            let shown = b.to_string();
            (squeeze(a) != shown)
                .then(|| format!("{} is {}, not {}", name(path), quote(b), quote(want)))
        }
        (a @ (Value::Number(_) | Value::Bool(_)), Value::String(b)) => (!squeeze(b)
            .contains(&a.to_string()))
        .then(|| format!("{} doesn't have {}", name(path), quote(a))),
        (Value::Null, _) => None,
        (a, b) => (a != b).then(|| format!("{} is {}, not {}", name(path), quote(b), quote(a))),
    }
}

/// A worker: takes items until none is left for it, the run stops, or agent control is off.
fn work(agent: &AgentId, b: &Arc<Batch>) {
    SERVING.with(|s| *s.borrow_mut() = Some(b.clone()));
    let max_tabs = limits().tabs;
    loop {
        if b.cancelled.load(Ordering::SeqCst) {
            break;
        }
        {
            let mut rec = b.rec();
            if !super::is_enabled() && rec.state == BatchState::Running {
                // Agent control turned off: the run pauses, and goes on with `workflow.resume`.
                rec.become_(agent, BatchState::Paused);
                drop(rec);
                save();
                b.changed.notify_all();
                break;
            }
            if rec.state != BatchState::Running
                || !rec.items.iter().any(|i| i.state == BatchState::Queued)
            {
                break;
            }
        }
        // The agent's tabs for spawned runs, shared by its runs.
        let Some(slot) = Slot::take(&agent.0, max_tabs) else {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        };
        let picked = {
            let mut rec = b.rec();
            match take(&mut rec) {
                Some(i) => Some((
                    i,
                    rec.spec.clone(),
                    rec.version,
                    rec.items[i].params.clone(),
                    // The checking items (the agent's own, the first unseen) also cross-check data steps.
                    i < rec.gate(),
                    rec.subs.clone(),
                )),
                None => {
                    // Another worker is checking an item first: wait for it.
                    drop(slot);
                    let _ = b
                        .changed
                        .wait_timeout(rec, Duration::from_millis(300))
                        .unwrap_or_else(|e| e.into_inner());
                    continue;
                }
            }
        };
        let Some((index, spec, version, params, check, subs)) = picked else {
            break;
        };
        save();
        b.changed.notify_all();
        ITEM_PAGES.with(|p| p.borrow_mut().clear());
        let outcome = run_item(agent, &spec, version, params, check, &subs);
        // Its worker ended: nothing left of it for `workflow.cancel` to stop.
        let mine = ITEM_SCRIPTS.with(|s| std::mem::take(&mut *s.borrow_mut()));
        b.scripts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|id| !mine.contains(id));
        let pages = ITEM_PAGES.with(|p| std::mem::take(&mut *p.borrow_mut()));
        // Judged before the run's record is locked: an expectation runs in a worker of its own (up to 1 s).
        let verdict = match &outcome {
            Ok(RunOutcome::Done { result, trace, .. }) => judge(b, index, result, trace),
            _ => Verdict::Good,
        };
        let stop = matches!(verdict, Verdict::Cancel(_));
        finish(agent, b, index, outcome, pages, verdict);
        if stop {
            stop_run(agent, b);
        }
        drop(slot);
    }
    SERVING.with(|s| *s.borrow_mut() = None);
    settle(agent, b);
}

fn run_item(
    agent: &AgentId,
    spec: &WorkflowSpec,
    version: u32,
    params: BTreeMap<String, Value>,
    check: bool,
    subs: &BTreeMap<String, WorkflowSpec>,
) -> Rpc<RunOutcome> {
    let state = RunState {
        version,
        run: random_id()?,
        step: 0,
        vars: params,
        page: None,
        origin: None,
        side_effects: vec![],
    };
    Exec.run_spec(
        agent,
        spec,
        version,
        state,
        None,
        false,
        check,
        ITEM_TIMEOUT_MS,
        Some(subs),
    )
}

/// What the browser makes of an item that ended `done`.
#[derive(Debug, PartialEq)]
enum Verdict {
    Good,
    /// The floor, or the agent's own result, didn't hold.
    Diverged(String),
    /// The agent's expectations: hand the item back, wait for the caller, stop the run.
    Skip(String),
    Pause(String),
    Cancel(String),
}

/// Whether a value is empty: nothing, blank text, an empty list or object.
fn empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(a) => a.is_empty(),
        Value::Object(o) => o.is_empty(),
        _ => false,
    }
}

/// The floor that always runs, whatever the agent wrote: the result isn't empty, and has every field the run's first
/// result had (the agent's own, else the first item done), each not empty.
fn floor(template: Option<&Value>, got: &Value) -> Option<String> {
    if empty(got) {
        return Some("the result is empty".into());
    }
    if let (Some(Value::Object(t)), Value::Object(g)) = (template, got) {
        return t
            .keys()
            .find(|k| g.get(*k).is_none_or(empty))
            .map(|k| format!("`{k}` is empty or missing"));
    }
    None
}

/// The floor, the agent's own result, then the agent's expectations. On a checking item (the agent's own, the first
/// unseen) anything but good diverges: the workflow itself is wrong, and the run doesn't resume.
fn judge(b: &Arc<Batch>, index: usize, result: &Value, trace: &[Value]) -> Verdict {
    let (own, template, expect, params, checking) = {
        let rec = b.rec();
        let template = rec.items.iter().find_map(|i| i.own.clone()).or_else(|| {
            rec.items
                .iter()
                .find(|i| i.state == BatchState::Done)
                .and_then(|i| i.result.clone())
        });
        (
            rec.items[index].own.clone(),
            template,
            rec.spec.expect.clone(),
            rec.items[index].params.clone(),
            index < rec.gate(),
        )
    };
    if let Some(why) = floor(template.as_ref(), result) {
        return Verdict::Diverged(format!("the result fails the browser's check: {why}"));
    }
    if let Some(diff) = own.as_ref().and_then(|own| not_covered("", own, result)) {
        return Verdict::Diverged(format!(
            "run again, this item you did by hand doesn't give what you got: {diff}"
        ));
    }
    let Some(source) = expect else {
        return Verdict::Good;
    };
    let res = json!({ "result": result, "params": params, "steps": trace });
    let verdict = match expectations(&source, Some(&res)) {
        Err(e) => Verdict::Pause(format!("an expectation threw: {e}")),
        Ok(None) => Verdict::Good,
        Ok(Some((action, why))) => {
            let why = format!("an expectation failed: {why}");
            match action.as_str() {
                "skip" => Verdict::Skip(why),
                "cancel" => Verdict::Cancel(why),
                _ => Verdict::Pause(why),
            }
        }
    };
    match verdict {
        Verdict::Skip(w) | Verdict::Pause(w) | Verdict::Cancel(w) if checking => {
            Verdict::Diverged(w)
        }
        v => v,
    }
}

/// The program around an agent's expectations: `res` frozen, `expect` notes the first failure. The source is compiled
/// as a function body (never spliced into the program). Without `res`: only compiled.
const EXPECT_PROGRAM: &str = r#"
const AsyncFunction = (async () => {}).constructor;
const check = new AsyncFunction('res', 'expect', args.source);
if (args.res === undefined) return 'null';
const freeze = (v) => {
  if (v && typeof v === 'object') { Object.values(v).forEach(freeze); Object.freeze(v); }
  return v;
};
const res = freeze(args.res);
delete globalThis.args;
let n = 0;
let failed = null;
const expect = (ok, action, why) => {
  n += 1;
  if (!ok && failed === null) {
    failed = { action: String(action || 'pause'), why: why === undefined ? `expect #${n}` : String(why) };
  }
};
await check(res, expect);
return JSON.stringify(failed);
"#;

/// Runs the agent's expectations on `res` in a bare script worker: the language and `res`, no browser, no requests,
/// 1 s. The first failure's action and why; an error (a throw, the time running out) as text. Without `res`: only
/// whether the source compiles.
fn expectations(source: &str, res: Option<&Value>) -> Result<Option<(String, String)>, String> {
    use pw_script::{FromWorker, ToWorker};
    use std::io::{BufRead as _, Write as _};
    let worker = std::env::current_exe()
        .ok()
        .and_then(|e| Some(e.parent()?.join(pw_script::WORKER)))
        .filter(|w| w.exists())
        .ok_or("the script worker isn't installed")?;
    let mut child = std::process::Command::new(worker)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("starting the script worker: {e}"))?;
    let mut args = json!({ "source": source });
    if let Some(res) = res {
        args["res"] = res.clone();
    }
    let start = ToWorker::Start {
        source: EXPECT_PROGRAM.into(),
        args,
        timeout_ms: 1_000,
        memory_mb: 32,
        bare: true,
    };
    let mut stdin = child.stdin.take().ok_or("no worker input")?;
    let _ = writeln!(
        stdin,
        "{}",
        serde_json::to_string(&start).unwrap_or_default()
    );
    let pid = child.id();
    let done = Arc::new(AtomicBool::new(false));
    {
        let done = done.clone();
        std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_millis(2_500);
            while !done.load(Ordering::Relaxed) && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(20));
            }
            if !done.load(Ordering::Relaxed) {
                unsafe { libc::kill(pid as i32, libc::SIGKILL) };
            }
        });
    }
    let stdout = child.stdout.take().ok_or("no worker output")?;
    let mut outcome = Err("the expectations' worker stopped".to_string());
    for line in std::io::BufReader::new(stdout).lines() {
        let Ok(line) = line else { break };
        match serde_json::from_str::<FromWorker>(&line) {
            Ok(FromWorker::Done { result }) => {
                outcome = Ok(result.get("action").and_then(Value::as_str).map(|a| {
                    let why = result
                        .get("why")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    (a.to_string(), super::masked(why))
                }));
                break;
            }
            Ok(FromWorker::Failed { message, .. }) => {
                outcome = Err(super::masked(&message));
                break;
            }
            // A bare worker has no way to call: anything else is ignored.
            _ => {}
        }
    }
    done.store(true, Ordering::Relaxed);
    let _ = child.kill();
    let _ = child.wait();
    outcome
}

/// An item ended: its result, and what it means for the run. The tabs it opened close, but a diverged item's own.
fn finish(
    agent: &AgentId,
    b: &Arc<Batch>,
    index: usize,
    outcome: Rpc<RunOutcome>,
    mut pages: Vec<PageId>,
    verdict: Verdict,
) {
    let kept = {
        let mut rec = b.rec();
        let cancelled = b.cancelled.load(Ordering::SeqCst);
        let item = &mut rec.items[index];
        match outcome {
            _ if cancelled => {
                item.state = BatchState::Cancelled;
            }
            Ok(RunOutcome::Done { result, page, .. }) => {
                pages.extend(page.clone());
                item.result = Some(result);
                let (state, reason) = match verdict {
                    Verdict::Good => (BatchState::Done, None),
                    Verdict::Diverged(w) => {
                        // Its tab stays, for a look.
                        item.page = page;
                        (BatchState::Diverged, Some(w))
                    }
                    Verdict::Skip(w) => (BatchState::Skipped, Some(w)),
                    Verdict::Pause(w) => (BatchState::NeedsInput, Some(w)),
                    Verdict::Cancel(w) => (BatchState::Cancelled, Some(w)),
                };
                item.state = state;
                item.reason = reason.map(|w| super::masked(&w));
            }
            Ok(RunOutcome::Diverged {
                step,
                reason,
                state,
                ..
            }) => {
                item.state = BatchState::Diverged;
                item.reason = Some(super::masked(&format!("step {}: {reason}", step + 1)));
                item.page = state.page;
            }
            Ok(RunOutcome::NeedsInput { step, question, .. }) => {
                item.state = BatchState::NeedsInput;
                item.reason = Some(format!("step {}: {question}", step + 1));
            }
            Ok(RunOutcome::UnknownOutcome { what, .. }) => {
                item.state = BatchState::Failed;
                item.reason = Some(format!("a step's outcome isn't known: {what}"));
            }
            Err(e) => {
                item.state = BatchState::Failed;
                item.reason = Some(super::masked(&e.message));
            }
        }
        let (state, kept) = (item.state, item.page.clone());
        rec.touch(index);
        // One item that diverged or failed stops new ones (the finished stay); one that asks pauses the run. So does
        // one ending while the run is paused: resuming then goes on from there.
        let next = match state {
            BatchState::Diverged | BatchState::Failed | BatchState::NeedsInput => Some(state),
            _ => None,
        };
        if let Some(s) = next
            && matches!(rec.state, BatchState::Running | BatchState::Paused)
        {
            rec.become_(agent, s);
        }
        kept
    };
    save();
    b.changed.notify_all();
    pages.sort_by(|a, b| a.0.cmp(&b.0));
    pages.dedup();
    for page in pages.into_iter().filter(|p| Some(p) != kept.as_ref()) {
        let _ = Exec.execute(agent, m::PageClose::NAME, json!({ "page": page }), None);
    }
}

/// After a worker stopped: once no item is queued or running, a running run ends, done when every item is done or
/// handed back.
fn settle(agent: &AgentId, b: &Arc<Batch>) {
    let mut rec = b.rec();
    let left = rec
        .items
        .iter()
        .any(|i| matches!(i.state, BatchState::Queued | BatchState::Running));
    if left || rec.state != BatchState::Running {
        return;
    }
    let has = |s: BatchState| rec.items.iter().any(|i| i.state == s);
    let end = if has(BatchState::Failed) {
        BatchState::Failed
    } else if has(BatchState::Diverged) {
        BatchState::Diverged
    } else if has(BatchState::NeedsInput) {
        BatchState::NeedsInput
    } else {
        BatchState::Done
    };
    rec.become_(agent, end);
    drop(rec);
    save();
    b.changed.notify_all();
}

/// The four transitions that need the agent: an event for SDK clients (MCP adds a line to the agent's next answer).
fn publish(agent: &AgentId, rec: &Record) {
    let kind = match rec.state {
        BatchState::Done => "workflow.done",
        BatchState::Diverged => "workflow.diverged",
        BatchState::Failed => "workflow.failed",
        BatchState::NeedsInput => "workflow.needs_input",
        _ => return,
    };
    let data = json!({
        "run": rec.run,
        "workflow": rec.spec.name,
        "done": rec.done(),
        "total": rec.items.len(),
    });
    crate::events::publish_run(&agent.0, kind, data);
}

// ── Status, cancel, resume ──────────────────────────────────────────────────────────────────────────────────────

/// `workflow.status`: with `wait_ms`, waits (up to 60 s) for the run to stop running: done, diverged, failed, needs
/// input, paused or cancelled. Items as they change don't end the wait: the point is few calls.
pub(super) fn status(agent: &AgentId, p: m::WorkflowStatusParams) -> Rpc<BatchStatus> {
    let b = batch(agent, &p.run)?;
    let deadline = Instant::now() + Duration::from_millis(p.wait_ms.unwrap_or(0).min(MAX_WAIT_MS));
    let mut rec = b.rec();
    while rec.running() && Instant::now() < deadline {
        let left = deadline.saturating_duration_since(Instant::now());
        rec = b
            .changed
            .wait_timeout(rec, left.min(Duration::from_millis(500)))
            .unwrap_or_else(|e| e.into_inner())
            .0;
    }
    Ok(rec.status(p.cursor))
}

/// `workflow.cancel`: no new items; the running ones stop and their tabs close; the finished stay.
pub(super) fn cancel(agent: &AgentId, p: m::WorkflowRunRef) -> Rpc<BatchStatus> {
    let b = batch(agent, &p.run)?;
    Ok(stop_run(agent, &b))
}

/// Stops a run: `workflow.cancel`, or an expectation that said `cancel`.
fn stop_run(agent: &AgentId, b: &Arc<Batch>) -> BatchStatus {
    b.cancelled.store(true, Ordering::SeqCst);
    let scripts = std::mem::take(&mut *b.scripts.lock().unwrap_or_else(|e| e.into_inner()));
    for id in scripts {
        super::kill_script(&id);
    }
    let pages: Vec<PageId> = {
        let mut rec = b.rec();
        if rec.state != BatchState::Done {
            rec.state = BatchState::Cancelled;
        }
        let mut pages = Vec::new();
        for i in 0..rec.items.len() {
            if matches!(rec.items[i].state, BatchState::Queued | BatchState::Running) {
                rec.items[i].state = BatchState::Cancelled;
                rec.touch(i);
            }
            if let Some(p) = rec.items[i].page.take() {
                pages.push(p);
            }
        }
        rec.seq += 1;
        pages
    };
    for page in pages {
        let _ = Exec.execute(agent, m::PageClose::NAME, json!({ "page": page }), None);
    }
    save();
    b.changed.notify_all();
    b.rec().status(None)
}

/// `workflow.resume`: goes on with a run that paused, waits for input, was interrupted, or stopped at an item that
/// diverged or failed. Items that asked run again; one that diverged or failed is handed back to the agent
/// (`skipped`): it does that one by hand. A run whose own checking items (the agent's, and the first unseen one)
/// didn't hold doesn't go on: its workflow is wrong.
pub(super) fn resume(agent: &AgentId, p: m::WorkflowRunRef) -> Rpc<BatchStatus> {
    let b = batch(agent, &p.run)?;
    {
        let mut rec = b.rec();
        if !matches!(
            rec.state,
            BatchState::Paused
                | BatchState::NeedsInput
                | BatchState::Interrupted
                | BatchState::Diverged
                | BatchState::Failed
        ) {
            return Err(RpcError::new(
                ErrorKind::InvalidRequest,
                format!(
                    "this run is {}: it doesn't go on",
                    serde_json::to_value(rec.state)
                        .ok()
                        .and_then(|v| v.as_str().map(str::to_string))
                        .unwrap_or_default()
                ),
            ));
        }
        let gate = rec.gate();
        if let Some((n, i)) = rec
            .items
            .iter()
            .enumerate()
            .take(gate)
            .find(|(_, i)| matches!(i.state, BatchState::Diverged | BatchState::Failed))
        {
            return Err(RpcError::new(
                ErrorKind::InvalidRequest,
                format!(
                    "item {} checks the workflow before the rest, and it didn't hold ({}): fix the workflow and spawn \
                     again",
                    n + 1,
                    i.reason.as_deref().unwrap_or("no reason")
                ),
            ));
        }
        // After the checks above: why it can't go on at all comes before "not yet".
        if rec.items.iter().any(|i| i.state == BatchState::Running) {
            return Err(RpcError::new(
                ErrorKind::InvalidRequest,
                "an item of this run is still running: ask again when it ended",
            ));
        }
        for i in 0..rec.items.len() {
            let next = match rec.items[i].state {
                BatchState::NeedsInput => Some(BatchState::Queued),
                BatchState::Diverged | BatchState::Failed => Some(BatchState::Skipped),
                _ => None,
            };
            if let Some(s) = next {
                rec.items[i].state = s;
                if s == BatchState::Queued {
                    rec.items[i].reason = None;
                }
                rec.touch(i);
            }
        }
        rec.state = BatchState::Running;
        rec.seq += 1;
    }
    b.cancelled.store(false, Ordering::SeqCst);
    save();
    start(agent, &b);
    b.changed.notify_all();
    Ok(b.rec().status(None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_effect_addresses_are_found_by_segment() {
        assert_eq!(
            side_effect_word("https://a.test/wfpp/like?id=3"),
            Some("like")
        );
        assert_eq!(
            side_effect_word("https://a.test/api?action=delete&id=1"),
            Some("delete")
        );
        assert_eq!(
            side_effect_word("https://a.test/posts/123"),
            None,
            "reading posts"
        );
        assert_eq!(side_effect_word("https://a.test/orders"), None);
        assert_eq!(
            side_effect_word("https://a.test/keys?do=revoke&id=4"),
            Some("revoke")
        );
        assert_eq!(
            side_effect_word("https://a.test/likes"),
            None,
            "a list of likes reads"
        );
        assert_eq!(
            side_effect_word("https://a.test/report/2025"),
            None,
            "a report is read"
        );
    }

    #[test]
    fn the_floor_wants_a_result_with_the_first_ones_fields() {
        assert!(floor(None, &json!("")).is_some());
        assert!(floor(None, &json!("  ")).is_some());
        assert!(floor(None, &json!({})).is_some());
        assert_eq!(floor(None, &json!("Item 1")), None);
        let first = json!({"name": "Item 1", "price": "$13.00"});
        assert_eq!(
            floor(
                Some(&first),
                &json!({"name": "Item 7", "price": "$31.00", "x": 1})
            ),
            None
        );
        assert_eq!(
            floor(Some(&first), &json!({"name": "Item 7", "price": ""})),
            Some("`price` is empty or missing".into())
        );
        assert!(floor(Some(&first), &json!({"name": "Item 7"})).is_some());
        assert_eq!(
            floor(Some(&json!("text")), &json!({"a": 1})),
            None,
            "only fields of an object"
        );
    }

    #[test]
    fn a_refusal_slows_its_origin_down() {
        let origin = "https://refuses.test";
        let go = || wait_turn(origin, Duration::from_millis(20), 3, &|| false);
        // The burst, at once.
        let start = Instant::now();
        assert!(go() && go() && go());
        assert!(
            start.elapsed() < Duration::from_millis(15),
            "{:?}",
            start.elapsed()
        );
        assert_eq!(slowed(origin), 1);
        // Refused: half the pace, no burst, and nothing before the wait it asked for.
        slow_down(origin, Some(0), start);
        assert_eq!(slowed(origin), 2);
        // A request that went out before that says nothing about the new pace.
        slow_down(origin, Some(0), start);
        assert_eq!(slowed(origin), 2);
        // One asked for since does.
        slow_down(origin, Some(0), Instant::now());
        assert_eq!(slowed(origin), 4);
        slow_down("https://once.test", Some(0), Instant::now());
        let go = || wait_turn("https://once.test", Duration::from_millis(20), 3, &|| false);
        let start = Instant::now();
        assert!(go() && go());
        let took = start.elapsed();
        assert!(
            took >= Duration::from_millis(70),
            "two turns at 40 ms each: {took:?}"
        );
        // Another origin isn't touched.
        assert_eq!(slowed("https://other.test"), 1);
        // A named wait is kept to (capped), and stops when asked to.
        slow_down("https://waits.test", Some(3600), Instant::now());
        let start = Instant::now();
        let stop_at = start + Duration::from_millis(60);
        assert!(!wait_turn(
            "https://waits.test",
            Duration::from_millis(1),
            1,
            &|| Instant::now() >= stop_at
        ));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn what_the_agent_got_must_be_in_the_result() {
        let a = json!({"name": "Item 1", "price": "$13.00"});
        assert_eq!(not_covered("", &a, &a), None);
        assert_eq!(
            not_covered(
                "",
                &a,
                &json!({"name": "Item 1", "price": "$13.00", "stock": "in stock"})
            ),
            None,
            "extra fields are fine"
        );
        assert_eq!(
            not_covered("", &a, &json!({"name": "Item 1"})),
            Some("`price` is missing".into())
        );
        assert_eq!(
            not_covered("", &a, &json!({"name": "Item 1", "price": "$14.00"})),
            Some("`price` doesn't have \"$13.00\"".into())
        );
        // What the agent read out of a page, against the text the run read.
        let page = json!("Item 1\n$13.00\nin stock\nBack");
        assert_eq!(
            not_covered("", &json!("Item 1 $13.00"), &page),
            None,
            "whitespace aside"
        );
        assert_eq!(not_covered("", &a, &page), None, "each value in the text");
        assert!(not_covered("", &json!({"price": "$16.00"}), &page).is_some());
        assert_eq!(not_covered("", &json!("13"), &json!(13)), None);
        assert_eq!(
            not_covered("", &json!(13), &json!("costs 13 a month")),
            None
        );
        assert_eq!(
            not_covered("", &json!([1, 2]), &json!([1])),
            Some("the result has 1 entries, fewer than your 2".into())
        );
        // Values the agent joined with `|`, against the run's Markdown table (seen in a shop run).
        let table = json!("MO-1000-A |\n| --- | --- |\n| Availability | In stock: 40 units |");
        assert_eq!(
            not_covered("", &json!("MO-1000-A | In stock: 40 units"), &table),
            None,
            "joined values, the page's layout between them"
        );
        assert_eq!(
            not_covered("", &json!("MO-1000-A\tIn stock: 40 units"), &table),
            None
        );
        assert_eq!(
            not_covered("", &json!("In stock: 40 units | MO-1000-A"), &table),
            Some("the result doesn't have \"MO-1000-A\"".into()),
            "in order"
        );
        assert_eq!(
            not_covered("", &json!("MO-1007-B | In stock: 40 units"), &table),
            Some("the result doesn't have \"MO-1007-B\"".into()),
            "another item's value"
        );
        assert_eq!(
            not_covered("", &json!("MO-1000-A | In stock: 4 units"), &table),
            Some("the result doesn't have \"In stock: 4 units\"".into())
        );
        assert_eq!(
            not_covered("", &json!("MO-1000-A | 4"), &table),
            Some("the result doesn't have \"4\"".into()),
            "whole words: 4 isn't in 40"
        );
        assert_eq!(
            not_covered("", &json!("MO-1000-A In stock: 40 units"), &table),
            Some("the result doesn't have \"MO-1000-A In stock: 40 units\"".into()),
            "one value: the whole of it"
        );
        let long = json!("x".repeat(500));
        let d = not_covered("", &long, &json!("y")).unwrap();
        assert!(d.chars().count() < 2 * QUOTE_CHARS, "{d}");
    }

    fn rec(own: usize, items: usize) -> Record {
        let spec: WorkflowSpec = serde_json::from_value(json!({
            "name": "t", "scope": {"origin": "a.test"}, "params": ["i"],
            "steps": [{"kind": "open", "url": "https://a.test/item/{i}"}, {"kind": "result", "value": "x"}]
        }))
        .unwrap();
        Record {
            run: "r".into(),
            agent: "a".into(),
            spec,
            version: 0,
            items: (0..own)
                .map(|_| Item::new(BTreeMap::new(), Some(json!(1))))
                .chain((0..items).map(|_| Item::new(BTreeMap::new(), None)))
                .collect(),
            state: BatchState::Running,
            tabs: 3,
            interval_ms: 300,
            site: None,
            subs: BTreeMap::new(),
            created_ms: 0,
            seq: 0,
        }
    }

    #[test]
    fn the_first_items_run_one_at_a_time_then_the_rest_together() {
        let mut r = rec(2, 4);
        assert_eq!(take(&mut r), Some(0));
        assert_eq!(take(&mut r), Some(1), "the agent's own items together");
        assert_eq!(take(&mut r), None, "nothing unseen while they are checked");
        r.items[0].state = BatchState::Done;
        assert_eq!(take(&mut r), None, "not before both held");
        r.items[1].state = BatchState::Done;
        assert_eq!(take(&mut r), Some(2), "one it never did");
        assert_eq!(take(&mut r), None, "alone");
        r.items[2].state = BatchState::Done;
        assert_eq!(take(&mut r), Some(3));
        assert_eq!(take(&mut r), Some(4), "now together");
        assert_eq!(take(&mut r), Some(5));
        assert_eq!(take(&mut r), None);
    }

    fn spec(steps: Value) -> WorkflowSpec {
        serde_json::from_value(
            json!({"name": "t", "scope": {"origin": "a.test"}, "params": ["i"], "steps": steps}),
        )
        .unwrap()
    }

    #[test]
    fn a_run_reads_only() {
        let p: BTreeMap<String, Value> = [("i".to_string(), json!(1))].into();
        let items = [&p];
        let open = |url: &str| spec(json!([{"kind": "open", "url": url}]));
        assert_eq!(
            not_read_only(&open("https://a.test/item/{i}"), None, &items),
            None
        );
        assert!(not_read_only(&open("https://a.test/like?id={i}"), None, &items).is_some());
        let read = spec(json!([{"kind": "read", "into": "x", "url": "https://a.test/{i}/delete"}]));
        assert!(
            not_read_only(&read, None, &items).is_some(),
            "a read step's address too"
        );
        let click = spec(json!([{"kind": "act", "action": "click", "target": "x"}]));
        assert!(
            not_read_only(&click, Some("sub"), &[])
                .unwrap()
                .starts_with("workflow `sub` step 1")
        );
    }

    #[test]
    fn every_address_is_on_one_site() {
        let p: BTreeMap<String, Value> = [("i".to_string(), json!(1))].into();
        let two = spec(json!([
            {"kind": "open", "url": "https://a.test/item/{i}"},
            {"kind": "navigate", "url": "https://b.test/item/{i}"}
        ]));
        assert!(one_site(&two, &[&p]).is_err());
        let later = spec(json!([
            {"kind": "open", "url": "https://a.test/item/{i}"},
            {"kind": "navigate", "url": "{next}"}
        ]));
        assert_eq!(
            one_site(&later, &[&p]),
            Ok(Some("a.test".into())),
            "known only while it runs"
        );
    }

    #[test]
    fn turns_are_kept_apart_once_the_burst_is_spent() {
        // No burst (1): every turn an interval after the one before, whatever the threads' wake-ups.
        let origin = "https://turns.test";
        let interval = Duration::from_millis(60);
        let started = Instant::now();
        let handles: Vec<_> = (0..3)
            .map(|_| {
                std::thread::spawn(move || {
                    assert!(wait_turn(origin, interval, 1, &|| false));
                    Instant::now()
                })
            })
            .collect();
        let mut at: Vec<Instant> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        at.sort();
        for w in at.windows(2) {
            assert!(w[1] - w[0] >= interval, "{:?}", w[1] - w[0]);
        }
        assert!(started.elapsed() >= 2 * interval);
        assert!(!wait_turn(origin, interval, 1, &|| true), "given up");

        // A burst of 4: four turns at once, then one every interval; never more than the burst plus one per interval.
        let origin = "https://burst.test";
        let start = Instant::now();
        let at: Vec<Duration> = (0..7)
            .map(|_| {
                assert!(wait_turn(origin, interval, 4, &|| false));
                start.elapsed()
            })
            .collect();
        assert!(at[3] < interval, "the burst goes at once: {at:?}");
        for (i, at) in at.iter().enumerate().skip(4) {
            let least = interval * (i as u32 - 3);
            assert!(
                *at + Duration::from_millis(2) >= least,
                "turn {i} at {at:?}, due {least:?}"
            );
        }
        // Unused turns come back, up to the burst and no further.
        std::thread::sleep(interval * 6);
        let again = Instant::now();
        for _ in 0..4 {
            assert!(wait_turn(origin, interval, 4, &|| false));
        }
        assert!(again.elapsed() < interval, "a full burst again");
        assert!(wait_turn(origin, interval, 4, &|| false));
        assert!(
            again.elapsed() >= interval / 2,
            "and no more than the burst"
        );
    }

    #[test]
    fn an_agents_runs_share_its_tabs() {
        let a = Slot::take("tabs-test", 2).unwrap();
        let _b = Slot::take("tabs-test", 2).unwrap();
        assert!(Slot::take("tabs-test", 2).is_none());
        drop(a);
        assert!(Slot::take("tabs-test", 2).is_some());
    }
}
