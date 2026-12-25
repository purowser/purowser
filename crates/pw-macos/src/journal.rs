//! Journal: what happened in the agents' pages and every action they took, in
//! `<profile>/journal.db` (SQLite WAL). One writer thread takes entries from a channel and commits them in
//! batches (256 entries or 50 ms), so the main thread never waits on disk. Actions are committed before their
//! response is sent. Typed text and field values are never stored (redacted by the caller).
//!
//! What an agent did without a longer pause is one piece of work (`works`), and its journal is kept and deleted as one:
//! some days after its last entry (`set_days`), or never, or not while the user keeps it (`keep`).
//!
//! Limits: a size cap (default 256 MB; the oldest 10% dropped past it, but nothing the user keeps). A full disk pauses
//! journaling instead of failing; it resumes when writing works again.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use pw_core::settings::JournalAge;
use pw_protocol::types::{ActionId, Event, PageId};
use rusqlite::{Connection, ErrorCode, OptionalExtension, params};
use serde_json::Value;

const FILE: &str = "journal.db";
const BATCH: usize = 256;
const FLUSH: Duration = Duration::from_millis(50);
/// The writer's sleep while nothing is queued (a message wakes it at once).
const IDLE_WAIT: Duration = Duration::from_secs(60);
const DAY_MS: u64 = 24 * 3600 * 1000;
/// After a pause this long, or a day after it began, what an agent does is another piece of work. So it is once the browser
/// was opened again: its pages have other numbers then.
const PAUSE_MS: u64 = 30 * 60 * 1000;
/// How often journals whose time is over are looked for while the browser is open.
const PRUNE_EVERY_MS: u64 = 3600 * 1000;
/// About what an entry takes beside its data.
const ENTRY_BYTES: i64 = 64;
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
    /// Something else to do with the journal, after what was queued before it was written.
    Do(Job),
}

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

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
/// How many days after its last entry a journal is deleted, by the settings: `NEVER`, or `UNKNOWN` while they weren't
/// read (nothing is deleted by its age then).
static DAYS: AtomicU32 = AtomicU32::new(UNKNOWN);
const NEVER: u32 = 0;
const UNKNOWN: u32 = u32::MAX;
/// Rises whenever something in the journal may have changed.
static VERSION: AtomicU64 = AtomicU64::new(0);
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

/// How long journals are kept from now on. One that already counts isn't given more time by it, but may get less.
pub fn set_days(age: JournalAge) {
    DAYS.store(days_of(age), Ordering::SeqCst);
    if let Some(tx) = sender() {
        let _ = tx.send(Msg::Do(Box::new(|c| prune(c, now_ms(), today()))));
    }
}

fn days_of(age: JournalAge) -> u32 {
    match age {
        JournalAge::Days(n) => n.clamp(1, UNKNOWN - 1),
        JournalAge::Never => NEVER,
    }
}

fn today() -> u32 {
    DAYS.load(Ordering::SeqCst)
}

/// The days a journal is promised while the settings say `today`. While they aren't known it is whatever they turn out to
/// say.
fn promised(today: u32) -> u32 {
    if today == UNKNOWN { NEVER } else { today }
}

/// When a journal is deleted that counts from `since` and was promised `days`, while the settings say `today`: after the
/// shorter of the two.
fn ends(since: u64, days: u32, today: u32) -> Option<u64> {
    let days = [days, today].into_iter().filter(|d| *d != NEVER).min()?;
    (today != UNKNOWN).then(|| since.saturating_add(u64::from(days) * DAY_MS))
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
        "PRAGMA auto_vacuum=INCREMENTAL; PRAGMA journal_mode=WAL; PRAGMA secure_delete=ON;
         CREATE TABLE IF NOT EXISTS entries(seq INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL,
             agent TEXT NOT NULL, page TEXT, kind TEXT NOT NULL, action TEXT, data TEXT);
         CREATE INDEX IF NOT EXISTS entries_agent ON entries(agent, seq);
         CREATE TABLE IF NOT EXISTS works(id INTEGER PRIMARY KEY AUTOINCREMENT, agent TEXT NOT NULL,
             first_seq INTEGER NOT NULL, last_seq INTEGER NOT NULL, first_ts INTEGER NOT NULL, last_ts INTEGER NOT NULL,
             since INTEGER NOT NULL, days INTEGER NOT NULL, bytes INTEGER NOT NULL, kept INTEGER NOT NULL DEFAULT 0,
             cut INTEGER NOT NULL DEFAULT 0);
         CREATE INDEX IF NOT EXISTS works_agent ON works(agent, id);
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

/// Opens the journal of a profile that has one, on a thread: what is too old goes, and the user can clear it, while no
/// agent is let in as well.
pub fn open_if_there(profile: &Path) {
    let profile = profile.to_owned();
    std::thread::spawn(move || {
        if profile.join(FILE).exists() {
            open(&profile);
        }
    });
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

/// The writer's queue as this thread sees it: in unit tests a test's own channel, so entries other tests record
/// meanwhile (an event published) never reach it.
fn sender() -> Option<mpsc::Sender<Msg>> {
    #[cfg(test)]
    if let Some(tx) = tests::OWN_TX.with(|t| t.borrow().clone()) {
        return Some(tx);
    }
    TX.lock().ok().and_then(|t| t.clone())
}

/// Hands an entry to the writer. Never waits (the main thread records): past `QUEUE` waiting entries it is dropped
/// and the loss recorded.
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

/// Has the writer do something with the journal once all that is queued is written, and waits for it. Not for the main
/// thread. `None`: there is no journal, or the writer is busy for longer than anyone would wait.
fn on_writer<T: Send + 'static>(
    job: impl FnOnce(&mut Connection) -> T + Send + 'static,
) -> Option<T> {
    let (done, answer) = mpsc::channel();
    let job: Job = Box::new(move |c| {
        let _ = done.send(job(c));
    });
    sender()?.send(Msg::Do(job)).ok()?;
    answer.recv_timeout(Duration::from_secs(30)).ok()
}

fn writer(mut c: Connection, rx: mpsc::Receiver<Msg>) {
    if let Err(e) = adopt(&mut c) {
        eprintln!("purowser: the journal's earlier entries have no age: {e}");
    }
    prune(&mut c, now_ms(), today());
    let mut pruned = now_ms();
    let mut jobs: Vec<Job> = Vec::new();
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
            Ok(Msg::Do(job)) => {
                jobs.push(job);
                false
            }
            Err(mpsc::RecvTimeoutError::Timeout) => false,
            Err(mpsc::RecvTimeoutError::Disconnected) => true,
        };
        // Take whatever else is queued right now.
        while pending.len() < BATCH && jobs.is_empty() {
            match rx.try_recv() {
                Ok(Msg::Entry(e)) => {
                    taken();
                    first.get_or_insert_with(Instant::now);
                    pending.push(e);
                }
                Ok(Msg::Commit(ack)) => waiting.push(ack),
                Ok(Msg::Do(job)) => jobs.push(job),
                Err(_) => break,
            }
        }
        // Entries dropped on a full queue happened around here: older cursors are incomplete from now on.
        if OVERFLOW.swap(false, Ordering::SeqCst) {
            lost = true;
            entries_lost(&c, last_seq(&c) + 1);
            eprintln!("purowser: journal queue full, entries dropped");
        }
        let due = pending.len() >= BATCH
            || first.is_some_and(|t| t.elapsed() >= FLUSH)
            || !waiting.is_empty()
            || !jobs.is_empty()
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
                        VERSION.fetch_add(1, Ordering::Relaxed);
                        if resumed {
                            full_since = None;
                            PAUSED.store(false, Ordering::SeqCst);
                            let _ = write_batch(&mut c, &[marker("journal.resumed")]);
                            entries_lost(&c, first_new);
                        }
                        commits += 1;
                        if commits.is_multiple_of(CHECK_EVERY) {
                            cap(&mut c, max_bytes());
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
        if !jobs.is_empty() {
            jobs.drain(..).for_each(|job| job(&mut c));
            VERSION.fetch_add(1, Ordering::Relaxed);
        }
        // (By the clock: a timer stands still while the Mac sleeps.)
        if pending.is_empty() && now_ms().abs_diff(pruned) >= PRUNE_EVERY_MS {
            pruned = now_ms();
            prune(&mut c, pruned, today());
            VERSION.fetch_add(1, Ordering::Relaxed);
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
        let mut going: HashMap<&str, Option<Piece>> = HashMap::new();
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
            if e.agent != "*" {
                let seq = tx.last_insert_rowid();
                let piece = match going.entry(&e.agent) {
                    std::collections::hash_map::Entry::Occupied(o) => o.into_mut(),
                    std::collections::hash_map::Entry::Vacant(v) => {
                        v.insert(last(&tx, &e.agent, before_launch())?)
                    }
                };
                add(&tx, piece, e, seq, promised(today()))?;
            }
        }
    }
    tx.commit()
}

/// The piece of work an agent is at.
struct Piece {
    id: i64,
    first: u64,
    last: u64,
}

/// An agent's latest piece of work, if it has entries after `after`.
fn last(c: &Connection, agent: &str, after: u64) -> rusqlite::Result<Option<Piece>> {
    c.prepare_cached(
        "SELECT id, first_ts, last_ts FROM works WHERE agent = ?1 AND last_seq > ?2 ORDER BY id DESC LIMIT 1",
    )?
    .query_row(params![agent, after as i64], |r| {
        Ok(Piece {
            id: r.get(0)?,
            first: r.get::<_, i64>(1)? as u64,
            last: r.get::<_, i64>(2)? as u64,
        })
    })
    .optional()
}

/// Takes an entry into the piece of work its agent is at, or begins the next one with it. It is promised `days`.
fn add(
    c: &Connection,
    piece: &mut Option<Piece>,
    e: &Entry,
    seq: i64,
    days: u32,
) -> rusqlite::Result<()> {
    let bytes = e.data.len() as i64 + ENTRY_BYTES;
    let ts = e.ts as i64;
    let goes_on = |p: &&mut Piece| {
        e.ts.saturating_sub(p.last) < PAUSE_MS && e.ts.saturating_sub(p.first) < DAY_MS
    };
    if let Some(p) = piece.as_mut().filter(goes_on) {
        p.last = e.ts;
        c.prepare_cached(
            "UPDATE works SET last_seq = ?2, last_ts = ?3, since = ?3, days = ?4, bytes = bytes + ?5 WHERE id = ?1",
        )?
        .execute(params![p.id, seq, ts, days, bytes])?;
        return Ok(());
    }
    c.prepare_cached(
        "INSERT INTO works(agent, first_seq, last_seq, first_ts, last_ts, since, days, bytes)
         VALUES (?1, ?2, ?2, ?3, ?3, ?3, ?4, ?5)",
    )?
    .execute(params![e.agent, seq, ts, days, bytes])?;
    *piece = Some(Piece {
        id: c.last_insert_rowid(),
        first: e.ts,
        last: e.ts,
    });
    Ok(())
}

/// Entries written by a version that knew no pieces of work get theirs, with the default time.
fn adopt(c: &mut Connection) -> rusqlite::Result<()> {
    let days = days_of(JournalAge::default());
    let tx = c.transaction()?;
    {
        let mut st = tx.prepare(
            "SELECT agent, seq, ts, data FROM entries
             WHERE agent <> '*' AND seq > (SELECT coalesce(max(last_seq), 0) FROM works) ORDER BY agent, seq",
        )?;
        let mut rows = st.query([])?;
        let mut piece: Option<Piece> = None;
        let mut of = String::new();
        while let Some(r) = rows.next()? {
            let e = Entry {
                agent: r.get(0)?,
                ts: r.get::<_, i64>(2)? as u64,
                data: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                ..marker("")
            };
            if e.agent != of {
                (piece, of) = (last(&tx, &e.agent, 0)?, e.agent.clone());
            }
            add(&tx, &mut piece, &e, r.get(1)?, days)?;
        }
    }
    tx.commit()
}

/// Past the size cap, drops the oldest 10% of what the user doesn't keep (and marks the gap).
fn cap(c: &mut Connection, most: u64) {
    let number = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0);
    let size = number("SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()");
    let all = number("SELECT coalesce(sum(bytes), 0) FROM works").max(1);
    let kept = number("SELECT coalesce(sum(bytes), 0) FROM works WHERE kept");
    // What is kept has its part of the file.
    let size = size as f64 * (all - kept) as f64 / all as f64;
    if (size as u64) < most {
        return;
    }
    let drop = |c: &mut Connection| -> rusqlite::Result<i64> {
        const LOOSE: &str = "FROM entries e WHERE NOT EXISTS (SELECT 1 FROM works w
            WHERE w.kept AND w.agent = e.agent AND e.seq BETWEEN w.first_seq AND w.last_seq)";
        let tx = c.transaction()?;
        let tenth: i64 =
            tx.query_row(&format!("SELECT count(*) / 10 {LOOSE}"), [], |r| r.get(0))?;
        let until: i64 = tx.query_row(
            &format!("SELECT e.seq {LOOSE} ORDER BY e.seq LIMIT 1 OFFSET ?1"),
            [tenth],
            |r| r.get(0),
        )?;
        tx.execute(
            &format!("DELETE FROM entries WHERE seq IN (SELECT e.seq {LOOSE} AND e.seq < ?1)"),
            [until],
        )?;
        let cut = ids(
            &tx,
            "SELECT id FROM works WHERE NOT kept AND first_seq < ?1",
            until,
        )?;
        cut.iter().try_for_each(|id| mend(&tx, *id))?;
        tx.commit()?;
        Ok(until)
    };
    match drop(c) {
        Ok(until) => mark_gap(c, until),
        Err(e) => return eprintln!("purowser: the journal wasn't made smaller: {e}"),
    }
    let _ = c.execute_batch("PRAGMA incremental_vacuum;");
    let _ = write_batch(c, &[marker("journal.trimmed")]);
}

fn ids(c: &Connection, sql: &str, value: i64) -> rusqlite::Result<Vec<i64>> {
    c.prepare(sql)?
        .query_map([value], |r| r.get(0))?
        .collect::<Result<_, _>>()
}

/// Some entries of a piece of work are gone: it is what is left of it, or gone too.
fn mend(c: &Connection, id: i64) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE works SET cut = 1, (first_seq, last_seq, first_ts, last_ts, bytes) =
             (SELECT coalesce(min(e.seq), 0), coalesce(max(e.seq), 0), coalesce(min(e.ts), 0), coalesce(max(e.ts), 0),
                 coalesce(sum(length(e.data) + ?2), 0)
              FROM entries e WHERE e.agent = works.agent AND e.seq BETWEEN works.first_seq AND works.last_seq)
         WHERE id = ?1",
        params![id, ENTRY_BYTES],
    )?;
    c.execute("DELETE FROM works WHERE id = ?1 AND bytes = 0", [id])?;
    Ok(())
}

/// Deletes what is older than it may get at `now`, with the settings at `today`.
fn prune(c: &mut Connection, now: u64, today: u32) {
    let _ = c.execute(
        "DELETE FROM requests WHERE ts < ?1",
        params![now.saturating_sub(REQUEST_MAX_AGE_MS) as i64],
    );
    let gone = match over(c, now, today) {
        Ok(over) => take_away(c, &over, 0),
        Err(e) => Err(e),
    };
    match gone {
        Ok(0) => {}
        Ok(_) => {
            let _ = c.execute_batch("PRAGMA incremental_vacuum;");
        }
        Err(e) => eprintln!("purowser: old journals weren't deleted: {e}"),
    }
    // What belongs to no agent.
    if let Some(days) = Some(today).filter(|d| ![NEVER, UNKNOWN].contains(d)) {
        let old = now.saturating_sub(u64::from(days) * DAY_MS) as i64;
        let _ = c.execute("DELETE FROM entries WHERE agent = '*' AND ts < ?1", [old]);
    }
}

/// The pieces of work whose time is over at `now`, with the settings at `today`.
fn over(c: &Connection, now: u64, today: u32) -> rusqlite::Result<Vec<i64>> {
    let mut st = c.prepare("SELECT id, since, days FROM works WHERE NOT kept ORDER BY id")?;
    let mut rows = st.query([])?;
    let mut over = Vec::new();
    while let Some(r) = rows.next()? {
        if ends(r.get::<_, i64>(1)? as u64, r.get(2)?, today).is_some_and(|at| at <= now) {
            over.push(r.get(0)?);
        }
    }
    Ok(over)
}

/// Deletes the entries of these pieces of work from `since` on. How many pieces that was.
fn take_away(c: &mut Connection, works: &[i64], since: u64) -> rusqlite::Result<usize> {
    if works.is_empty() {
        return Ok(0);
    }
    let tx = c.transaction()?;
    for id in works {
        let (agent, first, last): (String, i64, i64) = tx.query_row(
            "SELECT agent, first_seq, last_seq FROM works WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        tx.execute(
            "DELETE FROM entries WHERE agent = ?1 AND seq BETWEEN ?2 AND ?3 AND ts >= ?4",
            params![agent, first, last, since as i64],
        )?;
        mend(&tx, *id)?;
        gap(&tx, &gap_of(&agent), last + 1);
    }
    tx.commit()?;
    Ok(works.len())
}

// ── For the user ────────────────────────────────────────────────────────────────────────────────────────────────

/// A piece of an agent's work, as its journal is kept: until `ends`, or for good.
#[derive(Debug, Clone, PartialEq)]
pub struct Work {
    pub id: i64,
    pub agent: String,
    pub first_seq: u64,
    pub last_seq: u64,
    pub first_ts: u64,
    pub last_ts: u64,
    pub ends: Option<u64>,
    pub kept: bool,
    /// Some of its entries are gone.
    pub cut: bool,
}

const WORK: &str = "id, agent, first_seq, last_seq, first_ts, last_ts, since, days, kept, cut";

fn work_of(r: &rusqlite::Row) -> rusqlite::Result<Work> {
    let number = |i| r.get::<_, i64>(i).map(|n| n as u64);
    let kept: bool = r.get(8)?;
    Ok(Work {
        id: r.get(0)?,
        agent: r.get(1)?,
        first_seq: number(2)?,
        last_seq: number(3)?,
        first_ts: number(4)?,
        last_ts: number(5)?,
        ends: ends(number(6)?, r.get(7)?, today()).filter(|_| !kept),
        kept,
        cut: r.get(9)?,
    })
}

/// Rises whenever something in the journal may have changed.
pub fn version() -> u64 {
    VERSION.load(Ordering::Relaxed)
}

/// Every piece of work there is, the one that began last first.
pub fn works() -> Vec<Work> {
    let read = |c: Connection| -> rusqlite::Result<Vec<Work>> {
        c.prepare(&format!(
            "SELECT {WORK} FROM works ORDER BY first_ts DESC, id DESC"
        ))?
        .query_map([], work_of)?
        .collect()
    };
    reader().and_then(|c| read(c).ok()).unwrap_or_default()
}

pub fn work(id: i64) -> Option<Work> {
    let sql = format!("SELECT {WORK} FROM works WHERE id = ?1");
    reader()?.query_row(&sql, [id], work_of).ok()
}

/// What a piece of work did, step by step (`page`: only there).
pub fn entries_of(work: &Work, page: Option<&PageId>) -> Vec<Event> {
    let read = |c: Connection| -> rusqlite::Result<Vec<Event>> {
        c.prepare(
            "SELECT seq, ts, page, kind, action, data FROM entries
             WHERE agent = ?1 AND seq BETWEEN ?2 AND ?3 AND (?4 IS NULL OR page = ?4) ORDER BY seq",
        )?
        .query_map(
            params![
                work.agent,
                work.first_seq as i64,
                work.last_seq as i64,
                page.map(|p| &p.0)
            ],
            event_of,
        )?
        .collect()
    };
    reader().and_then(|c| read(c).ok()).unwrap_or_default()
}

/// Deletes a piece of work, also one the user keeps. Whether it is gone. Not for the main thread.
pub fn delete(id: i64) -> bool {
    on_writer(move |c| take_away(c, &[id], 0).and_then(|_| wipe(c)).is_ok()).unwrap_or(false)
}

/// The pieces of work since this launch that `page` had a part in, the oldest first.
pub fn on_page(page: &PageId) -> Vec<Work> {
    let Some(c) = reader() else {
        return Vec::new();
    };
    let read = || -> rusqlite::Result<Vec<Work>> {
        c.prepare(
            &format!("SELECT {WORK} FROM works w WHERE last_seq > ?1 AND EXISTS (SELECT 1 FROM entries e
                 WHERE e.agent = w.agent AND e.seq BETWEEN max(w.first_seq, ?1 + 1) AND w.last_seq AND e.page = ?2)
             ORDER BY id"),
        )?
        .query_map(params![before_launch() as i64, page.0], work_of)?
        .collect()
    };
    read().unwrap_or_default()
}

/// Keeps these pieces of work until the user deletes them, or no longer: their time counts from now then. Whether it was
/// written. Not for the main thread.
pub fn keep(works: Vec<i64>, on: bool) -> bool {
    on_writer(move |c| keep_in(c, &works, on, now_ms(), today()).is_ok()).unwrap_or(false)
}

fn keep_in(
    c: &mut Connection,
    works: &[i64],
    on: bool,
    now: u64,
    today: u32,
) -> rusqlite::Result<()> {
    let tx = c.transaction()?;
    for id in works {
        tx.execute("UPDATE works SET kept = ?2 WHERE id = ?1", params![id, on])?;
        if !on {
            tx.execute(
                "UPDATE works SET since = ?2, days = ?3 WHERE id = ?1",
                params![id, now as i64, promised(today)],
            )?;
        }
    }
    tx.commit()
}

/// How many journals would be deleted at once if they were kept for `age`. Not for the main thread.
pub fn over_at(age: JournalAge) -> usize {
    on_writer(move |c| over(c, now_ms(), days_of(age)).map_or(0, |o| o.len())).unwrap_or(0)
}

/// Deletes what agents did from `since` on (in milliseconds since 1970), and what the user keeps only with `kept`.
/// Whether it is gone. Not for the main thread.
pub fn clear(since: u64, kept: bool) -> bool {
    // Without a journal there is nothing to clear.
    sender().is_none() || on_writer(move |c| clear_in(c, since, kept).is_ok()).unwrap_or(false)
}

fn clear_in(c: &mut Connection, since: u64, kept: bool) -> rusqlite::Result<()> {
    let from = since as i64;
    let which = match kept {
        true => "SELECT id FROM works WHERE last_ts >= ?1",
        false => "SELECT id FROM works WHERE NOT kept AND last_ts >= ?1",
    };
    let works = ids(c, which, from)?;
    take_away(c, &works, since)?;
    c.execute("DELETE FROM entries WHERE agent = '*' AND ts >= ?1", [from])?;
    wipe(c)
}

/// What was deleted goes out of the file as well, and out of the log beside it.
fn wipe(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch("PRAGMA incremental_vacuum;")?;
    let _ = c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    Ok(())
}

fn reader() -> Option<Connection> {
    let path = PATH.lock().ok()?.clone()?;
    Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()
}

fn last_seq(c: &Connection) -> i64 {
    c.query_row("SELECT coalesce(max(seq), 0) FROM entries", [], |r| {
        r.get(0)
    })
    .unwrap_or(0)
}

/// Entries were lost just before `seq`: a query from a cursor below it isn't complete.
fn mark_gap(c: &Connection, seq: i64) {
    gap(c, GAP, seq);
}

/// Entries of whoever was at work were lost just before `seq`.
fn entries_lost(c: &Connection, seq: i64) {
    mark_gap(c, seq);
    let since = now_ms().saturating_sub(PAUSE_MS) as i64;
    let _ = c.execute("UPDATE works SET cut = 1 WHERE last_ts >= ?1", [since]);
}

/// The key of the gap in everybody's entries; an agent has one of its own beside it (`gap_of`).
const GAP: &str = "gap_below";

fn gap_of(agent: &str) -> String {
    format!("{GAP}:{agent}")
}

fn gap(c: &Connection, key: &str, seq: i64) {
    let _ = c.execute(
        "INSERT INTO meta(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = max(CAST(value AS INTEGER), ?2)",
        params![key, seq],
    );
}

/// The last gap in what `agent` gets to read.
fn gap_below(c: &Connection, agent: &str) -> i64 {
    c.query_row(
        "SELECT coalesce(max(CAST(value AS INTEGER)), 0) FROM meta WHERE key IN (?1, ?2)",
        [GAP, &gap_of(agent)],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

/// An entry, of `seq, ts, page, kind, action, data`.
fn event_of(r: &rusqlite::Row) -> rusqlite::Result<Event> {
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
            event_of,
        )
        .map_err(|e| e.to_string())?;
    let entries: Vec<Event> = rows.collect::<Result<_, _>>().map_err(|e| e.to_string())?;
    // Incomplete while paused, or when entries after `since` were lost (size / age limits, a full disk),
    // wherever in the journal they were.
    let dropped = (since as i64) < gap_below(&c, agent);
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
        assert_eq!(
            gap_below(&c, "a"),
            7,
            "an earlier gap doesn't hide a later one"
        );
        assert_eq!(first_seq(&c), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A journal of its own, in a folder that goes with it.
    fn fresh(name: &str) -> (Folder, Connection) {
        let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let c = connect(&dir.join(FILE)).unwrap();
        (Folder(dir), c)
    }

    struct Folder(PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn did(agent: &str, ts: u64) -> Entry {
        Entry {
            ts,
            agent: agent.into(),
            ..entry(1)
        }
    }

    /// The pieces of work: whose, how many entries, whether kept.
    fn pieces(c: &Connection) -> Vec<(String, i64, bool)> {
        c.prepare(
            "SELECT agent, (SELECT count(*) FROM entries e WHERE e.agent = w.agent
                 AND e.seq BETWEEN w.first_seq AND w.last_seq), kept FROM works w ORDER BY id",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    /// Whose work has entries missing.
    fn cut(c: &Connection) -> Vec<String> {
        c.prepare("SELECT agent FROM works WHERE cut ORDER BY id")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    fn first_seq(c: &Connection) -> i64 {
        c.query_row("SELECT min(seq) FROM entries", [], |r| r.get(0))
            .unwrap()
    }

    fn count(c: &Connection, agent: &str) -> i64 {
        c.query_row(
            "SELECT count(*) FROM entries WHERE agent = ?1",
            [agent],
            |r| r.get(0),
        )
        .unwrap()
    }

    const T: u64 = 1_800_000_000_000;
    const MINUTE: u64 = 60_000;

    fn piece(agent: &str, n: i64, kept: bool) -> (String, i64, bool) {
        (agent.into(), n, kept)
    }

    #[test]
    fn a_pause_or_a_day_ends_a_piece_of_work() {
        let (_dir, mut c) = fresh("pw-journal-pieces");
        write_batch(
            &mut c,
            &[did("a", T), did("b", T), did("a", T + 29 * MINUTE)],
        )
        .unwrap();
        // In a later batch it is the same work still; half an hour after its last entry it is another.
        write_batch(
            &mut c,
            &[did("a", T + 58 * MINUTE), marker("journal.resumed")],
        )
        .unwrap();
        write_batch(&mut c, &[did("a", T + 88 * MINUTE)]).unwrap();
        assert_eq!(
            pieces(&c),
            [
                piece("a", 3, false),
                piece("b", 1, false),
                piece("a", 1, false)
            ]
        );
        // Without a pause it goes on for a day, and no longer.
        let all: Vec<Entry> = (0..=72).map(|i| did("c", T + i * 20 * MINUTE)).collect();
        write_batch(&mut c, &all).unwrap();
        assert_eq!(
            pieces(&c)[3..],
            [piece("c", 72, false), piece("c", 1, false)]
        );
    }

    #[test]
    fn the_shorter_time_holds() {
        let day = |n: u64| Some(T + n * DAY_MS);
        // Promised, set now: a longer setting gives a journal that counts already no more time, a shorter one less.
        assert_eq!(ends(T, 30, 30), day(30));
        assert_eq!(ends(T, 30, 90), day(30));
        assert_eq!(ends(T, 30, NEVER), day(30));
        assert_eq!(ends(T, 90, 7), day(7));
        assert_eq!(ends(T, NEVER, 7), day(7));
        assert_eq!(ends(T, NEVER, NEVER), None);
        assert_eq!(ends(T, 30, UNKNOWN), None, "the settings aren't known");
    }

    #[test]
    fn a_journal_goes_when_its_time_is_over() {
        let (_dir, mut c) = fresh("pw-journal-age");
        let put = |c: &mut Connection, agent: &str, days: u32| {
            write_batch(c, &[did(agent, T), did(agent, T + MINUTE)]).unwrap();
            c.execute(
                "UPDATE works SET days = ?2 WHERE agent = ?1",
                params![agent, days],
            )
            .unwrap();
        };
        put(&mut c, "month", 30);
        put(&mut c, "kept", 30);
        put(&mut c, "always", NEVER);
        write_batch(&mut c, &[marker("journal.trimmed")]).unwrap();
        c.execute("UPDATE entries SET ts = ?1 WHERE agent = '*'", [T as i64])
            .unwrap();
        keep_in(&mut c, &[2], true, T, 30).unwrap();
        // It counts from the last entry.
        prune(&mut c, T + 30 * DAY_MS, NEVER);
        assert_eq!(pieces(&c).len(), 3);
        prune(&mut c, T + 400 * DAY_MS, UNKNOWN);
        assert_eq!(pieces(&c).len(), 3, "the settings aren't known");
        prune(&mut c, T + 30 * DAY_MS + MINUTE, NEVER);
        assert_eq!(
            pieces(&c),
            [piece("kept", 2, true), piece("always", 2, false)]
        );
        assert_eq!((count(&c, "month"), count(&c, "*")), (0, 1));
        // Its agent alone hears that entries are missing.
        assert_eq!(gap_below(&c, "month"), 3);
        assert_eq!(gap_below(&c, "kept"), 0);
        prune(&mut c, T + 7 * DAY_MS + MINUTE, 7);
        assert_eq!(
            pieces(&c),
            [piece("kept", 2, true)],
            "seven days for all, now"
        );
        assert_eq!(count(&c, "*"), 0);
        // Not kept any longer: its time counts from then on, as the settings say then.
        keep_in(&mut c, &[2], false, T + 100 * DAY_MS, 7).unwrap();
        prune(&mut c, T + 107 * DAY_MS - 1, 30);
        assert_eq!(pieces(&c).len(), 1);
        prune(&mut c, T + 107 * DAY_MS, 30);
        assert_eq!(pieces(&c), []);
    }

    /// A journal of an earlier version has entries and no pieces of work, and so does one that such a version was at
    /// again since.
    #[test]
    fn entries_of_an_earlier_version_get_their_pieces() {
        let (_dir, mut c) = fresh("pw-journal-earlier");
        let earlier = |c: &mut Connection, entries: &[Entry]| {
            for e in entries {
                c.execute(
                    "INSERT INTO entries(ts, agent, kind, data) VALUES (?1, ?2, ?3, ?4)",
                    params![e.ts as i64, e.agent, e.kind, e.data],
                )
                .unwrap();
            }
        };
        let all = [
            did("a", T),
            did("b", T),
            did("a", T + MINUTE),
            did("a", T + DAY_MS),
        ];
        earlier(&mut c, &all);
        assert_eq!(pieces(&c), []);
        adopt(&mut c).unwrap();
        let theirs = [
            piece("a", 2, false),
            piece("a", 1, false),
            piece("b", 1, false),
        ];
        assert_eq!(pieces(&c), theirs);
        let over = over(&c, T + 30 * DAY_MS + MINUTE, NEVER).unwrap();
        assert_eq!(over.len(), 2, "thirty days each, from its last entry");
        // Nothing is taken twice, and what comes next goes on from there.
        adopt(&mut c).unwrap();
        assert_eq!(pieces(&c), theirs);
        write_batch(&mut c, &[did("a", T + DAY_MS + MINUTE)]).unwrap();
        assert_eq!(pieces(&c)[1], piece("a", 2, false));
        // The earlier version again: with the same work, and with another.
        let again = [did("a", T + DAY_MS + 2 * MINUTE), did("b", T + 2 * DAY_MS)];
        earlier(&mut c, &again);
        adopt(&mut c).unwrap();
        assert_eq!(pieces(&c)[1], piece("a", 3, false));
        assert_eq!(pieces(&c)[3..], [piece("b", 1, false)]);
    }

    #[test]
    fn clearing_leaves_what_is_kept_and_what_was_before() {
        let (_dir, mut c) = fresh("pw-journal-clear");
        let from = T + 10 * MINUTE;
        write_batch(
            &mut c,
            &[
                did("a", T),
                did("kept", from),
                did("a", from),
                did("new", from),
            ],
        )
        .unwrap();
        keep_in(&mut c, &[2], true, T, 30).unwrap();
        clear_in(&mut c, from, false).unwrap();
        assert_eq!(pieces(&c), [piece("a", 1, false), piece("kept", 1, true)]);
        assert_eq!(cut(&c), ["a"], "some of its entries are gone");
        assert_eq!(count(&c, "a") + count(&c, "kept") + count(&c, "new"), 2);
        assert_eq!((gap_below(&c, "a"), gap_below(&c, "kept")), (4, 0));
        // What is left counts from where it did, and its next entry finds the end where it is now.
        write_batch(&mut c, &[did("a", T + 35 * MINUTE)]).unwrap();
        assert_eq!(pieces(&c).len(), 3);
        clear_in(&mut c, 0, false).unwrap();
        assert_eq!(pieces(&c), [piece("kept", 1, true)]);
        // Unless what is kept is to go as well.
        clear_in(&mut c, 0, true).unwrap();
        assert_eq!(pieces(&c), []);
    }

    /// Entries that couldn't be written are missing from what was being done then, not from what was over.
    #[test]
    fn lost_entries_are_missing_from_the_work_of_then() {
        let (_dir, mut c) = fresh("pw-journal-lost");
        let now = now_ms();
        write_batch(&mut c, &[did("before", now - 31 * MINUTE)]).unwrap();
        write_batch(&mut c, &[did("a", now - MINUTE), did("b", now)]).unwrap();
        entries_lost(&c, 4);
        assert_eq!(cut(&c), ["a", "b"]);
    }

    /// What was cleared isn't in the files either.
    #[test]
    fn cleared_is_gone_from_the_disk() {
        let (dir, mut c) = fresh("pw-journal-disk");
        let secret = Entry {
            data: r#"{"url":"http://somewhere.test/visited"}"#.into(),
            ..did("a", T)
        };
        write_batch(&mut c, &[secret]).unwrap();
        let held = || {
            std::fs::read_dir(&dir.0).unwrap().any(|f| {
                let bytes = std::fs::read(f.unwrap().path()).unwrap();
                bytes.windows(14).any(|w| w == b"somewhere.test")
            })
        };
        assert!(held());
        clear_in(&mut c, 0, false).unwrap();
        assert!(!held());
    }

    /// The size cap never takes what the user keeps, and what is kept doesn't cost the rest its room.
    #[test]
    fn the_size_cap_leaves_what_is_kept() {
        let (_dir, mut c) = fresh("pw-journal-kept");
        let of = |agent: &str, n: usize| (0..n).map(|_| did(agent, T)).collect::<Vec<_>>();
        write_batch(&mut c, &of("kept", 10_000)).unwrap();
        write_batch(&mut c, &of("a", 10_000)).unwrap();
        keep_in(&mut c, &[1], true, T, 30).unwrap();
        let size: i64 = c
            .query_row(
                "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
                [],
                |r| r.get(0),
            )
            .unwrap();
        cap(&mut c, size as u64 * 6 / 10);
        assert_eq!(count(&c, "a"), 10_000, "its own half is under the cap");
        cap(&mut c, size as u64 * 4 / 10);
        assert_eq!((count(&c, "kept"), count(&c, "a")), (10_000, 9_000));
        assert_eq!(
            pieces(&c),
            [piece("kept", 10_000, true), piece("a", 9_000, false)]
        );
        assert_eq!(gap_below(&c, "a"), 11_001);
        // Nothing but what is kept.
        clear_in(&mut c, 0, false).unwrap();
        cap(&mut c, 1);
        assert_eq!(count(&c, "kept"), 10_000);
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
        cap(&mut c, 1_000_000);
        let after = rows(&c);
        assert!(
            after < before && after >= before * 8 / 10,
            "{before} → {after}"
        );
        assert_eq!(gap_below(&c, "a"), first_seq(&c));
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
