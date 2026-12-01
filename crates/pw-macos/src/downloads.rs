//! The user's downloads in this app session, for the downloads panel. `DownloadDelegate` reports here directly,
//! so a download keeps its row after its tab closes. Agents' downloads (into their own folders, or an agent's
//! `net.save`) never appear. The list lives in memory only.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::time::Instant;

use objc2::Message;
use objc2::rc::Retained;
use objc2_foundation::NSProgressReporting;
use objc2_web_kit::WKDownload;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Running,
    Done,
    Failed(String),
    Cancelled,
}

struct Entry {
    id: u64,
    path: PathBuf,
    /// Where it is written until it finishes (`<name>.download`).
    partial: PathBuf,
    /// WebKit's resume data after a failure: Resume goes on from the partial file.
    resume: Option<Retained<objc2_foundation::NSData>>,
    state: State,
    /// Held while it runs: its progress, and cancelling it.
    download: Option<Retained<WKDownload>>,
    /// Bytes received and expected (-1 when the server didn't say).
    received: i64,
    total: i64,
    /// The last speed sample (when, bytes) and the smoothed speed in bytes per second.
    sample: Option<(Instant, i64)>,
    speed: f64,
    /// From a private window: leaves the list when the last private window closes (D-43).
    private: bool,
}

/// What the panel shows for one download.
#[derive(Clone, Debug)]
pub struct Row {
    pub id: u64,
    pub path: PathBuf,
    pub state: State,
    /// Failed, with what Resume needs.
    pub resumable: bool,
    pub received: i64,
    pub total: i64,
    pub speed: f64,
}

impl Row {
    pub fn name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

thread_local! {
    static LIST: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u64> = const { Cell::new(1) };
    /// How the last download ended, until the user opens the panel (the downloads button shows it).
    static UNSEEN: Cell<Option<Ended>> = const { Cell::new(None) };
    /// Refreshes the downloads buttons' progress while something runs.
    static TICKER: RefCell<Option<Retained<objc2_foundation::NSTimer>>> = const { RefCell::new(None) };
}

/// How a download ended, for the downloads button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    Done,
    Failed,
}

/// What the downloads button shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub active: usize,
    /// The running downloads' bytes so far over their total; `None` while one of them didn't say its size.
    pub fraction: Option<f64>,
    pub unseen: Option<Ended>,
}

/// The progress refresh rate of the downloads buttons while something downloads.
const TICK: f64 = 0.25;

pub fn summary() -> Summary {
    LIST.with(|l| {
        let mut l = l.borrow_mut();
        let (mut active, mut received, mut total, mut known) = (0, 0i64, 0i64, true);
        for e in l.iter_mut().filter(|e| e.state == State::Running) {
            sample(e);
            active += 1;
            received += e.received.max(0);
            if e.total > 0 {
                total += e.total;
            } else {
                known = false;
            }
        }
        Summary {
            active,
            fraction: (active > 0 && known && total > 0)
                .then(|| (received as f64 / total as f64).clamp(0.0, 1.0)),
            unseen: UNSEEN.with(|u| u.get()),
        }
    })
}

/// The user opened the panel: the buttons stop showing how the last download ended.
pub fn mark_seen() {
    if UNSEEN.with(|u| u.take()).is_some() {
        // Later: the window whose button opened the panel is busy with that click now.
        crate::window::defer(crate::app::refresh_download_badges);
    }
}

/// Runs while something downloads, and stops itself after the last one ends.
fn ensure_ticker() {
    TICKER.with(|t| {
        if t.borrow().is_some() {
            return;
        }
        let block = block2::RcBlock::new(|_t: std::ptr::NonNull<objc2_foundation::NSTimer>| {
            crate::app::refresh_download_badges();
            if active() == 0 {
                TICKER.with(|t| {
                    if let Some(timer) = t.borrow_mut().take() {
                        timer.invalidate();
                    }
                });
            }
        });
        *t.borrow_mut() = Some(unsafe {
            objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(
                TICK, true, &block,
            )
        });
    });
}

/// A download from one of the user's tabs began, into `path`.
pub fn started(download: &WKDownload, path: &Path, partial: &Path) -> u64 {
    let id = NEXT.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    });
    LIST.with(|l| {
        l.borrow_mut().push(Entry {
            id,
            path: path.to_path_buf(),
            partial: partial.to_path_buf(),
            resume: None,
            state: State::Running,
            download: Some(download.retain()),
            received: 0,
            total: -1,
            sample: None,
            speed: 0.0,
            private: unsafe { download.webView() }
                .is_some_and(|w| unsafe { !w.configuration().websiteDataStore().isPersistent() }),
        })
    });
    ensure_ticker();
    changed();
    id
}

/// It finished, under its final name (`path`).
pub fn finished(id: u64, path: &Path) {
    update(id, |e| {
        e.path = path.to_path_buf();
        sample(e);
        if e.total > 0 {
            e.received = e.total;
        }
        e.state = State::Done;
        e.download = None;
    });
    UNSEEN.with(|u| u.set(Some(Ended::Done)));
}

/// It failed; with `resume` (WebKit's resume data, for a server that accepts ranges), Resume can go on.
pub fn failed(id: u64, message: &str, resume: Option<Retained<objc2_foundation::NSData>>) {
    update(id, |e| {
        // A cancel also ends in a failure: it stays a cancel.
        if e.state == State::Running {
            e.state = State::Failed(message.to_string());
            e.resume = resume;
            UNSEEN.with(|u| u.set(Some(Ended::Failed)));
        }
        e.download = None;
    });
}

/// Resume: the failed download goes on from its partial file.
pub fn resume(id: u64) -> bool {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return false;
    };
    let mut job = None;
    update(id, |e| {
        if matches!(e.state, State::Failed(_))
            && let Some(data) = e.resume.take()
        {
            job = Some((data, e.path.clone(), e.partial.clone()));
        }
    });
    let Some((data, path, partial)) = job else {
        return false;
    };
    crate::requests::resume_download(mtm, id, &data, path, partial)
}

/// A resumed download started again.
pub fn resumed(id: u64, download: &WKDownload) {
    update(id, |e| {
        e.state = State::Running;
        e.download = Some(download.retain());
        e.sample = None;
        e.speed = 0.0;
    });
    ensure_ticker();
}

/// Stops a running download and removes what it had written (off the main thread).
pub fn cancel(id: u64) {
    let mut partial = None;
    update(id, |e| {
        if e.state != State::Running {
            return;
        }
        if let Some(d) = e.download.take() {
            unsafe { d.cancel(None) };
        }
        e.state = State::Cancelled;
        partial = Some(e.partial.clone());
    });
    if let Some(path) = partial {
        std::thread::spawn(move || {
            let _ = std::fs::remove_file(&path); // io-ok: a background thread
        });
    }
}

/// The last private window closed: its downloads leave the list (the files stay where they were saved). One still
/// running stays until it ends.
pub fn forget_private() {
    LIST.with(|l| {
        l.borrow_mut()
            .retain(|e| !e.private || matches!(e.state, State::Running))
    });
    changed();
}

pub fn active() -> usize {
    LIST.with(|l| {
        l.borrow()
            .iter()
            .filter(|e| e.state == State::Running)
            .count()
    })
}

/// The downloads, newest first, with fresh progress for the running ones.
pub fn rows() -> Vec<Row> {
    LIST.with(|l| {
        let mut l = l.borrow_mut();
        l.iter_mut()
            .rev()
            .map(|e| {
                sample(e);
                Row {
                    id: e.id,
                    path: e.path.clone(),
                    state: e.state.clone(),
                    resumable: matches!(e.state, State::Failed(_)) && e.resume.is_some(),
                    received: e.received,
                    total: e.total,
                    speed: e.speed,
                }
            })
            .collect()
    })
}

pub fn path_of(id: u64) -> Option<PathBuf> {
    LIST.with(|l| {
        l.borrow()
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.path.clone())
    })
}

/// Reads a running download's progress and updates its speed (smoothed over samples at least 0.4 s apart).
fn sample(e: &mut Entry) {
    let Some(d) = &e.download else { return };
    let progress = d.progress();
    e.received = progress.completedUnitCount();
    e.total = progress.totalUnitCount();
    let now = Instant::now();
    match e.sample {
        Some((t, bytes)) if now.duration_since(t).as_secs_f64() >= 0.4 => {
            let rate = (e.received - bytes).max(0) as f64 / now.duration_since(t).as_secs_f64();
            e.speed = if e.speed == 0.0 {
                rate
            } else {
                0.7 * e.speed + 0.3 * rate
            };
            e.sample = Some((now, e.received));
        }
        None => e.sample = Some((now, e.received)),
        _ => {}
    }
}

fn update(id: u64, f: impl FnOnce(&mut Entry)) {
    LIST.with(|l| {
        if let Some(e) = l.borrow_mut().iter_mut().find(|e| e.id == id) {
            f(e);
        }
    });
    changed();
}

/// The panel (when open) and the downloads buttons follow.
fn changed() {
    crate::window::defer(|| {
        crate::downloads_panel::changed();
        crate::app::refresh_download_badges();
    });
}
