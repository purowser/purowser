//! Event bus for agent pages: what happened in an agent's tabs (loads, errors, crashes, dialogs, downloads, tabs
//! opened and closed), buffered for `events.poll`. Human tabs never publish here.

use std::collections::{HashMap, VecDeque};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pw_protocol::types::{Event, PageId};
use serde_json::Value;

/// Events kept per agent: a busy agent drops only its own oldest ones, never a quiet agent's.
const CAPACITY: usize = 4096;
/// Agents with a queue; past this, the one that published least recently loses its queue.
const MAX_AGENTS: usize = 256;

#[derive(Default)]
struct Queue {
    events: VecDeque<Event>,
    /// The newest `seq` this agent lost (dropped for room): a cursor before it missed events.
    dropped: u64,
}

struct Bus {
    /// Where this launch's numbers start: the time it started, so they continue across restarts and a cursor
    /// kept from an earlier launch is always behind the new events (they're delivered, flagged `lagged`).
    base: u64,
    seq: u64,
    /// Each agent's events, oldest first. Created on first use (`LazyLock` below).
    queues: HashMap<String, Queue>,
}

static BUS: std::sync::LazyLock<Mutex<Bus>> = std::sync::LazyLock::new(|| {
    Mutex::new(Bus {
        base: 0,
        seq: 0,
        queues: HashMap::new(),
    })
});
static NEW: Condvar = Condvar::new();

/// Records an event of `agent`'s that belongs to no page (a spawned workflow run's transitions).
pub fn publish_run(agent: &str, kind: &str, data: Value) {
    push(agent, None, kind, data);
}

/// Records an event for `agent`'s page. Called on the main thread; never blocks for long.
pub fn publish(agent: &str, page: PageId, kind: &str, data: Value) {
    push(agent, Some(page), kind, data);
}

fn push(agent: &str, page: Option<PageId>, kind: &str, mut data: Value) {
    // An event an agent reads: the secrets in it masked as in an answer.
    crate::net::mask_json(&mut data);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    crate::journal::record(agent, page.as_ref(), kind, None, &data);
    let Ok(mut bus) = BUS.lock() else { return };
    start(&mut bus);
    bus.seq += 1;
    let event = Event {
        seq: bus.seq,
        ts,
        kind: kind.to_owned(),
        page,
        action: None,
        data,
    };
    if !bus.queues.contains_key(agent) && bus.queues.len() >= MAX_AGENTS {
        let idle = bus
            .queues
            .iter()
            .min_by_key(|(_, q)| q.events.back().map_or(0, |e| e.seq))
            .map(|(a, _)| a.clone());
        if let Some(idle) = idle {
            bus.queues.remove(&idle);
        }
    }
    let q = bus.queues.entry(agent.to_owned()).or_default();
    q.events.push_back(event);
    if q.events.len() > CAPACITY
        && let Some(old) = q.events.pop_front()
    {
        q.dropped = old.seq;
    }
    NEW.notify_all();
}

/// The newest event's `seq` (subscriptions start after it).
pub fn head() -> u64 {
    BUS.lock()
        .map(|mut b| {
            start(&mut b);
            b.seq
        })
        .unwrap_or(0)
}

fn start(bus: &mut Bus) {
    if bus.base == 0 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(1);
        bus.base = now.saturating_mul(1000);
        bus.seq = bus.base;
    }
}

pub struct Polled {
    pub events: Vec<Event>,
    pub next: u64,
    pub lagged: bool,
}

/// `agent`'s events after `since`, waiting up to `timeout` for the first one. Runs on a connection thread.
pub fn poll(
    agent: &str,
    since: u64,
    page: Option<&PageId>,
    max: usize,
    timeout: Duration,
) -> Polled {
    let deadline = Instant::now() + timeout;
    let mut bus = BUS.lock().unwrap_or_else(|e| e.into_inner());
    start(&mut bus);
    // From the start (0) or an earlier launch: everything of this launch is new, and only what this launch
    // dropped counts as missed. An earlier launch's cursor also missed what happened after it, before this one.
    let earlier_launch = since != 0 && since < bus.base;
    let since = since.max(bus.base);
    loop {
        let queue = bus.queues.get(agent);
        // This agent's events after the cursor were dropped for room.
        let lagged = earlier_launch || queue.is_some_and(|q| since < q.dropped);
        let events: Vec<Event> = queue
            .map(|q| {
                q.events
                    .iter()
                    .filter(|e| e.seq > since && page.is_none_or(|p| e.page.as_ref() == Some(p)))
                    .take(max)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let now = Instant::now();
        if !events.is_empty() || now >= deadline {
            // Without events, skip to the head only when nothing of this agent was filtered out: a page-filtered
            // poll must not move past the agent's events on other pages.
            let next = match (events.last(), page) {
                (Some(e), _) => e.seq,
                (None, None) => bus.seq.max(since),
                (None, Some(_)) => since,
            };
            return Polled {
                events,
                next,
                lagged,
            };
        }
        bus = NEW
            .wait_timeout(bus, deadline - now)
            .map(|(b, _)| b)
            .unwrap_or_else(|e| e.into_inner().0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agents_see_only_their_events_and_long_poll_wakes() {
        let base = poll("x", 0, None, 10_000, Duration::ZERO).next;
        publish("a", PageId("p1.1".into()), "page.load", Value::Null);
        publish("b", PageId("p1.2".into()), "page.load", Value::Null);
        let got = poll("a", base, None, 100, Duration::ZERO);
        assert_eq!(got.events.len(), 1);
        assert_eq!(got.events[0].kind, "page.load");
        let next = got.next;
        let t = std::thread::spawn(move || poll("a", next, None, 100, Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(50));
        publish("a", PageId("p1.1".into()), "dialog.open", Value::Null);
        let woke = t.join().unwrap();
        assert_eq!(woke.events.len(), 1);
        assert_eq!(woke.events[0].kind, "dialog.open");
        assert!(
            poll("a", woke.next, None, 100, Duration::from_millis(10))
                .events
                .is_empty()
        );
        // A page-filtered poll with nothing new keeps its cursor, so the agent's other pages aren't skipped.
        let before = woke.next;
        publish("a", PageId("p1.9".into()), "page.load", Value::Null);
        let filtered = poll(
            "a",
            before,
            Some(&PageId("p1.1".into())),
            100,
            Duration::ZERO,
        );
        assert!(filtered.events.is_empty());
        assert_eq!(filtered.next, before);
        assert_eq!(
            poll("a", filtered.next, None, 100, Duration::ZERO)
                .events
                .len(),
            1
        );
    }

    #[test]
    fn a_busy_agent_drops_only_its_own_events() {
        let start = poll("quiet", 0, None, 10, Duration::ZERO).next;
        publish("quiet", PageId("p2.1".into()), "page.load", Value::Null);
        for _ in 0..CAPACITY + 10 {
            publish("busy", PageId("p2.2".into()), "net.request", Value::Null);
        }
        let quiet = poll("quiet", start, None, 10, Duration::ZERO);
        assert_eq!(quiet.events.len(), 1);
        assert!(!quiet.lagged);
        let busy = poll("busy", start, None, 10, Duration::ZERO);
        assert!(busy.lagged, "the busy agent lost its oldest events");
    }
}
