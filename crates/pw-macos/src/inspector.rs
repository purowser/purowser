//! The Agent Inspector: the page beside what an agent is given of it (`control::look`), and under it what agents did on
//! it, step by step (`control::steps`).
//!
//! It opens in a window's page area and follows the tab in front (`window::inspecting` is the window's side). The page
//! keeps the size it was laid out at and is drawn smaller at the area's top left, so nothing on it moves and it can't
//! tell; the elements of the list are framed over it (`Scene`), and the list itself is a page of the browser's own
//! behind and beside it (`Panel`). A step the user goes back to is shown in the page's place, as a picture over it: the
//! page itself goes on under that, and so does its agent. Nothing is put into the site's page, and nothing shown here
//! leaves the browser.
//!
//! The panel's page is served from the binary at a scheme of its own, with a store that keeps nothing. It can load
//! nothing else, only its main frame is heard, and what sites wrote reaches it as data it sets as text.

use std::cell::Cell;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSCompositingOperation, NSFont, NSFontWeight, NSGraphicsContext,
    NSImage, NSStringDrawing as _, NSView,
};
use objc2_foundation::{
    NSAffineTransform, NSData, NSDictionary, NSHTTPURLResponse, NSObject, NSObjectProtocol,
    NSPoint, NSRect, NSSize, NSString, NSURL,
};
use objc2_web_kit::{
    WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKScriptMessage,
    WKScriptMessageHandler, WKURLSchemeHandler, WKURLSchemeTask, WKUserContentController,
    WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use pw_protocol::types::PageId;

use crate::control::look::{Element, Kind, Place};
use crate::control::steps::{Past, Touched};

const SCHEME: &str = "purowser-inspector";
const HOME: &str = "purowser-inspector://panel/";
const CHANNEL: &str = "pwInspectorPanel";
/// The list's width beside the page.
pub const WIDTH: f64 = 380.0;

/// What the panel's page may load: its own script and style, nothing else.
const CONTENT_POLICY: &str = "default-src 'none'; script-src purowser-inspector:; style-src purowser-inspector:; \
     base-uri 'none'; form-action 'none'";

/// An agent did something on `page`, or more is known of what it did: an inspector open on it is told. Any thread.
pub fn stepped(page: &PageId) {
    // Nobody inspects anything, nearly always.
    if OPEN.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return;
    }
    let page = page.clone();
    dispatch2::DispatchQueue::main().exec_async(move || crate::window::inspecting::stepped(&page));
}

/// How many inspectors are open.
static OPEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// ── The panel ───────────────────────────────────────────────────────────────────────────────────────────────────

/// What the user has made of an agent's steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Make {
    Workflow,
    Test,
    Python,
    Typescript,
}

/// What the panel's page asks of the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Its page is built (also after its process ended and it was loaded again): it is told everything.
    Ready,
    Close,
    /// The agents' steps are chosen to show, or something else is.
    Steps(bool),
    /// What stands beside the page now: the steps, or else its elements or its text.
    View {
        steps: bool,
    },
    /// To the page as it was before a step, or after it.
    Step {
        id: u64,
        after: bool,
    },
    /// Back from there to the page as it is now.
    ToLive,
    /// What the agent did here, to be done again.
    Make(Make),
    /// Keep the workflow made of it, by this name.
    Keep(String),
    /// To the page with the workflows.
    Workflows,
    /// The journal of what was done here stays on this Mac, or no longer.
    KeepJournal(bool),
    /// The browser's page with every journal is asked for.
    JournalPage,
    /// The pointer is on this element's row.
    Hover(Option<u32>),
    /// The element kept.
    Pin(Option<u32>),
    /// Whether pointing at the page inspects it (else the page is the user's to use).
    Pick(bool),
    /// The user takes over the agent's page shown, to use it.
    TakeOver,
    /// Scroll the page to this element.
    Bring(u32),
}

impl Event {
    fn read(v: &serde_json::Value) -> Option<Self> {
        let node = || v["ref"].as_u64().and_then(|n| u32::try_from(n).ok());
        Some(match v["kind"].as_str()? {
            "ready" => Event::Ready,
            "close" => Event::Close,
            "steps" => Event::Steps(v["on"].as_bool()?),
            "view" => Event::View {
                steps: v["steps"].as_bool()?,
            },
            "step" => Event::Step {
                id: v["id"].as_u64()?,
                after: v["after"].as_bool()?,
            },
            "live" => Event::ToLive,
            "make" => Event::Make(match v["what"].as_str()? {
                "workflow" => Make::Workflow,
                "test" => Make::Test,
                "python" => Make::Python,
                "typescript" => Make::Typescript,
                _ => return None,
            }),
            "keep" => Event::Keep(v["name"].as_str()?.into()),
            "workflows" => Event::Workflows,
            "keep_journal" => Event::KeepJournal(v["on"].as_bool()?),
            "journal_page" => Event::JournalPage,
            "hover" => Event::Hover(node()),
            "pin" => Event::Pin(node()),
            "pick" => Event::Pick(v["on"].as_bool()?),
            "take_over" => Event::TakeOver,
            "bring" => Event::Bring(node()?),
            _ => return None,
        })
    }
}

pub struct HostIvars {
    webview: Cell<usize>,
    ready: Cell<bool>,
    events: Box<dyn Fn(Event)>,
}

define_class!(
    /// The browser's side of the panel: serves its page, hears its messages, keeps it at home.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWInspectorHost"]
    #[ivars = HostIvars]
    struct Host;

    unsafe impl NSObjectProtocol for Host {}

    unsafe impl WKURLSchemeHandler for Host {
        /// Answered at once, so there is never a task to stop.
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start(&self, _wv: &WKWebView, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            serve(task);
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop(&self, _wv: &WKWebView, _task: &ProtocolObject<dyn WKURLSchemeTask>) {}
    }

    unsafe impl WKScriptMessageHandler for Host {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn did_receive(&self, _ucc: &WKUserContentController, message: &WKScriptMessage) {
            // Only the panel's own page: its main frame, at its own scheme, in this web view.
            let frame = unsafe { message.frameInfo() };
            let from = unsafe { message.webView() }.map_or(0, |w| Retained::as_ptr(&w) as usize);
            if !unsafe { frame.isMainFrame() }
                || from != self.ivars().webview.get()
                || unsafe { frame.securityOrigin().protocol() }.to_string() != SCHEME
            {
                return;
            }
            let body = unsafe { message.body() };
            let event = serde_json::from_str(&crate::words::described(&body))
                .ok()
                .and_then(|v| Event::read(&v));
            if let Some(event) = event {
                if event == Event::Ready {
                    self.ivars().ready.set(true);
                }
                (self.ivars().events)(event);
            }
        }
    }

    unsafe impl WKNavigationDelegate for Host {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide_policy(
            &self,
            _wv: &WKWebView,
            action: &WKNavigationAction,
            handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let scheme = unsafe { action.request().URL() }
                .and_then(|u| u.scheme())
                .map(|s| s.to_string());
            handler.call((match scheme.as_deref() {
                Some(SCHEME) => WKNavigationActionPolicy::Allow,
                _ => WKNavigationActionPolicy::Cancel,
            },));
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn process_ended(&self, wv: &WKWebView) {
            self.ivars().ready.set(false);
            let wv = wv.retain();
            crate::window::defer(move || load(&wv));
        }
    }
);

fn load(wv: &WKWebView) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(HOME)) {
        unsafe { wv.loadRequest(&objc2_foundation::NSURLRequest::requestWithURL(&url)) };
    }
}

fn serve(task: &ProtocolObject<dyn WKURLSchemeTask>) {
    let Some(url) = (unsafe { task.request().URL() }) else {
        return;
    };
    let path = url.path().map(|p| p.to_string()).unwrap_or_default();
    let (status, kind, body) = match path.as_str() {
        "" | "/" => (200, "text/html", include_str!("inspector/index.html")),
        "/panel.css" => (200, "text/css", include_str!("inspector/panel.css")),
        "/panel.js" => (200, "text/javascript", include_str!("inspector/panel.js")),
        _ => (404, "text/plain", ""),
    };
    let headers = [
        ("Content-Type", format!("{kind}; charset=utf-8")),
        ("Cache-Control", "no-store".to_string()),
        ("Content-Security-Policy", CONTENT_POLICY.to_string()),
        ("X-Content-Type-Options", "nosniff".to_string()),
    ];
    let (names, values): (Vec<_>, Vec<_>) = headers
        .iter()
        .map(|(n, v)| (NSString::from_str(n), NSString::from_str(v)))
        .unzip();
    let headers = NSDictionary::from_slices(
        &names.iter().map(|n| &**n).collect::<Vec<_>>(),
        &values.iter().map(|v| &**v).collect::<Vec<_>>(),
    );
    let response = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
        NSHTTPURLResponse::alloc(),
        &url,
        status,
        Some(&NSString::from_str("HTTP/1.1")),
        Some(&headers),
    );
    let Some(response) = response else { return };
    unsafe {
        task.didReceiveResponse(&response);
        task.didReceiveData(&NSData::with_bytes(body.as_bytes()));
        task.didFinish();
    }
}

/// The open panel: its web view, and the browser's side of it.
pub struct Panel {
    webview: Retained<WKWebView>,
    host: Retained<Host>,
}

impl Panel {
    /// `events` is called from a WebKit callback: the window queues them, never acts on its state in place.
    pub fn open(mtm: MainThreadMarker, events: impl Fn(Event) + 'static) -> Self {
        let host = Host::alloc(mtm).set_ivars(HostIvars {
            webview: Cell::new(0),
            ready: Cell::new(false),
            events: Box::new(events),
        });
        let host: Retained<Host> = unsafe { msg_send![super(host), init] };
        let webview = unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            config.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
            config.setURLSchemeHandler_forURLScheme(
                Some(ProtocolObject::from_ref(&*host)),
                &NSString::from_str(SCHEME),
            );
            config.userContentController().addScriptMessageHandler_name(
                ProtocolObject::from_ref(&*host),
                &NSString::from_str(CHANNEL),
            );
            let prefs = config.preferences();
            prefs.setJavaScriptCanOpenWindowsAutomatically(false);
            prefs.setElementFullscreenEnabled(false);
            let webview = WKWebView::initWithFrame_configuration(
                WKWebView::alloc(mtm),
                crate::ui::rect(0.0, 0.0, 800.0, 600.0),
                &config,
            );
            webview.setNavigationDelegate(Some(ProtocolObject::from_ref(&*host)));
            webview.setAllowsBackForwardNavigationGestures(false);
            webview.setAllowsMagnification(false);
            if cfg!(debug_assertions) {
                webview.setInspectable(true);
            }
            webview
        };
        host.ivars()
            .webview
            .set(Retained::as_ptr(&webview) as usize);
        load(&webview);
        OPEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self { webview, host }
    }

    pub fn view(&self) -> &WKWebView {
        &self.webview
    }

    /// Whether its page is built and listening.
    pub fn ready(&self) -> bool {
        self.host.ivars().ready.get()
    }

    /// Hands the page `v` (`window.pwInspector.<what>`): as text it parses, never as code.
    pub fn tell(&self, what: &str, v: &serde_json::Value) {
        if !self.ready() {
            return;
        }
        let text = serde_json::Value::String(v.to_string());
        let js = format!("window.pwInspector.{what}(JSON.parse({text}))");
        unsafe {
            self.webview
                .evaluateJavaScript_completionHandler(&NSString::from_str(&js), None)
        };
    }

    /// Runs `js` in the panel's page; `done` gets the result's description, or the error (test hooks).
    #[cfg(feature = "test-hooks")]
    pub fn eval(&self, js: &str, done: impl FnOnce(Result<String, String>) + 'static) {
        let done = Cell::new(Some(done));
        let block = block2::RcBlock::new(
            move |res: *mut AnyObject, err: *mut objc2_foundation::NSError| {
                let Some(done) = done.take() else { return };
                if let Some(e) = unsafe { err.as_ref() } {
                    return done(Err(e.localizedDescription().to_string()));
                }
                let text = unsafe { res.as_ref() }.map(crate::words::described);
                done(Ok(text.unwrap_or_default()));
            },
        );
        unsafe {
            self.webview
                .evaluateJavaScript_completionHandler(&NSString::from_str(js), Some(&block))
        };
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        OPEN.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        // The content controller keeps the message handler (the host) alive otherwise.
        unsafe {
            self.webview
                .configuration()
                .userContentController()
                .removeScriptMessageHandlerForName(&NSString::from_str(CHANNEL));
            self.webview.setNavigationDelegate(None);
        }
        self.webview.removeFromSuperview();
    }
}

/// The panel's words: the language pack's, by the names its page uses.
pub fn words() -> serde_json::Value {
    use pw_i18n as l;
    #[rustfmt::skip]
    let words: &[(&str, &str)] = &[
        ("title", l::INSPECTOR_TITLE()),
        ("ways", l::INSPECTOR_WAYS()),
        ("steps_view", l::INSPECTOR_STEPS_VIEW()),
        ("elements", l::INSPECTOR_ELEMENTS()),
        ("text", l::INSPECTOR_TEXT()),
        ("pick", l::INSPECTOR_PICK()),
        ("close", l::INSPECTOR_CLOSE()),
        ("steps", l::INSPECTOR_STEPS()),
        ("step_earlier", l::INSPECTOR_STEP_EARLIER()),
        ("step_later", l::INSPECTOR_STEP_LATER()),
        ("moment", l::INSPECTOR_MOMENT()),
        ("before", l::INSPECTOR_BEFORE()),
        ("after", l::INSPECTOR_AFTER()),
        ("live", l::INSPECTOR_LIVE()),
        ("to_live", l::INSPECTOR_TO_LIVE()),
        ("n_new", l::INSPECTOR_N_NEW()),
        ("no_steps", l::INSPECTOR_NO_STEPS()),
        ("no_agent", l::INSPECTOR_NO_AGENT()),
        ("did", l::INSPECTOR_DID()),
        ("did_one", l::INSPECTOR_DID_ONE()),
        ("did_asked", l::INSPECTOR_DID_ASKED()),
        ("did_asked_one", l::INSPECTOR_DID_ASKED_ONE()),
        ("did_failed", l::INSPECTOR_DID_FAILED()),
        ("did_failed_one", l::INSPECTOR_DID_FAILED_ONE()),
        ("did_took", l::INSPECTOR_DID_TOOK()),
        ("milliseconds", l::INSPECTOR_MILLISECONDS()),
        ("seconds", l::INSPECTOR_SECONDS()),
        ("minutes", l::INSPECTOR_MINUTES()),
        ("had", l::INSPECTOR_HAD()),
        ("had_one", l::INSPECTOR_HAD_ONE()),
        ("had_none", l::INSPECTOR_HAD_NONE()),
        ("size", l::INSPECTOR_SIZE()),
        ("would_see", l::INSPECTOR_WOULD_SEE()),
        ("would_see_one", l::INSPECTOR_WOULD_SEE_ONE()),
        ("would_see_some", l::INSPECTOR_WOULD_SEE_SOME()),
        ("agent_sees", l::INSPECTOR_AGENT_SEES()),
        ("agent_sees_one", l::INSPECTOR_AGENT_SEES_ONE()),
        ("agent_some", l::INSPECTOR_AGENT_SEES_SOME()),
        ("with_covered", l::INSPECTOR_WITH_COVERED()),
        ("given_when", l::INSPECTOR_GIVEN_WHEN()),
        ("given_cut", l::INSPECTOR_GIVEN_CUT()),
        ("policy_ask", l::INSPECTOR_POLICY_ASK()),
        ("policy_read_only", l::INSPECTOR_POLICY_READ_ONLY()),
        ("find", l::INSPECTOR_FIND()),
        ("top", l::INSPECTOR_TOP()),
        ("late_title", l::INSPECTOR_LATE_TITLE()),
        ("show_more", l::INSPECTOR_SHOW_MORE()),
        ("none_found", l::INSPECTOR_NONE_FOUND()),
        ("no_elements", l::INSPECTOR_NO_ELEMENTS()),
        ("no_name", l::INSPECTOR_NO_NAME()),
        ("link", l::INSPECTOR_KIND_LINK()),
        ("button", l::INSPECTOR_KIND_BUTTON()),
        ("field", l::INSPECTOR_KIND_FIELD()),
        ("choice", l::INSPECTOR_KIND_CHOICE()),
        ("group", l::INSPECTOR_KIND_GROUP()),
        ("popup", l::INSPECTOR_KIND_POPUP()),
        ("search_field", l::INSPECTOR_KIND_SEARCH_FIELD()),
        ("text_field", l::INSPECTOR_KIND_TEXT_FIELD()),
        ("radio", l::INSPECTOR_KIND_RADIO()),
        ("checkbox", l::INSPECTOR_KIND_CHECKBOX()),
        ("tab", l::INSPECTOR_KIND_TAB()),
        ("frame", l::INSPECTOR_KIND_FRAME()),
        ("message", l::INSPECTOR_KIND_MESSAGE()),
        ("n_link", l::INSPECTOR_COUNT_LINK()),
        ("n_button", l::INSPECTOR_COUNT_BUTTON()),
        ("n_field", l::INSPECTOR_COUNT_FIELD()),
        ("n_choice", l::INSPECTOR_COUNT_CHOICE()),
        ("with_state", l::INSPECTOR_WITH_STATE()),
        ("checked", l::INSPECTOR_CHECKED()),
        ("pressed", l::INSPECTOR_PRESSED()),
        ("selected", l::INSPECTOR_CHECKED()),
        ("current", l::INSPECTOR_CURRENT()),
        ("expanded", l::INSPECTOR_EXPANDED()),
        ("invalid", l::INSPECTOR_INVALID()),
        ("kind_under", l::INSPECTOR_KIND_UNDER()),
        ("covered", l::INSPECTOR_COVERED()),
        ("off", l::INSPECTOR_OFF()),
        ("asks", l::INSPECTOR_ASKS()),
        ("goes", l::INSPECTOR_GOES()),
        ("refused", l::INSPECTOR_REFUSED()),
        ("why_name", l::INSPECTOR_WHY_NAME()),
        ("why_address", l::INSPECTOR_WHY_ADDRESS()),
        ("why_form", l::INSPECTOR_WHY_FORM()),
        ("why_yes", l::INSPECTOR_WHY_YES()),
        ("why_choice", l::INSPECTOR_WHY_CHOICE()),
        ("late", l::INSPECTOR_LATE()),
        ("touched", l::INSPECTOR_TOUCHED()),
        ("in_frame", l::INSPECTOR_IN_FRAME()),
        ("above", l::INSPECTOR_ABOVE()),
        ("below", l::INSPECTOR_BELOW()),
        ("bring", l::INSPECTOR_BRING()),
        ("nothing_here", l::INSPECTOR_NOTHING_HERE()),
        ("nothing_picture", l::INSPECTOR_NOTHING_PICTURE()),
        ("nothing_text", l::INSPECTOR_NOTHING_TEXT()),
        ("nothing_heading", l::INSPECTOR_NOTHING_HEADING()),
        ("nothing_press", l::INSPECTOR_NOTHING_PRESS()),
        ("nothing_at_all", l::INSPECTOR_NOTHING_AT_ALL()),
        ("nothing_tag", l::INSPECTOR_NOTHING_TAG()),
        ("key_late", l::INSPECTOR_KEY_LATE()),
        ("key_covered", l::INSPECTOR_KEY_COVERED()),
        ("key_asks", l::INSPECTOR_KEY_ASKS()),
        ("hint_point", l::INSPECTOR_HINT_POINT()),
        ("hint_use", l::INSPECTOR_HINT_USE()),
        ("hint_steps", l::INSPECTOR_HINT_STEPS()),
        ("hint_page", l::INSPECTOR_HINT_PAGE()),
        ("make", l::INSPECTOR_MAKE()),
        ("make_workflow", l::INSPECTOR_MAKE_WORKFLOW()),
        ("make_test", l::INSPECTOR_MAKE_TEST()),
        ("make_python", l::INSPECTOR_MAKE_PYTHON()),
        ("make_typescript", l::INSPECTOR_MAKE_TYPESCRIPT()),
        ("made_copied", l::INSPECTOR_MADE_COPIED()),
        ("made_file", l::INSPECTOR_MADE_FILE()),
        ("made_unsaved", l::INSPECTOR_MADE_UNSAVED()),
        ("made_nothing", l::INSPECTOR_MADE_NOTHING()),
        ("made_blank", l::INSPECTOR_MADE_BLANK()),
        ("made_blank_one", l::INSPECTOR_MADE_BLANK_ONE()),
        ("made_left", l::INSPECTOR_MADE_LEFT()),
        ("made_left_one", l::INSPECTOR_MADE_LEFT_ONE()),
        ("made_out", l::INSPECTOR_MADE_OUT()),
        ("made_out_one", l::INSPECTOR_MADE_OUT_ONE()),
        ("made_tabs", l::INSPECTOR_MADE_TABS()),
        ("made_gap", l::INSPECTOR_MADE_GAP()),
        ("name", l::INSPECTOR_NAME()),
        ("name_what", l::INSPECTOR_NAME_WHAT()),
        ("name_asks", l::INSPECTOR_NAME_ASKS()),
        ("name_save", l::PASSWORDS_SAVE()),
        ("name_cancel", l::DIALOG_CANCEL()),
        ("name_taken", l::INSPECTOR_NAME_TAKEN()),
        ("name_full", l::INSPECTOR_NAME_FULL()),
        ("name_failed", l::INSPECTOR_NAME_FAILED()),
        ("name_kept", l::INSPECTOR_NAME_KEPT()),
        ("name_show", l::INSPECTOR_NAME_SHOW()),
        ("age_ends", l::INSPECTOR_AGE_ENDS()),
        ("age_soon", l::INSPECTOR_AGE_SOON()),
        ("age_kept", l::INSPECTOR_AGE_KEPT()),
        ("age_keep", l::INSPECTOR_AGE_KEEP()),
        ("age_let", l::INSPECTOR_AGE_LET()),
        ("all_journals", l::INSPECTOR_ALL_JOURNALS()),
        ("days", l::TIME_DAYS()),
        ("days_one", l::TIME_DAYS_ONE()),
        ("hours", l::TIME_HOURS()),
        ("hours_one", l::TIME_HOURS_ONE()),
        ("mins", l::TIME_MINUTES()),
        ("mins_one", l::TIME_MINUTES_ONE()),
        ("hint_xray", l::INSPECTOR_HINT_XRAY()),
        ("missed_agent", l::INSPECTOR_MISSED_AGENT()),
        ("missed_picking", l::INSPECTOR_MISSED_PICKING()),
        ("take_over", l::AGENT_BAR_TAKE_OVER()),
        ("use_page", l::INSPECTOR_USE_PAGE()),
        ("why_private", l::INSPECTOR_WHY_PRIVATE()),
        ("why_site_blocked", l::INSPECTOR_WHY_SITE_BLOCKED()),
        ("why_dialog", l::INSPECTOR_WHY_DIALOG()),
        ("why_no_page", l::INSPECTOR_WHY_NO_PAGE()),
    ];
    let words: serde_json::Map<String, serde_json::Value> = words
        .iter()
        .map(|(k, v)| (k.to_string(), serde_json::json!(v)))
        .collect();
    serde_json::json!({ "lang": l::LANGUAGE_CODE(), "words": words })
}

// ── What is drawn over the page ─────────────────────────────────────────────────────────────────────────────────

/// A box around an element, in the page's viewport.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    radius: f64,
}

/// An element that shows on the page.
#[derive(Debug, Clone)]
struct Framed {
    node: u32,
    name: String,
    kind: Kind,
    told: bool,
    covered: bool,
    off: bool,
    asks: bool,
    /// As the page has it: what the pointer is over.
    at: Vec<[f64; 4]>,
    /// What is drawn around it.
    frames: Vec<Frame>,
}

/// What is drawn of a moment the user went back to, beside its elements.
pub struct Then {
    /// `None`: nothing was kept of it.
    pub past: Option<Past>,
    /// The element its step is about, and the ones that came with the step.
    pub mine: Option<u32>,
    pub fresh: Vec<u32>,
}

/// The frames over the page, and what the user points at. Its measures are the page's own (CSS pixels of its
/// viewport); lines keep their width on the screen however small the page is drawn.
#[derive(Default)]
pub struct Scene {
    framed: Vec<Framed>,
    /// The element under the pointer, on the page or in the list.
    pub hot: Option<u32>,
    /// The element the user keeps.
    pub pinned: Option<u32>,
    /// What an agent touched last; where it shows, if it does (`Look::touched_at`).
    pub touched: Option<Touched>,
    pub touched_at: Option<([f64; 4], f64)>,
    /// How strongly the box around it was drawn last (test hooks).
    #[cfg(feature = "test-hooks")]
    pub touched_drawn: Cell<f64>,
    /// Beside the page stand the steps, not its elements: only what a step is about has a frame, and what is pointed at.
    pub quiet: bool,
    /// ⌥ is held: everything an agent can't press or fill in goes dark.
    pub xray: bool,
    /// The page moves (it is being scrolled): the frames would be off.
    pub moving: bool,
    /// The page's ground is dark.
    pub dark: bool,
    /// How much smaller the page is drawn, and its own zoom.
    pub shown_at: f64,
    pub zoom: f64,
    /// The part of the page's viewport that shows (`Look::seen`): a pinch magnifies the page.
    pub seen: Seen,
    /// The page isn't shown as it is now, but as it was then.
    pub then: Option<Then>,
    /// Which moment that is.
    pub tag: Tag,
    /// The edge it was drawn at last (test hooks).
    #[cfg(feature = "test-hooks")]
    pub tag_drawn: Cell<Option<Place>>,
}

/// What stands on the page's place while a moment gone by is shown there: which one it is and, where it isn't the one in
/// the address field, the address the page had.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tag {
    pub text: String,
    pub address: Option<String>,
}

/// The box around what an agent touched last stays this long, then fades. The list goes on saying which it was.
const TOUCHED_STAYS: Duration = Duration::from_secs(10);
const TOUCHED_FADES: Duration = Duration::from_millis(600);
/// A step of the fade.
const FADE_STEP: Duration = Duration::from_millis(16);

/// How strongly that box is drawn so long after the touch, and when that is another: `None` once it is gone.
fn touched_box(since: Duration, fades: bool) -> (f64, Option<Duration>) {
    let Some(fading) = since.checked_sub(TOUCHED_STAYS) else {
        return (1.0, Some(TOUCHED_STAYS - since));
    };
    if !fades || fading >= TOUCHED_FADES {
        return (0.0, None);
    }
    // Slow to begin, as the app's other fades.
    let gone = fading.as_secs_f64() / TOUCHED_FADES.as_secs_f64();
    (1.0 - gone * gone, Some(FADE_STEP))
}

/// A part of the viewport: its corner, and how much larger than laid out it is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub x: f64,
    pub y: f64,
    pub k: f64,
}

impl Default for Seen {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            k: 1.0,
        }
    }
}

/// How far a frame stands off its element at most.
fn stand_off(e: &Element) -> f64 {
    match (e.role.as_str(), e.kind) {
        ("radio" | "checkbox", _) => 3.0,
        (_, Kind::Link) => 2.0,
        _ => 1.5,
    }
}

/// The frames of `elements`: each stands a little off its element, and less where the next one is close, so two never
/// cross.
fn frame(elements: &[Element]) -> Vec<Framed> {
    let shown = |e: &&Element| !e.at.is_empty();
    let boxes: Vec<(u32, [f64; 4])> = elements
        .iter()
        .filter(shown)
        .filter(|e| e.kind != Kind::Group)
        .flat_map(|e| e.at.iter().map(|b| (e.node, *b)))
        .collect();
    elements
        .iter()
        .filter(shown)
        .map(|e| {
            let most = stand_off(e);
            let frames =
                e.at.iter()
                    .map(|&[x, y, w, h]| {
                        let (mut beside, mut below) = (99.0f64, 99.0f64);
                        for (_, [ox, oy, ow, oh]) in boxes.iter().filter(|(n, _)| *n != e.node) {
                            let across = (ox - x - w).max(x - ox - ow);
                            let down = (oy - y - h).max(y - oy - oh);
                            if across < 0.0 && down > -2.0 {
                                below = below.min(down);
                            }
                            if down < 0.0 && across > -2.0 {
                                beside = beside.min(across);
                            }
                        }
                        let off = |gap: f64| (gap / 2.0 - 0.75).clamp(-1.0, most);
                        let (dx, dy) = (off(beside), off(below));
                        let h = h + 2.0 * dy;
                        let radius = match e.role.as_str() {
                            "radio" => h / 2.0,
                            _ if e.radius > 0.0 => e.radius + dy,
                            _ => 3.0,
                        };
                        Frame {
                            x: x - dx,
                            y: y - dy,
                            w: w + 2.0 * dx,
                            h,
                            radius: radius.min(h / 2.0).max(0.0),
                        }
                    })
                    .collect();
            Framed {
                node: e.node,
                name: e.name.clone(),
                kind: e.kind,
                told: e.told,
                covered: e.covered,
                off: e.off,
                asks: false,
                at: e.at.clone(),
                frames,
            }
        })
        .collect()
}

fn color(rgb: u32, alpha: f64) -> Retained<NSColor> {
    let part = |shift: u32| f64::from((rgb >> shift) & 0xff) / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(part(16), part(8), part(0), alpha)
}

/// A kind's color over a page, on a light ground or a dark one. The panel's are the same (`panel.css`).
fn kind_color(kind: Kind, dark: bool) -> u32 {
    match (kind, dark) {
        (Kind::Link, false) => 0x0b63e5,
        (Kind::Link, true) => 0x74abff,
        (Kind::Button, false) => 0xe8710a,
        (Kind::Button, true) => 0xff9d52,
        (Kind::Field, false) => 0x006e5b,
        (Kind::Field, true) => 0x45c9ad,
        (Kind::Choice, false) => 0xb5179e,
        (Kind::Choice, true) => 0xf07fda,
        (Kind::Group, false) => 0x6a6f76,
        (Kind::Group, true) => 0xa7adb4,
    }
}

impl Framed {
    /// Whether an agent can press it or fill it in, as the page stands and with the answer it got.
    fn lit(&self) -> bool {
        self.told && !self.covered && !self.off
    }
}

impl Frame {
    /// The line through an element the page has switched off.
    fn strike(&self) -> Retained<NSBezierPath> {
        let line = NSBezierPath::bezierPath();
        line.moveToPoint(NSPoint::new(self.x + 3.0, self.y + self.h - 3.0));
        line.lineToPoint(NSPoint::new(self.x + self.w - 3.0, self.y + 3.0));
        line
    }

    fn path(&self) -> Retained<NSBezierPath> {
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
            crate::ui::rect(self.x, self.y, self.w, self.h),
            self.radius,
            self.radius,
        )
    }
}

/// Draws lines whose widths are the screen's, whatever the page is drawn at.
struct Pen {
    /// One point of the screen, in the page's measure.
    point: f64,
}

impl Pen {
    fn line(&self, path: &NSBezierPath, color: &NSColor, width: f64, dash: &[f64]) {
        let dash: Vec<f64> = dash.iter().map(|d| d * self.point).collect();
        unsafe {
            path.setLineDash_count_phase(
                match dash.is_empty() {
                    true => std::ptr::null(),
                    false => dash.as_ptr(),
                },
                dash.len() as isize,
                0.0,
            )
        };
        path.setLineWidth(width * self.point);
        color.setStroke();
        path.stroke();
    }

    /// Slanted lines inside `f`, and a thin wash of the same color.
    fn hatch(&self, f: &Frame, rgb: u32, dim: f64) {
        NSGraphicsContext::saveGraphicsState_class();
        f.path().addClip();
        color(rgb, 0.10 * dim).setFill();
        NSBezierPath::fillRect(crate::ui::rect(f.x, f.y, f.w, f.h));
        let step = 7.0 * self.point * std::f64::consts::SQRT_2;
        let lines = NSBezierPath::bezierPath();
        let mut x = ((f.x - f.y - f.h) / step).floor() * step + f.y + f.h;
        while x < f.x + f.w + f.h {
            lines.moveToPoint(NSPoint::new(x - f.h, f.y + f.h));
            lines.lineToPoint(NSPoint::new(x, f.y));
            x += step;
        }
        self.line(&lines, &color(rgb, 0.5 * dim), 2.2, &[]);
        NSGraphicsContext::restoreGraphicsState_class();
    }
}

impl Scene {
    /// Another look: its elements, and whether a press that sends waits for the user.
    pub fn set_elements(&mut self, elements: &[Element], asks: bool) {
        self.framed = frame(elements);
        for f in &mut self.framed {
            f.asks = asks
                && elements
                    .iter()
                    .any(|e| e.node == f.node && e.sends.is_some() && !e.off);
        }
        let known = |n: &u32| elements.iter().any(|e| e.node == *n);
        self.hot = self.hot.filter(known);
        self.pinned = self.pinned.filter(known);
    }

    /// Fits the moment shown into the page's place (`size`, as the page is laid out now): as large as it goes, at the top.
    /// The place its picture has there.
    pub fn fit(&mut self, size: NSSize) -> Option<NSRect> {
        let stand = self.then.as_ref()?.past.as_ref()?.stand;
        let ([w, h], [x, y, k]) = (stand.size, stand.seen);
        let zoom = (size.width / w).min(size.height / h);
        let left = (size.width - w * zoom) / 2.0;
        self.zoom = zoom;
        self.seen = Seen {
            x: x - left / (zoom * k),
            y,
            k,
        };
        Some(crate::ui::rect(left, 0.0, w * zoom, h * zoom))
    }

    /// Nothing is known of the page any more.
    pub fn clear(&mut self) {
        self.framed.clear();
        self.hot = None;
        self.pinned = None;
        self.touched = None;
        self.touched_at = None;
    }

    /// How strongly the box around what an agent touched last is drawn now, and when that changes.
    fn touched_now(&self) -> (f64, Option<Instant>) {
        let Some(t) = &self.touched else {
            return (0.0, None);
        };
        let since = t.when.elapsed();
        let (ink, rest) = touched_box(since, crate::ui::motion_allowed());
        (ink, rest.map(|rest| t.when + since + rest))
    }

    /// When the frames are to be drawn again for that box alone: it begins to fade, or fades.
    pub fn touched_changes_at(&self) -> Option<Instant> {
        self.touched_now().1
    }

    /// How many points of the screen one of the page's CSS pixels takes.
    fn scale(&self) -> f64 {
        self.shown_at * self.zoom * self.seen.k
    }

    /// The point of the page's viewport under one of the place it is drawn in.
    pub fn on_page(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let k = self.scale();
        (k > 0.0).then(|| (x / k + self.seen.x, y / k + self.seen.y))
    }

    /// Where a point of the page's viewport is, in the place the page is drawn in (test hooks).
    #[cfg(feature = "test-hooks")]
    pub fn on_view(&self, x: f64, y: f64) -> (f64, f64) {
        let k = self.scale();
        ((x - self.seen.x) * k, (y - self.seen.y) * k)
    }

    /// The element at a point of the page: the smallest one there; a row or a card only where nothing in it is.
    pub fn at(&self, x: f64, y: f64) -> Option<u32> {
        const SLACK: f64 = 2.0;
        let mut best: Option<(bool, f64, u32)> = None;
        for f in &self.framed {
            for [bx, by, w, h] in &f.at {
                let inside = x >= bx - SLACK
                    && x <= bx + w + SLACK
                    && y >= by - SLACK
                    && y <= by + h + SLACK;
                let this = (f.kind == Kind::Group, w * h);
                if inside && best.is_none_or(|(group, area, _)| this < (group, area)) {
                    best = Some((this.0, this.1, f.node));
                }
            }
        }
        best.map(|(_, _, node)| node)
    }

    /// The elements that stay lit while ⌥ is held (test hooks).
    #[cfg(feature = "test-hooks")]
    pub fn lit(&self) -> Vec<u32> {
        self.framed
            .iter()
            .filter(|f| f.kind != Kind::Group && f.lit())
            .map(|f| f.node)
            .collect()
    }

    /// How many elements have a frame on the page (test hooks).
    #[cfg(feature = "test-hooks")]
    pub fn frames(&self) -> usize {
        self.framed.iter().filter(|f| f.kind != Kind::Group).count()
    }

    /// Where an element is on the page, in its viewport (test hooks).
    #[cfg(feature = "test-hooks")]
    pub fn place(&self, node: u32) -> Option<[f64; 4]> {
        self.framed
            .iter()
            .find(|f| f.node == node)?
            .at
            .first()
            .copied()
    }

    /// Draws the frames over the page, in a view as big as the page is laid out.
    pub fn draw(&self, view: &NSView) {
        if self.shown_at <= 0.0 {
            return;
        }
        let nothing = self.then.as_ref().is_some_and(|t| t.past.is_none());
        if !self.moving && !nothing && self.scale() > 0.0 {
            self.draw_page(view);
        }
        if let Some(then) = &self.then {
            self.draw_then(then, view.bounds().size);
        }
    }

    fn draw_page(&self, view: &NSView) {
        let Seen { x, y, k } = self.seen;
        NSGraphicsContext::saveGraphicsState_class();
        let to_page = NSAffineTransform::transform();
        to_page.scaleBy(self.zoom * k);
        to_page.translateXBy_yBy(-x, -y);
        objc2_app_kit::NSAffineTransformNSAppKitAdditions::concat(&*to_page);
        let pen = Pen {
            point: 1.0 / self.scale(),
        };
        let size = view.bounds().size;
        let whole = self.zoom * k;
        let page = crate::ui::rect(x, y, size.width / whole, size.height / whole);
        if self.xray {
            self.draw_dark(&pen, page);
        } else {
            self.draw_frames(&pen);
        }
        match &self.then {
            None => self.draw_touched(&pen, page),
            Some(then) => {
                if !self.pictured() {
                    self.draw_names(then, &pen);
                }
                if let Some(past) = &then.past
                    && let Some(at) = past.mine
                {
                    self.draw_box(&pen, page, then.mine, at, &past.agent, 1.0);
                }
            }
        }
        let hot = |n: Option<u32>| self.framed.iter().find(|f| Some(f.node) == n);
        if let Some(f) = hot(self.pinned) {
            self.draw_one(f, &pen, 1.0, true);
        }
        if let Some(f) = hot(self.hot).filter(|f| Some(f.node) != self.pinned) {
            self.draw_one(f, &pen, 1.0, true);
        }
        let shows =
            |f: &&Framed| self.has_frame(f) || [self.hot, self.pinned].contains(&Some(f.node));
        let asks = |f: &&Framed| f.asks && !self.xray;
        for f in self.framed.iter().filter(asks).filter(shows) {
            self.draw_hand(f, &pen, page.origin.y);
        }
        NSGraphicsContext::restoreGraphicsState_class();
    }

    fn halo(&self, alpha: f64) -> Retained<NSColor> {
        match self.dark {
            // (On the panel's own ground there is nothing to stand out from.)
            _ if !self.pictured() => color(0, 0.0),
            true => color(0x0e1114, alpha),
            false => color(0xffffff, alpha),
        }
    }

    /// A page shows under the frames: the page itself, or a picture of the moment.
    fn pictured(&self) -> bool {
        self.then
            .as_ref()
            .and_then(|t| t.past.as_ref())
            .is_none_or(|p| p.picture.is_some())
    }

    /// The elements a step is about, and the ones that came with it.
    fn of_step(&self) -> (Option<u32>, &[u32]) {
        match &self.then {
            Some(then) => (then.mine, &then.fresh),
            None => (None, &[]),
        }
    }

    /// While the user points at one, or a step is about some, the others step back.
    fn steps_back(&self) -> bool {
        let (mine, fresh) = self.of_step();
        self.hot.is_some() || self.pinned.is_some() || mine.is_some() || !fresh.is_empty()
    }

    /// Whether an element has a frame of its own, pointed at or not. (Where there is no picture of the page, the frames
    /// are all there is to see of it.)
    fn has_frame(&self, f: &Framed) -> bool {
        let (mine, fresh) = self.of_step();
        let own = mine == Some(f.node) || fresh.contains(&f.node);
        f.kind != Kind::Group && (own || !self.quiet || !self.pictured())
    }

    /// The elements that have one (test hooks).
    #[cfg(feature = "test-hooks")]
    pub fn drawn(&self) -> Vec<u32> {
        let framed = self.framed.iter().filter(|f| self.has_frame(f));
        framed.map(|f| f.node).collect()
    }

    fn draw_frames(&self, pen: &Pen) {
        let (mine, fresh) = self.of_step();
        let dim = if self.steps_back() { 0.42 } else { 1.0 };
        for f in self.framed.iter().filter(|f| self.has_frame(f)) {
            let fresh = fresh.contains(&f.node);
            let own = fresh || mine == Some(f.node);
            self.draw_one(f, pen, if own { 1.0 } else { dim }, fresh);
        }
    }

    /// The elements' names in their boxes, where there is no picture they would be read on.
    fn draw_names(&self, then: &Then, pen: &Pen) {
        let line = 13.0 * pen.point;
        let inside = 3.0 * pen.point;
        for f in self.framed.iter().filter(|f| f.kind != Kind::Group) {
            let Some([x, y, w, h]) = f.at.first().copied() else {
                continue;
            };
            if w < 26.0 * pen.point || h < 9.0 * pen.point {
                continue;
            }
            let own = then.mine == Some(f.node) || then.fresh.contains(&f.node);
            let ink = if own || !self.steps_back() { 1.0 } else { 0.55 };
            let rgb = if self.dark { 0xecedef } else { 0x1b1c1f };
            let how = Words::new(11.0 * pen.point, regular(), &color(rgb, ink)).centered();
            let at = crate::ui::rect(x + inside, y + (h - line) / 2.0, w - 2.0 * inside, line);
            how.draw_in(&f.name, at);
        }
    }

    /// Round the page's place in the past: a line that says so; in it, when the step's element doesn't show, where it is.
    fn draw_then(&self, then: &Then, size: NSSize) {
        // One point of the screen, in this view's measure.
        let pen = Pen {
            point: 1.0 / self.shown_at,
        };
        let point = pen.point;
        let (w, h) = (size.width, size.height);
        if then.past.is_none() {
            let soft = color(if self.dark { 0x9da1a8 } else { 0x62666d }, 1.0);
            let how = Words::new(13.0 * point, regular(), &soft).centered();
            let at = crate::ui::rect(0.0, h / 2.0 - 9.0 * point, w, 18.0 * point);
            how.draw_in(pw_i18n::STEP_NO_PICTURE(), at);
        }
        let tag = self.draw_tag(then, &pen, size);
        if let Some((place, name)) = then.past.as_ref().and_then(|p| p.away.as_ref()) {
            // (Clear of the tag, where both stand at one edge.)
            let clear = match tag {
                Some((at, height)) if at == *place => height,
                _ => 0.0,
            };
            self.draw_away(*place, name, &pen, size, clear);
        }
        let line = NSBezierPath::bezierPathWithRect(crate::ui::rect(
            point,
            point,
            w - 2.0 * point,
            h - 2.0 * point,
        ));
        pen.line(&line, &NSColor::controlAccentColor(), 2.0, &[]);
    }

    /// Which moment the page is shown at, on the line around it: at its top, or at its foot where something the user looks
    /// at would be under it. Returns that edge, and how much of it the tag takes.
    fn draw_tag(&self, then: &Then, pen: &Pen, size: NSSize) -> Option<(Place, f64)> {
        if self.tag.text.is_empty() {
            return None;
        }
        let point = pen.point;
        let white = NSColor::alternateSelectedControlTextColor();
        let words = Words::new(12.0 * point, semibold(), &white);
        let address = Words::new(12.0 * point, regular(), &white);
        let text = words.size(&self.tag.text);
        let gap = 8.0 * point;
        let more = self.tag.address.as_deref().map(|a| (a, address.size(a)));
        let (icon, inside) = (13.0 * point, 11.0 * point);
        let begins = inside + icon + 6.0 * point;
        let all = begins + text.width + more.map_or(0.0, |(_, a)| gap + a.width) + inside;
        // (A little more than the words measure: else their end is cut off.)
        let w = (all + 2.0 * point).min(size.width - 40.0 * point);
        let h = text.height + 8.0 * point;
        let x = (size.width - w) / 2.0;
        let hides = |[l, t, bw, bh]: [f64; 4]| {
            let whole = self.zoom * self.seen.k;
            let (l, t) = ((l - self.seen.x) * whole, (t - self.seen.y) * whole);
            // (Over an element may stand whose it is.)
            let over = 20.0 * point;
            l < x + w && l + bw * whole > x && t - over < h && t + bh * whole > 0.0
        };
        let looked_at = self
            .framed
            .iter()
            .filter(|f| Some(f.node) == self.hot || Some(f.node) == self.pinned)
            .filter_map(|f| f.at.first().copied());
        let mine = then.past.as_ref().and_then(|p| p.mine).map(|(at, _)| at);
        let place = match mine.into_iter().chain(looked_at).any(hides) {
            true => Place::Below,
            false => Place::Above,
        };
        #[cfg(feature = "test-hooks")]
        self.tag_drawn.set(Some(place));
        let up = place == Place::Above;
        let top = if up { 0.0 } else { size.height - h };
        let round = 8.0 * point;
        NSGraphicsContext::saveGraphicsState_class();
        NSBezierPath::bezierPathWithRect(crate::ui::rect(0.0, 0.0, size.width, size.height))
            .addClip();
        // Out of the edge it hangs from: only the corners on the page are round.
        let from = if up { top - round } else { top };
        crate::ui::fill_rounded(
            crate::ui::rect(x, from, w, h + round),
            round,
            &NSColor::controlAccentColor(),
        );
        NSGraphicsContext::restoreGraphicsState_class();
        thread_local! {
            static CLOCK: Option<Retained<NSImage>> = crate::ui::colored_symbol(
                "clock.arrow.circlepath",
                "",
                &[&NSColor::alternateSelectedControlTextColor()],
            );
        }
        let middle = |height: f64| top + (h - height) / 2.0;
        CLOCK.with(|clock| {
            if let Some(clock) = clock {
                let size = clock.size();
                let high = icon * size.height / size.width.max(1.0);
                let at = crate::ui::rect(x + inside, middle(high), icon, high);
                draw_image(clock, at);
            }
        });
        let ends = x + w - inside;
        let left = x + begins;
        let room = (ends - left).max(0.0).min(text.width + point);
        let at = crate::ui::rect(left, middle(text.height), room, text.height);
        words.cut_off().draw_in(&self.tag.text, at);
        if let Some((said, a)) = more {
            let left = left + text.width + gap;
            let at = crate::ui::rect(left, middle(a.height), (ends - left).max(0.0), a.height);
            address.cut_inside().draw_in(said, at);
        }
        Some((place, h))
    }

    /// The step's element is further up or down the page: said at that edge, `clear` of what stands there.
    fn draw_away(&self, place: Place, name: &str, pen: &Pen, size: NSSize, clear: f64) {
        let up = place == Place::Above;
        let text = match up {
            true => pw_i18n::STEP_EDGE_ABOVE(),
            false => pw_i18n::STEP_EDGE_BELOW(),
        };
        let name = crate::step_words::cut(name.trim(), 60);
        let text = pw_i18n::fill(text, &[("name", &name)]);
        let white = color(0xffffff, 1.0);
        let words = Words::new(12.0 * pen.point, semibold(), &white);
        let room = words.size(&text);
        let point = pen.point;
        let arrow = 13.0 * point;
        let (w, h) = (room.width + arrow + 25.0 * point, room.height + 9.0 * point);
        let edge = 9.0 * point;
        let chip = Frame {
            x: ((size.width - w) / 2.0).max(edge),
            y: match up {
                true => clear + edge,
                false => size.height - h - edge - clear,
            },
            w: w.min(size.width - 2.0 * edge),
            h,
            radius: 8.0 * point,
        };
        pen.line(&chip.path(), &self.halo(0.85), 3.0, &[]);
        color(self.purple(), 1.0).setFill();
        chip.path().fill();
        let at = crate::ui::rect(
            chip.x + 8.0 * point,
            chip.y + (h - arrow) / 2.0,
            arrow,
            arrow,
        );
        thread_local! {
            static ARROWS: [Option<Retained<NSImage>>; 2] = ["arrow.up", "arrow.down"]
                .map(|name| crate::ui::colored_symbol(name, "", &[&NSColor::whiteColor()]));
        }
        ARROWS.with(|a| {
            if let Some(arrow) = &a[usize::from(!up)] {
                draw_image(arrow, at);
            }
        });
        let left = at.origin.x + arrow + 6.0 * point;
        let right = chip.x + chip.w - 11.0 * point;
        let at = crate::ui::rect(left, chip.y + 4.0 * point, right - left, room.height);
        words.cut_off().draw_in(&text, at);
    }

    /// The colour of what is an agent's.
    fn purple(&self) -> u32 {
        if self.dark { 0xbf6bf7 } else { 0x9450c3 }
    }

    fn draw_one(&self, f: &Framed, pen: &Pen, dim: f64, hot: bool) {
        let rgb = kind_color(f.kind, self.dark);
        for b in &f.frames {
            let path = b.path();
            let (halo, line) = if hot { (5.0, 2.5) } else { (3.5, 1.5) };
            let late = !f.told && !hot;
            pen.line(
                &path,
                &self.halo(if late { 0.55 } else { 0.85 } * dim),
                halo,
                &[],
            );
            if hot {
                color(rgb, 0.2).setFill();
                path.fill();
            }
            if f.covered {
                pen.hatch(b, rgb, dim);
            }
            let ink = match (late, f.off) {
                (true, _) if self.dark => color(0xaab0b8, dim),
                (true, _) => color(0x7d838a, dim),
                (false, true) => color(rgb, 0.6 * dim),
                (false, false) => color(rgb, dim),
            };
            let dash: &[f64] = match (f.covered, late) {
                (true, _) => &[5.0, 3.0],
                (_, true) => &[2.5, 2.5],
                _ => &[],
            };
            pen.line(&path, &ink, line, dash);
            if f.off {
                pen.line(&b.strike(), &ink, line, &[]);
            }
        }
    }

    /// ⌥: everything an agent can't press goes dark, what it can stays lit.
    fn draw_dark(&self, pen: &Pen, page: NSRect) {
        let list = || self.framed.iter().filter(|f| f.kind != Kind::Group);
        color(0x0e1114, 0.8).setFill();
        NSBezierPath::fillRect(page);
        if let Some(context) = NSGraphicsContext::currentContext() {
            let was = context.compositingOperation();
            context.setCompositingOperation(NSCompositingOperation::Clear);
            NSColor::blackColor().setFill();
            for b in list().filter(|f| f.lit()).flat_map(|f| &f.frames) {
                b.path().fill();
            }
            context.setCompositingOperation(was);
        }
        for f in list() {
            for b in &f.frames {
                let path = b.path();
                if f.covered {
                    pen.hatch(b, 0xff9a45, 1.0);
                    pen.line(&path, &color(0xff9a45, 1.0), 1.5, &[5.0, 3.0]);
                } else if f.told {
                    pen.line(&path, &color(0xffffff, 0.9), 1.25, &[]);
                } else {
                    pen.line(&path, &color(0xffffff, 0.5), 1.1, &[2.5, 2.5]);
                }
                if f.off {
                    pen.line(&b.strike(), &color(0xffffff, 0.9), 1.25, &[]);
                }
            }
        }
    }

    /// What the agent touched last: a line around it, with the agent's name on it. It goes after a while.
    fn draw_touched(&self, pen: &Pen, page: NSRect) {
        let (ink, _) = self.touched_now();
        #[cfg(feature = "test-hooks")]
        self.touched_drawn.set(ink);
        if let (Some(touched), Some(at)) = (&self.touched, self.touched_at)
            && ink > 0.0
        {
            self.draw_box(pen, page, Some(touched.node), at, &touched.agent, ink);
        }
    }

    /// A line around an element (its box and its corners' radius), with an agent's name on it.
    fn draw_box(
        &self,
        pen: &Pen,
        page: NSRect,
        node: Option<u32>,
        ([x, y, w, h], radius): ([f64; 4], f64),
        agent: &str,
        ink: f64,
    ) {
        // Around its own frame, if it has one.
        let own = self.framed.iter().find(|f| Some(f.node) == node);
        let b = own
            .and_then(|f| f.frames.first().copied())
            .unwrap_or(Frame { x, y, w, h, radius });
        let purple = self.purple();
        let grown = Frame {
            x: b.x - 1.5,
            y: b.y - 1.5,
            w: b.w + 3.0,
            h: b.h + 3.0,
            radius: b.radius + 1.0,
        };
        pen.line(&grown.path(), &self.halo(0.85 * ink), 5.0, &[]);
        pen.line(&grown.path(), &color(purple, ink), 3.0, &[]);
        let words = Words::new(10.5 * pen.point, semibold(), &color(0xffffff, ink));
        let size = words.size(agent);
        let (w, h) = (size.width + 10.0 * pen.point, size.height + 3.0 * pen.point);
        let left = page.origin.x;
        let x = (grown.x + grown.w - w).clamp(left, left + (page.size.width - w).max(0.0));
        let above = grown.y - h - 1.5 * pen.point;
        let y = if above < page.origin.y {
            grown.y + grown.h + 1.5 * pen.point
        } else {
            above
        };
        crate::ui::fill_rounded(
            crate::ui::rect(x, y, w, h),
            4.0 * pen.point,
            &color(purple, ink),
        );
        words.draw_at(agent, x + 5.0 * pen.point, y + 1.5 * pen.point);
    }

    /// A small hand on an element whose press waits for the user's yes.
    fn draw_hand(&self, f: &Framed, pen: &Pen, top: f64) {
        let Some(b) = f.frames.first() else { return };
        let side = 17.0 * pen.point;
        let at = crate::ui::rect(
            b.x + b.w - side * 0.55,
            (b.y - side * 0.62).max(top),
            side,
            side,
        );
        let ring = NSBezierPath::bezierPathWithOvalInRect(at);
        pen.line(&ring, &self.halo(0.9), 3.0, &[]);
        color(0xc25400, 1.0).setFill();
        ring.fill();
        thread_local! {
            static HAND: Option<Retained<NSImage>> =
                crate::ui::colored_symbol("hand.raised.fill", "", &[&NSColor::whiteColor()]);
        }
        HAND.with(|hand| {
            if let Some(hand) = hand {
                let size = hand.size();
                let h = side * 0.62;
                let w = h * size.width / size.height.max(1.0);
                let (left, top) = (
                    at.origin.x + (side - w) / 2.0,
                    at.origin.y + (side - h) / 2.0,
                );
                draw_image(hand, crate::ui::rect(left, top, w, h));
            }
        });
    }
}

/// The panel's ground (`panel.css`: `--ground`).
pub fn ground(dark: bool) -> Retained<NSColor> {
    color(if dark { 0x1d1f22 } else { 0xf3f4f6 }, 1.0)
}

/// What the page is laid on where there is no picture of it: the panel's paper (`panel.css`: `--sheet`).
pub fn sheet(dark: bool) -> Retained<NSColor> {
    color(if dark { 0x27292d } else { 0xffffff }, 1.0)
}

/// Draws an image whole, the right way up also in a view whose origin is at its top.
pub fn draw_image(image: &NSImage, at: NSRect) {
    unsafe {
        image.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
            at,
            NSRect::ZERO,
            NSCompositingOperation::SourceOver,
            1.0,
            true,
            None,
        )
    };
}

fn semibold() -> NSFontWeight {
    unsafe { objc2_app_kit::NSFontWeightSemibold }
}

fn regular() -> NSFontWeight {
    unsafe { objc2_app_kit::NSFontWeightRegular }
}

/// How words are drawn: their size, weight and colour.
struct Words {
    font: Retained<NSFont>,
    color: Retained<NSColor>,
    lines: Option<Retained<objc2_app_kit::NSMutableParagraphStyle>>,
}

impl Words {
    fn new(size: f64, weight: NSFontWeight, color: &NSColor) -> Self {
        Self {
            font: NSFont::systemFontOfSize_weight(size, weight),
            color: color.retain(),
            lines: None,
        }
    }

    /// One line, cut off where its room ends.
    fn cut_off(mut self) -> Self {
        let lines = objc2_app_kit::NSMutableParagraphStyle::new();
        lines.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
        self.lines = Some(lines);
        self
    }

    /// One line; where its room ends, its middle is left out: what is different about an address is often its end.
    fn cut_inside(self) -> Self {
        let words = self.cut_off();
        if let Some(lines) = &words.lines {
            lines.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingMiddle);
        }
        words
    }

    fn centered(self) -> Self {
        let words = self.cut_off();
        if let Some(lines) = &words.lines {
            lines.setAlignment(objc2_app_kit::NSTextAlignment::Center);
        }
        words
    }

    fn how(&self) -> Retained<NSDictionary<NSString, AnyObject>> {
        let mut keys = unsafe {
            vec![
                objc2_app_kit::NSFontAttributeName,
                objc2_app_kit::NSForegroundColorAttributeName,
            ]
        };
        let mut values: Vec<&AnyObject> = vec![&self.font, &self.color];
        if let Some(lines) = &self.lines {
            keys.push(unsafe { objc2_app_kit::NSParagraphStyleAttributeName });
            values.push(lines);
        }
        NSDictionary::from_slices(&keys, &values)
    }

    fn size(&self, text: &str) -> NSSize {
        unsafe { NSString::from_str(text).sizeWithAttributes(Some(&self.how())) }
    }

    fn draw_at(&self, text: &str, x: f64, y: f64) {
        let text = NSString::from_str(text);
        unsafe { text.drawAtPoint_withAttributes(NSPoint::new(x, y), Some(&self.how())) };
    }

    fn draw_in(&self, text: &str, at: NSRect) {
        let text = NSString::from_str(text);
        unsafe { text.drawInRect_withAttributes(at, Some(&self.how())) };
    }
}

/// Whether a page's ground is dark: what its frames are drawn in goes by it.
pub fn is_dark_ground(c: &NSColor) -> bool {
    let Some(c) = c.colorUsingColorSpace(&objc2_app_kit::NSColorSpace::sRGBColorSpace()) else {
        return false;
    };
    let light =
        0.2126 * c.redComponent() + 0.7152 * c.greenComponent() + 0.0722 * c.blueComponent();
    light * c.alphaComponent() + (1.0 - c.alphaComponent()) < 0.4
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beside_the_steps_only_their_own_have_frames() {
        let framed = |node, kind| Framed {
            node,
            name: String::new(),
            kind,
            told: true,
            covered: false,
            off: false,
            asks: false,
            at: Vec::new(),
            frames: Vec::new(),
        };
        let kinds = [Kind::Link, Kind::Button, Kind::Group, Kind::Field];
        let framed: Vec<Framed> = (1..).zip(kinds).map(|(n, k)| framed(n, k)).collect();
        let mut scene = Scene {
            framed,
            ..Default::default()
        };
        let drawn = |scene: &Scene| -> Vec<u32> {
            let has = scene.framed.iter().filter(|f| scene.has_frame(f));
            has.map(|f| f.node).collect()
        };
        assert_eq!(drawn(&scene), [1, 2, 4]);
        scene.quiet = true;
        assert_eq!(drawn(&scene), [0u32; 0]);
        let past = |picture: Option<Vec<u8>>| Past {
            picture: picture.map(std::sync::Arc::new),
            stand: crate::control::steps::Stand {
                size: [100.0, 100.0],
                scroll: [0.0, 0.0],
                seen: [0.0, 0.0, 1.0],
            },
            dark: false,
            mine: None,
            away: None,
            agent: String::new(),
        };
        let then = |picture| Then {
            past: Some(past(picture)),
            mine: Some(2),
            fresh: vec![4],
        };
        scene.then = Some(then(Some(vec![1])));
        assert_eq!(drawn(&scene), [2, 4]);
        // No picture of the page: they are all there is of it.
        scene.then = Some(then(None));
        assert_eq!(drawn(&scene), [1, 2, 4]);
    }

    #[test]
    fn the_box_around_a_touch_stays_then_fades() {
        let at = |ms: u64, fades: bool| touched_box(Duration::from_millis(ms), fades);
        assert_eq!(at(0, true), (1.0, Some(TOUCHED_STAYS)));
        // Drawn again when it begins to go, not before.
        assert_eq!(at(9_000, true), (1.0, Some(Duration::from_secs(1))));
        let inks: Vec<f64> = (10_000..=10_600)
            .step_by(100)
            .map(|ms| at(ms, true).0)
            .collect();
        assert_eq!((inks[0], inks[6]), (1.0, 0.0));
        assert!(inks.is_sorted_by(|a, b| a > b), "{inks:?}");
        assert_eq!(at(10_300, true).1, Some(FADE_STEP));
        assert_eq!(at(10_600, true).1, None);
        // Where nothing may move, it is gone at once.
        assert_eq!(at(9_999, false).0, 1.0);
        assert_eq!(at(10_000, false), (0.0, None));
    }
}
