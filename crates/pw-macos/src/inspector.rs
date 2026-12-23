//! The Agent Inspector: the page beside what an agent is given of it (`control::look`).
//!
//! It opens in a window's page area and follows the tab in front (`window::inspecting` is the window's side). The page
//! keeps the size it was laid out at and is drawn smaller at the area's top left, so nothing on it moves and it can't
//! tell; the elements of the list are framed over it (`Scene`), and the list itself is a page of the browser's own
//! behind and beside it (`Panel`). Nothing is put into the site's page, and nothing shown here leaves the browser.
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
    NSBezierPath, NSColor, NSCompositingOperation, NSFont, NSGraphicsContext, NSStringDrawing as _,
    NSView,
};
use objc2_foundation::{
    NSAffineTransform, NSData, NSDictionary, NSHTTPURLResponse, NSObject, NSObjectProtocol,
    NSPoint, NSString, NSURL,
};
use objc2_web_kit::{
    WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKScriptMessage,
    WKScriptMessageHandler, WKURLSchemeHandler, WKURLSchemeTask, WKUserContentController,
    WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};
use pw_protocol::types::PageId;

use crate::control::look::{Element, Kind, Touched};

const SCHEME: &str = "purowser-inspector";
const HOME: &str = "purowser-inspector://panel/";
const CHANNEL: &str = "pwInspectorPanel";
/// The list's width beside the page.
pub const WIDTH: f64 = 380.0;

/// What the panel's page may load: its own script and style, nothing else.
const CONTENT_POLICY: &str = "default-src 'none'; script-src purowser-inspector:; style-src purowser-inspector:; \
     base-uri 'none'; form-action 'none'";

/// An agent looked at `page` or acted on it: an inspector open on it is told. Any thread.
pub fn agent_was_there(page: &PageId) {
    // Nobody inspects anything, nearly always.
    if OPEN.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return;
    }
    let page = page.clone();
    dispatch2::DispatchQueue::main()
        .exec_async(move || crate::window::inspecting::agent_was_there(&page));
}

/// How many inspectors are open.
static OPEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// ── The panel ───────────────────────────────────────────────────────────────────────────────────────────────────

/// What the panel's page asks of the window.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Its page is built (also after its process ended and it was loaded again): it is told everything.
    Ready,
    Close,
    /// `true`: the page as it is now; `false`: the last answer an agent got.
    Live(bool),
    /// One of the answers an agent got.
    Answer(u64),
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
            "mode" => Event::Live(v["live"].as_bool()?),
            "answer" => Event::Answer(v["id"].as_u64()?),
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
            let text: Retained<NSString> = unsafe { msg_send![&*body, description] };
            let event = serde_json::from_str(&text.to_string())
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
                let text = unsafe { res.as_ref() }.map(|r| {
                    let d: Retained<NSString> = unsafe { msg_send![r, description] };
                    d.to_string()
                });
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
        ("elements", l::INSPECTOR_ELEMENTS()),
        ("text", l::INSPECTOR_TEXT()),
        ("pick", l::INSPECTOR_PICK()),
        ("close", l::INSPECTOR_CLOSE()),
        ("source", l::INSPECTOR_SOURCE()),
        ("last_answer", l::INSPECTOR_LAST_ANSWER()),
        ("live", l::INSPECTOR_LIVE()),
        ("answer_before", l::INSPECTOR_ANSWER_BEFORE()),
        ("answer_after", l::INSPECTOR_ANSWER_AFTER()),
        ("answer_of", l::INSPECTOR_ANSWER_OF()),
        ("size", l::INSPECTOR_SIZE()),
        ("would_see", l::INSPECTOR_WOULD_SEE()),
        ("would_see_one", l::INSPECTOR_WOULD_SEE_ONE()),
        ("would_see_some", l::INSPECTOR_WOULD_SEE_SOME()),
        ("agent_sees", l::INSPECTOR_AGENT_SEES()),
        ("agent_sees_one", l::INSPECTOR_AGENT_SEES_ONE()),
        ("agent_some", l::INSPECTOR_AGENT_SEES_SOME()),
        ("with_covered", l::INSPECTOR_WITH_COVERED()),
        ("given_when", l::INSPECTOR_GIVEN_WHEN()),
        ("given_view", l::INSPECTOR_GIVEN_VIEW()),
        ("given_view_one", l::INSPECTOR_GIVEN_VIEW_ONE()),
        ("given_found", l::INSPECTOR_GIVEN_FOUND()),
        ("given_found_one", l::INSPECTOR_GIVEN_FOUND_ONE()),
        ("given_changes", l::INSPECTOR_GIVEN_CHANGES()),
        ("given_changes_one", l::INSPECTOR_GIVEN_CHANGES_ONE()),
        ("given_appeared", l::INSPECTOR_GIVEN_APPEARED()),
        (
            "given_appeared_one",
            l::INSPECTOR_GIVEN_APPEARED_ONE(),
        ),
        ("given_reading", l::INSPECTOR_GIVEN_READING()),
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
        ("gone", l::INSPECTOR_GONE()),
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
        ("hint_xray", l::INSPECTOR_HINT_XRAY()),
        ("missed_agent", l::INSPECTOR_MISSED_AGENT()),
        ("missed_picking", l::INSPECTOR_MISSED_PICKING()),
        ("take_over", l::AGENT_BAR_TAKE_OVER()),
        ("use_page", l::INSPECTOR_USE_PAGE()),
        ("why_private", l::INSPECTOR_WHY_PRIVATE()),
        ("why_internal_page", l::INSPECTOR_WHY_INTERNAL_PAGE()),
        ("why_internal_page_more", l::INSPECTOR_WHY_INTERNAL_PAGE_MORE()),
        ("why_site_blocked", l::INSPECTOR_WHY_SITE_BLOCKED()),
        ("why_dialog", l::INSPECTOR_WHY_DIALOG()),
        ("why_no_page", l::INSPECTOR_WHY_NO_PAGE()),
    ];
    let words: serde_json::Map<String, serde_json::Value> = words
        .iter()
        .map(|(k, v)| (k.to_string(), serde_json::json!(v)))
        .collect();
    serde_json::json!({ "lang": l::language(), "words": words })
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
        if self.moving || self.scale() <= 0.0 {
            return;
        }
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
        self.draw_touched(&pen, page);
        let hot = |n: Option<u32>| self.framed.iter().find(|f| Some(f.node) == n);
        if let Some(f) = hot(self.pinned) {
            self.draw_one(f, &pen, 1.0, true);
        }
        if let Some(f) = hot(self.hot).filter(|f| Some(f.node) != self.pinned) {
            self.draw_one(f, &pen, 1.0, true);
        }
        for f in self.framed.iter().filter(|f| f.asks && !self.xray) {
            self.draw_hand(f, &pen, page.origin.y);
        }
        NSGraphicsContext::restoreGraphicsState_class();
    }

    fn halo(&self, alpha: f64) -> Retained<NSColor> {
        match self.dark {
            true => color(0x0e1114, alpha),
            false => color(0xffffff, alpha),
        }
    }

    fn draw_frames(&self, pen: &Pen) {
        // While the user points at one, the others step back.
        let dim = if self.hot.is_some() || self.pinned.is_some() {
            0.42
        } else {
            1.0
        };
        for f in self.framed.iter().filter(|f| f.kind != Kind::Group) {
            self.draw_one(f, pen, dim, false);
        }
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
    fn draw_dark(&self, pen: &Pen, page: objc2_foundation::NSRect) {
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
    fn draw_touched(&self, pen: &Pen, page: objc2_foundation::NSRect) {
        let (ink, _) = self.touched_now();
        #[cfg(feature = "test-hooks")]
        self.touched_drawn.set(ink);
        let (Some(touched), Some(([x, y, w, h], radius))) = (&self.touched, self.touched_at) else {
            return;
        };
        if ink <= 0.0 {
            return;
        }
        // Around its own frame, if it has one.
        let own = self.framed.iter().find(|f| f.node == touched.node);
        let b = own
            .and_then(|f| f.frames.first().copied())
            .unwrap_or(Frame { x, y, w, h, radius });
        let purple = if self.dark { 0xbf6bf7 } else { 0x9450c3 };
        let grown = Frame {
            x: b.x - 1.5,
            y: b.y - 1.5,
            w: b.w + 3.0,
            h: b.h + 3.0,
            radius: b.radius + 1.0,
        };
        pen.line(&grown.path(), &self.halo(0.85 * ink), 5.0, &[]);
        pen.line(&grown.path(), &color(purple, ink), 3.0, &[]);
        let font = NSFont::systemFontOfSize_weight(10.5 * pen.point, unsafe {
            objc2_app_kit::NSFontWeightSemibold
        });
        let white = color(0xffffff, ink);
        let keys = unsafe {
            [
                objc2_app_kit::NSFontAttributeName,
                objc2_app_kit::NSForegroundColorAttributeName,
            ]
        };
        let values: [&AnyObject; 2] = [&font, &white];
        let how = NSDictionary::from_slices(&keys, &values);
        let name = NSString::from_str(&touched.agent);
        let size = unsafe { name.sizeWithAttributes(Some(&how)) };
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
        unsafe {
            name.drawAtPoint_withAttributes(
                NSPoint::new(x + 5.0 * pen.point, y + 1.5 * pen.point),
                Some(&how),
            )
        };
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
            static HAND: Option<Retained<objc2_app_kit::NSImage>> =
                crate::ui::colored_symbol("hand.raised.fill", "", &[&NSColor::whiteColor()]);
        }
        HAND.with(|hand| {
            if let Some(hand) = hand {
                let size = hand.size();
                let h = side * 0.62;
                let w = h * size.width / size.height.max(1.0);
                unsafe {
                    hand.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                        crate::ui::rect(
                            at.origin.x + (side - w) / 2.0,
                            at.origin.y + (side - h) / 2.0,
                            w,
                            h,
                        ),
                        objc2_foundation::NSRect::ZERO,
                        NSCompositingOperation::SourceOver,
                        1.0,
                        true,
                        None,
                    )
                };
            }
        });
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
