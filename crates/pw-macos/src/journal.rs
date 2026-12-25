//! Journal: what happened in the agents' pages and every action they took, in
//! `<profile>/journal.db` (SQLite WAL). One writer thread takes entries from a channel and commits them in
//! batches (256 entries or 50 ms), so the main thread never waits on disk. Actions are committed before their
//! response is sent. Typed text and field values are never stored (redacted by the caller).
//!
//! Limits: a size cap (default 256 MB; oldest 10% dropped past it) and an age limit (7 days). A full disk pauses
//! journaling instead of failing; it resumes when writing works again.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pw_protocol::types::{ActionId, Event, PageId};
use rusqlite::{Connection, ErrorCode, params};
use serde_json::Value;

const FILE: &str = "journal.db";
const BATCH: usize = 256;
const FLUSH: Duration = Duration::from_millis(50);
/// The writer's sleep while nothing is queued (a message wakes it at once).
const IDLE_WAIT: Duration = Duration::from_secs(60);
const MAX_AGE_MS: u64 = 7 * 24 * 3600 * 1000;
const CHECK_EVERY: u32 = 64;
const RETRY_FULL: Duration = Duration::from_secs(60);

struct Entry {
    ts: u64,
    agent: String,
    page: Option<String>,
    kind: String,
    action: Option<String>,
    data: String,
    /// A completed request's id and digest. Its result never goes to the writer.
    request: Option<(String, String)>,
}

enum Msg {
    Entry(Entry),
    /// Commit everything queued, then answer whether it was written (false: a write failed, or the disk is full
    /// and entries were dropped).
    Commit(mpsc::Sender<bool>),
}

/// The writer's queue. It takes memory only for what is waiting (a bounded channel would hold room for all `QUEUE`
/// entries, about 18 MB, from the moment the journal opens).
static TX: Mutex<Option<mpsc::Sender<Msg>>> = Mutex::new(None);
/// Entries waiting for the writer, at most: past it new entries are dropped (and the loss recorded), so a writer
/// that can't keep up never grows memory without bound.
const QUEUE: usize = 100_000;
/// Entries queued and not yet taken by the writer.
static QUEUED: AtomicUsize = AtomicUsize::new(0);
/// Entries were dropped because the queue was full: the writer records the gap and the next commit hears false.
static OVERFLOW: AtomicBool = AtomicBool::new(false);
static PATH: Mutex<Option<PathBuf>> = Mutex::new(None);
/// The last entry there was when the journal was opened.
static BEFORE: AtomicU64 = AtomicU64::new(0);
/// Disk full: entries are being dropped until writing works again.
static PAUSED: AtomicBool = AtomicBool::new(false);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The last entry of the launches before this one. Page numbers start over with each launch, so entries up to it are about
/// other pages than the ones there are now.
pub fn before_launch() -> u64 {
    BEFORE.load(Ordering::Relaxed)
}

fn max_bytes() -> u64 {
    std::env::var("PUROWSER_JOURNAL_MAX_MB")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(256)
        * 1_000_000
}

/// How hard each commit is made durable. `FULL` (default) syncs every commit: what an agent got a response for
/// survives a power loss too. `NORMAL` survives a crash of the browser but may lose the last commits on a power
/// loss, for fewer disk syncs. `PUROWSER_JOURNAL_SYNC=normal|full`.
fn sync_mode() -> &'static str {
    match std::env::var("PUROWSER_JOURNAL_SYNC").as_deref() {
        Ok(v) if v.eq_ignore_ascii_case("normal") => "NORMAL",
        _ => "FULL",
    }
}

fn connect(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open(path)?;
    // auto_vacuum only takes effect on a new database, before the first table.
    c.execute_batch(
        "PRAGMA auto_vacuum=INCREMENTAL; PRAGMA journal_mode=WAL;
         CREATE TABLE IF NOT EXISTS entries(seq INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL,
             agent TEXT NOT NULL, page TEXT, kind TEXT NOT NULL, action TEXT, data TEXT);
         CREATE INDEX IF NOT EXISTS entries_agent ON entries(agent, seq);
         CREATE TABLE IF NOT EXISTS meta(key TEXT PRIMARY KEY, value TEXT);
         CREATE TABLE IF NOT EXISTS requests(agent TEXT NOT NULL, id TEXT NOT NULL, digest TEXT NOT NULL,
             result TEXT, ts INTEGER NOT NULL, PRIMARY KEY(agent, id));
         UPDATE requests SET result = NULL WHERE result IS NOT NULL;",
    )?;
    c.pragma_update(None, "synchronous", sync_mode())?;
    Ok(c)
}

/// Opens the profile's journal and starts its writer (once per profile).
pub fn open(profile: &Path) {
    let path = profile.join(FILE);
    let mut current = PATH.lock().unwrap_or_else(|e| e.into_inner());
    if current.as_ref() == Some(&path) {
        return;
    }
    let conn = match connect(&path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("purowser: journal unavailable: {e}");
            return;
        }
    };
    let last = conn.query_row("SELECT max(seq) FROM entries", [], |r| {
        r.get::<_, Option<i64>>(0)
    });
    BEFORE.store(last.ok().flatten().unwrap_or(0) as u64, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("pw-journal".into())
        .spawn(move || {
            crate::control::user_initiated_thread();
            writer(conn, rx)
        });
    if spawned.is_ok() {
        *TX.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
        *current = Some(path);
    }
}

/// Queues an entry. Never blocks (callable from the main thread).
pub fn record(
    agent: &str,
    page: Option<&PageId>,
    kind: &str,
    action: Option<&ActionId>,
    data: &Value,
) {
    let entry = Entry {
        ts: now_ms(),
        agent: agent.to_owned(),
        page: page.map(|p| p.0.clone()),
        kind: kind.to_owned(),
        action: action.map(|a| a.0.clone()),
        data: if data.is_null() {
            String::new()
        } else {
            // Kept, and read back by agents: the secrets in it masked as in an answer.
            let mut data = data.clone();
            crate::net::mask_json(&mut data);
            data.to_string()
        },
        request: None,
    };
    queue(entry);
}

/// Hands an entry to the writer. Never waits (the main thread records): past `QUEUE` waiting entries it is dropped
/// and the loss recorded.
/// The writer's queue as this thread sees it: in unit tests a test's own channel, so entries other tests record
/// meanwhile (an event published) never reach it.
fn sender() -> Option<mpsc::Sender<Msg>> {
    #[cfg(test)]
    if let Some(tx) = tests::OWN_TX.with(|t| t.borrow().clone()) {
        return Some(tx);
    }
    TX.lock().ok().and_then(|t| t.clone())
}

fn queue(entry: Entry) {
    let Some(tx) = sender() else {
        return;
    };
    if QUEUED.fetch_add(1, Ordering::SeqCst) >= QUEUE || tx.send(Msg::Entry(entry)).is_err() {
        taken();
        OVERFLOW.store(true, Ordering::SeqCst);
    }
}

/// One queued entry fewer (taken by the writer, or never sent).
fn taken() {
    let _ = QUEUED.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
        Some(n.saturating_sub(1))
    });
}

/// How long a `request_id` is remembered across restarts.
const REQUEST_MAX_AGE_MS: u64 = 24 * 3600 * 1000;
/// Results larger than this aren't kept: a retry learns the request was done, without its result.
const REQUEST_MAX_RESULT: usize = 64 * 1024;

/// Queue only completion. The return value tells the caller whether to cache the result in memory.
pub fn record_request(agent: &str, id: &str, digest: &str, result: &Value) -> bool {
    let kept = result.to_string().len() <= REQUEST_MAX_RESULT;
    let entry = Entry {
        ts: now_ms(),
        agent: agent.to_owned(),
        page: None,
        kind: String::new(),
        action: None,
        data: String::new(),
        request: Some((id.to_owned(), digest.to_owned())),
    };
    queue(entry);
    kept
}

/// The digest of a completed request.
/// `Ok(None)`: never done (or no journal). `Err`: the journal can't be read, so whether it was done is unknown.
pub fn request(agent: &str, id: &str) -> Result<Option<String>, String> {
    let Some(path) = PATH.lock().ok().and_then(|p| p.clone()) else {
        return Ok(None);
    };
    let c = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| e.to_string())?;
    let found = c.query_row(
        "SELECT digest FROM requests WHERE agent = ?1 AND id = ?2",
        params![agent, id],
        |r| r.get::<_, String>(0),
    );
    match found {
        Ok(v) => Ok(Some(v)),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Waits until everything queued so far is durable. False if there is no journal, it didn't answer, or
/// what was queued couldn't be written (a write error, or a full disk: journaling pauses then, and entries are
/// dropped).
pub fn commit() -> bool {
    let Some(tx) = TX.lock().ok().and_then(|t| t.clone()) else {
        return false;
    };
    let (ack, done) = mpsc::channel();
    tx.send(Msg::Commit(ack)).is_ok() && done.recv_timeout(Duration::from_secs(5)).unwrap_or(false)
}

fn writer(mut c: Connection, rx: mpsc::Receiver<Msg>) {
    prune_age(&c);
    let mut pending: Vec<Entry> = Vec::with_capacity(BATCH);
    let mut waiting: Vec<mpsc::Sender<bool>> = Vec::new();
    // Entries were lost since the waiting commits were asked for: they hear false.
    let mut lost = false;
    // When the oldest unwritten entry arrived: a batch is written FLUSH after it at the latest.
    let mut first: Option<Instant> = None;
    let mut commits = 0u32;
    let mut full_since: Option<Instant> = None;
    loop {
        // Nothing to write: sleep until something comes (a zero wait here spun a core while idle).
        let wait = first.map_or(IDLE_WAIT, |t| FLUSH.saturating_sub(t.elapsed()));
        let closed = match rx.recv_timeout(wait) {
            Ok(Msg::Entry(e)) => {
                taken();
                first.get_or_insert_with(Instant::now);
                pending.push(e);
                false
            }
            Ok(Msg::Commit(ack)) => {
                waiting.push(ack);
                false
            }
            Err(mpsc::RecvTimeoutError::Timeout) => false,
            Err(mpsc::RecvTimeoutError::Disconnected) => true,
        };
        // Take whatever else is queued right now.
        while pending.len() < BATCH {
            match rx.try_recv() {
                Ok(Msg::Entry(e)) => {
                    taken();
                    first.get_or_insert_with(Instant::now);
                    pending.push(e);
                }
                Ok(Msg::Commit(ack)) => waiting.push(ack),
                Err(_) => break,
            }
        }
        // Entries dropped on a full queue happened around here: older cursors are incomplete from now on.
        if OVERFLOW.swap(false, Ordering::SeqCst) {
            lost = true;
            mark_gap(&c, last_seq(&c) + 1);
            eprintln!("purowser: journal queue full, entries dropped");
        }
        let due = pending.len() >= BATCH
            || first.is_some_and(|t| t.elapsed() >= FLUSH)
            || !waiting.is_empty()
            || closed;
        if !pending.is_empty() && due {
            if full_since.is_some_and(|t| t.elapsed() < RETRY_FULL) {
                pending.clear(); // paused: dropped, and the gap is recorded on resume
                lost = true;
            } else {
                // Entries dropped while paused were between the last one written and this batch.
                let resumed = full_since.is_some();
                let first_new = if resumed { last_seq(&c) + 1 } else { 0 };
                match write_batch(&mut c, &pending) {
                    Ok(()) => {
                        if resumed {
                            full_since = None;
                            PAUSED.store(false, Ordering::SeqCst);
                            let _ = write_batch(&mut c, &[marker("journal.resumed")]);
                            mark_gap(&c, first_new);
                        }
                        commits += 1;
                        if commits.is_multiple_of(CHECK_EVERY) {
                            enforce_size(&mut c);
                        }
                    }
                    Err(e) if is_full(&e) => {
                        full_since = Some(Instant::now());
                        PAUSED.store(true, Ordering::SeqCst);
                        lost = true;
                        eprintln!("purowser: disk full, journal paused");
                    }
                    Err(e) => {
                        lost = true;
                        eprintln!("purowser: journal write failed: {e}");
                    }
                }
                pending.clear();
            }
            first = None;
        }
        if pending.is_empty() && !waiting.is_empty() {
            for ack in waiting.drain(..) {
                let _ = ack.send(!lost);
            }
            lost = false;
        }
        if closed && pending.is_empty() {
            return;
        }
    }
}

fn marker(kind: &str) -> Entry {
    Entry {
        ts: now_ms(),
        agent: "*".into(),
        page: None,
        kind: kind.into(),
        action: None,
        data: String::new(),
        request: None,
    }
}

fn is_full(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _) if f.code == ErrorCode::DiskFull)
}

fn write_batch(c: &mut Connection, entries: &[Entry]) -> rusqlite::Result<()> {
    let tx = c.transaction()?;
    {
        let mut st = tx.prepare_cached(
            "INSERT INTO entries(ts, agent, page, kind, action, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        let mut req = tx.prepare_cached(
            "INSERT OR REPLACE INTO requests(agent, id, digest, ts) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for e in entries {
            if let Some((id, digest)) = &e.request {
                req.execute(params![e.agent, id, digest, e.ts as i64])?;
                continue;
            }
            st.execute(params![
                e.ts as i64,
                e.agent,
                e.page,
                e.kind,
                e.action,
                e.data
            ])?;
        }
    }
    tx.commit()
}

/// Past the size cap, drops the oldest 10% (and marks the gap).
fn enforce_size(c: &mut Connection) {
    let size: i64 = c
        .query_row(
            "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    if (size as u64) < max_bytes() {
        return;
    }
    let _ = c.execute_batch(
        "DELETE FROM entries WHERE seq < (SELECT seq FROM entries ORDER BY seq
             LIMIT 1 OFFSET (SELECT count(*) / 10 FROM entries));
         PRAGMA incremental_vacuum;",
    );
    mark_gap(c, first_seq(c));
    let _ = write_batch(c, &[marker("journal.trimmed")]);
}

fn prune_age(c: &Connection) {
    let _ = c.execute(
        "DELETE FROM requests WHERE ts < ?1",
        params![now_ms().saturating_sub(REQUEST_MAX_AGE_MS) as i64],
    );
    let cutoff = now_ms().saturating_sub(MAX_AGE_MS) as i64;
    if let Ok(n) = c.execute("DELETE FROM entries WHERE ts < ?1", params![cutoff])
        && n > 0
    {
        mark_gap(c, first_seq(c));
    }
}

fn first_seq(c: &Connection) -> i64 {
    c.query_row("SELECT coalesce(min(seq), 0) FROM entries", [], |r| {
        r.get(0)
    })
    .unwrap_or(0)
}

fn last_seq(c: &Connection) -> i64 {
    c.query_row("SELECT coalesce(max(seq), 0) FROM entries", [], |r| {
        r.get(0)
    })
    .unwrap_or(0)
}

/// Entries were lost just before `seq`: a query from a cursor below it isn't complete.
fn mark_gap(c: &Connection, seq: i64) {
    let _ = c.execute(
        "INSERT INTO meta(key, value) VALUES ('gap_below', ?1)
         ON CONFLICT(key) DO UPDATE SET value = max(CAST(value AS INTEGER), ?1)",
        params![seq],
    );
}

fn gap_below(c: &Connection) -> i64 {
    c.query_row(
        "SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'gap_below'",
        [],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

pub struct Queried {
    pub entries: Vec<Event>,
    pub next: u64,
    pub complete: bool,
}

/// `agent`'s entries (and journal-wide markers) after `since`. Reads on its own connection (WAL readers don't
/// block the writer).
pub fn query(
    agent: &str,
    since: u64,
    page: Option<&PageId>,
    kind: Option<&str>,
    since_ts: Option<u64>,
    limit: u32,
) -> Result<Queried, String> {
    let path = PATH
        .lock()
        .ok()
        .and_then(|p| p.clone())
        .ok_or("no journal")?;
    let c = Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(|e| e.to_string())?;
    let (kind_exact, kind_prefix) = match kind {
        Some(k) if k.ends_with('.') => (None, Some(format!("{k}%"))),
        Some(k) => (Some(k.to_owned()), None),
        None => (None, None),
    };
    let mut st = c
        .prepare(
            "SELECT seq, ts, page, kind, action, data FROM entries
             WHERE (agent = ?1 OR agent = '*') AND seq > ?2
               AND (?3 IS NULL OR page = ?3) AND (?4 IS NULL OR kind = ?4) AND (?5 IS NULL OR kind LIKE ?5)
               AND (?7 IS NULL OR ts >= ?7)
             ORDER BY seq LIMIT ?6",
        )
        .map_err(|e| e.to_string())?;
    let rows = st
        .query_map(
            params![
                agent,
                since as i64,
                page.map(|p| p.0.clone()),
                kind_exact,
                kind_prefix,
                limit as i64,
                since_ts.map(|t| t as i64)
            ],
            |r| {
                let data: Option<String> = r.get(5)?;
                Ok(Event {
                    seq: r.get::<_, i64>(0)? as u64,
                    ts: r.get::<_, i64>(1)? as u64,
                    page: r.get::<_, Option<String>>(2)?.map(PageId),
                    kind: r.get(3)?,
                    action: r.get::<_, Option<String>>(4)?.map(ActionId),
                    data: data
                        .filter(|d| !d.is_empty())
                        .and_then(|d| serde_json::from_str(&d).ok())
                        .unwrap_or(Value::Null),
                })
            },
        )
        .map_err(|e| e.to_string())?;
    let entries: Vec<Event> = rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    // Incomplete while paused, or when entries after `since` were lost (size / age limits, a full disk),
    // wherever in the journal they were.
    let dropped = (since as i64) < gap_below(&c);
    let complete = !(PAUSED.load(Ordering::SeqCst) || dropped);
    let next = entries.last().map(|e| e.seq).unwrap_or(since);
    Ok(Queried {
        entries,
        next,
        complete,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(i: u64) -> Entry {
        Entry {
            ts: now_ms(),
            agent: "a".into(),
            page: Some("p1.1".into()),
            kind: "action.done".into(),
            action: Some(format!("a{i}")),
            data: format!(
                r#"{{"method":"act.click","i":{i},"pad":"{}"}}"#,
                "x".repeat(200)
            ),
            request: None,
        }
    }

    /// Tests that run a writer or touch the queue's count, one at a time (the count is shared).
    static QUEUE_TESTS: Mutex<()> = Mutex::new(());

    thread_local! {
        /// This test's channel in place of the writer's (`sender`).
        pub(super) static OWN_TX: std::cell::RefCell<Option<mpsc::Sender<Msg>>> =
            const { std::cell::RefCell::new(None) };
    }

    /// Past the bound an entry is dropped: nothing reaches the writer and the count of waiting entries stays at the
    /// bound.
    #[test]
    fn a_full_queue_drops_the_entry() {
        let _one = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let (tx, rx) = mpsc::channel();
        OWN_TX.with(|t| *t.borrow_mut() = Some(tx));
        let queued = QUEUED.swap(QUEUE, Ordering::SeqCst);
        queue(entry(1));
        let after = QUEUED.load(Ordering::SeqCst);
        QUEUED.store(queued, Ordering::SeqCst);
        // Told to the writer as a gap; taken back here, or the next test's writer would count its commit as lost.
        let overflow = OVERFLOW.swap(false, Ordering::SeqCst);
        assert_eq!(after, QUEUE);
        assert!(overflow, "the drop is told");
        assert!(rx.try_recv().is_err(), "nothing reached the writer");
        // Below the bound it goes, and the writer's take brings the count back.
        let (tx, rx) = mpsc::channel();
        OWN_TX.with(|t| *t.borrow_mut() = Some(tx));
        let queued = QUEUED.swap(0, Ordering::SeqCst);
        queue(entry(2));
        let sent = QUEUED.load(Ordering::SeqCst);
        taken();
        let left = QUEUED.load(Ordering::SeqCst);
        QUEUED.store(queued, Ordering::SeqCst);
        OWN_TX.with(|t| *t.borrow_mut() = None);
        assert!(matches!(rx.try_recv(), Ok(Msg::Entry(_))));
        assert_eq!((sent, left), (1, 0));
    }

    /// A result over the limit is kept neither on disk nor (by the caller) in memory: the caller hears so.
    #[test]
    fn a_large_result_is_not_kept() {
        let _one = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        assert!(record_request(
            "a",
            "r1",
            "d",
            &serde_json::json!({"ok": true})
        ));
        let big = serde_json::json!({ "body": "x".repeat(REQUEST_MAX_RESULT) });
        assert!(!record_request("a", "r2", "d", &big));
    }

    /// A commit says whether the entries were written; a failed write isn't acknowledged as durable.
    #[test]
    fn a_commit_reports_a_failed_write() {
        let _one = QUEUE_TESTS.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("pw-journal-ack-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        drop(connect(&path).unwrap());
        let run = |c: Connection| {
            let (tx, rx) = mpsc::channel();
            let w = std::thread::spawn(move || writer(c, rx));
            tx.send(Msg::Entry(entry(1))).unwrap();
            let (ack, done) = mpsc::channel();
            tx.send(Msg::Commit(ack)).unwrap();
            let written = done.recv_timeout(Duration::from_secs(5)).unwrap();
            drop(tx);
            w.join().unwrap();
            written
        };
        assert!(run(Connection::open(&path).unwrap()), "a normal write");
        let read_only =
            Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        assert!(!run(read_only), "a failed write is reported");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unreadable_journal_is_unknown_not_absent() {
        let dir = std::env::temp_dir().join(format!("pw-journal-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join(FILE);
        std::fs::write(&bad, b"not a database at all, just bytes").unwrap();
        let before = PATH.lock().unwrap().replace(bad);
        let got = request("agent", "r1");
        *PATH.lock().unwrap() = before;
        assert!(got.is_err(), "{got:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_gap_in_the_middle_is_kept_by_position() {
        let dir = std::env::temp_dir().join(format!("pw-journal-gap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut c = connect(&dir.join(FILE)).unwrap();
        let batch: Vec<Entry> = (0..10).map(entry).collect();
        write_batch(&mut c, &batch).unwrap();
        // Lost between the 6th and 7th entry; the oldest entries are all still there.
        mark_gap(&c, 7);
        mark_gap(&c, 3);
        assert_eq!(gap_below(&c), 7, "an earlier gap doesn't hide a later one");
        assert_eq!(first_seq(&c), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn size_cap_drops_oldest_and_marks_the_gap() {
        let dir = std::env::temp_dir().join(format!("pw-journal-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let mut c = connect(&path).unwrap();
        let batch: Vec<Entry> = (0..20_000).map(entry).collect();
        write_batch(&mut c, &batch).unwrap();
        let rows = |c: &Connection| {
            c.query_row("SELECT count(*) FROM entries", [], |r| r.get::<_, i64>(0))
                .unwrap()
        };
        let before = rows(&c);
        // SAFETY of the test: only this test reads the variable.
        unsafe { std::env::set_var("PUROWSER_JOURNAL_MAX_MB", "1") };
        enforce_size(&mut c);
        unsafe { std::env::remove_var("PUROWSER_JOURNAL_MAX_MB") };
        let after = rows(&c);
        assert!(
            after < before && after >= before * 8 / 10,
            "{before} → {after}"
        );
        assert_eq!(gap_below(&c), first_seq(&c));
        let last: String = c
            .query_row(
                "SELECT kind FROM entries ORDER BY seq DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(last, "journal.trimmed");
        // Sequence numbers keep increasing after the trim (AUTOINCREMENT never reuses).
        let max_before: i64 = c
            .query_row("SELECT max(seq) FROM entries", [], |r| r.get(0))
            .unwrap();
        write_batch(&mut c, &[entry(99_999)]).unwrap();
        let max_after: i64 = c
            .query_row("SELECT max(seq) FROM entries", [], |r| r.get(0))
            .unwrap();
        assert_eq!(max_after, max_before + 1);
        drop(c);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
