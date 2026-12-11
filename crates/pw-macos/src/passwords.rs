//! The user's saved passwords: records of their own in the profile's `passwords.json`, apart from the
//! agents' vault (D-41's `credentials`). The site, the username and the dates are plain text; the password is sealed
//! with the profile's key (`secret_key`, one Keychain item per profile).
//!
//! - Lists and menus never need the key. Reading or saving a password may: the first time after an update macOS asks
//!   the user, so both run off the main thread (`read_then`, `save_then`).
//! - Every change rewrites the file under its lock, read again first: a host sharing these passwords may write too.
//!
//! Agents never reach these unless the user shares them ("Share saved passwords with agents", or the host's
//! `--share-passwords-with-agents`): then they join the agent's sign-ins, D-41's per-site grants apply, and the
//! browser types them. No call ever returns a password.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::SystemTime;

use pw_core::passwords::{FILE, Index, Saved};
use pw_core::sealed::{Locked, OpenError, Store as Sealing};

struct Store {
    /// The profile whose passwords these are.
    profile: PathBuf,
    /// The index as last read, with the file's modification time then. A change shows here at once, before the
    /// writer has written it.
    index: Option<(Index, Option<SystemTime>)>,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);
/// Whether agents may sign in with these (the user's setting, or the host's flag). Read off the main thread.
static SHARED: AtomicBool = AtomicBool::new(false);

/// The host's flag: agents may sign in with the user's saved passwords.
pub const SHARE_FLAG: &str = "--share-passwords-with-agents";

pub fn set_shared(on: bool) {
    SHARED.store(on, Ordering::Relaxed);
}

pub fn shared() -> bool {
    SHARED.load(Ordering::Relaxed)
}

/// The user's setting alone (the host's flag aside): what Settings shows.
pub fn shared_setting() -> bool {
    crate::app::try_with_state(|s| s.settings.share_passwords_with_agents).unwrap_or(false)
}

/// Opens the store of `profile`: the app's own, or, for a host sharing the user's passwords with agents, the user's
/// default profile.
pub fn open(profile: &Path) {
    *STORE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Store {
        profile: profile.to_path_buf(),
        index: None,
    });
}

/// The user's default profile (where the app keeps their passwords when started without `--profile`). Test builds
/// take another (`PUROWSER_TEST_USER_PROFILE`), so tests never reach the real store.
pub fn default_profile() -> Option<PathBuf> {
    #[cfg(feature = "test-hooks")]
    if let Some(p) = std::env::var_os("PUROWSER_TEST_USER_PROFILE") {
        return Some(p.into());
    }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join("Library/Application Support/Purowser/default"))
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The cached index, read again when the file changed (another process wrote it).
fn current(store: &mut Store) -> &mut Index {
    let path = store.profile.join(FILE);
    let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    if store.index.as_ref().is_none_or(|(_, t)| *t != mtime) {
        let index = std::fs::read(&path)
            .map(|b| Index::from_json(&b))
            .unwrap_or_default();
        store.index = Some((index, mtime));
    }
    &mut store.index.as_mut().expect("just read").0
}

/// Runs `f` on the index.
fn with_index<R>(f: impl FnOnce(&Index) -> R) -> Option<R> {
    let mut guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
    Some(f(current(guard.as_mut()?)))
}

pub(crate) fn profile() -> Option<PathBuf> {
    STORE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|s| s.profile.clone())
}

/// Forgets the cached index: the next read takes the file's.
fn reread() {
    if let Some(s) = STORE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        s.index = None;
    }
}

type Job = Box<dyn FnOnce() + Send>;

static WRITER: OnceLock<mpsc::Sender<Job>> = OnceLock::new();

/// The browser is quitting: what the writer still has is waited for (bounded), so a change made a moment ago (a
/// saved password, the assistant's renewed sign-in) isn't lost with the process.
pub fn drain() {
    let Some(tx) = WRITER.get() else {
        return;
    };
    let (ack, done) = mpsc::channel();
    let sent = tx.send(Box::new(move || {
        let _ = ack.send(());
    }));
    if sent.is_ok()
        && done
            .recv_timeout(std::time::Duration::from_secs(2))
            .is_err()
    {
        eprintln!(
            "purowser: a password or sign-in change may not be saved: the writer didn't finish"
        );
    }
}

/// Runs `job` on the store's writer thread, after the changes before it.
fn enqueue(job: Job) {
    let tx = WRITER.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("passwords".into())
            .spawn(move || {
                for job in rx {
                    job();
                }
            })
            .expect("a thread for the passwords' writes");
        tx
    });
    let _ = tx.send(job);
}

/// Rewrites the profile's file with `change` applied to what it holds now (under its lock).
fn rewrite(profile: &Path, change: impl FnOnce(&mut Index) -> bool) -> Result<(), String> {
    let result = pw_core::sealed::rewrite(&profile.join(FILE), |now| {
        let mut index = match now {
            Some(bytes) => Index::parse(bytes)?,
            None => Index::default(),
        };
        Ok(change(&mut index).then(|| index.to_json()))
    });
    reread();
    result
}

/// Applies `change` to the index: shown at once, written in order off the calling thread.
fn change(change: impl Fn(&mut Index) -> bool + Send + 'static) {
    let profile = {
        let mut guard = STORE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(store) = guard.as_mut() else { return };
        change(current(store));
        store.profile.clone()
    };
    enqueue(Box::new(move || {
        if let Err(e) = rewrite(&profile, change) {
            eprintln!("purowser: saving the passwords failed: {e}");
        }
    }));
}

/// What the user is told when a password wasn't saved or read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// macOS didn't give Purowser the key now (denied, cancelled): the user's next own use asks again.
    NotGiven,
    /// The key is gone, or another one: the saved passwords stay locked, kept as they are.
    KeyLost,
    /// Anything else: a damaged file, a disk error.
    Other,
}

impl Failure {
    fn of(locked: &Locked) -> Self {
        match locked {
            Locked::Unavailable(_) => Failure::NotGiven,
            Locked::KeyMissing | Locked::WrongKey | Locked::KeyFileMissing => Failure::KeyLost,
            Locked::Create(_) => Failure::Other,
        }
    }

    /// The reason, for the user.
    pub fn reason(self) -> &'static str {
        match self {
            Failure::NotGiven => pw_i18n::PASSWORDS_REASON_NOT_GIVEN(),
            Failure::KeyLost => pw_i18n::PASSWORDS_REASON_KEY_LOST(),
            Failure::Other => pw_i18n::PASSWORDS_REASON_OTHER(),
        }
    }
}

/// A password not saved or read: what the user is told, and the details for the log.
#[derive(Debug, Clone)]
pub struct Failed {
    pub failure: Failure,
    pub why: String,
}

impl Failed {
    fn other(why: impl Into<String>) -> Self {
        Self {
            failure: Failure::Other,
            why: why.into(),
        }
    }

    fn locked(l: Locked) -> Self {
        Self {
            failure: Failure::of(&l),
            why: l.to_string(),
        }
    }
}

/// Saves (or replaces) the password of `username` on `site`. It may wait on macOS's question for the key: never call
/// it on the main thread (`save_then`).
fn save(site: &str, username: &str, password: &str) -> Result<(), Failed> {
    let p = profile().ok_or_else(|| Failed::other("no profile"))?;
    let sealed = crate::secret_key::keyring(&p)
        .seal(Sealing::Passwords, None, site, username, password)
        .map_err(Failed::locked)?;
    let when = now();
    rewrite(&p, |i| {
        i.save(site, username, when);
        i.set_sealed(site, username, sealed);
        true
    })
    .map_err(Failed::other)
}

/// The user asked for something that needs the passwords' key (to fill, save, show or copy one): macOS is asked for
/// it again even if it was refused before. Nothing else asks again after a refusal.
pub fn ask_again() {
    if let Some(p) = profile() {
        crate::secret_key::keyring(&p).ask_again();
    }
}

/// Saves a password off the main thread, in order with the other changes, then runs `then` on the main thread.
pub fn save_then(
    site: &str,
    username: &str,
    password: &str,
    then: impl FnOnce(Result<(), Failed>) + 'static,
) {
    let (site, username, password) = (site.to_string(), username.to_string(), password.to_string());
    off_main(true, move || save(&site, &username, &password), then);
}

/// What an import did.
#[derive(Debug, Clone, Copy, Default)]
pub struct Imported {
    /// Saved now.
    pub added: usize,
    /// Already saved for that site and username: kept as it was.
    pub kept: usize,
}

/// Saves passwords read from an export, off the main thread and in order with other changes; one already saved for
/// the same site and username is kept (the user's own wins over the file). The Keychain may ask once for the key.
pub fn import_then(
    list: Vec<pw_core::password_tools::Imported>,
    then: impl FnOnce(Result<Imported, Failed>) + 'static,
) {
    off_main(true, move || import(list), then);
}

fn import(list: Vec<pw_core::password_tools::Imported>) -> Result<Imported, Failed> {
    let p = profile().ok_or_else(|| Failed::other("no profile"))?;
    let keyring = crate::secret_key::keyring(&p);
    let mut report = Imported::default();
    let mut sealed = Vec::new();
    for item in list {
        if is_saved(&item.site, &item.username) {
            report.kept += 1;
            continue;
        }
        let s = keyring
            .seal(
                Sealing::Passwords,
                None,
                &item.site,
                &item.username,
                &item.password,
            )
            .map_err(Failed::locked)?;
        sealed.push((item.site, item.username, s));
    }
    report.added = sealed.len();
    if sealed.is_empty() {
        return Ok(report);
    }
    let when = now();
    rewrite(&p, move |i| {
        for (site, username, s) in sealed {
            i.save(&site, &username, when);
            i.set_sealed(&site, &username, s);
        }
        true
    })
    .map_err(Failed::other)?;
    Ok(report)
}

pub fn remove(site: &str, username: &str) -> Result<(), String> {
    if !is_saved(site, username) {
        return Err(format!("no saved password for {username} on {site}"));
    }
    let (site, username) = (site.to_string(), username.to_string());
    change(move |i| i.remove(&site, &username));
    Ok(())
}

/// The password of `username` on `site`. Only for the browser to type: never returned by a call. It may wait on
/// macOS's question for the key: never call it on the main thread (`read_then`).
pub fn password(site: &str, username: &str) -> Result<String, Failed> {
    let p = profile().ok_or_else(|| Failed::other("no profile"))?;
    let sealed = with_index(|i| i.sealed(site, username).cloned())
        .flatten()
        .ok_or_else(|| Failed::other(format!("no saved password for {username} on {site}")))?;
    crate::secret_key::keyring(&p)
        .open(Sealing::Passwords, None, site, username, &sealed)
        .map_err(|e| match e {
            OpenError::Locked(l) => Failed::locked(l),
            OpenError::Damaged => Failed::other(e.to_string()),
        })
}

/// What runs on the main thread with a result from off it.
type Then = Box<dyn FnOnce(Box<dyn Any + Send>)>;

thread_local! {
    /// Results waiting to come back to the main thread, by id.
    static LATER: std::cell::RefCell<std::collections::HashMap<u64, Then>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Runs `work` off the main thread (on the writer, in order with the changes, when `ordered`), then `then` with its
/// result on the main thread. Called on the main thread.
pub(crate) fn off_main<T: Send + 'static>(
    ordered: bool,
    work: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(T) + 'static,
) {
    let id = NEXT.with(|n| {
        let id = n.get() + 1;
        n.set(id);
        id
    });
    let then: Then = Box::new(move |v| {
        if let Ok(v) = v.downcast::<T>() {
            then(*v);
        }
    });
    LATER.with(|l| l.borrow_mut().insert(id, then));
    let job = move || {
        let value = work();
        dispatch2::DispatchQueue::main().exec_async(move || {
            if let Some(f) = LATER.with(|l| l.borrow_mut().remove(&id)) {
                f(Box::new(value));
            }
        });
    };
    if ordered {
        enqueue(Box::new(job));
    } else {
        std::thread::spawn(job);
    }
}

/// Reads a password off the main thread, then runs `then` with it on the main thread. macOS may ask the user for the
/// key first (after an update the app's signature differs), and its question must not freeze the browser.
pub fn read_then(site: &str, username: &str, then: impl FnOnce(Result<String, Failed>) + 'static) {
    let (site, username) = (site.to_string(), username.to_string());
    off_main(
        false,
        move || {
            password(&site, &username)
                .inspect_err(|f| eprintln!("purowser: reading a saved password failed: {}", f.why))
        },
        then,
    );
}

/// The usernames saved for a page of `page_site` (its site or a parent site), the last used first, with their site.
pub fn for_page(page_site: &str) -> Vec<(String, String)> {
    with_index(|i| {
        let mut out: Vec<(String, String)> = Vec::new();
        for s in i.all() {
            if crate::credentials::site_matches(page_site, &s.site) {
                out.push((s.site.clone(), s.username.clone()));
            }
        }
        // The last used first, as the index orders a site's.
        let order = |site: &str, user: &str| {
            i.for_site(site)
                .iter()
                .position(|s| s.username == user)
                .unwrap_or(usize::MAX)
        };
        out.sort_by_key(|(site, user)| order(site, user));
        out
    })
    .unwrap_or_default()
}

/// What is saved (site, username, dates), for the passwords window and test hooks.
pub fn list(query: &str) -> Vec<Saved> {
    with_index(|i| i.search(query).into_iter().cloned().collect()).unwrap_or_default()
}

pub fn is_saved(site: &str, username: &str) -> bool {
    with_index(|i| i.has(site, username)).unwrap_or(false)
}

pub fn used(site: &str, username: &str) {
    let (site, username, when) = (site.to_string(), username.to_string(), now());
    change(move |i| {
        i.used(&site, &username, when);
        true
    });
}

pub fn never(site: &str) -> bool {
    with_index(|i| i.never(site)).unwrap_or(false)
}

pub fn set_never(site: &str) {
    let site = site.to_string();
    change(move |i| {
        i.set_never(&site);
        true
    });
}
