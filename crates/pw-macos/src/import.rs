//! Settings → Import: the bookmarks and the history of another browser's profile on this Mac (the Chromium family:
//! each keeps them in its folder under Application Support), read off the main thread and added to the profile's.
//! Nothing is taken that is here already; nothing of the other browser changes. Passwords come from an export file
//! instead (the Passwords page): another browser's saved passwords are sealed with its own key.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use pw_core::import::{self, Mark, Visited};

/// The browsers looked for: their name, and their folder under Application Support.
const BROWSERS: &[(&str, &str)] = &[
    ("Google Chrome", "Google/Chrome"),
    ("Brave", "BraveSoftware/Brave-Browser"),
    ("Microsoft Edge", "Microsoft Edge"),
    ("Arc", "Arc/User Data"),
    ("Vivaldi", "Vivaldi"),
    ("Chromium", "Chromium"),
];

/// The most history pages read from one profile: the latest.
const MAX_PAGES: usize = 5_000;

/// A profile another browser keeps.
#[derive(Debug, Clone)]
pub struct Source {
    /// What the page asks to import (`<browser>/<profile folder>`).
    pub id: String,
    /// "Google Chrome — Person 1".
    pub label: String,
    dir: PathBuf,
}

/// What an import did, or why it didn't.
#[derive(Debug, Clone)]
pub enum Outcome {
    Running,
    Done { bookmarks: usize, pages: usize },
    Failed(String),
}

thread_local! {
    /// The imports of this session, by source.
    static OUTCOMES: RefCell<HashMap<String, Outcome>> = RefCell::new(HashMap::new());
}

/// Where the browsers keep their folders: Application Support (a test build may point elsewhere).
fn root() -> Option<PathBuf> {
    #[cfg(feature = "test-hooks")]
    if let Some(r) = std::env::var_os("PUROWSER_TEST_IMPORT_ROOT") {
        return Some(PathBuf::from(r));
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
}

/// The profiles on this Mac that have bookmarks or a history, each browser's in its own order.
pub fn sources() -> Vec<Source> {
    let Some(root) = root() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, folder) in BROWSERS {
        let base = root.join(folder);
        // io-ok: a few folders listed when the settings page draws; the files themselves are read off the main thread.
        let Ok(entries) = std::fs::read_dir(&base) else {
            continue;
        };
        // io-ok: as above, one small file.
        let names = std::fs::read(base.join("Local State"))
            .map(|b| import::profile_names(&b))
            .unwrap_or_default();
        let mut found: Vec<(String, PathBuf)> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("Bookmarks").is_file() || p.join("History").is_file())
            .filter_map(|p| Some((p.file_name()?.to_string_lossy().into_owned(), p)))
            .collect();
        found.sort_by_key(|(dir, _)| (dir != "Default", dir.clone()));
        for (dir, path) in found {
            let profile = names.get(&dir).cloned().unwrap_or_else(|| dir.clone());
            out.push(Source {
                id: format!("{folder}/{dir}"),
                label: format!("{name} — {profile}"),
                dir: path,
            });
        }
    }
    out
}

/// The import of `id` as the page shows it.
pub fn outcome(id: &str) -> Option<Outcome> {
    OUTCOMES.with(|o| o.borrow().get(id).cloned())
}

/// Starts importing the profile `id`: read on a thread of its own, added on the main thread; the settings page hears
/// when it is done. False when there is no such profile, or it is being imported.
pub fn start(id: &str) -> bool {
    let Some(source) = sources().into_iter().find(|s| s.id == id) else {
        return false;
    };
    if matches!(outcome(id), Some(Outcome::Running)) {
        return false;
    }
    OUTCOMES.with(|o| o.borrow_mut().insert(id.to_string(), Outcome::Running));
    let id = id.to_string();
    std::thread::spawn(move || {
        let read = read(&source);
        dispatch2::DispatchQueue::main().exec_async(move || {
            let outcome = match read {
                Ok((marks, pages)) => add(marks, pages),
                Err(why) => Outcome::Failed(why),
            };
            OUTCOMES.with(|o| o.borrow_mut().insert(id, outcome));
            crate::internal_pages::changed("settings");
        });
    });
    true
}

/// The profile's bookmarks and its latest history pages (thread).
fn read(source: &Source) -> Result<(Vec<Mark>, Vec<Visited>), String> {
    // io-ok: the import's own thread.
    let marks = match std::fs::read(source.dir.join("Bookmarks")) {
        Ok(bytes) => import::chromium_bookmarks(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.to_string()),
    };
    let pages = if source.dir.join("History").is_file() {
        history(&source.dir)?
    } else {
        Vec::new()
    };
    Ok((marks, pages))
}

/// The latest pages of a profile's `History`, read from a copy (the browser may be open and holding the file).
fn history(dir: &std::path::Path) -> Result<Vec<Visited>, String> {
    let copy = std::env::temp_dir().join(format!("purowser-import-{}", std::process::id()));
    // io-ok: the import's own thread, as everything here.
    std::fs::create_dir_all(&copy).map_err(|e| e.to_string())?;
    let db = copy.join("History");
    let result = (|| {
        // io-ok: the import's thread.
        std::fs::copy(dir.join("History"), &db).map_err(|e| e.to_string())?;
        // Pages the browser has written but not yet moved into the file itself.
        if dir.join("History-wal").is_file() {
            // io-ok: the import's thread.
            std::fs::copy(dir.join("History-wal"), copy.join("History-wal"))
                .map_err(|e| e.to_string())?;
        }
        let conn = rusqlite::Connection::open_with_flags(
            &db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| e.to_string())?;
        let mut q = conn
            .prepare(
                "SELECT url, title, visit_count, last_visit_time FROM urls WHERE hidden = 0 \
                 ORDER BY last_visit_time DESC LIMIT ?1",
            )
            .map_err(|e| e.to_string())?;
        let rows = q
            .query_map([MAX_PAGES as i64], |r| {
                Ok(Visited {
                    url: r.get::<_, String>(0)?,
                    title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    visits: r.get::<_, i64>(2)?.clamp(0, u32::MAX as i64) as u32,
                    last_visit: import::chromium_time(r.get::<_, i64>(3)?),
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())
    })();
    // io-ok: the import's thread.
    let _ = std::fs::remove_dir_all(&copy);
    result
}

/// Adds what was read to the profile (main thread): bookmarks not there yet at the end of the list, pages into the
/// history.
fn add(marks: Vec<Mark>, pages: Vec<Visited>) -> Outcome {
    let mut bookmarks = 0;
    if !marks.is_empty() {
        crate::app::edit_bookmarks(|b| {
            for m in &marks {
                if b.add(&m.url, &m.title) {
                    bookmarks += 1;
                }
            }
            bookmarks > 0
        });
    }
    let pages = crate::app::with_state(|s| {
        let added = s.history.import(&pages);
        s.history_dirty |= added > 0 || !pages.is_empty();
        added
    })
    .unwrap_or(0);
    Outcome::Done { bookmarks, pages }
}
