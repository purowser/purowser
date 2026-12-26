//! A page owns one WKWebView. It knows nothing about windows or UI (the engine host uses this module directly).
//!
//! WebKit callbacks (navigation/UI delegate, KVO) arrive synchronously and can fire while our own code is mutating
//! state. Events therefore go to a `sink`; its owner (the shell) queues them and handles them at a safe point.
//! The one exception is popup creation: WebKit wants the new WKWebView synchronously (the `popup` hook).

use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::NSEventModifierFlags;
use objc2_foundation::{
    NSData, NSDictionary, NSError, NSKeyValueChangeKey, NSKeyValueObservingOptions, NSObject,
    NSObjectNSKeyValueObserverRegistration, NSObjectProtocol, NSProcessInfo, NSString, NSURL,
    NSURLRequest, NSUUID,
};
use objc2_web_kit::{
    WKDownload, WKFrameInfo, WKMediaCaptureType, WKNavigation, WKNavigationAction,
    WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse,
    WKNavigationResponsePolicy, WKNavigationType, WKOpenPanelParameters, WKPermissionDecision,
    WKScriptMessage, WKScriptMessageHandler, WKSecurityOrigin, WKUIDelegate,
    WKUserContentController, WKUserScript, WKUserScriptInjectionTime, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore, WKWindowFeatures,
};

use crate::requests::{DialogRequest, FileRequest};
use pw_core::profile::Profile;

/// One process pool for every page. A fresh configuration comes with a pool of its own, and WebKit fills a pool's
/// map of the user's installed fonts when the pool's first page is created, with a synchronous query of every
/// font face to the font server on the main thread (about 300 ms for macOS 26's ~3,900 faces, more on battery):
/// every new tab paid it, a main-thread stall each. Sharing the pool, only the first page does. Pages still get
/// a WebContent process each (same-site pages too), and a closed page's process still exits.
#[allow(deprecated)] // "no longer has any effect": it still decides which pool's caches a page uses.
fn process_pool(mtm: MainThreadMarker) -> Retained<objc2_web_kit::WKProcessPool> {
    // Never released: as the process ends, this thread's storage goes in no set order, and the pool's teardown
    // calls back into Purowser (the notification provider) whose storage may be gone already. The process ends
    // anyway.
    thread_local! {
        static POOL: std::cell::OnceCell<std::mem::ManuallyDrop<Retained<objc2_web_kit::WKProcessPool>>> = const { std::cell::OnceCell::new() };
    }
    POOL.with(|p| {
        Retained::clone(p.get_or_init(|| {
            std::mem::ManuallyDrop::new(unsafe { objc2_web_kit::WKProcessPool::new(mtm) })
        }))
    })
}

/// `window.browser`, as Safari's pages have it (a page's way to message an extension that lets it): WebKit puts
/// it there itself for a web view whose configuration has an extension controller. Ours has none loaded and keeps
/// nothing on disk; one for every page. Without the class (macOS before 15.4) pages are as before.
fn page_extension_controller(config: &WKWebViewConfiguration) {
    thread_local! {
        static CONTROLLER: std::cell::OnceCell<Option<Retained<objc2::runtime::NSObject>>> = const { std::cell::OnceCell::new() };
    }
    // SAFETY: WebKit's extension classes by name, each entry checked to exist; on the main thread (a
    // configuration is made there).
    unsafe {
        let takes: bool =
            msg_send![config, respondsToSelector: objc2::sel!(setWebExtensionController:)];
        if !takes {
            return;
        }
        CONTROLLER.with(|c| {
            let controller = c.get_or_init(|| {
                let class = objc2::runtime::AnyClass::get(c"WKWebExtensionController")?;
                let settings = objc2::runtime::AnyClass::get(c"WKWebExtensionControllerConfiguration")?;
                let in_memory: bool =
                    msg_send![settings, respondsToSelector: objc2::sel!(nonPersistentConfiguration)];
                if !in_memory {
                    return None;
                }
                let settings: Retained<objc2::runtime::NSObject> =
                    msg_send![settings, nonPersistentConfiguration];
                let alloc: objc2::rc::Allocated<objc2::runtime::NSObject> = msg_send![class, alloc];
                msg_send![alloc, initWithConfiguration: &*settings]
            });
            if let Some(controller) = controller {
                let _: () = msg_send![config, setWebExtensionController: &**controller];
            }
        });
    }
}

thread_local! {
    /// The private windows' data store (D-43): one object while any private window lives, in memory only.
    static PRIVATE_STORE: RefCell<Option<Retained<WKWebsiteDataStore>>> = const { RefCell::new(None) };
}

/// The private windows' data store, made with the first one. Not given the network proxy: private traffic is neither
/// recorded nor decrypted.
fn private_store(mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
    PRIVATE_STORE.with(|s| {
        s.borrow_mut()
            .get_or_insert_with(|| unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) })
            .clone()
    })
}

/// The last private window closed: its store goes (with its pages, WebKit drops what it held); the next private
/// window starts empty.
pub fn forget_private_store() {
    PRIVATE_STORE.with(|s| *s.borrow_mut() = None);
}

/// Values derived from the profile and used in every page's configuration.
#[derive(Clone)]
pub struct PageConfig {
    pub store_id: [u8; 16],
    pub user_agent_suffix: String,
    /// A private window's (D-43): the launch's in-memory data store, off the network proxy.
    pub private: bool,
}

impl PageConfig {
    pub fn for_profile(profile: &Profile) -> Self {
        Self {
            store_id: profile.store_id(),
            user_agent_suffix: safari_ua_suffix(),
            private: false,
        }
    }

    /// The same for a private window.
    pub fn private(&self) -> Self {
        Self {
            private: true,
            ..self.clone()
        }
    }

    /// The profile's data store (cookies, storage, caches), with its proxy set. One object for the whole process:
    /// WebKit drops the object (and settings made on it, like the proxy) once no page uses it, and hands out a fresh
    /// one for the same identifier after that.
    pub fn data_store(&self, mtm: MainThreadMarker) -> Retained<WKWebsiteDataStore> {
        if self.private {
            return private_store(mtm);
        }
        thread_local! {
            static STORE: RefCell<Option<([u8; 16], Retained<WKWebsiteDataStore>)>> = const { RefCell::new(None) };
        }
        if let Some(s) = STORE.with(|s| {
            s.borrow()
                .as_ref()
                .filter(|(id, _)| *id == self.store_id)
                .map(|(_, s)| s.clone())
        }) {
            return s;
        }
        // NSUUID::from_bytes trips objc2-foundation 0.3.2's debug encoding check; build it from the string form.
        let uuid = NSUUID::from_string(&NSString::from_str(&pw_core::profile::format_uuid(
            &self.store_id,
        )))
        .expect("valid UUID");
        let store = unsafe { WKWebsiteDataStore::dataStoreForIdentifier(&uuid, mtm) };
        crate::net::configure_store(&store);
        STORE.with(|s| *s.borrow_mut() = Some((self.store_id, store.clone())));
        store
    }

    pub fn make(&self, mtm: MainThreadMarker) -> Retained<WKWebViewConfiguration> {
        unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            #[allow(deprecated)]
            config.setProcessPool(&process_pool(mtm));
            config.setWebsiteDataStore(&self.data_store(mtm));
            config
                .setApplicationNameForUserAgent(Some(&NSString::from_str(&self.user_agent_suffix)));
            let prefs = config.preferences();
            // A browser nobody watches gets it only where its full screen can be kept off the screen (`full_screen`).
            prefs.setElementFullscreenEnabled(
                crate::full_screen::available() || !crate::unseen::on(),
            );
            prefs.setJavaScriptCanOpenWindowsAutomatically(false);
            safari_features(&prefs);
            page_extension_controller(&config);
            // The browser's own pages (`purowser://history`): every tab can show them only if it knows them now. A
            // private window's tabs never show them (D-43: they keep nothing; History opens in a normal window).
            if !self.private {
                crate::internal_pages::register(mtm, &config);
            }
            // `view-source:` addresses, private windows' too (their source comes with their own session).
            crate::view_source::register(mtm, &config);
            // WebKit's developer extras: "Inspect Element" in the page's context menu, and the Web Inspector opening
            // at all (View → Developer → Show Web Inspector, F12). `isInspectable` alone only allows attaching from
            // another app's developer tools.
            let yes = objc2_foundation::NSNumber::new_bool(true);
            let _: () = msg_send![&*prefs, setValue: &*yes, forKey: &*NSString::from_str("developerExtrasEnabled")];
            // Test builds: WebKit's mock camera and microphone, so tests of the permission prompt never reach the
            // real devices or macOS's own prompt (which shows on the tester's screen and waits).
            if cfg!(feature = "test-hooks") && std::env::var_os("PUROWSER_MOCK_CAPTURE").is_some() {
                let sel = objc2::sel!(_setMockCaptureDevicesEnabled:);
                let responds: bool = msg_send![&*prefs, respondsToSelector: sel];
                if responds {
                    let _: () = msg_send![&*prefs, _setMockCaptureDevicesEnabled: true];
                }
            }
            config
        }
    }
}

/// WKWebView's default UA lacks "Version/x Safari/y", so some sites (e.g. Google) serve a legacy UI. The version is
/// the installed Safari's, which ships with the engine the pages run in: a site then sees the same string from both.
/// Without a Safari to read (it can't be removed, but a stripped system may lack it), the version that came with
/// this macOS: 14 → 17.0, 15 → 18.0, 26+ → the same number.
fn safari_ua_suffix() -> String {
    let version = installed_safari_version().unwrap_or_else(|| {
        let major = NSProcessInfo::processInfo()
            .operatingSystemVersion()
            .majorVersion;
        format!("{}.0", if major >= 26 { major } else { major + 3 })
    });
    format!("Version/{version} Safari/605.1.15")
}

/// The whole user agent a page of ours sends (the engine's fixed start, then `safari_ua_suffix`): for a request the
/// browser sends itself, which must name the same browser.
pub fn user_agent() -> String {
    format!(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) {}",
        safari_ua_suffix()
    )
}

/// The installed Safari's version as its user agent says it ("26.1", "18.3.1").
pub fn installed_safari_version() -> Option<String> {
    let bundle = objc2_foundation::NSBundle::bundleWithPath(&NSString::from_str(
        "/Applications/Safari.app",
    ))?;
    let version = bundle
        .objectForInfoDictionaryKey(&NSString::from_str("CFBundleShortVersionString"))?
        .downcast::<NSString>()
        .ok()?
        .to_string();
    safari_version(&version).then_some(version)
}

/// Whether `v` is a version as a user agent carries one: numbers with dots between, nothing else.
fn safari_version(v: &str) -> bool {
    !v.is_empty()
        && v.len() <= 16
        && v.split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// What a page's own window shows around the page, in points: the toolbar above it, the frame's edges beside and
/// below.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Around {
    pub top: f64,
    pub left: f64,
    pub bottom: f64,
    pub right: f64,
}

thread_local! {
    /// For a page parked outside its window (an agent's, on the stage): what its window shows around it there, by
    /// the web view's address.
    static AROUND: RefCell<std::collections::HashMap<usize, Around>> = RefCell::new(std::collections::HashMap::new());
    /// WebKit's switches for the interfaces Safari shows and a web view doesn't (`safari_features`), looked up once.
    static SAFARI_FEATURES: std::cell::OnceCell<Vec<Retained<AnyObject>>> = const { std::cell::OnceCell::new() };
}

/// `wv`'s page is parked outside its window: what that window shows around the page, so the page reads the same
/// window frame there as when it is shown (`window_frame`).
pub fn set_around(wv: &WKWebView, around: Around) {
    AROUND.with(|a| {
        a.borrow_mut()
            .insert(std::ptr::from_ref(wv) as usize, around)
    });
}

/// The frame of the window `wv`'s page is in, in screen points: what the page reads as `outerWidth`,
/// `outerHeight`, `screenX` and `screenY`. A parked page gets the frame its own window would have around where
/// it is now, so those and the screen points of its events agree, as they do in a window a person uses.
fn window_frame(wv: &WKWebView) -> objc2_foundation::NSRect {
    let Some(window) = wv.window() else {
        return objc2_foundation::NSRect::ZERO;
    };
    let parked = window.isKindOfClass(<crate::native_ui::AgentStage as objc2::ClassType>::class());
    let around = parked
        .then(|| AROUND.with(|a| a.borrow().get(&(std::ptr::from_ref(wv) as usize)).copied()))
        .flatten();
    match around {
        Some(a) => {
            let r = window.convertRectToScreen(wv.convertRect_toView(wv.bounds(), None));
            objc2_foundation::NSRect::new(
                objc2_foundation::NSPoint::new(r.origin.x - a.left, r.origin.y - a.bottom),
                objc2_foundation::NSSize::new(
                    r.size.width + a.left + a.right,
                    r.size.height + a.top + a.bottom,
                ),
            )
        }
        None => window.frame(),
    }
}

/// Interfaces Safari shows to every page and a web view only when asked: Digital Credentials, the media session
/// coordinator. A page that looks for them finds them, as in Safari. Each is one of WebKit's own feature switches
/// (private; a WebKit without them leaves the page as it was).
///
/// Not Apple Pay (and with it Payment Request): the system shows its payment sheet only for an app that holds
/// the entitlement for it. Without it a page was told Apple Pay is there, showed its button, and got the session
/// cancelled at once, for the user as for an agent. Not Push either: a page allowed to notify that subscribed was
/// told "no connection to push daemon" (the system's push service is Safari's own). An interface that isn't there
/// is the lesser difference from Safari than one that never works.
const SAFARI_FEATURE_KEYS: [&str; 2] = [
    "DigitalCredentialsEnabled",
    "MediaSessionCoordinatorEnabled",
];

fn safari_features(prefs: &objc2_web_kit::WKPreferences) {
    let class = <objc2_web_kit::WKPreferences as objc2::ClassType>::class();
    let (list, set) = (objc2::sel!(_features), objc2::sel!(_setEnabled:forFeature:));
    if class.class_method(list).is_none() || !prefs.respondsToSelector(set) {
        return;
    }
    SAFARI_FEATURES.with(|found| {
        let found = found.get_or_init(|| {
            let all: Option<Retained<objc2_foundation::NSArray<AnyObject>>> =
                unsafe { msg_send![class, _features] };
            all.map(|all| {
                all.iter()
                    .filter(|f| {
                        let key: Option<Retained<NSString>> = unsafe { msg_send![&**f, key] };
                        key.is_some_and(|k| SAFARI_FEATURE_KEYS.contains(&k.to_string().as_str()))
                    })
                    .collect()
            })
            .unwrap_or_default()
        });
        for feature in found {
            let _: () = unsafe { msg_send![prefs, _setEnabled: true, forFeature: &**feature] };
        }
    });
}

/// Things that happen in a page.
#[derive(Debug, Clone)]
pub enum PageEvent {
    /// URL, title, loading, progress, back/forward, or security state changed; read current values from `Page`.
    StateChanged,
    Started,
    Committed,
    Finished,
    Failed {
        code: isize,
        message: String,
        url: Option<String>,
        /// The site did answer: with this error status, and nothing that can be shown.
        answered: Option<u16>,
    },
    /// The navigation was cancelled (stop, or replaced by another navigation). Not an error.
    Cancelled,
    ContentProcessTerminated,
    /// The page called `window.close()`.
    CloseRequested,
    /// ⌘-click / middle-click on a link: open it in a new tab.
    OpenInNewTab {
        url: String,
        background: bool,
    },
    /// `alert` / `confirm` / `prompt`; must be answered (see `requests`).
    Dialog(Rc<DialogRequest>),
    /// `<input type=file>`; must be answered.
    FileChooser(Rc<FileRequest>),
    DownloadStarted {
        path: String,
    },
    DownloadFinished {
        path: String,
    },
    DownloadFailed {
        path: String,
        message: String,
    },
    /// What the user did on the page while it is being recorded: one JSON message from the recorder.
    Recorded(String),
    /// What the page did, from observe mode's hooks: one JSON message.
    Observed(String),
    /// The user's passwords script: a sign-in form was sent, or a sign-in field pressed. One JSON message; it may
    /// hold a password, so it is never logged or journaled (its `Debug` shows nothing of it).
    Password(PasswordMessage),
    /// The page changed its own icon after it loaded: the new `<link rel=icon>` address (empty: none).
    IconChanged(String),
    /// With the Agent Inspector open on the page (`control::look::watch`): it began to scroll (`true`), or isn't as it
    /// was any more and has stopped.
    Inspected {
        scrolling: bool,
    },
    /// The pointer came over a link (its address), or left it.
    LinkHovered(Option<String>),
    /// A link to another app (`mailto:`, `tel:`, app schemes). The shell asks before opening it.
    ExternalUrl {
        url: String,
    },
}

/// Schemes the web view handles itself; anything else is handed to another app after confirmation.
const WEB_SCHEMES: &[&str] = &[
    "http",
    "https",
    "file",
    "about",
    "data",
    "blob",
    "javascript",
    "view-source",
];

/// Whether WebKit says this navigation is a server redirect of one it already asked about.
fn is_redirect(action: &WKNavigationAction) -> bool {
    let known: bool = unsafe { msg_send![action, respondsToSelector: objc2::sel!(_isRedirect)] };
    known && unsafe { msg_send![action, _isRedirect] }
}

/// Whether a navigation is a link clicked with ⌘ or the middle button, which opens in a new tab (`Some`: behind the
/// current one, unless ⇧ was down too) instead of here.
fn link_to_new_tab(wv: &WKWebView, action: &WKNavigationAction) -> Option<bool> {
    let (is_link, mods, middle) = unsafe {
        (
            action.navigationType() == WKNavigationType::LinkActivated,
            action.modifierFlags(),
            action.buttonNumber() == 2,
        )
    };
    // A page that hasn't loaded anything yet is the new tab itself: a popup WebKit just made for "Open Link in New
    // Tab" gets the link's navigation with the click that started it. Opening it elsewhere again left this tab blank
    // and opened a second one.
    let fresh = unsafe { wv.URL().is_none() && !wv.canGoBack() };
    // A server redirect asks again with the click that started it: the link was already sent where it goes. Taken
    // for a click of its own, it stopped the new tab halfway (blank, with the site's icon) and opened a second one.
    let fresh = fresh || is_redirect(action);
    // "Open Link" from the page's menu: WebKit's navigation for it comes as a middle click's, which opened the link
    // in a new tab behind instead of here. The menu said where (`take_popup_here`).
    let menu_here = is_link && middle && crate::webview::take_popup_here(wv);
    (is_link && !fresh && !menu_here && (mods.contains(NSEventModifierFlags::Command) || middle))
        .then(|| !mods.contains(NSEventModifierFlags::Shift))
}

/// WebKit's storage-access questions (`PageDelegate::storage_access`), the older and the newer.
fn is_storage_access_panel(sel: objc2::runtime::Sel) -> bool {
    sel == objc2::sel!(_webView:requestStorageAccessPanelForDomain:underCurrentDomain:completionHandler:)
        || sel
            == objc2::sel!(
                _webView:requestStorageAccessPanelForDomain:underCurrentDomain:forQuirkDomains:completionHandler:
            )
}

/// An agent's page was asked for a frame's storage access: refused, and said in the log (never on the screen).
fn storage_access_refused(requesting: &NSString, current: &NSString) {
    crate::log::log(format!(
        "an agent's page: storage access for {requesting} under {current} refused without asking the user"
    ));
}

/// Synchronous popup hook: create a page with the configuration WebKit provides and return its WKWebView.
/// `None` blocks the popup.
pub type PopupHook = Box<dyn Fn(Retained<WKWebViewConfiguration>) -> Option<Retained<WKWebView>>>;
pub type Sink = Rc<dyn Fn(PageEvent)>;

pub struct DelegateIvars {
    sink: Sink,
    popup: RefCell<Option<PopupHook>>,
    /// Where this page's downloads go (an agent's folder); `None`: the downloads directory.
    downloads: RefCell<Option<std::path::PathBuf>>,
    /// The main frame's current document is parsed (`DOMContentLoaded`), as WebKit tells it.
    parsed: std::cell::Cell<bool>,
    /// A main-frame navigation started and nothing of it committed yet (nor did it fail).
    arriving: std::cell::Cell<bool>,
    /// This page's web view (its address): a popup shares its opener's content controller, so a script message is
    /// taken only from the web view it came from.
    webview: std::cell::Cell<usize>,
    /// The main frame's last HTTP response: its status and `Retry-After` seconds.
    response: std::cell::Cell<Option<(u16, Option<u32>)>>,
    /// The current document's requests that bring content (fetch, XHR, script), as WebKit reports them
    /// (`track_loads`).
    loads: RefCell<Loads>,
    /// The link the pointer is over, as last told (`LinkHovered`).
    hovered: RefCell<Option<String>>,
    /// The main frame's last navigation failed before its document came (`didFailProvisionalNavigation`, not a
    /// cancel): when, WebKit's error code, and its message. Gone when the next navigation starts or commits.
    failed: RefCell<Option<LoadFailure>>,
    /// When a document of the main frame last came (`didCommitNavigation`).
    committed: std::cell::Cell<Option<std::time::Instant>>,
    /// When something was last done in the page: its agent's action, the user taking it over.
    acted: std::cell::Cell<Option<std::time::Instant>>,
    /// When a navigation of the main frame last became a download.
    downloaded: std::cell::Cell<Option<std::time::Instant>>,
    /// An agent's page: its navigations follow the user's site policies (D-49).
    agent: std::cell::Cell<bool>,
    /// The site of the last navigation stopped by a `block` policy, until the agent's next look takes it.
    blocked: RefCell<Option<String>>,
    /// The main frame's navigation on its way posts a form, and the document shown was reached by one: loading it
    /// again sends the form again.
    posting: std::cell::Cell<bool>,
    posted: std::cell::Cell<bool>,
    /// Counts the delegates alive (test hooks: a closed page's must go).
    #[cfg(feature = "test-hooks")]
    _alive: Alive,
}

/// A navigation that failed before its document came (`Page::load_failure`).
#[derive(Clone, Debug)]
pub struct LoadFailure {
    pub at: std::time::Instant,
    /// `NSURLErrorDomain`'s code (-1003: no such host, -1005: connection lost…) or WebKit's.
    pub code: isize,
    pub url_error: bool,
    pub message: String,
    /// The address that failed, as WebKit names it.
    pub url: Option<String>,
    /// The page's agent has been told of it.
    pub told: bool,
}

/// A page's content-bringing requests since its document committed.
#[derive(Default)]
struct Loads {
    /// WebKit reports this page's loads at all.
    tracked: bool,
    /// Those in flight, by WebKit's id for the load.
    open: std::collections::HashMap<u64, Load>,
    /// When one last started or ended.
    last: Option<std::time::Instant>,
    /// How many the site refused with 429 or 503.
    refused: u32,
    /// The data requests that started lately, ended or not, each as its address (hashed, without a fragment), when
    /// it started and WebKit's id: what says whether another went to the same address about then
    /// (`Page::loads_unconfirmed`). Oldest first.
    seen: std::collections::VecDeque<(u64, std::time::Instant, u64)>,
    /// When the youngest one dropped from `seen` for room started: of the requests up to then, not all are known.
    seen_lost: Option<std::time::Instant>,
    /// Requests that left `open` for their age (they no longer hold the page back), by WebKit's id: one that ends
    /// after all still counts a refusal (429, 503). The newest `LOADS_LATE` only.
    late: std::collections::VecDeque<u64>,
}

/// `open` is looked through for old requests once it holds this many.
const OPEN_AGE_FROM: usize = 64;
/// A request in flight this long leaves `open` (it stopped holding the page back long before, at 3 s).
const OPEN_KEEP: std::time::Duration = std::time::Duration::from_secs(60);
/// The most ids `Loads::late` keeps.
const LOADS_LATE: usize = 256;

impl Loads {
    /// Requests long in flight leave `open` for `late`: a page that keeps some open for good (a long poll, a
    /// stream, an answer WebKit never tells) doesn't grow it.
    fn age(&mut self) {
        if self.open.len() < OPEN_AGE_FROM {
            return;
        }
        let old: Vec<u64> = self
            .open
            .iter()
            .filter(|(_, l)| l.started.elapsed() >= OPEN_KEEP)
            .map(|(id, _)| *id)
            .collect();
        for id in old {
            self.open.remove(&id);
            if self.late.len() >= LOADS_LATE {
                self.late.pop_front();
            }
            self.late.push_back(id);
        }
    }

    /// A request ended: true when it was one of `open` (it counts); one aged out of it counts its refusal only.
    fn end(&mut self, id: u64, refused: bool) -> bool {
        if self.open.remove(&id).is_some() {
            if refused {
                self.refused += 1;
            }
            return true;
        }
        if let Some(at) = self.late.iter().position(|l| *l == id) {
            self.late.remove(at);
            if refused {
                self.refused += 1;
            }
        }
        false
    }
}

/// How long a request stays in `Loads::seen`, and the most it holds.
const LOAD_SEEN_FOR: std::time::Duration = std::time::Duration::from_secs(10);
const LOADS_SEEN: usize = 512;

/// A request's address as `Loads::seen` keeps it.
fn address_key(url: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    url.split('#').next().unwrap_or(url).hash(&mut h);
    h.finish()
}

/// One content-bringing request in flight.
struct Load {
    started: std::time::Instant,
    /// WebKit's `_WKResourceLoadInfoResourceType`.
    kind: isize,
    host: String,
    /// Its address, to ask the page whether it has ended (`Page::loads_unconfirmed`); none for one too long to
    /// be worth sending there.
    url: Option<String>,
    /// Not a GET (a POST may bring content too: a GraphQL query).
    sends: bool,
    /// Sent past the browser's kept copy (`Pragma: no-cache` and nothing to ask "modified since?" with, as a page's
    /// `cache: 'no-store'` or `'reload'` sends it): never answered "not modified", so its end is always told. A
    /// request that carries `If-None-Match` or `If-Modified-Since` may be, whatever else it says (a page that adds
    /// `Pragma: no-cache` itself is still asked whether the kept copy holds).
    past_kept_copy: bool,
}

/// The longest address of a request that is kept to ask the page about.
const LOAD_URL_MAX: usize = 2048;

/// This WebKit says when a document is parsed (the private callback fired at least once in this launch).
static PARSED_IS_TOLD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `Page::data_loads`: the page's content-bringing requests, as of now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DataLoads {
    /// Those in flight, not counting ones in flight for longer than the caller's limit (a long poll, a stream).
    pub in_flight: usize,
    /// How long the oldest one in flight has been (ms), whatever its age.
    pub oldest_ms: u64,
    /// How long ago one last started or ended (ms); `None`: none since the document committed.
    pub quiet_ms: Option<u64>,
    /// Those the site refused (429, 503) since the document committed.
    pub refused: u32,
    /// Of those in flight: fetch and XHR requests to the page's own site (not a script, not another site's).
    pub own_in_flight: usize,
}

/// The most requests the page is asked about at once (`Page::loads_unconfirmed`).
const IN_FLIGHT_ASKED: usize = 16;

/// WebKit's `_WKResourceLoadInfoResourceType` values for requests that bring a page its content: fetch, script,
/// XMLHttpRequest. Images, fonts, styles, beacons, pings and sub-frames' documents don't count, as in the page's
/// own tracker (`activity_start.js`).
const DATA_LOAD_TYPES: [isize; 3] = [5, 10, 12];

/// WebKit's private "the page plays sound" property; observed where it exists (tab speaker icons).
const AUDIO_KEY: &str = "_isPlayingAudio";

fn plays_audio_known(webview: &WKWebView) -> bool {
    unsafe { msg_send![webview, respondsToSelector: objc2::sel!(_isPlayingAudio)] }
}

const KVO_KEYS: [&str; 8] = [
    "URL",
    "title",
    "loading",
    "estimatedProgress",
    "canGoBack",
    "canGoForward",
    "hasOnlySecureContent",
    // Element full screen begins or ends (macOS 13.3+): the window places the page again once WebKit gives it
    // back.
    "fullscreenState",
];

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWPageDelegate"]
    #[ivars = DelegateIvars]
    struct PageDelegate;

    unsafe impl NSObjectProtocol for PageDelegate {
        /// The storage-access answer is declared for an agent's page only: WebKit asks the user itself in the user's
        /// own tabs (`storage_access`). WebKit reads this when the UI delegate is set (`Page::set_agent` sets it
        /// again).
        #[unsafe(method(respondsToSelector:))]
        fn responds_to_selector(&self, sel: objc2::runtime::Sel) -> Bool {
            if is_storage_access_panel(sel) && !self.ivars().agent.get() {
                return Bool::NO;
            }
            unsafe { msg_send![super(self), respondsToSelector: sel] }
        }
    }

    impl PageDelegate {
        /// WebKit's private `WKNavigationDelegatePrivate` callback for the main frame's `DOMContentLoaded` (not
        /// in the public protocol, so declared here). It comes from the UI process's own record of the load, so a
        /// page busy with its scripts can't delay the answer the way a script call to it would
        /// (`control::wait_loaded`). Without it (a WebKit that dropped it), `parsed` stays false and the load wait
        /// asks the page instead.
        #[unsafe(method(_webView:navigationDidFinishDocumentLoad:))]
        fn did_finish_document(&self, wv: &WKWebView, _nav: Option<&WKNavigation>) {
            self.ivars().parsed.set(true);
            PARSED_IS_TOLD.store(true, std::sync::atomic::Ordering::Relaxed);
            // An agent's page gets the keyboard once its document is parsed, or its load finished, whichever
            // comes first: a page whose load never ends (pictures, trackers) has it too (later, out of this
            // callback).
            crate::window::agent_focus_when_ready(wv);
        }

        /// WebKit's private `_WKResourceLoadDelegate`: a request of the page went out. It comes from the network
        /// side, so nothing in the page's world shows it. Only state is kept here.
        #[unsafe(method(webView:resourceLoad:didSendRequest:))]
        fn load_started(&self, _wv: &WKWebView, load: &AnyObject, request: &NSURLRequest) {
            let (id, kind): (u64, isize) =
                unsafe { (msg_send![load, resourceLoadID], msg_send![load, resourceType]) };
            if DATA_LOAD_TYPES.contains(&kind) {
                let started = std::time::Instant::now();
                let host = request
                    .URL()
                    .and_then(|u| u.host())
                    .map(|h| h.to_string())
                    .unwrap_or_default();
                let url = request
                    .URL()
                    .and_then(|u| u.absoluteString())
                    .map(|u| u.to_string());
                let key = address_key(url.as_deref().unwrap_or_default());
                let url = url.filter(|u| u.len() <= LOAD_URL_MAX);
                let mut loads = self.ivars().loads.borrow_mut();
                while loads
                    .seen
                    .front()
                    .is_some_and(|(_, at, _)| at.elapsed() >= LOAD_SEEN_FOR)
                {
                    loads.seen.pop_front();
                }
                if loads.seen.len() >= LOADS_SEEN {
                    loads.seen_lost = loads.seen.pop_front().map(|(_, at, _)| at);
                }
                loads.seen.push_back((key, started, id));
                let sends = request
                    .HTTPMethod()
                    .is_some_and(|m| m.to_string() != "GET");
                let header =
                    |name: &str| request.valueForHTTPHeaderField(&NSString::from_str(name));
                let past_kept_copy = header("Pragma")
                    .is_some_and(|v| v.to_string().to_ascii_lowercase().contains("no-cache"))
                    && header("If-None-Match").is_none()
                    && header("If-Modified-Since").is_none();
                loads.age();
                loads.open.insert(
                    id,
                    Load {
                        started,
                        kind,
                        host,
                        url,
                        sends,
                        past_kept_copy,
                    },
                );
                loads.last = Some(started);
            }
        }

        /// The same delegate: a request ended (answered, failed or cancelled).
        #[unsafe(method(webView:resourceLoad:didCompleteWithError:response:))]
        fn load_ended(
            &self,
            _wv: &WKWebView,
            load: &AnyObject,
            _error: Option<&NSError>,
            response: Option<&objc2_foundation::NSURLResponse>,
        ) {
            let id: u64 = unsafe { msg_send![load, resourceLoadID] };
            let status = response
                .and_then(|r| r.downcast_ref::<objc2_foundation::NSHTTPURLResponse>())
                .map(|r| r.statusCode());
            let mut loads = self.ivars().loads.borrow_mut();
            // One of the document before this one, or not a data request: not counted (one long in flight counts
            // its refusal only).
            if !loads.end(id, matches!(status, Some(429 | 503))) {
                return;
            }
            loads.last = Some(std::time::Instant::now());
        }
    }

    unsafe impl WKNavigationDelegate for PageDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy(
            &self,
            wv: &WKWebView,
            action: &WKNavigationAction,
            handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            unsafe {
                // D-49: an agent's tab never reaches a site the user blocked for agents: decided here, before the
                // request (a link, a redirect, a frame's page), so the site doesn't see the tab at all.
                if self.ivars().agent.get()
                    && let Some(url) = action.request().URL().and_then(|u| u.absoluteString())
                    && let Some((site, entry, _)) = crate::site_policy::for_url(&url.to_string())
                    && entry.policy == pw_core::site_policies::Policy::Block
                {
                    crate::log::log(format!("site policy: an agent's tab stopped before {site} (block)"));
                    // Only the tab's own move is the agent's to hear about: a frame of the blocked site inside an
                    // allowed page just stays empty, and the agent's call on that page goes on.
                    if action.targetFrame().is_none_or(|f| f.isMainFrame()) {
                        *self.ivars().blocked.borrow_mut() = Some(site);
                    }
                    handler.call((WKNavigationActionPolicy::Cancel,));
                    return;
                }
                // The browser's passes to its own pages and to the source viewer are for the next main-frame
                // navigation only, whatever it is.
                let main_to = action
                    .targetFrame()
                    .is_some_and(|f| f.isMainFrame())
                    .then(|| {
                        action
                            .request()
                            .URL()
                            .and_then(|u| u.absoluteString())
                            .map(|u| u.to_string())
                            .unwrap_or_default()
                    });
                if main_to.is_some() {
                    // Asked again for each redirect: a form answered with a redirect ends in a page that was read.
                    let posts = action
                        .request()
                        .HTTPMethod()
                        .is_some_and(|m| m.to_string().eq_ignore_ascii_case("POST"));
                    self.ivars().posting.set(posts);
                }
                let sent_here = main_to
                    .as_deref()
                    .is_some_and(|to| crate::internal_pages::take_allowance(wv, to));
                let source_sent = main_to
                    .as_deref()
                    .is_some_and(|to| crate::view_source::take_allowance(wv, to));
                // The proxy is about to see this navigation's request: tell it which page makes it.
                if action.targetFrame().is_some_and(|f| f.isMainFrame())
                    && let Some(url) = action.request().URL().and_then(|u| u.absoluteString())
                {
                    let (view, url) = (wv as *const WKWebView as usize, url.to_string());
                    // A sign-in the assistant started in this tab ends here: the browser takes its redirect
                    // (nothing is loaded from that address), and the tab goes.
                    if crate::assistant::sign_in_redirect(view, &url) {
                        (self.ivars().sink)(PageEvent::CloseRequested);
                        handler.call((WKNavigationActionPolicy::Cancel,));
                        return;
                    }
                    crate::net::navigation_decided(view, url);
                }
                if let Some(url) = action.request().URL() {
                    let scheme = url.scheme().map(|s| s.to_string().to_ascii_lowercase()).unwrap_or_default();
                    // The browser's own pages: only a user's tab, in its main frame, sent there by the browser (or
                    // going back, forward or reloading); never a web page's link, redirect, frame or popup.
                    if scheme == crate::internal_pages::SCHEME {
                        let address = url.absoluteString().map(|u| u.to_string()).unwrap_or_default();
                        let main = action.targetFrame().is_some_and(|f| f.isMainFrame());
                        let sent = sent_here;
                        let known_here = wv
                            .configuration()
                            .urlSchemeHandlerForURLScheme(&NSString::from_str(crate::internal_pages::SCHEME))
                            .is_some();
                        let again = matches!(
                            action.navigationType(),
                            WKNavigationType::BackForward | WKNavigationType::Reload
                        );
                        let ok = !self.ivars().agent.get()
                            && known_here
                            && main
                            && crate::internal_pages::known(&address)
                            && (sent || again);
                        if !ok {
                            crate::log::log("internal page: a navigation the browser didn't send was stopped");
                        }
                        handler.call((if ok {
                            WKNavigationActionPolicy::Allow
                        } else {
                            WKNavigationActionPolicy::Cancel
                        },));
                        return;
                    }
                    // A source shown as a page: a user's tab's main frame only, and never where a web page sends it.
                    if scheme == pw_core::source_view::SCHEME {
                        let address = url.absoluteString().map(|u| u.to_string()).unwrap_or_default();
                        let main = action.targetFrame().is_some_and(|f| f.isMainFrame());
                        let again = matches!(
                            action.navigationType(),
                            WKNavigationType::BackForward | WKNavigationType::Reload
                        );
                        let from_viewer = action
                            .sourceFrame()
                            .and_then(|f| f.request().URL())
                            .and_then(|u| u.scheme())
                            .is_some_and(|s| s.to_string() == pw_core::source_view::SCHEME);
                        // The browser sent it (once), the tab goes back, forward or reloads, or it is a link in a
                        // viewer itself. Never a web page's: its link, script, redirect, frame or popup would have
                        // the browser fetch another site's page with the user's cookies.
                        let ok = !self.ivars().agent.get() && main && (source_sent || again || from_viewer);
                        if !ok {
                            crate::log::log("view source: a navigation the browser didn't send was stopped");
                            handler.call((WKNavigationActionPolicy::Cancel,));
                            return;
                        }
                        // A viewer's link with ⌘ or the middle button: that source in a new tab, as any link.
                        if let Some(background) = link_to_new_tab(wv, action) {
                            (self.ivars().sink)(PageEvent::OpenInNewTab { url: address, background });
                            handler.call((WKNavigationActionPolicy::Cancel,));
                            return;
                        }
                        handler.call((WKNavigationActionPolicy::Allow,));
                        return;
                    }
                    if !scheme.is_empty() && !WEB_SCHEMES.contains(&scheme.as_str()) {
                        if let Some(u) = url.absoluteString() {
                            (self.ivars().sink)(PageEvent::ExternalUrl { url: u.to_string() });
                        }
                        handler.call((WKNavigationActionPolicy::Cancel,));
                        return;
                    }
                }
                // A link that asks for its file to be saved (its `download` attribute, which WebKit heeds for the
                // page's own site, `blob:` and `data:`): saved, where it would open a new tab too, and the page stays.
                if action.shouldPerformDownload() {
                    handler.call((WKNavigationActionPolicy::Download,));
                    return;
                }
                if let Some(background) = link_to_new_tab(wv, action) {
                    if let Some(url) = action.request().URL().and_then(|u| u.absoluteString()) {
                        (self.ivars().sink)(PageEvent::OpenInNewTab { url: url.to_string(), background });
                    }
                    handler.call((WKNavigationActionPolicy::Cancel,));
                    return;
                }
            }
            handler.call((WKNavigationActionPolicy::Allow,));
        }

        /// Certificates minted by the session's own CA (network capture, D-14) are trusted here and only here;
        /// everything else gets WebKit's default handling.
        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        fn auth_challenge(
            &self,
            _wv: &WKWebView,
            challenge: &AnyObject,
            handler: &block2::DynBlock<dyn Fn(isize, *const c_void)>,
        ) {
            match crate::net::trust_challenge(challenge) {
                Some(credential) => handler.call((0, credential)), // UseCredential
                None => handler.call((1, std::ptr::null())),       // PerformDefaultHandling
            }
        }

        /// Responses the view can't display, or attachments, become downloads.
        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn decide_response_policy(
            &self,
            _wv: &WKWebView,
            response: &WKNavigationResponse,
            handler: &block2::DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            let http = unsafe { response.response() }
                .downcast::<objc2_foundation::NSHTTPURLResponse>()
                .ok();
            if unsafe { response.isForMainFrame() } {
                // The page's own status (workflow++: error pages, 429, 503), kept with the page.
                let status = http.as_ref().map(|r| {
                    let retry = r
                        .valueForHTTPHeaderField(&NSString::from_str("Retry-After"))
                        .and_then(|v| v.to_string().trim().parse::<u32>().ok());
                    (r.statusCode() as u16, retry)
                });
                self.ivars().response.set(status);
            }
            let attachment = http
                .and_then(|r| r.valueForHTTPHeaderField(&NSString::from_str("Content-Disposition")))
                .is_some_and(|v| v.to_string().to_ascii_lowercase().starts_with("attachment"));
            let as_file = attachment || !unsafe { response.canShowMIMEType() };
            // An error isn't the file that was asked for, whatever its type says: a site that refuses with an answer
            // that can't be shown (429 and an empty `application/octet-stream`) put a stray file among the downloads,
            // and left its page empty without a word.
            let error = self.ivars().response.get().filter(|(status, _)| {
                as_file && *status >= 400 && unsafe { response.isForMainFrame() }
            });
            if let Some((status, _)) = error {
                let url = unsafe { response.response() }
                    .URL()
                    .and_then(|u| u.absoluteString())
                    .map(|u| u.to_string());
                let message = format!("the site answered {status}, with nothing to show");
                self.ivars().failed.replace(Some(LoadFailure {
                    at: std::time::Instant::now(),
                    code: status as isize,
                    url_error: false,
                    message: message.clone(),
                    url: url.clone(),
                    told: false,
                }));
                (self.ivars().sink)(PageEvent::Failed {
                    code: status as isize,
                    message,
                    url,
                    answered: Some(status),
                });
                return handler.call((WKNavigationResponsePolicy::Cancel,));
            }
            handler.call((if as_file {
                WKNavigationResponsePolicy::Download
            } else {
                WKNavigationResponsePolicy::Allow
            },));
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        fn response_became_download(&self, _wv: &WKWebView, r: &WKNavigationResponse, download: &WKDownload) {
            // (A frame's isn't the page's: a page that starts a download by itself often does it in one.)
            if unsafe { r.isForMainFrame() } {
                self.ivars().downloaded.set(Some(std::time::Instant::now()));
            }
            crate::requests::track_download(
                self.mtm(),
                download,
                self.ivars().sink.clone(),
                self.ivars().downloads.borrow().clone(),
            );
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn action_became_download(&self, _wv: &WKWebView, a: &WKNavigationAction, download: &WKDownload) {
            if unsafe { a.targetFrame().is_some_and(|f| f.isMainFrame()) } {
                self.ivars().downloaded.set(Some(std::time::Instant::now()));
            }
            crate::requests::track_download(
                self.mtm(),
                download,
                self.ivars().sink.clone(),
                self.ivars().downloads.borrow().clone(),
            );
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        fn did_start(&self, _wv: &WKWebView, _nav: Option<&WKNavigation>) {
            self.ivars().parsed.set(false);
            self.ivars().arriving.set(true);
            self.ivars().failed.replace(None);
            // Its response comes next, if from the network (not from the cache or history).
            self.ivars().response.set(None);
            (self.ivars().sink)(PageEvent::Started);
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        fn did_commit(&self, wv: &WKWebView, _nav: Option<&WKNavigation>) {
            crate::internal_pages::committed(wv);
            self.ivars().posted.set(self.ivars().posting.replace(false));
            self.ivars().arriving.set(false);
            self.ivars().parsed.set(false);
            self.ivars().failed.replace(None);
            self.ivars().committed.set(Some(std::time::Instant::now()));
            // The link the pointer was over went with the old document.
            if self.ivars().hovered.borrow_mut().take().is_some() {
                (self.ivars().sink)(PageEvent::LinkHovered(None));
            }
            // The new document's requests start from here; the old one's are gone with it.
            let mut loads = self.ivars().loads.borrow_mut();
            let tracked = loads.tracked;
            *loads = Loads { tracked, ..Loads::default() };
            drop(loads);
            (self.ivars().sink)(PageEvent::Committed);
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, wv: &WKWebView, _nav: Option<&WKNavigation>) {
            self.ivars().arriving.set(false);
            // An agent's page gets the keyboard once its load has finished (if its document's parse didn't give it
            // already), as a page opened by an address typed into Safari does: not at its first script, and with no
            // click needed (later, out of this callback).
            crate::window::agent_focus_when_ready(wv);
            (self.ivars().sink)(PageEvent::Finished);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(&self, wv: &WKWebView, _nav: Option<&WKNavigation>, err: &NSError) {
            self.ivars().arriving.set(false);
            if let Some(failure) = self.report_failure(err, Some(wv)) {
                self.ivars().failed.replace(Some(failure));
            }
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, _wv: &WKWebView, _nav: Option<&WKNavigation>, err: &NSError) {
            self.ivars().arriving.set(false);
            self.report_failure(err, None);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn did_terminate(&self, _wv: &WKWebView) {
            self.ivars().arriving.set(false);
            (self.ivars().sink)(PageEvent::ContentProcessTerminated);
        }
    }

    /// The recorder's messages (`pwRecord`, in Purowser's own content world).
    unsafe impl WKScriptMessageHandler for PageDelegate {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive(&self, _ucc: &WKUserContentController, message: &WKScriptMessage) {
            let body = unsafe { message.body() };
            let said = crate::words::described(&body);
            let channel = unsafe { message.name() }.to_string();
            let own = || {
                let frame = unsafe { message.frameInfo() };
                let from = unsafe { message.webView() }
                    .map_or(0, |w| Retained::as_ptr(&w) as usize);
                let main = unsafe { frame.isMainFrame() };
                main && from == self.ivars().webview.get()
            };
            if channel == LOOP_CHANNEL {
                // A private window's page leaves no report on disk (D-43): its store is the in-memory one.
                let private = unsafe { message.webView() }.is_some_and(|w| unsafe {
                    !w.configuration().websiteDataStore().isPersistent()
                });
                if !private {
                    loop_reported(&said);
                }
                return;
            }
            if channel == CARD_CHANNEL {
                // From any frame: the browser checks the digits itself.
                crate::net::add_card(&said);
                return;
            }
            if channel == ICON_CHANNEL {
                if own() {
                    (self.ivars().sink)(PageEvent::IconChanged(said));
                }
                return;
            }
            if channel == INSPECT_CHANNEL {
                if own() {
                    (self.ivars().sink)(PageEvent::Inspected {
                        scrolling: said == "scrolling",
                    });
                }
                return;
            }
            (self.ivars().sink)(if channel == OBSERVE_CHANNEL {
                PageEvent::Observed(said)
            } else if channel == PASSWORD_CHANNEL {
                // Only from this page's own main frame, with the origin WebKit gives (never the script's word).
                let frame = unsafe { message.frameInfo() };
                let from = unsafe { message.webView() }
                    .map_or(0, |w| Retained::as_ptr(&w) as usize);
                if !unsafe { frame.isMainFrame() } || from != self.ivars().webview.get() {
                    return;
                }
                let origin = unsafe { frame.securityOrigin() };
                let (scheme, host, port) = unsafe {
                    (
                        origin.protocol().to_string(),
                        origin.host().to_string(),
                        origin.port(),
                    )
                };
                let origin = if port > 0 {
                    format!("{scheme}://{host}:{port}/")
                } else {
                    format!("{scheme}://{host}/")
                };
                PageEvent::Password(PasswordMessage {
                    origin,
                    json: said,
                })
            } else {
                PageEvent::Recorded(said)
            });
        }
    }

    unsafe impl WKUIDelegate for PageDelegate {
        /// `target=_blank` and `window.open`. The returned WKWebView must use the configuration WebKit provides
        /// (the opener relationship depends on it).
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn create_web_view(
            &self,
            wv: &WKWebView,
            config: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            _features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            // "Open Link" on a `target=_blank` link: the link opens in this tab, not a new one.
            if crate::webview::take_popup_here(wv) {
                unsafe { wv.loadRequest(&action.request()) };
                None
            } else {
                let config: Retained<WKWebViewConfiguration> = config.retain();
                let hook = self.ivars().popup.borrow();
                let opened = hook.as_ref().and_then(|h| h(config));
                // A tab or window a page opens has the keyboard from its start, as in Safari (unlike an address
                // typed in: `window::agent_focus`).
                if let Some(view) = &opened {
                    crate::window::note_focusable(view);
                    // Already on its stage (the tab is made inside the hook): it takes the keyboard there, out of
                    // this callback.
                    let view = view.clone();
                    crate::window::defer(move || crate::window::agent_focus(&view));
                }
                opened
            }
        }

        #[unsafe(method(webViewDidClose:))]
        fn did_close(&self, _wv: &WKWebView) {
            (self.ivars().sink)(PageEvent::CloseRequested);
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn js_alert(&self, _wv: &WKWebView, message: &NSString, _frame: &WKFrameInfo, handler: &block2::DynBlock<dyn Fn()>) {
            (self.ivars().sink)(PageEvent::Dialog(DialogRequest::alert(message, handler)));
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn js_confirm(
            &self,
            _wv: &WKWebView,
            message: &NSString,
            _frame: &WKFrameInfo,
            handler: &block2::DynBlock<dyn Fn(objc2::runtime::Bool)>,
        ) {
            (self.ivars().sink)(PageEvent::Dialog(DialogRequest::confirm(message, handler)));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn js_prompt(
            &self,
            _wv: &WKWebView,
            prompt: &NSString,
            default: Option<&NSString>,
            _frame: &WKFrameInfo,
            handler: &block2::DynBlock<dyn Fn(*mut NSString)>,
        ) {
            (self.ivars().sink)(PageEvent::Dialog(DialogRequest::prompt(prompt, default, handler)));
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn open_panel(
            &self,
            _wv: &WKWebView,
            params: &WKOpenPanelParameters,
            _frame: &WKFrameInfo,
            handler: &block2::DynBlock<dyn Fn(*mut objc2_foundation::NSArray<NSURL>)>,
        ) {
            let (multiple, directories) = unsafe { (params.allowsMultipleSelection(), params.allowsDirectories()) };
            (self.ivars().sink)(PageEvent::FileChooser(FileRequest::new(multiple, directories, handler)));
        }

        /// Camera / microphone: the window asks the user (or applies what they decided for the site).
        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn media_permission(
            &self,
            _wv: &WKWebView,
            origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            kind: WKMediaCaptureType,
            handler: &block2::DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let origin = unsafe {
                let (scheme, host, port) = (origin.protocol().to_string(), origin.host().to_string(), origin.port());
                if port == 0 { format!("{scheme}://{host}") } else { format!("{scheme}://{host}:{port}") }
            };
            let capture = if kind == WKMediaCaptureType::Camera {
                crate::permissions::Capture::Camera
            } else if kind == WKMediaCaptureType::Microphone {
                crate::permissions::Capture::Microphone
            } else {
                crate::permissions::Capture::Both
            };
            (self.ivars().sink)(PageEvent::Dialog(DialogRequest::permission(origin, capture, handler)));
        }
    }

    impl PageDelegate {
        /// WebKit's private navigation delegate method: the key it wraps sites' stored `CryptoKey`s
        /// with. Answered from the profile, a moment later (reading it may wait on macOS's question): WebKit then
        /// never reads its own Keychain item, a second one macOS asked about after every update. No key (`nil`):
        /// the page's store or read of a key fails.
        #[unsafe(method(_webCryptoMasterKeyForWebView:completionHandler:))]
        fn web_crypto_key(&self, _wv: &WKWebView, done: &block2::DynBlock<dyn Fn(*mut NSData)>) {
            let done = done.copy();
            crate::web_keys::key_then(move |key| {
                let data = key.map(|k| NSData::with_bytes(&k));
                done.call((data
                    .as_deref()
                    .map_or(std::ptr::null_mut(), |d| std::ptr::from_ref(d).cast_mut()),));
            });
        }

        /// A frame of another site asks for its cookies under this page's site (the Storage Access API), and WebKit
        /// would ask the user on the screen ("Allow … to use cookies and website data?"). On an agent's page,
        /// which runs unseen, the answer is no, quietly: the agent never puts a question on the user's screen.
        /// Declared for agents' pages only (`respondsToSelector:`).
        #[unsafe(method(_webView:requestStorageAccessPanelForDomain:underCurrentDomain:completionHandler:))]
        fn storage_access(
            &self,
            _wv: &WKWebView,
            requesting: &NSString,
            current: &NSString,
            done: &block2::DynBlock<dyn Fn(Bool)>,
        ) {
            storage_access_refused(requesting, current);
            done.call((Bool::NO,));
        }

        /// The same question for sites that share their sign-in ("… and related websites"), newer WebKits.
        #[unsafe(method(_webView:requestStorageAccessPanelForDomain:underCurrentDomain:forQuirkDomains:completionHandler:))]
        fn storage_access_related(
            &self,
            _wv: &WKWebView,
            requesting: &NSString,
            current: &NSString,
            _related: Option<&AnyObject>,
            done: &block2::DynBlock<dyn Fn(Bool)>,
        ) {
            storage_access_refused(requesting, current);
            done.call((Bool::NO,));
        }

        /// WebKit's private UI delegate question behind `outerWidth`, `outerHeight`, `screenX` and `screenY`: the
        /// frame of the page's window. Unanswered, a page reads 0 × 0, which no window a person uses has.
        #[unsafe(method(_webView:getWindowFrameWithCompletionHandler:))]
        fn get_window_frame(&self, wv: &WKWebView, done: &block2::DynBlock<dyn Fn(objc2_foundation::NSRect)>) {
            done.call((window_frame(wv),));
        }

        /// WebKit's private UI delegate callback: the pointer moved over an element of the page. Its own hit test,
        /// so a link in a frame counts and nothing is added to the page. Only a change is told.
        #[unsafe(method(_webView:mouseDidMoveOverElement:withFlags:userInfo:))]
        fn mouse_over(
            &self,
            _wv: &WKWebView,
            hit: &AnyObject,
            _flags: usize,
            _info: Option<&AnyObject>,
        ) {
            let known: bool = unsafe { msg_send![hit, respondsToSelector: objc2::sel!(absoluteLinkURL)] };
            let link = known
                .then(|| {
                    let url: Option<Retained<NSURL>> = unsafe { msg_send![hit, absoluteLinkURL] };
                    url.and_then(|u| u.absoluteString()).map(|s| s.to_string())
                })
                .flatten()
                .filter(|s| !s.is_empty());
            if *self.ivars().hovered.borrow() != link {
                *self.ivars().hovered.borrow_mut() = link.clone();
                (self.ivars().sink)(PageEvent::LinkHovered(link));
            }
        }

        /// A site asks to show notifications (WebKit's private UI delegate method): the window asks the user,
        /// or applies what they decided. Declined where notifications can't be shown.
        #[unsafe(method(_webView:requestNotificationPermissionForSecurityOrigin:decisionHandler:))]
        fn notification_permission(
            &self,
            _wv: &WKWebView,
            origin: &WKSecurityOrigin,
            handler: &block2::DynBlock<dyn Fn(Bool)>,
        ) {
            if !crate::notifications::supported() {
                return handler.call((Bool::NO,));
            }
            let origin = unsafe {
                let (scheme, host, port) = (origin.protocol().to_string(), origin.host().to_string(), origin.port());
                if port == 0 { format!("{scheme}://{host}") } else { format!("{scheme}://{host}:{port}") }
            };
            (self.ivars().sink)(PageEvent::Dialog(DialogRequest::notification_permission(origin, handler)));
        }

        /// The page menu's "Download Image" and "Download Linked File" (WebKit's private UI delegate method, macOS
        /// 11.3+). Without it WebKit made the download and nobody took it: nothing happened.
        #[unsafe(method(_webView:contextMenuDidCreateDownload:))]
        fn context_menu_download(&self, _wv: &WKWebView, download: &WKDownload) {
            crate::requests::track_download(
                self.mtm(),
                download,
                self.ivars().sink.clone(),
                self.ivars().downloads.borrow().clone(),
            );
        }

        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe_value(
            &self,
            _key: Option<&NSString>,
            _object: Option<&AnyObject>,
            _change: Option<&NSDictionary<NSKeyValueChangeKey, AnyObject>>,
            _context: *mut c_void,
        ) {
            (self.ivars().sink)(PageEvent::StateChanged);
        }
    }
);

impl PageDelegate {
    fn new(mtm: MainThreadMarker, sink: Sink) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(DelegateIvars {
            sink,
            popup: RefCell::new(None),
            downloads: RefCell::new(None),
            parsed: std::cell::Cell::new(false),
            arriving: std::cell::Cell::new(false),
            response: std::cell::Cell::new(None),
            webview: std::cell::Cell::new(0),
            loads: RefCell::default(),
            hovered: RefCell::new(None),
            failed: RefCell::new(None),
            committed: std::cell::Cell::new(None),
            acted: std::cell::Cell::new(None),
            downloaded: std::cell::Cell::new(None),
            agent: std::cell::Cell::new(false),
            blocked: RefCell::new(None),
            posting: std::cell::Cell::new(false),
            posted: std::cell::Cell::new(false),
            #[cfg(feature = "test-hooks")]
            _alive: Alive::new(),
        });
        unsafe { msg_send![super(this), init] }
    }

    /// Tells the window; the failure, unless it was a cancel.
    /// `before`: the web view, when nothing of the page came yet (its provisional load failed): a user's tab that
    /// couldn't reach a web address for want of a connection shows the game there instead, at that address (in
    /// this callback, before the window hears of the failure, which then shows no error screen over it).
    fn report_failure(&self, err: &NSError, before: Option<&WKWebView>) -> Option<LoadFailure> {
        // Cancellation (a new navigation interrupted this one) and "frame load interrupted" (a load that became a
        // download) are not errors.
        let code = err.code();
        let domain = err.domain().to_string();
        let benign = (domain == "NSURLErrorDomain" && code == -999)
            || (domain == "WebKitErrorDomain" && code == 102);
        if benign {
            (self.ivars().sink)(PageEvent::Cancelled);
            None
        } else {
            // The address that failed: its text, or (macOS 26 gives only this) the URL itself.
            let info = err.userInfo();
            let url = info
                .objectForKey(&NSString::from_str("NSErrorFailingURLStringKey"))
                .map(|v| {
                    let s: Retained<NSString> = unsafe { msg_send![&*v, description] };
                    s.to_string()
                })
                .or_else(|| {
                    let v = info.objectForKey(&NSString::from_str("NSErrorFailingURLKey"))?;
                    let url = v.downcast::<NSURL>().ok()?;
                    Some(url.absoluteString()?.to_string())
                });
            let message = err.localizedDescription().to_string();
            if let (Some(wv), Some(failed)) = (before, url.as_deref())
                && domain == "NSURLErrorDomain"
                && !self.ivars().agent.get()
                && unsafe { wv.configuration().websiteDataStore().isPersistent() }
                && crate::online::web_address(failed)
                && crate::online::no_connection(code)
            {
                crate::internal_pages::show_game(wv, failed, &message);
            }
            (self.ivars().sink)(PageEvent::Failed {
                code,
                message: message.clone(),
                url: url.clone(),
                answered: None,
            });
            Some(LoadFailure {
                at: std::time::Instant::now(),
                code,
                url_error: domain == "NSURLErrorDomain",
                message,
                url,
                told: false,
            })
        }
    }
}

pub struct Page {
    webview: Retained<WKWebView>,
    delegate: Retained<PageDelegate>,
    /// The scripts that run on every load of this page, while they are on.
    scripts: RefCell<Scripts>,
    /// The page's frames as WebKit last listed them (`frames`), by WebKit's id: what a call into a frame needs.
    frames: RefCell<std::collections::HashMap<u64, Retained<objc2_web_kit::WKFrameInfo>>>,
    /// Its media held until the user first sees it (`hold_media_until_shown`).
    media_held: std::cell::Cell<bool>,
}

/// A frame of a page, as WebKit's frame tree has it.
#[derive(Debug, Clone)]
pub struct Frame {
    /// WebKit's id of the frame: the same for as long as the frame is there, whatever it shows.
    pub id: u64,
    /// The frame it is in (`None`: the page's own).
    pub parent: Option<u64>,
    /// The address of the document it shows.
    pub url: String,
    /// The size of what it shows, where WebKit tells.
    pub size: Option<(f64, f64)>,
}

#[derive(Default)]
struct Scripts {
    /// The recorder, in Purowser's content world.
    recorder: Option<String>,
    /// Observe mode's hooks, in the page's own world, and their bridge, in Purowser's.
    observer: Option<(String, String)>,
    /// An agent's tab: page activity tracked from each document's start (`activity_start.js`).
    activity: bool,
    /// The user's tab: saving and filling their passwords (`passwords.js`), and following the page's own icon
    /// (`icon_watch.js`).
    passwords: bool,
    /// A tab opened behind: what starts playing waits until it first shows (`media_hold.js`, every frame).
    hold_media: bool,
}

/// A picture of a page and what the page said of it (`Page::picture`): the two come in either order.
struct Pictured<F> {
    picture: Option<crate::picture::Picture>,
    said: Option<String>,
    /// How many are still to come.
    left: u8,
    done: Option<F>,
}

impl<F: FnOnce(Option<(crate::picture::Picture, String)>)> Pictured<F> {
    fn came(of: &RefCell<Self>, change: impl FnOnce(&mut Self)) {
        let mut of = of.borrow_mut();
        change(&mut of);
        of.left -= 1;
        if of.left == 0
            && let Some(done) = of.done.take()
        {
            let both = of.picture.take().zip(of.said.take());
            drop(of);
            done(both);
        }
    }
}

impl Page {
    /// A new page with the profile's configuration.
    pub fn new(mtm: MainThreadMarker, config: &PageConfig, sink: Sink) -> Self {
        Self::with_configuration(mtm, &config.make(mtm), sink)
    }

    /// A page with the given configuration (popups must use the one WebKit provides).
    pub fn with_configuration(
        mtm: MainThreadMarker,
        config: &WKWebViewConfiguration,
        sink: Sink,
    ) -> Self {
        let webview = crate::webview::new(mtm, config);
        let delegate = PageDelegate::new(mtm, sink);
        delegate
            .ivars()
            .webview
            .set(Retained::as_ptr(&webview) as usize);
        unsafe {
            webview.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            webview.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            webview.setAllowsBackForwardNavigationGestures(true);
            // WebKit's own pinch stays off: a pinch begun while the last one's end was still settling started from
            // the scale before it, and the page was drawn moved while pinching. When the user turns the pinch on in
            // Settings, the browser scales their pages itself (`pinch`). Zoom In and Zoom Out size a page.
            webview.setAllowsMagnification(false);
            // No top inset of WebKit's own guessing: a web view takes one from its window's title bar when that bar
            // isn't transparent. Ours is, but WebKit's full-screen window's isn't, so a page going full screen was
            // laid out a bar lower and jumped up once the bar left. Setting the insets once turns the guess off
            // (macOS 26 and later; before that the full-screen window's title bar is made transparent as the page
            // goes full screen: `keep_full_screen_inset_off`).
            let sets_insets: bool =
                msg_send![&*webview, respondsToSelector: objc2::sel!(setObscuredContentInsets:)];
            if sets_insets {
                let none = objc2_foundation::NSEdgeInsets {
                    top: 0.0,
                    left: 0.0,
                    bottom: 0.0,
                    right: 0.0,
                };
                webview
                    .setObscuredContentInsets(objc2_foundation::NSEdgeInsets { top: 1.0, ..none });
                webview.setObscuredContentInsets(none);
            }
            if cfg!(debug_assertions) {
                webview.setInspectable(true);
            }
            for k in KVO_KEYS {
                webview.addObserver_forKeyPath_options_context(
                    &delegate,
                    &NSString::from_str(k),
                    NSKeyValueObservingOptions::empty(),
                    std::ptr::null_mut(),
                );
            }
            if plays_audio_known(&webview) {
                webview.addObserver_forKeyPath_options_context(
                    &delegate,
                    &NSString::from_str(AUDIO_KEY),
                    NSKeyValueObservingOptions::empty(),
                    std::ptr::null_mut(),
                );
            }
        }
        Self {
            webview,
            delegate,
            scripts: RefCell::default(),
            frames: RefCell::default(),
            media_held: std::cell::Cell::new(false),
        }
    }

    pub fn set_popup_hook(&self, hook: PopupHook) {
        *self.delegate.ivars().popup.borrow_mut() = Some(hook);
    }

    /// Whether Safari's Web Inspector may attach (macOS 13.3+, which the baseline covers).
    /// The pinch was turned off in Settings: a page a pinch magnified goes back to its size.
    pub fn pinch_off(&self) {
        crate::pinch::reset(&self.webview);
    }

    pub fn set_inspectable(&self, on: bool) {
        unsafe { self.webview.setInspectable(on) };
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn is_inspectable(&self) -> bool {
        unsafe { self.webview.isInspectable() }
    }

    /// Opens the Web Inspector for this page (WebKit's `_inspector`, where it exists).
    /// The Web Inspector: (shown, docked in the window; `None` where WebKit doesn't say).
    pub fn inspector_state(&self) -> (bool, Option<bool>) {
        let has: bool =
            unsafe { msg_send![&*self.webview, respondsToSelector: objc2::sel!(_inspector)] };
        if !has {
            return (false, None);
        }
        let inspector: *mut AnyObject = unsafe { msg_send![&*self.webview, _inspector] };
        let Some(i) = (unsafe { inspector.as_ref() }) else {
            return (false, None);
        };
        let ask = |sel: objc2::runtime::Sel| -> Option<bool> {
            let responds: bool = unsafe { msg_send![i, respondsToSelector: sel] };
            if !responds {
                return None;
            }
            let get: unsafe extern "C" fn(
                *const AnyObject,
                objc2::runtime::Sel,
            ) -> objc2::runtime::Bool =
                unsafe { std::mem::transmute(objc2::ffi::objc_msgSend as *const ()) };
            Some(unsafe { get(i, sel) }.as_bool())
        };
        (
            ask(objc2::sel!(isVisible)).unwrap_or(false),
            ask(objc2::sel!(isAttached)),
        )
    }

    pub fn show_inspector(&self) {
        let has: bool =
            unsafe { msg_send![&*self.webview, respondsToSelector: objc2::sel!(_inspector)] };
        if !has {
            return;
        }
        let inspector: *mut AnyObject = unsafe { msg_send![&*self.webview, _inspector] };
        if let Some(i) = unsafe { inspector.as_ref() } {
            let _: () = unsafe { msg_send![i, show] };
        }
    }

    /// Test hook: the docked inspector's console takes the keys, as when the user types in it.
    #[cfg(feature = "test-hooks")]
    pub fn focus_inspector_console(&self) {
        let has: bool =
            unsafe { msg_send![&*self.webview, respondsToSelector: objc2::sel!(_inspector)] };
        if !has {
            return;
        }
        let inspector: *mut AnyObject = unsafe { msg_send![&*self.webview, _inspector] };
        if let Some(i) = unsafe { inspector.as_ref() } {
            let can: bool = unsafe { msg_send![i, respondsToSelector: objc2::sel!(showConsole)] };
            if can {
                let _: () = unsafe { msg_send![i, showConsole] };
            }
        }
    }

    /// Closes the Web Inspector, as its close button does (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn close_inspector(&self) {
        let has: bool =
            unsafe { msg_send![&*self.webview, respondsToSelector: objc2::sel!(_inspector)] };
        if !has {
            return;
        }
        let inspector: *mut AnyObject = unsafe { msg_send![&*self.webview, _inspector] };
        if let Some(i) = unsafe { inspector.as_ref() } {
            let _: () = unsafe { msg_send![i, close] };
        }
    }

    pub fn webview(&self) -> &WKWebView {
        &self.webview
    }

    pub fn load_url(&self, url: &str) -> bool {
        // The browser sends a user's tab to one of its own pages (the address field, the History menu, a restored
        // tab): let through once. An agent's page never goes there.
        let text = url;
        let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else {
            return false;
        };
        if crate::internal_pages::is_internal(text) && !self.delegate.ivars().agent.get() {
            crate::internal_pages::allow_next(&self.webview, text);
        }
        if pw_core::source_view::target(text).is_some() && !self.delegate.ivars().agent.get() {
            crate::view_source::allow_next(&self.webview, text);
        }
        unsafe {
            self.webview
                .loadRequest(&NSURLRequest::requestWithURL(&url))
        };
        true
    }

    /// Opens a file on this Mac (File → Open File): the page may read the files next to it (a saved page's parts).
    pub fn load_file(&self, path: &std::path::Path) {
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let dir = NSURL::fileURLWithPath(&NSString::from_str(
            &path.parent().unwrap_or(path).to_string_lossy(),
        ));
        unsafe { self.webview.loadFileURL_allowingReadAccessToURL(&url, &dir) };
    }

    /// The page as a web archive (the document and its parts in one file), as WebKit makes it.
    pub fn web_archive(&self, done: impl FnOnce(Option<Vec<u8>>) + 'static) {
        let done = std::cell::Cell::new(Some(done));
        let block = block2::RcBlock::new(move |data: *mut NSData, err: *mut NSError| {
            let Some(done) = done.take() else { return };
            match unsafe { data.as_ref() } {
                Some(data) if err.is_null() => done(Some(data.to_vec())),
                _ => done(None),
            }
        });
        unsafe {
            self.webview
                .createWebArchiveDataWithCompletionHandler(&block)
        };
    }

    pub fn url(&self) -> Option<String> {
        unsafe { self.webview.URL() }
            .and_then(|u| u.absoluteString())
            .map(|s| s.to_string())
    }

    /// Whether this page shows one of the browser's own pages, by its document (`internal_pages::shows_own`).
    pub fn shows_own_page(&self) -> bool {
        crate::internal_pages::shows_own(&self.webview)
    }

    /// The page's title, with the HTML character references a site left in `document.title` decoded.
    pub fn title(&self) -> String {
        unsafe { self.webview.title() }
            .map(|s| pw_core::page_text::display_title(&crate::words::of(&s)))
            .unwrap_or_default()
    }

    pub fn is_loading(&self) -> bool {
        unsafe { self.webview.isLoading() }
    }

    /// The current document is parsed (`DOMContentLoaded` has fired), as WebKit reported it; false until then,
    /// while another page is asked for, and when WebKit doesn't report it.
    pub fn is_parsed(&self) -> bool {
        self.delegate.ivars().parsed.get() && !self.is_only_asked_for()
    }

    /// A navigation of the main frame is on its way: asked for or started, and nothing of its document came yet.
    /// What the page shows meanwhile is the document before it (or nothing, for a new page).
    pub fn is_arriving(&self) -> bool {
        // WebKit's own word too: a navigation that ended without a callback (one that became nothing) isn't on its way.
        (self.delegate.ivars().arriving.get() && self.is_loading()) || self.is_only_asked_for()
    }

    /// Another page was asked for, and WebKit hasn't begun with it: the document shown, that it is parsed and the
    /// status it came with are all the page's before it. WebKit counts the page as loading, at the new address, from
    /// the moment it is asked, but begins (`didStartProvisionalNavigation`) only once the new page's process answers:
    /// milliseconds later as a rule, seconds when that process has to start on a busy Mac or, kept with its page in
    /// the back-forward cache, is slow to wake. The same address again isn't told apart here: the page's own process
    /// takes it, and has begun with it by the time a wait judges the page (IT-535 holds that process too). False where
    /// WebKit doesn't tell the shown document's address.
    fn is_only_asked_for(&self) -> bool {
        let get = objc2::sel!(_committedURL);
        if self.delegate.ivars().arriving.get()
            || !self.is_loading()
            || !self.webview.respondsToSelector(get)
        {
            return false;
        }
        // SAFETY: the getter is there (checked); it returns an NSURL or nil.
        let shown: Option<Retained<NSURL>> = unsafe { msg_send![&*self.webview, _committedURL] };
        let asked = unsafe { self.webview.URL() };
        asked != shown
    }

    /// The document is still loading and its parse hasn't finished (its own scripts haven't all run), on a
    /// WebKit that says when one has: what it shows so far is its shell.
    pub fn is_unparsed(&self) -> bool {
        PARSED_IS_TOLD.load(std::sync::atomic::Ordering::Relaxed)
            && self.is_loading()
            && !self.is_parsed()
    }

    /// The main frame's last navigation, if it failed before its document came (and none started since).
    pub fn load_failure(&self) -> Option<LoadFailure> {
        self.delegate.ivars().failed.borrow().clone()
    }

    /// The page's agent was told of the load's failure.
    pub fn failure_told(&self) {
        if let Some(f) = self.delegate.ivars().failed.borrow_mut().as_mut() {
            f.told = true;
        }
    }

    /// When a document of the main frame last came (`None`: none has, in this web view).
    pub fn committed_at(&self) -> Option<std::time::Instant> {
        self.delegate.ivars().committed.get()
    }

    /// Something is about to be done in the page (its agent's action, the user taking it over).
    pub fn acted(&self) {
        self.delegate
            .ivars()
            .acted
            .set(Some(std::time::Instant::now()));
    }

    /// Nothing was done in the page since its document came: where it goes from there is its own doing.
    pub fn is_on_its_own(&self) -> bool {
        let ivars = self.delegate.ivars();
        ivars
            .committed
            .get()
            .is_some_and(|came| ivars.acted.get().is_none_or(|acted| acted < came))
    }

    /// Something was done in the page since its document came: loaded again, it is as it was before that.
    pub fn is_worked_in(&self) -> bool {
        let ivars = self.delegate.ivars();
        matches!((ivars.acted.get(), ivars.committed.get()), (Some(acted), Some(came)) if acted >= came)
    }

    /// When a navigation of the main frame last became a download.
    pub fn downloaded_at(&self) -> Option<std::time::Instant> {
        self.delegate.ivars().downloaded.get()
    }

    /// The main frame's last HTTP response: status, and `Retry-After` seconds. None while another page is asked for:
    /// it has the new address by then, and the answer is the old one's.
    pub fn response(&self) -> Option<(u16, Option<u32>)> {
        self.delegate
            .ivars()
            .response
            .get()
            .filter(|_| !self.is_only_asked_for())
    }

    /// `response`, when it is the answer the document shown came with. Not once a load failed: the answer, if one came,
    /// was to that load (429 and nothing to show, over a page that is fine).
    pub fn came_with(&self) -> Option<(u16, Option<u32>)> {
        self.response()
            .filter(|_| self.delegate.ivars().failed.borrow().is_none())
    }

    /// For the test hooks: the pointer is over `link` (or over none), as WebKit's hit test tells it
    /// (`_webView:mouseDidMoveOverElement:…`), where no real pointer move can reach the page.
    #[cfg(feature = "test-hooks")]
    pub fn pointer_over(&self, link: Option<String>) {
        let ivars = self.delegate.ivars();
        if *ivars.hovered.borrow() != link {
            *ivars.hovered.borrow_mut() = link.clone();
            (ivars.sink)(PageEvent::LinkHovered(link));
        }
    }

    /// The current document's content-bringing requests (fetch, XHR, script): how many are in flight and how
    /// long it has been quiet. Requests in flight for longer than `max_age` aren't counted. `None` where WebKit
    /// doesn't report loads (not an agent's tab, or a WebKit without the delegate).
    pub fn data_loads(&self, max_age: std::time::Duration) -> Option<DataLoads> {
        let loads = self.delegate.ivars().loads.borrow();
        if !loads.tracked {
            return None;
        }
        let ms = |t: &std::time::Instant| t.elapsed().as_millis() as u64;
        let here = unsafe { self.webview.URL() }
            .and_then(|u| u.host())
            .map(|h| h.to_string())
            .unwrap_or_default();
        Some(DataLoads {
            own_in_flight: loads
                .open
                .values()
                .filter(|l| l.started.elapsed() < max_age && l.kind != 10)
                .filter(|l| pw_core::site_notes::same_site(&l.host, &here))
                .count(),
            in_flight: loads
                .open
                .values()
                .filter(|l| l.started.elapsed() < max_age)
                .count(),
            oldest_ms: loads
                .open
                .values()
                .map(|l| ms(&l.started))
                .max()
                .unwrap_or(0),
            quiet_ms: loads.last.as_ref().map(ms),
            refused: loads.refused,
        })
    }

    /// Whether a request that brings content (fetch, script, XMLHttpRequest; of any site) is in flight that started
    /// between `oldest` and `youngest` ago (an action's input, and the end of the wait for its first sign) and is
    /// younger than `max_age` (an answer is worth waiting for; a stream that never ends isn't). Never where WebKit
    /// doesn't report loads.
    pub fn loads_since(
        &self,
        oldest: std::time::Duration,
        youngest: std::time::Duration,
        max_age: std::time::Duration,
    ) -> bool {
        let loads = self.delegate.ivars().loads.borrow();
        loads.tracked
            && loads.open.values().any(|l| {
                let age = l.started.elapsed();
                age <= oldest && age >= youngest && age < max_age
            })
    }

    /// Requests still counted as in flight that went out at least `after` ago and less than `max_age` ago, each as
    /// (WebKit's id, its address, ms in flight): the ones worth asking the page about. WebKit reports a request's
    /// end, except for one answered "not modified": the page is handed its kept copy and no end is told, so that
    /// request would count until too old to (three seconds for every page of a site visited before).
    ///
    /// The page knows a request by its address and when it began, so only a request that can't be taken for
    /// another is asked about: a GET (only one is answered "not modified"), with no other request to the same
    /// address, ended or not, started within `apart` of it. A request past `max_age` is never asked about again:
    /// its address is let go.
    pub fn loads_unconfirmed(
        &self,
        after: std::time::Duration,
        max_age: std::time::Duration,
        apart: std::time::Duration,
    ) -> Vec<(u64, String, u64)> {
        let mut loads = self.delegate.ivars().loads.borrow_mut();
        let max_age = max_age.min(LOAD_SEEN_FOR.saturating_sub(apart));
        for l in loads.open.values_mut() {
            if l.started.elapsed() >= max_age {
                l.url = None;
            }
        }
        let alone = |id: u64, started: std::time::Instant, key: u64| {
            let near =
                |at: std::time::Instant| at.max(started).duration_since(at.min(started)) < apart;
            loads
                .seen_lost
                .is_none_or(|lost| lost < started && !near(lost))
                && !loads
                    .seen
                    .iter()
                    .any(|(k, at, other)| *k == key && *other != id && near(*at))
        };
        // The oldest `IN_FLIGHT_ASKED` (lowest ids) that fit, kept as they come: no list of all of them first.
        let mut asked: Vec<(u64, String, u64)> = Vec::with_capacity(IN_FLIGHT_ASKED + 1);
        for (id, l) in loads.open.iter() {
            // Only a request that can be answered "not modified" goes unannounced at its end.
            if l.sends || l.past_kept_copy || l.started.elapsed() < after {
                continue;
            }
            if asked.len() == IN_FLIGHT_ASKED && asked.last().is_some_and(|a| a.0 < *id) {
                continue;
            }
            let Some(url) = l.url.as_ref() else { continue };
            if !alone(*id, l.started, address_key(url)) {
                continue;
            }
            let at = asked.partition_point(|a| a.0 < *id);
            asked.insert(
                at,
                (*id, url.clone(), l.started.elapsed().as_millis() as u64),
            );
            asked.truncate(IN_FLIGHT_ASKED);
        }
        asked
    }
    pub fn loads_ended(&self, ended: &[(u64, std::time::Duration)]) {
        let mut loads = self.delegate.ivars().loads.borrow_mut();
        for (id, ago) in ended {
            if loads.open.remove(id).is_none() {
                continue;
            }
            let at = std::time::Instant::now()
                .checked_sub(*ago)
                .unwrap_or_else(std::time::Instant::now);
            if loads.last.is_none_or(|last| last < at) {
                loads.last = Some(at);
            }
        }
    }

    /// The requests in flight, each as (WebKit's id, its resource type, host, not a GET, ms in flight): for
    /// recordings.
    pub fn loads_in_flight(&self) -> Vec<(u64, isize, String, bool, u64)> {
        let loads = self.delegate.ivars().loads.borrow();
        let mut all: Vec<_> = loads
            .open
            .iter()
            .map(|(id, l)| {
                (
                    *id,
                    l.kind,
                    l.host.clone(),
                    l.sends,
                    l.started.elapsed().as_millis() as u64,
                )
            })
            .collect();
        all.sort_by_key(|l| std::cmp::Reverse(l.4));
        all.truncate(40);
        all
    }

    pub fn progress(&self) -> f64 {
        unsafe { self.webview.estimatedProgress() }
    }

    pub fn can_go_back(&self) -> bool {
        unsafe { self.webview.canGoBack() }
    }

    pub fn can_go_forward(&self) -> bool {
        unsafe { self.webview.canGoForward() }
    }

    pub fn is_secure(&self) -> bool {
        unsafe { self.webview.hasOnlySecureContent() }
    }

    pub fn reload(&self) {
        unsafe { self.webview.reload() };
    }

    pub fn stop(&self) {
        unsafe { self.webview.stopLoading() };
    }

    pub fn go_back(&self) {
        unsafe { self.webview.goBack() };
    }

    pub fn go_forward(&self) {
        unsafe { self.webview.goForward() };
    }

    /// The pages before this one (`back`, nearest first) or after it, at most `max`.
    pub fn history(
        &self,
        back: bool,
        max: usize,
    ) -> Vec<Retained<objc2_web_kit::WKBackForwardListItem>> {
        let list = unsafe { self.webview.backForwardList() };
        let items = unsafe {
            if back {
                list.backList()
            } else {
                list.forwardList()
            }
        };
        let items: Vec<_> = items.iter().collect();
        // WebKit lists both oldest first: back is read from its end.
        if back {
            items.into_iter().rev().take(max).collect()
        } else {
            items.into_iter().take(max).collect()
        }
    }

    /// Goes to a page of this tab's history.
    pub fn go_to(&self, item: &objc2_web_kit::WKBackForwardListItem) {
        unsafe { self.webview.goToBackForwardListItem(item) };
    }

    pub fn zoom_by(&self, factor: f64) {
        unsafe {
            let z = (self.webview.pageZoom() * factor).clamp(0.3, 3.0);
            self.webview.setPageZoom(z);
        }
    }

    /// Actual Size: the page's zoom and a pinch's magnification both go.
    pub fn reset_zoom(&self) {
        unsafe { self.webview.setPageZoom(1.0) };
        crate::pinch::reset(&self.webview);
    }

    /// Evaluates JS in the page world; `done` gets the result's description or an error. Without a user gesture
    /// (see `call_isolated`), where WebKit has the entry for it.
    pub fn eval(&self, js: &str, done: impl FnOnce(Result<String, String>) + 'static) {
        self.eval_as(js, false, done);
    }

    /// WebKit's own call for tests: collect JavaScript garbage in this page's processes now. False where this
    /// WebKit doesn't have it.
    #[cfg(feature = "test-hooks")]
    pub fn collect_garbage(&self) -> bool {
        // (Asked by name: the typed accessor is marked deprecated, pools no longer being told apart.)
        let config = unsafe { self.webview.configuration() };
        let pool: Option<Retained<objc2::runtime::AnyObject>> =
            unsafe { msg_send![&*config, processPool] };
        let Some(pool) = pool else {
            return false;
        };
        let sel = objc2::sel!(_garbageCollectJavaScriptObjectsForTesting);
        let known: bool = unsafe { msg_send![&*pool, respondsToSelector: sel] };
        if known {
            let _: () = unsafe { msg_send![&*pool, _garbageCollectJavaScriptObjectsForTesting] };
        }
        known
    }

    /// `eval` as the system's public call does it, with a user gesture made up: for tests that stand in for a person
    /// from script.
    #[cfg(feature = "test-hooks")]
    pub fn eval_gesture(&self, js: &str, done: impl FnOnce(Result<String, String>) + 'static) {
        self.eval_as(js, true, done);
    }

    fn eval_as(
        &self,
        js: &str,
        gesture: bool,
        done: impl FnOnce(Result<String, String>) + 'static,
    ) {
        let done = std::cell::Cell::new(Some(done));
        let block = block2::RcBlock::new(move |res: *mut AnyObject, err: *mut NSError| {
            let Some(done) = done.take() else { return };
            if let Some(e) = unsafe { err.as_ref() } {
                return done(Err(js_error(e)));
            }
            let text = unsafe { res.as_ref() }.map(crate::words::described);
            done(Ok(text.unwrap_or_default()));
        });
        let plain = objc2::sel!(_evaluateJavaScriptWithoutUserGesture:completionHandler:);
        let has_plain: bool = unsafe { msg_send![&*self.webview, respondsToSelector: plain] };
        if !gesture && has_plain {
            let _: () = unsafe {
                msg_send![
                    &*self.webview,
                    _evaluateJavaScriptWithoutUserGesture: &*NSString::from_str(js),
                    completionHandler: &*block,
                ]
            };
            return;
        }
        unsafe {
            self.webview
                .evaluateJavaScript_completionHandler(&NSString::from_str(js), Some(&block))
        };
    }

    /// Runs `body` as an async function in Purowser's own content world: page scripts can't see or change its
    /// globals, and it can't be detected from the page world. `body` should `return` a string (JSON).
    /// Starts recording what the user does on this page: `source` (the recorder) runs in Purowser's content world
    /// now and after every load, and posts to `pwRecord`, which arrives as `PageEvent::Recorded`.
    /// Saving and filling the user's passwords on this page: their script after every load, in Purowser's world.
    /// Whether saved passwords fill on it (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn passwords_enabled(&self) -> bool {
        self.scripts.borrow().passwords
    }

    pub fn enable_passwords(&self) {
        if !self.scripts.borrow().passwords {
            self.scripts.borrow_mut().passwords = true;
            self.install_scripts();
        }
    }

    /// Fills the page's sign-in form (the main frame's, the last pressed sign-in field's form first), only while the
    /// page is still on `host`. `done` gets whether a form was filled.
    pub fn fill_password(
        &self,
        host: &str,
        username: &str,
        password: &str,
        done: impl FnOnce(bool) + 'static,
    ) {
        let quote = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
        let body = format!(
            "return window.__pwFill ? window.__pwFill({}, {}, {}) : false;",
            quote(host),
            quote(username),
            quote(password)
        );
        self.call_isolated(&body, move |r| {
            done(r.is_ok_and(|v| v == "1" || v == "true"))
        });
    }

    /// Puts a password the browser made into the pressed new-password field (and its "again" field).
    pub fn fill_new_password(&self, host: &str, password: &str, done: impl FnOnce(bool) + 'static) {
        let quote = |s: &str| serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into());
        let body = format!(
            "return window.__pwFillNew ? window.__pwFillNew({}, {}) : false;",
            quote(host),
            quote(password)
        );
        self.call_isolated(&body, move |r| {
            done(r.is_ok_and(|v| v == "1" || v == "true"))
        });
    }

    pub fn start_recording(&self, source: &str) {
        self.scripts.borrow_mut().recorder = Some(source.to_string());
        self.install_scripts();
        self.call_isolated(source, |_| {});
    }

    pub fn stop_recording(&self) {
        self.scripts.borrow_mut().recorder = None;
        self.install_scripts();
    }

    /// Content blockers for this page (resource policies, 2.14); `None` removes them.
    pub fn set_content_rules(&self, list: Option<&objc2_web_kit::WKContentRuleList>) {
        unsafe {
            let ucc = self.webview.configuration().userContentController();
            ucc.removeAllContentRuleLists();
            if let Some(l) = list {
                ucc.addContentRuleList(l);
            }
        }
    }

    /// Adds a rule list to what the page already has (a light tab's, over the session's).
    pub fn add_content_rules(&self, list: &objc2_web_kit::WKContentRuleList) {
        unsafe {
            self.webview
                .configuration()
                .userContentController()
                .addContentRuleList(list);
        }
    }

    /// Observe mode: `hooks` run in the page's own world at the start of every document from the next load
    /// on and report as DOM events; `bridge`, in Purowser's world, forwards them to `pwObserve`, which arrives as
    /// `PageEvent::Observed`.
    pub fn start_observing(&self, hooks: &str, bridge: &str) {
        self.scripts.borrow_mut().observer = Some((hooks.to_string(), bridge.to_string()));
        self.install_scripts();
    }

    /// An agent's tab: when its documents last changed is known from their start, so a look right after a load
    /// doesn't wait for quiet that was already there.
    pub fn track_activity(&self) {
        self.scripts.borrow_mut().activity = true;
        self.install_scripts();
        self.track_loads();
    }

    /// Has WebKit report this page's requests as they start and end (its private resource-load delegate), where
    /// it can: readiness then knows a data request is still on its way. Nothing changes in the page.
    fn track_loads(&self) {
        let sel = objc2::sel!(_setResourceLoadDelegate:);
        let known: bool = unsafe { msg_send![&*self.webview, respondsToSelector: sel] };
        if known {
            let _: () =
                unsafe { msg_send![&*self.webview, _setResourceLoadDelegate: &*self.delegate] };
            self.delegate.ivars().loads.borrow_mut().tracked = true;
        }
    }

    pub fn stop_observing(&self) {
        self.scripts.borrow_mut().observer = None;
        self.install_scripts();
    }

    /// The content controller's scripts and message handlers, as `scripts` says.
    fn install_scripts(&self) {
        let mtm = self.webview.mtm();
        // The process is exiting (a page dropped with the app's state): nothing to install or remove.
        let Some(ours) = purowser_world(mtm) else {
            return;
        };
        let page_world = unsafe { objc2_web_kit::WKContentWorld::pageWorld(mtm) };
        let scripts = self.scripts.borrow();
        unsafe {
            let ucc = self.webview.configuration().userContentController();
            remove_scripts(&ucc, &ours);
            let handler = ProtocolObject::from_ref(&*self.delegate);
            let script = |source: &str,
                          world: &objc2_web_kit::WKContentWorld,
                          at: WKUserScriptInjectionTime| {
                let s = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                    WKUserScript::alloc(mtm),
                    &NSString::from_str(source),
                    at,
                    true,
                    world,
                );
                ucc.addUserScript(&s);
            };
            // The loop guard (Settings): in every frame, the guard in the page's world before its scripts, its
            // messenger in ours.
            if LOOP_GUARD.load(std::sync::atomic::Ordering::Relaxed) {
                ucc.addScriptMessageHandler_contentWorld_name(
                    handler,
                    &ours,
                    &NSString::from_str(LOOP_CHANNEL),
                );
                for (source, world) in [
                    (include_str!("loop_guard.js"), &*page_world),
                    (include_str!("loop_report.js"), &*ours),
                ] {
                    let s =
                        WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                            WKUserScript::alloc(mtm),
                            &NSString::from_str(source),
                            WKUserScriptInjectionTime::AtDocumentStart,
                            false,
                            world,
                        );
                    ucc.addUserScript(&s);
                }
            }
            // The Agent Inspector's word that the page changed: sent only while it is open on the page.
            ucc.addScriptMessageHandler_contentWorld_name(
                handler,
                &ours,
                &NSString::from_str(INSPECT_CHANNEL),
            );
            // A card number given to a page, in every frame (`card_watch.js`): masked in what agents read.
            ucc.addScriptMessageHandler_contentWorld_name(
                handler,
                &ours,
                &NSString::from_str(CARD_CHANNEL),
            );
            let s = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                WKUserScript::alloc(mtm),
                &NSString::from_str(include_str!("card_watch.js")),
                WKUserScriptInjectionTime::AtDocumentStart,
                false,
                &ours,
            );
            ucc.addUserScript(&s);
            // A file of text that doesn't say it is UTF-8, put right before anyone reads it.
            script(
                include_str!("file_text.js"),
                &ours,
                WKUserScriptInjectionTime::AtDocumentEnd,
            );
            if scripts.hold_media {
                let s = WKUserScript::initWithSource_injectionTime_forMainFrameOnly_inContentWorld(
                    WKUserScript::alloc(mtm),
                    &NSString::from_str(include_str!("media_hold.js")),
                    WKUserScriptInjectionTime::AtDocumentStart,
                    false,
                    &ours,
                );
                ucc.addUserScript(&s);
            }
            if scripts.activity {
                script(
                    include_str!("activity_start.js"),
                    &ours,
                    WKUserScriptInjectionTime::AtDocumentStart,
                );
            }
            // Message handlers only in Purowser's world: the page's world never sees `window.webkit`.
            if scripts.passwords {
                ucc.addScriptMessageHandler_contentWorld_name(
                    handler,
                    &ours,
                    &NSString::from_str(PASSWORD_CHANNEL),
                );
                script(
                    include_str!("passwords.js"),
                    &ours,
                    WKUserScriptInjectionTime::AtDocumentEnd,
                );
                ucc.addScriptMessageHandler_contentWorld_name(
                    handler,
                    &ours,
                    &NSString::from_str(ICON_CHANNEL),
                );
                script(
                    include_str!("icon_watch.js"),
                    &ours,
                    WKUserScriptInjectionTime::AtDocumentEnd,
                );
            }
            if let Some(src) = &scripts.recorder {
                ucc.addScriptMessageHandler_contentWorld_name(
                    handler,
                    &ours,
                    &NSString::from_str(RECORD_CHANNEL),
                );
                script(src, &ours, WKUserScriptInjectionTime::AtDocumentEnd);
            }
            if let Some((hooks, bridge)) = &scripts.observer {
                ucc.addScriptMessageHandler_contentWorld_name(
                    handler,
                    &ours,
                    &NSString::from_str(OBSERVE_CHANNEL),
                );
                script(bridge, &ours, WKUserScriptInjectionTime::AtDocumentStart);
                script(
                    hooks,
                    &page_world,
                    WKUserScriptInjectionTime::AtDocumentStart,
                );
            }
        }
    }

    ///
    /// It runs without a user gesture. The public call makes one up, and with it the page would count as
    /// activated by its user (`navigator.userActivation`) though nobody touched it, and could do what only a
    /// gesture allows (open a window, go full screen) whenever the browser reads something from it.
    pub fn call_isolated(&self, body: &str, done: impl FnOnce(Result<String, String>) + 'static) {
        self.call_isolated_at(None, body, done);
    }

    /// `call_isolated` in one of the page's frames (by WebKit's id, from `frames`): the frame's own document, which
    /// the page around it can't read when it is another site's. The browser's world is the same one there.
    pub fn call_isolated_in(
        &self,
        frame: u64,
        body: &str,
        done: impl FnOnce(Result<String, String>) + 'static,
    ) {
        let info = self.frames.borrow().get(&frame).cloned();
        match info {
            Some(info) => self.call_isolated_at(Some(&info), body, done),
            None => done(Err("the frame is gone".into())),
        }
    }

    /// The page's frames (the page's own first), from WebKit's frame tree; none where this WebKit doesn't tell.
    /// Remembered for `call_isolated_in`.
    pub fn frames(self: &Rc<Self>, done: impl FnOnce(Vec<Frame>) + 'static) {
        let list = objc2::sel!(_frames:);
        let has: bool = unsafe { msg_send![&*self.webview, respondsToSelector: list] };
        if !has {
            return done(Vec::new());
        }
        let me = Rc::downgrade(self);
        let done = std::cell::Cell::new(Some(done));
        let block = block2::RcBlock::new(move |root: *mut AnyObject| {
            let Some(done) = done.take() else { return };
            let Some(me) = me.upgrade() else {
                return done(Vec::new());
            };
            let mut out = Vec::new();
            let mut infos = std::collections::HashMap::new();
            // (node, parent's id), depth first: a frame comes after the frame it is in.
            let mut stack: Vec<(Retained<AnyObject>, Option<u64>)> = Vec::new();
            if let Some(root) = unsafe { Retained::retain(root) } {
                stack.push((root, None));
            }
            while let Some((node, parent)) = stack.pop() {
                let info: Option<Retained<objc2_web_kit::WKFrameInfo>> =
                    unsafe { msg_send![&*node, info] };
                let Some(info) = info else { continue };
                let handle: Option<Retained<AnyObject>> = unsafe { msg_send![&*info, _handle] };
                let Some(handle) = handle else { continue };
                let id: u64 = unsafe { msg_send![&*handle, frameID] };
                let url = unsafe { info.request().URL() }
                    .and_then(|u| u.absoluteString())
                    .map(|u| u.to_string())
                    .unwrap_or_default();
                let sized: bool = unsafe {
                    msg_send![&*info, respondsToSelector: objc2::sel!(_visibleContentSize)]
                };
                let size = sized.then(|| {
                    let s: objc2_foundation::NSSize =
                        unsafe { msg_send![&*info, _visibleContentSize] };
                    (s.width, s.height)
                });
                out.push(Frame {
                    id,
                    parent,
                    url,
                    size,
                });
                infos.insert(id, info);
                let children: Option<Retained<objc2_foundation::NSArray<AnyObject>>> =
                    unsafe { msg_send![&*node, childFrames] };
                if let Some(children) = children {
                    // Pushed last to first, so they come off the stack in the tree's order.
                    let all: Vec<_> = children.iter().collect();
                    for child in all.into_iter().rev() {
                        stack.push((child, Some(id)));
                    }
                }
            }
            *me.frames.borrow_mut() = infos;
            done(out);
        });
        let _: () = unsafe { msg_send![&*self.webview, _frames: &*block] };
    }

    fn call_isolated_at(
        &self,
        frame: Option<&objc2_web_kit::WKFrameInfo>,
        body: &str,
        done: impl FnOnce(Result<String, String>) + 'static,
    ) {
        call_isolated_on(&self.webview, frame, body, done);
    }

    /// The document's own bytes, MIME type and text encoding, from WebKit's web archive: works where the site turned
    /// scripts off (a `sandbox` CSP), which the isolated world can't read.
    pub fn main_resource(&self, done: impl FnOnce(Option<Resource>) + 'static) {
        let done = std::cell::Cell::new(Some(done));
        let block = block2::RcBlock::new(move |data: *mut NSData, err: *mut NSError| {
            let Some(done) = done.take() else { return };
            match unsafe { data.as_ref() } {
                Some(data) if err.is_null() => done(archive_main_resource(data)),
                _ => done(None),
            }
        });
        unsafe {
            self.webview
                .createWebArchiveDataWithCompletionHandler(&block)
        };
    }

    /// The type of the document shown, in WebKit's words (`text/html`, `application/pdf`).
    pub fn mime(&self) -> Option<String> {
        let has: bool =
            unsafe { msg_send![&*self.webview, respondsToSelector: objc2::sel!(_MIMEType)] };
        let mime: Option<Retained<NSString>> = if has {
            unsafe { msg_send![&*self.webview, _MIMEType] }
        } else {
            None
        };
        mime.map(|m| m.to_string().to_ascii_lowercase())
    }

    /// Whether the page shown is a PDF.
    pub fn shows_pdf(&self) -> bool {
        crate::pinch::is_pdf(&self.webview)
    }

    /// The document as it came, byte for byte: a PDF's or an XML file's too, which WebKit shows in a page of its own. `None`:
    /// WebKit doesn't give it.
    pub fn document_bytes(&self, done: impl FnOnce(Option<Vec<u8>>) + 'static) {
        let get = objc2::sel!(_getMainResourceDataWithCompletionHandler:);
        let has: bool = unsafe { msg_send![&*self.webview, respondsToSelector: get] };
        if !has {
            done(None);
            return;
        }
        let done = std::cell::Cell::new(Some(done));
        let block = block2::RcBlock::new(move |data: *mut NSData, _: *mut NSError| {
            if let Some(done) = done.take() {
                done(unsafe { data.as_ref() }.map(|d| d.to_vec()));
            }
        });
        let _: () = unsafe {
            msg_send![&*self.webview, _getMainResourceDataWithCompletionHandler: &*block]
        };
    }

    /// WebKit's own Paste command (Edit → Paste) into the focused element, from the Mac clipboard: a trusted paste.
    pub fn paste_native(&self) {
        let _: () = unsafe { msg_send![&*self.webview, paste: std::ptr::null::<AnyObject>()] };
    }

    /// Sends this page's downloads to `dir` (an agent's folder) instead of the downloads directory.
    pub fn set_downloads_dir(&self, dir: Option<std::path::PathBuf>) {
        *self.delegate.ivars().downloads.borrow_mut() = dir;
    }

    /// An agent's page: its navigations follow the user's site policies (D-49), and WebKit's storage-access
    /// question is answered no without being shown.
    pub fn set_agent(&self, agent: bool) {
        self.delegate.ivars().agent.set(agent);
        // WebKit learns which private methods the UI delegate answers when it is set: set again, it hears that.
        unsafe {
            self.webview
                .setUIDelegate(Some(ProtocolObject::from_ref(&*self.delegate)))
        };
    }

    /// Whether WebKit asks this page's delegate (not the user) for a frame's storage access, and what the delegate
    /// answers then (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn storage_access_answer(&self) -> Option<bool> {
        let sel = objc2::sel!(_webView:requestStorageAccessPanelForDomain:underCurrentDomain:completionHandler:);
        let answers: bool = unsafe { msg_send![&*self.delegate, respondsToSelector: sel] };
        if !answers {
            return None;
        }
        let said = std::rc::Rc::new(std::cell::Cell::new(None));
        let to = said.clone();
        let done = block2::RcBlock::new(move |b: Bool| to.set(Some(b.as_bool())));
        let (site, here) = (
            NSString::from_str("frame.test"),
            NSString::from_str("page.test"),
        );
        let _: () = unsafe {
            msg_send![&*self.delegate, _webView: &*self.webview, requestStorageAccessPanelForDomain: &*site, underCurrentDomain: &*here, completionHandler: &*done]
        };
        said.get()
    }

    /// The document shown was reached by posting a form: loading it again sends the form again.
    pub fn reached_by_post(&self) -> bool {
        self.delegate.ivars().posted.get()
    }

    /// The site whose `block` policy last stopped this page's navigation, taken (said once to the agent).
    pub fn take_blocked(&self) -> Option<String> {
        self.delegate.ivars().blocked.borrow_mut().take()
    }

    /// Downloads `url` with this page's session (its cookies; no CORS: it isn't the page's request) into
    /// `save.dir`; `save.done` hears the outcome.
    pub fn save_url(&self, url: &str, save: crate::requests::SaveTo) {
        let Some(u) = NSURL::URLWithString(&NSString::from_str(url)) else {
            return (save.done)(Err(format!("not a URL: {url}")));
        };
        let request = NSURLRequest::requestWithURL(&u);
        let (mtm, sink) = (self.webview.mtm(), self.delegate.ivars().sink.clone());
        let save = std::cell::Cell::new(Some(save));
        let block = block2::RcBlock::new(move |download: std::ptr::NonNull<WKDownload>| {
            if let Some(save) = save.take() {
                crate::requests::track_save(mtm, unsafe { download.as_ref() }, sink.clone(), save);
            }
        });
        unsafe {
            self.webview
                .startDownloadUsingRequest_completionHandler(&request, &block)
        };
    }

    /// Has WebKit paint the visible viewport, or the whole page while its view is stretched to it (`webview::stretch`), at
    /// most `max_width` pixels wide. `done` gets the image, or `None` if it
    /// couldn't. The page paints it itself, in turn with the scripts it is sent.
    fn paint(
        &self,
        max_width: Option<f64>,
        done: impl FnOnce(Option<&objc2_app_kit::NSImage>) + 'static,
    ) {
        let mtm = self.webview.mtm();
        let config = unsafe { objc2_web_kit::WKSnapshotConfiguration::new(mtm) };
        let mut part = self.webview.bounds();
        if let Some(page) = crate::webview::stretched(&self.webview) {
            part.size = page;
            unsafe { config.setRect(part) };
        }
        if let Some(w) = max_width {
            let points = part.size.width;
            // The width is in points; a Retina screen doubles the pixels, so ask for half.
            let scale = self
                .webview
                .window()
                .map(|w| w.backingScaleFactor())
                .unwrap_or(1.0);
            let width = (w / scale).min(points);
            unsafe { config.setSnapshotWidth(Some(&objc2_foundation::NSNumber::new_f64(width))) };
        }
        let done = std::cell::Cell::new(Some(done));
        let block = block2::RcBlock::new(
            move |image: *mut objc2_app_kit::NSImage, _err: *mut NSError| {
                if let Some(done) = done.take() {
                    done(unsafe { image.as_ref() });
                }
            },
        );
        unsafe {
            self.webview
                .takeSnapshotWithConfiguration_completionHandler(Some(&config), &block)
        };
    }

    /// Renders the visible viewport to an image: JPEG (quality 0.8) or PNG, at most `max_width` pixels wide.
    /// `done` gets the image, or `None` if WebKit couldn't render.
    pub fn snapshot(
        &self,
        jpeg: bool,
        max_width: Option<f64>,
        done: impl FnOnce(Option<Shot>) + 'static,
    ) {
        self.paint(max_width, move |image| {
            let encoded = image.and_then(|image| {
                let tiff = image.TIFFRepresentation()?;
                let rep = objc2_app_kit::NSBitmapImageRep::imageRepWithData(&tiff)?;
                let (kind, props) = if jpeg {
                    let key: &objc2_foundation::NSString =
                        unsafe { objc2_app_kit::NSImageCompressionFactor };
                    let value = objc2_foundation::NSNumber::new_f64(0.8);
                    let props = objc2_foundation::NSDictionary::from_slices(
                        &[key],
                        &[&*value as &AnyObject],
                    );
                    (objc2_app_kit::NSBitmapImageFileType::JPEG, props)
                } else {
                    (
                        objc2_app_kit::NSBitmapImageFileType::PNG,
                        objc2_foundation::NSDictionary::new(),
                    )
                };
                let data = unsafe { rep.representationUsingType_properties(kind, &props) }?;
                Some(Shot {
                    bytes: data.to_vec(),
                    width: rep.pixelsWide() as usize,
                    height: rep.pixelsHigh() as usize,
                    uniform: is_uniform(&rep),
                })
            });
            done(encoded);
        });
    }

    /// The visible viewport for the browser's own memory of the page (`control::steps`), to be made into JPEG on
    /// another thread: a pixel for each of the page's own, on every screen, and at most `max_width` of them across. With
    /// `covers`, scripts of the browser's own (each for a frame, `None` for the page's document):
    /// the first of each pair is run right before the page paints and the second right after, by the page itself, so
    /// that nothing comes between them. `asks` is run right before it paints too: `done` gets its answer with the
    /// picture.
    pub fn picture(
        &self,
        max_width: f64,
        covers: &[(Option<u64>, String, String)],
        asks: &str,
        done: impl FnOnce(Option<(crate::picture::Picture, String)>) + 'static,
    ) {
        let run = |frame: Option<u64>, body: &str| match frame {
            None => self.call_isolated(body, |_| {}),
            Some(frame) => self.call_isolated_in(frame, body, |_| {}),
        };
        for (frame, before, _) in covers {
            run(*frame, before);
        }
        let both = Rc::new(RefCell::new(Pictured {
            picture: None,
            said: None,
            left: 2,
            done: Some(done),
        }));
        let said = both.clone();
        self.call_isolated(asks, move |r| {
            Pictured::came(&said, |both| both.said = r.ok())
        });
        let width = self.webview.bounds().size.width.min(max_width);
        self.paint(Some(width), move |image| {
            let picture = image.and_then(crate::picture::Picture::of);
            Pictured::came(&both, |both| both.picture = picture);
        });
        for (frame, _, after) in covers {
            run(*frame, after);
        }
    }

    /// What the page's view shows, stretched to the whole page (`webview::stretch`) or not, at most `max_width` pixels
    /// wide, to be encoded on another thread.
    pub fn painted(
        &self,
        max_width: f64,
        done: impl FnOnce(Option<crate::picture::Picture>) + 'static,
    ) {
        self.paint(Some(max_width), move |image| {
            done(image.and_then(crate::picture::Picture::of));
        });
    }

    /// The page as it shows, laid over it so that the user doesn't see it stretched. It is there until it is removed.
    pub fn stand_in(&self, done: impl FnOnce(Option<Retained<objc2_app_kit::NSView>>) + 'static) {
        let view = self.webview.clone();
        self.paint(None, move |image| {
            let over = image.and_then(|image| {
                let under = unsafe { view.superview() }?;
                let over = objc2_app_kit::NSImageView::imageViewWithImage(image, view.mtm());
                over.setImageScaling(objc2_app_kit::NSImageScaling::ScaleAxesIndependently);
                over.setFrame(view.frame());
                under.addSubview_positioned_relativeTo(
                    &over,
                    objc2_app_kit::NSWindowOrderingMode::Above,
                    Some(&view),
                );
                Some(Retained::into_super(Retained::into_super(over)))
            });
            done(over);
        });
    }

    /// The WebContent process id (SPI `_webProcessIdentifier`). Used only by the memory guard and
    /// test hooks; if the SPI disappears in a future macOS this returns `None` and the guard is simply inactive.
    pub fn web_process_id(&self) -> Option<i32> {
        let sel = objc2::sel!(_webProcessIdentifier);
        let responds: bool = unsafe { msg_send![&*self.webview, respondsToSelector: sel] };
        if !responds {
            return None;
        }
        let pid: i32 = unsafe { msg_send![&*self.webview, _webProcessIdentifier] };
        (pid > 0).then_some(pid)
    }

    /// Keeps the page running at full speed even when its window counts as occluded (agent tabs, headless hosts):
    /// WebKit otherwise throttles timers to a few per second and stops animation frames.
    /// `_setWindowOcclusionDetectionEnabled:` (SPI, used by Safari for background tabs it keeps live); without
    /// it the page simply keeps WebKit's default throttling. Returns whether it applied.
    pub fn keep_running_when_occluded(&self) -> bool {
        let sel = objc2::sel!(_setWindowOcclusionDetectionEnabled:);
        let responds: bool = unsafe { msg_send![&*self.webview, respondsToSelector: sel] };
        if responds {
            let _: () =
                unsafe { msg_send![&*self.webview, _setWindowOcclusionDetectionEnabled: false] };
        }
        responds
    }

    /// Whether the page plays sound now (WebKit's `_isPlayingAudio`, which Safari's tab speaker uses; false where it's
    /// missing).
    pub fn is_playing_audio(&self) -> bool {
        plays_audio_known(&self.webview) && unsafe { msg_send![&*self.webview, _isPlayingAudio] }
    }

    /// Mutes or unmutes all audio of the page. WebKit's page-level mute (`_setPageMuted:`, used by Safari) when
    /// available; otherwise mutes media elements via script (doesn't cover Web Audio).
    pub fn set_muted(&self, muted: bool) {
        let sel = objc2::sel!(_setPageMuted:);
        let responds: bool = unsafe { msg_send![&*self.webview, respondsToSelector: sel] };
        if responds {
            // _WKMediaMutedState: 1 = audio muted.
            let state: usize = if muted { 1 } else { 0 };
            let _: () = unsafe { msg_send![&*self.webview, _setPageMuted: state] };
        } else {
            let js = format!(
                "document.querySelectorAll('audio,video').forEach(m => m.muted = {muted}); ''"
            );
            self.eval(&js, |_| {});
        }
    }

    /// Holds the page's media until `release_media`: a tab opened behind the one the user looks at loads, but plays
    /// nothing until they first go to it, then plays what had started. The page is muted meanwhile (nothing is heard
    /// in the moment between a start and its pause), and `media_hold.js` pauses what starts and remembers it. WebKit
    /// has no such hold of its own: suspending a page's media, or asking for a visible page to play sound, refuses
    /// the page's `play()` and nothing starts when it shows.
    pub fn hold_media_until_shown(&self) {
        if self.media_held.replace(true) {
            return;
        }
        self.scripts.borrow_mut().hold_media = true;
        self.install_scripts();
        self.set_muted(true);
    }

    /// Lets the media held by `hold_media_until_shown` play (in every frame); nothing if it holds none. The tab's
    /// own mute is the caller's to put back.
    pub fn release_media(self: &Rc<Self>) {
        if !self.media_held.replace(false) {
            return;
        }
        self.scripts.borrow_mut().hold_media = false;
        self.install_scripts();
        const RELEASE: &str = "return window.__pwReleaseMedia ? window.__pwReleaseMedia() : '0';";
        self.call_isolated(RELEASE, |_| {});
        let me = self.clone();
        self.frames(move |frames| {
            for f in frames.iter().filter(|f| f.parent.is_some()) {
                me.call_isolated_in(f.id, RELEASE, |_| {});
            }
        });
    }

    /// Whether its media is held (`hold_media_until_shown`).
    pub fn media_held(&self) -> bool {
        self.media_held.get()
    }

    /// Whether the page is playing media (async, public API since macOS 12).
    pub fn query_media_playing(&self, done: impl FnOnce(bool) + 'static) {
        let done = std::cell::Cell::new(Some(done));
        let block = block2::RcBlock::new(move |state: objc2_web_kit::WKMediaPlaybackState| {
            if let Some(done) = done.take() {
                done(state == objc2_web_kit::WKMediaPlaybackState::Playing);
            }
        });
        unsafe {
            self.webview
                .requestMediaPlaybackStateWithCompletionHandler(&block)
        };
    }

    /// Whether the page uses the camera, the microphone or the screen right now (muted counts: it holds the device).
    pub fn is_capturing(&self) -> bool {
        use objc2_web_kit::WKMediaCaptureState as S;
        let (camera, mic) = unsafe {
            (
                self.webview.cameraCaptureState(),
                self.webview.microphoneCaptureState(),
            )
        };
        if camera != S::None || mic != S::None {
            return true;
        }
        // Screen sharing has no public state; WebKit's own (`_WKDisplayCaptureState`: 0 = none) where it exists.
        let sel = objc2::sel!(_displayCaptureState);
        let responds: bool = unsafe { msg_send![&*self.webview, respondsToSelector: sel] };
        responds && {
            let state: isize = unsafe { msg_send![&*self.webview, _displayCaptureState] };
            state != 0
        }
    }

    /// Scripts that live on this page object are installed: the recorder or observe mode. Waking it
    /// from sleep would lose them.
    pub fn has_scripts(&self) -> bool {
        let s = self.scripts.borrow();
        s.recorder.is_some() || s.observer.is_some()
    }

    /// History + scroll position (NSData, safe to persist).
    pub fn interaction_state(&self) -> Option<Vec<u8>> {
        let state = unsafe { self.webview.interactionState() }?;
        let is_data: bool = unsafe { msg_send![&*state, isKindOfClass: objc2::class!(NSData)] };
        is_data.then(|| {
            let data: &NSData = unsafe { &*(Retained::as_ptr(&state) as *const NSData) };
            data.to_vec()
        })
    }

    /// Restores saved state. Returns false if it was invalid (WebKit silently ignores it).
    pub fn restore_state(&self, bytes: &[u8]) -> bool {
        // The browser restores its own tab (a page of its own included): its next navigation is the browser's.
        if !self.delegate.ivars().agent.get() {
            crate::internal_pages::allow_restore(&self.webview);
        }
        let data = NSData::with_bytes(bytes);
        unsafe { self.webview.setInteractionState(Some(&data)) };
        self.url().is_some()
    }
}

/// Page delegates alive (test hooks): one per page, gone with its page.
#[cfg(feature = "test-hooks")]
static DELEGATES_ALIVE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(feature = "test-hooks")]
struct Alive;

#[cfg(feature = "test-hooks")]
impl Alive {
    fn new() -> Self {
        DELEGATES_ALIVE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Alive
    }
}

#[cfg(feature = "test-hooks")]
impl Drop for Alive {
    fn drop(&mut self) {
        DELEGATES_ALIVE.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Test hooks: how many page delegates are alive.
#[cfg(feature = "test-hooks")]
pub fn delegates_alive() -> usize {
    DELEGATES_ALIVE.load(std::sync::atomic::Ordering::Relaxed)
}

/// Takes every script and message handler of ours off a content controller.
fn remove_scripts(
    ucc: &objc2_web_kit::WKUserContentController,
    ours: &objc2_web_kit::WKContentWorld,
) {
    unsafe {
        ucc.removeAllUserScripts();
        for channel in [
            RECORD_CHANNEL,
            OBSERVE_CHANNEL,
            PASSWORD_CHANNEL,
            ICON_CHANNEL,
            LOOP_CHANNEL,
            CARD_CHANNEL,
            INSPECT_CHANNEL,
        ] {
            ucc.removeScriptMessageHandlerForName_contentWorld(&NSString::from_str(channel), ours);
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        // A page dropped as the process ends finds this thread's storage gone already.
        let _ = AROUND.try_with(|a| {
            a.borrow_mut()
                .remove(&(std::ptr::from_ref(&*self.webview) as usize))
        });
        crate::pointer::forget(&self.webview);
        crate::pinch::forget(&self.webview);
        crate::internal_pages::forget(&self.webview);
        // The content controller keeps the message handler (the delegate) alive otherwise: everything goes, and
        // nothing is put back (installing for no scripts still added what every page gets, the loop guard's).
        if let Some(ours) = purowser_world(self.webview.mtm()) {
            let ucc = unsafe { self.webview.configuration().userContentController() };
            remove_scripts(&ucc, &ours);
        }
        unsafe {
            for k in KVO_KEYS {
                self.webview
                    .removeObserver_forKeyPath(&self.delegate, &NSString::from_str(k));
            }
            if plays_audio_known(&self.webview) {
                self.webview
                    .removeObserver_forKeyPath(&self.delegate, &NSString::from_str(AUDIO_KEY));
            }
            self.webview.setNavigationDelegate(None);
            self.webview.setUIDelegate(None);
            if self.delegate.ivars().loads.borrow().tracked {
                let none: Option<&AnyObject> = None;
                let _: () = msg_send![&*self.webview, _setResourceLoadDelegate: none];
            }
            self.webview.stopLoading();
        }
        self.webview.removeFromSuperview();
    }
}

/// One rendered image of a page's viewport (`Page::snapshot`).
pub struct Shot {
    /// Encoded JPEG or PNG.
    pub bytes: Vec<u8>,
    pub width: usize,
    pub height: usize,
    /// Every sampled pixel has the same value: a page that hasn't painted yet, or one that is blank.
    pub uniform: bool,
}

/// Whether a grid of pixels spread over the image all have the same value. A grid, not every pixel: cheap,
/// and a page with content almost never lines up with it.
fn is_uniform(rep: &objc2_app_kit::NSBitmapImageRep) -> bool {
    const GRID: isize = 40;
    let (w, h) = (rep.pixelsWide(), rep.pixelsHigh());
    if w < 2 || h < 2 {
        return true;
    }
    // Up to five samples per pixel (CMYK with alpha); RGBA uses four.
    let samples = (rep.samplesPerPixel().clamp(1, 5)) as usize;
    let pixel = |x: isize, y: isize| {
        let mut p = [0usize; 5];
        // SAFETY: `p` has room for every sample of a pixel (at most five).
        unsafe { rep.getPixel_atX_y(std::ptr::NonNull::from(&mut p).cast(), x, y) };
        p
    };
    let first = pixel(0, 0);
    (0..GRID).all(|j| {
        (0..GRID).all(|i| {
            let p = pixel(i * (w - 1) / (GRID - 1), j * (h - 1) / (GRID - 1));
            p[..samples] == first[..samples]
        })
    })
}

/// `(MIME type, bytes)` of a web archive's main resource (a binary property list: `WebMainResource` holds
/// `WebResourceData` and `WebResourceMIMEType`).
/// A document as WebKit keeps it (`Page::main_resource`).
pub struct Resource {
    pub mime: String,
    pub bytes: Vec<u8>,
    /// The encoding the server named for it, if any.
    pub encoding: Option<String>,
}

impl Resource {
    /// Its text, read in the encoding a browser reads it in (`charset::decode`).
    pub fn text(&self) -> String {
        crate::charset::decode(
            &self.bytes,
            self.encoding.as_deref(),
            self.mime.contains("html"),
        )
    }
}

fn archive_main_resource(data: &NSData) -> Option<Resource> {
    let plist: *mut AnyObject = unsafe {
        msg_send![objc2::class!(NSPropertyListSerialization), propertyListWithData: data, options: 0usize,
            format: std::ptr::null_mut::<usize>(), error: std::ptr::null_mut::<*mut NSError>()]
    };
    let get = |dict: &AnyObject, key: &str| -> Option<&AnyObject> {
        let v: *mut AnyObject = unsafe { msg_send![dict, objectForKey: &*NSString::from_str(key)] };
        unsafe { v.as_ref() }
    };
    let main = get(unsafe { plist.as_ref() }?, "WebMainResource")?;
    let bytes: &NSData =
        unsafe { &*(get(main, "WebResourceData")? as *const AnyObject as *const NSData) };
    let text = |key: &str| {
        get(main, key).map(|m| {
            let d: Retained<NSString> = unsafe { msg_send![m, description] };
            d.to_string()
        })
    };
    Some(Resource {
        mime: text("WebResourceMIMEType").unwrap_or_default(),
        bytes: bytes.to_vec(),
        encoding: text("WebResourceTextEncodingName").filter(|e| !e.is_empty()),
    })
}

/// A script error with the exception's message and line when WebKit gives them (`WKJavaScriptExceptionMessage`):
/// "A JavaScript exception occurred" alone doesn't say what failed.
fn js_error(e: &NSError) -> String {
    let info = e.userInfo();
    let get = |key: &str| -> Option<String> {
        let v: *mut AnyObject =
            unsafe { msg_send![&*info, objectForKey: &*NSString::from_str(key)] };
        unsafe { v.as_ref() }.map(crate::words::described)
    };
    let base = e.localizedDescription().to_string();
    match (
        get("WKJavaScriptExceptionMessage"),
        get("WKJavaScriptExceptionLineNumber"),
    ) {
        (Some(m), Some(l)) => format!("{base}: {m} (line {l})"),
        (Some(m), None) => format!("{base}: {m}"),
        _ => base,
    }
}

/// The recorder's message channel.
const RECORD_CHANNEL: &str = "pwRecord";
/// Observe mode's message channel (in Purowser's world; the hooks reach it through DOM events).
const OBSERVE_CHANNEL: &str = "pwObserve";

/// A message of the passwords script: it may hold a password, so printing it shows nothing of its contents.
#[derive(Clone)]
pub struct PasswordMessage {
    /// The sending frame's origin, from WebKit (`https://host[:port]/`).
    pub origin: String,
    pub json: String,
}

impl std::fmt::Debug for PasswordMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PasswordMessage(…)")
    }
}
const PASSWORD_CHANNEL: &str = "pwPasswords";
const ICON_CHANNEL: &str = "pwIcon";
/// The Agent Inspector's: the page's helpers say when it changed (`tell` in control.js).
const INSPECT_CHANNEL: &str = "pwInspect";
const LOOP_CHANNEL: &str = "pwLoop";
const CARD_CHANNEL: &str = "pwCard";

/// Settings → the loop guard: pages made from now on get `loop_guard.js`.
static LOOP_GUARD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_loop_guard(on: bool) {
    LOOP_GUARD.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// How many loop reports this run may still keep (a page can't fill the disk with them).
static LOOP_REPORTS_LEFT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(20);

/// A page's observers looped and the guard made them let go: what looped (the page's own words: kept as data,
/// never acted on) goes to `<profile>/logs/loops/<time>.json`, and a line to the log.
fn loop_reported(report: &str) {
    use std::sync::atomic::Ordering;
    if LOOP_REPORTS_LEFT
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_err()
    {
        return;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(report) else {
        return;
    };
    let url = value["url"].as_str().unwrap_or_default();
    let host = url
        .split_once("://")
        .map_or("", |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .to_string();
    crate::log::log(format!(
        "loop guard: a page of {host} looped ({} turns in {} ms); its thread was let go",
        value["turns"], value["ms"]
    ));
    let Some(dir) = crate::log::dir().map(|d| d.join("loops")) else {
        return;
    };
    let name = format!(
        "{}.json",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis())
    );
    let bytes = serde_json::to_vec_pretty(&value).unwrap_or_default();
    std::thread::spawn(move || {
        let _ = std::fs::create_dir_all(&dir); // io-ok: on a thread of its own
        let _ = std::fs::write(dir.join(name), bytes); // io-ok: on a thread of its own
    });
}

/// `Page::call_isolated` on a web view (the browser's own world, no user gesture), for parts that hold the view only.
pub fn call_isolated_on(
    webview: &WKWebView,
    frame: Option<&objc2_web_kit::WKFrameInfo>,
    body: &str,
    done: impl FnOnce(Result<String, String>) + 'static,
) {
    let mtm = webview.mtm();
    let Some(world) = purowser_world(mtm) else {
        return done(Err("the browser is quitting".into()));
    };
    let done = std::cell::Cell::new(Some(done));
    let block = block2::RcBlock::new(move |res: *mut AnyObject, err: *mut NSError| {
        let Some(done) = done.take() else { return };
        if let Some(e) = unsafe { err.as_ref() } {
            return done(Err(js_error(e)));
        }
        let text = unsafe { res.as_ref() }.map(crate::words::described);
        done(Ok(text.unwrap_or_default()));
    });
    // WebKit's own entry behind the public call, which says whether a gesture is made up (the public one always
    // does). Without it (another WebKit), the public call.
    let with_flag = objc2::sel!(_evaluateJavaScript:asAsyncFunction:withSourceURL:withArguments:forceUserGesture:inFrame:inWorld:completionHandler:);
    let has_flag: bool = unsafe { msg_send![webview, respondsToSelector: with_flag] };
    if has_flag {
        let _: () = unsafe {
            msg_send![
                webview,
                _evaluateJavaScript: &*NSString::from_str(body),
                asAsyncFunction: true,
                withSourceURL: None::<&NSURL>,
                withArguments: None::<&AnyObject>,
                forceUserGesture: false,
                inFrame: frame,
                inWorld: &*world,
                completionHandler: &*block,
            ]
        };
        return;
    }
    unsafe {
        webview.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(
            &NSString::from_str(body),
            None,
            frame,
            &world,
            Some(&block),
        )
    };
}

/// Purowser's own content world: its scripts' globals are hidden from the page and from extensions.
/// Purowser's own content world; `None` only while the process exits (its thread-locals are going, and pages
/// dropped then don't need their scripts any more).
fn purowser_world(mtm: MainThreadMarker) -> Option<Retained<objc2_web_kit::WKContentWorld>> {
    thread_local! {
        // A named world keeps its globals only while the instance lives.
        static WORLD: std::cell::OnceCell<Retained<objc2_web_kit::WKContentWorld>> = const { std::cell::OnceCell::new() };
    }
    WORLD
        .try_with(|w| w.get_or_init(|| make_world(mtm)).clone())
        .ok()
}

/// The browser's own world: its scripts see the page as a person does, closed shadow roots included (a sign-in box
/// or a human check drawn inside one is still on the screen). WebKit's own setting for a world, which its
/// autofill uses (private; checked to exist): without it, a plain named world, which stops at a closed root. Pages
/// can't tell: nothing of this world is visible from theirs.
fn make_world(mtm: MainThreadMarker) -> Retained<objc2_web_kit::WKContentWorld> {
    let name = NSString::from_str("purowser");
    let configured = (|| {
        let config_class = objc2::runtime::AnyClass::get(c"_WKContentWorldConfiguration")?;
        let world_class = <objc2_web_kit::WKContentWorld as objc2::ClassType>::class();
        world_class.class_method(objc2::sel!(_worldWithConfiguration:))?;
        let config: Retained<AnyObject> = unsafe { msg_send![config_class, new] };
        let can: bool = unsafe {
            msg_send![&*config, respondsToSelector: objc2::sel!(setAllowAccessToClosedShadowRoots:)]
        };
        if !can {
            return None;
        }
        unsafe {
            let _: () = msg_send![&*config, setName: &*name];
            let _: () = msg_send![&*config, setAllowAccessToClosedShadowRoots: true];
        }
        let world: Option<Retained<objc2_web_kit::WKContentWorld>> =
            unsafe { msg_send![world_class, _worldWithConfiguration: &*config] };
        world
    })();
    configured
        .unwrap_or_else(|| unsafe { objc2_web_kit::WKContentWorld::worldWithName(&name, mtm) })
}

/// Whether `webview` is an agent's page (or not one of the browser's tabs at all): its navigation delegate says.
pub fn is_agent_view(webview: &WKWebView) -> bool {
    let delegate = unsafe { webview.navigationDelegate() };
    let Some(delegate) = delegate else {
        return true;
    };
    let any: &AnyObject = delegate.as_ref();
    match any.downcast_ref::<PageDelegate>() {
        Some(d) => d.ivars().agent.get(),
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::{LOADS_LATE, Load, Loads, OPEN_KEEP};
    use std::time::{Duration, Instant};

    fn load(age: Duration) -> Load {
        Load {
            started: Instant::now() - age,
            kind: 0,
            host: "site.test".into(),
            url: None,
            sends: false,
            past_kept_copy: false,
        }
    }

    /// Requests long in flight leave the open table once it is large; one of them ending later still counts its
    /// refusal; the late list keeps the newest only.
    #[test]
    fn requests_long_in_flight_leave_the_table() {
        let mut l = Loads::default();
        for id in 0..70 {
            l.open.insert(id, load(OPEN_KEEP + Duration::from_secs(1)));
        }
        l.open.insert(100, load(Duration::from_secs(1)));
        l.age();
        assert_eq!(l.open.len(), 1, "only the young one stays");
        assert_eq!(l.late.len(), 70);
        assert!(!l.end(5, true), "an aged one isn't counted as open");
        assert_eq!(l.refused, 1, "its 503 still counts");
        assert!(l.end(100, false));
        for id in 1000..1000 + 2 * LOADS_LATE as u64 {
            l.open.insert(id, load(OPEN_KEEP * 2));
        }
        l.age();
        assert_eq!(l.late.len(), LOADS_LATE);
    }
}
