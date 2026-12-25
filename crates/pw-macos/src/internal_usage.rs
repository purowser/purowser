//! `purowser://usage`: what all of Purowser uses on the Mac. The page asks for a sample each second while it is in
//! front: each process's memory now and its CPU time and disk bytes so far, with the time of the sample. It works out
//! the rates itself from two samples, over the processes in both, so this side keeps nothing between requests (two
//! such pages don't disturb each other). The space the profile's files take is measured on a thread of its own, at
//! most every `SPACE_EVERY` (the caches can be many files); a sample carries the last measure, none until there is one.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use objc2_foundation::NSBundle;

const SPACE_EVERY: Duration = Duration::from_secs(10);
/// Subfolders of a WebKit store that are caches (copies of what sites sent), not what sites keep.
const STORE_CACHES: &[&str] = &["NetworkCache", "MediaCache"];

/// Samples answered so far (a test build's look).
static SAMPLES: AtomicU64 = AtomicU64::new(0);
static SPACE: Mutex<Option<(Space, Instant)>> = Mutex::new(None);
static MEASURING: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Default)]
struct Space {
    profile: u64,
    website: u64,
    caches: u64,
    app: u64,
}

/// Where the profile's things are: its folder, its WebKit store (site data and its caches, outside the profile), the
/// app's own caches, and the app.
struct Places {
    profile: Option<PathBuf>,
    store: Option<PathBuf>,
    caches: Option<PathBuf>,
    app: Option<PathBuf>,
}

pub fn strings() -> serde_json::Value {
    use pw_i18n as l;
    serde_json::json!({
        "lang": l::LANGUAGE_CODE(),
        "title": l::USAGE_TITLE(),
        "lede": l::USAGE_LEDE(),
        "memory": l::USAGE_MEMORY(),
        "memory_sub": l::USAGE_MEMORY_SUB(),
        "cpu": l::USAGE_CPU(),
        "cpu_sub": l::USAGE_CPU_SUB(),
        "disk": l::USAGE_DISK(),
        "disk_sub": l::USAGE_DISK_SUB(),
        "measuring": l::USAGE_MEASURING(),
        "rate": l::USAGE_RATE(),
        "now": l::USAGE_NOW(),
        "ago": l::USAGE_AGO(),
        "parts": l::USAGE_PARTS(),
        "col_memory": l::USAGE_COL_MEMORY(),
        "col_cpu": l::USAGE_COL_CPU(),
        "col_disk": l::USAGE_COL_DISK(),
        "part_app": l::USAGE_PART_APP(),
        "part_app_what": l::USAGE_PART_APP_WHAT(),
        "part_pages": l::USAGE_PART_PAGES(),
        "part_pages_what": l::USAGE_PART_PAGES_WHAT(),
        "part_network": l::USAGE_PART_NETWORK(),
        "part_network_what": l::USAGE_PART_NETWORK_WHAT(),
        "part_graphics": l::USAGE_PART_GRAPHICS(),
        "part_graphics_what": l::USAGE_PART_GRAPHICS_WHAT(),
        "part_helpers": l::USAGE_PART_HELPERS(),
        "part_helpers_what": l::USAGE_PART_HELPERS_WHAT(),
        "space": l::USAGE_SPACE(),
        "space_profile": l::USAGE_SPACE_PROFILE(),
        "space_profile_what": l::USAGE_SPACE_PROFILE_WHAT(),
        "space_website": l::USAGE_SPACE_WEBSITE(),
        "space_website_what": l::USAGE_SPACE_WEBSITE_WHAT(),
        "space_caches": l::USAGE_SPACE_CACHES(),
        "space_caches_what": l::USAGE_SPACE_CACHES_WHAT(),
        "space_app": l::USAGE_SPACE_APP(),
        "space_app_what": l::USAGE_SPACE_APP_WHAT(),
        "space_total": l::USAGE_SPACE_TOTAL(),
        "space_note": l::USAGE_SPACE_NOTE(),
    })
}

pub fn post(route: &str, _body: &serde_json::Value) -> Option<serde_json::Value> {
    match route {
        "sample" => Some(sample()),
        _ => None,
    }
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
/// Samples answered so far.
pub fn samples() -> u64 {
    SAMPLES.load(Ordering::Relaxed)
}

fn sample() -> serde_json::Value {
    SAMPLES.fetch_add(1, Ordering::Relaxed);
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let at = EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0;
    let processes: Vec<serde_json::Value> = crate::metrics::processes()
        .into_iter()
        .map(|p| {
            serde_json::json!({
                "pid": p.pid,
                "kind": p.kind,
                "memory": p.memory,
                "cpu": p.cpu.as_nanos() as u64,
                "read": p.read,
                "written": p.written,
            })
        })
        .collect();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    serde_json::json!({
        "at": at,
        "cores": cores,
        "processes": processes,
        "space": space(),
    })
}

/// The last measure of the space on disk; a new one starts on its own thread once that is `SPACE_EVERY` old.
fn space() -> Option<serde_json::Value> {
    let last = SPACE.lock().ok().and_then(|s| *s);
    let stale = last.is_none_or(|(_, at)| at.elapsed() >= SPACE_EVERY);
    if stale && !MEASURING.swap(true, Ordering::SeqCst) {
        let places = places();
        let started = std::thread::Builder::new()
            .name("usage-space".into())
            .spawn(move || {
                let space = measure(&places);
                if let Ok(mut s) = SPACE.lock() {
                    *s = Some((space, Instant::now()));
                }
                MEASURING.store(false, Ordering::SeqCst);
            });
        if started.is_err() {
            MEASURING.store(false, Ordering::SeqCst);
        }
    }
    last.map(|(s, _)| {
        serde_json::json!({
            "profile": s.profile,
            "website": s.website,
            "caches": s.caches,
            "app": s.app,
        })
    })
}

fn places() -> Places {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let bundle_id = NSBundle::mainBundle()
        .bundleIdentifier()
        .map(|id| id.to_string());
    let (profile, store_id) = crate::app::with_state(|s| {
        (
            s.profile.dir().to_path_buf(),
            pw_core::profile::format_uuid(&s.profile.store_id()).to_lowercase(),
        )
    })
    .unzip();
    let store = match (&home, &bundle_id, store_id) {
        (Some(home), Some(id), Some(store)) => {
            Some(home.join(format!("Library/WebKit/{id}/WebsiteDataStore/{store}")))
        }
        _ => None,
    };
    let caches = match (&home, &bundle_id) {
        (Some(home), Some(id)) => Some(home.join(format!("Library/Caches/{id}"))),
        _ => None,
    };
    // The bundle, when the app runs from one (Contents/MacOS/purowser).
    let app = std::env::current_exe().ok().and_then(|exe| {
        let bundle = exe.parent()?.parent()?.parent()?.to_path_buf();
        bundle
            .extension()
            .is_some_and(|e| e == "app")
            .then_some(bundle)
    });
    Places {
        profile,
        store,
        caches,
        app,
    }
}

fn measure(places: &Places) -> Space {
    let size = |p: &Option<PathBuf>| p.as_deref().map_or(0, on_disk);
    let store = size(&places.store);
    let store_caches: u64 = places.store.as_deref().map_or(0, |store| {
        STORE_CACHES
            .iter()
            .map(|name| on_disk(&store.join(name)))
            .sum()
    });
    Space {
        profile: size(&places.profile),
        website: store.saturating_sub(store_caches),
        caches: store_caches + size(&places.caches),
        app: size(&places.app),
    }
}

/// The space a folder's files take on disk (their allocated blocks), links not followed.
fn on_disk(root: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let mut total = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        // io-ok: on the measuring thread of its own (`space`), never the main thread
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            total += meta.blocks() * 512;
            if meta.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    total
}
