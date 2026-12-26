//! Requests a page makes that need an answer later: JS dialogs, file choosers, downloads.
//! WebKit hands us completion handlers; we copy them into these types so the shell can answer asynchronously
//! (e.g. a background tab's dialog waits until the tab is selected). Each request must be answered exactly once;
//! dropping an unanswered request answers it with the safe default (dismiss / no files).

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSArray, NSData, NSError, NSObject, NSString, NSURL, NSURLResponse};
use objc2_web_kit::{WKDownload, WKDownloadDelegate};

use crate::page::{PageEvent, Sink};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    Alert,
    Confirm,
    Prompt,
    /// A site asks for the camera / microphone: Allow or Don't Allow, remembered for the site.
    Permission,
}

enum DialogReply {
    Alert(RcBlock<dyn Fn()>),
    Confirm(RcBlock<dyn Fn(Bool)>),
    Prompt(RcBlock<dyn Fn(*mut NSString)>),
    Permission(RcBlock<dyn Fn(objc2_web_kit::WKPermissionDecision)>),
    /// WebKit's private notification permission question: a `BOOL` answer.
    NotificationPermission(RcBlock<dyn Fn(Bool)>),
}

/// A JS `alert` / `confirm` / `prompt` waiting for an answer.
pub struct DialogRequest {
    pub kind: DialogKind,
    pub message: String,
    pub default_text: String,
    /// For a permission: the site and what it asked for.
    pub permission: Option<(String, crate::permissions::Capture)>,
    reply: RefCell<Option<DialogReply>>,
}

impl std::fmt::Debug for DialogRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DialogRequest({:?}, {:?})", self.kind, self.message)
    }
}

impl DialogRequest {
    pub fn alert(message: &NSString, handler: &DynBlock<dyn Fn()>) -> Rc<Self> {
        Rc::new(Self::new(
            DialogKind::Alert,
            message,
            None,
            DialogReply::Alert(handler.copy()),
        ))
    }

    pub fn confirm(message: &NSString, handler: &DynBlock<dyn Fn(Bool)>) -> Rc<Self> {
        Rc::new(Self::new(
            DialogKind::Confirm,
            message,
            None,
            DialogReply::Confirm(handler.copy()),
        ))
    }

    pub fn prompt(
        message: &NSString,
        default: Option<&NSString>,
        handler: &DynBlock<dyn Fn(*mut NSString)>,
    ) -> Rc<Self> {
        Rc::new(Self::new(
            DialogKind::Prompt,
            message,
            default,
            DialogReply::Prompt(handler.copy()),
        ))
    }

    /// A site's camera / microphone request.
    pub fn permission(
        origin: String,
        capture: crate::permissions::Capture,
        handler: &DynBlock<dyn Fn(objc2_web_kit::WKPermissionDecision)>,
    ) -> Rc<Self> {
        let message = capture.question(&crate::permissions::shown_site(&origin));
        let mut d = Self::new(
            DialogKind::Permission,
            &NSString::from_str(&message),
            None,
            DialogReply::Permission(handler.copy()),
        );
        d.permission = Some((origin, capture));
        Rc::new(d)
    }

    /// A site's question to show notifications.
    pub fn notification_permission(origin: String, handler: &DynBlock<dyn Fn(Bool)>) -> Rc<Self> {
        let capture = crate::permissions::Capture::Notifications;
        let mut d = Self::new(
            DialogKind::Permission,
            &NSString::from_str(&capture.question(&crate::permissions::shown_site(&origin))),
            None,
            DialogReply::NotificationPermission(handler.copy()),
        );
        d.permission = Some((origin, capture));
        Rc::new(d)
    }

    /// Declines without remembering it (agents' tabs).
    pub fn decline_quietly(&self) {
        self.permission_answered(false, false);
    }

    /// Answers a permission question without remembering it for the site (a private window's, D-43).
    pub fn answer_once(&self, allowed: bool) {
        self.permission_answered(allowed, false);
    }

    fn permission_answered(&self, allowed: bool, remember: bool) {
        let reply = self.reply.borrow_mut().take();
        if !matches!(
            reply,
            Some(DialogReply::Permission(_) | DialogReply::NotificationPermission(_))
        ) {
            return;
        }
        if remember && let Some((origin, capture)) = &self.permission {
            crate::permissions::remember(origin, *capture, allowed);
        }
        match reply {
            Some(DialogReply::Permission(h)) => h.call((if allowed {
                objc2_web_kit::WKPermissionDecision::Grant
            } else {
                objc2_web_kit::WKPermissionDecision::Deny
            },)),
            Some(DialogReply::NotificationPermission(h)) => {
                // Allowed: macOS asks once whether Purowser may notify (after the user's own yes, never at launch).
                if allowed {
                    crate::notifications::ask_system();
                }
                h.call((Bool::new(allowed),))
            }
            _ => {}
        }
    }

    fn new(
        kind: DialogKind,
        message: &NSString,
        default: Option<&NSString>,
        reply: DialogReply,
    ) -> Self {
        Self {
            kind,
            message: crate::words::of(message),
            default_text: default.map(crate::words::of).unwrap_or_default(),
            permission: None,
            reply: RefCell::new(Some(reply)),
        }
    }

    /// `accepted`: OK vs Cancel. `text`: the prompt's answer (ignored for alert/confirm).
    pub fn answer(&self, accepted: bool, text: Option<&str>) {
        if self.kind == DialogKind::Permission {
            return self.permission_answered(accepted, true);
        }
        let Some(reply) = self.reply.borrow_mut().take() else {
            return;
        };
        match reply {
            DialogReply::Alert(h) => h.call(()),
            DialogReply::Confirm(h) => h.call((Bool::new(accepted),)),
            DialogReply::Permission(_) | DialogReply::NotificationPermission(_) => {}
            DialogReply::Prompt(h) => {
                if accepted {
                    let s = NSString::from_str(text.unwrap_or(&self.default_text));
                    h.call((Retained::as_ptr(&s) as *mut NSString,));
                } else {
                    h.call((std::ptr::null_mut(),));
                }
            }
        }
    }
}

impl Drop for DialogRequest {
    fn drop(&mut self) {
        // WebKit asserts if a completion handler is never called; dismiss by default. A permission nobody
        // answered (the tab closed) is declined but not remembered.
        if self.kind == DialogKind::Permission {
            self.permission_answered(false, false);
        } else {
            self.answer(false, None);
        }
    }
}

type FilesReply = RcBlock<dyn Fn(*mut NSArray<NSURL>)>;

/// An `<input type=file>` chooser waiting for files.
pub struct FileRequest {
    pub multiple: bool,
    pub directories: bool,
    reply: RefCell<Option<FilesReply>>,
}

impl std::fmt::Debug for FileRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "FileRequest(multiple: {}, directories: {})",
            self.multiple, self.directories
        )
    }
}

impl FileRequest {
    pub fn new(
        multiple: bool,
        directories: bool,
        handler: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
    ) -> Rc<Self> {
        Rc::new(Self {
            multiple,
            directories,
            reply: RefCell::new(Some(handler.copy())),
        })
    }

    /// Empty `paths` cancels the chooser.
    pub fn answer(&self, paths: &[PathBuf]) {
        let Some(reply) = self.reply.borrow_mut().take() else {
            return;
        };
        if paths.is_empty() {
            reply.call((std::ptr::null_mut(),));
            return;
        }
        let urls: Vec<Retained<NSURL>> = paths
            .iter()
            .map(|p| NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy())))
            .collect();
        let array = NSArray::from_retained_slice(&urls);
        reply.call((Retained::as_ptr(&array) as *mut NSArray<NSURL>,));
    }
}

impl Drop for FileRequest {
    fn drop(&mut self) {
        self.answer(&[]);
    }
}

/// Downloads in this app session, for the toolbar indicator.
#[derive(Debug, Clone, Default)]
pub struct DownloadStatus {
    pub active: usize,
    pub last_finished: Option<PathBuf>,
}

thread_local! {
    static DOWNLOAD_STATUS: RefCell<DownloadStatus> = RefCell::new(DownloadStatus::default());
}

pub fn download_status() -> DownloadStatus {
    DOWNLOAD_STATUS.with(|d| d.borrow().clone())
}

pub fn download_started() {
    DOWNLOAD_STATUS.with(|d| d.borrow_mut().active += 1);
}

pub fn download_ended(finished: Option<PathBuf>) {
    DOWNLOAD_STATUS.with(|d| {
        let mut d = d.borrow_mut();
        d.active = d.active.saturating_sub(1);
        if finished.is_some() {
            d.last_finished = finished;
        }
    });
}

thread_local! {
    static DOWNLOADS_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static POLICY: RefCell<Option<AutoPolicy>> = const { RefCell::new(None) };
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Automatic answers instead of UI, set by test hooks so tests never block on a modal panel.
#[derive(Debug, Clone, Default)]
pub struct AutoPolicy {
    /// Accept (OK) or dismiss (Cancel) dialogs.
    pub accept_dialogs: bool,
    pub prompt_text: Option<String>,
    /// Files returned to choosers; empty cancels.
    pub files: Vec<PathBuf>,
    /// Open external-app links without asking (false: refuse them).
    pub open_external: bool,
}

pub fn auto_policy() -> Option<AutoPolicy> {
    POLICY.with(|p| p.borrow().clone())
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
pub fn set_auto_policy(policy: Option<AutoPolicy>) {
    POLICY.with(|p| *p.borrow_mut() = policy);
}

/// Interaction log for diagnostics and tests: "dialog:confirm:<message>", "download:<path>", …
pub fn log(entry: String) {
    LOG.with(|l| {
        let mut l = l.borrow_mut();
        l.push(entry);
        let excess = l.len().saturating_sub(256);
        l.drain(..excess);
    });
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
pub fn log_entries() -> Vec<String> {
    LOG.with(|l| l.borrow().clone())
}

/// Where downloads go: `~/Downloads` unless overridden (`PUROWSER_DOWNLOADS_DIR`, or a test hook).
pub fn downloads_dir() -> PathBuf {
    DOWNLOADS_DIR
        .with(|d| d.borrow().clone())
        .or_else(|| std::env::var_os("PUROWSER_DOWNLOADS_DIR").map(PathBuf::from))
        .unwrap_or_else(|| {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp"));
            home.join("Downloads")
        })
}

/// An agent's own folder for what it downloads: `~/.purowser/agents/<agent>/assets` (`PUROWSER_AGENTS_DIR`
/// replaces `~/.purowser/agents`). Persistent, outside any profile; an agent writes nowhere else.
pub fn agent_assets_dir(agent: &str) -> PathBuf {
    std::env::var_os("PUROWSER_AGENTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp"))
                .join(".purowser")
                .join("agents")
        })
        .join(sanitize(agent))
        .join("assets")
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
pub fn set_downloads_dir(dir: Option<PathBuf>) {
    DOWNLOADS_DIR.with(|d| *d.borrow_mut() = dir);
}

/// `name`, or `name (1)`, `name (2)`… if taken.
pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let name = sanitize(name);
    let candidate = dir.join(&name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    (1..)
        .map(|i| dir.join(format!("{stem} ({i}){ext}")))
        .find(|p| !p.exists())
        .expect("an unused name")
}

/// Writes a new file into `dir` (made where there is none), `name` as `unique_path` has it.
pub fn write_new(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write;
    std::fs::create_dir_all(dir)?; // io-ok: on the thread of the agent's connection
    loop {
        let path = unique_path(dir, name);
        // io-ok: on the thread of the agent's connection
        match std::fs::File::create_new(&path) {
            Ok(mut file) => return file.write_all(bytes).map(|()| path),
            // Taken since: two of an agent's calls at once.
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
}

/// Strips path separators and leading dots so a server-suggested name can't escape the downloads directory.
pub fn sanitize(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c == '/' || c == '\\' || c == ':' || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim_start_matches('.').trim().to_string();
    if cleaned.is_empty() {
        "download".into()
    } else {
        cleaned
    }
}

pub struct DownloadIvars {
    sink: Sink,
    destination: RefCell<Option<PathBuf>>,
    finished: Cell<bool>,
    /// Set for an agent's `net.save`: where the file goes and who hears the outcome; none of the page's download
    /// events are sent for it.
    save: RefCell<Option<SaveTo>>,
    mime: RefCell<String>,
    /// The text encoding the response named (a save's).
    encoding: RefCell<Option<String>>,
    /// Where a page's own download goes: the agent's folder for an agent's tab, else the downloads directory.
    dir: Option<PathBuf>,
    /// The download's row in the downloads panel (the user's downloads only).
    entry: Cell<Option<u64>>,
    /// Where it is written until it finishes (`<name>.download`): renamed to `destination` then.
    partial: RefCell<Option<PathBuf>>,
}

/// An agent's `net.save`: into `dir` (as `name`, or the server's name), at most `limit` bytes.
pub struct SaveTo {
    pub dir: PathBuf,
    pub name: Option<String>,
    pub limit: u64,
    pub done: Box<dyn FnOnce(Result<Saved, String>)>,
}

pub struct Saved {
    pub path: PathBuf,
    pub mime: String,
    /// The text encoding the server named (its `Content-Type`'s `charset`), if any.
    pub encoding: Option<String>,
    pub bytes: u64,
}

impl DownloadDelegate {
    fn finish_save(&self, outcome: Result<Saved, String>) {
        if let Some(save) = self.ivars().save.borrow_mut().take() {
            (save.done)(outcome);
        }
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWDownloadDelegate"]
    #[ivars = DownloadIvars]
    pub struct DownloadDelegate;

    unsafe impl NSObjectProtocol for DownloadDelegate {}

    unsafe impl WKDownloadDelegate for DownloadDelegate {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn decide_destination(
            &self,
            download: &WKDownload,
            response: &NSURLResponse,
            suggested: &NSString,
            handler: &DynBlock<dyn Fn(*mut NSURL)>,
        ) {
            let suggested = crate::words::of(suggested);
            if self.ivars().save.borrow().is_some() {
                let refuse = |why: String| {
                    self.finish_save(Err(why));
                    handler.call((std::ptr::null_mut(),));
                };
                let status: isize = if response.isKindOfClass(objc2::class!(NSHTTPURLResponse)) {
                    unsafe { msg_send![response, statusCode] }
                } else {
                    200
                };
                if !(200..300).contains(&status) {
                    return refuse(format!("the server answered {status}"));
                }
                let (limit, dir, name) = {
                    let save = self.ivars().save.borrow();
                    let save = save.as_ref().expect("checked above");
                    (save.limit, save.dir.clone(), save.name.clone())
                };
                let expected = response.expectedContentLength();
                if expected > limit as i64 {
                    return refuse(format!("{expected} bytes is over the {limit}-byte limit"));
                }
                // io-ok: WebKit needs the destination synchronously; one mkdir per save.
                if let Err(e) = std::fs::create_dir_all(&dir) {
                    return refuse(format!("can't create {}: {e}", dir.display()));
                }
                *self.ivars().mime.borrow_mut() = response
                    .MIMEType()
                    .map(|m| m.to_string())
                    .unwrap_or_default();
                *self.ivars().encoding.borrow_mut() =
                    response.textEncodingName().map(|e| e.to_string());
                let path = unique_path(&dir, &name.unwrap_or(suggested));
                let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
                *self.ivars().destination.borrow_mut() = Some(path);
                // A length the server didn't say (or said wrong) is held to the limit as the bytes come, not once
                // they all have.
                watch_size(self, download, limit);
                return handler.call((Retained::as_ptr(&url) as *mut NSURL,));
            }
            let dir = self.ivars().dir.clone().unwrap_or_else(downloads_dir);
            // io-ok: WebKit needs the destination synchronously; one mkdir per download, usually a no-op.
            let _ = std::fs::create_dir_all(&dir);
            // Written as `<name>.download` until it finishes: a half-done file never looks like a broken one.
            let (path, partial) = unique_download_paths(&dir, &suggested);
            let url = NSURL::fileURLWithPath(&NSString::from_str(&partial.to_string_lossy()));
            *self.ivars().destination.borrow_mut() = Some(path.clone());
            *self.ivars().partial.borrow_mut() = Some(partial.clone());
            // The user's downloads get a row in the downloads panel; an agent's (into its own folder) don't.
            if self.ivars().dir.is_none() {
                self.ivars()
                    .entry
                    .set(Some(crate::downloads::started(download, &path, &partial)));
            }
            (self.ivars().sink)(PageEvent::DownloadStarted {
                path: path.to_string_lossy().into_owned(),
            });
            handler.call((Retained::as_ptr(&url) as *mut NSURL,));
        }

        #[unsafe(method(downloadDidFinish:))]
        fn did_finish(&self, _download: &WKDownload) {
            self.ivars().finished.set(true);
            if self.ivars().save.borrow().is_some() {
                let path = self
                    .ivars()
                    .destination
                    .borrow()
                    .clone()
                    .unwrap_or_default();
                let limit = self.ivars().save.borrow().as_ref().map_or(0, |s| s.limit);
                // io-ok: one stat of the file just written.
                let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                let outcome = if bytes > limit {
                    // io-ok: removes the one file over the limit (rare; the size is usually refused up front).
                    let _ = std::fs::remove_file(&path);
                    Err(format!("{bytes} bytes is over the {limit}-byte limit"))
                } else {
                    Ok(Saved {
                        path,
                        mime: self.ivars().mime.borrow().clone(),
                        encoding: self.ivars().encoding.borrow().clone(),
                        bytes,
                    })
                };
                self.finish_save(outcome);
                return crate::requests::forget_download(self);
            }
            let mut path = self
                .ivars()
                .destination
                .borrow()
                .clone()
                .unwrap_or_default();
            // Its final name now (one that turned up meanwhile is kept: the next free name).
            if let Some(partial) = self.ivars().partial.borrow().clone() {
                if path.exists()
                    && let Some(dir) = path.parent()
                {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    path = unique_path(dir, &name);
                }
                // io-ok: one rename of the file just written.
                if let Err(e) = std::fs::rename(&partial, &path) {
                    crate::log::log(format!(
                        "download: renaming {} failed: {e}",
                        partial.display()
                    ));
                    path = partial;
                }
            }
            if let Some(id) = self.ivars().entry.get() {
                crate::downloads::finished(id, &path);
            }
            (self.ivars().sink)(PageEvent::DownloadFinished {
                path: path.to_string_lossy().into_owned(),
            });
            crate::requests::forget_download(self);
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn did_fail(&self, _download: &WKDownload, error: &NSError, resume: Option<&NSData>) {
            // Stopped here for its size (`watch_size`): answered already.
            if self.ivars().finished.get() {
                return;
            }
            if self.ivars().save.borrow().is_some() {
                self.finish_save(Err(error.localizedDescription().to_string()));
                return crate::requests::forget_download(self);
            }
            // The partial file and WebKit's resume data are kept: Resume goes on from there.
            if let Some(id) = self.ivars().entry.get() {
                crate::downloads::failed(
                    id,
                    &error.localizedDescription().to_string(),
                    resume
                        .filter(|d| d.length() > 0)
                        .map(objc2::Message::retain),
                );
            }
            let path = self.ivars().destination.borrow().clone();
            (self.ivars().sink)(PageEvent::DownloadFailed {
                path: path.unwrap_or_default().to_string_lossy().into_owned(),
                message: error.localizedDescription().to_string(),
            });
            crate::requests::forget_download(self);
        }
    }
);

/// How often a save's bytes so far are held to its limit.
const SIZE_WATCH: f64 = 0.1;

/// Holds an agent's save to `limit` while it comes: past it, the download stops, its file goes, and the save fails.
fn watch_size(delegate: &DownloadDelegate, download: &WKDownload, limit: u64) {
    let (delegate, download) = (
        objc2::rc::Weak::from(delegate),
        objc2::rc::Weak::from(download),
    );
    let tick = block2::RcBlock::new(move |timer: std::ptr::NonNull<objc2_foundation::NSTimer>| {
        let stop = || unsafe { timer.as_ref().invalidate() };
        let (Some(delegate), Some(download)) = (delegate.load(), download.load()) else {
            return stop();
        };
        if delegate.ivars().finished.get() || delegate.ivars().save.borrow().is_none() {
            return stop();
        }
        use objc2_foundation::NSProgressReporting;
        let got = download.progress().completedUnitCount().max(0) as u64;
        if got <= limit {
            return;
        }
        stop();
        delegate.ivars().finished.set(true);
        unsafe { download.cancel(None) };
        if let Some(path) = delegate.ivars().destination.borrow().clone() {
            // io-ok: removes the one file over the limit.
            let _ = std::fs::remove_file(path);
        }
        delegate.finish_save(Err(format!(
            "more than {limit} bytes came: over the {limit}-byte limit, stopped"
        )));
        crate::requests::forget_download(&delegate);
    });
    unsafe {
        objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(
            SIZE_WATCH, true, &tick,
        );
    }
}

thread_local! {
    /// WKDownload holds its delegate weakly; keep delegates alive until the download ends.
    static ACTIVE_DOWNLOADS: RefCell<Vec<Retained<DownloadDelegate>>> = const { RefCell::new(Vec::new()) };
}

/// Follows a page's download; `dir`: where it goes (an agent's folder), default the downloads directory.
pub fn track_download(
    mtm: MainThreadMarker,
    download: &WKDownload,
    sink: Sink,
    dir: Option<PathBuf>,
) {
    track(mtm, download, sink, None, dir);
}

/// Follows a download an agent started with `net.save`.
pub fn track_save(mtm: MainThreadMarker, download: &WKDownload, sink: Sink, save: SaveTo) {
    track(mtm, download, sink, Some(save), None);
}

fn track(
    mtm: MainThreadMarker,
    download: &WKDownload,
    sink: Sink,
    save: Option<SaveTo>,
    dir: Option<PathBuf>,
) {
    let delegate = DownloadDelegate::alloc(mtm).set_ivars(DownloadIvars {
        sink,
        destination: RefCell::new(None),
        finished: Cell::new(false),
        save: RefCell::new(save),
        mime: RefCell::new(String::new()),
        encoding: RefCell::new(None),
        dir,
        entry: Cell::new(None),
        partial: RefCell::new(None),
    });
    let delegate: Retained<DownloadDelegate> = unsafe { msg_send![super(delegate), init] };
    unsafe { download.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(&*delegate))) };
    ACTIVE_DOWNLOADS.with(|d| d.borrow_mut().push(delegate));
}

/// The final path for a download named `name`, and where it is written meanwhile (`<final>.download`): neither
/// taken yet.
fn unique_download_paths(dir: &Path, name: &str) -> (PathBuf, PathBuf) {
    let partial_of = |p: &Path| {
        let mut s = p.as_os_str().to_owned();
        s.push(".download");
        PathBuf::from(s)
    };
    let first = unique_path(dir, name);
    if !partial_of(&first).exists() {
        let partial = partial_of(&first);
        return (first, partial);
    }
    let name = sanitize(name);
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.clone(), String::new()),
    };
    let path = (1..)
        .map(|i| dir.join(format!("{stem} ({i}){ext}")))
        .find(|p| !p.exists() && !partial_of(p).exists())
        .expect("an unused name");
    let partial = partial_of(&path);
    (path, partial)
}

thread_local! {
    /// A web view kept for resuming a download when no page is open (it lives until the download ends).
    static RESUME_VIEW: RefCell<Option<Retained<objc2_web_kit::WKWebView>>> = const { RefCell::new(None) };
}

/// Resumes the user's download `id` from WebKit's resume data, into the same partial file. Any of the
/// profile's web views can (the tab that started it may be gone); without one, a hidden one is made for it.
pub fn resume_download(
    mtm: MainThreadMarker,
    id: u64,
    data: &NSData,
    path: PathBuf,
    partial: PathBuf,
) -> bool {
    let view = crate::app::any_webview().or_else(|| {
        let config = crate::app::with_state(|s| crate::page::PageConfig::for_profile(&s.profile))?;
        let view = crate::webview::new(mtm, &config.make(mtm));
        RESUME_VIEW.with(|v| *v.borrow_mut() = Some(view.clone()));
        Some(view)
    });
    let Some(view) = view else { return false };
    let block = block2::RcBlock::new(move |download: std::ptr::NonNull<WKDownload>| {
        let download = unsafe { download.as_ref() };
        let sink: Sink = Rc::new(|_| {});
        track(mtm, download, sink, None, None);
        // The tracked delegate is the newest: it continues this row, into the same files.
        ACTIVE_DOWNLOADS.with(|d| {
            if let Some(delegate) = d.borrow().last() {
                delegate.ivars().entry.set(Some(id));
                *delegate.ivars().destination.borrow_mut() = Some(path.clone());
                *delegate.ivars().partial.borrow_mut() = Some(partial.clone());
            }
        });
        crate::downloads::resumed(id, download);
    });
    unsafe { view.resumeDownloadFromResumeData_completionHandler(data, &block) };
    true
}

fn forget_download(delegate: &DownloadDelegate) {
    let ptr = delegate as *const DownloadDelegate;
    crate::window::defer(move || {
        ACTIVE_DOWNLOADS.with(|d| {
            d.borrow_mut()
                .retain(|x| !std::ptr::eq(Retained::as_ptr(x), ptr))
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unique_names_and_sanitizing() {
        let dir = std::env::temp_dir().join(format!("pw-unique-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = unique_path(&dir, "report.pdf");
        std::fs::write(&a, b"x").unwrap();
        let b = unique_path(&dir, "report.pdf");
        assert_eq!(b.file_name().unwrap(), "report (1).pdf");
        assert_eq!(unique_path(&dir, "../../etc/passwd").parent().unwrap(), dir);
        assert_eq!(unique_path(&dir, "...").file_name().unwrap(), "download");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
