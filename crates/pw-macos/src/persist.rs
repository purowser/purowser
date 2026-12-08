//! Session saving. The main thread only snapshots (cheap); a dedicated writer thread does the file IO
//! (rule: no file IO on the main thread). Snapshots are taken every second and written only when they change.

use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2_foundation::NSTimer;
use pw_core::session::{self, Session};

enum Job {
    Write(Vec<u8>),
    /// Write (if given) and acknowledge whether the session on disk is current; used on quit.
    Flush(Option<Vec<u8>>, mpsc::Sender<bool>),
}

pub struct Saver {
    tx: mpsc::Sender<Job>,
    /// The last snapshot sent to the writer (not necessarily on disk: see `failed`).
    last: Vec<u8>,
    /// The writer's last write failed: the next snapshot is sent even if it didn't change.
    failed: Arc<AtomicBool>,
}

impl Saver {
    pub fn start(dir: PathBuf) -> Self {
        let (tx, rx) = mpsc::channel::<Job>();
        let failed = Arc::new(AtomicBool::new(false));
        let writer_failed = failed.clone();
        std::thread::Builder::new()
            .name("pw-session-writer".into())
            .spawn(move || {
                let write = |bytes: &[u8]| {
                    let result = session::save(&dir, bytes);
                    if let Err(e) = &result {
                        eprintln!("purowser: saving the session failed: {e}");
                    }
                    writer_failed.store(result.is_err(), Ordering::SeqCst);
                };
                while let Ok(job) = rx.recv() {
                    // Coalesce: only the newest pending snapshot matters.
                    let mut job = job;
                    while let Ok(next) = rx.try_recv() {
                        if let Job::Write(_) = job {
                            job = next;
                        } else {
                            break;
                        }
                    }
                    match job {
                        Job::Write(bytes) => write(&bytes),
                        Job::Flush(bytes, ack) => {
                            if let Some(bytes) = bytes {
                                write(&bytes);
                            }
                            let _ = ack.send(!writer_failed.load(Ordering::SeqCst));
                        }
                    }
                }
            })
            .expect("session writer thread");
        Self {
            tx,
            last: Vec::new(),
            failed,
        }
    }

    /// Sends the snapshot to the writer if it changed since the last one.
    fn offer(&mut self, bytes: Vec<u8>) {
        if bytes != self.last || self.failed.load(Ordering::SeqCst) {
            self.last = bytes.clone();
            let _ = self.tx.send(Job::Write(bytes));
        }
    }

    /// Final save on quit: waits (bounded) for the writer so the last state reaches the disk.
    fn flush(&mut self, bytes: Vec<u8>) -> bool {
        let (ack_tx, ack_rx) = mpsc::channel();
        let changed = (bytes != self.last || self.failed.load(Ordering::SeqCst)).then_some(bytes);
        if let Some(bytes) = &changed {
            self.last = bytes.clone();
        }
        let _ = self.tx.send(Job::Flush(changed, ack_tx));
        ack_rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false)
    }
}

/// The current session across all windows (human tabs only).
pub fn snapshot() -> Vec<u8> {
    let windows = crate::app::with_state(|s| s.windows.clone()).unwrap_or_default();
    let states = windows
        .iter()
        .filter_map(|w| w.try_borrow().ok().and_then(|w| w.snapshot()))
        .collect();
    Session::new(states).to_json()
}

/// The small stores saved when they change: history, the origins list, site notes, settings, the waits sites earned.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Store {
    History,
    Origins,
    Notes,
    Settings,
    SiteWaits,
}

impl Store {
    const ALL: [Store; 5] = [
        Store::History,
        Store::Origins,
        Store::Notes,
        Store::Settings,
        Store::SiteWaits,
    ];

    fn save(self, dir: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
        match self {
            Store::History => pw_core::history::History::save_bytes(dir, bytes),
            Store::Origins => pw_core::origins::Origins::save_bytes(dir, bytes),
            Store::Notes => pw_core::site_notes::SiteNotes::save_bytes(dir, bytes),
            Store::Settings => pw_core::settings::Settings::save_bytes(dir, bytes),
            Store::SiteWaits => pw_core::site_waits::SiteWaits::save_bytes(dir, bytes),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Store::History => "history",
            Store::Origins => "origins",
            Store::Notes => "site notes",
            Store::Settings => "settings",
            Store::SiteWaits => "site waits",
        }
    }

    /// Its latest bytes and profile, if it changed since the last save (main thread).
    fn take_dirty(self) -> Option<(Vec<u8>, PathBuf)> {
        // Serialized only when it changed: this runs every second.
        if self == Store::SiteWaits {
            // The profile first: taking the bytes clears their changed flag.
            let dir = crate::app::with_state(|s| s.profile.dir().to_path_buf())?;
            return crate::control::site_waits_to_save().map(|bytes| (bytes, dir));
        }
        crate::app::with_state(|s| {
            let bytes = match self {
                Store::History if std::mem::take(&mut s.history_dirty) => s.history.to_json(),
                Store::Origins if std::mem::take(&mut s.origins_dirty) => s.origins.to_json(),
                Store::Notes if std::mem::take(&mut s.site_notes_dirty) => s.site_notes.to_json(),
                Store::Settings if std::mem::take(&mut s.settings_dirty) => s.settings.to_json(),
                _ => return None,
            };
            Some((bytes, s.profile.dir().to_path_buf()))
        })
        .flatten()
    }

    fn mark_dirty(self) {
        crate::app::with_state(|s| match self {
            Store::History => s.history_dirty = true,
            Store::Origins => s.origins_dirty = true,
            Store::Notes => s.site_notes_dirty = true,
            Store::Settings => s.settings_dirty = true,
            Store::SiteWaits => crate::control::site_waits_unsaved(),
        });
    }
}

enum StoreJob {
    Save(Store, PathBuf, Vec<u8>),
    /// Answered once everything sent before it is written.
    Drain(mpsc::Sender<()>),
}

/// A store whose last write failed: saved again on the next tick.
static RETRY: [AtomicBool; Store::ALL.len()] = [const { AtomicBool::new(false) }; Store::ALL.len()];

/// One writer for the small stores, in order: an older snapshot can't land after a newer one (a thread per change
/// could), and of several pending snapshots of a store only the newest is written.
fn store_writer() -> &'static std::sync::Mutex<mpsc::Sender<StoreJob>> {
    static WRITER: std::sync::OnceLock<std::sync::Mutex<mpsc::Sender<StoreJob>>> =
        std::sync::OnceLock::new();
    WRITER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<StoreJob>();
        std::thread::Builder::new()
            .name("pw-store-writer".into())
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    let mut jobs = vec![job];
                    jobs.extend(rx.try_iter());
                    let mut latest: Vec<(Store, PathBuf, Vec<u8>)> = vec![];
                    let mut drains = vec![];
                    for job in jobs {
                        match job {
                            StoreJob::Save(store, dir, bytes) => {
                                latest.retain(|(s, _, _)| *s != store);
                                latest.push((store, dir, bytes));
                            }
                            StoreJob::Drain(ack) => drains.push(ack),
                        }
                    }
                    for (store, dir, bytes) in latest {
                        if let Err(e) = store.save(&dir, &bytes) {
                            crate::log::log(format!("saving {} failed: {e}", store.name()));
                            RETRY[store as usize].store(true, Ordering::SeqCst);
                        }
                    }
                    for ack in drains {
                        let _ = ack.send(());
                    }
                }
            })
            .expect("store writer thread");
        std::sync::Mutex::new(tx)
    })
}

fn send_store(job: StoreJob) {
    let _ = store_writer()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .send(job);
}

pub fn install() {
    let tick = RcBlock::new(|_t: NonNull<NSTimer>| {
        let bytes = snapshot();
        crate::app::with_state(|s| s.saver.offer(bytes));
        // Small stores: serialized on main (small), written in order by one writer when they changed.
        for store in Store::ALL {
            if RETRY[store as usize].swap(false, Ordering::SeqCst) {
                store.mark_dirty();
            }
            if let Some((bytes, dir)) = store.take_dirty() {
                send_store(StoreJob::Save(store, dir, bytes));
            }
        }
    });
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(1.0, true, &tick) };
}

pub fn flush_on_quit() {
    let bytes = snapshot();
    if crate::app::with_state(|s| s.saver.flush(bytes)) == Some(false) {
        eprintln!("purowser: the session may not be saved: the last write failed or didn't finish");
    }
    // What changed in the last second, after what the writer still has: in order, waited for (bounded).
    for store in Store::ALL {
        if let Some((bytes, dir)) = store.take_dirty() {
            send_store(StoreJob::Save(store, dir, bytes));
        }
    }
    let (ack, done) = mpsc::channel();
    send_store(StoreJob::Drain(ack));
    if done.recv_timeout(Duration::from_secs(2)).is_err() {
        eprintln!(
            "purowser: history, origins or site notes may not be saved: the writer didn't finish"
        );
    }
}
