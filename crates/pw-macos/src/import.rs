//! Settings → Import: the bookmarks and the history of another browser's profile on this Mac (the Chromium family
//! and Firefox: each keeps them in its folder under Application Support), read off the main thread and added to the
//! profile's.
//! Nothing is taken that is here already; nothing of the other browser changes. Passwords come from an export file
//! instead (the Passwords page): another browser's saved passwords are sealed with its own key.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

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

/// How long the profiles found are known without looking again: the settings page asks for them with every change
/// it shows.
const SOURCES_KEEP: Duration = Duration::from_secs(10);

/// The number of the next import's folder for its copies: each has its own (two may run at once).
static COPIES: AtomicU64 = AtomicU64::new(0);

/// A profile another browser keeps.
#[derive(Debug, Clone)]
pub struct Source {
    /// What the page asks to import (`<browser>/<profile folder>`).
    pub id: String,
    /// "Google Chrome — Person 1".
    pub label: String,
    dir: PathBuf,
    /// A Firefox profile (`places.sqlite`), else a Chromium one.
    firefox: bool,
}

/// What an import did, or why it didn't.
#[derive(Debug, Clone)]
pub enum Outcome {
    Running,
    Done {
        bookmarks: usize,
        pages: usize,
    },
    Failed(String),
    /// Undone: what was taken away.
    Undone {
        bookmarks: usize,
        pages: usize,
    },
}

/// The mark an import of the profile `id` leaves on what it adds (the same for every import of that profile, so an
/// undo takes away what any of them added and the user left as it was): FNV-1a of the id, never 0.
pub fn import_id(id: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in id.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h.max(1)
}

/// Whether an import of the profile `id` added bookmarks or pages that are still here as it added them.
pub fn undoable(id: &str) -> bool {
    let mark = import_id(id);
    crate::app::with_state(|s| s.bookmarks.has_import(mark) || s.history.has_import(mark))
        .unwrap_or(false)
}

/// Takes away what imports of the profile `id` added and the user hasn't changed or visited since; the settings
/// page hears how much. False when there was nothing to take away, or it is being imported.
pub fn undo(id: &str) -> bool {
    if matches!(outcome(id), Some(Outcome::Running)) || !undoable(id) {
        return false;
    }
    let mark = import_id(id);
    let mut bookmarks = 0;
    crate::app::edit_bookmarks(|b| {
        bookmarks = b.undo_import(mark);
        bookmarks > 0
    });
    let pages = crate::app::with_state(|s| {
        let gone = s.history.undo_import(mark);
        s.history_dirty |= gone > 0;
        gone
    })
    .unwrap_or(0);
    OUTCOMES.with(|o| {
        o.borrow_mut()
            .insert(id.to_string(), Outcome::Undone { bookmarks, pages })
    });
    crate::internal_pages::changed("settings");
    true
}

thread_local! {
    /// The imports of this session, by source.
    static OUTCOMES: RefCell<HashMap<String, Outcome>> = RefCell::new(HashMap::new());
    /// The profiles found last, and when (`SOURCES_KEEP`).
    static FOUND: RefCell<Option<(Instant, Vec<Source>)>> = const { RefCell::new(None) };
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
    let known = FOUND.with(|f| {
        f.borrow()
            .as_ref()
            .filter(|(at, _)| at.elapsed() < SOURCES_KEEP)
            .map(|(_, found)| found.clone())
    });
    if let Some(found) = known {
        return found;
    }
    let found = find_sources();
    FOUND.with(|f| *f.borrow_mut() = Some((Instant::now(), found.clone())));
    found
}

fn find_sources() -> Vec<Source> {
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
                firefox: false,
            });
        }
    }
    // Firefox: the profiles its `profiles.ini` lists that have their places.
    let base = root.join("Firefox");
    // io-ok: one small file, when the settings page draws.
    if let Ok(ini) = std::fs::read_to_string(base.join("profiles.ini")) {
        for p in import::firefox_profiles(&ini) {
            let dir = if p.relative {
                base.join(&p.path)
            } else {
                PathBuf::from(&p.path)
            };
            if dir.join("places.sqlite").is_file() {
                let name = if p.name.is_empty() {
                    p.path.clone()
                } else {
                    p.name
                };
                out.push(Source {
                    id: format!("Firefox/{}", p.path),
                    label: format!("Firefox — {name}"),
                    dir,
                    firefox: true,
                });
            }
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
                Ok((marks, pages)) => add(marks, pages, import_id(&id)),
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
    if source.firefox {
        return with_copy(&source.dir, "places.sqlite", |db| {
            Ok((
                firefox_marks(db)?,
                latest(db, FIREFOX_PAGES, import::firefox_time)?,
            ))
        });
    }
    // io-ok: the import's own thread.
    let marks = match std::fs::read(source.dir.join("Bookmarks")) {
        Ok(bytes) => import::chromium_bookmarks(&bytes)?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.to_string()),
    };
    let pages = if source.dir.join("History").is_file() {
        with_copy(&source.dir, "History", |db| {
            latest(db, CHROMIUM_PAGES, import::chromium_time)
        })?
    } else {
        Vec::new()
    };
    Ok((marks, pages))
}

/// A Chromium history's latest pages, not hidden.
const CHROMIUM_PAGES: &str = "SELECT url, title, visit_count, last_visit_time FROM urls WHERE hidden = 0 \
                              ORDER BY last_visit_time DESC LIMIT ?1";
/// A Firefox history's latest pages, not hidden and visited.
const FIREFOX_PAGES: &str = "SELECT url, title, visit_count, last_visit_date FROM moz_places WHERE hidden = 0 \
                             AND last_visit_date IS NOT NULL ORDER BY last_visit_date DESC LIMIT ?1";

/// Runs `read` on a copy of the database `name` in `dir` (with what its write-ahead log holds), in a folder of its
/// own: the browser may be open and holding the file.
fn with_copy<T>(
    dir: &std::path::Path,
    name: &str,
    read: impl FnOnce(&rusqlite::Connection) -> Result<T, String>,
) -> Result<T, String> {
    let copy = std::env::temp_dir().join(format!(
        "purowser-import-{}-{}",
        std::process::id(),
        COPIES.fetch_add(1, Ordering::Relaxed)
    ));
    // A folder of that name an earlier run left (it ended before removing it): its write-ahead log would be read as
    // this database's.
    // io-ok: the import's own thread, as everything here.
    let _ = std::fs::remove_dir_all(&copy);
    // io-ok: the import's thread.
    std::fs::create_dir_all(&copy).map_err(|e| e.to_string())?;
    let db = copy.join(name);
    let result = (|| {
        // io-ok: the import's thread.
        std::fs::copy(dir.join(name), &db).map_err(|e| e.to_string())?;
        let wal = format!("{name}-wal");
        // Pages the browser has written but not yet moved into the file itself.
        if dir.join(&wal).is_file() {
            // io-ok: the import's thread.
            std::fs::copy(dir.join(&wal), copy.join(&wal)).map_err(|e| e.to_string())?;
        }
        let conn = rusqlite::Connection::open_with_flags(
            &db,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| e.to_string())?;
        read(&conn)
    })();
    // io-ok: the import's thread.
    let _ = std::fs::remove_dir_all(&copy);
    result
}

/// The latest pages by `query` (url, title, visit count, last visit as `time` reads it).
fn latest(
    db: &rusqlite::Connection,
    query: &str,
    time: fn(i64) -> u64,
) -> Result<Vec<Visited>, String> {
    let mut q = db.prepare(query).map_err(|e| e.to_string())?;
    let rows = q
        .query_map([MAX_PAGES as i64], |r| {
            Ok(Visited {
                url: r.get::<_, String>(0)?,
                title: r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                visits: r.get::<_, i64>(2)?.clamp(0, u32::MAX as i64) as u32,
                last_visit: time(r.get::<_, Option<i64>>(3)?.unwrap_or(0)),
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

/// A Firefox profile's bookmarks: the toolbar's first, then the menu's, the other bookmarks and the mobile ones,
/// each folder in its order, depth first, 64 folders deep at most (a damaged database whose folders go round in a
/// circle is read to an end). Only web addresses.
fn firefox_marks(db: &rusqlite::Connection) -> Result<Vec<Mark>, String> {
    let mut q = db
        .prepare(
            "WITH RECURSIVE tree(id, key, depth) AS ( \
               SELECT id, CASE guid WHEN 'toolbar_____' THEN '0' WHEN 'menu________' THEN '1' \
                 WHEN 'unfiled_____' THEN '2' ELSE '3' END, 0 \
               FROM moz_bookmarks WHERE parent = (SELECT id FROM moz_bookmarks WHERE guid = 'root________') \
               UNION ALL \
               SELECT b.id, tree.key || '.' || printf('%06d', b.position), tree.depth + 1 \
               FROM moz_bookmarks b JOIN tree ON b.parent = tree.id WHERE tree.depth < 64) \
             SELECT p.url, b.title, tree.key, tree.depth FROM tree JOIN moz_bookmarks b ON b.id = tree.id \
             JOIN moz_places p ON p.id = b.fk WHERE b.type = 1 ORDER BY tree.key LIMIT ?1",
        )
        .map_err(|e| e.to_string())?;
    let rows = q
        .query_map([import::MAX_MARKS as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                // Right on the toolbar: its own folder's key ('0') at the first level.
                r.get::<_, String>(2)?.starts_with('0') && r.get::<_, i64>(3)? == 1,
            ))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (url, title, bar) = row.map_err(|e| e.to_string())?;
        let lower = url.to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            out.push(Mark {
                title: title.unwrap_or_default().trim().to_string(),
                url,
                bar,
            });
        }
    }
    Ok(out)
}

/// Adds what was read to the profile (main thread), marked with `mark`: bookmarks not there yet at the end of the
/// list (on the bar what was right on the other browser's bar, the rest among the other bookmarks), pages into the
/// history while it has room (`History::import`).
fn add(marks: Vec<Mark>, pages: Vec<Visited>, mark: u64) -> Outcome {
    let mut bookmarks = 0;
    if !marks.is_empty() {
        crate::app::edit_bookmarks(|b| {
            bookmarks = b.add_imported(
                marks.iter().map(|m| pw_core::bookmarks::Imported {
                    url: &m.url,
                    title: &m.title,
                    bar: m.bar,
                }),
                mark,
            );
            bookmarks > 0
        });
    }
    let pages = crate::app::with_state(|s| {
        let added = s.history.import(&pages, mark);
        s.history_dirty |= added > 0 || !pages.is_empty();
        added
    })
    .unwrap_or(0);
    Outcome::Done { bookmarks, pages }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database `History` in `dir` with one word in it.
    fn database(dir: &std::path::Path, word: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let db = rusqlite::Connection::open(dir.join("History")).unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE t(w TEXT); INSERT INTO t VALUES('{word}');"
        ))
        .unwrap();
    }

    fn word(db: &rusqlite::Connection) -> Result<String, String> {
        db.query_row("SELECT w FROM t", [], |r| r.get(0))
            .map_err(|e| e.to_string())
    }

    /// Two imports at once (two profiles of one browser: both databases are called `History`) each read their own
    /// copy, and the one that ends first doesn't take the other's away.
    #[test]
    fn imports_at_once_read_their_own_copies() {
        let base = std::env::temp_dir().join(format!("pw-import-test-{}", std::process::id()));
        let (a, b) = (base.join("a"), base.join("b"));
        database(&a, "first");
        database(&b, "second");
        let read = with_copy(&a, "History", |first| {
            let second = with_copy(&b, "History", word)?;
            Ok((word(first)?, second))
        });
        let _ = std::fs::remove_dir_all(&base);
        assert_eq!(read, Ok(("first".to_string(), "second".to_string())));
    }

    /// A damaged Firefox database whose root folder is its own parent (its folders go round in a circle) is read to
    /// an end, with its bookmarks.
    #[test]
    fn a_firefox_folder_circle_is_read_to_an_end() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE moz_places(id INTEGER PRIMARY KEY, url LONGVARCHAR, title LONGVARCHAR); \
             CREATE TABLE moz_bookmarks(id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER, parent INTEGER, \
               position INTEGER, title LONGVARCHAR, guid TEXT); \
             INSERT INTO moz_places VALUES(1, 'https://example.com/', 'Example'); \
             INSERT INTO moz_bookmarks VALUES(1, 2, NULL, 1, 0, '', 'root________'); \
             INSERT INTO moz_bookmarks VALUES(2, 2, NULL, 1, 0, 'toolbar', 'toolbar_____'); \
             INSERT INTO moz_bookmarks VALUES(3, 1, 1, 2, 0, 'Example', 'aaaaaaaaaaaa');",
        )
        .unwrap();
        let marks = firefox_marks(&db).unwrap();
        assert!(
            marks.iter().any(|m| m.url == "https://example.com/"),
            "{marks:?}"
        );
    }
}
