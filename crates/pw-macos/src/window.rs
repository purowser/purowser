//! Browser window: tab model, one `Page` per live tab, chrome (tab strip, toolbar, address bar), content area and
//! its overlays (new tab, load error, crash).
//!
//! Reentrancy rule: WebKit/KVO callbacks never borrow window state synchronously. Page events are deferred to the
//! next run loop turn; user actions borrow with `try_borrow_mut` and defer if the state is busy.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
};
use objc2_app_kit::NSAppearanceCustomization;
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSColor, NSFont, NSTextAlignment,
    NSTextField, NSToolbar, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
    NSVisualEffectState, NSVisualEffectView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
    NSWindowTitleVisibility, NSWindowToolbarStyle,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSRunLoop, NSSize, NSString};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};
use pw_core::input;
use pw_core::settings::TabLayout;
use pw_core::tabs::{Owner, Placement, TabId, TabList};

use crate::address::{AddressBar, AddressEvent};
use crate::page::{Page, PageConfig, PageEvent};
use crate::requests::{self, DialogKind, DialogRequest, FileRequest};
use crate::tabstrip::{TabAction, TabStrip, TabVisual};
use crate::ui::{self, Mouse, PwView, Target, colors, metrics};

#[path = "window_inspector.rs"]
pub mod inspecting;

/// Whether an event of the pointer coming into or leaving an area (entered, exited, cursor update) is told to `view` or
/// to a view in it. By the area itself: WebKit's have an owner that is no view (macOS 26).
fn tracked_by(view: &NSView, event: &objc2_app_kit::NSEvent) -> bool {
    fn has(view: &NSView, area: &objc2_app_kit::NSTrackingArea) -> bool {
        view.trackingAreas().iter().any(|a| std::ptr::eq(&*a, area))
            || view.subviews().iter().any(|v| has(&v, area))
    }
    event.trackingArea().is_some_and(|area| has(view, &area))
}

/// Runs `f` on a later run loop turn (no teardown or reentrant work inside callbacks).
pub fn defer(f: impl FnOnce() + 'static) {
    let f = Cell::new(Some(f));
    let block = RcBlock::new(move || {
        if let Some(f) = f.take() {
            f();
        }
    });
    unsafe { NSRunLoop::mainRunLoop().performBlock(&block) };
}

thread_local! {
    /// Pages waiting to be let go of (`release_later`), and whether the releasing is under way.
    static RELEASES: RefCell<VecDeque<Rc<Page>>> = const { RefCell::new(VecDeque::new()) };
    static RELEASING: Cell<bool> = const { Cell::new(false) };
}

/// Between two pages' releases: the run loop gets to its other work.
const RELEASE_GAP: f64 = 0.01;

/// Lets go of a page (its web view, and with it its process) on a later run loop turn, one page a turn. A web
/// view's release asks the system about its process and waits for the answer; released together in one turn
/// (twenty tabs put to sleep under memory pressure), the waits added up to a stall of the main thread.
pub fn release_later(page: Rc<Page>) {
    RELEASES.with(|q| q.borrow_mut().push_back(page));
    if !RELEASING.replace(true) {
        defer(release_next);
    }
}

fn release_next() {
    if let Some(page) = RELEASES.with(|q| q.borrow_mut().pop_front()) {
        crate::metrics::WATCHDOG.note_release();
        drop(page);
    }
    if RELEASES.with(|q| q.borrow().is_empty()) {
        RELEASING.set(false);
    } else {
        // In every mode of the run loop: a window being dragged or a menu held open doesn't keep closed pages'
        // processes alive.
        let next = Cell::new(Some(release_next as fn()));
        let block = RcBlock::new(move |_t: std::ptr::NonNull<objc2_foundation::NSTimer>| {
            if let Some(f) = next.take() {
                f();
            }
        });
        unsafe {
            let timer = objc2_foundation::NSTimer::timerWithTimeInterval_repeats_block(
                RELEASE_GAP,
                false,
                &block,
            );
            NSRunLoop::mainRunLoop()
                .addTimer_forMode(&timer, objc2_foundation::NSRunLoopCommonModes);
        }
    }
}

/// Runs `f` once, `secs` seconds from now, on the main run loop.
pub fn after(secs: f64, f: impl FnOnce() + 'static) {
    let f = Cell::new(Some(f));
    let block = RcBlock::new(move |_t: std::ptr::NonNull<objc2_foundation::NSTimer>| {
        if let Some(f) = f.take() {
            f();
        }
    });
    unsafe {
        objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(secs, false, &block)
    };
}

thread_local! {
    static NEXT_WINDOW_ID: Cell<usize> = const { Cell::new(1) };
    /// App-wide monotonic page event counter (test hooks wait for "an event after seq N").
    static EVENT_SEQ: Cell<u64> = const { Cell::new(0) };
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks (and the engine host)
pub fn last_event_seq() -> u64 {
    EVENT_SEQ.with(|s| s.get())
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks (and the engine host)
/// A page event kept for test hooks and diagnostics.
#[derive(Debug, Clone)]
pub struct EventRecord {
    pub seq: u64,
    pub kind: &'static str,
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks (and the engine host)
/// Read-only view of a tab for test hooks and diagnostics.
#[derive(Debug, Clone)]
pub struct TabSnapshot {
    pub id: u64,
    pub active: bool,
    pub owner: String,
    pub url: String,
    pub title: String,
    pub loading: bool,
    pub overlay: &'static str,
    /// The game shows in place of a page the tab could not reach (no connection).
    pub game: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub live: bool,
    pub suspended: bool,
    /// Dialogs / file choosers waiting for this tab to be selected.
    pub pending: usize,
    pub muted: bool,
    pub pinned: bool,
    pub events: Vec<EventRecord>,
}

const EVENT_HISTORY: usize = 64;

/// Crash-loop protection window for automatic reloads.
const CRASH_RETRY: std::time::Duration = std::time::Duration::from_secs(30);
/// How soon after a document comes its first icon change can still be the site's icon (a dark-mode swap runs as the
/// page starts); later ones are the moment's (a badge) and stay on the tab.
const SITE_ICON_SWAP: std::time::Duration = std::time::Duration::from_secs(10);

/// What the content area shows for a tab besides (or instead of) its page.
#[derive(Debug, Clone, PartialEq)]
enum Overlay {
    None,
    NewTab,
    /// A page didn't open. The one before it, if there was one, is still there under this screen.
    Error {
        message: String,
        /// The address that didn't open: the one the window shows meanwhile, and the one tried again.
        url: Option<String>,
    },
    Crashed,
    /// The memory guard stopped the page.
    MemoryLimit,
}

struct TabEntry {
    page: Option<Rc<Page>>,
    /// Opened to be read for its text only (`page.open` `light`): no images, fonts or media.
    light: bool,
    overlay: Overlay,
    loading: bool,
    progress: f64,
    events: Vec<EventRecord>,
    /// The icon the page set for itself after it loaded: its key in the favicon cache, shown instead of the
    /// site's until the tab goes to another document.
    own_icon: Option<String>,
    /// The address that icon came from (the page's last icon link).
    own_icon_href: Option<String>,
    /// When the current document came (committed), and whether it has changed its icon since: its first change, soon
    /// after it came, is the site's icon for the look it chose (a dark one in dark mode), not a passing badge.
    committed_at: Option<Instant>,
    icon_changed: bool,
    /// The footprint the memory guard last saw (bytes), and whether this document was warned about nearing the limit
    ///.
    memory_seen: u64,
    memory_warned: bool,
    /// A ping sent to the page that hasn't come back, by its number, and when the last one went.
    ping: Option<u64>,
    last_ping: Option<Instant>,
    /// The page's process is being ended on purpose (Restart Page, or an agent's `page.reload` of a stuck page):
    /// no crash overlay. `Some(true)`: the window loads it again; `Some(false)`: the caller does.
    restarting: Option<bool>,
    /// Dialogs and file choosers waiting for this tab to be selected (a background tab never takes over the window).
    pending: VecDeque<Pending>,
    /// Set while suspended: the page's history + scroll and its URL as a fallback.
    suspended: Option<Suspended>,
    /// What it woke from, until its page commits: if the page doesn't come back, it sleeps again as it was.
    woke_from: Option<Suspended>,
    /// When the tab was last the active tab (orders the user's tabs under memory pressure).
    last_selected: Instant,
    /// An agent's tab: its agent's last call on it (the sleep timer counts from here).
    last_call: Instant,
    /// An agent's tab: how long it may go without a call before it sleeps; `None` never on a timer.
    sleep_after: Option<std::time::Duration>,
    /// Last automatic reload after a crash (crash-loop protection: at most one per `CRASH_RETRY`).
    last_auto_retry: Option<Instant>,
    /// Last known media playback state (refreshed before each idle check); playing tabs are never suspended.
    media_playing: bool,
    /// The user's form input is on the page (fields changed from the page's own values; refreshed with the media
    /// state): the user's tab never sleeps then.
    typed: bool,
    /// The username a sign-in's first step sent (site, username, when), for its password step.
    sign_in_username: Option<(String, String, Instant)>,
    /// A video or sound stopped part-way (refreshed with the media state): sleeping would lose its position.
    media_progress: bool,
    /// Muted from the tab menu; re-applied when the page is recreated (restore after suspension).
    muted: bool,
    /// Agent tab only: the user took over; the agent's actions pause until they give it back.
    taken_over: bool,
    /// Agent tab only, while locked: the drag types its web view took before the lock (key: that web view),
    /// put back when the user takes over. Drags never pass `sendEvent:`.
    drop_types: Option<(usize, Retained<objc2_foundation::NSArray<NSString>>)>,
    /// Agent tab only: the agent's last action, for the agent bar.
    last_action: Option<String>,
    /// Paw's tab only: its answer has ended and it hasn't called on the tab since. The bar says so, without Stop
    /// (nothing runs, and Stop would close the tab with what Paw did there).
    paw_done: bool,
    /// The user's tab only: an agent may work in it until then (`page.access_request`).
    grant: Option<Grant>,
    /// What the user did while recording, kept after recording stops for the export.
    recording: Option<Recording>,
    /// The memory guard killed this tab's process; don't reload automatically.
    killed_for_memory: bool,
    /// Since when its page hasn't answered being asked (`ping`), if it hasn't.
    stuck_since: Option<Instant>,
}

impl TabEntry {
    /// The address of the page that didn't open, while the screen that says so covers the tab.
    fn failed_address(&self) -> Option<&str> {
        match &self.overlay {
            Overlay::Error { url, .. } => url.as_deref(),
            _ => None,
        }
    }

    /// That screen covers a page that is still there: the one Back goes to.
    fn covers_a_page(&self) -> bool {
        matches!(self.overlay, Overlay::Error { .. })
            && self.page.as_ref().is_some_and(|p| p.url().is_some())
    }
}

struct Suspended {
    state: Option<Vec<u8>>,
    url: String,
}

/// A request that needs the window's attention.
#[derive(Clone)]
enum Pending {
    Dialog(Rc<DialogRequest>),
    Files(Rc<FileRequest>),
}

impl TabEntry {
    fn new(page: Option<Rc<Page>>, overlay: Overlay, loading: bool) -> Self {
        Self {
            page,
            light: false,
            overlay,
            loading,
            progress: 0.0,
            events: Vec::new(),
            own_icon: None,
            own_icon_href: None,
            committed_at: None,
            icon_changed: false,
            memory_seen: 0,
            memory_warned: false,
            ping: None,
            last_ping: None,
            restarting: None,
            pending: VecDeque::new(),
            suspended: None,
            woke_from: None,
            last_selected: Instant::now(),
            last_call: Instant::now(),
            sleep_after: Some(std::time::Duration::from_secs(
                pw_core::suspend::DEFAULT_SLEEP_AFTER_SECS,
            )),
            last_auto_retry: None,
            media_playing: false,
            typed: false,
            sign_in_username: None,
            media_progress: false,
            muted: false,
            killed_for_memory: false,
            stuck_since: None,
            taken_over: false,
            drop_types: None,
            last_action: None,
            paw_done: false,
            grant: None,
            recording: None,
        }
    }

    fn record(&mut self, kind: &'static str) {
        let seq = EVENT_SEQ.with(|s| {
            s.set(s.get() + 1);
            s.get()
        });
        self.events.push(EventRecord { seq, kind });
        if self.events.len() > EVENT_HISTORY {
            self.events.remove(0);
        }
    }
}

pub type Shared = Rc<RefCell<BrowserWindow>>;

pub struct BrowserWindow {
    id: usize,
    mtm: MainThreadMarker,
    me: Weak<RefCell<BrowserWindow>>,
    config: PageConfig,
    window: Retained<NSWindow>,
    model: TabList,
    tabs: HashMap<TabId, TabEntry>,
    strip: Rc<TabStrip>,
    /// The downloads button's ring and colors, made with the first download.
    download_badge: Option<crate::download_badge::Badge>,
    /// Whether the notes button shows the "this site has notes" color (set only when it changes).
    notes_tinted: Cell<Option<bool>>,
    /// The theme's tint under the chrome, while one is chosen.
    tint_view: Option<Retained<PwView>>,
    /// The frame's own color under the chrome, while the frame isn't translucent.
    backdrop_view: Option<Retained<PwView>>,
    /// Find in page: the bar (built when first opened), what it searches for, and the tab it searched.
    find_bar: Option<crate::find_bar::FindBar>,
    find_query: String,
    find_tab: Option<TabId>,
    /// Behind the toolbar when it sits in the title band (side tabs): drags the window, a double click zooms it.
    band: Retained<PwView>,
    /// The sheet behind the toolbar and the page with tabs on top: the surface the active tab runs into.
    sheet: Retained<PwView>,
    /// Side tabs (the View menu's tab layout), else tabs on top.
    side: Option<TabSide>,
    /// The side tabs' column is collapsed to icons.
    rail: bool,
    address: AddressBar,
    back: Retained<NSButton>,
    forward: Retained<NSButton>,
    reload: Retained<NSButton>,
    content: Retained<PwView>,
    progress: Retained<PwView>,
    progress_value: Rc<Cell<f64>>,
    overlay_view: Retained<PwView>,
    /// The address of the link under the pointer, at the page area's bottom left.
    link_strip: LinkStrip,
    overlay_title: Retained<NSTextField>,
    overlay_message: Retained<NSTextField>,
    /// The private window's mark on its new tab.
    private_art: Retained<PwView>,
    overlay_button: Retained<NSButton>,
    star: Retained<NSButton>,
    notes_button: Retained<NSButton>,
    notes_panel: Option<crate::notes_panel::NotesPanel>,
    /// Opens the built-in assistant; hidden while the assistant is off (`app::assistant_enabled`).
    assistant_button: Retained<NSButton>,
    /// A private window's mark in the toolbar.
    private_badge: Retained<NSButton>,
    /// The assistant's panel beside the page area, while it is open: its page exists only for that long.
    assistant: Option<crate::assistant::AssistantPanel>,
    /// The Agent Inspector, while it is open: the page beside what an agent is given of it.
    inspector: Option<inspecting::Inspector>,
    /// Tabs the user let the assistant read for now (the tab, on the site it showed then), while the panel is open.
    /// Per tab: the site the user let the assistant read for now, and whether they said so on a sensitive page (a
    /// yes given on an ordinary page doesn't cover a sensitive one of the same site).
    assistant_allowed: HashMap<TabId, (String, bool)>,
    /// The model's requests to read a page that wait for the user's answer: the request and its tab.
    /// Questions about reading that wait for the user: the request, its tab, what was wanted, and the site and
    /// kind of page (sensitive or not) the question was asked about. An answer counts for that site only.
    assistant_waiting: Vec<(u64, TabId, crate::assistant::Want, String, bool)>,
    /// The tab the assistant's sign-in with its model provider runs in, while one does.
    assistant_sign_in: Option<TabId>,
    /// How far the assistant may go (the panel's choice; Ask when it opens).
    /// The open conversation lets the assistant act without asking first (YOLO), even for what can't be taken
    /// back. Off when a panel opens: a conversation turns it on for itself.
    assistant_yolo: bool,
    assistant_mode: crate::assistant::Mode,
    /// The browser's questions to the user that wait in the panel (withdrawn when it closes).
    assistant_asks: Vec<u64>,
    downloads: Retained<NSButton>,
    /// The menu at the toolbar's end: the commands people look for there.
    menu_button: Retained<NSButton>,
    /// The toolbar buttons with the plate behind each.
    plates: Vec<(Retained<NSButton>, Retained<PwView>)>,
    bookmarks_bar: Retained<PwView>,
    /// The bookmarks bar's buttons, rebuilt when the list changes.
    bar_buttons: Vec<BarButton>,
    /// At the bar's end, while there are other bookmarks: their menu.
    other_bookmarks: BarButton,
    /// The bookmarks the bar has buttons for: the list's first `BAR_MOST`.
    shown_bookmarks: Option<Vec<pw_core::bookmarks::Bookmark>>,
    /// `AppState::bookmarks_changes` when the bar was last brought up to date.
    shown_changes: Option<u64>,
    /// `favicon::generation()` when the bookmark views were built: they rebuild when icons arrive.
    shown_icons: u64,
    /// The new tab page, built the first time this window shows it (`newtab`).
    newtab: Option<crate::newtab::NewTabPage>,
    shown_page: Option<TabId>,
    /// A press on a locked agent's page was dropped: its drags and release go too.
    dropped_press: bool,
    /// The locked page's hint shows in the agent bar until then.
    hint_until: Option<Instant>,
    /// Spike the locked agent's tab shown through the agent stage over the page area (its view stays there).
    glass_tab: Option<TabId>,
    /// The content area's border, drawn in the stage over the page shown through it.
    glass_border: std::cell::OnceCell<Retained<PwView>>,
    /// Invisible window that hosts agent tabs while the user isn't looking at them.
    /// Agents' parked pages, each in a stage of its own (`park`), by tab.
    agent_stages: RefCell<std::collections::HashMap<TabId, Retained<NSWindow>>>,
    /// The window those pages are told they are in, where WebKit asks about the front window (`StageFront`).
    stage_front: std::cell::OnceCell<Retained<NSWindow>>,
    /// The tab whose sheet (dialog / open panel) is on screen; one sheet at a time.
    sheet_for: Option<TabId>,
    /// Set to put the on-screen request back in its tab's queue instead of answering it (tab switched away).
    sheet_requeue: Option<Rc<Cell<bool>>>,
    /// Tab-modal JS dialog panel inside the content area (not a window sheet: NSAlert sheets block the main
    /// thread for ~280 ms when ended, found by ST-10).
    dialog: DialogParts,
    /// Shown above an agent tab's page while the user looks at it: who is working, Take Over / Give Back.
    agent_bar: AgentBar,
    /// The memory saver's offer (Put to Sleep / Always / Not Now) or what it did (OK); see `memory`.
    memory_bar: MemoryBar,
    /// The offer to save (or update) a password the user just signed in with.
    password_bar: PasswordBar,
    /// "This page isn't responding": the bar, and the tab it is about.
    hang_bar: HangBar,
    hung: Option<TabId>,
    /// A private window's answers to sites' permission questions, for its life only (D-43).
    private_permissions: HashMap<(String, crate::permissions::Capture), bool>,
    password_offer: Option<PasswordOffer>,
    /// A notice in the password bar on a tab: a saved password that wasn't filled, and why.
    password_notice: Option<(TabId, String)>,
    /// The fill menu's last offer (test hooks choose from it; the menu itself is modal).
    fill_offer: Option<FillOffer>,
    /// Agents asking for a copy of the user's tab (`page.fork_request`), oldest first.
    fork_requests: VecDeque<ForkRequest>,
    /// What "Show all" last showed for an agent's send (test hooks read it).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    send_shown_all: Option<String>,
    /// Agents asking the user to type a value into their page (`act.fill_secret`).
    secret_requests: VecDeque<SecretRequest>,
    /// Agents asking the user to do something in their tab (`page.ask_help`).
    help_requests: VecDeque<HelpRequest>,
    /// The help request the agent bar shows (its tab), for the bar's buttons.
    bar_help: Option<TabId>,
    /// Requests waiting when the bar last showed: more now, and its stripe pulses.
    bar_requests_seen: usize,
    /// The dialog currently shown, so re-rendering doesn't reset what the user typed.
    dialog_shown: Option<*const DialogRequest>,
    _targets: Vec<Retained<Target>>,
    _controller: Retained<WindowController>,
}

/// Borrows the window if it still exists and isn't already borrowed; otherwise retries on the next turn.
/// How many pages the back and forward menus list.
const HISTORY_MENU_ITEMS: usize = 15;

fn with(weak: &Weak<RefCell<BrowserWindow>>, f: impl FnOnce(&mut BrowserWindow) + 'static) {
    let Some(rc) = weak.upgrade() else { return };
    match rc.try_borrow_mut() {
        Ok(mut w) => f(&mut w),
        Err(_) => {
            let weak = weak.clone();
            defer(move || with(&weak, f));
        }
    }
}

/// What a test is written as, by the file the user chose for it: its format, and its name.
fn test_file(path: &std::path::Path) -> (pw_protocol::methods::ExportFormat, String) {
    use pw_protocol::methods::ExportFormat;
    let format = match path.extension() {
        Some(e) if e == "js" => ExportFormat::Js,
        _ => ExportFormat::Pytest,
    };
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    (format, stem.trim_start_matches("test_").to_string())
}

/// Opens the toolbar's menu under its button.
fn show_toolbar_menu(me: &Weak<RefCell<BrowserWindow>>) {
    let Some(window) = me.upgrade() else { return };
    let (mtm, button) = {
        let Ok(w) = window.try_borrow() else { return };
        (w.mtm, w.menu_button.clone())
    };
    crate::menu::open_under(&crate::menu::toolbar_menu(mtm), &button);
}

/// The other bookmarks' menu, under its button at the bar's end: the first `OTHER_MOST` of them, then the bookmarks
/// page for all.
fn show_other_bookmarks(me: &Weak<RefCell<BrowserWindow>>) {
    let Some(window) = me.upgrade() else { return };
    let others = crate::app::with_state(|s| {
        s.bookmarks
            .in_place(pw_core::bookmarks::Place::Other)
            .take(OTHER_MOST)
            .cloned()
            .collect()
    })
    .unwrap_or_default();
    let (menu, button) = {
        let Ok(w) = window.try_borrow() else { return };
        (
            w.other_bookmarks_menu(others),
            w.other_bookmarks.button.clone(),
        )
    };
    crate::menu::open_under(&menu, &button);
}

impl BrowserWindow {
    /// Which of the toolbar's own controls show (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn chrome_shown(&self) -> serde_json::Value {
        let other = self.other_bookmarks.button.frame();
        serde_json::json!({
            "star": !self.star.isHidden(),
            "notes": !self.notes_button.isHidden(),
            "assistant": !self.assistant_button.isHidden(),
            "bookmarks_bar": !self.bookmarks_bar.isHidden(),
            "private_badge": !self.private_badge.isHidden(),
            "bar_bookmarks": self
                .shown_bookmarks
                .as_ref()
                .map(|l| l.iter().map(|b| b.url.clone()).collect::<Vec<_>>())
                .unwrap_or_default(),
            "other_bookmarks_button": !self.other_bookmarks.button.isHidden(),
            "other_bookmarks_frame": [other.origin.x, other.origin.y, other.size.width, other.size.height],
            "bookmarks_bar_width": self.bookmarks_bar.frame().size.width,
        })
    }

    /// Test hooks: the titles of the other bookmarks' menu, as it would open with `bookmarks`.
    #[cfg(feature = "test-hooks")]
    pub fn other_bookmarks_menu_titles(
        &self,
        bookmarks: &pw_core::bookmarks::Bookmarks,
    ) -> Vec<String> {
        let others = bookmarks
            .in_place(pw_core::bookmarks::Place::Other)
            .take(OTHER_MOST)
            .cloned()
            .collect();
        self.other_bookmarks_menu(others)
            .itemArray()
            .iter()
            .map(|i| i.title().to_string())
            .collect()
    }

    fn other_bookmarks_menu(
        &self,
        others: Vec<pw_core::bookmarks::Bookmark>,
    ) -> Retained<objc2_app_kit::NSMenu> {
        let mtm = self.mtm;
        let menu = objc2_app_kit::NSMenu::new(mtm);
        for b in others {
            let weak = self.me.clone();
            let url = b.url.clone();
            let item = ui::menu_item(mtm, &b.title, move || {
                let url = url.clone();
                let weak = weak.clone();
                defer(move || {
                    with(&weak, move |w| w.navigate(&url));
                });
            });
            let icon = bar_icon(&b.url);
            icon.setSize(objc2_foundation::NSSize::new(16.0, 16.0));
            item.setImage(Some(&icon));
            item.setToolTip(Some(&NSString::from_str(&b.url)));
            menu.addItem(&item);
        }
        menu.addItem(&objc2_app_kit::NSMenuItem::separatorItem(mtm));
        menu.addItem(&ui::menu_item(
            mtm,
            pw_i18n::MENU_BOOKMARKS_EDIT_ALL(),
            move || {
                defer(move || crate::app::show_internal_page(mtm, "purowser://bookmarks"));
            },
        ));
        menu
    }

    /// A private window (D-43): its pages leave nothing behind.
    pub fn is_private(&self) -> bool {
        self.config.private
    }

    pub fn new(mtm: MainThreadMarker, config: PageConfig) -> Shared {
        let id = NEXT_WINDOW_ID.with(|n| {
            let id = n.get();
            n.set(id + 1);
            id
        });
        let window = make_window(mtm);

        Rc::new_cyclic(|me: &Weak<RefCell<BrowserWindow>>| {
            let weak = me.clone();
            let strip = TabStrip::new(mtm, move |action| {
                let w = weak.clone();
                with(&w, move |w| w.on_tab_action(action));
            });

            let weak = me.clone();
            let address = AddressBar::new(mtm, move |event| {
                let w = weak.clone();
                with(&w, move |w| w.on_address(event));
            });

            let mut targets = Vec::new();
            // Each toolbar button has no bezel of its own: a plate behind it comes up under the pointer.
            let mut plates: Vec<(Retained<NSButton>, Retained<PwView>)> = Vec::new();
            // Back and forward: held, dragged down or right-clicked, a menu of the tab's pages that way.
            let mut history_button = |symbol: &str, label: &str, back: bool| {
                let weak = me.clone();
                let menu_weak = me.clone();
                let (button, target) = ui::hold_icon_button(
                    mtm,
                    symbol,
                    label,
                    move || {
                        with(
                            &weak,
                            move |w| {
                                if back { w.go_back() } else { w.go_forward() }
                            },
                        )
                    },
                    move || {
                        let rc = menu_weak.upgrade()?;
                        let w = rc.try_borrow().ok()?;
                        w.history_menu(back)
                    },
                );
                targets.push(target);
                button.setBordered(false);
                plates.push((button.clone(), ui::hover_plate(mtm, &button, false)));
                button
            };
            let back = history_button("chevron.left", pw_i18n::TOOLBAR_BACK(), true);
            let forward = history_button("chevron.right", pw_i18n::TOOLBAR_FORWARD(), false);
            let mut nav_button = |symbol: &str, label: &str, f: fn(&mut BrowserWindow)| {
                let weak = me.clone();
                let (button, target) = ui::icon_button(mtm, symbol, label, move || with(&weak, f));
                targets.push(target);
                button.setBordered(false);
                plates.push((button.clone(), ui::hover_plate(mtm, &button, false)));
                button
            };
            let reload = nav_button("arrow.clockwise", pw_i18n::TOOLBAR_RELOAD(), |w| {
                w.reload_or_stop()
            });
            let star = nav_button("star", pw_i18n::BOOKMARKS_ADD(), |w| w.toggle_bookmark());
            let notes_button =
                nav_button("note.text", pw_i18n::NOTES_BUTTON(), |w| w.toggle_notes());
            let assistant_button = nav_button("pawprint", pw_i18n::ASSISTANT_BUTTON(), |w| {
                w.toggle_assistant()
            });
            assistant_button.setHidden(!crate::app::assistant_enabled() || config.private);
            // A private window has no notes, bookmarks or assistant: the buttons aren't there (D-43).
            star.setHidden(config.private);
            notes_button.setHidden(config.private);
            // What a private window is, always in view: a mark where those buttons would be.
            let private_badge = NSButton::new(mtm);
            private_badge.setBordered(false);
            private_badge.setTitle(&NSString::from_str(""));
            private_badge
                .setImage(ui::symbol("eyeglasses", pw_i18n::PRIVATE_WINDOW_BADGE()).as_deref());
            private_badge.setImagePosition(objc2_app_kit::NSCellImagePosition::ImageOnly);
            private_badge.setToolTip(Some(&NSString::from_str(pw_i18n::PRIVATE_WINDOW_ABOUT())));
            private_badge.setHidden(!config.private);
            let downloads = nav_button("arrow.down.circle", pw_i18n::DOWNLOADS_DONE(), |w| {
                w.toggle_downloads()
            });
            downloads.setHidden(true);
            let menu_button = {
                let weak = me.clone();
                let (button, target) =
                    ui::icon_button(mtm, "ellipsis", pw_i18n::TOOLBAR_MENU(), move || {
                        show_toolbar_menu(&weak)
                    });
                targets.push(target);
                button.setBordered(false);
                plates.push((button.clone(), ui::hover_plate(mtm, &button, false)));
                button
            };
            // The dots stand upright.
            if let Some(dots) =
                ui::upright(ui::symbol("ellipsis", pw_i18n::TOOLBAR_MENU()).as_deref())
            {
                menu_button.setImage(Some(&dots));
            }

            let bookmarks_bar = PwView::new(mtm);
            {
                // A bookmark's right-click menu, built when asked: Open in New Tab, Edit…, Delete, Edit Bookmarks….
                let weak = me.clone();
                bookmarks_bar.on_context_menu(move || {
                    let url = weak
                        .upgrade()
                        .and_then(|w| w.try_borrow().ok().and_then(|w| w.bookmark_under_pointer()));
                    match url {
                        Some(u) => crate::bookmark_menu::bookmark_menu(mtm, &u),
                        None => objc2_app_kit::NSMenu::new(mtm),
                    }
                });
            }
            let other_bookmarks = {
                let weak = me.clone();
                let target = Target::new(mtm, move || {
                    show_other_bookmarks(&weak);
                });
                let button = ui::inset_button(
                    mtm,
                    pw_i18n::BOOKMARKS_OTHER(),
                    BAR_BUTTON_PAD,
                    BAR_BUTTON_PAD - BAR_TITLE_MARGIN,
                );
                button.setContentTintColor(Some(&NSColor::labelColor()));
                button.setFont(Some(&NSFont::systemFontOfSize(12.0)));
                if let Some(folder) = ui::symbol("folder", pw_i18n::BOOKMARKS_OTHER()) {
                    button.setImage(Some(&folder));
                    button.setImagePosition(objc2_app_kit::NSCellImagePosition::ImageLeading);
                }
                unsafe {
                    button.setTarget(Some(&target));
                    button.setAction(Some(Target::selector()));
                }
                let plate = ui::hover_plate(mtm, &button, true);
                bookmarks_bar.addSubview(&plate);
                bookmarks_bar.addSubview(&button);
                button.setHidden(true);
                plate.setHidden(true);
                BarButton {
                    button,
                    _target: target,
                    plate,
                }
            };

            let (content, progress, progress_value, overlay) = build_content(mtm);
            let link_strip = LinkStrip::new(mtm, &content);
            let OverlayParts {
                view: overlay_view,
                title: overlay_title,
                message: overlay_message,
                button: overlay_button,
                target: overlay_target,
                art: private_art,
            } = {
                let weak = me.clone();
                build_overlay(mtm, &overlay, move || with(&weak, |w| w.overlay_action()))
            };
            targets.push(overlay_target);
            // Clicking the page background (outside the search field) drops keyboard focus.
            {
                let weak = me.clone();
                overlay_view.on_mouse(move |_, m| {
                    if let Mouse::Down { .. } = m {
                        with(&weak, |w| {
                            w.window.makeFirstResponder(None);
                            if let Some(page) = &w.newtab {
                                page.search.redraw();
                            }
                        });
                    }
                });
            }
            let dialog = {
                let (ok, cancel) = (me.clone(), me.clone());
                build_dialog(
                    mtm,
                    move || with(&ok, |w| w.answer_dialog(true)),
                    move || with(&cancel, |w| w.answer_dialog(false)),
                )
            };
            content.addSubview(&dialog.view);
            let agent_bar = {
                let (primary, secondary) = (me.clone(), me.clone());
                let (always, more, eye) = (me.clone(), me.clone(), me.clone());
                build_agent_bar(
                    mtm,
                    move || with(&primary, |w| w.agent_bar_primary()),
                    move || with(&secondary, |w| w.agent_bar_secondary()),
                    move || with(&always, |w| w.agent_bar_always()),
                    move || with(&more, |w| w.agent_bar_more()),
                    move || with(&eye, |w| w.toggle_inspector()),
                )
            };
            content.addSubview(&agent_bar.view);
            let memory_bar = build_memory_bar(mtm);
            content.addSubview(&memory_bar.view);
            let password_bar = {
                let weak = me.clone();
                build_password_bar(mtm, move |answer| {
                    let weak = weak.clone();
                    defer(move || with(&weak, move |w| w.answer_password_offer(answer)));
                })
            };
            content.addSubview(&password_bar.view);
            let hang_bar = {
                let weak = me.clone();
                build_hang_bar(mtm, move |restart| {
                    let weak = weak.clone();
                    defer(move || with(&weak, move |w| w.answer_hang(restart)));
                })
            };
            content.addSubview(&hang_bar.view);

            let band = PwView::new(mtm);
            band.set_moves_window(true);
            {
                let weak = me.clone();
                band.on_mouse(move |v, m| match m {
                    Mouse::Down { clicks: 2 } => with(&weak, |w| w.window.performZoom(None)),
                    Mouse::Down { .. } => ui::move_window_from(v),
                    _ => {}
                });
            }
            let (layout, rail) = crate::app::tab_layout();
            let side = side_of(layout);
            band.setHidden(side.is_none());
            strip.set_vertical(side.is_some(), rail);
            fit_title_bar(&window, side);

            let sheet = PwView::new(mtm);
            sheet.set_passthrough(true);
            sheet.on_layer(|_, l| {
                ui::style_layer(l, Some(&colors::sheet()), None, metrics::CONTENT_RADIUS)
            });
            let root = PwView::new(mtm);
            root.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            root.addSubview(&band);
            root.addSubview(&sheet);
            for v in [
                &strip.view as &NSView,
                &address.container,
                &back,
                &forward,
                &reload,
                &star,
                &notes_button,
                &assistant_button,
                &private_badge,
                &downloads,
                &menu_button,
                &*bookmarks_bar,
                &content,
            ] {
                root.addSubview(v);
            }
            // Each plate right behind its button (the star's is then in front of the address field it sits in).
            for (button, plate) in &plates {
                root.addSubview_positioned_relativeTo(
                    plate,
                    objc2_app_kit::NSWindowOrderingMode::Below,
                    Some(button),
                );
            }
            let effect = window.contentView().expect("content view");
            root.setFrame(effect.bounds());
            effect.addSubview(&root);

            let layout_weak = me.clone();
            root.on_layout(move |root| {
                // Layout reads only views; avoid borrowing the window (resizes can happen inside our own calls).
                let Some(rc) = layout_weak.upgrade() else {
                    return;
                };
                let Ok(w) = rc.try_borrow() else {
                    let weak = layout_weak.clone();
                    defer(move || with(&weak, |w| w.layout()));
                    return;
                };
                w.layout_in(root.bounds().size);
            });

            let controller = WindowController::new(mtm, id, me.clone());
            window.setDelegate(Some(ProtocolObject::from_ref(&*controller)));

            RefCell::new(BrowserWindow {
                id,
                mtm,
                me: me.clone(),
                config,
                window,
                model: TabList::new(),
                tabs: HashMap::new(),
                strip,
                address,
                back,
                forward,
                reload,
                content,
                progress,
                progress_value,
                overlay_view,
                link_strip,
                overlay_title,
                overlay_message,
                private_art,
                overlay_button,
                star,
                notes_button,
                notes_panel: None,
                assistant_button,
                private_badge,
                assistant: None,
                inspector: None,
                assistant_allowed: HashMap::new(),
                assistant_waiting: Vec::new(),
                assistant_sign_in: None,
                assistant_mode: crate::assistant::Mode::Ask,
                assistant_yolo: false,
                assistant_asks: Vec::new(),
                downloads,
                menu_button,
                plates,
                bookmarks_bar,
                bar_buttons: Vec::new(),
                other_bookmarks,
                shown_bookmarks: None,
                shown_changes: None,
                shown_icons: 0,
                band,
                sheet,
                side,
                rail,
                download_badge: None,
                notes_tinted: Cell::new(None),
                tint_view: None,
                backdrop_view: None,
                find_bar: None,
                find_query: String::new(),
                find_tab: None,
                newtab: None,
                shown_page: None,
                dropped_press: false,
                hint_until: None,
                glass_tab: None,
                glass_border: std::cell::OnceCell::new(),
                agent_stages: RefCell::new(std::collections::HashMap::new()),
                stage_front: std::cell::OnceCell::new(),
                sheet_for: None,
                sheet_requeue: None,
                dialog,
                agent_bar,
                memory_bar,
                password_bar,
                hang_bar,
                hung: None,
                private_permissions: HashMap::new(),
                password_offer: None,
                password_notice: None,
                fill_offer: None,
                fork_requests: VecDeque::new(),
                send_shown_all: None,
                secret_requests: VecDeque::new(),
                help_requests: VecDeque::new(),
                bar_help: None,
                bar_requests_seen: 0,
                dialog_shown: None,
                _targets: targets,
                _controller: controller,
            })
        })
    }

    /// Hosts a hidden helper web view in this window's content area, where pages live (see `site_data`).
    pub fn host_helper_view(&self, view: &objc2_app_kit::NSView) {
        view.setHidden(true);
        view.setFrame(self.content.bounds());
        self.content.addSubview(view);
    }

    /// Whether `tab`'s page finished loading (`None`: no such tab or no page).
    pub fn tab_loaded(&self, tab: TabId) -> Option<bool> {
        let page = self.tabs.get(&tab)?.page.as_ref()?;
        Some(!page.is_loading() && page.url().is_some())
    }

    pub fn id(&self) -> usize {
        self.id
    }

    pub fn ns_window(&self) -> &NSWindow {
        &self.window
    }

    pub fn show(&mut self) {
        self.window.center();
        if crate::app::headless() {
            // Engine host: never seen, never clicked, never key; behind everything. Behind other windows it
            // counts as occluded, so its pages opt out of occlusion throttling (`keep_running_when_occluded`).
            self.window.setAlphaValue(0.0);
            self.window.setIgnoresMouseEvents(true);
            self.window.setExcludedFromWindowsMenu(true);
            // Not in Mission Control, Exposé or window cycling.
            self.window.setCollectionBehavior(
                objc2_app_kit::NSWindowCollectionBehavior::Transient
                    | objc2_app_kit::NSWindowCollectionBehavior::IgnoresCycle,
            );
            self.window.orderBack(None);
        } else if crate::app::background_mode() {
            // On screen and without focus, and unseen (`unseen`). Entirely covered it counts as occluded: its
            // pages opt out of occlusion detection (`make_page`).
            crate::unseen::place(&self.window);
            self.window.orderFront(None);
        } else {
            self.window.makeKeyAndOrderFront(None);
        }
        self.layout();
        if cfg!(debug_assertions) {
            eprintln!(
                "[window] opened id={} windowNumber={}",
                self.id,
                self.window.windowNumber()
            );
        }
    }

    // ── Tabs ────────────────────────────────────────────────────────────────────────────────────────────────────

    /// Opens a tab. `url = None` shows the new tab page.
    /// One of the browser's own pages (`purowser://history`): the user's tab already showing it comes forward,
    /// else a new tab opens it.
    pub fn show_internal(&mut self, url: &str) {
        let page = crate::internal_pages::page_name(url);
        // Where the user came from: the workflows page lists that site's first.
        if let Some((from, _)) = self.active_url_title()
            && !crate::internal_pages::is_internal(&from)
        {
            crate::internal_workflows::came_from(&from);
        }
        let showing = self.model.tabs().iter().find_map(|t| {
            let shown = self.page_of(t.id)?.url()?;
            (!t.owner.is_agent()
                && page.is_some()
                && crate::internal_pages::page_name(&shown) == page)
                .then_some(t.id)
        });
        match showing {
            Some(id) => {
                self.select_tab(id);
                // A part of the page asked for (`#import`): the page already shown goes there. (Not by its address:
                // these pages take no navigation a script starts, a fragment's included.)
                if let Some((_, part)) = url.split_once('#')
                    && let Some(page) = self.page_of(id)
                    && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                {
                    page.eval(
                        &format!(
                            "document.dispatchEvent(new CustomEvent('pw-show', {{ detail: '{part}' }}))"
                        ),
                        |_| {},
                    );
                }
            }
            None => {
                self.open_tab(Owner::Human, Some(url), true);
            }
        }
    }

    pub fn open_tab(&mut self, owner: Owner, url: Option<&str>, activate: bool) -> TabId {
        self.open_tab_as(owner, url, activate, false)
    }

    /// `light`: an agent's tab read for its text only, which loads no images, fonts or media (its rules are in
    /// before its first request leaves).
    pub fn open_tab_as(
        &mut self,
        owner: Owner,
        url: Option<&str>,
        activate: bool,
        light: bool,
    ) -> TabId {
        let agent = owner.is_agent();
        let light = light && agent;
        let id = self.model.open(owner, None, Placement::End, activate);
        let page = url.map(|u| {
            let page = self.make_page(id, None);
            if light && let Some(rules) = crate::resources::light() {
                page.add_content_rules(&rules);
            }
            page.load_url(u);
            page
        });
        if let (Some(u), Some(t)) = (url, self.model.get_mut(id)) {
            t.url = u.to_string();
        }
        let overlay = if page.is_some() {
            Overlay::None
        } else {
            Overlay::NewTab
        };
        let mut entry = TabEntry::new(page, overlay, url.is_some());
        entry.muted = agent;
        entry.light = light;
        self.tabs.insert(id, entry);
        self.refresh_all();
        if url.is_none() && activate {
            self.address.focus();
        }
        id
    }

    /// The address a screen in the page's place is about: that of the page that didn't open, or the last one of a page
    /// whose process ended (WebKit forgets it).
    fn address_on_screen(&self, id: TabId) -> Option<&str> {
        match self.tabs.get(&id)?.overlay {
            Overlay::Error { ref url, .. } => url.as_deref(),
            Overlay::Crashed | Overlay::MemoryLimit => {
                Some(self.model.get(id)?.url.as_str()).filter(|u| !u.is_empty())
            }
            Overlay::None | Overlay::NewTab => None,
        }
    }

    /// The address to open a tab at again, in the next launch or after it slept: its page's own; one that has none (it
    /// never opened, or its process ended) isn't lost for that.
    fn address_to_keep(&self, id: TabId, page: &Page) -> Option<String> {
        page.url()
            .or_else(|| self.address_on_screen(id).map(str::to_string))
    }

    /// History + URL of a tab, live or suspended.
    fn tab_state(&self, id: TabId) -> Option<(Option<Vec<u8>>, Option<String>)> {
        let entry = self.tabs.get(&id)?;
        match (&entry.page, &entry.suspended) {
            (Some(page), _) => Some((page.interaction_state(), self.address_to_keep(id, page))),
            (None, Some(s)) => Some((
                s.state.clone(),
                Some(s.url.clone()).filter(|u| !u.is_empty()),
            )),
            (None, None) => None,
        }
    }

    /// Clones a tab: same history and data store, new page; the original is untouched.
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks (and the engine host)
    pub fn fork_tab(&mut self, source: TabId, owner: Owner) -> Option<TabId> {
        let (state, url) = self.tab_state(source)?;
        let id = self.model.open(owner, None, Placement::End, false);
        let page = self.make_page(id, None);
        let restored = state.as_deref().is_some_and(|s| page.restore_state(s));
        if !restored && let Some(u) = &url {
            page.load_url(u);
        }
        self.tabs
            .insert(id, TabEntry::new(Some(page), Overlay::None, true));
        self.refresh_all();
        Some(id)
    }

    /// The tab menu's "Move Tab to New Window": the user's tab continues in a window of its own, with its history and
    /// scroll position (WebKit's interaction state); the page loads again there. Not the window's only tab.
    pub fn move_to_new_window(&mut self, id: TabId) {
        if self.model.tabs().len() < 2 || self.is_agent_tab(id) {
            return;
        }
        let Some((state, url)) = self.tab_state(id) else {
            return;
        };
        self.close_tab(id);
        // It moved: Reopen Closed Tab mustn't make a copy of it.
        self.model.forget_last_closed();
        let mtm = self.mtm;
        // After this window's update: the new one opens on the next turn.
        let private = self.is_private();
        defer(move || crate::app::open_window_with_tab(mtm, state, url, private));
    }

    /// A tab dragged out of the strip and dropped at a screen point: onto another browser window's strip it
    /// joins that window (this one closes if it was its only tab); elsewhere it goes into a new window there (not the
    /// window's only tab: that would be the window itself). An agent's tab stays.
    pub fn tear_off(&mut self, id: TabId, at: objc2_foundation::NSPoint) {
        if self.is_agent_tab(id) {
            return;
        }
        let me = self.id;
        let private = self.is_private();
        // Only into a window of its kind: a private tab never joins a normal window, nor the other way.
        let target = crate::app::with_state(|s| s.windows.clone())
            .unwrap_or_default()
            .into_iter()
            .find(|w| {
                w.try_borrow().is_ok_and(|w| {
                    w.id() != me
                        && !crate::app::headless()
                        && w.is_private() == private
                        && w.strip_contains(at)
                })
            });
        if target.is_none() && self.model.tabs().len() < 2 {
            return;
        }
        let Some((state, url)) = self.tab_state(id) else {
            return;
        };
        self.close_tab(id);
        self.model.forget_last_closed();
        let mtm = self.mtm;
        defer(move || match target {
            Some(window) => {
                if let Ok(mut w) = window.try_borrow_mut() {
                    w.adopt_tab(state, url);
                    w.ns_window().makeKeyAndOrderFront(None);
                }
            }
            None => crate::app::open_window_with_tab_at(mtm, state, url, Some(at), private),
        });
    }

    /// Whether a screen point is over this window's tab strip.
    pub fn strip_contains(&self, at: objc2_foundation::NSPoint) -> bool {
        self.window.isVisible() && self.strip.contains_screen_point(at)
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// Test hooks: tears a tab off and drops it at a screen point.
    pub fn simulate_tear_off(&self, id: TabId, at: objc2_foundation::NSPoint) {
        self.strip.simulate_tear_off(id, at);
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// Test hooks: the screen point at the middle of the tab strip.
    pub fn strip_screen_center(&self) -> Option<objc2_foundation::NSPoint> {
        let v = &self.strip.view;
        let b = v.bounds();
        let p = v.convertPoint_toView(
            objc2_foundation::NSPoint::new(b.size.width / 2.0, b.size.height / 2.0),
            None,
        );
        Some(self.window.convertPointToScreen(p))
    }

    /// A link or text dropped on the tab strip (test hooks: a drag can't be sent from outside).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn drop_on_strip(&mut self, text: &str) {
        self.on_tab_action(TabAction::OpenDropped(text.to_string()));
    }

    /// A new window's first tab from another window's tab state (Move Tab to New Window).
    pub fn adopt_tab(&mut self, state: Option<Vec<u8>>, url: Option<String>) {
        let id = self.model.open(Owner::Human, None, Placement::End, true);
        let page = self.make_page(id, None);
        let restored = state.as_deref().is_some_and(|s| page.restore_state(s));
        if !restored && let Some(u) = &url {
            page.load_url(u);
        }
        if let (Some(u), Some(t)) = (&url, self.model.get_mut(id)) {
            t.url = u.clone();
        }
        self.tabs
            .insert(id, TabEntry::new(Some(page), Overlay::None, true));
        self.refresh_all();
    }

    /// The window closed: what other parts keep about its tabs goes (the network registry, an agent's state of its
    /// pages), and their agents hear their pages closed, as when a tab closes.
    pub fn forget_tabs(&mut self) {
        let ids: Vec<TabId> = self.model.tabs().iter().map(|t| t.id).collect();
        for id in ids {
            let page_id = crate::control::page_id(self.id, id);
            crate::control::page_left(&page_id);
            crate::control::steps::forget(&page_id);
            if let Some(page) = self.tabs.get(&id).and_then(|e| e.page.as_ref()) {
                crate::net::page_gone(page.webview() as *const _ as usize);
            }
            if let Some(agent) = self.access_holder(id) {
                crate::control::forget_page(&agent, &page_id);
            }
            if let Some(Owner::Agent(agent)) = self.model.get(id).map(|t| t.owner.clone()) {
                crate::control::forget_page(&agent, &page_id);
                crate::events::publish(&agent, page_id, "page.close", serde_json::Value::Null);
            }
        }
    }

    pub fn close_tab(&mut self, id: TabId) {
        crate::control::page_left(&crate::control::page_id(self.id, id));
        crate::control::steps::forget(&crate::control::page_id(self.id, id));
        // A user's tab lent to an agent: what the agent's calls kept about it goes too.
        if let Some(agent) = self.access_holder(id) {
            crate::control::forget_page(&agent, &crate::control::page_id(self.id, id));
        }
        if let Some(Owner::Agent(agent)) = self.model.get(id).map(|t| t.owner.clone()) {
            let page = crate::control::page_id(self.id, id);
            crate::control::forget_page(&agent, &page);
            crate::events::publish(&agent, page, "page.close", serde_json::Value::Null);
        }
        let state = self.tab_state(id).and_then(|(state, _)| state);
        if self.model.close(id, state).is_none() {
            return;
        }
        // Its card goes with it: the pointer never leaves a tab that is taken out from under it.
        crate::tab_card::leave();
        if let Some(key) = self.tabs.get(&id).and_then(|e| e.own_icon.clone()) {
            crate::favicon::forget(&key);
        }
        // A password offered for saving there goes with it (it stays across the sign-in's own redirects).
        if self.password_offer.as_ref().is_some_and(|o| o.tab == id) {
            self.password_offer = None;
        }
        // A help request for it ends: its call hears the tab is gone.
        self.help_requests.retain(|r| r.tab != id);
        if self.sheet_for == Some(id)
            && let Some(sheet) = self.window.attachedSheet()
        {
            // The sheet's completion answers the request (dismiss) and moves the queue on.
            end_sheet_now(&self.window, &sheet);
        }
        if let Some(entry) = self.tabs.remove(&id)
            && let Some(page) = entry.page
        {
            crate::net::page_gone(page.webview() as *const _ as usize);
            // The assistant's sign-in ran here: given up (taken already, this says nothing).
            crate::assistant::tab_closed(page.webview() as *const _ as usize);
            if self.assistant_sign_in == Some(id) {
                self.assistant_sign_in = None;
            }
            page.webview().removeFromSuperview();
            if self.shown_page == Some(id) {
                self.shown_page = None;
            }
            // Release outside the current callback.
            release_later(page);
        }
        if self.model.is_empty() {
            self.window.performClose(None);
            return;
        }
        self.refresh_all();
    }

    pub fn reopen_closed_tab(&mut self) {
        let Some((id, closed)) = self.model.reopen_closed() else {
            return;
        };
        let page = self.make_page(id, None);
        let restored = closed
            .state
            .as_deref()
            .is_some_and(|s| page.restore_state(s));
        if !restored && !closed.url.is_empty() {
            page.load_url(&closed.url);
        }
        self.tabs
            .insert(id, TabEntry::new(Some(page), Overlay::None, true));
        self.refresh_all();
    }

    pub fn select_tab(&mut self, id: TabId) {
        if self.model.select(id) {
            self.refresh_all();
        }
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// Where the tab's own icon came from (the page's icon link, as last told), while it has one.
    pub fn tab_icon_href(&self, tab: TabId) -> Option<String> {
        self.tabs.get(&tab).and_then(|e| e.own_icon_href.clone())
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// The icon the tab shows: "own" (the page set it), "site", or `None`.
    pub fn tab_icon(&self, tab: TabId) -> Option<&'static str> {
        let own = self
            .tabs
            .get(&tab)
            .and_then(|e| e.own_icon.as_ref())
            .is_some_and(|k| crate::favicon::get(k).is_some());
        if own {
            return Some("own");
        }
        // As the strip shows it: an agent's tab has no icon.
        let t = self.model.get(tab).filter(|t| !t.owner.is_agent())?;
        crate::favicon::key(&t.url)
            .filter(|k| crate::favicon::get(k).is_some())
            .map(|_| "site")
    }

    /// This window's web views: its tabs' pages and the assistant's.
    pub fn webviews(&self) -> Vec<Retained<objc2_web_kit::WKWebView>> {
        self.tabs
            .values()
            .filter_map(|e| e.page.as_ref().map(|p| p.webview().retain()))
            .chain(self.assistant.as_ref().map(|a| a.view().retain()))
            .collect()
    }

    /// A web view of one of this window's pages (resuming a download).
    pub fn any_webview(&self) -> Option<Retained<objc2_web_kit::WKWebView>> {
        self.tabs
            .values()
            .find_map(|e| e.page.as_ref().map(|p| p.webview().retain()))
    }

    /// The user's tab whose page is WebKit's C API page `page` (notifications); never an agent's.
    pub fn user_tab_with_page_ref(&self, page: usize) -> Option<TabId> {
        self.tabs.iter().find_map(|(id, e)| {
            let p = e.page.as_ref()?;
            (crate::notifications::page_ref(p.webview()) as usize == page
                && !self.is_agent_tab(*id))
            .then_some(*id)
        })
    }

    // ── Dialogs, file choosers, external links ──────────────────────────────────────────────────────────────────

    fn enqueue(&mut self, tab: TabId, request: Pending) {
        if let Some(policy) = requests::auto_policy() {
            match &request {
                Pending::Dialog(d) => {
                    d.answer(policy.accept_dialogs, policy.prompt_text.as_deref())
                }
                Pending::Files(f) => f.answer(&policy.files),
            }
            return;
        }
        if let Some(entry) = self.tabs.get_mut(&tab) {
            entry.pending.push_back(request);
        }
        self.refresh_dialog();
        self.present_next();
    }

    /// Shows the active tab's next pending request as a sheet, unless a sheet is already up.
    fn present_next(&mut self) {
        if self.sheet_for.is_some() {
            return;
        }
        let Some(tab) = self.model.active() else {
            return;
        };
        // JS dialogs are shown in-content by `refresh_dialog`; only file choosers use a sheet.
        let Some(entry) = self.tabs.get_mut(&tab) else {
            return;
        };
        if !matches!(entry.pending.front(), Some(Pending::Files(_))) {
            return;
        }
        let Some(request) = entry.pending.pop_front() else {
            return;
        };
        self.sheet_for = Some(tab);
        let requeue = Rc::new(Cell::new(false));
        self.sheet_requeue = Some(requeue.clone());
        let weak = self.me.clone();
        let again = request.clone();
        let requeue_c = requeue.clone();
        let finished = move || {
            let weak = weak.clone();
            let again = again.clone();
            let put_back = requeue_c.get();
            defer(move || {
                with(&weak, move |w| {
                    if put_back && let Some(entry) = w.tabs.get_mut(&tab) {
                        entry.pending.push_front(again);
                    }
                    w.sheet_for = None;
                    w.sheet_requeue = None;
                    w.present_next();
                })
            });
        };
        match request {
            Pending::Dialog(_) => unreachable!("dialogs are shown in-content"),
            Pending::Files(f) => present_open_panel(self.mtm, &self.window, f, requeue, finished),
        }
    }

    // ── Bookmarks ─────────────────────────────────────────────────────────────────────────────────────────

    /// The address the window shows, and the page's title (where a screen stands in its place: the address, short).
    pub fn active_url_title(&self) -> Option<(String, String)> {
        let id = self.model.active()?;
        let (url, title) = match self.address_on_screen(id) {
            Some(url) => (
                url.to_string(),
                pw_core::page_text::untitled_label(url).unwrap_or_default(),
            ),
            None => (
                self.active_page().and_then(|p| p.url())?,
                self.model
                    .get(id)
                    .map(|t| t.title.clone())
                    .unwrap_or_default(),
            ),
        };
        (url.starts_with("http:") || url.starts_with("https:") || url.starts_with("file:"))
            .then_some((url, title))
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn downloads_panel_open(&self) -> bool {
        crate::downloads_panel::hook_state()["open"] == true
    }

    /// The downloads button: hidden until something was downloaded in this app session; then its progress ring, and
    /// how the last download ended until the panel is opened (`download_badge`).
    pub fn refresh_download_badge(&mut self) {
        let status = requests::download_status();
        let summary = crate::downloads::summary();
        let hide = status.active == 0 && status.last_finished.is_none() && summary.unseen.is_none();
        if self.downloads.isHidden() != hide {
            self.downloads.setHidden(hide);
            self.layout();
        }
        if hide {
            return;
        }
        if self.download_badge.is_none() {
            self.download_badge = crate::download_badge::Badge::new(&self.downloads);
        }
        if let Some(badge) = &self.download_badge {
            badge.update(&self.downloads, summary);
        }
    }

    /// What the downloads button shows: its ring, the progress, its color (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn download_badge_state(&self) -> Option<(bool, Option<f64>, Option<&'static str>)> {
        let s = self.download_badge.as_ref()?.shown()?;
        let tint = match s.unseen {
            _ if s.active > 0 => None,
            Some(crate::downloads::Ended::Done) => Some("accent"),
            Some(crate::downloads::Ended::Failed) => Some("red"),
            None => None,
        };
        Some((s.active > 0, s.fraction, tint))
    }

    /// The downloads button: opens the downloads panel, or closes it.
    pub fn toggle_downloads(&mut self) {
        crate::downloads_panel::toggle(self.mtm, &self.downloads);
    }

    pub fn toggle_bookmark(&mut self) {
        if self.config.private {
            return;
        }
        if let Some((url, title)) = self.active_url_title() {
            crate::app::toggle_bookmark(&url, &title);
        }
    }

    /// The bookmark on the bookmarks bar under the event being handled (a right click).
    fn bookmark_under_pointer(&self) -> Option<String> {
        let event = objc2_app_kit::NSApplication::sharedApplication(self.mtm).currentEvent()?;
        self.bookmark_at(event.locationInWindow())
    }

    /// The bookmark on the bookmarks bar at `point` (window coordinates).
    fn bookmark_at(&self, point: objc2_foundation::NSPoint) -> Option<String> {
        let list = self.shown_bookmarks.as_ref()?;
        self.bar_buttons
            .iter()
            .zip(list)
            .find(|(item, _)| {
                let p = item.button.convertPoint_fromView(point, None);
                !item.button.isHidden() && objc2_foundation::NSPointInRect(p, item.button.bounds())
            })
            .map(|(_, b)| b.url.clone())
    }

    /// Test hooks: the pointer onto the bar's `index`-th button (`None`: off them all), as its pill hears it; answers
    /// each button's frame, its pill's frame, radius and light, and whether it draws a bezel.
    #[cfg(feature = "test-hooks")]
    pub fn hover_bookmark(&self, index: Option<usize>) -> serde_json::Value {
        for (i, item) in self.bar_buttons.iter().enumerate() {
            let on = index == Some(i);
            if item.plate.pointer_in() != on {
                item.plate.pretend_mouse(if on {
                    ui::Mouse::Entered
                } else {
                    ui::Mouse::Exited
                });
            }
        }
        let frame =
            |f: objc2_foundation::NSRect| [f.origin.x, f.origin.y, f.size.width, f.size.height];
        let items: Vec<serde_json::Value> = self
            .bar_buttons
            .iter()
            .map(|item| {
                let radius: f64 = {
                    let layer: Option<Retained<objc2::runtime::AnyObject>> =
                        unsafe { msg_send![&*item.plate, layer] };
                    layer.map_or(-1.0, |l| unsafe { msg_send![&*l, cornerRadius] })
                };
                serde_json::json!({
                    "frame": frame(item.button.frame()),
                    "plate_frame": frame(item.plate.frame()),
                    "plate_radius": radius,
                    "lit": item.plate.pointer_in(),
                    "bordered": item.button.isBordered(),
                    "hidden": item.button.isHidden(),
                })
            })
            .collect();
        serde_json::json!(items)
    }

    /// Test hooks: which bookmark a right click at the middle of the bar's `index`-th button finds.
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn bookmark_hit(&self, index: usize) -> Option<String> {
        let button = &self.bar_buttons.get(index)?.button;
        let b = button.bounds();
        let mid = objc2_foundation::NSPoint::new(
            b.origin.x + b.size.width / 2.0,
            b.origin.y + b.size.height / 2.0,
        );
        self.bookmark_at(button.convertPoint_toView(mid, None))
    }

    /// Star state, bookmarks bar, and the new tab grid from the app's bookmark list.
    pub fn refresh_bookmarks(&mut self) {
        let current = self.active_url_title();
        // The bar's own bookmarks only (no bar shows more than `BAR_MOST`); the others are in the menu at its end.
        let (list, others, bar, marked, changes) = crate::app::with_state(|s| {
            (
                s.bookmarks
                    .in_place(pw_core::bookmarks::Place::Bar)
                    .take(BAR_MOST)
                    .cloned()
                    .collect::<Vec<_>>(),
                s.bookmarks
                    .in_place(pw_core::bookmarks::Place::Other)
                    .next()
                    .is_some(),
                s.bookmarks_bar,
                current
                    .as_ref()
                    .is_some_and(|(u, _)| s.bookmarks.contains(u)),
                s.bookmarks_changes,
            )
        })
        .unwrap_or_default();
        // An empty bar takes no room: it shows (when turned on) once there is a bookmark.
        let bar = bar && (!list.is_empty() || others);
        if self.other_bookmarks.button.isHidden() == others {
            self.other_bookmarks.button.setHidden(!others);
            self.other_bookmarks.plate.setHidden(!others);
            self.layout();
        }
        let (symbol, label) = if marked {
            ("star.fill", pw_i18n::BOOKMARKS_REMOVE())
        } else {
            ("star", pw_i18n::BOOKMARKS_ADD())
        };
        ui::set_button_symbol(&self.star, symbol, label);
        self.refresh_download_badge();
        self.star.setEnabled(current.is_some());
        let bar = bar && !self.config.private;
        if self.bookmarks_bar.isHidden() == bar {
            self.bookmarks_bar.setHidden(!bar);
            self.layout();
        }
        let icons = crate::favicon::generation();
        // A change anywhere in the list, not the first drawing: the bookmarks page in a tab here reads it again.
        if self.shown_changes != Some(changes) {
            if self.shown_changes.is_some() {
                self.tell_own_pages("bookmarks");
            }
            self.shown_changes = Some(changes);
        }
        if self.shown_bookmarks.as_ref() != Some(&list) {
            for item in self.bar_buttons.drain(..) {
                item.button.removeFromSuperview();
                item.plate.removeFromSuperview();
            }
            self.bar_buttons = self.bookmark_buttons(&list, &self.bookmarks_bar, BAR_MOST);
            self.shown_bookmarks = Some(list);
            self.shown_icons = icons;
            self.layout();
        } else if self.shown_icons != icons {
            // Icons arrived: the same buttons, new images.
            self.shown_icons = icons;
            for (item, b) in self.bar_buttons.iter().zip(&list) {
                item.button.setImage(Some(&bar_icon(&b.url)));
            }
        }
        // The new tab page's tiles follow arriving icons; its sites are read only when it shows.
        if let Some(page) = &self.newtab
            && !page.view.isHidden()
        {
            page.refresh_icons(self.mtm, self.newtab_opener());
        }
    }

    /// Test hooks: the new tab page's parts, while it shows.
    #[cfg(feature = "test-hooks")]
    pub fn new_tab_page_state(&self) -> serde_json::Value {
        self.newtab
            .as_ref()
            .filter(|p| !p.view.isHidden())
            .map_or(serde_json::Value::Null, |p| p.state())
    }

    /// Builds the new tab page the first time it is needed (never in windows that don't show one).
    fn ensure_newtab(&mut self) {
        if self.newtab.is_some() {
            return;
        }
        let weak = self.me.clone();
        let page = crate::newtab::NewTabPage::new(self.mtm, move |event| {
            let w = weak.clone();
            with(&w, move |w| match event {
                AddressEvent::Submit(text) => {
                    if let Some(page) = &w.newtab {
                        page.search.clear();
                    }
                    w.navigate(&text);
                }
                AddressEvent::SwitchTab(tab) => w.switch_to_tab(TabId(tab)),
                AddressEvent::FocusChanged => {
                    if let Some(page) = &w.newtab {
                        page.search.redraw();
                    }
                }
                AddressEvent::SiteInfo => {}
            })
        });
        self.overlay_view.addSubview(&page.view);
        self.newtab = Some(page);
        self.layout();
    }

    /// The new tab page's tiles: the sites visited most, else the bookmarks.
    fn refresh_newtab_sites(&self) {
        let Some(page) = &self.newtab else { return };
        if page.view.isHidden() {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // Without frequent sites, the bar's bookmarks (not the thousands an import may have put among the others).
        let (frequent, bookmarks) = crate::app::with_state(|s| {
            (
                s.history.top_sites(8, now),
                s.bookmarks
                    .in_place(pw_core::bookmarks::Place::Bar)
                    .take(crate::newtab::MAX_TILES)
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        })
        .unwrap_or_default();
        let sites: Vec<crate::newtab::Site> = if frequent.is_empty() {
            bookmarks
                .iter()
                .map(|b| crate::newtab::Site {
                    url: b.url.clone(),
                    title: b.title.clone(),
                })
                .collect()
        } else {
            frequent
                .iter()
                .map(|e| crate::newtab::Site {
                    url: e.url.clone(),
                    title: if e.title.is_empty() {
                        e.url.clone()
                    } else {
                        e.title.clone()
                    },
                })
                .collect()
        };
        page.set_sites(self.mtm, sites, self.newtab_opener());
    }

    /// What a new tab page tile does: open its site here.
    fn newtab_opener(&self) -> Rc<dyn Fn(String)> {
        let weak = self.me.clone();
        Rc::new(move |url: String| {
            let weak = weak.clone();
            with(&weak, move |w| w.navigate(&url));
        })
    }

    fn bookmark_buttons(
        &self,
        list: &[pw_core::bookmarks::Bookmark],
        parent: &NSView,
        max: usize,
    ) -> Vec<BarButton> {
        list.iter()
            .take(max)
            .map(|b| {
                let weak = self.me.clone();
                let url = b.url.clone();
                let target = Target::new(self.mtm, move || {
                    let url = url.clone();
                    with(&weak, move |w| w.navigate(&url))
                });
                // No bezel: a pill comes up behind the button under the pointer; the content keeps clear of its ends.
                // The cell keeps ~3 pt after a title of its own: the room after it is that much less.
                let button = ui::inset_button(
                    self.mtm,
                    &b.title,
                    BAR_BUTTON_PAD,
                    BAR_BUTTON_PAD - BAR_TITLE_MARGIN,
                );
                // The title in the label colour, as the page's text (a borderless button's own is greyed).
                button.setContentTintColor(Some(&NSColor::labelColor()));
                unsafe {
                    button.setTarget(Some(&target));
                    button.setAction(Some(Target::selector()));
                }
                button.setToolTip(Some(&NSString::from_str(&b.url)));
                button.setFont(Some(&NSFont::systemFontOfSize(12.0)));
                // The site's icon before the title (a globe until it is known), at 16 pt.
                button.setImage(Some(&bar_icon(&b.url)));
                button.setImagePosition(objc2_app_kit::NSCellImagePosition::ImageLeading);
                button.setImageScaling(objc2_app_kit::NSImageScaling::ScaleProportionallyDown);
                if let Some(cell) = button.cell() {
                    cell.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
                }
                let plate = ui::hover_plate(self.mtm, &button, true);
                parent.addSubview(&plate);
                parent.addSubview(&button);
                BarButton {
                    button,
                    _target: target,
                    plate,
                }
            })
            .collect()
    }

    /// Tells the tabs here that show the browser's own page `name` that what it lists changed elsewhere: the page
    /// hears a `pw-changed` event on its document and reads its list again.
    pub fn tell_own_pages(&self, name: &str) {
        for entry in self.tabs.values() {
            if let Some(page) = &entry.page
                && page
                    .url()
                    .is_some_and(|u| crate::internal_pages::page_name(&u) == Some(name))
            {
                page.call_isolated(
                    "document.dispatchEvent(new CustomEvent('pw-changed')); return 1;",
                    |_| {},
                );
            }
        }
    }

    /// Lays the bookmarks bar's buttons out from its leading edge: each as wide as its icon and title with a little
    /// room at both ends (its cell keeps that room, a long title is cut inside it), its pill behind it; a button that
    /// doesn't fit is hidden.
    fn place_bar_buttons(&self, bar_w: f64, bar_h: f64) {
        let h = BAR_BUTTON_HEIGHT;
        // The other bookmarks' button at the end; the bar's own fill the room before it.
        let mut room = bar_w;
        let other = &self.other_bookmarks;
        if !other.button.isHidden() {
            let w = other
                .button
                .cell()
                .map_or(h, |c| c.cellSize().width)
                .clamp(h, 180.0);
            let frame = ui::rect(bar_w - w - 2.0, (bar_h - h) / 2.0, w, h);
            other.button.setFrame(frame);
            other.plate.setFrame(frame);
            room = bar_w - w - 8.0;
        }
        let bar_w = room;
        let mut x = 2.0;
        for item in &self.bar_buttons {
            let w = item
                .button
                .cell()
                .map_or(h, |c| c.cellSize().width)
                .clamp(h, 180.0);
            let frame = ui::rect(x, (bar_h - h) / 2.0, w, h);
            let hidden = x + w > bar_w;
            item.button.setFrame(frame);
            item.button.setHidden(hidden);
            item.plate.setFrame(frame);
            item.plate.setHidden(hidden);
            x += w + 2.0;
        }
    }

    /// Shows the active tab's first pending JS dialog in the content area, or hides the panel.
    fn refresh_dialog(&mut self) {
        let current = self
            .model
            .active()
            .and_then(|id| self.tabs.get(&id))
            .and_then(|e| match e.pending.front() {
                Some(Pending::Dialog(d)) => Some(d.clone()),
                _ => None,
            });
        let Some(d) = current else {
            self.dialog.view.setHidden(true);
            self.dialog_shown = None;
            return;
        };
        let ptr = Rc::as_ptr(&d);
        if self.dialog_shown == Some(ptr) {
            return;
        }
        self.dialog_shown = Some(ptr);
        self.dialog
            .message
            .setStringValue(&NSString::from_str(&d.message));
        let prompt = d.kind == DialogKind::Prompt;
        self.dialog.input.setHidden(!prompt);
        self.dialog
            .input
            .setStringValue(&NSString::from_str(&d.default_text));
        self.dialog.cancel.setHidden(d.kind == DialogKind::Alert);
        let (ok, cancel) = if d.kind == DialogKind::Permission {
            (pw_i18n::PERMISSION_ALLOW(), pw_i18n::PERMISSION_DENY())
        } else {
            (pw_i18n::DIALOG_OK(), pw_i18n::DIALOG_CANCEL())
        };
        // A site's permission question is a card: its symbol, a title, the question, and where to change it later.
        let capture = d.permission.as_ref().map(|(_, c)| *c);
        self.dialog.permission.set(capture.is_some());
        // Allow stands out on the card, even before the window is key; JS dialogs keep the plain buttons.
        self.dialog.ok.setBezelColor(
            capture
                .is_some()
                .then(NSColor::controlAccentColor)
                .as_deref(),
        );
        if let Some(c) = capture {
            self.dialog
                .title
                .setStringValue(&NSString::from_str(c.title()));
            self.dialog
                .icon
                .setImage(ui::symbol(c.symbol(), c.title()).as_deref());
        }
        self.dialog.ok.setTitle(&NSString::from_str(ok));
        self.dialog.cancel.setTitle(&NSString::from_str(cancel));
        self.dialog.view.setHidden(false);
        // Its height follows what it shows now (a card, a prompt's field): the window lays it out again.
        self.layout();
        let focus: &NSView = if prompt {
            &self.dialog.input
        } else {
            &self.dialog.ok
        };
        self.window.makeFirstResponder(Some(focus));
    }

    /// The dialog a tab is waiting on: `(kind, message, default text)`.
    pub fn pending_dialog(&self, tab: TabId) -> Option<(&'static str, String, String)> {
        match self.tabs.get(&tab)?.pending.front()? {
            Pending::Dialog(d) => Some((
                dialog_kind(d.kind),
                d.message.clone(),
                d.default_text.clone(),
            )),
            Pending::Files(_) => None,
        }
    }

    /// Whether a tab waits on a file chooser (`<input type=file>`): `Some(allows multiple)`.
    pub fn pending_files(&self, tab: TabId) -> Option<bool> {
        match self.tabs.get(&tab)?.pending.front()? {
            Pending::Files(f) => Some(f.multiple),
            Pending::Dialog(_) => None,
        }
    }

    /// Answers a tab's front file chooser for an agent (empty = cancel); false if there is none.
    pub fn answer_tab_files(&mut self, tab: TabId, paths: &[std::path::PathBuf]) -> bool {
        let Some(entry) = self.tabs.get_mut(&tab) else {
            return false;
        };
        if !matches!(entry.pending.front(), Some(Pending::Files(_))) {
            return false;
        }
        if let Some(Pending::Files(f)) = entry.pending.pop_front() {
            f.answer(paths);
        }
        self.refresh_all();
        true
    }

    /// Answers a tab's front dialog for an agent; false if there is none.
    pub fn open_tab_dialog(&self, tab: TabId) -> Option<(crate::requests::DialogKind, String)> {
        match self.tabs.get(&tab)?.pending.front() {
            Some(Pending::Dialog(d)) => Some((d.kind, d.message.clone())),
            _ => None,
        }
    }

    pub fn answer_tab_dialog(&mut self, tab: TabId, accepted: bool, text: Option<&str>) -> bool {
        let Some(entry) = self.tabs.get_mut(&tab) else {
            return false;
        };
        if !matches!(entry.pending.front(), Some(Pending::Dialog(_))) {
            return false;
        }
        if let Some(Pending::Dialog(d)) = entry.pending.pop_front() {
            d.answer(accepted, text);
        }
        if self.dialog_shown.is_some() && self.model.active() == Some(tab) {
            self.dialog_shown = None;
        }
        self.refresh_all();
        true
    }

    fn answer_dialog(&mut self, accepted: bool) {
        let Some(active) = self.model.active() else {
            return;
        };
        let text = self.dialog.input.stringValue().to_string();
        if let Some(entry) = self.tabs.get_mut(&active)
            && matches!(entry.pending.front(), Some(Pending::Dialog(_)))
            && let Some(Pending::Dialog(d)) = entry.pending.pop_front()
        {
            match &d.permission {
                Some((origin, capture)) if self.config.private => {
                    self.private_permissions
                        .insert((origin.clone(), *capture), accepted);
                    d.answer_once(accepted);
                }
                _ => d.answer(accepted, Some(&text)),
            }
        }
        self.dialog_shown = None;
        self.refresh_all();
        if let Some(p) = self.active_page() {
            self.focus_page(p.webview());
        }
    }

    fn confirm_external(&mut self, url: String) {
        requests::log(format!("external_url:{url}"));
        if let Some(policy) = requests::auto_policy() {
            if policy.open_external {
                open_external(&url);
            }
            return;
        }
        let alert = objc2_app_kit::NSAlert::new(self.mtm);
        alert.setMessageText(&NSString::from_str(pw_i18n::EXTERNAL_TITLE()));
        alert.setInformativeText(&NSString::from_str(&pw_i18n::fill(
            pw_i18n::EXTERNAL_MESSAGE(),
            &[("url", &url)],
        )));
        alert.addButtonWithTitle(&NSString::from_str(pw_i18n::EXTERNAL_OPEN()));
        alert.addButtonWithTitle(&NSString::from_str(pw_i18n::DIALOG_CANCEL()));
        let block = RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
            if response == objc2_app_kit::NSAlertFirstButtonReturn {
                open_external(&url);
            }
        });
        alert.beginSheetModalForWindow_completionHandler(&self.window, Some(&block));
    }

    pub fn select_relative(&mut self, offset: isize) {
        if self.model.select_relative(offset).is_some() {
            self.refresh_all();
        }
    }

    pub fn select_number(&mut self, n: usize) {
        if self.model.select_number(n).is_some() {
            self.refresh_all();
        }
    }

    pub fn close_active_tab(&mut self) {
        if let Some(id) = self.model.active() {
            self.close_tab(id);
        }
    }

    /// The page menu's "Search with Google": a Google search for the page's selection (text in a field, or in a
    /// same-origin frame, too) in a new tab next to this one.
    pub fn search_selection(&self) {
        let Some(page) = self.active_page() else {
            return;
        };
        let me = self.me.clone();
        page.call_isolated(SELECTION_JS, move |text| {
            let Ok(text) = text else { return };
            // Lines and runs of spaces become one space; a long selection is cut.
            let query: String = text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .take(SEARCH_SELECTION_MAX)
                .collect();
            if query.is_empty() {
                return;
            }
            // Out of WebKit's callback first.
            defer(move || with(&me, move |w| w.open_search(&query)));
        });
    }

    fn open_search(&mut self, query: &str) {
        // Test builds can point it at a fixture (`PUROWSER_TEST_SEARCH`, with `{query}`).
        let fixture = if cfg!(feature = "test-hooks") {
            std::env::var("PUROWSER_TEST_SEARCH").ok()
        } else {
            None
        };
        let template = fixture.unwrap_or_else(|| input::DEFAULT_SEARCH.to_string());
        let url = template.replace("{query}", &input::percent_encode(query));
        let from = self.model.active();
        let new = self.open_tab(Owner::Human, Some(&url), true);
        if let Some(i) = from.and_then(|id| self.model.index_of(id)) {
            self.model.move_tab(new, i + 1);
            self.refresh_all();
        }
    }

    /// ⌘F: the find bar over the page, its field focused (built the first time). An earlier search runs again.
    pub fn show_find(&mut self) {
        // Finding moves an agent's page (it scrolls to the match): not while the agent works there.
        if self.refuse_if_locked() {
            return;
        }
        if self.find_bar.is_none() {
            let me = self.me.clone();
            let bar = crate::find_bar::FindBar::new(
                self.mtm,
                Rc::new(move |e| {
                    let me = me.clone();
                    // Out of the field's callback first.
                    defer(move || with(&me, move |w| w.on_find(e)));
                }),
            );
            self.content.addSubview(&bar.view);
            self.find_bar = Some(bar);
        }
        self.find_tab = self.model.active();
        self.layout_content();
        if let Some(bar) = &self.find_bar {
            if bar.text() != self.find_query {
                bar.set_text(&self.find_query);
            }
            bar.open();
        }
        if !self.find_query.is_empty() {
            self.search_page(false);
        }
    }

    /// ⌘G / ⇧⌘G (and Return / ⇧Return in the bar): the next or previous match; opens the bar when it is closed.
    pub fn find_step(&mut self, backwards: bool) {
        if self.refuse_if_locked() {
            return;
        }
        if !self.find_bar.as_ref().is_some_and(|b| b.is_open()) {
            if self.find_query.is_empty() {
                return self.show_find();
            }
            self.show_find();
            if !backwards {
                return;
            }
        }
        if !self.find_query.is_empty() {
            self.search_page(backwards);
        }
    }

    /// ⌘E: the selection becomes what Find searches for (the bar stays as it is).
    pub fn use_selection_for_find(&mut self) {
        if self.refuse_if_locked() {
            return;
        }
        let Some(page) = self.active_page() else {
            return;
        };
        let me = self.me.clone();
        page.call_isolated(SELECTION_JS, move |text| {
            let Ok(text) = text else { return };
            let query = text.split_whitespace().collect::<Vec<_>>().join(" ");
            if query.is_empty() {
                return;
            }
            defer(move || {
                with(&me, move |w| {
                    if let Some(bar) = &w.find_bar {
                        bar.set_text(&query);
                    }
                    w.find_query = query;
                })
            });
        });
    }

    fn on_find(&mut self, event: crate::find_bar::FindEvent) {
        use crate::find_bar::FindEvent;
        match event {
            FindEvent::Changed(text) => {
                self.find_query = text;
                if self.find_query.is_empty() {
                    if let Some(p) = self.active_page() {
                        crate::find_bar::clear(p.webview());
                    }
                    if let Some(bar) = &self.find_bar {
                        bar.show(None);
                    }
                } else {
                    self.search_page(false);
                }
            }
            FindEvent::Next => self.find_step(false),
            FindEvent::Previous => self.find_step(true),
            FindEvent::Close => {
                self.close_find_bar();
                if let Some(p) = self.active_page() {
                    self.focus_page(p.webview());
                }
            }
        }
    }

    fn search_page(&mut self, backwards: bool) {
        self.find_tab = self.model.active();
        if let Some(p) = self.active_page() {
            crate::find_bar::search(self.mtm, p.webview(), &self.find_query, backwards);
        }
    }

    /// Closes the find bar and clears the highlights in the tab it searched.
    fn close_find_bar(&mut self) {
        if let Some(bar) = &self.find_bar {
            bar.close();
        }
        if let Some(p) = self.find_tab.and_then(|t| self.page_of(t)) {
            crate::find_bar::clear(p.webview());
        }
    }

    /// A search's result, from the page whose web view is at `key`: shown when that page is the one searched.
    pub fn find_result(&self, key: usize, found: crate::find_bar::Found) {
        let Some(bar) = self.find_bar.as_ref().filter(|b| b.is_open()) else {
            return;
        };
        if let Some(p) = self.find_tab.and_then(|t| self.page_of(t))
            && p.webview() as *const WKWebView as usize == key
        {
            bar.show(Some(found));
        }
    }

    /// Types into the find bar as the user would (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn type_find(&mut self, text: &str) {
        if let Some(bar) = &self.find_bar {
            bar.set_text(text);
        }
        self.on_find(crate::find_bar::FindEvent::Changed(text.to_string()));
    }

    /// Escape in the find bar (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn close_find_from_hooks(&mut self) {
        self.on_find(crate::find_bar::FindEvent::Close);
    }

    /// The find bar: open, its text, its count (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn find_state(&self) -> (bool, String, String) {
        match &self.find_bar {
            Some(b) => (b.is_open(), b.text(), b.count_text()),
            None => (false, String::new(), String::new()),
        }
    }

    pub fn active_page(&self) -> Option<Rc<Page>> {
        self.tabs.get(&self.model.active()?)?.page.clone()
    }

    /// Creates a page for a tab. `configuration` is set for popups (WebKit requires its own configuration).
    fn make_page(&self, tab: TabId, configuration: Option<&WKWebViewConfiguration>) -> Rc<Page> {
        let weak = self.me.clone();
        let sink = Rc::new(move |event: PageEvent| {
            // Never touch window state from inside a WebKit callback.
            let weak = weak.clone();
            defer(move || with(&weak, move |w| w.on_page_event(tab, event)));
        });
        let page = match configuration {
            Some(c) => {
                // A popup's configuration comes from WebKit with its opener's script controller: the scripts this
                // page puts there (a held tab's media hold) ran in the opener's next pages, and its script messages
                // went to this page. A controller of its own keeps the two apart.
                unsafe {
                    c.setUserContentController(&objc2_web_kit::WKUserContentController::new(
                        self.mtm,
                    ));
                }
                Page::with_configuration(self.mtm, c, sink)
            }
            None => Page::new(self.mtm, &self.config, sink),
        };
        // The user's pages can be inspected when they allowed it (View → Developer); debug builds always.
        if !self.is_agent_tab(tab) && crate::app::web_inspector_allowed() {
            page.set_inspectable(true);
        }
        // The user's passwords are saved and filled on their tabs only; an agent's never runs the script.
        // Not in a private window unless the user asked for it in Settings (D-43).
        if !self.is_agent_tab(tab)
            && !crate::app::headless()
            && (!self.config.private || crate::app::private_passwords())
        {
            page.enable_passwords();
        }
        // Web notifications: the provider goes on the page's web context, once per context.
        crate::notifications::install(page.webview());
        // Known to the network proxy before its first request leaves.
        let owner = match self.model.get(tab).map(|t| &t.owner) {
            Some(Owner::Agent(a)) => Some(a.clone()),
            _ => None,
        };
        // An agent's tab follows the session's resource policy.
        if owner.is_some()
            && let Some(rules) = crate::resources::current()
        {
            page.set_content_rules(Some(&rules));
        }
        // What an agent's tab downloads goes to the agent's own folder, never the user's Downloads. Its page keeps the
        // system's appearance whatever theme the user picks.
        if let Some(agent) = &owner {
            page.webview()
                .setAppearance(crate::theme::agent_appearance().as_deref());
            page.set_downloads_dir(Some(crate::requests::agent_assets_dir(agent)));
            page.set_agent(true);
            page.track_activity();
        }
        // An agent's tab starts muted (it plays in the background, unseen); the user can unmute it. Otherwise the
        // tab's own setting.
        if self.tabs.get(&tab).map_or(owner.is_some(), |e| e.muted) {
            page.set_muted(true);
        }
        crate::net::page_seen(
            page.webview() as *const _ as usize,
            crate::control::page_id(self.id, tab),
            owner,
            None,
            None,
        );
        // Every live page sits in the content view from the start, hidden unless its tab is active: a WKWebView
        // that was never in a window does not load network content at all, which breaks background tabs.
        let wv = page.webview();
        wv.setHidden(true);
        wv.setFrame(self.content.bounds());
        wv.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        if self.is_agent_tab(tab) || crate::app::background_mode() {
            // Agents' pages must not be throttled while nobody looks at them. Nor may the pages of a window
            // nobody is meant to look at (a headless host, an automated run): once other windows cover it entirely
            // it counts as occluded, its pages as hidden, and WebKit then throttles them and holds back their
            // camera and microphone requests until they are shown again (IT-273).
            page.keep_running_when_occluded();
        }
        // The user's tab opened behind the one they look at: it loads, but its media waits until they first go to
        // it. Never an agent's page (it works unseen, as a person's), nor in a window nobody looks at.
        if !self.is_agent_tab(tab) && holds_background_media() && self.active_tab() != Some(tab) {
            page.hold_media_until_shown();
        }
        if self.is_agent_tab(tab) {
            self.park(wv, tab);
        } else {
            self.content.addSubview_positioned_relativeTo(
                wv,
                objc2_app_kit::NSWindowOrderingMode::Below,
                None,
            );
        }
        let weak = self.me.clone();
        let mtm = self.mtm;
        page.set_popup_hook(Box::new(move |configuration| {
            // Synchronous: WebKit needs the new WKWebView now. Blocks the popup if the window is busy.
            let rc = weak.upgrade()?;
            let mut w = rc.try_borrow_mut().ok()?;
            let _ = mtm;
            w.open_popup(tab, &configuration)
        }));
        Rc::new(page)
    }

    fn open_popup(
        &mut self,
        opener: TabId,
        configuration: &WKWebViewConfiguration,
    ) -> Option<Retained<WKWebView>> {
        let owner = self.model.get(opener)?.owner.clone();
        let behind = self
            .page_of(opener)
            .is_some_and(|p| crate::webview::take_background_popup(p.webview()));
        // It comes to the front from the tab in front only: what an agent's page opens while the user reads another one
        // doesn't take that from them.
        let foreground = !behind && self.model.active() == Some(opener);
        let id = self
            .model
            .open(owner, Some(opener), Placement::AfterOpener, foreground);
        let page = self.make_page(id, Some(configuration));
        let webview = page.webview().retain();
        self.tabs
            .insert(id, TabEntry::new(Some(page), Overlay::None, true));
        if let Some(Owner::Agent(agent)) = self.model.get(id).map(|t| t.owner.clone()) {
            let opener = crate::control::page_id(self.id, opener).0;
            let page = crate::control::page_id(self.id, id);
            crate::events::publish(
                &agent,
                page,
                "page.open",
                serde_json::json!({ "opener": opener }),
            );
        }
        // Defer the UI refresh: we're inside WebKit's createWebView callback.
        let weak = self.me.clone();
        defer(move || with(&weak, |w| w.refresh_all()));
        Some(webview)
    }

    fn open_in_new_tab(&mut self, opener: TabId, url: &str, background: bool) {
        // A web page's link never opens the browser's own pages, even in a new tab.
        if crate::internal_pages::is_internal(url) {
            return;
        }
        let owner = self
            .model
            .get(opener)
            .map(|t| t.owner.clone())
            .unwrap_or(Owner::Human);
        let id = self
            .model
            .open(owner, Some(opener), Placement::AfterOpener, !background);
        let page = self.make_page(id, None);
        page.load_url(url);
        self.tabs
            .insert(id, TabEntry::new(Some(page), Overlay::None, true));
        self.refresh_all();
    }

    // ── Navigation ──────────────────────────────────────────────────────────────────────────────────────────────

    /// Navigates the active tab to what the user typed (URL or search).
    pub fn navigate(&mut self, text: &str) {
        let Some(resolved) = input::resolve(text, input::DEFAULT_SEARCH) else {
            return;
        };
        self.go_to(resolved);
    }

    /// The shown tab to an address (what was typed, resolved; or one of the browser's own).
    fn go_to(&mut self, resolved: input::Resolved) {
        if self.refuse_if_locked() {
            self.address.revert();
            return;
        }
        if crate::internal_pages::is_internal(resolved.url())
            && let Some((from, _)) = self.active_url_title()
            && !crate::internal_pages::is_internal(&from)
        {
            crate::internal_workflows::came_from(&from);
        }
        // A private window keeps nothing of the browser's own to show (D-43): its pages open in a normal window.
        if self.is_private() && crate::internal_pages::is_internal(resolved.url()) {
            self.address.revert();
            let (mtm, url) = (self.mtm, resolved.url().to_string());
            defer(move || crate::app::show_internal_page(mtm, &url));
            return;
        }
        let Some(active) = self.model.active() else {
            return;
        };
        let page = match self.tabs.get(&active).and_then(|t| t.page.clone()) {
            Some(p) => p,
            None => {
                let p = self.make_page(active, None);
                if let Some(entry) = self.tabs.get_mut(&active) {
                    entry.page = Some(p.clone());
                }
                p
            }
        };
        if let Some(entry) = self.tabs.get_mut(&active) {
            entry.overlay = Overlay::None;
            entry.loading = true;
        }
        page.load_url(resolved.url());
        self.focus_page(page.webview());
        self.refresh_all();
    }

    pub fn go_back(&mut self) {
        if self.refuse_if_locked() {
            return;
        }
        // From the screen of a page that didn't open, to the page that lies under it, as it was left. (What the field
        // shows is set before it is left: one still being edited keeps what was typed in it.)
        let uncovered = self.model.active().is_some_and(|t| self.uncover(t));
        self.leave_address();
        if let Some(p) = self.active_page() {
            if uncovered {
                self.focus_page(p.webview());
            } else {
                p.go_back();
            }
        }
    }

    /// Takes the screen of a page that didn't open away from the page under it: Back goes to that page, or an agent goes
    /// on in it, and the user sees it do so. False: there is no such screen, or no page under it.
    pub fn uncover(&mut self, tab: TabId) -> bool {
        let entry = self.tabs.get_mut(&tab).filter(|e| e.covers_a_page());
        let Some(entry) = entry else { return false };
        entry.overlay = Overlay::None;
        self.refresh_all();
        true
    }

    pub fn go_forward(&mut self) {
        if self.refuse_if_locked() {
            return;
        }
        self.leave_address();
        if let Some(p) = self.active_page() {
            p.go_forward();
        }
    }

    /// The menu behind the back (or forward) button: the active tab's pages that way, nearest first, each by its
    /// title (its address when it has none); picking one goes there. None on an agent's page the user hasn't taken.
    pub fn history_menu(&self, back: bool) -> Option<Retained<objc2_app_kit::NSMenu>> {
        if self.active_locked() {
            return None;
        }
        let page = self.active_page()?;
        let items = page.history(back, HISTORY_MENU_ITEMS);
        let covered = self
            .model
            .active()
            .and_then(|t| self.tabs.get(&t))
            .is_some_and(|e| back && e.covers_a_page());
        if items.is_empty() && !covered {
            return None;
        }
        let name = |title: String, url: Option<String>| {
            let name = match title.trim().is_empty() {
                true => url.unwrap_or_default(),
                false => title,
            };
            let name = ui::one_line(&name);
            match name.chars().count() > 72 {
                true => name.chars().take(71).collect::<String>() + "…",
                false => name,
            }
        };
        let menu = objc2_app_kit::NSMenu::new(self.mtm);
        if covered {
            let weak = self.me.clone();
            let title = name(page.title(), page.url());
            menu.addItem(&ui::menu_item(self.mtm, &title, move || {
                with(&weak, |w| w.go_back());
            }));
        }
        for item in items {
            let title = name(
                unsafe { item.title() }.map_or_else(String::new, |t| t.to_string()),
                unsafe { item.URL() }
                    .absoluteString()
                    .map(|u| u.to_string()),
            );
            let weak = self.me.clone();
            let entry = ui::menu_item(self.mtm, &title, move || {
                let item = item.clone();
                with(&weak, move |w| w.go_to_history(&item));
            });
            menu.addItem(&entry);
        }
        Some(menu)
    }

    /// A page picked from the back or forward menu.
    fn go_to_history(&mut self, item: &objc2_web_kit::WKBackForwardListItem) {
        if self.refuse_if_locked() {
            return;
        }
        self.leave_address();
        if let Some(p) = self.active_page() {
            p.go_to(item);
        }
    }

    /// The user asked for a reload, or for back or forward: the address field stops being edited, shows the page's
    /// URL again (it follows the page from here) and the page takes the keyboard.
    fn leave_address(&self) {
        if !self.address.is_editing() {
            return;
        }
        self.address.revert();
        if let Some(p) = self.active_page() {
            self.focus_page(p.webview());
        }
    }

    pub fn reload_or_stop(&mut self) {
        if self.refuse_if_locked() {
            return;
        }
        let Some(p) = self.active_page() else { return };
        // Kept in the log: a press that seemed to do nothing can be told from one that never arrived.
        crate::log::log(format!(
            "reload button: tab {} {}",
            self.model.active().map_or(0, |t| t.0),
            if p.is_loading() {
                "stops the load"
            } else {
                "reloads"
            }
        ));
        if p.is_loading() {
            self.stop()
        } else {
            self.reload()
        }
    }

    /// The user's reload (toolbar, ⌘R, an overlay's button): the address field shows the page again.
    pub fn reload(&mut self) {
        if self.refuse_if_locked() {
            return;
        }
        // The game in place of a page that couldn't be reached, while the Mac is on no network: nothing to try yet
        // (a try that failed again would put the address in the tab's history a second time).
        if self
            .active_page()
            .is_some_and(|p| crate::internal_pages::shows_game(p.webview()))
            && !crate::online::on_a_network()
        {
            return;
        }
        self.leave_address();
        // The page that didn't open is tried again, not the one that lies under the screen that says so.
        if self.try_failed_again() {
            return;
        }
        // A page known not to answer can't take a reload (its process is stuck): its process is restarted instead.
        if let Some(active) = self.model.active()
            && (self.hung == Some(active)
                || self
                    .tabs
                    .get(&active)
                    .is_some_and(|e| e.stuck_since.is_some()))
        {
            crate::log::log(format!(
                "tab {}: reloaded while not responding, restarting the page",
                active.0
            ));
            self.hung = None;
            self.restart_page(active, true);
            self.refresh_hang_bar();
            return;
        }
        self.reload_page();
        // A page whose process is stuck never reloads: asked whether it still answers.
        self.ping_active();
    }

    /// Loads the address that didn't open once more (what a form sent there isn't sent again). False: no page of the
    /// shown tab failed to open.
    fn try_failed_again(&mut self) -> bool {
        let entry = self.model.active().and_then(|t| self.tabs.get_mut(&t));
        let Some(entry) = entry else { return false };
        let (Some(url), Some(page)) = (
            entry.failed_address().map(str::to_string),
            entry.page.clone(),
        ) else {
            return false;
        };
        entry.overlay = Overlay::None;
        entry.loading = true;
        page.load_url(&url);
        self.focus_page(page.webview());
        self.refresh_all();
        true
    }

    /// Puts the shown page's view back where the layout has it. The docked Web Inspector takes part of the page
    /// area by resizing the page's view itself, and is trusted to give it back when it closes; when it doesn't, the
    /// freed part stays empty. So whenever the user acts in the window and no inspector shows, the view is checked
    /// against the layout, and anything the inspector left in the content area is taken out.
    pub fn mend_page_area(&self) {
        let Some(tab) = self.shown_page.filter(|t| self.glass_tab != Some(*t)) else {
            return;
        };
        let Some(page) = self.tabs.get(&tab).and_then(|e| e.page.clone()) else {
            return;
        };
        let wv = page.webview();
        if !self.in_content(wv) || page.inspector_state().0 {
            return;
        }
        for view in self.content.subviews().iter() {
            let class = view.class().name().to_string_lossy().into_owned();
            if class.contains("WKInspector") {
                crate::log::log(format!(
                    "tab {}: a closed inspector's view ({class}) removed",
                    tab.0
                ));
                view.removeFromSuperview();
            }
        }
        let (have, want) = (wv.frame(), self.frame_of_page(tab));
        if have != want {
            crate::log::log(format!(
                "tab {}: the page's view was {}x{} at {},{}; put back to {}x{}",
                tab.0,
                have.size.width,
                have.size.height,
                have.origin.x,
                have.origin.y,
                want.size.width,
                want.size.height
            ));
            wv.setFrame(want);
        }
    }

    /// Asks the shown page whether it still answers: after the user's click or key in the window, or a reload,
    /// never on a timer while all is well. No answer within `HANG_SECS`: the bar. While it shows, the page is asked
    /// again every 2 s, and the bar goes when it answers.
    pub fn ping_active(&mut self) {
        if crate::app::headless() {
            return;
        }
        self.mend_page_area();
        let Some(tab) = self.model.active().filter(|t| !self.is_agent_tab(*t)) else {
            return;
        };
        self.ping(tab);
    }

    fn ping(&mut self, tab: TabId) {
        let Some(entry) = self.tabs.get_mut(&tab) else {
            return;
        };
        let Some(page) = entry.page.clone() else {
            return;
        };
        // One at a time, at most one a second; never while the page waits in its own dialog (an alert or prompt
        // holds its script, so it can't answer).
        let dialog_up = !entry.pending.is_empty()
            || (self.model.active() == Some(tab) && !self.dialog.view.isHidden());
        let recent = entry
            .last_ping
            .is_some_and(|t| t.elapsed().as_secs_f64() < 1.0);
        if entry.ping.is_some() || entry.overlay != Overlay::None || dialog_up || recent {
            return;
        }
        entry.last_ping = Some(Instant::now());
        let n = NEXT_PING.with(|c| {
            let n = c.get() + 1;
            c.set(n);
            n
        });
        entry.ping = Some(n);
        let weak = self.me.clone();
        page.call_isolated("return 1", move |_| {
            with(&weak, move |w| w.pong(tab, n));
        });
        let weak = self.me.clone();
        after(HANG_SECS, move || {
            with(&weak, move |w| {
                // A dialog the page opened meanwhile holds its script: that isn't a hang.
                let dialog_up = w.tabs.get(&tab).is_some_and(|e| !e.pending.is_empty())
                    || (w.model.active() == Some(tab) && !w.dialog.view.isHidden());
                let stuck = !dialog_up && w.tabs.get(&tab).is_some_and(|e| e.ping == Some(n));
                if dialog_up && let Some(e) = w.tabs.get_mut(&tab) {
                    e.ping = None;
                }
                if stuck && let Some(e) = w.tabs.get_mut(&tab) {
                    e.stuck_since.get_or_insert_with(Instant::now);
                }
                if stuck && w.hung != Some(tab) {
                    crate::log::log(format!("tab {}: the page isn't responding", tab.0));
                    // The bar is about the tab the user looks at: a background tab asked because it grows fast
                    // (`enforce_memory_limit`) doesn't take it over (that left the shown tab's Restart Page doing
                    // nothing).
                    if w.model.active() == Some(tab) {
                        w.hung = Some(tab);
                        w.refresh_hang_bar();
                    }
                }
                if stuck {
                    // Asked again (a fresh ping) until it answers or the bar goes.
                    if let Some(e) = w.tabs.get_mut(&tab) {
                        e.ping = None;
                    }
                    let weak = w.me.clone();
                    after(2.0, move || {
                        with(&weak, move |w| {
                            if w.hung == Some(tab) {
                                w.ping(tab);
                            }
                        })
                    });
                }
            })
        });
    }

    fn pong(&mut self, tab: TabId, n: u64) {
        if let Some(e) = self.tabs.get_mut(&tab) {
            e.stuck_since = None;
            if e.ping == Some(n) {
                e.ping = None;
            }
        }
        if self.hung == Some(tab) {
            self.hung = None;
            self.refresh_hang_bar();
        }
    }

    fn refresh_hang_bar(&mut self) {
        let active = self.model.active();
        let shown = match self.hung {
            Some(tab) if Some(tab) == active => {
                let title = self
                    .model
                    .get(tab)
                    .map(|t| t.title.clone())
                    .unwrap_or_default();
                self.hang_bar
                    .label
                    .setStringValue(&NSString::from_str(&pw_i18n::fill(
                        pw_i18n::PAGE_HANG(),
                        &[("title", &title)],
                    )));
                true
            }
            _ => false,
        };
        if self.hang_bar.view.isHidden() == shown {
            self.hang_bar.view.setHidden(!shown);
            self.layout();
        }
    }

    /// Wait: the bar goes (a later click asks again). Restart Page: its process is ended and it loads again. The bar
    /// shows only for the tab the user looks at: that one is restarted, even if it answered a moment ago.
    pub fn answer_hang(&mut self, restart: bool) {
        let shown = (!self.hang_bar.view.isHidden())
            .then(|| self.model.active())
            .flatten();
        let Some(tab) = self.hung.take().or(shown) else {
            return;
        };
        if restart {
            crate::log::log(format!("tab {}: restarting the page", tab.0));
            self.restart_page(tab, true);
        }
        self.refresh_hang_bar();
    }

    /// Ends a tab's web process on purpose. `reload`: the window loads the page again; else the caller does.
    pub fn restart_page(&mut self, tab: TabId, reload: bool) -> bool {
        let Some(entry) = self.tabs.get_mut(&tab) else {
            return false;
        };
        let Some(pid) = entry.page.as_ref().and_then(|p| p.web_process_id()) else {
            return false;
        };
        entry.restarting = Some(reload);
        entry.ping = None;
        unsafe { libc::kill(pid, libc::SIGKILL) == 0 }
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// The hang bar's text while shown.
    pub fn hang_text(&self) -> Option<String> {
        (!self.hang_bar.view.isHidden()).then(|| self.hang_bar.label.stringValue().to_string())
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// Test hooks: stops (`SIGSTOP`) or resumes (`SIGCONT`) a tab's web process, as macOS pausing the app would.
    pub fn signal_page(&self, tab: TabId, stop: bool) -> bool {
        let Some(pid) = self.page_of(tab).and_then(|p| p.web_process_id()) else {
            return false;
        };
        unsafe { libc::kill(pid, if stop { libc::SIGSTOP } else { libc::SIGCONT }) == 0 }
    }

    /// Reloads the active page, leaving the address field as it is (the automatic reload after a crash: the user
    /// may be typing).
    fn reload_page(&mut self) {
        let Some(active) = self.model.active() else {
            return;
        };
        if let Some(entry) = self.tabs.get_mut(&active) {
            entry.overlay = Overlay::None;
        }
        if let Some(p) = self.active_page() {
            // After a crash before commit the web view has no URL and `reload` is a no-op; load the last known URL.
            match p.url() {
                Some(_) => p.reload(),
                None => {
                    let url = self
                        .model
                        .get(active)
                        .map(|t| t.url.clone())
                        .unwrap_or_default();
                    if !url.is_empty() {
                        p.load_url(&url);
                    }
                }
            }
            if let Some(entry) = self.tabs.get_mut(&active) {
                entry.loading = true;
            }
        }
        self.refresh_all();
    }

    pub fn stop(&mut self) {
        if self.refuse_if_locked() {
            return;
        }
        if let Some(p) = self.active_page() {
            p.stop();
        }
        if let Some(entry) = self.model.active().and_then(|id| self.tabs.get_mut(&id)) {
            entry.loading = false;
        }
        self.refresh_all();
    }

    pub fn zoom(&mut self, factor: Option<f64>) {
        // A zoom moves everything on an agent's page under it.
        if self.refuse_if_locked() {
            return;
        }
        if let Some(p) = self.active_page() {
            match factor {
                Some(f) => p.zoom_by(f),
                None => p.reset_zoom(),
            }
        }
    }

    pub fn focus_address(&mut self) {
        self.address.focus();
    }

    // ── Events ──────────────────────────────────────────────────────────────────────────────────────────────────

    /// Test hooks: the tab strip.
    #[cfg(feature = "test-hooks")]
    pub fn tab_strip(&self) -> &TabStrip {
        &self.strip
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// The pointer onto a tab or off it, as the strip reports it.
    pub fn hover_tab(&mut self, tab: Option<TabId>) {
        self.strip.set_hovered(tab);
        self.on_tab_action(TabAction::Hover(tab));
    }

    fn on_tab_action(&mut self, action: TabAction) {
        match action {
            TabAction::Select(id) => self.select_tab(id),
            TabAction::Close(id) => self.close_tab(id),
            TabAction::New => {
                self.open_tab(Owner::Human, None, true);
            }
            TabAction::Zoom => self.window.performZoom(None),
            TabAction::Hover(None) => crate::tab_card::leave(),
            TabAction::Hover(Some(id)) => {
                if let Some(anchor) = self.strip.tab_frame_on_screen(id) {
                    let me = self.me.clone();
                    let place = match self.side {
                        None => crate::tab_card::Place::Below,
                        Some(TabSide::Left) => crate::tab_card::Place::Right,
                        Some(TabSide::Right) => crate::tab_card::Place::Left,
                    };
                    crate::tab_card::hover(self.mtm, &self.window, anchor, place, move || {
                        let w = me.upgrade()?;
                        let w = w.try_borrow().ok()?;
                        w.tab_card_info(id)
                    });
                }
            }
            TabAction::Step(offset) => self.select_relative(offset),
            TabAction::Move(id, to) => {
                self.model.move_tab(id, to);
                self.refresh_all();
            }
            TabAction::MoveToNewWindow(id) => self.move_to_new_window(id),
            TabAction::TearOff(id, at) => self.tear_off(id, at),
            TabAction::OpenDropped(text) => {
                if let Some(r) = input::resolve(&text, input::DEFAULT_SEARCH) {
                    self.open_tab(Owner::Human, Some(r.url()), true);
                }
            }
            TabAction::NewTabRight(id) => {
                let new = self.open_tab(Owner::Human, None, true);
                if let Some(i) = self.model.index_of(id) {
                    self.model.move_tab(new, i + 1);
                    self.refresh_all();
                }
            }
            TabAction::Reload(id) => {
                if self.is_locked(id) {
                    // An agent's page: the user takes it over first.
                    if self.model.active() == Some(id) {
                        self.locked_hint();
                    }
                } else if let Some(p) = self.tabs.get(&id).and_then(|e| e.page.clone()) {
                    p.reload();
                } else {
                    self.select_tab(id);
                }
            }
            TabAction::ShareWithAgent(id, agent) => {
                // The copy stays in the background: it is the agent's, not something the user switches to.
                if let Some(new) = self.fork_tab(id, Owner::Agent(agent.clone())) {
                    let url = self.page_of(new).and_then(|p| p.url()).unwrap_or_default();
                    let page = crate::control::page_id(self.id, new);
                    let data = serde_json::json!({ "shared_by": "user", "url": url });
                    crate::events::publish(&agent, page, "page.shared", data);
                }
            }
            TabAction::Duplicate(id) => {
                let owner = self
                    .model
                    .get(id)
                    .map(|t| t.owner.clone())
                    .unwrap_or(Owner::Human);
                if let Some(new) = self.fork_tab(id, owner) {
                    if let Some(i) = self.model.index_of(id) {
                        self.model.move_tab(new, i + 1);
                    }
                    self.select_tab(new);
                }
            }
            TabAction::TogglePin(id) => {
                let pinned = self.model.get(id).is_some_and(|t| t.pinned);
                if self.model.set_pinned(id, !pinned) {
                    self.refresh_all();
                }
            }
            TabAction::ToggleMute(id) => {
                if let Some(e) = self.tabs.get_mut(&id) {
                    e.muted = !e.muted;
                    if let Some(p) = e.page.as_ref() {
                        p.set_muted(e.muted);
                    }
                }
                self.refresh_all();
            }
            TabAction::CloseOthers(id) => {
                let others: Vec<TabId> = self
                    .model
                    .tabs()
                    .iter()
                    .map(|t| t.id)
                    .filter(|t| *t != id)
                    .collect();
                self.select_tab(id);
                for t in others {
                    self.close_tab(t);
                }
            }
            TabAction::CloseRight(id) => {
                let Some(i) = self.model.index_of(id) else {
                    return;
                };
                let right: Vec<TabId> =
                    self.model.tabs().iter().skip(i + 1).map(|t| t.id).collect();
                for t in right {
                    self.close_tab(t);
                }
            }
            TabAction::ReopenClosed => self.reopen_closed_tab(),
        }
    }

    /// A suggestion's open tab comes to the front. The tab it was picked in goes if it was an empty new tab (nothing
    /// loaded in it yet): it would be left behind, blank.
    fn switch_to_tab(&mut self, tab: TabId) {
        let from = self.model.active().filter(|from| *from != tab);
        self.select_tab(tab);
        let empty = from
            .and_then(|from| self.tabs.get(&from).map(|e| (from, e)))
            .filter(|(_, e)| e.page.is_none() && e.overlay == Overlay::NewTab)
            .map(|(from, _)| from);
        if let Some(from) = empty {
            self.close_tab(from);
        }
    }

    fn on_address(&mut self, event: AddressEvent) {
        match event {
            AddressEvent::Submit(text) => self.navigate(&text),
            AddressEvent::SwitchTab(tab) => self.switch_to_tab(TabId(tab)),
            AddressEvent::FocusChanged => self.address.redraw(),
            // Deferred: the click arrives inside the button's action, with this window borrowed.
            AddressEvent::SiteInfo => {
                let weak = self.me.clone();
                defer(move || with(&weak, |w| w.show_site_panel()));
            }
        }
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn has_sheet(&self) -> bool {
        self.window.attachedSheet().is_some()
    }

    /// The site panel for the active page: security, certificate, permissions.
    pub fn show_site_panel(&self) {
        let Some(page) = self.model.active().and_then(|t| self.page_of(t)) else {
            return;
        };
        let Some(url) = page.url().filter(|u| u.starts_with("http")) else {
            return;
        };
        let secure = Some(page.is_secure());
        let trust = url
            .starts_with("https:")
            .then(|| crate::site_panel::trust_of(page.webview()))
            .flatten();
        crate::site_panel::show(
            self.mtm,
            &self.address.icon_view(),
            &self.window,
            crate::site_panel::SiteInfo {
                url,
                secure,
                trust,
                webview: page.webview().retain(),
            },
        );
    }

    fn overlay_action(&mut self) {
        // Every overlay button means "load again" (error retry, crash reload); the new tab page has none. On a
        // locked agent's tab `reload` shows the hint instead.
        self.reload();
    }

    fn on_page_event(&mut self, tab: TabId, event: PageEvent) {
        if cfg!(debug_assertions) && !matches!(event, PageEvent::StateChanged) {
            eprintln!("[page {}] {event:?}", tab.0);
        }
        // A page going into element full screen: before macOS 26, no top inset of WebKit's guessing there.
        if matches!(event, PageEvent::StateChanged)
            && let Some(page) = self.tabs.get(&tab).and_then(|t| t.page.as_ref())
            && unsafe { page.webview().fullscreenState() }
                == objc2_web_kit::WKFullscreenState::EnteringFullscreen
        {
            keep_full_screen_inset_off(page.webview());
        }
        if let PageEvent::Password(message) = &event {
            return self.on_password_message(tab, message);
        }
        if let PageEvent::Inspected { scrolling } = event {
            return self.on_inspected(tab, scrolling);
        }
        if let PageEvent::LinkHovered(link) = &event {
            match link {
                // The page the user is looking at, their own: an agent's hover is not theirs to be shown.
                Some(link) if self.model.active() == Some(tab) && !self.is_agent_tab(tab) => {
                    self.show_link(tab, link);
                }
                Some(_) => {}
                // Off the link: the strip goes if it was this page's, whichever tab is shown now.
                None => self.link_strip.hide_for(tab),
            }
            return;
        }
        if let PageEvent::IconChanged(href) = &event {
            // The user's tabs only (agents' tabs show no icon), and not a private window's: its icons aren't
            // fetched (the shared URL session would cache them) nor kept. Empty: back to the site's.
            if self.is_agent_tab(tab) || crate::app::headless() || self.config.private {
                return;
            }
            let key = format!("tab:{}:{}", self.id, tab.0);
            crate::favicon::forget(&key);
            let page_url = self
                .model
                .get(tab)
                .map(|t| t.url.clone())
                .unwrap_or_default();
            let Some(entry) = self.tabs.get_mut(&tab) else {
                return;
            };
            // The document's first icon change, soon after it came, to an icon for a color scheme: the site's icon
            // from now on, saved (a site that swaps its icon for dark mode showed the light one or the dark one by
            // which was asked for first). Any other change is the moment's and stays on the tab: an unread badge
            // that came as the page started was kept as the site's icon after it was read.
            let site = (!entry.icon_changed
                && pw_core::page_text::icon_for_color_scheme(href)
                && entry
                    .committed_at
                    .is_some_and(|t| t.elapsed() < SITE_ICON_SWAP))
            .then(|| crate::favicon::key(&page_url))
            .flatten();
            entry.icon_changed = true;
            if href.is_empty() {
                entry.own_icon = None;
                entry.own_icon_href = None;
                self.refresh_all();
            } else {
                entry.own_icon = Some(key.clone());
                entry.own_icon_href = Some(href.clone());
                crate::favicon::fetch_page_icon(key, href, site);
            }
            return;
        }
        // Another document: the page's own icon goes (the site's is shown until it sets one again), and it may be
        // warned about memory again.
        if matches!(event, PageEvent::Committed)
            && let Some(e) = self.tabs.get_mut(&tab)
        {
            e.memory_warned = false;
            if let Some(key) = e.own_icon.take() {
                crate::favicon::forget(&key);
            }
            e.own_icon_href = None;
            e.committed_at = Some(Instant::now());
            e.icon_changed = false;
            e.stuck_since = None;
        }

        self.net_sync(tab);
        if matches!(event, PageEvent::Committed) {
            crate::control::count_commit(&crate::control::page_id(self.id, tab));
            // One of the browser's own pages is never inspectable (not even from another app's developer tools),
            // and an inspector open on the page before goes; leaving it, the user's setting is back.
            if !self.is_agent_tab(tab)
                && let Some(p) = self.tabs.get(&tab).and_then(|e| e.page.clone())
            {
                let own = p.shows_own_page();
                if own {
                    p.close_inspector();
                }
                p.set_inspectable(
                    !own && (crate::app::web_inspector_allowed() || cfg!(debug_assertions)),
                );
            }
            // The woken page is here: what it woke from is no longer what it would go back to.
            if let Some(e) = self.tabs.get_mut(&tab) {
                e.woke_from = None;
            }
        }
        if matches!(
            event,
            PageEvent::Committed | PageEvent::Finished | PageEvent::Dialog(_)
        ) {
            self.inspected_changed(tab, matches!(event, PageEvent::Committed));
        }
        if matches!(event, PageEvent::StateChanged) {
            // (Its address may be another one now.)
            self.tag_past();
        }
        if let Some(Owner::Agent(agent)) = self.model.get(tab).map(|t| t.owner.clone()) {
            if let Some((kind, data)) = agent_event(&event) {
                crate::events::publish(&agent, crate::control::page_id(self.id, tab), kind, data);
            }
            // CAPTCHA / 2FA checks are looked for on every load of an agent's page.
            if matches!(event, PageEvent::Finished) {
                crate::control::on_agent_load(agent, crate::control::page_id(self.id, tab));
            }
        }
        let Some(entry) = self.tabs.get_mut(&tab) else {
            return;
        };
        let kind = match &event {
            PageEvent::Committed => Some("committed"),
            PageEvent::Finished => Some("finished"),
            PageEvent::Failed { .. } => Some("failed"),
            PageEvent::ContentProcessTerminated => Some("crashed"),
            PageEvent::Dialog(_) => Some("dialog"),
            PageEvent::FileChooser(_) => Some("file_chooser"),
            PageEvent::DownloadStarted { .. } => Some("download_started"),
            PageEvent::DownloadFinished { .. } => Some("download_finished"),
            PageEvent::DownloadFailed { .. } => Some("download_failed"),
            PageEvent::ExternalUrl { .. } => Some("external_url"),
            _ => None,
        };
        if let Some(kind) = kind {
            entry.record(kind);
        }
        match event {
            PageEvent::Observed(_)
            | PageEvent::Password(_)
            | PageEvent::IconChanged(_)
            | PageEvent::Inspected { .. }
            | PageEvent::LinkHovered(_) => {}
            PageEvent::Recorded(json) => {
                if let Some(r) = entry.recording.as_mut().filter(|r| r.active)
                    && let Ok(v) = pw_protocol::js::from_js(&json)
                {
                    r.entries.push(v);
                }
            }
            PageEvent::StateChanged => {
                // The icon as soon as the head is in (a title means it is), not at the end of the load. The user's
                // tabs only: agents' tabs never show one.
                if let Some(page) = entry.page.clone()
                    && !self.config.private
                    && self.model.get(tab).is_some_and(|t| t.owner == Owner::Human)
                    && page.url().is_some_and(|u| crate::favicon::wanted(&u))
                    && !page.title().is_empty()
                {
                    fetch_favicon(&page);
                }
            }
            PageEvent::Started => {
                entry.loading = true;
            }
            PageEvent::Committed => {
                // A private window's pages are in no list of the profile's: not its origins, not its history
                // (D-43).
                // Nor the game shown in place of a page that couldn't be reached: nothing of the site came.
                if let Some(url) = entry
                    .page
                    .as_ref()
                    .filter(|p| !crate::internal_pages::shows_game(p.webview()))
                    .and_then(|p| p.url())
                    .filter(|_| !self.config.private)
                {
                    crate::app::with_state(|s| {
                        if s.origins.record(&url) {
                            s.origins_dirty = true;
                        }
                    });
                    // A visit counts once the page commits, as in other browsers (leaving before it finished
                    // loading still leaves it in the history); its title follows when the page reports it. Agent
                    // tabs never write to the human's history.
                    if self.model.get(tab).is_some_and(|t| t.owner == Owner::Human) {
                        let title = entry.page.as_ref().map(|p| p.title()).unwrap_or_default();
                        crate::app::record_visit(&url, &title);
                    }
                }
                if matches!(
                    entry.overlay,
                    Overlay::Error { .. }
                        | Overlay::Crashed
                        | Overlay::MemoryLimit
                        | Overlay::NewTab
                ) {
                    entry.overlay = Overlay::None;
                }
            }
            PageEvent::Finished => {
                entry.loading = false;
                // The title known when the page finished (the visit was recorded at its commit).
                if self.model.get(tab).is_some_and(|t| t.owner == Owner::Human)
                    && !self.config.private
                    && let Some(page) = entry.page.as_ref()
                    && let Some(url) = page.url()
                {
                    crate::app::history_title(&url, &page.title());
                }
                if let Some(page) = entry.page.clone()
                    && self.model.get(tab).is_some_and(|t| t.owner == Owner::Human)
                {
                    fetch_favicon(&page);
                }
            }
            PageEvent::Cancelled => {
                entry.loading = false;
            }
            PageEvent::Failed {
                code,
                message,
                url,
                answered,
            } => {
                entry.loading = false;
                // The game took the page's place, at its address (no connection): no error screen over it.
                if entry
                    .page
                    .as_ref()
                    .is_some_and(|p| crate::internal_pages::shows_game(p.webview()))
                {
                    return self.refresh_all();
                }
                // The event's own words are the protocol's; these are the user's.
                let message = answered.map_or(message, |status| {
                    pw_i18n::fill(
                        pw_i18n::PAGE_ERROR_ANSWERED(),
                        &[("status", &status.to_string())],
                    )
                });
                let message = match &url {
                    Some(url) => format!("{message}\n{url}"),
                    None => message,
                };
                if cfg!(debug_assertions) {
                    eprintln!("[page {}] load failed ({code})", tab.0);
                }
                entry.overlay = Overlay::Error { message, url };
            }
            PageEvent::ContentProcessTerminated => {
                crate::log::log(format!("tab {}: web content process terminated", tab.0));
                crate::control::page_crashed(&crate::control::page_id(self.id, tab));
                entry.loading = false;
                entry.ping = None;
                if let Some(reload) = entry.restarting.take() {
                    // Restarted on purpose: no crash overlay; the window loads it again unless the caller does.
                    entry.overlay = Overlay::None;
                    if !reload {
                        self.refresh_all();
                        return;
                    }
                    let weak = self.me.clone();
                    defer(move || {
                        with(&weak, move |w| {
                            // The bar is on the shown tab; a dead page has no URL, so its last one loads.
                            if w.model.active() == Some(tab) {
                                w.reload_page();
                            }
                            w.refresh_all();
                        })
                    });
                    return;
                }
                if std::mem::take(&mut entry.killed_for_memory) {
                    entry.overlay = Overlay::MemoryLimit;
                    self.refresh_all();
                    return;
                }
                entry.overlay = Overlay::Crashed;
                // The active tab reloads by itself once; a second crash within CRASH_RETRY keeps the overlay.
                let recent = entry
                    .last_auto_retry
                    .is_some_and(|t| t.elapsed() < CRASH_RETRY);
                if self.model.active() == Some(tab) && !recent {
                    entry.last_auto_retry = Some(Instant::now());
                    let weak = self.me.clone();
                    defer(move || {
                        with(&weak, move |w| {
                            if w.model.active() == Some(tab) {
                                w.reload_page();
                            }
                        })
                    });
                }
            }
            PageEvent::CloseRequested => {
                self.close_tab(tab);
                return;
            }
            PageEvent::OpenInNewTab { url, background } => {
                self.open_in_new_tab(tab, &url, background);
                return;
            }
            PageEvent::Dialog(request) => {
                requests::log(
                    format!("dialog:{:?}:{}", request.kind, request.message).to_lowercase(),
                );
                if let Some((origin, capture)) = &request.permission {
                    // Agents never get the camera or microphone; the user's decision for the site applies.
                    if self.is_agent_tab(tab) {
                        request.decline_quietly();
                        return;
                    }
                    // A private window: the profile's decisions don't apply and nothing is remembered; its own
                    // answers hold while it is open. No notifications from it (they outlive the window).
                    if self.config.private {
                        if *capture == crate::permissions::Capture::Notifications {
                            request.decline_quietly();
                            return;
                        }
                        if let Some(allowed) =
                            self.private_permissions.get(&(origin.clone(), *capture))
                        {
                            request.answer_once(*allowed);
                            return;
                        }
                        self.enqueue(tab, Pending::Dialog(request));
                        return;
                    }
                    if let Some(allowed) = crate::permissions::decision(origin, *capture) {
                        request.answer(allowed, None);
                        return;
                    }
                }
                self.enqueue(tab, Pending::Dialog(request));
                return;
            }
            PageEvent::FileChooser(request) => {
                requests::log("file_chooser".into());
                self.enqueue(tab, Pending::Files(request));
                return;
            }
            PageEvent::DownloadStarted { path } => {
                requests::log(format!("download_started:{path}"));
                requests::download_started();
                crate::app::refresh_windows_later();
                return;
            }
            PageEvent::DownloadFinished { path } => {
                requests::log(format!("download_finished:{path}"));
                requests::download_ended(Some(path.into()));
                crate::app::refresh_windows_later();
                return;
            }
            PageEvent::DownloadFailed { message, .. } => {
                requests::log(format!("download_failed:{message}"));
                crate::log::log(format!("download failed: {message}"));
                requests::download_ended(None);
                crate::app::refresh_windows_later();
                return;
            }
            PageEvent::ExternalUrl { url } => {
                self.confirm_external(url);
                return;
            }
        }
        if let Some(page) = entry.page.clone() {
            entry.progress = page.progress();
            entry.loading = entry.loading || page.is_loading();
            if !page.is_loading() {
                entry.loading = false;
            }
            if let Some(t) = self.model.get_mut(tab) {
                // Keep the last known URL when the web view has none (e.g. crashed before commit).
                if let Some(url) = page.url() {
                    t.url = url;
                }
                // A title that comes after the load finished (the visit was recorded without it) reaches the
                // history too; the user's tabs only.
                let title = page.title();
                if t.title != title
                    && !title.is_empty()
                    && t.owner == Owner::Human
                    && !self.config.private
                {
                    crate::app::history_title(&t.url, &title);
                }
                t.title = title;
            }
        }
        // The keyboard leaves a page that a screen covers now: Return would press what had the focus there, unseen.
        if self.model.active() == Some(tab)
            && let Some(entry) = self.tabs.get(&tab).filter(|e| e.covers_a_page())
            && let Some(page) = entry.page.as_ref()
            && self.first_responder_in(page.webview())
        {
            self.window.makeFirstResponder(None);
        }
        self.refresh_all();
    }

    // ── Rendering ───────────────────────────────────────────────────────────────────────────────────────────────

    fn refresh_all(&mut self) {
        // A link's address shown for a tab that is no longer the one shown goes.
        self.link_strip.keep_for(self.model.active());
        // The assistant's panel follows the shown tab.
        if let Some(panel) = &self.assistant {
            panel.set_beside(self.beside());
        }
        let active = self.model.active();
        if let Some(entry) = active.and_then(|id| self.tabs.get_mut(&id)) {
            entry.last_selected = Instant::now();
        }
        self.refresh_tabs();
        self.show_active_page();
        self.refresh_toolbar();
        self.refresh_overlay();
        self.refresh_bookmarks();
        self.refresh_dialog();
        self.refresh_agent_bar();
        self.refresh_password_bar();
        self.refresh_hang_bar();
        self.sync_glass();
        self.sync_inspector();
        // A stage whose page left (closed, asleep, shown here) goes now, not at the next park.
        self.sweep_stages();
        self.present_next();
        if cfg!(debug_assertions) {
            debug_assert!(
                self.model.check_invariants().is_ok(),
                "{:?}",
                self.model.check_invariants()
            );
        }
    }

    /// The tab strip, as the tabs are now (also when an icon arrived: a quiet page brings no other refresh).
    pub fn refresh_tabs(&self) {
        let active = self.model.active();
        let visuals: Vec<TabVisual> = self
            .model
            .tabs()
            .iter()
            .map(|t| (t, self.tabs.get(&t.id).and_then(|e| e.failed_address())))
            .map(|(t, failed)| TabVisual {
                id: t.id,
                // No title yet (loading, or a page without one), or the page didn't open: its address, as a person
                // reads it.
                title: if t.title.is_empty() || failed.is_some() {
                    pw_core::page_text::untitled_label(failed.unwrap_or(&t.url)).unwrap_or_default()
                } else {
                    t.title.clone()
                },
                active: Some(t.id) == active,
                agent: t.owner.is_agent(),
                loading: self.tabs.get(&t.id).is_some_and(|e| e.loading),
                // Agents' tabs show no icon: never looked up (nor read from disk) for them. The page's own icon,
                // once it set one, else the site's.
                favicon: self
                    .tabs
                    .get(&t.id)
                    .and_then(|e| e.own_icon.clone())
                    .filter(|k| failed.is_none() && crate::favicon::get(k).is_some())
                    .or_else(|| crate::favicon::key(failed.unwrap_or(&t.url)))
                    .filter(|_| !t.owner.is_agent())
                    .filter(|k| crate::favicon::get(k).is_some()),
                icons: crate::favicon::generation(),
                muted: self.tabs.get(&t.id).is_some_and(|e| e.muted),
                needs_you: matches!(&t.owner, Owner::Agent(name) if self.waits_for_user(name)),
                // The user's tabs only: an agent's tab has its media denied.
                audible: !t.owner.is_agent()
                    && self
                        .tabs
                        .get(&t.id)
                        .and_then(|e| e.page.as_ref())
                        .is_some_and(|p| p.is_playing_audio()),
                pinned: t.pinned,
                asleep: self.tabs.get(&t.id).is_some_and(|e| e.suspended.is_some()),
            })
            .collect();
        self.strip.update(self.mtm, &visuals);
    }

    // ── Session ───────────────────────────────────────────────────────────────────────────────────────────

    /// Human tabs (and in a headless session agent tabs, with their owner); `None` when there are none.
    pub fn snapshot(&self) -> Option<pw_core::session::WindowState> {
        // A private window isn't restored (D-43).
        if self.config.private {
            return None;
        }
        let active = self.model.active();
        let mut tabs = Vec::new();
        let mut active_index = 0;
        let headless = crate::app::headless();
        for t in self
            .model
            .tabs()
            .iter()
            .filter(|t| headless || t.owner == Owner::Human)
        {
            let (state, url) = self.tab_state(t.id).unwrap_or((None, None));
            let Some(url) = url.filter(|u| !u.is_empty()) else {
                continue;
            };
            if Some(t.id) == active {
                active_index = tabs.len();
            }
            tabs.push(pw_core::session::TabState {
                url,
                title: t.title.clone(),
                owner: match &t.owner {
                    Owner::Agent(a) => Some(a.clone()),
                    Owner::Human => None,
                },
                pinned: t.pinned,
                state,
                ref_floor: crate::control::saved_ref_floor(&crate::control::page_id(self.id, t.id)),
            });
        }
        (!tabs.is_empty()).then_some(pw_core::session::WindowState {
            active: active_index,
            tabs,
        })
    }

    /// Recreates saved tabs as suspended tabs and selects the saved active tab (which then restores and loads).
    /// Agent tabs (headless sessions) come back live, under the same owner: agents act on them right away.
    pub fn restore(&mut self, state: &pw_core::session::WindowState) {
        let mut ids = Vec::new();
        let mut agent_tabs = Vec::new();
        for tab in &state.tabs {
            let owner = match &tab.owner {
                Some(a) => Owner::Agent(a.clone()),
                None => Owner::Human,
            };
            let agent = owner.is_agent();
            let id = self.model.open(owner, None, Placement::End, false);
            if agent {
                agent_tabs.push(id);
            }
            if let Some(floor) = tab.ref_floor {
                crate::control::restore_ref_floor(&crate::control::page_id(self.id, id), floor);
            }
            if let Some(t) = self.model.get_mut(id) {
                t.title = tab.title.clone();
                t.url = tab.url.clone();
            }
            if tab.pinned {
                self.model.set_pinned(id, true);
            }
            let mut entry = TabEntry::new(None, Overlay::None, false);
            entry.suspended = Some(Suspended {
                state: tab.state.clone(),
                url: tab.url.clone(),
            });
            self.tabs.insert(id, entry);
            ids.push(id);
        }
        if let Some(id) = ids.get(state.active).or(ids.first()) {
            self.model.select(*id);
        }
        for id in agent_tabs {
            self.restore_if_suspended(id, None);
        }
        self.refresh_all();
    }

    // ── Sleep (redesigned 2026-11-07) ─────────────────────────────────────────────────────────────────────

    /// Puts a background tab to sleep: releases its web view, keeping its history and URL. Returns false if it
    /// can't sleep (the active tab, already asleep, no page).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn suspend_tab(&mut self, id: TabId) -> bool {
        self.sleep_tab(id, "request")
    }

    /// `suspend_tab`, saying why: an agent's tab tells its agent (`page.slept`).
    fn sleep_tab(&mut self, id: TabId, reason: &'static str) -> bool {
        if self.model.active() == Some(id) {
            return false;
        }
        let page = self.tabs.get(&id).and_then(|e| e.page.clone());
        let url = page.and_then(|p| self.address_to_keep(id, &p));
        let Some(entry) = self.tabs.get_mut(&id) else {
            return false;
        };
        let Some(page) = entry.page.take() else {
            return false;
        };
        entry.suspended = Some(Suspended {
            state: page.interaction_state(),
            url: url.unwrap_or_default(),
        });
        entry.loading = false;
        entry.media_playing = false;
        entry.typed = false;
        entry.media_progress = false;
        entry.record("suspended");
        crate::control::page_left(&crate::control::page_id(self.id, id));
        // The woken page comes back with another view: requests are told apart by page only if this one goes.
        crate::net::page_gone(page.webview() as *const _ as usize);
        page.webview().removeFromSuperview();
        // The WebContent process exits once the web view is gone; release outside callbacks.
        release_later(page);
        if self.shown_page == Some(id) {
            self.shown_page = None;
        }
        if let Some(Owner::Agent(agent)) = self.model.get(id).map(|t| t.owner.clone()) {
            crate::events::publish(
                &agent,
                crate::control::page_id(self.id, id),
                "page.slept",
                serde_json::json!({ "reason": reason }),
            );
        }
        // Its moon shows in the strip.
        self.refresh_all();
        true
    }

    /// Brings a sleeping tab back (its history; the page loads again). `woke_by` tells an agent's tab's agent
    /// (`page.woke`): "user" (selected), "call" (its agent called on it), "awake" (`page.awake`).
    fn restore_if_suspended(&mut self, id: TabId, woke_by: Option<&'static str>) -> bool {
        let Some(suspended) = self.tabs.get_mut(&id).and_then(|e| e.suspended.take()) else {
            return false;
        };
        let page = self.make_page(id, None);
        let restored = suspended
            .state
            .as_deref()
            .is_some_and(|s| page.restore_state(s));
        if !restored && !suspended.url.is_empty() {
            // Invalid state is ignored silently by WebKit; fall back to the saved URL.
            page.load_url(&suspended.url);
        }
        if let Some(entry) = self.tabs.get_mut(&id) {
            if entry.muted {
                page.set_muted(true);
            }
            entry.page = Some(page);
            entry.loading = true;
            entry.last_call = Instant::now();
            entry.woke_from = Some(suspended);
            entry.record("restored");
        }
        if let (Some(by), Some(Owner::Agent(agent))) =
            (woke_by, self.model.get(id).map(|t| t.owner.clone()))
        {
            crate::events::publish(
                &agent,
                crate::control::page_id(self.id, id),
                "page.woke",
                serde_json::json!({ "by": by, "state_lost": true }),
            );
        }
        true
    }

    /// A background tab that woke and whose page didn't come back (its load failed before anything came): asleep
    /// again as it was, its history and address kept, so that waking it later tries again. False if it didn't
    /// just wake, or is the tab shown (the user sees the failure there).
    pub fn sleep_again(&mut self, id: TabId) -> bool {
        if self.model.active() == Some(id) {
            return false;
        }
        let Some(entry) = self.tabs.get_mut(&id) else {
            return false;
        };
        let (Some(was), Some(page)) = (entry.woke_from.take(), entry.page.take()) else {
            return false;
        };
        entry.suspended = Some(was);
        entry.loading = false;
        entry.overlay = Overlay::None;
        entry.record("suspended");
        crate::control::page_left(&crate::control::page_id(self.id, id));
        crate::net::page_gone(page.webview() as *const _ as usize);
        page.webview().removeFromSuperview();
        // As in `sleep_tab`: released outside callbacks.
        release_later(page);
        if self.shown_page == Some(id) {
            self.shown_page = None;
        }
        if let Some(Owner::Agent(agent)) = self.model.get(id).map(|t| t.owner.clone()) {
            crate::events::publish(
                &agent,
                crate::control::page_id(self.id, id),
                "page.slept",
                serde_json::json!({ "reason": "load_failed" }),
            );
        }
        self.refresh_all();
        true
    }

    /// Wakes a sleeping tab without selecting it (an agent's call, `page.awake`). Returns whether it was asleep.
    pub fn wake_tab(&mut self, id: TabId, by: &'static str) -> bool {
        let woke = self.restore_if_suspended(id, Some(by));
        if woke {
            self.refresh_all();
        }
        woke
    }

    /// The tab is asleep (suspended): it has history but no web view.
    pub fn is_asleep(&self, id: TabId) -> bool {
        self.tabs.get(&id).is_some_and(|e| e.suspended.is_some())
    }

    /// An agent called on this tab: its sleep timer starts again, and Paw is at work here again.
    pub fn touch_tab(&mut self, id: TabId) {
        let Some(e) = self.tabs.get_mut(&id) else {
            return;
        };
        e.last_call = Instant::now();
        if std::mem::take(&mut e.paw_done) && self.model.active() == Some(id) {
            self.refresh_agent_bar();
        }
    }

    /// Paw's answer ended, or its panel closed: it is done in every tab of its until it calls on one again.
    fn paw_is_done(&mut self) {
        let paws = Owner::Agent(crate::control::ASSISTANT_AGENT.into());
        for t in self.model.tabs().iter().filter(|t| t.owner == paws) {
            if let Some(e) = self.tabs.get_mut(&t.id) {
                e.paw_done = true;
            }
        }
        self.refresh_agent_bar();
    }

    /// How long an agent's tab may go without a call before it sleeps; `None` never on a timer.
    pub fn set_sleep_after(&mut self, id: TabId, after: Option<std::time::Duration>) {
        if let Some(e) = self.tabs.get_mut(&id) {
            e.sleep_after = after;
            e.last_call = Instant::now();
        }
    }

    /// The URL a tab shows, or showed before it fell asleep.
    pub fn tab_url(&self, id: TabId) -> String {
        let Some(entry) = self.tabs.get(&id) else {
            return String::new();
        };
        match (&entry.page, &entry.suspended) {
            (Some(page), _) => page.url().unwrap_or_default(),
            (None, Some(s)) => s.url.clone(),
            (None, None) => String::new(),
        }
    }

    /// Memory guard: kills the WebContent process of any tab above `limit` bytes. Returns how many.
    /// `limit` for most tabs, `in_use` for one being worked on: the tab the user is looking at, or an agent's tab its
    /// agent called on within `IN_USE_SECS` (a heavy app mid-task: stopping it costs the task a reload and its
    /// state).
    pub fn enforce_memory_limit(&mut self, limit: u64, in_use: u64) -> (usize, Option<String>) {
        let active = self.model.active();
        let titles: HashMap<TabId, String> = self
            .model
            .tabs()
            .iter()
            .map(|t| (t.id, t.title.clone()))
            .collect();
        // Which site each tab is on, for the log: which sites grow this large is what tells a site's leak from ours.
        // Not a private window's sites: they go to the log (D-43).
        let sites: HashMap<TabId, String> = self
            .model
            .tabs()
            .iter()
            .filter(|_| !self.config.private)
            .filter_map(|t| Some((t.id, self.site_of_tab(t.id)?)))
            .collect();
        let mut warning = None;
        let agents: std::collections::HashSet<TabId> = self
            .model
            .tabs()
            .iter()
            .filter(|t| t.owner.is_agent())
            .map(|t| t.id)
            .collect();
        let window = self.id;
        let mut killed = 0;
        // The user's tabs growing fast: asked whether they still answer (never while all is well).
        let mut to_ping = Vec::new();
        for (id, entry) in self.tabs.iter_mut() {
            let Some(pid) = entry.page.as_ref().and_then(|p| p.web_process_id()) else {
                continue;
            };
            let footprint = crate::metrics::footprint(pid).unwrap_or(0);
            let worked_on = if agents.contains(id) {
                match crate::control::call_activity(&crate::control::page_id(window, *id)) {
                    // A call running now.
                    None => true,
                    Some(ended) => {
                        let last = ended.map_or(entry.last_call, |e| e.max(entry.last_call));
                        last.elapsed().as_secs() < crate::memory::in_use_secs()
                    }
                }
            } else {
                Some(*id) == active
            };
            let stop_at = if worked_on { in_use } else { limit };
            // The tab the user looks at, past 70% of where it would be stopped and still growing: said once per
            // document, before it happens.
            let growing = footprint > entry.memory_seen;
            let grew = footprint.saturating_sub(entry.memory_seen);
            entry.memory_seen = footprint;
            // A page of the user's that doesn't answer while it grows fast is a runaway: stopped long before the
            // limit (a chat site's tab went from 0.8 to 2.4 GB not answering for two minutes, and held the
            // machine until the limit). A heavy page that grows as fast but answers is left alone.
            let user_tab = !agents.contains(id);
            if user_tab && grew >= EARLY_GROWTH {
                to_ping.push(*id);
            }
            let runaway = user_tab
                && grew >= EARLY_GROWTH
                && footprint > limit / 4
                && entry
                    .stuck_since
                    .is_some_and(|t| t.elapsed().as_secs_f64() >= EARLY_STUCK_SECS);
            if !agents.contains(id)
                && Some(*id) == active
                && !entry.memory_warned
                && growing
                && footprint > stop_at / 10 * 7
                && footprint <= stop_at
            {
                entry.memory_warned = true;
                let title = titles.get(id).cloned().unwrap_or_default();
                warning = Some(pw_i18n::fill(
                    pw_i18n::MEMORY_WARN_TAB(),
                    &[
                        ("title", &title),
                        ("used", &crate::memory::format_size(footprint)),
                        ("limit", &crate::memory::format_size(stop_at)),
                    ],
                ));
            }
            if footprint > stop_at || runaway {
                crate::log::log(format!(
                    "memory guard: tab {} ({}{}) at {} MB{}, stopping it",
                    id.0,
                    sites.get(id).map_or("?", String::as_str),
                    if agents.contains(id) {
                        ", an agent's"
                    } else {
                        ""
                    },
                    footprint >> 20,
                    if footprint > stop_at {
                        ""
                    } else {
                        ", not answering and growing"
                    }
                ));
                entry.killed_for_memory = true;
                // An agent acting on it is told why, not handed a broken page's error.
                crate::control::note_memory_stop(
                    &crate::control::page_id(self.id, *id),
                    footprint >> 20,
                );
                unsafe { libc::kill(pid, libc::SIGKILL) };
                killed += 1;
            }
        }
        for tab in to_ping {
            self.ping(tab);
        }
        (killed, warning)
    }

    /// Asks every live page whether it plays media; answers arrive asynchronously and update the cache.
    pub fn refresh_media_state(&mut self) {
        for (&id, entry) in &self.tabs {
            let Some(page) = entry.page.clone() else {
                continue;
            };
            let weak = self.me.clone();
            page.query_media_playing(move |playing| {
                with(&weak, move |w| {
                    if let Some(e) = w.tabs.get_mut(&id) {
                        e.media_playing = playing;
                    }
                })
            });
            // What the user typed and whether media is part-way through: read for the user's tabs that may sleep. An
            // agent's tab never holds the user's typing (and the assistant asks afresh before its tabs sleep); a pinned
            // tab never sleeps.
            if self.is_agent_tab(id) || self.model.get(id).is_some_and(|t| t.pinned) {
                continue;
            }
            let weak = self.me.clone();
            page.call_isolated(PAGE_STATE_JS, move |r| {
                let bits = r
                    .ok()
                    .and_then(|s| s.trim().parse::<u8>().ok())
                    .unwrap_or(0);
                with(&weak, move |w| {
                    if let Some(e) = w.tabs.get_mut(&id) {
                        e.typed = bits & 1 != 0;
                        e.media_progress = bits & 2 != 0;
                    }
                })
            });
        }
    }

    /// What the sleep policy needs to know about each of this window's tabs.
    pub fn sleep_facts(&self) -> Vec<pw_core::suspend::TabFacts> {
        let active = self.model.active();
        let now = Instant::now();
        self.model
            .tabs()
            .iter()
            .map(|t| {
                let entry = self.tabs.get(&t.id);
                let agent = t.owner.is_agent();
                let opener_of_live = self.model.tabs().iter().any(|c| {
                    c.opener == Some(t.id) && self.tabs.get(&c.id).is_some_and(|e| e.page.is_some())
                });
                let page_busy = entry.and_then(|e| e.page.as_ref()).is_some_and(|p| {
                    // Camera, microphone or screen in use; the recorder or observe mode installed.
                    p.is_capturing() || p.has_scripts()
                });
                let page_id = crate::control::page_id(self.id, t.id);
                // An agent's call running on the page keeps it awake; its timer counts from the last one's end.
                let calls = if agent {
                    crate::control::call_activity(&page_id)
                } else {
                    Some(None)
                };
                pw_core::suspend::TabFacts {
                    id: t.id,
                    active: Some(t.id) == active,
                    live: entry.is_some_and(|e| e.page.is_some()),
                    idle_secs: entry
                        .map(|e| {
                            let mut since = if agent { e.last_call } else { e.last_selected };
                            if let Some(Some(ended)) = calls {
                                since = since.max(ended);
                            }
                            now.duration_since(since).as_secs()
                        })
                        .unwrap_or(0),
                    busy: entry.is_some_and(|e| {
                        e.loading
                            || e.media_playing
                            || !e.pending.is_empty()
                            || e.taken_over
                            || e.recording.as_ref().is_some_and(|r| r.active)
                            // Waiting for the user's help: the page they are asked to use stays live.
                            || self.help_requests.iter().any(|r| r.tab == t.id)
                    }) || page_busy
                        // The user's own: never a pinned tab or one holding what they typed.
                        || (!agent && (t.pinned || entry.is_some_and(|e| e.typed)))
                        || calls.is_none()
                        || opener_of_live
                        || crate::control::has_challenge(&page_id),
                    agent,
                    sleep_after: entry
                        .filter(|_| agent)
                        .and_then(|e| e.sleep_after)
                        .map(|d| d.as_secs()),
                    footprint: entry
                        .and_then(|e| e.page.as_ref())
                        .and_then(|p| p.web_process_id())
                        .and_then(crate::metrics::footprint)
                        .unwrap_or(0),
                    loses_state: entry.is_some_and(|e| e.media_progress),
                    worked_in: agent
                        && entry
                            .and_then(|e| e.page.as_ref())
                            .is_some_and(|p| p.is_worked_in()),
                    agent_gone_secs: match &t.owner {
                        Owner::Agent(a) => crate::control::agent_gone_secs(a),
                        _ => None,
                    },
                }
            })
            .collect()
    }

    /// Puts the tabs the policy chose to sleep; returns how many fell asleep.
    pub fn sleep_tabs(&mut self, chosen: &[(TabId, pw_core::suspend::Reason)]) -> usize {
        let n = chosen
            .iter()
            .filter(|(id, reason)| self.sleep_tab(*id, reason.as_str()))
            .count();
        if n > 0 {
            self.refresh_all();
        }
        n
    }

    fn show_active_page(&mut self) {
        let active = self.model.active();
        // The find bar belongs to the tab it searched: another tab closes it (and clears that tab's highlights).
        if self.find_bar.as_ref().is_some_and(|b| b.is_open()) && self.find_tab != active {
            self.close_find_bar();
        }
        if let Some(owner) = self.sheet_for
            && Some(owner) != active
            && let Some(sheet) = self.window.attachedSheet()
        {
            // The dialog belongs to the tab we're leaving: hide it unanswered; it returns when that tab is selected.
            if let Some(r) = &self.sheet_requeue {
                r.set(true);
            }
            end_sheet_now(&self.window, &sheet);
        }
        if self.shown_page == active {
            return;
        }
        if let Some(prev) = self
            .shown_page
            .and_then(|id| self.tabs.get(&id))
            .and_then(|t| t.page.clone())
        {
            let prev_id = self.shown_page.expect("checked above");
            if self.staged(prev_id) {
                // It keeps the keyboard, in a window of its own: its agent goes on, and a page that heard of being left
                // might close what is open on it.
                self.park(prev.webview(), prev_id);
            } else {
                // If it had the keyboard nothing has it then: once it is hidden AppKit would give it to the next view
                // that takes keys, the tab strip, and that keeps it from the page shown next.
                if self.first_responder_in(prev.webview()) {
                    self.window.makeFirstResponder(None);
                }
                prev.webview().setHidden(true);
            }
        }
        self.hide_glass();
        self.shown_page = None;
        if let Some(id) = active {
            self.restore_if_suspended(id, Some("user"));
        }
        if let Some(id) = active
            && glass_enabled()
            && self.is_locked(id)
            && let Some(page) = self.tabs.get(&id).and_then(|t| t.page.clone())
        {
            // the page stays in the agent stage, shown over the page area.
            leave_quiet_full_screen(page.webview());
            if page.media_held() {
                page.release_media();
                page.set_muted(self.tabs.get(&id).is_some_and(|e| e.muted));
            }
            self.shown_page = Some(id);
            if !self.strip.view.has_focus() {
                self.window.makeFirstResponder(None);
            }
            self.show_glass(id, page.webview());
            self.apply_lock(id);
            return;
        }
        if let Some(id) = active
            && let Some(page) = self.tabs.get(&id).and_then(|t| t.page.clone())
        {
            let wv = page.webview();
            leave_quiet_full_screen(wv);
            if page.media_held() {
                page.release_media();
                // Muted while held: the tab's own mute again.
                page.set_muted(self.tabs.get(&id).is_some_and(|e| e.muted));
            }
            // In element full screen (or going in or out of it) WebKit has the view: never taken back here.
            let webkit_has_it = unsafe { wv.fullscreenState() }
                != objc2_web_kit::WKFullscreenState::NotInFullscreen;
            if !webkit_has_it {
                if !self.in_content(wv) {
                    // Watch mode (an agent tab, or a user tab an agent used): its view rejoins the window while shown.
                    wv.removeFromSuperview();
                }
                self.place_page(id, wv);
            }
            wv.setHidden(false);
            self.shown_page = Some(id);
            // Keyboard navigation in the tab strip keeps its focus. A locked agent's page never takes it, nor one under
            // the screen of a page that didn't open: the window does, so keys go nowhere near the page.
            if !self.strip.view.has_focus() {
                if self.is_locked(id) || self.tabs.get(&id).is_some_and(|e| e.covers_a_page()) {
                    self.window.makeFirstResponder(None);
                } else {
                    self.window.makeFirstResponder(Some(wv));
                }
            }
            self.apply_lock(id);
        }
    }

    fn refresh_toolbar(&mut self) {
        let active = self.model.active();
        let entry = active.and_then(|id| self.tabs.get(&id));
        let page = entry.and_then(|e| e.page.clone());
        let url = page.as_ref().and_then(|p| p.url()).unwrap_or_default();
        // The address of a page that didn't open stays in the field (to be mended, or tried again), as that of one whose
        // process ended does; without a lock, which would be that of a page the screen covers.
        let instead = active.and_then(|id| self.address_on_screen(id));
        let secure = page
            .as_ref()
            .filter(|_| instead.is_none())
            .filter(|_| url.starts_with("https:") || url.starts_with("http:"))
            .map(|p| p.is_secure());
        self.address.show(instead.unwrap_or(&url), secure);
        self.back.setEnabled(
            page.as_ref().is_some_and(|p| p.can_go_back())
                || entry.is_some_and(|e| e.covers_a_page()),
        );
        self.forward
            .setEnabled(page.as_ref().is_some_and(|p| p.can_go_forward()));
        let loading = entry.is_some_and(|e| e.loading);
        let (symbol, label) = if loading {
            ("xmark", pw_i18n::TOOLBAR_STOP())
        } else {
            ("arrow.clockwise", pw_i18n::TOOLBAR_RELOAD())
        };
        ui::set_button_symbol(&self.reload, symbol, label);
        self.reload.setEnabled(page.is_some());
        let site = pw_core::site_notes::site_of(&url);
        let has_note = site
            .as_deref()
            .and_then(|s| crate::app::try_with_state(|st| st.site_notes.has_notes(s)))
            .unwrap_or(false);
        self.notes_button.setEnabled(site.is_some());
        // A site with notes: the button in the accent color (an image in that color: the bezel ignores a tint). Only
        // when that changes: this runs on every page update.
        if self.notes_tinted.replace(Some(has_note)) != Some(has_note) {
            let accent = crate::theme::accent();
            ui::set_button_symbol_colored(
                &self.notes_button,
                "note.text",
                pw_i18n::NOTES_BUTTON(),
                has_note.then_some(&[&*accent][..]),
            );
        }
        let progress = if loading {
            entry.map(|e| e.progress).unwrap_or(0.0).max(0.05)
        } else {
            0.0
        };
        if (self.progress_value.get() - progress).abs() > f64::EPSILON {
            self.progress_value.set(progress);
            self.progress.setNeedsDisplay(true);
        }
        let title = match instead {
            Some(url) => pw_core::page_text::untitled_label(url).unwrap_or_default(),
            None => self
                .model
                .get(active.unwrap_or(TabId(0)))
                .map(|t| t.title.clone())
                .unwrap_or_default(),
        };
        // A short form of it: the Dock's and the Window menu's entries are as wide as the window's title.
        let title = pw_core::page_text::window_title(&title);
        let title = if title.is_empty() {
            pw_i18n::APP_NAME().to_string()
        } else {
            title
        };
        // A private window says so where its title shows (the Window menu, the Dock, Mission Control).
        let title = if self.config.private {
            pw_i18n::fill(pw_i18n::PRIVATE_WINDOW_TITLE(), &[("title", &title)])
        } else {
            title
        };
        self.window.setTitle(&NSString::from_str(&title));
    }

    fn refresh_overlay(&mut self) {
        let overlay = self
            .model
            .active()
            .and_then(|id| self.tabs.get(&id))
            .map(|t| t.overlay.clone());
        let (visible, title, message, button) = match overlay.clone().unwrap_or(Overlay::None) {
            Overlay::None => (false, String::new(), String::new(), None),
            // A private window's new tab says what it keeps and what it doesn't.
            Overlay::NewTab if self.config.private => (
                true,
                pw_i18n::PRIVATE_WINDOW_NEW_TAB_TITLE().to_string(),
                pw_i18n::PRIVATE_WINDOW_NEW_TAB_MESSAGE().to_string(),
                None,
            ),
            Overlay::NewTab => (true, greeting().to_string(), String::new(), None),
            Overlay::Error { message, .. } => (
                true,
                pw_i18n::PAGE_ERROR_TITLE().to_string(),
                message,
                Some(pw_i18n::PAGE_ERROR_RETRY()),
            ),
            Overlay::Crashed => (
                true,
                pw_i18n::PAGE_CRASHED_TITLE().to_string(),
                pw_i18n::PAGE_CRASHED_MESSAGE().to_string(),
                Some(pw_i18n::PAGE_CRASHED_RELOAD()),
            ),
            Overlay::MemoryLimit => (
                true,
                pw_i18n::PAGE_MEMORY_TITLE().to_string(),
                pw_i18n::PAGE_MEMORY_MESSAGE().to_string(),
                Some(pw_i18n::PAGE_CRASHED_RELOAD()),
            ),
        };
        self.overlay_view.setHidden(!visible);
        self.private_art
            .setHidden(!(self.config.private && overlay.as_ref() == Some(&Overlay::NewTab)));
        // A private window's new tab is only its explanation: no greeting page, no sites from the history.
        let new_tab = overlay.as_ref() == Some(&Overlay::NewTab) && !self.config.private;
        // An engine host's windows are never looked at: they never build the page.
        if new_tab && !crate::app::headless() {
            self.ensure_newtab();
        }
        if let Some(page) = &self.newtab {
            page.view.setHidden(!new_tab);
            if new_tab {
                page.refresh_text(greeting(), &today());
            }
        }
        if new_tab {
            self.refresh_newtab_sites();
        }
        // The new tab page has its own greeting.
        let title = if new_tab { String::new() } else { title };
        self.overlay_title
            .setStringValue(&NSString::from_str(&title));
        self.overlay_message
            .setStringValue(&NSString::from_str(&message));
        match button {
            Some(b) => {
                self.overlay_button.setTitle(&NSString::from_str(b));
                self.overlay_button.setHidden(false);
            }
            None => self.overlay_button.setHidden(true),
        }
        self.overlay_view.relayout();
    }

    // ── Diagnostics (test hooks) ─────────────────────────────────────────────────────────────────────────────────

    /// What the hover card shows for a tab: title, site, the page's memory (or that it sleeps), its agent.
    /// What the hover card tells about a tab; `None` for a new tab (it would only say "New Tab").
    fn tab_card_info(&self, id: TabId) -> Option<crate::tab_card::CardInfo> {
        let tab = self.model.get(id)?;
        let entry = self.tabs.get(&id)?;
        if entry.overlay == Overlay::NewTab {
            return None;
        }
        let page = entry.page.as_ref();
        let instead = self.address_on_screen(id);
        let url = instead
            .map(str::to_string)
            .or_else(|| page.and_then(|p| p.url()))
            .or_else(|| entry.suspended.as_ref().map(|s| s.url.clone()))
            .unwrap_or_default();
        let title = match instead {
            // (The tab's title is that of the page the screen covers.)
            Some(_) => String::new(),
            None => page
                .map(|p| p.title())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| tab.title.clone()),
        };
        Some(crate::tab_card::CardInfo {
            title: if title.is_empty() {
                pw_core::page_text::untitled_label(&url)
                    .unwrap_or_else(|| pw_i18n::TAB_NEW_TAB().to_string())
            } else {
                title
            },
            site: crate::favicon::key(&url).unwrap_or(url),
            process: page.and_then(|p| p.web_process_id()),
            sleeping: entry.suspended.is_some(),
            agent: match &tab.owner {
                Owner::Agent(name) => Some(name.clone()),
                Owner::Human => None,
            },
            needs_you: matches!(&tab.owner, Owner::Agent(name) if self.waits_for_user(name)),
        })
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks (and the engine host)
    pub fn tab_snapshots(&self) -> Vec<TabSnapshot> {
        let active = self.model.active();
        self.model
            .tabs()
            .iter()
            .map(|t| {
                let entry = self.tabs.get(&t.id);
                let page = entry.and_then(|e| e.page.clone());
                TabSnapshot {
                    id: t.id.0,
                    active: Some(t.id) == active,
                    owner: match &t.owner {
                        Owner::Human => "human".into(),
                        Owner::Agent(name) => format!("agent:{name}"),
                    },
                    url: page
                        .as_ref()
                        .and_then(|p| p.url())
                        .or_else(|| {
                            entry
                                .and_then(|e| e.suspended.as_ref())
                                .map(|s| s.url.clone())
                        })
                        .unwrap_or_default(),
                    suspended: entry.is_some_and(|e| e.suspended.is_some()),
                    pending: entry.map(|e| e.pending.len()).unwrap_or(0),
                    muted: entry.is_some_and(|e| e.muted),
                    pinned: t.pinned,
                    title: t.title.clone(),
                    loading: entry.is_some_and(|e| e.loading),
                    overlay: match entry.map(|e| &e.overlay) {
                        Some(Overlay::NewTab) => "new_tab",
                        Some(Overlay::Error { .. }) => "error",
                        Some(Overlay::Crashed) => "crashed",
                        Some(Overlay::MemoryLimit) => "memory_limit",
                        _ => "none",
                    },
                    game: page
                        .as_ref()
                        .is_some_and(|p| crate::internal_pages::shows_game(p.webview())),
                    can_go_back: page.as_ref().is_some_and(|p| p.can_go_back()),
                    can_go_forward: page.as_ref().is_some_and(|p| p.can_go_forward()),
                    live: page.is_some(),
                    events: entry.map(|e| e.events.clone()).unwrap_or_default(),
                }
            })
            .collect()
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks (and the engine host)
    /// The tab whose dialog / open panel is on screen.
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn sheet_tab(&self) -> Option<TabId> {
        self.sheet_for
    }

    /// What the tab's page answers WebKit's storage-access question with; `None`: WebKit asks the user (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn tab_storage_access(&self, tab: TabId) -> Option<bool> {
        self.tabs
            .get(&tab)
            .and_then(|t| t.page.as_ref())
            .and_then(|p| p.storage_access_answer())
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// Whether `tab`'s page holds its media until first shown.
    pub fn tab_media_held(&self, tab: TabId) -> bool {
        self.tabs
            .get(&tab)
            .and_then(|t| t.page.as_ref())
            .is_some_and(|p| p.media_held())
    }

    pub fn active_tab(&self) -> Option<TabId> {
        self.model.active()
    }

    /// The shown page's view (test hooks: a pinch on it).
    #[cfg(feature = "test-hooks")]
    pub fn shown_webview(&self) -> Option<Retained<WKWebView>> {
        let page = self
            .shown_page
            .and_then(|id| self.tabs.get(&id))?
            .page
            .clone()?;
        Some(page.webview().retain())
    }

    /// Test hooks: the shown page's view made narrower, as a docked inspector that never gave its room back leaves it.
    #[cfg(feature = "test-hooks")]
    pub fn squeeze_shown_view(&self) {
        if let Some(wv) = self.shown_webview() {
            let mut f = wv.frame();
            f.size.width = (f.size.width * 0.6).floor();
            wv.setFrame(f);
        }
    }

    /// Test hooks: where the shown page's view is (its frame in its superview, and whether that is the content area).
    #[cfg(feature = "test-hooks")]
    pub fn shown_view(&self) -> Option<serde_json::Value> {
        let page = self
            .shown_page
            .and_then(|id| self.tabs.get(&id))?
            .page
            .clone()?;
        let wv = page.webview();
        let f = wv.frame();
        let in_content = self.in_content(wv);
        let magnification = unsafe { wv.magnification() };
        Some(serde_json::json!({
            "x": f.origin.x, "y": f.origin.y, "w": f.size.width, "h": f.size.height, "in_content": in_content,
            "magnification": magnification,
            "stretched": crate::webview::stretched(wv).is_some(),
            // A picture of the page over it (`Page::stand_in`).
            "stand_in": unsafe { wv.superview() }.is_some_and(|s| {
                s.subviews()
                    .iter()
                    .any(|v| v.downcast_ref::<objc2_app_kit::NSImageView>().is_some())
            }),
        }))
    }

    /// Test hooks: does to the shown page's view what WebKit does for element full screen: moves it into a view
    /// of its own, sized to a screen (`on`). Or gives it back as WebKit does when full screen ends: where it was, its
    /// frame from then (stale here, as it is when the window changed meanwhile), then the page's state change.
    #[cfg(feature = "test-hooks")]
    pub fn pretend_full_screen(&mut self, on: bool) -> Result<(), String> {
        thread_local! {
            static HOLDER: RefCell<Option<Retained<NSView>>> = const { RefCell::new(None) };
        }
        let id = self.shown_page.ok_or("no page shown")?;
        let page = self
            .tabs
            .get(&id)
            .and_then(|t| t.page.clone())
            .ok_or("no page")?;
        let wv = page.webview();
        if on {
            let holder =
                NSView::initWithFrame(NSView::alloc(self.mtm), ui::rect(0.0, 0.0, 1234.0, 777.0));
            wv.removeFromSuperview();
            holder.addSubview(wv);
            wv.setFrame(holder.bounds());
            HOLDER.with(|h| *h.borrow_mut() = Some(holder));
        } else {
            wv.removeFromSuperview();
            self.content.addSubview_positioned_relativeTo(
                wv,
                objc2_app_kit::NSWindowOrderingMode::Below,
                None,
            );
            wv.setFrame(ui::rect(0.0, 0.0, 100.0, 100.0));
            HOLDER.with(|h| h.borrow_mut().take());
            self.on_page_event(id, PageEvent::StateChanged);
        }
        Ok(())
    }

    /// Whether `wv` sits in the content area (where the shown page is put), not where WebKit or the agent stage has it.
    fn in_content(&self, wv: &WKWebView) -> bool {
        let content: &NSView = &self.content;
        unsafe { wv.superview() }.is_some_and(|s| std::ptr::eq(&*s, content) || self.in_hole(&s))
    }

    /// Where a tab's page sits in the content area: below the agent bar while the bar shows.
    fn page_frame(&self, tab: TabId) -> objc2_foundation::NSRect {
        let b = self.content.bounds();
        if self.staged(tab) || self.has_requests() {
            ui::rect(
                0.0,
                AGENT_BAR_HEIGHT,
                b.size.width,
                (b.size.height - AGENT_BAR_HEIGHT).max(0.0),
            )
        } else {
            b
        }
    }

    fn refresh_agent_bar(&mut self) {
        let active = self.model.active();
        let bar = &self.agent_bar;
        // An agent's send shows them (below); nothing else does.
        bar.always.setHidden(true);
        bar.always.setTag(0);
        bar.more.setHidden(true);
        bar.secret
            .setHidden(self.fork_requests.front().is_some() || self.secret_requests.is_empty());
        // A request shows (the orange stripe), and which help request (the buttons go by it).
        let mut request_shown = false;
        let mut help_shown = None;
        if self.fork_requests.is_empty()
            && let Some(req) = self.secret_requests.front()
        {
            request_shown = true;
            let text = req.text.clone().unwrap_or_else(|| {
                pw_i18n::fill(
                    pw_i18n::AGENT_REQUEST_SECRET(),
                    &[
                        ("agent", crate::control::agent_name(&req.agent)),
                        ("field", &req.field),
                        ("site", &req.site),
                    ],
                )
            });
            bar.label
                .setStringValue(&NSString::from_str(&ui::one_line(&text)));
            bar.button
                .setTitle(&NSString::from_str(pw_i18n::AGENT_REQUEST_FILL()));
            bar.button.setEnabled(true);
            bar.secondary
                .setTitle(&NSString::from_str(pw_i18n::AGENT_REQUEST_DENY()));
            bar.secondary.setHidden(false);
            bar.view.setHidden(false);
        } else if let Some(req) = self.fork_requests.front() {
            request_shown = true;
            // A request is about the user's own tab: answerable only while one with a page is shown.
            let shareable = matches!(
                req.kind,
                RequestKind::Decrypt
                    | RequestKind::Contents
                    | RequestKind::SignIn(_)
                    | RequestKind::SaveSignIn(_)
                    | RequestKind::SaveSharedSignIn(_)
                    | RequestKind::RemoveSignIn(_)
                    | RequestKind::RemoveSharedSignIn(_)
                    | RequestKind::ExportData
                    | RequestKind::ImportData
                    | RequestKind::Act { .. }
                    | RequestKind::Send { .. }
            ) || active
                .filter(|id| !self.is_agent_tab(*id))
                .and_then(|id| self.tabs.get(&id))
                .is_some_and(|e| e.page.is_some());
            let (text, button) = match &req.kind {
                RequestKind::Copy => (
                    pw_i18n::fill(
                        pw_i18n::AGENT_REQUEST_FORK(),
                        &[("agent", crate::control::agent_name(&req.agent))],
                    ),
                    pw_i18n::AGENT_REQUEST_SHARE(),
                ),
                RequestKind::Access(d) => (
                    pw_i18n::fill(
                        pw_i18n::AGENT_REQUEST_ACCESS(),
                        &[
                            ("agent", crate::control::agent_name(&req.agent)),
                            ("minutes", &(d.as_secs() / 60).to_string()),
                        ],
                    ),
                    pw_i18n::AGENT_REQUEST_ALLOW(),
                ),
                RequestKind::Decrypt => (
                    pw_i18n::fill(
                        pw_i18n::AGENT_REQUEST_DECRYPT(),
                        &[("agent", crate::control::agent_name(&req.agent))],
                    ),
                    pw_i18n::AGENT_REQUEST_ALLOW(),
                ),
                RequestKind::Contents => (
                    pw_i18n::fill(
                        pw_i18n::AGENT_REQUEST_CONTENTS(),
                        &[("agent", crate::control::agent_name(&req.agent))],
                    ),
                    pw_i18n::AGENT_REQUEST_ALLOW(),
                ),
                RequestKind::SignIn(site) => (
                    pw_i18n::fill(
                        pw_i18n::AGENT_REQUEST_SIGN_IN(),
                        &[
                            ("agent", crate::control::agent_name(&req.agent)),
                            ("site", site),
                        ],
                    ),
                    pw_i18n::AGENT_REQUEST_ALLOW(),
                ),
                RequestKind::SaveSignIn(site) => (
                    pw_i18n::fill(
                        pw_i18n::AGENT_REQUEST_SAVE_SIGN_IN(),
                        &[
                            ("agent", crate::control::agent_name(&req.agent)),
                            ("site", site),
                        ],
                    ),
                    pw_i18n::AGENT_REQUEST_ALLOW(),
                ),
                RequestKind::SaveSharedSignIn(site) => (
                    pw_i18n::fill(
                        pw_i18n::AGENT_REQUEST_SAVE_SHARED_SIGN_IN(),
                        &[
                            ("agent", crate::control::agent_name(&req.agent)),
                            ("site", site),
                        ],
                    ),
                    pw_i18n::AGENT_REQUEST_ALLOW(),
                ),
                RequestKind::RemoveSignIn(site) => (
                    pw_i18n::fill(
                        pw_i18n::AGENT_REQUEST_REMOVE_SIGN_IN(),
                        &[
                            ("agent", crate::control::agent_name(&req.agent)),
                            ("site", site),
                        ],
                    ),
                    pw_i18n::AGENT_REQUEST_ALLOW(),
                ),
                RequestKind::RemoveSharedSignIn(site) => (
                    pw_i18n::fill(
                        pw_i18n::AGENT_REQUEST_REMOVE_SHARED_SIGN_IN(),
                        &[
                            ("agent", crate::control::agent_name(&req.agent)),
                            ("site", site),
                        ],
                    ),
                    pw_i18n::AGENT_REQUEST_ALLOW(),
                ),
                RequestKind::ExportData => (
                    pw_i18n::fill(
                        pw_i18n::AGENT_REQUEST_EXPORT(),
                        &[("agent", crate::control::agent_name(&req.agent))],
                    ),
                    pw_i18n::AGENT_REQUEST_ALLOW(),
                ),
                RequestKind::ImportData => (
                    pw_i18n::fill(
                        pw_i18n::AGENT_REQUEST_IMPORT(),
                        &[("agent", crate::control::agent_name(&req.agent))],
                    ),
                    pw_i18n::AGENT_REQUEST_ALLOW(),
                ),
                RequestKind::Act { site, method } => (
                    pw_i18n::fill(
                        pw_i18n::AGENT_REQUEST_ACT(),
                        &[
                            ("agent", crate::control::agent_name(&req.agent)),
                            ("site", site),
                            ("action", act_words(method)),
                        ],
                    ),
                    pw_i18n::AGENT_REQUEST_ALLOW(),
                ),
                RequestKind::Send {
                    site,
                    button,
                    fields,
                    files,
                    how,
                    ..
                } => {
                    bar.always
                        .setTitle(&NSString::from_str(pw_i18n::AGENT_REQUEST_SEND_ALWAYS()));
                    bar.always.setTag(isize::from(!site.is_empty()));
                    bar.always.setHidden(site.is_empty());
                    bar.more
                        .setTitle(&NSString::from_str(pw_i18n::AGENT_REQUEST_SEND_MORE()));
                    bar.more.setHidden(!send_cut(fields));
                    (
                        send_words(&req.agent, site, button, fields, *files, *how),
                        // A press or a request is sent; a reload or a yes to the page is allowed.
                        match how {
                            SendHow::Press | SendHow::Request => pw_i18n::AGENT_REQUEST_SEND_GO(),
                            SendHow::Reload | SendHow::Answer => pw_i18n::AGENT_REQUEST_ALLOW(),
                        },
                    )
                }
            };
            bar.label
                .setStringValue(&NSString::from_str(&ui::one_line(&text)));
            bar.button.setTitle(&NSString::from_str(button));
            bar.button.setEnabled(shareable);
            bar.secondary
                .setTitle(&NSString::from_str(pw_i18n::AGENT_REQUEST_DENY()));
            bar.secondary.setHidden(false);
            bar.view.setHidden(false);
            // Which buttons fit is decided by the bar's width.
            bar.view.relayout();
        } else if let Some(req) = self.help_for_bar() {
            // An agent asks the user to do something in its tab: shown on whatever tab the user is on, until answered.
            request_shown = true;
            help_shown = Some(req.tab);
            let here = active == Some(req.tab);
            let taken = here && self.is_taken_over(req.tab);
            let words = [
                ("agent", crate::control::agent_name(&req.agent)),
                ("reason", req.reason.as_str()),
            ];
            let (text, button) = if taken {
                (
                    pw_i18n::fill(pw_i18n::AGENT_REQUEST_HELP_TAKEN(), &words),
                    pw_i18n::AGENT_BAR_GIVE_BACK(),
                )
            } else if here {
                (
                    pw_i18n::fill(pw_i18n::AGENT_REQUEST_HELP_HERE(), &words),
                    pw_i18n::AGENT_BAR_TAKE_OVER(),
                )
            } else {
                (
                    pw_i18n::fill(pw_i18n::AGENT_REQUEST_HELP(), &words),
                    pw_i18n::AGENT_REQUEST_GO_TO_TAB(),
                )
            };
            let more = self.open_help().count() - 1;
            let text = if more > 0 {
                let count = more.to_string();
                format!(
                    "{text} · {}",
                    pw_i18n::fill(pw_i18n::AGENT_REQUEST_HELP_MORE(), &[("count", &count)])
                )
            } else {
                text
            };
            bar.label
                .setStringValue(&NSString::from_str(&ui::one_line(&text)));
            bar.button.setTitle(&NSString::from_str(button));
            bar.button.setEnabled(true);
            bar.secondary
                .setTitle(&NSString::from_str(pw_i18n::AGENT_REQUEST_DECLINE()));
            bar.secondary.setHidden(taken);
            bar.view.setHidden(false);
        } else {
            let agent = active.and_then(|id| match &self.model.get(id)?.owner {
                Owner::Agent(name) => Some(name.clone()),
                Owner::Human => None,
            });
            bar.secondary.setHidden(agent.is_none());
            bar.secondary
                .setTitle(&NSString::from_str(pw_i18n::AGENT_BAR_STOP()));
            bar.button.setEnabled(true);
            let granted = active.and_then(|id| Some((id, self.access_holder(id)?)));
            match agent {
                None if granted.is_some() => {
                    let (id, holder) = granted.expect("checked");
                    let left = self.tabs.get(&id).and_then(|e| e.grant.as_ref()).map(|g| {
                        g.until
                            .saturating_duration_since(Instant::now())
                            .as_secs()
                            .div_ceil(60)
                    });
                    let text = pw_i18n::fill(
                        pw_i18n::AGENT_BAR_GRANTED(),
                        &[
                            ("agent", crate::control::agent_name(&holder)),
                            ("minutes", &left.unwrap_or(0).to_string()),
                        ],
                    );
                    bar.label
                        .setStringValue(&NSString::from_str(&ui::one_line(&text)));
                    bar.button
                        .setTitle(&NSString::from_str(pw_i18n::AGENT_BAR_REVOKE()));
                    bar.secondary.setHidden(true);
                    bar.view.setHidden(false);
                }
                None => bar.view.setHidden(true),
                Some(agent) => {
                    let name = crate::control::agent_name(&agent);
                    let taken = active
                        .and_then(|id| self.tabs.get(&id))
                        .is_some_and(|e| e.taken_over);
                    let (text, button) = if taken {
                        (pw_i18n::AGENT_BAR_PAUSED(), pw_i18n::AGENT_BAR_GIVE_BACK())
                    } else {
                        (pw_i18n::AGENT_BAR_WORKING(), pw_i18n::AGENT_BAR_TAKE_OVER())
                    };
                    let last = active
                        .and_then(|id| self.tabs.get(&id))
                        .and_then(|e| e.last_action.clone());
                    let hint = !taken && self.hint_until.is_some_and(|t| t > Instant::now());
                    let done = !taken
                        && active
                            .and_then(|id| self.tabs.get(&id))
                            .is_some_and(|e| e.paw_done);
                    bar.secondary.setHidden(done);
                    let text = match last {
                        _ if done => pw_i18n::fill(pw_i18n::AGENT_BAR_DONE(), &[("agent", name)]),
                        _ if hint => pw_i18n::fill(pw_i18n::AGENT_BAR_LOCKED(), &[("agent", name)]),
                        Some(action) if !taken => pw_i18n::fill(
                            pw_i18n::AGENT_BAR_WORKING_LAST(),
                            &[("agent", name), ("action", &action)],
                        ),
                        _ => pw_i18n::fill(text, &[("agent", name)]),
                    };
                    bar.label
                        .setStringValue(&NSString::from_str(&ui::one_line(&text)));
                    bar.button.setTitle(&NSString::from_str(button));
                    bar.view.setHidden(false);
                }
            }
        }
        bar.eye.setHidden(
            request_shown
                || active
                    .and_then(|id| self.tabs.get(&id))
                    .is_none_or(|e| e.page.is_none() || e.overlay != Overlay::None),
        );
        // Filled while it is open.
        let eye = if self.inspector.is_some() {
            "eye.fill"
        } else {
            "eye"
        };
        let purple = colors::agent();
        ui::set_button_symbol_colored(&bar.eye, eye, pw_i18n::INSPECTOR_EYE(), Some(&[&*purple]));
        // A request: the orange stripe on the bar's leading edge, which pulses when one more has come.
        bar.stripe.setHidden(!request_shown);
        let requests = self.open_requests();
        if request_shown && requests > self.bar_requests_seen {
            ui::pulse_once(&bar.stripe);
        }
        bar.view.relayout();
        bar.view.setNeedsDisplay(true);
        self.bar_requests_seen = requests;
        self.bar_help = help_shown;
        crate::app::schedule_dock_badge();
        // The bar takes room above the page: keep the shown page's frame in step (through the stage, the stage's).
        // Only where the page sits in the content area: in element full screen WebKit has moved it into a window of
        // its own and sized it to the screen, and gives it back when full screen ends (a state change: placed
        // then).
        if self.glass_tab.is_some() {
            self.place_glass();
        } else if let Some(id) = active
            && let Some(page) = self.tabs.get(&id).and_then(|e| e.page.clone())
            && self.shown_page == Some(id)
            && self.in_content(page.webview())
        {
            self.place_page(id, page.webview());
        }
        self.place_inspector();
    }

    /// Queues an agent's request for a copy of the user's tab; `reply` gets the new tab, or `None` if declined. With
    /// `allowed` (the user's setting allows it, D-42) it is answered yes at once, without the bar.
    pub fn request_fork(
        &mut self,
        allowed: bool,
        id: u64,
        agent: String,
        kind: RequestKind,
        reply: std::sync::mpsc::Sender<Option<TabId>>,
    ) {
        let req = ForkRequest {
            id,
            agent,
            kind,
            reply,
        };
        if allowed {
            return self.give(req, true);
        }
        self.fork_requests.push_back(req);
        // The bar, the asking agent's tabs (their dot) and the Dock's count.
        self.refresh_all();
    }

    /// Drops a request whose caller stopped waiting.
    fn has_requests(&self) -> bool {
        !self.fork_requests.is_empty()
            || !self.secret_requests.is_empty()
            || self.open_help().next().is_some()
    }

    /// Help requests still waiting for the user (not those answered while no call waited).
    fn open_help(&self) -> impl Iterator<Item = &HelpRequest> {
        self.help_requests.iter().filter(|r| r.answer.is_none())
    }

    /// The requests waiting for the user's answer in this window (the Dock's count).
    pub fn open_requests(&self) -> usize {
        self.fork_requests.len() + self.secret_requests.len() + self.open_help().count()
    }

    /// Test hooks: whether the tab shows the attention dot (its strip item's, as drawn).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn tab_needs_you(&self, tab: TabId) -> bool {
        self.strip.badge_shown(tab)
    }

    /// Whether `agent` waits for the user's answer here (its tabs show the attention dot).
    fn waits_for_user(&self, agent: &str) -> bool {
        self.fork_requests.iter().any(|r| r.agent == agent)
            || self.secret_requests.iter().any(|r| r.agent == agent)
            || self.open_help().any(|r| r.agent == agent)
    }

    /// An agent asks the user to do something in its tab `tab` (`page.ask_help`). A request already open for that
    /// tab takes the new call (and reason) instead of a second one.
    pub fn request_help(
        &mut self,
        id: u64,
        agent: String,
        tab: TabId,
        reason: String,
        reply: std::sync::mpsc::Sender<HelpAnswer>,
    ) {
        if let Some(i) = self.help_requests.iter().position(|r| r.tab == tab) {
            // Answered meanwhile (after the last call timed out): this call gets the answer now.
            if let Some(answer) = self.help_requests[i].answer {
                self.help_requests.remove(i);
                let _ = reply.send(answer);
                return self.refresh_all();
            }
            let r = &mut self.help_requests[i];
            r.id = id;
            r.reason = reason;
            r.reply = Some(reply);
            r.generation += 1;
        } else {
            self.help_requests.push_back(HelpRequest {
                id,
                agent,
                tab,
                reason,
                reply: Some(reply),
                answer: None,
                generation: 0,
            });
        }
        self.refresh_all();
    }

    /// The call waiting on help request `id` timed out: the request stays `HELP_GRACE_SECS` for the next call.
    pub fn orphan_help(&mut self, id: u64) {
        let Some(r) = self.help_requests.iter_mut().find(|r| r.id == id) else {
            return;
        };
        r.reply = None;
        r.generation += 1;
        let (tab, generation) = (r.tab, r.generation);
        let me = self.me.clone();
        after(HELP_GRACE_SECS, move || {
            with(&me, move |w| {
                let before = w.help_requests.len();
                w.help_requests
                    .retain(|r| !(r.tab == tab && r.reply.is_none() && r.generation == generation));
                if w.help_requests.len() != before {
                    w.refresh_all();
                }
            })
        });
    }

    /// Answers the help request for `tab`, if one is open. With no call waiting (the last one timed out), the
    /// answer waits for the agent's next call, as long as the request would have.
    fn answer_help(&mut self, tab: TabId, answer: HelpAnswer) {
        let Some(i) = self
            .help_requests
            .iter()
            .position(|r| r.tab == tab && r.answer.is_none())
        else {
            return;
        };
        if self.help_requests[i].reply.is_some() {
            if let Some(r) = self.help_requests.remove(i)
                && let Some(reply) = r.reply
            {
                let _ = reply.send(answer);
            }
        } else {
            self.help_requests[i].answer = Some(answer);
        }
        self.refresh_all();
    }

    /// The call waiting on help request `id` stopped (agent control was turned off): the request goes.
    pub fn withdraw_help(&mut self, id: u64) {
        let before = self.help_requests.len();
        self.help_requests.retain(|r| r.id != id);
        if self.help_requests.len() != before {
            self.refresh_all();
        }
    }

    /// The help request the bar shows: the one for the tab the user looks at, else the oldest. Not on another
    /// agent's tab: there the bar is that tab's (its Take Over and Stop stay in reach); the dot and the Dock tell.
    fn help_for_bar(&self) -> Option<&HelpRequest> {
        let active = self.model.active();
        if let Some(r) = self.open_help().find(|r| Some(r.tab) == active) {
            return Some(r);
        }
        if active.is_some_and(|t| self.is_agent_tab(t)) {
            return None;
        }
        self.open_help().next()
    }

    /// An agent asks the user for a value for a field of its page (`act.fill_secret`).
    pub fn request_secret(
        &mut self,
        id: u64,
        agent: String,
        field: String,
        site: String,
        reply: std::sync::mpsc::Sender<Option<String>>,
    ) {
        self.secret_requests.push_back(SecretRequest {
            id,
            agent,
            field,
            site,
            text: None,
            reply,
        });
        self.refresh_all();
    }

    /// The assistant needs a provider's key: asked in the browser's bar, where secrets are typed, never in the
    /// panel's page; kept sealed by the browser.
    fn ask_assistant_key(&mut self, provider: String) {
        let Some(name) = crate::assistant::key_provider_name(&provider) else {
            return;
        };
        // Asked for another one before that was typed: this is the one meant.
        self.secret_requests.retain(|r| r.text.is_none());
        let (tx, rx) = std::sync::mpsc::channel::<Option<String>>();
        self.secret_requests.push_back(SecretRequest {
            id: u64::MAX - self.secret_requests.len() as u64,
            agent: "Paw".into(),
            field: name.into(),
            site: String::new(),
            text: Some(pw_i18n::ASSISTANT_KEY_REQUEST().replace("{provider}", name)),
            reply: tx,
        });
        self.refresh_all();
        std::thread::spawn(move || {
            // An error: another question took this one's place, and that one answers for itself.
            let Ok(answer) = rx.recv() else { return };
            let key = answer.map(|k| k.trim().to_string());
            dispatch2::DispatchQueue::main().exec_async(move || {
                match key.filter(|k| !k.is_empty()) {
                    Some(key) => crate::assistant::give_key(&provider, key),
                    None => crate::assistant::no_key(&provider),
                }
            });
        });
    }

    pub fn cancel_secret(&mut self, id: u64) {
        let before = self.secret_requests.len();
        self.secret_requests.retain(|r| r.id != id);
        if before != self.secret_requests.len() {
            self.agent_bar
                .secret
                .setStringValue(&NSString::from_str(""));
        }
        self.refresh_all();
    }

    fn answer_secret(&mut self, give: bool) {
        let Some(req) = self.secret_requests.pop_front() else {
            return;
        };
        let field = &self.agent_bar.secret;
        let value = field.stringValue().to_string();
        // Never left in the field for the next request.
        field.setStringValue(&NSString::from_str(""));
        let _ = req.reply.send((give && !value.is_empty()).then_some(value));
        self.refresh_all();
    }

    /// Whether what the user does in the shown tab is being recorded.
    pub fn is_recording(&self) -> bool {
        self.model
            .active()
            .and_then(|tab| self.tabs.get(&tab))
            .and_then(|entry| entry.recording.as_ref())
            .is_some_and(|r| r.active)
    }

    /// Starts or stops recording what the user does in the shown tab; `true` while recording.
    pub fn toggle_recording(&mut self) -> bool {
        let Some(tab) = self.model.active() else {
            return false;
        };
        let weak = self.me.clone();
        let Some(entry) = self.tabs.get_mut(&tab) else {
            return false;
        };
        let Some(page) = entry.page.clone() else {
            return false;
        };
        if entry.recording.as_ref().is_some_and(|r| r.active) {
            page.stop_recording();
            if let Some(r) = entry.recording.as_mut() {
                r.active = false;
            }
            // The heading to check at the end, read once the page answers.
            page.call_isolated(
                "return globalThis.__pw ? __pw.mainHeading().text : '';",
                move |r| {
                    let heading = r.ok().filter(|h| !h.is_empty());
                    defer(move || {
                        with(&weak, move |w| {
                            if let Some(rec) =
                                w.tabs.get_mut(&tab).and_then(|e| e.recording.as_mut())
                            {
                                rec.heading = heading;
                            }
                        })
                    });
                },
            );
            false
        } else {
            entry.recording = Some(Recording {
                active: true,
                entries: vec![
                    serde_json::json!({ "kind": "start", "url": page.url().unwrap_or_default() }),
                ],
                heading: None,
            });
            page.start_recording(&crate::control::recorder_source());
            true
        }
    }

    /// File → Save Page As (⌘S): asks where, then saves the shown page as a web archive (the document with its images
    /// and styles, in one file Purowser and Safari open).
    pub fn save_page_dialog(&self) {
        let Some(page) = self.active_page() else {
            return;
        };
        if page.shows_own_page() {
            return;
        }
        let name = file_name_from_title(&page.title(), "webarchive");
        let panel = objc2_app_kit::NSSavePanel::savePanel(self.mtm);
        panel.setNameFieldStringValue(&NSString::from_str(&name));
        let panel_c = panel.clone();
        let me = self.me.clone();
        let block = RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
            if response != objc2_app_kit::NSModalResponseOK {
                return;
            }
            let Some(path) = panel_c
                .URL()
                .and_then(|u| u.path())
                .map(|p| std::path::PathBuf::from(p.to_string()))
            else {
                return;
            };
            let me = me.clone();
            defer(move || {
                with(&me, move |w| {
                    w.save_page(&path);
                })
            });
        });
        panel.beginSheetModalForWindow_completionHandler(&self.window, &block);
    }

    /// Saves the shown page's web archive at `path` (written off the main thread).
    pub fn save_page(&self, path: &std::path::Path) -> bool {
        let Some(page) = self.active_page() else {
            return false;
        };
        let path = path.to_path_buf();
        page.web_archive(move |data| {
            let Some(data) = data else { return };
            std::thread::spawn(move || {
                let written = std::fs::write(&path, data); // io-ok: a background thread
                if let Err(e) = written {
                    eprintln!("purowser: saving the page failed: {e}");
                }
            });
        });
        true
    }

    /// File → Open File (⌘O): a page, web archive, PDF, text or image file from this Mac, in a new tab.
    pub fn open_file_dialog(&self) {
        let panel = objc2_app_kit::NSOpenPanel::openPanel(self.mtm);
        panel.setCanChooseDirectories(false);
        panel.setAllowsMultipleSelection(false);
        let panel_c = panel.clone();
        let me = self.me.clone();
        let block = RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
            if response != objc2_app_kit::NSModalResponseOK {
                return;
            }
            let Some(path) = panel_c
                .URL()
                .and_then(|u| u.path())
                .map(|p| std::path::PathBuf::from(p.to_string()))
            else {
                return;
            };
            let me = me.clone();
            defer(move || with(&me, move |w| w.open_file(&path)));
        });
        panel.beginSheetModalForWindow_completionHandler(&self.window, &block);
    }

    /// Opens a file from this Mac in a new tab after the shown one.
    pub fn open_file(&mut self, path: &std::path::Path) {
        let from = self.model.active();
        let id = self.model.open(Owner::Human, None, Placement::End, true);
        let page = self.make_page(id, None);
        page.load_file(path);
        self.tabs
            .insert(id, TabEntry::new(Some(page), Overlay::None, true));
        if let Some(i) = from.and_then(|t| self.model.index_of(t)) {
            self.model.move_tab(id, i + 1);
        }
        self.refresh_all();
    }

    /// View → View Source: the shown page's source as it came from the server (not the live DOM), in a new tab right
    /// after it, as text.
    pub fn view_source(&self) {
        let Some(page) = self.active_page() else {
            return;
        };
        let url = page.url().unwrap_or_default();
        // The browser's own pages have no source to show and nothing to inspect (what they show is the user's); a
        // source shown is its own.
        if page.shows_own_page()
            || pw_core::source_view::target(&format!("view-source:{url}")).is_none()
        {
            return;
        }
        let me = self.me.clone();
        // An agent's page runs nothing for the user: its live document, from WebKit's web archive.
        if self.model.active().is_some_and(|t| self.is_agent_tab(t)) {
            page.main_resource(move |resource| {
                let Some(resource) = resource else {
                    return;
                };
                let source = resource.text();
                defer(move || with(&me, move |w| w.open_source_tab(&url, source)));
            });
            return;
        }
        // The document as the server sent it: fetched again from the HTTP cache with the page's own cookies, in
        // Purowser's script world (WebKit's web archive gives the live DOM), and read in the encoding the page was
        // read in (a response's `text()` is always UTF-8). A page whose policy refuses the fetch shows its live DOM
        // instead.
        let fallback = page.clone();
        page.call_isolated(
            "const r = await fetch(location.href, {cache: 'force-cache', credentials: 'include'}); \
             const bytes = await r.arrayBuffer(); let reader; \
             try { reader = new TextDecoder(document.characterSet); } catch (e) { reader = new TextDecoder(); } \
             return reader.decode(bytes);",
            move |answer| match answer {
                Ok(source) if !source.is_empty() => {
                    defer(move || with(&me, move |w| w.open_source_tab(&url, source)));
                }
                _ => fallback.main_resource(move |resource| {
                    let Some(resource) = resource else {
                        return;
                    };
                    let source = resource.text();
                    defer(move || with(&me, move |w| w.open_source_tab(&url, source)));
                }),
            },
        );
    }

    /// Opens `view-source:<url>` in a new tab right after the active one, with the `source` the page fetched
    /// (`view_source::hand_over`).
    fn open_source_tab(&mut self, url: &str, source: String) {
        crate::view_source::hand_over(url, source);
        let from = self.model.active();
        let id = self
            .model
            .open(Owner::Human, from, Placement::AfterOpener, true);
        let page = self.make_page(id, None);
        let address = pw_core::source_view::address(url);
        page.load_url(&address);
        if let Some(t) = self.model.get_mut(id) {
            t.url = address;
        }
        self.tabs
            .insert(id, TabEntry::new(Some(page), Overlay::None, true));
        self.refresh_all();
    }

    /// Settings → a trackpad pinch magnifies: the user's pages (never an agent's).
    /// The pinch turned on or off in Settings. On, a pinch on the user's pages is scaled by the browser (decided
    /// at each pinch, `pinch`); off, a page a pinch magnified goes back to its size.
    pub fn apply_pinch_zoom(&self, on: bool) {
        if on {
            return;
        }
        for (id, e) in &self.tabs {
            if !self.is_agent_tab(*id)
                && let Some(p) = &e.page
            {
                p.pinch_off();
            }
        }
    }

    /// View → Developer → Allow Web Inspector: the user's pages (never an agent's) can be inspected.
    pub fn apply_web_inspector(&self, on: bool) {
        for (id, e) in &self.tabs {
            if !self.is_agent_tab(*id)
                && let Some(p) = &e.page
            {
                p.set_inspectable((on || cfg!(debug_assertions)) && !p.shows_own_page());
            }
        }
    }

    /// Whether `tab` shows one of the browser's own pages (by its document, `Page::shows_own_page`).
    fn shows_own_page(&self, tab: TabId) -> bool {
        self.page_of(tab).is_some_and(|p| p.shows_own_page())
            || crate::internal_pages::is_internal(&self.tab_url(tab))
    }

    /// ⌥⌘I: the Web Inspector for the shown page (turning inspection on first if needed). Not for an agent's tab.
    pub fn show_web_inspector(&mut self) {
        let Some(tab) = self.model.active() else {
            return;
        };
        if self.is_agent_tab(tab) || self.shows_own_page(tab) {
            return;
        }
        if !crate::app::web_inspector_allowed() {
            crate::app::set_web_inspector(true);
        }
        self.close_inspector();
        if let Some(p) = self.active_page() {
            p.set_inspectable(true);
            p.show_inspector();
        }
    }

    /// Whether the shown page can be inspected (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn active_inspectable(&self) -> bool {
        self.active_page().is_some_and(|p| p.is_inspectable())
    }

    /// The shown page's Web Inspector: (shown, docked) (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn active_inspector(&self) -> (bool, Option<bool>) {
        self.active_page()
            .map_or((false, None), |p| p.inspector_state())
    }

    /// The shown page as a print job: paginated to the paper's width (WebKit's print operation, whose view needs the
    /// web view's size or it prints blank); saved to `save_to` as a PDF instead of printed when given.
    fn print_operation(
        &self,
        save_to: Option<&std::path::Path>,
    ) -> Option<Retained<objc2_app_kit::NSPrintOperation>> {
        use objc2_app_kit::{NSPrintInfo, NSPrintingPaginationMode};
        let page = self.active_page()?;
        let info = objc2_foundation::NSCopying::copy(&*NSPrintInfo::sharedPrintInfo());
        info.setHorizontalPagination(NSPrintingPaginationMode::Fit);
        info.setVerticallyCentered(false);
        if let Some(path) = save_to {
            let url = objc2_foundation::NSURL::fileURLWithPath(&NSString::from_str(
                &path.to_string_lossy(),
            ));
            let dict = unsafe { info.dictionary() };
            unsafe {
                dict.setObject_forKey(
                    objc2_app_kit::NSPrintSaveJob,
                    objc2::runtime::ProtocolObject::from_ref(objc2_app_kit::NSPrintJobDisposition),
                );
                dict.setObject_forKey(
                    &*url,
                    objc2::runtime::ProtocolObject::from_ref(objc2_app_kit::NSPrintJobSavingURL),
                );
            }
        }
        let op = unsafe { page.webview().printOperationWithPrintInfo(&info) };
        if let Some(view) = op.view() {
            view.setFrame(page.webview().bounds());
        }
        op.setShowsPrintPanel(save_to.is_none());
        op.setShowsProgressPanel(save_to.is_none());
        Some(op)
    }

    /// ⌘P: the system's print panel for the shown page, as a sheet on the window.
    pub fn print_page(&self) {
        if self.active_page().is_some_and(|p| p.shows_own_page()) {
            return;
        }
        if let Some(op) = self.print_operation(None) {
            unsafe {
                op.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
                    &self.window,
                    None,
                    None,
                    std::ptr::null_mut(),
                )
            };
        }
    }

    /// File → Export as PDF: asks where, then saves the shown page as a paginated PDF (as printing it to a file).
    pub fn export_pdf_dialog(&self) {
        let Some(page) = self.active_page() else {
            return;
        };
        let name = file_name_from_title(&page.title(), "pdf");
        let panel = objc2_app_kit::NSSavePanel::savePanel(self.mtm);
        panel.setNameFieldStringValue(&NSString::from_str(&name));
        let panel_c = panel.clone();
        let me = self.me.clone();
        let block = RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
            if response != objc2_app_kit::NSModalResponseOK {
                return;
            }
            let Some(path) = panel_c
                .URL()
                .and_then(|u| u.path())
                .map(|p| std::path::PathBuf::from(p.to_string()))
            else {
                return;
            };
            // After the panel's sheet has gone.
            let me = me.clone();
            defer(move || {
                with(&me, move |w| {
                    w.export_pdf(&path);
                })
            });
        });
        panel.beginSheetModalForWindow_completionHandler(&self.window, &block);
    }

    /// Starts saving the shown page as a paginated PDF at `path` (no panels). It runs window-modal: WebKit renders the
    /// pages through the run loop, so a blocking `runOperation` would wait forever.
    pub fn export_pdf(&self, path: &std::path::Path) -> bool {
        let Some(op) = self.print_operation(Some(path)) else {
            return false;
        };
        unsafe {
            op.runOperationModalForWindow_delegate_didRunSelector_contextInfo(
                &self.window,
                None,
                None,
                std::ptr::null_mut(),
            )
        };
        true
    }

    /// Asks where to save the shown tab's recording as a test (`.py`: pytest; `.js`: a `script.run` program).
    pub fn export_recording_dialog(&self) {
        let Some(r) = self.recording() else {
            return;
        };
        let (entries, heading) = (r.entries.clone(), r.heading.clone());
        self.ask_where("test_recording.py", move |path| {
            let Some(path) = path else { return };
            let (format, name) = test_file(&path);
            let code =
                crate::control::recording_to_test(&entries, heading.as_deref(), format, &name);
            let _ = std::fs::write(&path, code); // io-ok: the user's save, once, on their click
        });
    }

    /// Asks where a file goes, over the window: `done` gets the place, or nothing when the user doesn't want it.
    fn ask_where(&self, name: &str, done: impl Fn(Option<std::path::PathBuf>) + 'static) {
        // (Tests: into the downloads folder, without a panel.)
        if requests::auto_policy().is_some() {
            return done(Some(requests::downloads_dir().join(name)));
        }
        let panel = objc2_app_kit::NSSavePanel::savePanel(self.mtm);
        panel.setNameFieldStringValue(&NSString::from_str(name));
        let asked = panel.clone();
        let block = RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
            let path = asked.URL().and_then(|u| u.path());
            let path = path.filter(|_| response == objc2_app_kit::NSModalResponseOK);
            done(path.map(|p| p.to_string().into()));
        });
        panel.beginSheetModalForWindow_completionHandler(&self.window, &block);
    }

    /// Applies the session's resource policy to every agent tab with a live page.
    pub fn apply_content_rules(&self, rules: Option<&objc2_web_kit::WKContentRuleList>) {
        for t in self.model.tabs() {
            if t.owner.is_agent()
                && let Some(entry) = self.tabs.get(&t.id)
                && let Some(page) = entry.page.as_ref()
            {
                page.set_content_rules(rules);
                // A light tab keeps its own rules over the session's.
                if entry.light
                    && let Some(light) = crate::resources::light()
                {
                    page.add_content_rules(&light);
                }
            }
        }
    }

    /// The shown tab's recording (finished or not).
    pub fn recording(&self) -> Option<&Recording> {
        self.model
            .active()
            .and_then(|t| self.tabs.get(&t))
            .and_then(|e| e.recording.as_ref())
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn set_agent_secret(&self, text: &str) -> bool {
        if self.agent_bar.secret.isHidden() {
            return false;
        }
        self.agent_bar
            .secret
            .setStringValue(&NSString::from_str(text));
        true
    }

    pub fn cancel_fork(&mut self, id: u64) {
        self.fork_requests.retain(|r| r.id != id);
        self.refresh_all();
    }

    fn answer_fork(&mut self, share: bool) {
        let Some(req) = self.fork_requests.pop_front() else {
            return;
        };
        self.give(req, share);
    }

    /// Answers an agent's request: yes (`share`) gives what it asked for, about the tab the user is looking at.
    fn give(&mut self, req: ForkRequest, share: bool) {
        // Never one of the browser's own pages: a copy or access would hand the agent the user's history.
        let source = self
            .model
            .active()
            .filter(|id| !self.is_agent_tab(*id))
            .filter(|id| !self.shows_own_page(*id));
        let given = match (share, source, req.kind) {
            (true, Some(src), RequestKind::Copy) => {
                self.fork_tab(src, Owner::Agent(req.agent.clone()))
            }
            (true, Some(src), RequestKind::Access(d)) => {
                if let Some(entry) = self.tabs.get_mut(&src) {
                    entry.grant = Some(Grant {
                        agent: req.agent.clone(),
                        until: Instant::now() + d,
                    });
                }
                let page = crate::control::page_id(self.id, src);
                crate::events::publish(
                    &req.agent,
                    page,
                    "tab.access_granted",
                    serde_json::Value::Null,
                );
                self.net_sync(src);
                Some(src)
            }
            (true, _, RequestKind::Decrypt) => {
                crate::net::set_decrypt(true);
                // Not about a tab: any value means yes.
                Some(TabId(0))
            }
            (true, _, RequestKind::Contents) => {
                crate::net::set_contents(true);
                Some(TabId(0))
            }
            (true, _, RequestKind::SignIn(site)) => {
                // The user's leave for this agent and site, remembered.
                let _ = crate::credentials::grant(&req.agent, &site);
                Some(TabId(0))
            }
            (
                true,
                _,
                RequestKind::ExportData
                | RequestKind::ImportData
                | RequestKind::Act { .. }
                | RequestKind::Send { .. }
                | RequestKind::SaveSignIn(_)
                | RequestKind::SaveSharedSignIn(_)
                | RequestKind::RemoveSignIn(_)
                | RequestKind::RemoveSharedSignIn(_),
            ) => Some(TabId(0)),
            _ => None,
        };
        let _ = req.reply.send(given);
        self.refresh_all();
    }

    /// The notes button: opens (or closes) the user's note for the shown site.
    /// Opens the assistant's panel beside the page area, or closes it. Closed, nothing of it remains: its
    /// page and the page's process go with it.
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn toggle_assistant_for_test(&mut self) {
        self.toggle_assistant();
    }

    fn toggle_assistant(&mut self) {
        if self.close_assistant() {
            return;
        }
        // Not in a private window: what the assistant reads goes to a model provider (D-43).
        if !crate::app::assistant_enabled() || self.config.private {
            return;
        }
        let Some(root) = (unsafe { self.content.superview() }) else {
            return;
        };
        let weak = self.me.clone();
        let panel = crate::assistant::AssistantPanel::open(self.mtm, self.beside(), move |event| {
            // From a WebKit callback: never the window's state in place.
            let w = weak.clone();
            defer(move || with(&w, move |w| w.on_assistant(event)));
        });
        root.addSubview(panel.view());
        self.assistant = Some(panel);
        self.layout();
        // The sign-in with the model provider is read now, the first time the assistant is opened, and not at
        // launch: unused, the assistant asks the Keychain for nothing.
        crate::assistant::load_account();
    }

    /// Closes the assistant's panel; whether there was one.
    fn close_assistant(&mut self) -> bool {
        let Some(panel) = self.assistant.take() else {
            return false;
        };
        // What the user allowed "for now" ends with the panel, and its questions are withdrawn (a no).
        self.assistant_allowed.clear();
        self.assistant_waiting.clear();
        self.assistant_mode = crate::assistant::Mode::Ask;
        self.assistant_yolo = false;
        for id in self.assistant_asks.drain(..) {
            crate::assistant::answer_ask(id, crate::assistant::Choice::Refuse);
        }
        crate::control::assistant_closed();
        self.paw_is_done();
        let typed_in_it = self.first_responder_in(panel.view());
        panel.view().removeFromSuperview();
        // Released outside the current callback; its page's process exits once the view is gone.
        defer(move || drop(panel));
        self.layout();
        if typed_in_it && let Some(page) = self.active_page() {
            self.focus_page(page.webview());
        }
        true
    }

    fn on_assistant(&mut self, event: crate::assistant::Event) {
        match event {
            // Built: told its model again (the sign-in may have been read while it loaded).
            // Built (or built again, as after a reload): told its model again (the sign-in may have been read while
            // it loaded), and a fresh page starts a new conversation, so what is enforced starts over too.
            crate::assistant::Event::Ready => {
                self.assistant_mode = crate::assistant::Mode::Ask;
                self.assistant_yolo = false;
                if let Some(panel) = &self.assistant {
                    panel.set_model(None);
                }
            }
            crate::assistant::Event::SignIn => self.assistant_sign_in(),
            crate::assistant::Event::SignOut => crate::assistant::sign_out(),
            crate::assistant::Event::ChooseModel {
                provider,
                id,
                thinking,
            } => crate::assistant::choose_model(&provider, &id, &thinking),
            crate::assistant::Event::EnterKey(provider) => self.ask_assistant_key(provider),
            crate::assistant::Event::ForgetKey(provider) => {
                crate::assistant::forget_key(&provider);
            }
            crate::assistant::Event::ChooseProvider(provider) => {
                crate::assistant::choose_provider(&provider);
            }
            crate::assistant::Event::Mode(mode) => self.assistant_mode = mode,
            crate::assistant::Event::Approvals(a) => self.assistant_yolo = a == "yolo",
            crate::assistant::Event::Answer { id, choice } => {
                self.assistant_asks.retain(|i| *i != id);
                crate::assistant::answer_ask(id, choice);
            }
            crate::assistant::Event::Browser {
                id,
                name,
                arguments,
            } => {
                self.assistant_browser(id, name, arguments);
            }
            crate::assistant::Event::Close => {
                self.close_assistant();
            }
            // Tabs the assistant left open when it answered sleep: they keep their page for its next turn (a call
            // wakes one), and give the memory back meanwhile.
            // Never one the sleep policy keeps awake (loading, media, a dialog, a check, the user's help asked), one
            // whose sleep would lose a video's place, or one Paw typed into (a checkout left for the user's card).
            crate::assistant::Event::TurnEnded => {
                self.paw_is_done();
                let facts = self.sleep_facts();
                let left: Vec<TabId> = self
                    .model
                    .tabs()
                    .iter()
                    .filter(|t| t.owner == Owner::Agent(crate::control::ASSISTANT_AGENT.into()))
                    .filter(|t| {
                        facts
                            .iter()
                            .find(|f| f.id == t.id)
                            .is_some_and(|f| f.live && !f.busy && !f.loses_state)
                    })
                    .map(|t| t.id)
                    .collect();
                // Asked now, not from the last periodic look: what Paw typed a moment ago counts.
                for id in left {
                    let Some(page) = self.tabs.get(&id).and_then(|e| e.page.clone()) else {
                        continue;
                    };
                    let weak = self.me.clone();
                    page.call_isolated(PAGE_STATE_JS, move |r| {
                        let bits = r
                            .ok()
                            .and_then(|s| s.trim().parse::<u8>().ok())
                            .unwrap_or(1);
                        if bits != 0 {
                            return;
                        }
                        with(&weak, move |w| {
                            if w.sleep_tab(id, "assistant_turn_ended") {
                                crate::log::log("assistant: a tab it left open put to sleep");
                                w.refresh_all();
                            }
                        });
                    });
                }
            }
            // A link in an answer, pressed by the user: a new tab of theirs, for a web address only (the model
            // wrote the address: nothing else is ever opened from it).
            crate::assistant::Event::Open(url) => {
                if !(url.starts_with("https://") || url.starts_with("http://")) {
                    return;
                }
                let id = self.model.open(
                    Owner::Human,
                    self.model.active(),
                    Placement::AfterOpener,
                    true,
                );
                let page = self.make_page(id, None);
                page.load_url(&url);
                self.tabs
                    .insert(id, TabEntry::new(Some(page), Overlay::None, true));
                self.refresh_all();
            }
            crate::assistant::Event::Read { id, want } => self.assistant_read(id, want),
            crate::assistant::Event::Permission { id, choice } => {
                self.assistant_permission(id, choice);
            }
        }
    }

    /// The user pressed "sign in" in the assistant's panel: the provider's sign-in page opens in a tab of theirs
    /// (the one already open for it is shown again). The browser takes that tab's redirect when the provider
    /// sends it back (`assistant::sign_in_redirect`).
    fn assistant_sign_in(&mut self) {
        if let Some(tab) = self.assistant_sign_in.filter(|t| self.tabs.contains_key(t)) {
            return self.select_tab(tab);
        }
        let Some(url) = crate::assistant::begin_sign_in() else {
            return;
        };
        let id = self.model.open(
            Owner::Human,
            self.model.active(),
            Placement::AfterOpener,
            true,
        );
        let page = self.make_page(id, None);
        crate::assistant::sign_in_opened(page.webview() as *const _ as usize);
        page.load_url(&url);
        self.tabs
            .insert(id, TabEntry::new(Some(page), Overlay::None, true));
        self.assistant_sign_in = Some(id);
        self.refresh_all();
    }

    /// The assistant's sign-in changed, or one the user started ended (`outcome`): the panel is told its model.
    pub fn assistant_model_changed(&mut self, outcome: Option<crate::assistant::SignIn>) {
        if outcome.is_some_and(crate::assistant::SignIn::ends_sign_in) {
            self.assistant_sign_in = None;
        }
        if let Some(panel) = &self.assistant {
            panel.set_model(outcome);
        }
    }

    /// The model called one of the browser's tools. Only in Agent or Auto mode, as the panel's own choice
    /// says (the window's, not the page's); then run as the assistant's agent, off the main thread.
    fn assistant_browser(&mut self, id: u64, name: String, arguments: serde_json::Value) {
        use crate::assistant::Mode;
        let mode = self.assistant_mode;
        if mode == Mode::Ask {
            if let Some(panel) = &self.assistant {
                panel.answer_tool(
                    id,
                    serde_json::json!({ "content": [{ "type": "text", "text": "forbidden: Ask mode only reads the page: the user hasn't let you act" }], "isError": true }),
                );
            }
            return;
        }
        let weak = self.me.clone();
        crate::control::assistant_tool(
            self.id,
            self.assistant_yolo,
            name,
            arguments,
            move |result| {
                with(&weak, move |w| {
                    if let Some(panel) = &w.assistant {
                        panel.answer_tool(id, result);
                    }
                })
            },
        );
    }

    /// The browser asks the user something about a step of the assistant's (`assistant::ask_user`): in the panel,
    /// or no without one.
    pub fn assistant_ask(&mut self, id: u64, ask: serde_json::Value) {
        match &self.assistant {
            Some(panel) => {
                self.assistant_asks.push(id);
                panel.ask_step(id, ask);
            }
            None => crate::assistant::answer_ask(id, crate::assistant::Choice::Refuse),
        }
    }

    /// The site of `tab`'s page, if it shows one.
    fn site_of_tab(&self, tab: TabId) -> Option<String> {
        self.page_of(tab)
            .and_then(|p| p.url())
            .and_then(|u| pw_core::site_notes::site_of(&u))
    }

    /// The model asked to read the page beside the panel. Whether it may is the browser's to say, per tab: the
    /// user said "always", or allowed this tab on this site for now. A page with a sign-in or payment form asks
    /// each time, whatever "always" says. Without a grant the user is asked in the panel, and the request waits.
    fn assistant_read(&mut self, id: u64, want: crate::assistant::Want) {
        let target = self.model.active().and_then(|tab| {
            let page = self.page_of(tab)?;
            let site = self.site_of_tab(tab)?;
            Some((tab, page, site))
        });
        let Some((tab, page, site)) = target else {
            if let Some(panel) = &self.assistant {
                panel.answer_read(id, crate::assistant::Reading::NoPage);
            }
            return;
        };
        let weak = self.me.clone();
        crate::control::page_for_assistant(&page, &want.clone(), move |read| {
            // From a WebKit callback: never the window's state in place.
            defer(move || {
                with(&weak, move |w| {
                    w.assistant_read_ready(id, want, tab, site, read)
                })
            });
        });
    }

    fn assistant_read_ready(
        &mut self,
        id: u64,
        want: crate::assistant::Want,
        tab: TabId,
        site: String,
        read: Result<crate::control::PageForAssistant, String>,
    ) {
        use crate::assistant::Reading;
        let Some(panel) = &self.assistant else {
            return;
        };
        // Still the tab beside the panel, on the site that was read.
        let here = self.model.active() == Some(tab)
            && self.site_of_tab(tab).as_deref() == Some(site.as_str());
        let Some(read) = read.ok().filter(|_| here) else {
            return panel.answer_read(id, Reading::NoPage);
        };
        let always = crate::app::assistant_read() == pw_core::settings::AssistantRead::Always;
        let for_now = self
            .assistant_allowed
            .get(&tab)
            .is_some_and(|(allowed, on_sensitive)| {
                *allowed == site && (*on_sensitive || !read.sensitive)
            });
        if for_now || (always && !read.sensitive) {
            let title = self.page_of(tab).map(|p| p.title()).unwrap_or_default();
            let url = self.page_of(tab).and_then(|p| p.url()).unwrap_or_default();
            return panel.answer_read(
                id,
                Reading::Page {
                    title,
                    site,
                    page: crate::assistant::page_number(&url),
                    url: crate::net::mask_url(url),
                    text: read.text,
                    cut: read.cut,
                },
            );
        }
        // Asked first. What was read is dropped: once allowed the page is read again (it may have changed).
        self.assistant_waiting
            .push((id, tab, want, site, read.sensitive));
        panel.ask_permission(id, read.sensitive && always);
    }

    /// The user's answer about reading: for a waiting request, or for the notice of the first time the assistant
    /// opened (no request).
    fn assistant_permission(&mut self, id: Option<u64>, choice: crate::assistant::Choice) {
        use crate::assistant::Choice;
        use pw_core::settings::AssistantRead;
        let tab = match id {
            Some(id) => {
                let Some(at) = self.assistant_waiting.iter().position(|(i, ..)| *i == id) else {
                    return;
                };
                let (_, tab, want, site, sensitive) = self.assistant_waiting.remove(at);
                // The question was about one site. The tab has gone elsewhere since: the answer isn't about what
                // is there now, so nothing is allowed and nothing is read.
                if self.site_of_tab(tab).as_deref() != Some(site.as_str()) {
                    if let Some(panel) = &self.assistant {
                        panel.answer_read(id, crate::assistant::Reading::NoPage);
                    }
                    return;
                }
                Some((tab, want, sensitive))
            }
            None => self
                .model
                .active()
                .map(|tab| (tab, crate::assistant::Want::Page, false)),
        };
        let (tab, want, on_sensitive) = match tab {
            Some((tab, want, sensitive)) => (Some(tab), Some(want), sensitive),
            None => (None, None, false),
        };
        match choice {
            Choice::Always => crate::app::set_assistant_read(AssistantRead::Always),
            // Answered, and not for good: asked tab by tab from now on.
            Choice::Once | Choice::Refuse => {
                if crate::app::assistant_read() == AssistantRead::Undecided {
                    crate::app::set_assistant_read(AssistantRead::Ask);
                }
            }
        }
        if choice != Choice::Refuse
            && let Some(tab) = tab
            && let Some(site) = self.site_of_tab(tab)
        {
            self.assistant_allowed.insert(tab, (site, on_sensitive));
        }
        if let Some(panel) = &self.assistant {
            panel.set_beside(self.beside());
        }
        match (id, choice) {
            (Some(id), Choice::Refuse) => {
                if let Some(panel) = &self.assistant {
                    panel.answer_read(id, crate::assistant::Reading::Refused);
                }
            }
            (Some(id), _) => self.assistant_read(id, want.unwrap_or(crate::assistant::Want::Page)),
            (None, _) => {}
        }
    }

    /// The tab the assistant's panel sits beside: the shown page's title and site.
    fn beside(&self) -> crate::assistant::Beside {
        let page = self.active_page();
        let url = page.as_ref().and_then(|p| p.url());
        let site = url.as_deref().and_then(pw_core::site_notes::site_of);
        let always = crate::app::assistant_read() == pw_core::settings::AssistantRead::Always;
        let for_now = self
            .model
            .active()
            .and_then(|tab| self.assistant_allowed.get(&tab))
            .is_some_and(|(allowed, _)| Some(allowed) == site.as_ref());
        crate::assistant::Beside {
            title: page.as_ref().map(|p| p.title()).unwrap_or_default(),
            may_read: site.is_some() && (always || for_now),
            page: match (&site, &url) {
                (Some(_), Some(url)) => crate::assistant::page_number(url),
                _ => 0,
            },
            site,
        }
    }

    /// Test hooks: the assistant's panel, while open.
    #[cfg(feature = "test-hooks")]
    pub fn assistant(&self) -> Option<&crate::assistant::AssistantPanel> {
        self.assistant.as_ref()
    }

    /// Test hooks: what the browser enforces for the open conversation: Agent mode, and acting without asking first.
    #[cfg(feature = "test-hooks")]
    pub fn assistant_modes(&self) -> (bool, bool) {
        (
            self.assistant_mode == crate::assistant::Mode::Agent,
            self.assistant_yolo,
        )
    }

    fn toggle_notes(&mut self) {
        if self.config.private {
            return;
        }
        if let Some(panel) = self.notes_panel.take()
            && panel.is_shown()
        {
            panel.close();
            return;
        }
        let url = self.active_page().and_then(|p| p.url()).unwrap_or_default();
        let Some(site) = pw_core::site_notes::site_of(&url) else {
            return;
        };
        let (on_saved, on_close) = (self.me.clone(), self.me.clone());
        if self.notes_button.window().is_none() {
            return;
        }
        let panel = crate::notes_panel::NotesPanel::show(
            self.mtm,
            &self.notes_button,
            &site,
            move || {
                let w = on_saved.clone();
                defer(move || with(&w, |w| w.refresh_toolbar()));
            },
            move || {
                let w = on_close.clone();
                // Deferred, so it can run after the button opened the next panel: only a panel no longer shown goes.
                defer(move || {
                    with(&w, |w| {
                        if w.notes_panel.as_ref().is_some_and(|p| !p.is_shown()) {
                            w.notes_panel = None;
                        }
                    })
                });
            },
        );
        self.notes_panel = Some(panel);
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// The shown page's site (notes key).
    pub fn active_site(&self) -> Option<String> {
        let url = self.active_page().and_then(|p| p.url())?;
        pw_core::site_notes::site_of(&url)
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn notes_panel(&self) -> Option<&crate::notes_panel::NotesPanel> {
        self.notes_panel.as_ref().filter(|p| p.is_shown())
    }

    /// The bar's second button: deny (while a request is up), else stop the agent's work here (close its tab).
    fn agent_bar_secondary(&mut self) {
        if !self.fork_requests.is_empty() {
            self.answer_fork(false);
        } else if !self.secret_requests.is_empty() {
            self.answer_secret(false);
        } else if let Some(tab) = self.bar_help {
            self.answer_help(tab, HelpAnswer::Declined);
        } else if let Some(tab) = self.model.active().filter(|t| self.is_agent_tab(*t)) {
            self.close_tab(tab);
        }
    }

    /// What the agent last did in a tab, as shown in the agent bar ("clicked “Send”").
    pub fn set_last_action(&mut self, tab: TabId, text: String) {
        if let Some(entry) = self.tabs.get_mut(&tab) {
            entry.last_action = (!text.is_empty()).then_some(text);
        }
        if self.model.active() == Some(tab) {
            self.refresh_agent_bar();
        }
    }

    /// The bar's main button: share (while a request is up), else take over / give back.
    fn agent_bar_primary(&mut self) {
        let granted = self
            .model
            .active()
            .filter(|t| self.access_holder(*t).is_some());
        if self.fork_requests.is_empty() && !self.secret_requests.is_empty() {
            self.answer_secret(true);
        } else if let Some(tab) = self.bar_help.filter(|_| self.fork_requests.is_empty())
            && self.model.active() != Some(tab)
        {
            // Go to Tab: the agent's tab, where the user takes it over.
            self.select_tab(tab);
        } else if let (true, Some(tab)) = (self.fork_requests.is_empty(), granted) {
            self.revoke_access(tab);
        } else if self.fork_requests.is_empty() {
            self.toggle_takeover();
        } else {
            self.answer_fork(true);
        }
    }

    #[cfg(feature = "test-hooks")]
    pub fn send_shown_all(&self) -> Option<&str> {
        self.send_shown_all.as_deref()
    }

    /// "Always for this site" on an agent's send (D-50): this send goes, and agents' later sends on the site go without
    /// the user's yes, kept with the site's policy (the site panel shows it and asks again).
    fn agent_bar_always(&mut self) {
        let site = match self.fork_requests.front().map(|r| &r.kind) {
            Some(RequestKind::Send { site, .. }) if !site.is_empty() => site.clone(),
            _ => return,
        };
        if let Err(e) = crate::site_policy::set_sends(&site, true) {
            crate::log::log(format!("site policy: {e}"));
        }
        self.answer_fork(true);
    }

    /// "Show all" on an agent's send whose fields the bar cuts: all of them, one to a line, by the button.
    fn agent_bar_more(&mut self) {
        let Some(req) = self.fork_requests.front() else {
            return;
        };
        let RequestKind::Send { site, fields, .. } = &req.kind else {
            return;
        };
        let title = pw_i18n::fill(
            pw_i18n::AGENT_REQUEST_SEND_MORE_TITLE(),
            &[
                ("agent", crate::control::agent_name(&req.agent)),
                ("site", site),
            ],
        );
        let text = format!("{}\n\n{}", ui::one_line(&title), send_all(fields));
        self.send_shown_all = Some(text.clone());
        ui::show_text_popover(&self.agent_bar.more, &text);
    }

    /// The agent bar's button: take over the shown agent tab, or give it back.
    fn toggle_takeover(&mut self) {
        let Some(tab) = self.model.active() else {
            return;
        };
        let taken = self.tabs.get(&tab).is_some_and(|e| e.taken_over);
        self.set_taken_over(tab, !taken);
    }

    fn set_taken_over(&mut self, tab: TabId, taken: bool) {
        let Some(Owner::Agent(agent)) = self.model.get(tab).map(|t| t.owner.clone()) else {
            return;
        };
        let Some(entry) = self.tabs.get_mut(&tab) else {
            return;
        };
        if entry.taken_over == taken {
            return;
        }
        entry.taken_over = taken;
        entry.record(if taken { "taken_over" } else { "given_back" });
        if taken {
            if let Some(page) = &entry.page {
                page.acted();
            }
            let page = crate::control::page_id(self.id, tab);
            crate::control::taken_over(&agent, &page, &self.tab_url(tab));
        }
        self.hint_until = None;
        // Given back: what the agent asked for is done.
        if !taken {
            self.answer_help(tab, HelpAnswer::Done);
        }
        self.apply_lock(tab);
        // through the stage while locked, in the window while taken over; shown again the other way.
        if glass_enabled() && self.shown_page == Some(tab) {
            self.shown_page = None;
            self.hide_glass();
            self.show_active_page();
        }
        // Taken over: the user drives, the page takes the keyboard. Given back: it loses it again.
        if taken
            && self.shown_page == Some(tab)
            && let Some(page) = self.tabs.get(&tab).and_then(|e| e.page.clone())
        {
            self.window.makeFirstResponder(Some(page.webview()));
        }
        self.inspected_lock_changed(tab);
        crate::control::steps::taken_over(&crate::control::page_id(self.id, tab), taken);
        let kind = if taken { "tab.takeover" } else { "tab.return" };
        crate::events::publish(
            &agent,
            crate::control::page_id(self.id, tab),
            kind,
            serde_json::Value::Null,
        );
        self.refresh_agent_bar();
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn tab_context_menu(&self, tab: TabId) -> Option<Retained<objc2_app_kit::NSMenu>> {
        self.strip.context_menu(tab)
    }

    /// Shows the memory saver's offer (`notice: false`: Put to Sleep / Always / Not Now) or a notice of what it did
    /// (OK only).
    pub fn show_memory_bar(&mut self, text: &str, notice: bool) {
        let bar = &self.memory_bar;
        bar.label
            .setStringValue(&NSString::from_str(&ui::one_line(text)));
        bar.sleep.setHidden(notice);
        bar.always.setHidden(notice);
        bar.later.setTitle(&NSString::from_str(if notice {
            pw_i18n::MEMORY_NOTICE_OK()
        } else {
            pw_i18n::MEMORY_OFFER_LATER()
        }));
        bar.view.setHidden(false);
        self.layout();
    }

    /// A message of a user's page's passwords script: a sign-in form was sent (offer to save its password), or a
    /// sign-in field pressed (the fill menu). The site is the sending frame's origin as WebKit gives it, and must be
    /// the tab's; never the script's word.
    fn on_password_message(&mut self, tab: TabId, message: &crate::page::PasswordMessage) {
        if self.is_agent_tab(tab) {
            return;
        }
        let Some(page) = self.page_of(tab) else {
            return;
        };
        if !pw_core::passwords::secure_page(&message.origin) {
            return;
        }
        let Some(site) = pw_core::site_notes::site_of(&message.origin) else {
            return;
        };
        let tab_site = page.url().and_then(|u| pw_core::site_notes::site_of(&u));
        if tab_site.as_deref() != Some(site.as_str()) {
            return;
        }
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&message.json) else {
            return;
        };
        match v["kind"].as_str() {
            // The first step of a sign-in in two: its username, for the password's step (same site, a short while).
            Some("username") => {
                let username = v["username"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if let Some(e) = self.tabs.get_mut(&tab)
                    && !username.is_empty()
                {
                    e.sign_in_username = Some((site.clone(), username, Instant::now()));
                }
            }
            Some("sent") => {
                let mut username = v["username"].as_str().unwrap_or_default().to_string();
                if username.is_empty()
                    && let Some((s, u, at)) =
                        self.tabs.get(&tab).and_then(|e| e.sign_in_username.clone())
                    && s == site
                    && at.elapsed() < SIGN_IN_STEP
                {
                    username = u;
                }
                let password = v["password"].as_str().unwrap_or_default().to_string();
                // A private window offers no saving (D-43); saved sign-ins still fill there.
                if password.is_empty() || crate::passwords::never(&site) || self.config.private {
                    return;
                }
                // Never shown to an agent in network data (a user tab's requests can be shared with one).
                crate::net::add_secret(&password);
                let saved = crate::passwords::is_saved(&site, &username);
                let (s, u, typed) = (site.clone(), username.clone(), password.clone());
                let offer = move |w: &mut BrowserWindow, update: bool| {
                    w.password_offer = Some(PasswordOffer {
                        tab,
                        site,
                        username,
                        password,
                        update,
                        failed: None,
                    });
                    w.refresh_password_bar();
                };
                if !saved {
                    return offer(self, false);
                }
                // Saved: offered only if the password changed. Read off the main thread: the Keychain may ask.
                let weak = self.me.clone();
                crate::passwords::read_then(&s, &u, move |saved| {
                    // Unreadable (macOS didn't give the key): offered, and saving it says why if it fails too.
                    if saved.ok().as_deref() != Some(typed.as_str()) {
                        with(&weak, move |w| offer(w, true));
                    }
                });
            }
            Some("field") if self.model.active() == Some(tab) => {
                let users = crate::passwords::for_page(&site);
                let suggest = v["new"].as_bool().unwrap_or(false);
                if users.is_empty() && !suggest {
                    return;
                }
                let at = (
                    v["x"].as_f64().unwrap_or(0.0),
                    v["y"].as_f64().unwrap_or(0.0),
                );
                self.fill_offer = Some(FillOffer {
                    tab,
                    site: site.clone(),
                    users,
                    suggest,
                });
                // The menu is modal: never with the window borrowed, never in a window nobody looks at.
                if !crate::app::background_mode() {
                    let me = self.me.clone();
                    defer(move || show_fill_menu(&me, tab, at));
                }
            }
            _ => {}
        }
    }

    /// A strong password into the tab's new-password field (the user picked it from the fill menu). Saving it is
    /// offered when the form is sent, as for any password.
    pub fn fill_strong_password(&mut self, tab: TabId) -> bool {
        let Some(page) = self.page_of(tab) else {
            return false;
        };
        let Some(url) = page.url().filter(|u| pw_core::passwords::secure_page(u)) else {
            return false;
        };
        let host = url
            .split_once("://")
            .map(|(_, r)| r.split(['/', '?', '#']).next().unwrap_or_default())
            .map(|h| h.rsplit_once('@').map_or(h, |(_, h)| h))
            .unwrap_or_default()
            .to_string();
        let Some(password) = pw_core::password_tools::generate() else {
            return false;
        };
        // Never shown to an agent in network data.
        crate::net::add_secret(&password);
        page.fill_new_password(&host, &password, |_| {});
        true
    }

    /// Fills the tab's sign-in form with a saved password (the user picked it from the fill menu).
    pub fn fill_saved(&mut self, tab: TabId, site: &str, username: &str) -> bool {
        let Some(page) = self.page_of(tab) else {
            return false;
        };
        // Still on that site (the menu may have stayed open across a navigation).
        let Some(url) = page.url().filter(|u| pw_core::passwords::secure_page(u)) else {
            return false;
        };
        let here = pw_core::site_notes::site_of(&url);
        if !here.is_some_and(|h| crate::credentials::site_matches(&h, site)) {
            return false;
        }
        // The page checks it is still on this host when it fills (`location.host`).
        let host = url
            .split_once("://")
            .map(|(_, r)| r.split(['/', '?', '#']).next().unwrap_or_default())
            .map(|h| h.rsplit_once('@').map_or(h, |(_, h)| h))
            .unwrap_or_default()
            .to_string();
        // Read off the main thread (the Keychain may ask the user first), then typed. The user chose this sign-in:
        // a question refused earlier is put again.
        let (s, u) = (site.to_string(), username.to_string());
        let (weak, notice_site) = (self.me.clone(), site.to_string());
        crate::passwords::ask_again();
        crate::passwords::read_then(site, username, move |password| {
            let password = match password {
                Ok(p) => p,
                Err(f) => {
                    let text = pw_i18n::fill(
                        pw_i18n::PASSWORDS_FILL_FAILED(),
                        &[("site", &notice_site), ("reason", f.failure.reason())],
                    );
                    with(&weak, move |w| {
                        w.password_notice = Some((tab, text));
                        w.refresh_password_bar();
                    });
                    return;
                }
            };
            crate::net::add_secret(&password);
            page.fill_password(&host, &u, &password, |_| {});
            crate::passwords::used(&s, &u);
        });
        true
    }

    /// The save offer's bar, on the tab it is for.
    fn refresh_password_bar(&mut self) {
        let active = self.model.active();
        let bar = &self.password_bar;
        let notice = self
            .password_notice
            .as_ref()
            .filter(|(t, _)| Some(*t) == active);
        let shown = match (&self.password_offer, notice) {
            (Some(o), _) if Some(o.tab) == active && o.failed.is_some() => {
                let text = pw_i18n::fill(
                    pw_i18n::PASSWORDS_SAVE_FAILED(),
                    &[
                        ("site", &o.site),
                        ("reason", o.failed.map(|f| f.reason()).unwrap_or_default()),
                    ],
                );
                bar.label
                    .setStringValue(&NSString::from_str(&ui::one_line(&text)));
                bar.label.setToolTip(Some(&NSString::from_str(&text)));
                bar.save
                    .setTitle(&NSString::from_str(pw_i18n::PASSWORDS_TRY_AGAIN()));
                bar.save.setHidden(false);
                bar.never.setHidden(true);
                bar.later
                    .setTitle(&NSString::from_str(pw_i18n::PASSWORDS_LATER()));
                true
            }
            (Some(o), _) if Some(o.tab) == active => {
                let text = match (o.update, o.username.is_empty()) {
                    (true, _) => pw_i18n::fill(
                        pw_i18n::PASSWORDS_OFFER_UPDATE(),
                        &[("username", &o.username), ("site", &o.site)],
                    ),
                    (false, true) => {
                        pw_i18n::fill(pw_i18n::PASSWORDS_OFFER_SAVE_SITE(), &[("site", &o.site)])
                    }
                    (false, false) => pw_i18n::fill(
                        pw_i18n::PASSWORDS_OFFER_SAVE(),
                        &[("username", &o.username), ("site", &o.site)],
                    ),
                };
                bar.label
                    .setStringValue(&NSString::from_str(&ui::one_line(&text)));
                bar.label.setToolTip(None);
                bar.save.setTitle(&NSString::from_str(if o.update {
                    pw_i18n::PASSWORDS_UPDATE()
                } else {
                    pw_i18n::PASSWORDS_SAVE()
                }));
                bar.save.setHidden(false);
                bar.never.setHidden(o.update);
                bar.later
                    .setTitle(&NSString::from_str(pw_i18n::PASSWORDS_LATER()));
                true
            }
            (_, Some((_, text))) => {
                bar.label
                    .setStringValue(&NSString::from_str(&ui::one_line(text)));
                bar.label.setToolTip(Some(&NSString::from_str(text)));
                bar.save.setHidden(true);
                bar.never.setHidden(true);
                bar.later
                    .setTitle(&NSString::from_str(pw_i18n::PASSWORDS_OK()));
                true
            }
            _ => false,
        };
        if bar.view.isHidden() == shown {
            bar.view.setHidden(!shown);
            self.layout();
        }
    }

    /// The user's answer to the save offer.
    pub fn answer_password_offer(&mut self, answer: PasswordAnswer) {
        let active = self.model.active();
        // A notice (the offer is on another tab, or there is none): OK closes it.
        if self
            .password_offer
            .as_ref()
            .is_none_or(|o| Some(o.tab) != active)
        {
            if self
                .password_notice
                .as_ref()
                .is_some_and(|(t, _)| Some(*t) == active)
            {
                self.password_notice = None;
                self.refresh_password_bar();
            }
            return;
        }
        let Some(offer) = self.password_offer.take() else {
            return;
        };
        match answer {
            PasswordAnswer::Save => {
                // Off the main thread: sealing it may wait on macOS's question for the key. Failed, the offer comes
                // back saying why, to try again. The user pressed Save: a question refused earlier is put again.
                let (weak, again) = (self.me.clone(), offer.clone());
                crate::passwords::ask_again();
                crate::passwords::save_then(
                    &offer.site,
                    &offer.username,
                    &offer.password,
                    move |r| {
                        if let Err(f) = r {
                            eprintln!("purowser: saving a password failed: {}", f.why);
                            with(&weak, move |w| {
                                if w.password_offer.is_none() {
                                    w.password_offer = Some(PasswordOffer {
                                        failed: Some(f.failure),
                                        ..again
                                    });
                                    w.refresh_password_bar();
                                }
                            });
                        }
                    },
                );
            }
            PasswordAnswer::Never => crate::passwords::set_never(&offer.site),
            PasswordAnswer::Later => {}
        }
        self.refresh_password_bar();
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// The save offer's bar text while shown, and the fill menu's last offer (usernames).
    pub fn password_state(&self) -> serde_json::Value {
        serde_json::json!({
            "bar": (!self.password_bar.view.isHidden()).then(|| self.password_bar.label.stringValue().to_string()),
            "fill": self.fill_offer.as_ref().map(|f| f.users.iter().map(|(_, u)| u.clone()).collect::<Vec<_>>()),
            "suggest": self.fill_offer.as_ref().is_some_and(|f| f.suggest),
            "menu": self.fill_menu_rows(),
        })
    }

    /// The fill menu's rows, as it would open: each row's lines, and whether its icon is the site's own or a symbol
    /// (test hooks; built, never shown).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    fn fill_menu_rows(&self) -> Vec<serde_json::Value> {
        let Some(offer) = self.fill_offer.clone() else {
            return Vec::new();
        };
        let menu = fill_menu(self.mtm, &self.me, &offer);
        (0..menu.numberOfItems())
            .filter_map(|i| menu.itemAtIndex(i))
            .map(|item| {
                if item.isSeparatorItem() {
                    return serde_json::json!({ "separator": true });
                }
                let text = item
                    .attributedTitle()
                    .map(|t| t.string().to_string())
                    .unwrap_or_else(|| item.title().to_string());
                let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
                let subtitle = has_subtitles(&item).then(|| item.subtitle()).flatten();
                lines.extend(subtitle.map(|s| s.to_string()).filter(|s| !s.is_empty()));
                let icon = item
                    .image()
                    .map(|i| if i.isTemplate() { "symbol" } else { "site" });
                serde_json::json!({ "lines": lines, "icon": icon, "subtitle": has_subtitles(&item) })
            })
            .collect()
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// Test hooks: chooses "Use a Strong Password" from the fill menu's last offer.
    pub fn choose_suggest(&mut self) -> bool {
        match self.fill_offer.clone() {
            Some(offer) if offer.suggest => self.fill_strong_password(offer.tab),
            _ => false,
        }
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// Test hooks: chooses `username` from the fill menu's last offer.
    pub fn choose_fill(&mut self, username: &str) -> bool {
        let Some(offer) = self.fill_offer.clone() else {
            return false;
        };
        let Some((site, user)) = offer.users.iter().find(|(_, u)| u == username).cloned() else {
            return false;
        };
        self.fill_saved(offer.tab, &site, &user)
    }

    pub fn hide_memory_bar(&mut self) {
        if !self.memory_bar.view.isHidden() {
            self.memory_bar.view.setHidden(true);
            self.layout();
        }
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// The memory saver's bar text while shown.
    pub fn memory_bar_text(&self) -> Option<String> {
        (!self.memory_bar.view.isHidden()).then(|| self.memory_bar.label.stringValue().to_string())
    }

    /// Shows the address of the link under the pointer at the bottom left of the page area, or takes it away
    /// (`None`). Where the pointer is over that corner, at the bottom right instead.
    fn show_link(&mut self, tab: TabId, link: &str) {
        let size = self.content.bounds().size;
        let pointer = self
            .content
            .convertPoint_fromView(self.window.mouseLocationOutsideOfEventStream(), None);
        self.link_strip
            .show(&self.content, tab, link, size, pointer);
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// The link address shown at the bottom of the page area, while one is.
    pub fn link_shown(&self) -> Option<String> {
        self.link_strip.shown()
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// The agent bar's text while it is shown.
    pub fn agent_bar_text(&self) -> Option<String> {
        (!self.agent_bar.view.isHidden()).then(|| self.agent_bar.label.stringValue().to_string())
    }

    /// The bar's shown buttons' titles, right to left (test hooks).
    #[cfg(feature = "test-hooks")]
    pub fn agent_bar_buttons(&self) -> Vec<String> {
        let bar = &self.agent_bar;
        [&bar.button, &bar.secondary, &bar.always, &bar.more]
            .iter()
            .filter(|b| !b.isHidden() && !bar.view.isHidden())
            .map(|b| b.title().to_string())
            .collect()
    }

    pub fn is_taken_over(&self, tab: TabId) -> bool {
        self.tabs.get(&tab).is_some_and(|e| e.taken_over)
    }

    /// An agent's tab the user hasn't taken over: read-only to the user (watch mode).
    pub fn is_locked(&self, tab: TabId) -> bool {
        self.is_agent_tab(tab) && !self.is_taken_over(tab)
    }

    /// The page in `wv` is the one shown, and locked.
    pub fn shows_locked(&self, wv: &WKWebView) -> bool {
        self.shown_page.is_some_and(|t| {
            self.is_locked(t)
                && self
                    .tabs
                    .get(&t)
                    .and_then(|e| e.page.as_ref())
                    .is_some_and(|p| std::ptr::eq(p.webview(), wv))
        })
    }

    /// The tab shown is an agent's (its keys WebKit sends back arrive with this window's number).
    pub fn shows_agent_tab(&self) -> bool {
        self.shown_page.is_some_and(|t| self.is_agent_tab(t))
    }

    fn active_locked(&self) -> bool {
        self.model.active().is_some_and(|t| self.is_locked(t))
    }

    /// A user's action that would change a locked agent's page (navigate, reload, find, zoom…): refused, with the
    /// hint. True when refused.
    fn refuse_if_locked(&mut self) -> bool {
        if self.active_locked() {
            self.locked_hint();
            return true;
        }
        false
    }

    /// The page takes the keyboard, unless it is a locked agent's page (which never does).
    fn focus_page(&self, wv: &WKWebView) {
        let active = self.model.active().and_then(|t| self.tabs.get(&t));
        if !self.active_locked() && !active.is_some_and(|e| e.covers_a_page()) {
            self.window.makeFirstResponder(Some(wv));
        }
    }

    fn first_responder_in(&self, view: &NSView) -> bool {
        self.window
            .firstResponder()
            .and_then(|r| r.downcast_ref::<NSView>().map(|v| v.isDescendantOf(view)))
            .unwrap_or(false)
    }

    /// Whether a click at the event's place reaches `view` (not a bar or panel over it).
    fn event_hits(&self, view: &NSView, event: &objc2_app_kit::NSEvent) -> bool {
        let Some(content) = self.window.contentView() else {
            return false;
        };
        let Some(frame) = (unsafe { content.superview() }) else {
            return false;
        };
        let local = frame.convertPoint_fromView(event.locationInWindow(), None);
        let hit: Option<Retained<NSView>> = unsafe { msg_send![&*content, hitTest: local] };
        hit.is_some_and(|h| h.isDescendantOf(view))
    }

    /// Puts the lock on a tab's web view, or takes it off: a locked page takes no drops and never has the keyboard.
    fn apply_lock(&mut self, tab: TabId) {
        let locked = self.is_locked(tab);
        let Some(page) = self.tabs.get(&tab).and_then(|e| e.page.clone()) else {
            return;
        };
        let wv: &NSView = page.webview();
        let key = wv as *const NSView as usize;
        let Some(entry) = self.tabs.get_mut(&tab) else {
            return;
        };
        let saved = entry.drop_types.as_ref().is_some_and(|(k, _)| *k == key);
        if locked && !saved {
            entry.drop_types = Some((key, wv.registeredDraggedTypes()));
            wv.unregisterDraggedTypes();
        } else if !locked
            && let Some((k, types)) = entry.drop_types.take()
            && k == key
        {
            // (Types saved for an earlier web view of this tab are dropped.)
            wv.registerForDraggedTypes(&types);
        }
        if locked && self.shown_page == Some(tab) && self.first_responder_in(wv) {
            self.window.makeFirstResponder(None);
        }
    }

    /// A real event for this window, from `sendEvent:` (agent input never passes there): true when it is meant for
    /// a locked agent's page and is dropped. A click or key there shows the hint; scrolling, hover, gestures and the
    /// rest of a dropped press go quietly. ⌘ shortcuts still reach the menus, after the page loses the keyboard.
    pub fn watch_filter(&mut self, event: &objc2_app_kit::NSEvent) -> bool {
        use objc2_app_kit::NSEventType as T;
        let ty = event.r#type();
        // The rest of a press that was dropped goes too, wherever the pointer is now.
        if self.dropped_press {
            if matches!(
                ty,
                T::LeftMouseUp
                    | T::LeftMouseDragged
                    | T::RightMouseUp
                    | T::RightMouseDragged
                    | T::OtherMouseUp
                    | T::OtherMouseDragged
            ) {
                if matches!(ty, T::LeftMouseUp | T::RightMouseUp | T::OtherMouseUp) {
                    self.dropped_press = false;
                }
                return true;
            }
            self.dropped_press = false;
        }
        if self.inspector_filter(event) {
            return true;
        }
        let Some(tab) = self.model.active().filter(|t| self.is_locked(*t)) else {
            return false;
        };
        if self.shown_page != Some(tab) {
            return false;
        }
        // the page shows through the stage; a click on its area lands in this window's empty content.
        if self.glass_tab == Some(tab) {
            if matches!(ty, T::LeftMouseDown | T::RightMouseDown | T::OtherMouseDown) {
                let area = self
                    .hole(tab)
                    .map_or_else(|| self.page_frame(tab), |(at, _)| at);
                let p = self
                    .content
                    .convertPoint_fromView(event.locationInWindow(), None);
                if objc2_foundation::NSPointInRect(p, area) {
                    self.dropped_press = true;
                    self.locked_hint();
                    return true;
                }
            }
            return false;
        }
        let Some(page) = self.tabs.get(&tab).and_then(|e| e.page.clone()) else {
            return false;
        };
        let wv: &NSView = page.webview();
        match ty {
            T::KeyDown | T::KeyUp | T::FlagsChanged => {
                if !self.first_responder_in(wv) {
                    return false;
                }
                // The page had the keyboard (an agent's click can give it): it loses it, so a shortcut goes to the
                // menus and not into the page.
                self.window.makeFirstResponder(None);
                let shortcut = event
                    .modifierFlags()
                    .contains(objc2_app_kit::NSEventModifierFlags::Command);
                if ty == T::KeyDown && !shortcut {
                    self.locked_hint();
                }
                !shortcut
            }
            T::LeftMouseDown | T::RightMouseDown | T::OtherMouseDown => {
                if !self.event_hits(wv, event) {
                    return false;
                }
                self.dropped_press = true;
                self.locked_hint();
                true
            }
            T::ScrollWheel
            | T::Magnify
            | T::Swipe
            | T::Rotate
            | T::SmartMagnify
            | T::BeginGesture
            | T::EndGesture
            | T::MouseMoved
            | T::Pressure
            | T::QuickLook
            | T::LeftMouseDragged
            | T::RightMouseDragged
            | T::OtherMouseDragged => self.event_hits(wv, event),
            // Hover: the page's own tracking areas (a bar's or panel's go on).
            T::MouseEntered | T::MouseExited | T::CursorUpdate => tracked_by(wv, event),
            _ => false,
        }
    }

    /// Test hooks: whether the shown tab is locked, whether its page has the keyboard and takes drops.
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn watch_state(&self) -> serde_json::Value {
        let tab = self.model.active();
        let page = tab
            .and_then(|t| self.tabs.get(&t))
            .and_then(|e| e.page.clone());
        let wv: Option<&NSView> = page.as_ref().map(|p| -> &NSView { p.webview() });
        serde_json::json!({
            "locked": tab.is_some_and(|t| self.is_locked(t)),
            "page_keyboard": wv.is_some_and(|v| self.first_responder_in(v)),
            "page_drops": wv.is_some_and(|v| v.registeredDraggedTypes().count() > 0),
        })
    }

    /// A click or key on a locked agent's page, or an action that would change it: the agent bar says how to use the
    /// page and Take Over flashes. The agent is never paused by this.
    pub fn locked_hint(&mut self) {
        let now = Instant::now();
        let showing = self.hint_until.is_some_and(|t| t > now);
        self.hint_until = Some(now + std::time::Duration::from_millis(2500));
        // While the bar asks something its button is the answer to that, and stays still.
        if !showing && !self.bar_asks() {
            self.refresh_agent_bar();
            let button = self.agent_bar.button.clone();
            for (i, on) in [true, false, true, false].into_iter().enumerate() {
                let b = button.clone();
                after(0.12 * i as f64, move || b.highlight(on));
            }
        }
        let me = self.me.clone();
        after(2.6, move || with(&me, |w| w.refresh_agent_bar()));
    }

    /// Tells the network proxy who this tab's requests belong to (owner, granted agent, URL).
    fn net_sync(&self, tab: TabId) {
        let Some(page) = self.tabs.get(&tab).and_then(|e| e.page.as_ref()) else {
            return;
        };
        let owner = match self.model.get(tab).map(|t| &t.owner) {
            Some(Owner::Agent(a)) => Some(a.clone()),
            _ => None,
        };
        crate::net::page_seen(
            page.webview() as *const _ as usize,
            crate::control::page_id(self.id, tab),
            owner,
            self.access_holder(tab),
            page.url(),
        );
    }

    /// The agent allowed to work in this user's tab right now, if any.
    pub fn access_holder(&self, tab: TabId) -> Option<String> {
        let g = self.tabs.get(&tab)?.grant.as_ref()?;
        (Instant::now() < g.until && !self.is_agent_tab(tab)).then(|| g.agent.clone())
    }

    /// User tabs an agent may currently work in.
    pub fn granted_tabs(&self, agent: &str) -> Vec<TabId> {
        self.model
            .tabs()
            .iter()
            .map(|t| t.id)
            .filter(|t| self.access_holder(*t).as_deref() == Some(agent))
            .collect()
    }

    /// Whether the user is looking at this tab now (the active tab of a visible window).
    pub fn is_shown(&self, tab: TabId) -> bool {
        self.model.active() == Some(tab) && self.window.isVisible()
    }

    /// Takes an agent's access to the user's tab back.
    fn revoke_access(&mut self, tab: TabId) {
        let Some(grant) = self.tabs.get_mut(&tab).and_then(|e| e.grant.take()) else {
            return;
        };
        let page = crate::control::page_id(self.id, tab);
        // What the agent's calls kept about the tab goes with its access.
        crate::control::forget_page(&grant.agent, &page);
        crate::events::publish(
            &grant.agent,
            page,
            "tab.access_revoked",
            serde_json::Value::Null,
        );
        self.net_sync(tab);
        self.refresh_all();
    }

    /// Tabs whose view lives on the agent stage while not shown: agent tabs, and user tabs an agent may use.
    fn staged(&self, tab: TabId) -> bool {
        self.is_agent_tab(tab) || self.access_holder(tab).is_some()
    }

    fn is_agent_tab(&self, tab: TabId) -> bool {
        self.model.get(tab).is_some_and(|t| t.owner.is_agent())
    }

    /// The tab's stage: a borderless window that can't become key, fully transparent, ignoring the mouse, on
    /// screen behind the user's windows. One per parked page: a window has one view that holds its keyboard, and
    /// every parked page is to count as focused at once, each as in a window of its own.
    fn stage_of(&self, tab: TabId) -> Retained<NSWindow> {
        if let Some(stage) = self.agent_stages.borrow().get(&tab) {
            return stage.clone();
        }
        let size = self.content.bounds().size;
        // It takes no child windows: a date picker or a list's suggestions would show above the user's.
        let stage = crate::native_ui::AgentStage::create(
            self.mtm,
            objc2_foundation::NSRect::new(self.window.frame().origin, size),
            NSWindowStyleMask::Borderless,
        );
        self.unseen_behind(&stage);
        // WebKit drops `mouseMoved:` (hover) unless the window takes mouse-moved events.
        stage.setAcceptsMouseMovedEvents(true);
        crate::app::register_agent_stage(stage.windowNumber());
        self.agent_stages.borrow_mut().insert(tab, stage.clone());
        stage
    }

    /// `window` as a stage is: never seen, never clicked, in no list of windows, behind this one.
    fn unseen_behind(&self, window: &NSWindow) {
        unsafe { window.setReleasedWhenClosed(false) };
        window.setAlphaValue(0.0);
        window.setIgnoresMouseEvents(true);
        window.setExcludedFromWindowsMenu(true);
        window.setCollectionBehavior(
            objc2_app_kit::NSWindowCollectionBehavior::Transient
                | objc2_app_kit::NSWindowCollectionBehavior::IgnoresCycle,
        );
        window.orderWindow_relativeTo(
            objc2_app_kit::NSWindowOrderingMode::Below,
            self.window.windowNumber(),
        );
    }

    /// The window parked pages are told they are in where WebKit asks about the front window (`StageFront`).
    fn stage_front(&self) -> &NSWindow {
        self.stage_front.get_or_init(|| {
            let front = crate::native_ui::StageFront::create(
                self.mtm,
                objc2_foundation::NSRect::new(
                    self.window.frame().origin,
                    self.content.bounds().size,
                ),
            );
            self.unseen_behind(&front);
            front
        })
    }

    /// Closes the stages whose page left: shown in the window again, asleep, or closed. A page still parked whose view
    /// is elsewhere for a while (WebKit's element full screen window) keeps its stage: the view comes back to it.
    fn sweep_stages(&self) {
        let class = <WKWebView as objc2::ClassType>::class();
        let parked = |tab: TabId| {
            self.tabs.get(&tab).is_some_and(|e| e.page.is_some())
                && self.staged(tab)
                && self.shown_page != Some(tab)
        };
        let empty: Vec<TabId> = self
            .agent_stages
            .borrow()
            .iter()
            .filter(|(tab, stage)| {
                Some(**tab) != self.glass_tab
                    && !parked(**tab)
                    && !stage
                        .contentView()
                        .is_some_and(|c| c.subviews().iter().any(|v| v.isKindOfClass(class)))
            })
            .map(|(tab, _)| *tab)
            .collect();
        for tab in empty {
            if let Some(stage) = self.agent_stages.borrow_mut().remove(&tab) {
                crate::app::unregister_agent_stage(stage.windowNumber());
                stage.orderOut(None);
            }
        }
    }

    /// Moves an agent tab's view into its stage. Pages there run at full speed (no occlusion throttling), and clicks
    /// into them can't take the user's window's keyboard focus. The page keeps the size it has when shown (under the
    /// agent bar), so watching it doesn't resize it. To the page, it is in the front window with the keyboard, as a
    /// page a person acts in is (`StageFront`).
    fn park(&self, wv: &WKWebView, tab: TabId) {
        self.sweep_stages();
        let stage = &self.stage_of(tab);
        let shown = self.page_frame(tab).size;
        let in_stage = wv.window().is_some_and(|w| std::ptr::eq(&*w, &**stage));
        if !in_stage {
            wv.removeFromSuperview();
            if let Some(content) = stage.contentView() {
                // The stage's size changes while it is shown through: parked pages keep theirs.
                content.setAutoresizesSubviews(false);
                wv.setAutoresizingMask(NSAutoresizingMaskOptions::ViewNotSizable);
                content.addSubview(wv);
            }
        }
        wv.setFrame(ui::rect(0.0, 0.0, shown.width, shown.height));
        wv.setHidden(false);
        if !in_stage {
            crate::native_ui::take_for_front(wv, self.stage_front());
            // A page opened as an address typed in has no keyboard until its first load has finished (or its first
            // press, if sooner), as in Safari: it gets it then (`agent_focus`). A loaded one has it at once.
            if agent_focused(wv) {
                stage.makeFirstResponder(Some(wv));
            } else {
                stage.makeFirstResponder(None);
            }
        }
        // What this window shows around the page: the page reads its window's frame as if it were shown here.
        let (frame, area) = (
            self.window.frame(),
            self.window
                .convertRectToScreen(self.content.convertRect_toView(self.page_frame(tab), None)),
        );
        let edge = |outer: f64, inner: f64| (outer - inner).max(0.0);
        crate::page::set_around(
            wv,
            crate::page::Around {
                top: edge(
                    frame.origin.y + frame.size.height,
                    area.origin.y + area.size.height,
                ),
                left: edge(area.origin.x, frame.origin.x),
                bottom: edge(area.origin.y, frame.origin.y),
                right: edge(
                    frame.origin.x + frame.size.width,
                    area.origin.x + area.size.width,
                ),
            },
        );
    }

    /// Spike shows `wv` (parked in the agent stage) through the stage, a child window over the page area that
    /// ignores the mouse; the other parked pages hide meanwhile.
    fn show_glass(&mut self, tab: TabId, wv: &WKWebView) {
        self.park(wv, tab);
        let stage = self.stage_of(tab);
        if let Some(content) = stage.contentView() {
            // The watched page on top of the other parked ones, which stay shown: a hidden view's page counts as hidden
            // (blurred, and slowed down by WebKit while its agent works). Reordering costs it no focus.
            content.addSubview_positioned_relativeTo(
                wv,
                objc2_app_kit::NSWindowOrderingMode::Above,
                None,
            );
            // The content area's rounded bottom corners, as the window draws them (`build_content`); laid beside the
            // inspector's list, the page reaches none of them.
            let beside = self.hole(tab).is_some();
            ui::clip_corners(&content, if beside { 0.0 } else { metrics::CONTENT_RADIUS });
            let layer: Option<Retained<AnyObject>> = unsafe { msg_send![&*content, layer] };
            if let Some(layer) = layer {
                // kCALayerMinXMinYCorner | kCALayerMaxXMinYCorner: the bottom ones (y up).
                let _: () = unsafe { msg_send![&*layer, setMaskedCorners: 3usize] };
            }
            // Its border too, which the stage covers: on top of the page, its top edge out of sight.
            let border = self.glass_border.get_or_init(|| {
                let b = PwView::new(self.mtm);
                b.set_passthrough(true);
                b.on_layer(|_, l| {
                    ui::style_layer(
                        l,
                        None,
                        Some((&colors::border(), 1.0)),
                        metrics::CONTENT_RADIUS,
                    )
                });
                b
            });
            border.removeFromSuperview();
            content.addSubview(border);
            border.setHidden(beside);
        }
        stage.setHasShadow(false);
        self.glass_tab = Some(tab);
        self.place_glass();
        stage.setAlphaValue(crate::unseen::alpha(1.0));
        if stage.parentWindow().is_none() {
            unsafe {
                self.window
                    .addChildWindow_ordered(&stage, objc2_app_kit::NSWindowOrderingMode::Above)
            };
        }
    }

    /// The stage over the page area, and the shown page filling it.
    fn place_glass(&self) {
        let Some(tab) = self.glass_tab else {
            return;
        };
        let Some(stage) = self.agent_stages.borrow().get(&tab).cloned() else {
            return;
        };
        let area = self.page_frame(tab);
        // Beside the inspector's list: the window is the smaller place, and what it holds keeps its measure.
        let hole = self.hole(tab).map(|(at, _)| at);
        let on_screen = self
            .window
            .convertRectToScreen(self.content.convertRect_toView(hole.unwrap_or(area), None));
        stage.setFrame_display(on_screen, true);
        if let Some(content) = stage.contentView() {
            if content.bounds().size != area.size {
                content.setBoundsSize(area.size);
            }
            let radius = match hole {
                Some(_) => 0.0,
                None => metrics::CONTENT_RADIUS,
            };
            let layer: Option<Retained<AnyObject>> = unsafe { msg_send![&*content, layer] };
            if let Some(layer) = layer {
                let _: () = unsafe { msg_send![&*layer, setCornerRadius: radius] };
            }
        }
        if let Some(page) = self.tabs.get(&tab).and_then(|e| e.page.as_ref()) {
            page.webview()
                .setFrame(ui::rect(0.0, 0.0, area.size.width, area.size.height));
        }
        if let Some(border) = self.glass_border.get() {
            border.setFrame(ui::rect(0.0, 0.0, area.size.width, area.size.height + 4.0));
            border.setHidden(hole.is_some());
        }
    }

    /// the glass shows while the locked agent's tab is the one shown, its window isn't minimized and nothing
    /// is drawn in the window over its page (an error, crash or memory screen, which then shows instead).
    fn sync_glass(&mut self) {
        if !glass_enabled() {
            return;
        }
        let want = self.shown_page.filter(|t| {
            self.is_locked(*t)
                && !self.window.isMiniaturized()
                && self.tabs.get(t).is_some_and(|e| e.overlay == Overlay::None)
        });
        match (self.glass_tab, want) {
            (Some(_), None) => self.hide_glass(),
            (None, Some(tab)) => {
                if let Some(page) = self.tabs.get(&tab).and_then(|e| e.page.clone()) {
                    self.show_glass(tab, page.webview());
                }
            }
            _ => {}
        }
    }

    /// The window is about to be minimized (the glass goes, so the agent's page stays on screen and unthrottled),
    /// or was brought back.
    pub fn miniaturize_changed(&mut self) {
        self.sync_glass();
        self.sync_inspector();
    }

    /// Back behind the user's windows, invisible, every parked page shown in it again.
    pub fn hide_glass(&mut self) {
        let Some(tab) = self.glass_tab.take() else {
            return;
        };
        let Some(stage) = self.agent_stages.borrow().get(&tab).cloned() else {
            return;
        };
        let stage = &stage;
        self.window.removeChildWindow(stage);
        self.leave_stage(stage);
        stage.setAlphaValue(0.0);
        stage.orderWindow_relativeTo(
            objc2_app_kit::NSWindowOrderingMode::Below,
            self.window.windowNumber(),
        );
        if let Some(content) = stage.contentView() {
            for v in content.subviews().iter() {
                v.setHidden(false);
            }
        }
        if let Some(border) = self.glass_border.get() {
            border.setHidden(true);
        }
    }

    /// Puts the theme in force in this window: the frame's tint, agents' pins, and every color drawn (an accent or tint
    /// change triggers no redraw on its own).
    pub fn apply_theme(&mut self) {
        // A private window: dark chrome on one fixed color whatever the theme (D-43).
        if self.config.private {
            let dark = unsafe { objc2_app_kit::NSAppearanceNameDarkAqua };
            self.window
                .setAppearance(objc2_app_kit::NSAppearance::appearanceNamed(dark).as_deref());
            self.window.setRestorable(false);
            self.set_backdrop(true);
            self.set_tint(Some(crate::theme::private_frame()));
        } else {
            self.set_backdrop(!crate::theme::translucent());
            self.set_tint(crate::theme::tint());
        }
        self.pin_agent_pages();
        fn redraw(v: &NSView) {
            v.setNeedsDisplay(true);
            for sub in v.subviews().iter() {
                if sub.downcast_ref::<WKWebView>().is_none() {
                    redraw(&sub);
                }
            }
        }
        if let Some(content) = self.window.contentView() {
            redraw(&content);
        }
        // Colored images and the downloads ring take the new accent.
        self.notes_tinted.set(None);
        if let Some(badge) = &self.download_badge {
            badge.reset();
        }
        self.refresh_all();
        self.refresh_download_badge();
    }

    /// The frame's own color: unless the user chose a translucent frame, an opaque layer under the chrome hides
    /// what the window's effect view shows of what is behind the window, and the effect stops blending.
    fn set_backdrop(&mut self, solid: bool) {
        let Some(content) = self.window.contentView() else {
            return;
        };
        if let Some(effect) = content.downcast_ref::<NSVisualEffectView>() {
            effect.setState(if solid {
                NSVisualEffectState::Inactive
            } else {
                NSVisualEffectState::FollowsWindowActiveState
            });
        }
        if !solid {
            if let Some(v) = self.backdrop_view.take() {
                v.removeFromSuperview();
            }
            return;
        }
        if self.backdrop_view.is_some() {
            return;
        }
        let v = PwView::new(self.mtm);
        v.set_passthrough(true);
        v.setFrame(content.bounds());
        v.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        // Under everything, the tint included.
        let below = content.subviews().iter().next();
        content.addSubview_positioned_relativeTo(
            &v,
            objc2_app_kit::NSWindowOrderingMode::Below,
            below.as_deref(),
        );
        // Its color follows light and dark (the layer is styled again when the appearance changes).
        v.on_layer(|view, l| {
            ui::style_layer(
                l,
                Some(&crate::theme::frame_color(ui::is_dark(view))),
                None,
                0.0,
            )
        });
        self.backdrop_view = Some(v);
    }

    /// Whether this window's frame has its own color, not what is behind it (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn solid(&self) -> bool {
        self.backdrop_view.is_some()
    }

    /// The frame's tint: a plain layer under the chrome (no backing store), only while one is chosen.
    fn set_tint(&mut self, color: Option<Retained<NSColor>>) {
        let Some(color) = color else {
            if let Some(v) = self.tint_view.take() {
                v.removeFromSuperview();
            }
            return;
        };
        let Some(effect) = self.window.contentView() else {
            return;
        };
        let view = self.tint_view.get_or_insert_with(|| {
            let v = PwView::new(self.mtm);
            v.set_passthrough(true);
            v.setFrame(effect.bounds());
            v.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            // Under the chrome, over the frame's own color when it has one.
            match &self.backdrop_view {
                Some(backdrop) => effect.addSubview_positioned_relativeTo(
                    &v,
                    objc2_app_kit::NSWindowOrderingMode::Above,
                    Some(backdrop),
                ),
                None => {
                    let below = effect.subviews().iter().next();
                    effect.addSubview_positioned_relativeTo(
                        &v,
                        objc2_app_kit::NSWindowOrderingMode::Below,
                        below.as_deref(),
                    );
                }
            }
            v
        });
        view.on_layer(move |_, l| ui::style_layer(l, Some(&color), None, 0.0));
        view.setNeedsDisplay(true);
    }

    /// Agents' web views keep the system's appearance while the app's is overridden.
    pub fn pin_agent_pages(&self) {
        // A private window's pages: the user's theme, not its dark chrome.
        if self.config.private {
            self.content
                .setAppearance(crate::theme::page_appearance().as_deref());
        }
        let appearance = crate::theme::agent_appearance();
        for (id, e) in &self.tabs {
            if self.is_agent_tab(*id)
                && let Some(p) = &e.page
            {
                p.webview().setAppearance(appearance.as_deref());
            }
        }
    }

    /// Whether this window shows a tint (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn tinted(&self) -> bool {
        self.tint_view.is_some()
    }

    /// Closes the agent stage with the window.
    pub fn close_agent_stage(&self) {
        for (_, stage) in self.agent_stages.borrow_mut().drain() {
            crate::app::unregister_agent_stage(stage.windowNumber());
            stage.orderOut(None);
        }
        if let Some(front) = self.stage_front.get() {
            front.orderOut(None);
        }
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// The tab whose web view holds keyboard focus in this window, if any.
    pub fn responder_tab(&self) -> Option<TabId> {
        let responder = self.window.firstResponder()?;
        let view = responder.downcast_ref::<NSView>()?;
        self.tabs.iter().find_map(|(id, e)| {
            let page = e.page.as_ref()?;
            let wv: &NSView = page.webview();
            view.isDescendantOf(wv).then_some(*id)
        })
    }

    pub fn tab_owner(&self, tab: TabId) -> Option<Owner> {
        self.model.get(tab).map(|t| t.owner.clone())
    }

    /// Tabs owned by `owner`, in strip order.
    pub fn tabs_of(&self, owner: &Owner) -> Vec<TabId> {
        self.model
            .tabs()
            .iter()
            .filter(|t| &t.owner == owner)
            .map(|t| t.id)
            .collect()
    }

    pub fn tab_title(&self, tab: TabId) -> String {
        self.model
            .get(tab)
            .map(|t| t.title.clone())
            .unwrap_or_default()
    }

    pub fn page_of(&self, tab: TabId) -> Option<Rc<Page>> {
        self.tabs.get(&tab)?.page.clone()
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks (and the engine host)
    /// Chrome controls by name, for tests that click the real buttons.
    pub fn control(&self, name: &str) -> Option<Retained<NSButton>> {
        match name {
            "back" => Some(self.back.clone()),
            "forward" => Some(self.forward.clone()),
            "reload" => Some(self.reload.clone()),
            "new_tab" => Some(self.strip.new_tab_button()),
            "bookmark_star" => Some(self.star.clone()),
            "downloads" => Some(self.downloads.clone()),
            "dialog_ok" => Some(self.dialog.ok.clone()),
            "dialog_cancel" => Some(self.dialog.cancel.clone()),
            "agent_bar" => Some(self.agent_bar.button.clone()),
            "notes" => Some(self.notes_button.clone()),
            "assistant" => Some(self.assistant_button.clone()),
            "menu" => Some(self.menu_button.clone()),
            "overlay_button" => Some(self.overlay_button.clone()),
            "other_bookmarks" => Some(self.other_bookmarks.button.clone()),
            "agent_bar_secondary" => Some(self.agent_bar.secondary.clone()),
            "agent_bar_always" => Some(self.agent_bar.always.clone()),
            "agent_bar_more" => Some(self.agent_bar.more.clone()),
            "memory_sleep" => Some(self.memory_bar.sleep.clone()),
            "memory_always" => Some(self.memory_bar.always.clone()),
            "memory_later" => Some(self.memory_bar.later.clone()),
            "hang_wait" => Some(self.hang_bar.wait.clone()),
            "hang_restart" => Some(self.hang_bar.restart.clone()),
            _ => None,
        }
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks (and the engine host)
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn drag_info(&self) -> String {
        let Some(page) = self.active_page() else {
            return "no page".into();
        };
        let wv = page.webview();
        let types: Vec<String> = wv
            .registeredDraggedTypes()
            .iter()
            .map(|t| t.to_string())
            .collect();
        let center = objc2_foundation::NSPoint::new(
            wv.bounds().size.width / 2.0,
            wv.bounds().size.height / 2.0,
        );
        let in_window = wv.convertPoint_toView(center, None);
        let hit = self
            .window
            .contentView()
            .and_then(|c| unsafe { c.superview() })
            .and_then(|f| f.hitTest(in_window))
            .map(|v| v.class().name().to_string_lossy().into_owned())
            .unwrap_or_else(|| "nil".into());
        format!(
            "registered types: {types:?}; hit at center: {hit}; hidden: {}",
            wv.isHidden()
        )
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn focus_control(&self, name: &str) -> bool {
        match name {
            "tab_strip" => self.window.makeFirstResponder(Some(&self.strip.view)),
            "address" => {
                self.address.focus();
                true
            }
            // The shown tab's page: keys go to it as typed on a keyboard.
            "page" => self
                .active_page()
                .is_some_and(|p| self.window.makeFirstResponder(Some(p.webview()))),
            _ => false,
        }
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn downloads_indicator_visible(&self) -> bool {
        !self.downloads.isHidden()
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn strip_layouts(&self) -> u64 {
        self.strip.layout_count()
    }

    /// Drags a tab along the strip by `by` points (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn drag_tab(&self, tab: u64, by: f64) {
        self.strip.simulate_drag(TabId(tab), by);
    }

    /// Where the strip's "+" is in the window (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn plus_frame(&self) -> Option<[f64; 4]> {
        self.strip.plus_frame()
    }

    /// Where a tab's close button is in the window (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn close_frame(&self, tab: u64) -> Option<[f64; 4]> {
        self.strip.close_frame(TabId(tab))
    }

    /// Where a tab is in the window (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn tab_frame(&self, tab: u64) -> Option<[f64; 4]> {
        self.strip.tab_frame(TabId(tab))
    }

    /// What a tab says in the strip, the key of the icon it shows, and whether it draws its picture (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn tab_says(&self, tab: u64) -> Option<(String, Option<String>, bool)> {
        self.strip.says(TabId(tab))
    }

    /// Whether a tab's layer cuts what is drawn past its bounds (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn tab_clips(&self, tab: u64) -> Option<bool> {
        self.strip.clips(TabId(tab))
    }

    /// A tab's speaker icon, if it shows (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn sound_icon(&self, tab: u64) -> Option<(&'static str, [f64; 4])> {
        self.strip.sound_icon(TabId(tab))
    }

    /// Whether `tab` shows the moon of a tab asleep.
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn sleep_icon(&self, tab: u64) -> bool {
        self.strip.sleep_icon(TabId(tab))
    }

    /// The tab layout and where the strip, the address field and the content are (x, y from the top left, w, h).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn layout_frames(&self) -> (&'static str, bool, [[f64; 4]; 3]) {
        let f = |v: &NSView| {
            let r = v.frame();
            [r.origin.x, r.origin.y, r.size.width, r.size.height]
        };
        let name = match self.side {
            None => "top",
            Some(TabSide::Left) => "left",
            Some(TabSide::Right) => "right",
        };
        (
            name,
            self.rail,
            [
                f(&self.strip.view),
                f(&self.address.container),
                f(&self.content),
            ],
        )
    }

    /// The bars' size changed (Settings): the window's top is laid out again at once and drawn at its new shape.
    /// Beside a column of tabs nothing moves: the toolbar keeps the title band's sizes.
    pub fn bars_changed(&self) {
        crate::tab_card::leave();
        self.layout();
        self.strip.redraw();
        self.address.container.setNeedsDisplay(true);
    }

    /// Switches between tabs on top and a tab column at one side, full or collapsed to icons (snaps: no
    /// animation).
    pub fn set_tab_layout(&mut self, layout: TabLayout, rail: bool) {
        let side = side_of(layout);
        if side == self.side && rail == self.rail {
            return;
        }
        crate::tab_card::leave();
        self.side = side;
        self.rail = rail;
        self.band.setHidden(side.is_none());
        self.strip.set_vertical(side.is_some(), rail);
        fit_title_bar(&self.window, side);
        self.layout();
    }

    /// The chrome's views whose layer holds drawn contents (a backing store): class, width and height in points,
    /// hidden. Web views are not walked into (their content is WebKit's).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn backing_stores(&self) -> Vec<(String, f64, f64, bool)> {
        fn walk(view: &NSView, out: &mut Vec<(String, f64, f64, bool)>) {
            let layer: Option<Retained<AnyObject>> = unsafe { msg_send![view, layer] };
            if let Some(layer) = layer {
                let contents: *mut AnyObject = unsafe { msg_send![&*layer, contents] };
                if !contents.is_null() {
                    let size = view.bounds().size;
                    out.push((
                        view.class().name().to_string_lossy().into_owned(),
                        size.width,
                        size.height,
                        view.isHidden(),
                    ));
                }
            }
            if view.isKindOfClass(WKWebView::class()) {
                return;
            }
            for sub in view.subviews().iter() {
                walk(&sub, out);
            }
        }
        let mut out = Vec::new();
        if let Some(root) = self.window.contentView() {
            walk(&root, &mut out);
        }
        out
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn address_bar(&self) -> &AddressBar {
        &self.address
    }

    /// PNG of the whole window: chrome via AppKit's display cache, page content via WKWebView's snapshot (the web
    /// content is drawn by another process and is missing from the AppKit cache). Public API only; needs no screen
    /// recording permission.
    pub fn capture_png(&self, done: impl FnOnce(Option<Vec<u8>>) + 'static) {
        let Some(root) = self.window.contentView() else {
            return done(None);
        };
        let bounds = root.bounds();
        let Some(rep) = root.bitmapImageRepForCachingDisplayInRect(bounds) else {
            return done(None);
        };
        root.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
        // The assistant's panel is a page too: its picture goes in after the tab's.
        let panel = self.assistant.as_ref().map(|p| {
            let view = p.view();
            (
                view.retain(),
                view.convertRect_toView(view.bounds(), Some(&root)),
            )
        });
        let beside = self.inspector_picture(&root);
        let finish = move |rep: Retained<objc2_app_kit::NSBitmapImageRep>| match panel {
            Some((view, at)) => {
                snapshot_into(rep, &view, at, Vec::new(), move |rep| {
                    done(encode_png(&rep))
                });
            }
            None => done(encode_png(&rep)),
        };
        // A screen over the page (an error, a crash) is what the window shows then: the page under it stays out.
        let page = self
            .active_page()
            .filter(|_| self.shown_page.is_some() && self.overlay_view.isHidden());
        let Some(page) = page else {
            return finish(rep);
        };
        // Where the page really is (agent tabs sit below the agent bar), not the whole content area.
        let wv = page.webview();
        let target = match &beside {
            Some(b) => b.page_at,
            None => wv.convertRect_toView(wv.bounds(), Some(&root)),
        };
        // What the window draws over the page (a link's address, the bars at its top): the page's picture would
        // cover it.
        let over: Vec<_> = [
            self.link_strip.picture(&root),
            view_picture(&self.memory_bar.view, &root),
            view_picture(&self.hang_bar.view, &root),
            view_picture(&self.password_bar.view, &root),
        ]
        .into_iter()
        .flatten()
        .collect();
        let Some(beside) = beside else {
            return snapshot_into(rep, wv, target, over, finish);
        };
        // The inspector's panel lies under the page and beside it; its frames over it.
        let page = wv.retain();
        let over = beside.over.into_iter().chain(over).collect();
        snapshot_into(
            rep,
            &beside.panel,
            beside.panel_at,
            Vec::new(),
            move |rep| snapshot_into(rep, &page, target, over, finish),
        );
    }

    fn layout(&self) {
        if let Some(view) = self.window.contentView() {
            self.layout_in(view.bounds().size);
        }
    }

    fn layout_in(&self, size: NSSize) {
        if let Some(side) = self.side {
            return self.layout_side(size, side);
        }
        let (w, h) = (size.width, size.height);
        let full_screen = self
            .window
            .styleMask()
            .contains(NSWindowStyleMask::FullScreen);
        let bars = metrics::bars();
        self.strip
            .view
            .setFrame(ui::rect(0.0, 0.0, w, bars.tab_row));
        self.strip.set_leading(if full_screen {
            metrics::CONTENT_INSET
        } else {
            metrics::TRAFFIC_LIGHTS
        });

        // The sheet: from under the tabs to the window's lower inset, behind the toolbar and the page.
        self.sheet.setHidden(false);
        self.sheet.setFrame(ui::rect(
            metrics::CONTENT_INSET,
            bars.tab_row,
            w - 2.0 * metrics::CONTENT_INSET,
            h - bars.tab_row - metrics::CONTENT_INSET,
        ));
        ui::round_corners(&self.content, true);

        let ty = bars.tab_row;
        let bh = metrics::ICON_BUTTON;
        let by = ty + (bars.toolbar - bh) / 2.0;
        let mut x = metrics::CONTENT_INSET + 4.0;
        for b in [&self.back, &self.forward, &self.reload] {
            b.setFrame(ui::rect(x, by, bh, bh));
            x += bh + 2.0;
        }
        let ay = ty + (bars.toolbar - bars.address_height) / 2.0;
        self.place_toolbar_end(
            x + 6.0,
            w - metrics::CONTENT_INSET - 4.0,
            by,
            ay,
            bars.address_height,
        );

        let mut cy = bars.tab_row + bars.toolbar;
        if !self.bookmarks_bar.isHidden() {
            let bar_h = metrics::BOOKMARKS_BAR;
            let bar_w = w - 2.0 * metrics::CONTENT_INSET;
            self.bookmarks_bar
                .setFrame(ui::rect(metrics::CONTENT_INSET, cy, bar_w, bar_h));
            self.place_bar_buttons(bar_w, bar_h);
            cy += bar_h;
        }
        let area_w = w - 2.0 * metrics::CONTENT_INSET;
        let beside = self.place_assistant(metrics::CONTENT_INSET + area_w, cy, area_w, h);
        self.content.setFrame(ui::rect(
            metrics::CONTENT_INSET,
            cy,
            area_w - beside,
            h - cy - metrics::CONTENT_INSET,
        ));
        self.content.relayout();
        self.layout_content();
    }

    /// The toolbar's end as it is laid out, and its menu's items (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn toolbar_end(&self) -> serde_json::Value {
        let menu = crate::menu::toolbar_menu(self.mtm);
        let items: Vec<serde_json::Value> = menu
            .itemArray()
            .iter()
            .map(|i| {
                if i.isSeparatorItem() {
                    serde_json::Value::Null
                } else {
                    serde_json::json!(i.title().to_string())
                }
            })
            .collect();
        let field = self.address.container.frame();
        serde_json::json!({
            "items": items,
            "field_end": field.origin.x + field.size.width,
            "star": self.star.frame().origin.x,
            "notes": self.notes_button.frame().origin.x,
            "assistant": self.assistant_button.frame().origin.x,
            "menu": self.menu_button.frame().origin.x,
        })
    }

    /// The toolbar's end, from `right_edge` inward: the menu, the downloads button while it shows, the assistant's and
    /// the notes' buttons (a private window: its mark instead of those two); then the address field from `left` up to
    /// them, with the bookmark star inside its end.
    fn place_toolbar_end(&self, left: f64, right_edge: f64, by: f64, ay: f64, ah: f64) {
        let bh = metrics::ICON_BUTTON;
        let step = bh + 2.0;
        let mut rx = right_edge - bh;
        self.menu_button.setFrame(ui::rect(rx, by, bh, bh));
        rx -= step;
        if !self.downloads.isHidden() {
            self.downloads.setFrame(ui::rect(rx, by, bh, bh));
            rx -= step;
        }
        if self.config.private {
            self.private_badge.setFrame(ui::rect(rx, by, bh, bh));
            rx -= step;
        } else {
            if !self.assistant_button.isHidden() {
                self.assistant_button.setFrame(ui::rect(rx, by, bh, bh));
                rx -= step;
            }
            self.notes_button.setFrame(ui::rect(rx, by, bh, bh));
            rx -= step;
        }
        // `rx` is where a further button would start: the field ends a little before the last one placed.
        let field_end = rx + step - 6.0;
        // The star stands clear of the field's rounded end.
        let star_inset = 7.0;
        self.address.set_trailing(if self.config.private {
            0.0
        } else {
            bh + star_inset - 2.0
        });
        self.address
            .container
            .setFrame(ui::rect(left, ay, field_end - left, ah));
        self.address.container.relayout();
        self.star
            .setFrame(ui::rect(field_end - bh - star_inset, by, bh, bh));
        for (button, plate) in &self.plates {
            plate.setFrame(button.frame());
            plate.setHidden(button.isHidden());
        }
    }

    /// Places the assistant's panel at the right of the page area (`right`: the area's right edge, `area_w` its
    /// width before the panel) and returns the width the page area gives up for it: nothing while it is closed. The
    /// panel is a sibling of the content area, never inside it: the page area stays what tabs' pages are placed in.
    fn place_assistant(&self, right: f64, cy: f64, area_w: f64, h: f64) -> f64 {
        let Some(panel) = &self.assistant else {
            return 0.0;
        };
        // A narrow window: the panel takes at most half of the room.
        let width = crate::assistant::WIDTH.min((area_w / 2.0).floor());
        panel.view().setFrame(ui::rect(
            right - width,
            cy,
            width,
            h - cy - metrics::CONTENT_INSET,
        ));
        width + ASSISTANT_GAP
    }

    /// What lies inside the content area: the bars, the dialog, the new tab page.
    fn layout_content(&self) {
        self.place_glass();
        // The content's own layout fills it with each page; the shown one gives the agent bar its room back (a
        // window resized while the bar asks the user something or a watched tab's bar shows covered the bar).
        self.place_shown_page();
        self.place_inspector();
        let cb = self.content.bounds();
        self.agent_bar
            .view
            .setFrame(ui::rect(0.0, 0.0, cb.size.width, AGENT_BAR_HEIGHT));
        self.agent_bar.view.relayout();
        let below = if self.agent_bar.view.isHidden() {
            0.0
        } else {
            AGENT_BAR_HEIGHT
        };
        self.memory_bar
            .view
            .setFrame(ui::rect(0.0, below, cb.size.width, AGENT_BAR_HEIGHT));
        self.memory_bar.view.relayout();
        let below_memory = below
            + if self.memory_bar.view.isHidden() {
                0.0
            } else {
                AGENT_BAR_HEIGHT
            };
        self.password_bar.view.setFrame(ui::rect(
            0.0,
            below_memory,
            cb.size.width,
            AGENT_BAR_HEIGHT,
        ));
        self.password_bar.view.relayout();
        let below_password = below_memory
            + if self.password_bar.view.isHidden() {
                0.0
            } else {
                AGENT_BAR_HEIGHT
            };
        self.hang_bar.view.setFrame(ui::rect(
            0.0,
            below_password,
            cb.size.width,
            AGENT_BAR_HEIGHT,
        ));
        self.hang_bar.view.relayout();
        let w = (cb.size.width - 40.0).clamp(200.0, 440.0);
        let h = if self.dialog.permission.get() {
            permission_card_height(&self.dialog.message, w)
        } else if self.dialog.input.isHidden() {
            132.0
        } else {
            168.0
        };
        self.dialog
            .view
            .setFrame(ui::rect((cb.size.width - w) / 2.0, 16.0, w, h));
        self.dialog.view.relayout();
        if let Some(bar) = &self.find_bar {
            let top = below
                + if self.memory_bar.view.isHidden() {
                    0.0
                } else {
                    AGENT_BAR_HEIGHT
                };
            // Over the page, not over the inspector's list beside it.
            let right = self
                .model
                .active()
                .and_then(|t| self.hole(t))
                .map_or(cb.size.width, |(at, _)| at.origin.x + at.size.width);
            bar.view.setFrame(ui::rect(
                (right - crate::find_bar::WIDTH - 12.0).max(4.0),
                top + 10.0,
                crate::find_bar::WIDTH,
                crate::find_bar::HEIGHT,
            ));
        }

        // The new tab page fills the overlay (which fills the content area).
        if let Some(page) = &self.newtab {
            page.view.setFrame(self.overlay_view.bounds());
            page.layout();
        }
    }

    /// Side tabs: the tabs in a column at one side, full height; the toolbar in the title band beside it (after the
    /// traffic lights when the column is on the right); the bookmarks bar and the content under the toolbar.
    fn layout_side(&self, size: NSSize, side: TabSide) {
        let (w, h) = (size.width, size.height);
        let full_screen = self
            .window
            .styleMask()
            .contains(NSWindowStyleMask::FullScreen);
        let column = if self.rail { SIDE_RAIL } else { SIDE_COLUMN };
        let (column_x, area_x) = match side {
            TabSide::Left => (0.0, column),
            TabSide::Right => (w - column, 0.0),
        };
        let area_w = w - column;
        // No sheet beside a column of tabs: the page is a card of its own.
        self.sheet.setHidden(true);
        ui::round_corners(&self.content, false);
        let band_h = metrics::TITLE_BAND;
        // The bookmarks bar reaches into the band: its icons are as far under the field as the window's edge is above
        // it. The first tab is on its line; without it, level with the page's top.
        let (under, first_tab) = if self.bookmarks_bar.isHidden() {
            (band_h, band_h)
        } else {
            let under = band_h - (metrics::BOOKMARKS_BAR - BAR_ICON) / 2.0;
            (
                under,
                under + (metrics::BOOKMARKS_BAR - metrics::TAB_HEIGHT) / 2.0,
            )
        };
        self.strip.view.setFrame(ui::rect(column_x, 0.0, column, h));
        self.strip.set_column_top(first_tab);

        // The toolbar, in the title band.
        self.band.setFrame(ui::rect(area_x, 0.0, area_w, band_h));
        let bh = metrics::ICON_BUTTON;
        let by = (band_h - bh) / 2.0;
        // After the traffic lights (a collapsed column on the left is narrower than they are).
        let mut x = if full_screen {
            area_x + metrics::CONTENT_INSET
        } else {
            (area_x + metrics::CONTENT_INSET).max(metrics::TRAFFIC_LIGHTS_BAND)
        };
        for b in [&self.back, &self.forward, &self.reload] {
            b.setFrame(ui::rect(x, by, bh, bh));
            x += bh + 2.0;
        }
        let right_edge = area_x + area_w - metrics::CONTENT_INSET;
        let ah = metrics::COMPACT.address_height;
        let ay = (band_h - ah) / 2.0;
        self.place_toolbar_end(x + 6.0, right_edge, by, ay, ah);

        let mut cy = under;
        if !self.bookmarks_bar.isHidden() {
            let bar_h = metrics::BOOKMARKS_BAR;
            let bar_w = area_w - 2.0 * metrics::CONTENT_INSET;
            self.bookmarks_bar.setFrame(ui::rect(
                area_x + metrics::CONTENT_INSET,
                cy,
                bar_w,
                bar_h,
            ));
            self.place_bar_buttons(bar_w, bar_h);
            cy += bar_h;
        }
        let content_x = match side {
            TabSide::Left => area_x,
            TabSide::Right => metrics::CONTENT_INSET,
        };
        let page_w = area_w - metrics::CONTENT_INSET;
        let beside = self.place_assistant(content_x + page_w, cy, page_w, h);
        self.content.setFrame(ui::rect(
            content_x,
            cy,
            page_w - beside,
            h - cy - metrics::CONTENT_INSET,
        ));
        self.content.relayout();
        self.layout_content();
    }
}

impl Drop for BrowserWindow {
    fn drop(&mut self) {
        self.window.setDelegate(None);
    }
}

/// Draws `view`'s own picture into `rep` at `target` (web content is drawn by another process and is missing from
/// AppKit's display cache), then `over` on top of it, and hands `rep` on.
fn snapshot_into(
    rep: Retained<objc2_app_kit::NSBitmapImageRep>,
    view: &WKWebView,
    target: objc2_foundation::NSRect,
    over: Vec<(Retained<objc2_app_kit::NSImage>, objc2_foundation::NSRect)>,
    then: impl FnOnce(Retained<objc2_app_kit::NSBitmapImageRep>) + 'static,
) {
    let then = Cell::new(Some(then));
    let block = RcBlock::new(
        move |image: *mut objc2_app_kit::NSImage, _err: *mut objc2_foundation::NSError| {
            if let Some(image) = unsafe { image.as_ref() } {
                let ctx = objc2_app_kit::NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep);
                objc2_app_kit::NSGraphicsContext::saveGraphicsState_class();
                objc2_app_kit::NSGraphicsContext::setCurrentContext(ctx.as_deref());
                image.drawInRect(target);
                for (picture, at) in &over {
                    picture.drawInRect(*at);
                }
                objc2_app_kit::NSGraphicsContext::restoreGraphicsState_class();
            }
            if let Some(then) = then.take() {
                then(rep.clone());
            }
        },
    );
    unsafe { view.takeSnapshotWithConfiguration_completionHandler(None, &block) };
}

/// `view`'s picture and where it is in `root`, while it shows: for a picture of the window, where the page's own
/// picture is drawn over everything in its area.
fn view_picture(
    view: &NSView,
    root: &NSView,
) -> Option<(Retained<objc2_app_kit::NSImage>, objc2_foundation::NSRect)> {
    if view.isHiddenOrHasHiddenAncestor() {
        return None;
    }
    let bounds = view.bounds();
    let rep = view.bitmapImageRepForCachingDisplayInRect(bounds)?;
    view.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
    let image = objc2_app_kit::NSImage::initWithSize(
        <objc2_app_kit::NSImage as objc2::AnyThread>::alloc(),
        bounds.size,
    );
    image.addRepresentation(&rep);
    Some((image, view.convertRect_toView(bounds, Some(root))))
}

/// Before macOS 26 a web view's top inset can't be set (`Page::with_configuration`), so WebKit guesses one from the
/// title bar of its full-screen window as a page goes full screen, and the page jumps when the bar leaves. A
/// transparent bar leaves nothing to guess. WebKit keeps that window for the page's later full screens, and it stays
/// so (its bar only shows when the pointer reaches the top in full screen). Not yet seen on a Mac before 26.
/// A page about to be shown to a person while it is in a full screen nobody saw (an agent's, `full_screen`): it
/// leaves it first, as it would if the person had left at once, and WebKit gives its view back.
/// Whether the user's tabs opened behind hold their media until first shown: in a browser a person watches (test
/// builds: also unseen, with `PUROWSER_TEST_HOLD_MEDIA=1`, so tests stay off the screen).
fn holds_background_media() -> bool {
    !crate::unseen::on()
        || (cfg!(feature = "test-hooks") && std::env::var_os("PUROWSER_TEST_HOLD_MEDIA").is_some())
}

fn leave_quiet_full_screen(wv: &WKWebView) {
    if crate::full_screen::is_quiet(wv) {
        unsafe { wv.closeAllMediaPresentationsWithCompletionHandler(None) };
    }
}

fn keep_full_screen_inset_off(wv: &WKWebView) {
    let sets_insets: bool =
        unsafe { msg_send![wv, respondsToSelector: objc2::sel!(setObscuredContentInsets:)] };
    if sets_insets {
        return;
    }
    if let Some(full) = wv.window()
        && crate::app::is_webkit_full_screen(&full)
        && !full.titlebarAppearsTransparent()
    {
        full.setTitlebarAppearsTransparent(true);
    }
}

/// Ends a sheet without its close animation, which AppKit plays synchronously (~270 ms main-thread block,
/// found by ST-10).
fn end_sheet_now(window: &NSWindow, sheet: &NSWindow) {
    sheet.setAnimationBehavior(objc2_app_kit::NSWindowAnimationBehavior::None);
    objc2_app_kit::NSAnimationContext::beginGrouping();
    objc2_app_kit::NSAnimationContext::currentContext().setDuration(0.0);
    window.endSheet(sheet);
    objc2_app_kit::NSAnimationContext::endGrouping();
}

fn open_external(url: &str) {
    if let Some(u) = objc2_foundation::NSURL::URLWithString(&NSString::from_str(url)) {
        objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&u);
    }
}

fn present_open_panel(
    mtm: MainThreadMarker,
    window: &NSWindow,
    request: Rc<FileRequest>,
    requeue: Rc<Cell<bool>>,
    finished: impl Fn() + 'static,
) {
    let panel = objc2_app_kit::NSOpenPanel::openPanel(mtm);
    panel.setAllowsMultipleSelection(request.multiple);
    panel.setCanChooseDirectories(request.directories);
    panel.setCanChooseFiles(true);
    let panel_c = panel.clone();
    let block = RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
        let paths: Vec<std::path::PathBuf> = if response == objc2_app_kit::NSModalResponseOK {
            panel_c
                .URLs()
                .iter()
                .filter_map(|u| u.path().map(|p| std::path::PathBuf::from(p.to_string())))
                .collect()
        } else {
            Vec::new()
        };
        if !requeue.get() {
            request.answer(&paths);
        }
        finished();
    });
    panel.beginSheetModalForWindow_completionHandler(window, &block);
}

pub fn encode_png(rep: &objc2_app_kit::NSBitmapImageRep) -> Option<Vec<u8>> {
    let props = objc2_foundation::NSDictionary::new();
    let data = unsafe {
        rep.representationUsingType_properties(objc2_app_kit::NSBitmapImageFileType::PNG, &props)
    }?;
    Some(data.to_vec())
}

fn dialog_kind(kind: requests::DialogKind) -> &'static str {
    match kind {
        requests::DialogKind::Alert => "alert",
        requests::DialogKind::Confirm => "confirm",
        requests::DialogKind::Prompt => "prompt",
        requests::DialogKind::Permission => "permission",
    }
}

/// What the user did on a tab while it was recorded: the recorder's messages, in order, starting with the URL.
pub struct Recording {
    pub active: bool,
    pub entries: Vec<serde_json::Value>,
    /// The page's main heading when recording stopped: what the exported test checks at the end.
    pub heading: Option<String>,
}

/// The address of the link under the pointer: a strip in the bottom corner of the page area, flush with its edges,
/// its one free corner rounded. It takes no clicks and no hover: the page under it gets them.
struct LinkStrip {
    view: Retained<PwView>,
    label: Retained<NSTextField>,
    /// At the bottom right (the pointer is over the bottom left): the rounded corner is the other one.
    right: Rc<Cell<bool>>,
    /// The tab whose link it shows.
    tab: Cell<Option<TabId>>,
}

impl LinkStrip {
    const HEIGHT: f64 = 22.0;
    const PAD: f64 = 8.0;
    const RADIUS: f64 = 6.0;
    /// The most of the page area's width it takes.
    const SHARE: f64 = 0.5;

    fn new(mtm: MainThreadMarker, content: &PwView) -> Self {
        let view = PwView::new(mtm);
        view.set_passthrough(true);
        view.setHidden(true);
        let right = Rc::new(Cell::new(false));
        let at_right = right.clone();
        view.on_paint(move |v, _| {
            let b = v.bounds();
            let (w, h, r) = (b.size.width, b.size.height, Self::RADIUS);
            let dark = ui::is_dark(v);
            // The outline along its two free edges, the free corner rounded. The view is flipped: y grows down.
            let (corner_x, far_x, turn_x) = if at_right.get() {
                (0.0, w, r)
            } else {
                (w, 0.0, w - r)
            };
            let shape = objc2_app_kit::NSBezierPath::bezierPath();
            shape.moveToPoint(objc2_foundation::NSPoint::new(far_x, 0.0));
            shape.lineToPoint(objc2_foundation::NSPoint::new(turn_x, 0.0));
            shape.appendBezierPathWithArcFromPoint_toPoint_radius(
                objc2_foundation::NSPoint::new(corner_x, 0.0),
                objc2_foundation::NSPoint::new(corner_x, r),
                r,
            );
            shape.lineToPoint(objc2_foundation::NSPoint::new(corner_x, h));
            let fill = objc2_foundation::NSCopying::copy(&*shape);
            fill.lineToPoint(objc2_foundation::NSPoint::new(far_x, h));
            fill.closePath();
            colors::panel(dark).setFill();
            fill.fill();
            NSColor::separatorColor().setStroke();
            shape.setLineWidth(1.0);
            shape.stroke();
        });
        let label = ui::passive_label(mtm, "", 11.5);
        label.setTextColor(Some(&NSColor::secondaryLabelColor()));
        label.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingMiddle);
        view.addSubview(&label);
        content.addSubview(&view);
        Self {
            view,
            label,
            right,
            tab: Cell::new(None),
        }
    }

    fn show(
        &self,
        content: &PwView,
        tab: TabId,
        link: &str,
        area: NSSize,
        pointer: objc2_foundation::NSPoint,
    ) {
        self.tab.set(Some(tab));
        self.label.setStringValue(&NSString::from_str(link));
        let text = self.label.fittingSize();
        let w = (text.width + 2.0 * Self::PAD)
            .min((area.width * Self::SHARE).max(120.0))
            .min(area.width);
        let (h, y) = (Self::HEIGHT, area.height - Self::HEIGHT);
        // Out of the pointer's way: a link in that corner stays readable and clickable.
        let over_left = pointer.x <= w + 12.0 && pointer.y >= y - 12.0;
        self.right.set(over_left);
        let x = if over_left { area.width - w } else { 0.0 };
        self.view.setFrame(ui::rect(x, y, w, h));
        self.label.setFrame(ui::rect(
            Self::PAD,
            ((h - text.height) / 2.0).floor(),
            w - 2.0 * Self::PAD,
            text.height,
        ));
        // Above the page, whatever was added to the area since.
        content.addSubview_positioned_relativeTo(
            &self.view,
            objc2_app_kit::NSWindowOrderingMode::Above,
            None,
        );
        self.view.setHidden(false);
        self.view.setNeedsDisplay(true);
    }

    fn hide(&self) {
        self.tab.set(None);
        self.view.setHidden(true);
    }

    /// Its picture and where it is in `root`, while it shows: for a picture of the window, where the page's own
    /// picture is drawn over everything in its area.
    fn picture(
        &self,
        root: &NSView,
    ) -> Option<(Retained<objc2_app_kit::NSImage>, objc2_foundation::NSRect)> {
        view_picture(&self.view, root)
    }

    /// Gone when it shows `tab`'s link (the pointer left it, or its page went elsewhere).
    fn hide_for(&self, tab: TabId) {
        if self.tab.get() == Some(tab) {
            self.hide();
        }
    }

    /// Gone when it shows another tab's link than the one now shown.
    fn keep_for(&self, active: Option<TabId>) {
        if self.tab.get().is_some() && self.tab.get() != active {
            self.hide();
        }
    }

    fn shown(&self) -> Option<String> {
        (!self.view.isHidden()).then(|| self.label.stringValue().to_string())
    }
}

/// What an agent sees of a page event (`events.poll`); `None` for internal state changes.
fn agent_event(event: &PageEvent) -> Option<(&'static str, serde_json::Value)> {
    use serde_json::json;
    Some(match event {
        PageEvent::Recorded(_)
        | PageEvent::IconChanged(_)
        | PageEvent::Inspected { .. }
        | PageEvent::LinkHovered(_) => {
            return None;
        }
        // It may hold a password: never an agent's to see.
        PageEvent::Password(_) => return None,
        PageEvent::Observed(json) => (
            "page.observed",
            pw_protocol::js::from_js(json).unwrap_or(serde_json::Value::Null),
        ),
        PageEvent::Committed => ("page.commit", serde_json::Value::Null),
        PageEvent::Finished => ("page.load", serde_json::Value::Null),
        PageEvent::Failed {
            code, message, url, ..
        } => (
            "page.error",
            json!({ "code": code, "message": message, "url": url }),
        ),
        PageEvent::ContentProcessTerminated => ("page.crash", serde_json::Value::Null),
        PageEvent::CloseRequested => ("page.close_requested", serde_json::Value::Null),
        PageEvent::Dialog(d) => (
            "dialog.open",
            json!({ "type": dialog_kind(d.kind), "message": d.message, "default": d.default_text }),
        ),
        PageEvent::FileChooser(_) => ("page.file_chooser", serde_json::Value::Null),
        PageEvent::DownloadStarted { path } => ("download.start", json!({ "path": path })),
        PageEvent::DownloadFinished { path } => ("download.finish", json!({ "path": path })),
        PageEvent::DownloadFailed { path, message } => {
            ("download.fail", json!({ "path": path, "message": message }))
        }
        PageEvent::ExternalUrl { url } => ("page.external_url", json!({ "url": url })),
        PageEvent::StateChanged
        | PageEvent::Started
        | PageEvent::Cancelled
        | PageEvent::OpenInNewTab { .. } => return None,
    })
}

/// Which side the tab column is on (side tabs).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TabSide {
    Left,
    Right,
}

/// The tab column's width: the widest top tab plus the content inset on each side.
const SIDE_COLUMN: f64 = metrics::TAB_MAX + 2.0 * metrics::CONTENT_INSET;
/// Collapsed to icons: a pinned tab's width plus the inset on each side.
const SIDE_RAIL: f64 = metrics::TAB_PINNED + 2.0 * metrics::CONTENT_INSET;

/// The selection's text: a field's selected range, else the document's selection, looking into focused same-origin
/// frames (a cross-origin frame's selection can't be read from here).
const SELECTION_JS: &str = r#"
let d = document;
for (let depth = 0; depth < 8; depth++) {
  const a = d.activeElement;
  if (a && (a.tagName === 'INPUT' || a.tagName === 'TEXTAREA')) {
    try {
      if (a.selectionEnd > a.selectionStart) return a.value.slice(a.selectionStart, a.selectionEnd);
    } catch (e) {}
  }
  const s = String(d.getSelection ? d.getSelection() : '');
  if (s.trim()) return s;
  let inner = null;
  try { inner = a && a.contentDocument; } catch (e) {}
  if (!inner) break;
  d = inner;
}
return '';
"#;
/// The longest search made from a selection, in characters.
const SEARCH_SELECTION_MAX: usize = 400;

/// Watch mode shows a locked agent's tab through the agent stage; `PUROWSER_WATCH_GLASS=0` moves its view into
/// the window instead, as did (to compare).
fn glass_enabled() -> bool {
    std::env::var("PUROWSER_WATCH_GLASS").map_or(true, |v| v != "0")
}

/// A file name for a saved page from its title ("/" and ":" can't be in one), with `extension`.
fn file_name_from_title(title: &str, extension: &str) -> String {
    let name: String = title
        .chars()
        .map(|c| if "/:\\".contains(c) { '-' } else { c })
        .collect();
    let name = name.trim();
    let name = if name.is_empty() { "Page" } else { name };
    format!("{name}.{extension}")
}

/// The tab column's side for a tab layout (`None`: tabs on top).
fn side_of(layout: TabLayout) -> Option<TabSide> {
    match layout {
        TabLayout::Top => None,
        TabLayout::Left => Some(TabSide::Left),
        TabLayout::Right => Some(TabSide::Right),
    }
}

/// The bookmarks bar has buttons for this many bookmarks at most: no window shows more (a button is wider than
/// 24 pt, and 256 of them are wider than any screen).
const BAR_MOST: usize = 256;
/// The most other bookmarks their menu lists (the bookmarks page has them all).
const OTHER_MOST: usize = 300;

/// The size of an icon on the bookmarks bar.
const BAR_ICON: f64 = 16.0;

/// A bookmarks bar item's image: the site's icon, or a globe until it is known.
fn bar_icon(url: &str) -> Retained<objc2_app_kit::NSImage> {
    let icon = crate::favicon::key(url)
        .and_then(|k| crate::favicon::get(&k))
        .map(|i| objc2_foundation::NSCopying::copy(&*i))
        .or_else(|| ui::symbol("globe", ""))
        .unwrap_or_default();
    icon.setSize(NSSize::new(BAR_ICON, BAR_ICON));
    // Room after the icon: a button puts its title right against its image. The padded image draws the icon on
    // demand (no bitmap of its own); a template symbol stays a template, so it still takes the button's tint.
    let template = icon.isTemplate();
    let block = RcBlock::new(
        move |_rect: objc2_foundation::NSRect| -> objc2::runtime::Bool {
            icon.drawInRect(ui::rect(0.0, 0.0, BAR_ICON, BAR_ICON));
            objc2::runtime::Bool::YES
        },
    );
    let padded = objc2_app_kit::NSImage::imageWithSize_flipped_drawingHandler(
        NSSize::new(BAR_ICON + BAR_ICON_GAP, BAR_ICON),
        false,
        &block,
    );
    padded.setTemplate(template);
    padded
}

/// The space between a bookmarks bar item's icon and its title (on top of the button's own ~3 pt).
const BAR_ICON_GAP: f64 = 2.0;

/// A bookmarks bar button's height (its pill's ends are half of it) and the room it leaves at each end.
const BAR_BUTTON_HEIGHT: f64 = 24.0;
const BAR_BUTTON_PAD: f64 = 7.0;
/// What a button cell keeps after its title of its own (measured in the bar's pictures).
const BAR_TITLE_MARGIN: f64 = 3.0;

/// A button on the bookmarks bar: its action, and the pill that shows behind it under the pointer.
struct BarButton {
    button: Retained<NSButton>,
    _target: Retained<Target>,
    plate: Retained<PwView>,
}

/// Fetches the page's icon (its `<link rel=icon>`, else `/favicon.ico`) unless this run already has or asked for it.
/// Never in an engine host: its windows are never looked at.
fn fetch_favicon(page: &Rc<Page>) {
    if crate::app::headless() {
        return;
    }
    // Asked for now, so the page's next updates don't ask again before the answer.
    let Some(url) = page.url().filter(|u| crate::favicon::begin(u)) else {
        return;
    };
    // The answer says which document gave it: right after a navigation the old one can still answer, and its icon
    // must not be taken for the new site's.
    // The last icon link declared, as browsers take it and as the watcher of later changes does (`icon_watch.js`).
    page.eval(
        "JSON.stringify([location.href, ([...document.querySelectorAll('link[rel~=\"icon\" i]')].pop() || {}).href \
         || ''])",
        move |answer| {
            let answer = answer
                .ok()
                .and_then(|a| serde_json::from_str::<(String, String)>(&a).ok());
            match answer {
                Some((document, href))
                    if crate::favicon::key(&document) == crate::favicon::key(&url) =>
                {
                    crate::favicon::request(&url, Some(href.as_str()).filter(|h| !h.is_empty()));
                }
                // The old document answered, or nothing did: free the host for the next try.
                _ => crate::favicon::release(&url),
            }
        },
    );
}

/// Today's date the way the user's locale writes it with the weekday ("Wednesday 25 November"). The formatter is made
/// once: making one costs more than a new tab's whole update.
fn today() -> String {
    thread_local! {
        static FORMATTER: Retained<objc2_foundation::NSDateFormatter> = {
            let f = objc2_foundation::NSDateFormatter::new();
            // In the interface's language, as the greeting under it is (the Mac's own may be another).
            let language = objc2_foundation::NSLocale::localeWithLocaleIdentifier(&NSString::from_str(
                pw_i18n::LANGUAGE_CODE(),
            ));
            f.setLocale(Some(&language));
            f.setLocalizedDateFormatFromTemplate(&NSString::from_str("EEEEdMMMM"));
            f
        };
    }
    FORMATTER.with(|f| {
        f.stringFromDate(&objc2_foundation::NSDate::new())
            .to_string()
    })
}

fn greeting() -> &'static str {
    let hour = {
        let t = unsafe { libc_localtime_hour() };
        if t < 0 { 12 } else { t }
    };
    match hour {
        5..=11 => pw_i18n::NEWTAB_MORNING(),
        12..=17 => pw_i18n::NEWTAB_AFTERNOON(),
        _ => pw_i18n::NEWTAB_EVENING(),
    }
}

/// Current local hour via Foundation (avoids a libc/time dependency).
unsafe fn libc_localtime_hour() -> isize {
    let cal = objc2_foundation::NSCalendar::currentCalendar();
    let now = objc2_foundation::NSDate::now();
    cal.component_fromDate(objc2_foundation::NSCalendarUnit::Hour, &now)
}

fn make_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
    let frame = ui::rect(0.0, 0.0, 1280.0, 820.0);
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            frame,
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable
                | NSWindowStyleMask::Resizable
                | NSWindowStyleMask::FullSizeContentView,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    // Ownership lives in Rust.
    unsafe { window.setReleasedWhenClosed(false) };
    window.setMinSize(NSSize::new(560.0, 360.0));
    window.setTabbingMode(objc2_app_kit::NSWindowTabbingMode::Disallowed);
    window.setTitlebarAppearsTransparent(true);
    // Tab cycles through every focusable control (address bar, tab strip, toolbar buttons, the page).
    window.setAutorecalculatesKeyViewLoop(true);
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    // An empty compact toolbar makes the title bar as tall as the tab row, so the traffic lights center on it.
    let toolbar = NSToolbar::initWithIdentifier(
        NSToolbar::alloc(mtm),
        &NSString::from_str("purowser.window"),
    );
    window.setToolbar(Some(&toolbar));
    window.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);
    uncover_title_bar(&window);

    let effect = NSVisualEffectView::new(mtm);
    effect.setMaterial(NSVisualEffectMaterial::UnderWindowBackground);
    effect.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    effect.setState(NSVisualEffectState::FollowsWindowActiveState);
    window.setContentView(Some(&effect));
    window
}

/// The title bar as tall as the row the traffic lights are in, so they are centred in it: the tab row, or the title
/// band beside a column of tabs.
fn fit_title_bar(window: &NSWindow, side: Option<TabSide>) {
    window.setToolbarStyle(match side {
        None => NSWindowToolbarStyle::UnifiedCompact,
        Some(_) => NSWindowToolbarStyle::Unified,
    });
}

/// Hides the empty toolbar's own view, keeping the height it gives the title bar. Since macOS 26 that view is a sheet
/// of glass over the whole title bar: every press there hit it, so a tab's click never reached the tab and a drag on a
/// tab moved the window. Hidden, the tab row under it takes the presses, and its views say where the window may be
/// moved from (`mouseDownCanMoveWindow`). The traffic lights stay where the toolbar put them. Again after full screen,
/// which shows the toolbar anew.
pub fn uncover_title_bar(window: &NSWindow) {
    fn hide(v: &NSView) {
        if v.class().name().to_bytes() == b"NSToolbarView" {
            v.setHidden(true);
            return;
        }
        for sub in v.subviews().iter() {
            hide(&sub);
        }
    }
    if let Some(frame) = window.contentView().and_then(|c| unsafe { c.superview() }) {
        hide(&frame);
    }
}

/// Shows the toolbar's view again (test hooks: where the traffic lights are with it).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn show_title_bar_toolbar(window: &NSWindow) {
    fn show(v: &NSView) {
        if v.class().name().to_bytes() == b"NSToolbarView" {
            v.setHidden(false);
            return;
        }
        for sub in v.subviews().iter() {
            show(&sub);
        }
    }
    if let Some(frame) = window.contentView().and_then(|c| unsafe { c.superview() }) {
        show(&frame);
    }
}

/// The rounded content container, its border overlay, and the progress line.
fn build_content(
    mtm: MainThreadMarker,
) -> (
    Retained<PwView>,
    Retained<PwView>,
    Rc<Cell<f64>>,
    Retained<PwView>,
) {
    // Layer fills and borders, not drawing: these are content-sized, and a drawn view keeps a bitmap of its size.
    let content = PwView::new(mtm);
    ui::clip_corners(&content, metrics::CONTENT_RADIUS);
    content.on_layer(|_, l| {
        ui::style_layer(
            l,
            Some(&NSColor::textBackgroundColor()),
            None,
            metrics::CONTENT_RADIUS,
        )
    });

    let border = PwView::new(mtm);
    border.set_passthrough(true);
    border.on_layer(|v, l| {
        ui::style_layer(
            l,
            None,
            Some((&colors::border(), 1.0)),
            metrics::CONTENT_RADIUS,
        );
        // With tabs on top the page is the sheet's lower part: square at the top.
        ui::round_corners(v, side_of(crate::app::tab_layout().0).is_none());
    });

    let progress_value = Rc::new(Cell::new(0.0));
    let progress = PwView::new(mtm);
    progress.set_passthrough(true);
    let pv = progress_value.clone();
    progress.on_paint(move |v, _| {
        let p: f64 = pv.get();
        if p > 0.0 {
            let b = v.bounds();
            crate::theme::accent().setFill();
            objc2_app_kit::NSBezierPath::fillRect(ui::rect(
                0.0,
                0.0,
                b.size.width * p.min(1.0),
                b.size.height,
            ));
        }
    });

    let overlay = PwView::new(mtm);
    overlay.on_layer(|_, l| ui::style_layer(l, Some(&NSColor::textBackgroundColor()), None, 0.0));

    content.addSubview(&overlay);
    content.addSubview(&progress);
    content.addSubview(&border);
    let (o, p, b) = (overlay.clone(), progress.clone(), border.clone());
    content.on_layout(move |v| {
        let bounds = v.bounds();
        o.setFrame(bounds);
        o.resizeSubviewsWithOldSize(bounds.size);
        p.setFrame(ui::rect(0.0, 0.0, bounds.size.width, metrics::PROGRESS));
        b.setFrame(bounds);
        for sub in v.subviews().iter() {
            if sub.isKindOfClass(WKWebView::class()) {
                sub.setFrame(bounds);
            }
        }
    });
    (content, progress, progress_value, overlay)
}

struct DialogParts {
    view: Retained<PwView>,
    message: Retained<NSTextField>,
    input: Retained<NSTextField>,
    ok: Retained<NSButton>,
    cancel: Retained<NSButton>,
    /// A site's permission question: its symbol on a tile, a title and a note, around the message. The tile and
    /// the note are kept for their lifetime; the layout places them.
    _tile: Retained<PwView>,
    icon: Retained<objc2_app_kit::NSImageView>,
    title: Retained<NSTextField>,
    _note: Retained<NSTextField>,
    permission: Rc<Cell<bool>>,
    _targets: [Retained<Target>; 2],
}

/// The permission card's text column starts after the tile.
const CARD_TEXT_X: f64 = 16.0 + 40.0 + 12.0;

/// The question's height in the permission card, `width` wide (one line or two).
fn card_message_height(message: &NSTextField, width: f64) -> f64 {
    message
        .sizeThatFits(objc2_foundation::NSSize::new(
            width - CARD_TEXT_X - 16.0,
            200.0,
        ))
        .height
        .clamp(17.0, 52.0)
        .ceil()
}

/// The permission card's height, `width` wide: the title, the question and the note beside the tile, then the
/// buttons.
fn permission_card_height(message: &NSTextField, width: f64) -> f64 {
    let text = 16.0 + 19.0 + 3.0 + card_message_height(message, width) + 6.0 + 15.0;
    text.max(16.0 + 40.0) + 16.0 + 28.0 + 16.0
}

fn build_dialog(
    mtm: MainThreadMarker,
    on_ok: impl Fn() + 'static,
    on_cancel: impl Fn() + 'static,
) -> DialogParts {
    let view = PwView::new(mtm);
    view.on_layer(|_, l| {
        ui::style_layer(
            l,
            Some(&NSColor::windowBackgroundColor()),
            Some((&colors::border(), 1.0)),
            metrics::CONTENT_RADIUS,
        )
    });
    view.setHidden(true);
    objc2_app_kit::NSAccessibility::setAccessibilityElement(&**view as &NSView, true);
    objc2_app_kit::NSAccessibility::setAccessibilityRole(
        &**view as &NSView,
        Some(unsafe { objc2_app_kit::NSAccessibilityGroupRole }),
    );
    let message = ui::label(mtm, "", 13.0);
    message.setMaximumNumberOfLines(4);
    message.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByWordWrapping);
    let input = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
    let ok_t = Target::new(mtm, on_ok);
    let cancel_t = Target::new(mtm, on_cancel);
    let ok = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(pw_i18n::DIALOG_OK()),
            Some(&ok_t),
            Some(Target::selector()),
            mtm,
        )
    };
    ok.setKeyEquivalent(&NSString::from_str("\r"));
    let cancel = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(pw_i18n::DIALOG_CANCEL()),
            Some(&cancel_t),
            Some(Target::selector()),
            mtm,
        )
    };
    cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));
    let tile = PwView::new(mtm);
    tile.on_layer(|_, l| ui::style_layer(l, Some(&colors::fill_field()), None, 10.0));
    let icon = ui::passive_image_view(mtm, None);
    icon.setContentTintColor(Some(&NSColor::controlAccentColor()));
    icon.setSymbolConfiguration(Some(
        &objc2_app_kit::NSImageSymbolConfiguration::configurationWithPointSize_weight(
            20.0,
            unsafe { objc2_app_kit::NSFontWeightMedium },
        ),
    ));
    tile.addSubview(&icon);
    let title = ui::label(mtm, "", 14.0);
    title.setFont(Some(&NSFont::systemFontOfSize_weight(14.0, unsafe {
        objc2_app_kit::NSFontWeightSemibold
    })));
    let note = ui::label(mtm, pw_i18n::PERMISSION_NOTE(), 11.0);
    note.setTextColor(Some(&NSColor::secondaryLabelColor()));
    note.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByTruncatingTail);
    for v in [
        &*message as &NSView,
        &input,
        &ok,
        &cancel,
        &tile,
        &title,
        &note,
    ] {
        view.addSubview(v);
    }
    let permission = Rc::new(Cell::new(false));
    let (m, i, o, c) = (message.clone(), input.clone(), ok.clone(), cancel.clone());
    let (t, ic, ti, n, mode) = (
        tile.clone(),
        icon.clone(),
        title.clone(),
        note.clone(),
        permission.clone(),
    );
    view.on_layout(move |v| {
        let b = v.bounds();
        let pad = 16.0;
        let by = b.size.height - pad - 28.0;
        o.setFrame(ui::rect(b.size.width - pad - 90.0, by, 90.0, 28.0));
        c.setFrame(ui::rect(b.size.width - pad - 186.0, by, 90.0, 28.0));
        let card = mode.get();
        for x in [&*t as &NSView, &ti, &n] {
            x.setHidden(!card);
        }
        if card {
            // The tile on the left; the title, the question and the note beside it.
            t.setFrame(ui::rect(pad, pad, 40.0, 40.0));
            ic.setFrame(ui::rect(8.0, 8.0, 24.0, 24.0));
            let x = CARD_TEXT_X;
            let w = b.size.width - x - pad;
            let mh = card_message_height(&m, b.size.width);
            ti.setFrame(ui::rect(x, pad, w, 19.0));
            m.setFrame(ui::rect(x, pad + 22.0, w, mh));
            n.setFrame(ui::rect(x, pad + 22.0 + mh + 6.0, w, 15.0));
        } else {
            m.setFrame(ui::rect(pad, pad, b.size.width - 2.0 * pad, 64.0));
            i.setFrame(ui::rect(pad, pad + 70.0, b.size.width - 2.0 * pad, 24.0));
        }
    });
    DialogParts {
        view,
        message,
        input,
        ok,
        cancel,
        _tile: tile,
        icon,
        title,
        _note: note,
        permission,
        _targets: [ok_t, cancel_t],
    }
}

const AGENT_BAR_HEIGHT: f64 = 34.0;
/// The least room the agent bar keeps for its words before a button gives way.
const AGENT_BAR_LABEL_MIN: f64 = 240.0;
/// The space between the page area and the assistant's panel.
const ASSISTANT_GAP: f64 = 6.0;

/// What sleeping would lose on a page (asked with the media state, in Purowser's content world): 1 = form fields
/// the user changed from the page's own values (passwords aside: autofill fills them), 2 = a video or sound stopped
/// part-way.
const PAGE_STATE_JS: &str = "const changed = [...document.querySelectorAll('input, textarea, select')].some(e => { \
     if (e.tagName === 'SELECT') return [...e.options].some(o => o.selected !== o.defaultSelected); \
     if (e.type === 'checkbox' || e.type === 'radio') return e.checked !== e.defaultChecked; \
     if (['hidden', 'submit', 'button', 'reset', 'image', 'password'].includes(e.type)) return false; \
     return e.value !== e.defaultValue; }); \
     const stopped = [...document.querySelectorAll('video, audio')].some(m => m.currentTime > 0 && !m.ended); \
     return (changed ? 1 : 0) | (stopped ? 2 : 0);";

/// The memory saver's bar (`memory`): its offer, or what it did.
struct MemoryBar {
    view: Retained<PwView>,
    label: Retained<NSTextField>,
    sleep: Retained<NSButton>,
    always: Retained<NSButton>,
    /// Not Now; OK on a notice.
    later: Retained<NSButton>,
    _targets: [Retained<Target>; 3],
}

fn build_memory_bar(mtm: MainThreadMarker) -> MemoryBar {
    use crate::memory::Answer;
    let view = PwView::new(mtm);
    view.on_paint(|v, _| paint_bar(v));
    view.setHidden(true);
    let label = ui::label(mtm, "", 13.0);
    let make = |title: &str, answer: Answer| {
        let target = Target::new(mtm, move || crate::memory::answer(answer));
        let b = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(title),
                Some(&target),
                Some(Target::selector()),
                mtm,
            )
        };
        b.setControlSize(objc2_app_kit::NSControlSize::Small);
        view.addSubview(&b);
        (b, target)
    };
    let (sleep, t1) = make(pw_i18n::MEMORY_OFFER_SLEEP(), Answer::Sleep);
    let (always, t2) = make(pw_i18n::MEMORY_OFFER_ALWAYS(), Answer::Always);
    let (later, t3) = make(pw_i18n::MEMORY_OFFER_LATER(), Answer::Later);
    view.addSubview(&label);
    let (l, buttons) = (
        label.clone(),
        [sleep.clone(), always.clone(), later.clone()],
    );
    view.on_layout(move |v| {
        let b = v.bounds();
        let y = (b.size.height - 24.0) / 2.0;
        let mut right = b.size.width - 10.0;
        for btn in buttons.iter().rev().filter(|b| !b.isHidden()) {
            let bw = btn.fittingSize().width.max(70.0);
            right -= bw;
            btn.setFrame(ui::rect(right, y, bw, 24.0));
            right -= 8.0;
        }
        l.setFrame(ui::rect(
            14.0,
            (b.size.height - 17.0) / 2.0,
            (right - 20.0).max(0.0),
            17.0,
        ));
    });
    MemoryBar {
        view,
        label,
        sleep,
        always,
        later,
        _targets: [t1, t2, t3],
    }
}

/// How long a page may take to answer a ping before it counts as not responding.
const HANG_SECS: f64 = 5.0;
/// Growth in one second (the guard's tick) that has a tab of the user's asked whether it still answers.
const EARLY_GROWTH: u64 = 50 << 20;
/// How long such a tab may go on not answering, growing, past a quarter of its limit, before it is stopped.
const EARLY_STUCK_SECS: f64 = 3.0;

thread_local! {
    static NEXT_PING: Cell<u64> = const { Cell::new(0) };
}

struct HangBar {
    view: Retained<PwView>,
    label: Retained<NSTextField>,
    wait: Retained<NSButton>,
    restart: Retained<NSButton>,
    _targets: [Retained<Target>; 2],
}

/// "This page isn't responding": the memory saver's look, with Wait and Restart Page.
/// A bar over the top of the page (memory, a page not answering, a password): opaque, in the frame's own color
/// with the fields' shade over it and a line under it. Opaque, so its text and buttons read over any page: with
/// only the shade, a light page showed through a dark theme's bar and its light text was lost.
fn paint_bar(v: &objc2_app_kit::NSView) {
    let b = v.bounds();
    crate::theme::frame_color(ui::is_dark(v)).setFill();
    objc2_app_kit::NSBezierPath::fillRect(b);
    colors::fill_field().setFill();
    objc2_app_kit::NSBezierPath::fillRect(b);
    colors::border().setFill();
    objc2_app_kit::NSBezierPath::fillRect(ui::rect(0.0, b.size.height - 1.0, b.size.width, 1.0));
}

fn build_hang_bar(mtm: MainThreadMarker, on_answer: impl Fn(bool) + 'static) -> HangBar {
    let view = PwView::new(mtm);
    view.on_paint(|v, _| paint_bar(v));
    view.setHidden(true);
    let label = ui::label(mtm, "", 13.0);
    let on_answer = Rc::new(on_answer);
    let make = |title: &str, restart: bool| {
        let f = on_answer.clone();
        let target = Target::new(mtm, move || f(restart));
        let b = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(title),
                Some(&target),
                Some(Target::selector()),
                mtm,
            )
        };
        b.setControlSize(objc2_app_kit::NSControlSize::Small);
        view.addSubview(&b);
        (b, target)
    };
    let (wait, t1) = make(pw_i18n::PAGE_HANG_WAIT(), false);
    let (restart, t2) = make(pw_i18n::PAGE_HANG_RESTART(), true);
    view.addSubview(&label);
    let (l, buttons) = (label.clone(), [wait.clone(), restart.clone()]);
    view.on_layout(move |v| {
        let b = v.bounds();
        let y = (b.size.height - 24.0) / 2.0;
        let mut right = b.size.width - 10.0;
        for btn in buttons.iter().rev() {
            let bw = btn.fittingSize().width.max(70.0);
            right -= bw;
            btn.setFrame(ui::rect(right, y, bw, 24.0));
            right -= 8.0;
        }
        l.setFrame(ui::rect(
            14.0,
            (b.size.height - 17.0) / 2.0,
            (right - 20.0).max(0.0),
            17.0,
        ));
    });
    HangBar {
        view,
        label,
        wait,
        restart,
        _targets: [t1, t2],
    }
}

/// A password the user just signed in with, offered for saving. The value waits here until the answer.
#[derive(Clone)]
struct PasswordOffer {
    tab: TabId,
    site: String,
    username: String,
    password: String,
    /// The username is saved with another password: Update instead of Save.
    update: bool,
    /// Saving it failed: the bar says why and offers to try again.
    failed: Option<crate::passwords::Failure>,
}

/// The fill menu's offer: the (site, username) pairs saved for the tab's site.
/// How long a sign-in's first step's username waits for its password step.
const SIGN_IN_STEP: std::time::Duration = std::time::Duration::from_secs(600);

#[derive(Clone)]
struct FillOffer {
    tab: TabId,
    /// The page's site.
    site: String,
    users: Vec<(String, String)>,
    /// A field for a new password: the menu offers a strong one.
    suggest: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasswordAnswer {
    Save,
    Never,
    Later,
}

struct PasswordBar {
    view: Retained<PwView>,
    label: Retained<NSTextField>,
    save: Retained<NSButton>,
    never: Retained<NSButton>,
    /// Not Now, or OK on a notice.
    later: Retained<NSButton>,
    _targets: [Retained<Target>; 3],
}

/// The save offer's bar: the memory saver's look, with Save (or Update), Never for This Site and Not Now.
fn build_password_bar(
    mtm: MainThreadMarker,
    on_answer: impl Fn(PasswordAnswer) + 'static,
) -> PasswordBar {
    let view = PwView::new(mtm);
    view.on_paint(|v, _| paint_bar(v));
    view.setHidden(true);
    let label = ui::label(mtm, "", 13.0);
    let on_answer = Rc::new(on_answer);
    let make = |title: &str, answer: PasswordAnswer| {
        let f = on_answer.clone();
        let target = Target::new(mtm, move || f(answer));
        let b = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(title),
                Some(&target),
                Some(Target::selector()),
                mtm,
            )
        };
        b.setControlSize(objc2_app_kit::NSControlSize::Small);
        view.addSubview(&b);
        (b, target)
    };
    let (save, t1) = make(pw_i18n::PASSWORDS_SAVE(), PasswordAnswer::Save);
    let (never, t2) = make(pw_i18n::PASSWORDS_NEVER(), PasswordAnswer::Never);
    let (later, t3) = make(pw_i18n::PASSWORDS_LATER(), PasswordAnswer::Later);
    view.addSubview(&label);
    let (l, buttons) = (label.clone(), [save.clone(), never.clone(), later.clone()]);
    view.on_layout(move |v| {
        let b = v.bounds();
        let y = (b.size.height - 24.0) / 2.0;
        let mut right = b.size.width - 10.0;
        for btn in buttons.iter().rev().filter(|b| !b.isHidden()) {
            let bw = btn.fittingSize().width.max(70.0);
            right -= bw;
            btn.setFrame(ui::rect(right, y, bw, 24.0));
            right -= 8.0;
        }
        l.setFrame(ui::rect(
            14.0,
            (b.size.height - 17.0) / 2.0,
            (right - 20.0).max(0.0),
            17.0,
        ));
    });
    PasswordBar {
        view,
        label,
        save,
        never,
        later,
        _targets: [t1, t2, t3],
    }
}

/// The fill menu at a pressed sign-in field: the saved usernames, then Passwords…. `at` is the field's bottom left in
/// the page's viewport (CSS pixels).
fn show_fill_menu(me: &Weak<RefCell<BrowserWindow>>, tab: TabId, at: (f64, f64)) {
    let Some(window) = me.upgrade() else { return };
    let (mtm, offer, page) = {
        let Ok(w) = window.try_borrow() else { return };
        let Some(offer) = w.fill_offer.clone().filter(|o| o.tab == tab) else {
            return;
        };
        let Some(page) = w.page_of(tab) else { return };
        (w.mtm, offer, page)
    };
    let menu = fill_menu(mtm, me, &offer);
    let wv: &NSView = page.webview();
    let h = wv.bounds().size.height;
    let point = if wv.isFlipped() {
        objc2_foundation::NSPoint::new(at.0, at.1 + 4.0)
    } else {
        objc2_foundation::NSPoint::new(at.0, h - at.1 - 4.0)
    };
    menu.popUpMenuPositioningItem_atLocation_inView(None, point, Some(wv));
}

/// The list a sign-in field offers: a strong password for a new one (with where it will be saved), each saved
/// account as two lines (its username; its site and the password as dots) with the site's icon (a person where none
/// is known), then the Passwords page.
fn fill_menu(
    mtm: MainThreadMarker,
    me: &Weak<RefCell<BrowserWindow>>,
    offer: &FillOffer,
) -> Retained<objc2_app_kit::NSMenu> {
    let tab = offer.tab;
    let menu = objc2_app_kit::NSMenu::new(mtm);
    // No column for a check mark: the icons line up with the menu's edge.
    menu.setShowsStateColumn(false);
    if offer.suggest {
        let weak = me.clone();
        let item = ui::menu_item(mtm, pw_i18n::PASSWORDS_SUGGEST(), move || {
            let weak = weak.clone();
            defer(move || {
                with(&weak, move |w| {
                    w.fill_strong_password(tab);
                })
            });
        });
        two_lines(
            &item,
            pw_i18n::PASSWORDS_SUGGEST(),
            &pw_i18n::fill(pw_i18n::PASSWORDS_SUGGEST_SAVED(), &[("site", &offer.site)]),
        );
        item.setImage(
            menu_icon(ui::symbol("key.fill", pw_i18n::PASSWORDS_SUGGEST()), true).as_deref(),
        );
        menu.addItem(&item);
        if !offer.users.is_empty() {
            menu.addItem(&objc2_app_kit::NSMenuItem::separatorItem(mtm));
        }
    }
    for (site, user) in &offer.users {
        let weak = me.clone();
        let (fill_site, fill_user) = (site.clone(), user.clone());
        let first = if user.is_empty() {
            pw_i18n::PASSWORDS_NO_USERNAME().to_string()
        } else {
            user.clone()
        };
        let item = ui::menu_item(mtm, &first, move || {
            let (weak, site, user) = (weak.clone(), fill_site.clone(), fill_user.clone());
            defer(move || {
                with(&weak, move |w| {
                    w.fill_saved(tab, &site, &user);
                })
            });
        });
        two_lines(&item, &first, &format!("{site}   ••••••••"));
        let icon = crate::favicon::key(&format!("https://{site}/"))
            .and_then(|k| crate::favicon::get(&k))
            .map(|i| (i, false))
            .or_else(|| ui::symbol("person.crop.circle", "").map(|i| (i, true)));
        if let Some((icon, template)) = icon {
            item.setImage(menu_icon(Some(icon), template).as_deref());
        }
        menu.addItem(&item);
    }
    menu.addItem(&objc2_app_kit::NSMenuItem::separatorItem(mtm));
    let item = ui::menu_item(mtm, pw_i18n::MENU_APP_PASSWORDS(), move || {
        defer(move || crate::app::show_internal_page(mtm, "purowser://passwords"));
    });
    item.setImage(menu_icon(ui::symbol("key", pw_i18n::MENU_APP_PASSWORDS()), true).as_deref());
    menu.addItem(&item);
    menu
}

/// A menu row's icon at the size its rows have: a copy (a site's icon is shared with the tabs that show it).
fn menu_icon(
    image: Option<Retained<objc2_app_kit::NSImage>>,
    template: bool,
) -> Option<Retained<objc2_app_kit::NSImage>> {
    let image = image?;
    let copy: Retained<objc2_app_kit::NSImage> = unsafe { msg_send![&*image, copy] };
    copy.setSize(objc2_foundation::NSSize::new(18.0, 18.0));
    copy.setTemplate(template);
    Some(copy)
}

/// Makes a menu row two lines: the first as a menu's, the second smaller and secondary under it. The system's own
/// subtitle where it has one (macOS 14.4 and later), which follows the row's highlight; else a title of two lines,
/// whose second line keeps its grey on the highlight.
fn two_lines(item: &objc2_app_kit::NSMenuItem, first: &str, second: &str) {
    if has_subtitles(item) {
        item.setTitle(&NSString::from_str(first));
        item.setSubtitle(Some(&NSString::from_str(second)));
    } else {
        item.setAttributedTitle(Some(&two_line_title(first, second)));
    }
}

/// Whether this macOS's menu rows take a subtitle (`setSubtitle:`, macOS 14.4).
fn has_subtitles(item: &objc2_app_kit::NSMenuItem) -> bool {
    unsafe { msg_send![item, respondsToSelector: objc2::sel!(setSubtitle:)] }
}

/// A menu row's title of two lines (`two_lines` where there are no subtitles).
fn two_line_title(first: &str, second: &str) -> Retained<objc2_foundation::NSAttributedString> {
    use objc2::AnyThread;
    use objc2_foundation::{NSMutableAttributedString, NSRange};
    let text = NSString::from_str(&format!("{first}\n{second}"));
    let s = NSMutableAttributedString::initWithString(NSMutableAttributedString::alloc(), &text);
    let first16 = first.encode_utf16().count();
    let all = NSRange::new(0, text.length());
    let below = NSRange::new(first16 + 1, text.length() - first16 - 1);
    unsafe {
        s.addAttribute_value_range(
            objc2_app_kit::NSFontAttributeName,
            &objc2_app_kit::NSFont::menuFontOfSize(0.0),
            all,
        );
        s.addAttribute_value_range(
            objc2_app_kit::NSFontAttributeName,
            &objc2_app_kit::NSFont::systemFontOfSize(11.0),
            below,
        );
        s.addAttribute_value_range(
            objc2_app_kit::NSForegroundColorAttributeName,
            &NSColor::secondaryLabelColor(),
            below,
        );
    }
    Retained::into_super(s)
}

struct AgentBar {
    view: Retained<PwView>,
    /// The orange stripe on the leading edge while the bar shows a request.
    stripe: Retained<PwView>,
    label: Retained<NSTextField>,
    button: Retained<NSButton>,
    /// Only for requests (Deny).
    secondary: Retained<NSButton>,
    /// Only for an agent's send (D-50): "Always for this site".
    always: Retained<NSButton>,
    /// Only for an agent's send whose fields are cut in the bar: "Show all".
    more: Retained<NSButton>,
    /// Only for secret requests: what the user types for the agent's page.
    secret: Retained<objc2_app_kit::NSSecureTextField>,
    /// The page as the agent is given it (the Agent Inspector); not while the bar asks something.
    eye: Retained<NSButton>,
    _targets: [Retained<Target>; 5],
}

struct SecretRequest {
    id: u64,
    agent: String,
    field: String,
    site: String,
    /// What the bar says, in place of the agent's request (the assistant asking for a provider's key).
    text: Option<String>,
    reply: std::sync::mpsc::Sender<Option<String>>,
}

struct ForkRequest {
    id: u64,
    agent: String,
    kind: RequestKind,
    reply: std::sync::mpsc::Sender<Option<TabId>>,
}

/// An agent asks the user to do something in its tab (`page.ask_help`).
struct HelpRequest {
    id: u64,
    agent: String,
    tab: TabId,
    reason: String,
    /// The call waiting for the answer; none after it timed out (the request stays a while for the next call).
    reply: Option<std::sync::mpsc::Sender<HelpAnswer>>,
    /// Answered while no call waited: kept for the agent's next call, which gets it at once.
    answer: Option<HelpAnswer>,
    /// Bumped when a call attaches or leaves: a late timer for an earlier state does nothing.
    generation: u64,
}

/// The user's answer to a help request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HelpAnswer {
    /// They took the tab over and gave it back.
    Done,
    Declined,
}

/// How long a help request whose call timed out waits for the agent to call again.
const HELP_GRACE_SECS: f64 = 120.0;

/// The longest text of a send the bar shows: past it, the text is cut and says so.
const SEND_SHOWN: usize = 240;

/// A held send in the bar's words (D-50): who, where, the button, and what the form holds, its line breaks and
/// direction marks drawn as visible marks first (the bar then makes it one line), cut where it would get too long,
/// saying so. A send that isn't in a form says that what goes can't be shown.
/// Whether the bar cuts what a send's fields hold (`send_words`): then "Show all" shows the rest.
fn send_cut(fields: &[String]) -> bool {
    let shown: usize = fields
        .iter()
        .map(|f| ui::visible_marks(f).chars().count())
        .sum::<usize>()
        + 2 * fields.len().saturating_sub(1);
    shown > SEND_SHOWN
}

/// All of what a send's fields hold, one field to a line, its marks visible (`ui::visible_marks`): what "Show all"
/// shows. Nothing in it can draw a line of its own or turn the text around.
fn send_all(fields: &[String]) -> String {
    fields
        .iter()
        .map(|f| ui::visible_marks(f))
        .collect::<Vec<_>>()
        .join("\n")
}

fn send_words(
    agent: &str,
    site: &str,
    button: &str,
    fields: &[String],
    files: bool,
    how: SendHow,
) -> String {
    if how == SendHow::Reload {
        return pw_i18n::fill(
            pw_i18n::AGENT_REQUEST_SEND_RELOAD(),
            &[("agent", agent), ("site", site)],
        );
    }
    if fields.is_empty() {
        return pw_i18n::fill(
            match how {
                SendHow::Request => pw_i18n::AGENT_REQUEST_SEND_REQUEST_UNSEEN(),
                SendHow::Answer => pw_i18n::AGENT_REQUEST_SEND_ANSWER_UNSEEN(),
                _ => pw_i18n::AGENT_REQUEST_SEND_UNSEEN(),
            },
            &[("agent", agent), ("site", site), ("button", button)],
        );
    }
    let mut what = fields
        .iter()
        .map(|f| ui::visible_marks(f))
        .collect::<Vec<_>>()
        .join("; ");
    if what.chars().count() > SEND_SHOWN {
        what =
            what.chars().take(SEND_SHOWN).collect::<String>() + pw_i18n::AGENT_REQUEST_SEND_CUT();
    }
    pw_i18n::fill(
        match how {
            _ if files => pw_i18n::AGENT_REQUEST_SEND_FILES(),
            SendHow::Request => pw_i18n::AGENT_REQUEST_SEND_REQUEST(),
            SendHow::Answer => pw_i18n::AGENT_REQUEST_SEND_ANSWER(),
            _ => pw_i18n::AGENT_REQUEST_SEND(),
        },
        &[
            ("agent", agent),
            ("site", site),
            ("button", button),
            ("fields", &what),
        ],
    )
}

/// What an agent would do on a site whose policy asks first, in the user's words (D-49).
fn act_words(method: &str) -> &'static str {
    match method {
        "act.click" | "act.dblclick" => pw_i18n::AGENT_REQUEST_ACT_CLICK(),
        "act.type" | "act.fill" | "act.fill_form" | "act.paste" | "act.fill_secret" => {
            pw_i18n::AGENT_REQUEST_ACT_TYPE()
        }
        "act.select" | "act.check" => pw_i18n::AGENT_REQUEST_ACT_PICK(),
        "act.press" => pw_i18n::AGENT_REQUEST_ACT_PRESS(),
        "act.upload" => pw_i18n::AGENT_REQUEST_ACT_UPLOAD(),
        "act.fill_credential" => pw_i18n::AGENT_REQUEST_ACT_SIGN_IN(),
        "net.send" | "net.fetch" | "net.replay" => pw_i18n::AGENT_REQUEST_ACT_SEND(),
        _ => pw_i18n::AGENT_REQUEST_ACT_OTHER(),
    }
}

impl RequestKind {
    /// The user's setting that answers it (D-42); `None`: the site's own policy asked (D-49), so the question is put.
    pub fn approval(&self) -> Option<pw_core::approvals::Approval> {
        use pw_core::approvals::Approval;
        Some(match self {
            RequestKind::Copy => Approval::TabCopy,
            RequestKind::Access(_) => Approval::TabAccess,
            RequestKind::Decrypt => Approval::Decrypt,
            RequestKind::Contents => Approval::NetworkContents,
            RequestKind::SignIn(_) => Approval::SignIn,
            RequestKind::SaveSignIn(_) | RequestKind::RemoveSignIn(_) => Approval::OwnSignIns,
            RequestKind::SaveSharedSignIn(_) | RequestKind::RemoveSharedSignIn(_) => {
                Approval::SharedSignIns
            }
            RequestKind::ExportData => Approval::ExportData,
            RequestKind::ImportData => Approval::ImportData,
            RequestKind::Act { .. }
            | RequestKind::Send {
                site_asks: true, ..
            } => return None,
            RequestKind::Send { .. } => Approval::Sends,
        })
    }
}

/// What an agent asks the user for.
#[derive(Clone, PartialEq)]
pub enum RequestKind {
    /// A copy of the shown tab (`page.fork_request`).
    Copy,
    /// Access to the shown tab itself, for this long (`page.access_request`).
    Access(std::time::Duration),
    /// HTTPS decryption for the whole browser (`net.config` with `decrypt`).
    Decrypt,
    /// Reading the network contents of the agent's own tabs (`net.config` with `contents`).
    Contents,
    /// Signing in to a site with the user's saved sign-in (`act.fill_credential`, D-41).
    SignIn(String),
    /// Saving or replacing a sign-in for a site in the agent's own vault (`credential.add`).
    SaveSignIn(String),
    /// Saving or replacing one in the agents' shared vault (`credential.add` with `shared`).
    SaveSharedSignIn(String),
    /// Removing a sign-in from the agent's own vault (`credential.remove`).
    RemoveSignIn(String),
    /// Removing one from the agents' shared vault (`credential.remove` with `shared`).
    RemoveSharedSignIn(String),
    /// The browser's site data (all cookies included) handed out as a blob (`session.export`).
    ExportData,
    /// Site data written into the browser from a blob (`session.import`).
    ImportData,
    /// An action on a site whose policy asks first (D-49): the site, and what the agent would do (a method).
    Act { site: String, method: String },
    /// A held send the agent confirmed, before it goes (D-50): the site, the button, what the form holds (one line
    /// per field, `“Name”: value`; empty when it isn't in a form), and whether the site's own policy asks (then it is
    /// put whatever the `sends` setting says).
    Send {
        site: String,
        button: String,
        files: bool,
        fields: Vec<String>,
        site_asks: bool,
        how: SendHow,
    },
}

/// What a send the user is asked about is, for the words it is asked in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SendHow {
    /// A press on a button (`button`), with what its form holds.
    Press,
    /// A request the agent sends itself (`button`: its method and address), with its body.
    Request,
    /// The page loaded again, which sends its form again.
    Reload,
    /// A yes to the page's own question (the question is the one field).
    Answer,
}

#[derive(Clone)]
struct Grant {
    agent: String,
    until: Instant,
}

fn build_agent_bar(
    mtm: MainThreadMarker,
    on_button: impl Fn() + 'static,
    on_secondary: impl Fn() + 'static,
    on_always: impl Fn() + 'static,
    on_more: impl Fn() + 'static,
    on_eye: impl Fn() + 'static,
) -> AgentBar {
    let view = PwView::new(mtm);
    view.on_paint(|v, _| {
        let b = v.bounds();
        colors::agent_fill().setFill();
        objc2_app_kit::NSBezierPath::fillRect(b);
        colors::border().setFill();
        objc2_app_kit::NSBezierPath::fillRect(ui::rect(
            0.0,
            b.size.height - 1.0,
            b.size.width,
            1.0,
        ));
    });
    view.setHidden(true);
    let label = ui::label(mtm, "", 13.0);
    label.setTextColor(Some(&colors::agent()));
    let make = |action: Retained<Target>| {
        let b = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(""),
                Some(&action),
                Some(Target::selector()),
                mtm,
            )
        };
        b.setControlSize(objc2_app_kit::NSControlSize::Small);
        (b, action)
    };
    let (button, target) = make(Target::new(mtm, on_button));
    let (secondary, secondary_target) = make(Target::new(mtm, on_secondary));
    secondary.setHidden(true);
    let (always, always_target) = make(Target::new(mtm, on_always));
    always.setHidden(true);
    let (more, more_target) = make(Target::new(mtm, on_more));
    more.setHidden(true);
    let secret = objc2_app_kit::NSSecureTextField::new(mtm);
    secret.setHidden(true);
    // Enter in the field is the main button (Fill).
    unsafe {
        secret.setTarget(Some(&target));
        secret.setAction(Some(Target::selector()));
    }
    let stripe = PwView::new(mtm);
    stripe.on_layer(|_, l| ui::style_layer(l, Some(&colors::attention()), None, 0.0));
    stripe.setHidden(true);
    view.addSubview(&stripe);
    view.addSubview(&label);
    view.addSubview(&button);
    view.addSubview(&secondary);
    view.addSubview(&always);
    view.addSubview(&more);
    view.addSubview(&secret);
    let (eye, eye_target) = ui::icon_button(mtm, "eye", pw_i18n::INSPECTOR_EYE(), on_eye);
    eye.setHidden(true);
    view.addSubview(&eye);
    let (l, btn, sec, sf, st) = (
        label.clone(),
        button.clone(),
        secondary.clone(),
        secret.clone(),
        stripe.clone(),
    );
    let (alw, mor, ey) = (always.clone(), more.clone(), eye.clone());
    view.on_layout(move |v| {
        st.setFrame(ui::rect(0.0, 0.0, 3.0, v.bounds().size.height));
        let b = v.bounds();
        let y = (b.size.height - 24.0) / 2.0;
        let bw = btn.fittingSize().width.max(90.0);
        let mut right = b.size.width - 10.0 - bw;
        btn.setFrame(ui::rect(right, y, bw, 24.0));
        if !sec.isHidden() {
            let sw = sec.fittingSize().width.max(70.0);
            right -= sw + 8.0;
            sec.setFrame(ui::rect(right, y, sw, 24.0));
        }
        if !ey.isHidden() {
            right -= 28.0 + 6.0;
            ey.setFrame(ui::rect(right, y, 28.0, 24.0));
        }
        // "Show all", then "Always for this site" (tag 1: the bar wants it) only while the question keeps room to
        // be read: in a narrow window "Always" gives way first (Send, Deny and Show all stay).
        if !mor.isHidden() {
            let w = mor.fittingSize().width.max(70.0);
            right -= w + 8.0;
            mor.setFrame(ui::rect(right, y, w, 24.0));
        }
        if alw.tag() == 1 {
            let w = alw.fittingSize().width.max(70.0);
            let room = right - w - 8.0 - 24.0;
            alw.setHidden(room < AGENT_BAR_LABEL_MIN);
            if !alw.isHidden() {
                right -= w + 8.0;
                alw.setFrame(ui::rect(right, y, w, 24.0));
            }
        }
        if !sf.isHidden() {
            right -= 220.0 + 8.0;
            sf.setFrame(ui::rect(right, y, 220.0, 24.0));
        }
        l.setFrame(ui::rect(
            14.0,
            (b.size.height - 17.0) / 2.0,
            (right - 24.0).max(0.0),
            17.0,
        ));
    });
    AgentBar {
        view,
        stripe,
        label,
        button,
        secondary,
        always,
        more,
        secret,
        eye,
        _targets: [
            target,
            secondary_target,
            always_target,
            more_target,
            eye_target,
        ],
    }
}

/// Centered title / message / button used by the new tab page and the error and crash screens.
struct OverlayParts {
    view: Retained<PwView>,
    title: Retained<NSTextField>,
    message: Retained<NSTextField>,
    button: Retained<NSButton>,
    target: Retained<Target>,
    art: Retained<PwView>,
}

fn build_overlay(
    mtm: MainThreadMarker,
    overlay: &Retained<PwView>,
    action: impl Fn() + 'static,
) -> OverlayParts {
    let title = ui::label(mtm, "", 28.0);
    title.setFont(Some(&NSFont::systemFontOfSize_weight(28.0, 0.3)));
    title.setAlignment(NSTextAlignment::Center);
    let message = ui::label(mtm, "", 13.0);
    message.setAlignment(NSTextAlignment::Center);
    message.setTextColor(Some(&NSColor::secondaryLabelColor()));
    message.setMaximumNumberOfLines(3);
    message.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByWordWrapping);
    let target = Target::new(mtm, action);
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(""),
            Some(&target),
            Some(Target::selector()),
            mtm,
        )
    };
    // A private window's mark, above the title of its new tab.
    let art = crate::private_mark::view(mtm, PRIVATE_MARK);
    art.setHidden(true);
    overlay.addSubview(&art);
    overlay.addSubview(&title);
    overlay.addSubview(&message);
    overlay.addSubview(&button);
    let (t, m, b, a) = (title.clone(), message.clone(), button.clone(), art.clone());
    overlay.on_layout(move |v| {
        let bounds = v.bounds();
        let cx = bounds.size.width / 2.0;
        let cy = bounds.size.height / 2.0 - 40.0;
        let w = (bounds.size.width - 80.0).min(560.0);
        a.setFrame(ui::rect(
            cx - PRIVATE_MARK / 2.0,
            cy - 20.0 - PRIVATE_MARK - 8.0,
            PRIVATE_MARK,
            PRIVATE_MARK,
        ));
        t.setFrame(ui::rect(cx - w / 2.0, cy - 20.0, w, 36.0));
        m.setFrame(ui::rect(cx - w / 2.0, cy + 26.0, w, 54.0));
        b.sizeToFit();
        let bw = b.frame().size.width.max(120.0);
        b.setFrame(ui::rect(cx - bw / 2.0, cy + 90.0, bw, 32.0));
    });
    OverlayParts {
        view: overlay.clone(),
        title,
        message,
        button,
        target,
        art,
    }
}

/// The private window's mark on its new tab (points).
const PRIVATE_MARK: f64 = 96.0;

pub struct ControllerIvars {
    id: usize,
    window: Weak<RefCell<BrowserWindow>>,
}

define_class!(
    /// Window delegate. Also receives menu actions through the responder chain (target nil) when the first
    /// responder doesn't handle them — e.g. ⌘R while the address field has focus.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWWindowController"]
    #[ivars = ControllerIvars]
    struct WindowController;

    unsafe impl NSObjectProtocol for WindowController {}

    unsafe impl NSWindowDelegate for WindowController {
        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _n: &NSNotification) {
            with(&self.ivars().window, |w| w.close_agent_stage());
            // On the next turn: a window closing because its last tab went is still borrowed here, and the list
            // finds windows by borrowing them (it stayed in the list, unseen, when looked for now).
            let id = self.ivars().id;
            defer(move || crate::app::forget_window(id));
        }

        // The empty toolbar is there only to make the title bar as tall as the tab row for the traffic lights. In full
        // screen there are none, and the toolbar draws an opaque band over the tab row: it goes while there.
        #[unsafe(method(windowWillEnterFullScreen:))]
        fn will_enter_full_screen(&self, n: &NSNotification) {
            if let Some(w) = n.object().and_then(|o| o.downcast::<NSWindow>().ok())
                && let Some(toolbar) = w.toolbar()
            {
                toolbar.setVisible(false);
            }
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn did_enter_full_screen(&self, _n: &NSNotification) {
            with(&self.ivars().window, |w| w.layout());
        }

        #[unsafe(method(windowWillMiniaturize:))]
        fn will_miniaturize(&self, _n: &NSNotification) {
            // Not yet minimized: the glass goes by hand (a minimized window takes its children along).
            with(&self.ivars().window, |w| w.hide_glass());
        }

        #[unsafe(method(windowDidResignKey:))]
        fn did_resign_key(&self, _n: &NSNotification) {
            with(&self.ivars().window, |w| w.inspector_lost_keys());
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn did_deminiaturize(&self, _n: &NSNotification) {
            with(&self.ivars().window, |w| w.miniaturize_changed());
        }

        #[unsafe(method(windowWillExitFullScreen:))]
        fn will_exit_full_screen(&self, n: &NSNotification) {
            if let Some(w) = n.object().and_then(|o| o.downcast::<NSWindow>().ok())
                && let Some(toolbar) = w.toolbar()
            {
                toolbar.setVisible(true);
            }
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn did_exit_full_screen(&self, n: &NSNotification) {
            if let Some(w) = n.object().and_then(|o| o.downcast::<NSWindow>().ok()) {
                uncover_title_bar(&w);
            }
            with(&self.ivars().window, |w| w.layout());
        }
    }

    impl WindowController {
        #[unsafe(method(toggleBookmark:))]
        fn toggle_bookmark(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.toggle_bookmark());
        }

        #[unsafe(method(toggleBookmarksBar:))]
        fn toggle_bookmarks_bar(&self, _s: Option<&AnyObject>) {
            // Not from a private window: it has no bar to show.
            if self.ivars().window.upgrade().is_some_and(|w| w.try_borrow().is_ok_and(|w| w.is_private())) {
                return;
            }
            crate::app::toggle_bookmarks_bar();
        }

        #[unsafe(method(newTab:))]
        fn new_tab(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| {
                w.open_tab(Owner::Human, None, true);
            });
        }

        #[unsafe(method(closeTab:))]
        fn close_tab(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.close_active_tab());
        }

        #[unsafe(method(reopenClosedTab:))]
        fn reopen_closed_tab(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.reopen_closed_tab());
        }

        #[unsafe(method(openLocation:))]
        fn open_location(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.focus_address());
        }

        #[unsafe(method(clearBrowsingData:))]
        fn clear_browsing_data(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| crate::clear_data::ask(w.mtm, w.ns_window()));
        }

        #[unsafe(method(savePage:))]
        fn save_page_action(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.save_page_dialog());
        }

        #[unsafe(method(openFile:))]
        fn open_file_action(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.open_file_dialog());
        }

        #[unsafe(method(viewSource:))]
        fn view_source_action(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.view_source());
        }

        #[unsafe(method(showWebInspector:))]
        fn show_web_inspector_action(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.show_web_inspector());
        }

        /// AppKit asks before it shows one of the entries this window answers, or presses it by its shortcut.
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &objc2_app_kit::NSMenuItem) -> bool {
            let window = self.ivars().window.upgrade();
            item.action() != Some(objc2::sel!(toggleAgentInspector:))
                || window.is_some_and(|w| w.try_borrow().is_ok_and(|w| w.can_toggle_inspector()))
        }

        #[unsafe(method(toggleAgentInspector:))]
        fn toggle_agent_inspector_action(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.toggle_inspector());
        }

        #[unsafe(method(closeAgentInspector:))]
        fn close_agent_inspector_action(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| {
                w.close_inspector();
            });
        }

        #[unsafe(method(printPage:))]
        fn print_page_action(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.print_page());
        }

        #[unsafe(method(exportPDF:))]
        fn export_pdf_action(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.export_pdf_dialog());
        }

        #[unsafe(method(findInPage:))]
        fn find_in_page(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.show_find());
        }

        #[unsafe(method(findNextInPage:))]
        fn find_next_in_page(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.find_step(false));
        }

        #[unsafe(method(findPreviousInPage:))]
        fn find_previous_in_page(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.find_step(true));
        }

        #[unsafe(method(useSelectionForFindInPage:))]
        fn use_selection_for_find_in_page(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.use_selection_for_find());
        }

        #[unsafe(method(selectNextTab:))]
        fn select_next_tab(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.select_relative(1));
        }

        #[unsafe(method(selectPreviousTab:))]
        fn select_previous_tab(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.select_relative(-1));
        }

        #[unsafe(method(reload:))]
        fn reload(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.reload());
        }

        #[unsafe(method(stopLoading:))]
        fn stop_loading(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.stop());
        }

        #[unsafe(method(goBack:))]
        fn go_back(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.go_back());
        }

        #[unsafe(method(goForward:))]
        fn go_forward(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.go_forward());
        }

        #[unsafe(method(zoomInPage:))]
        fn zoom_in(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.zoom(Some(1.1)));
        }

        #[unsafe(method(zoomOutPage:))]
        fn zoom_out(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.zoom(Some(1.0 / 1.1)));
        }

        #[unsafe(method(resetPageZoom:))]
        fn reset_zoom(&self, _s: Option<&AnyObject>) {
            with(&self.ivars().window, |w| w.zoom(None));
        }
    }
);

impl WindowController {
    fn new(
        mtm: MainThreadMarker,
        id: usize,
        window: Weak<RefCell<BrowserWindow>>,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ControllerIvars { id, window });
        unsafe { msg_send![super(this), init] }
    }
}

/// ⌘1..⌘9 for the key window (called from the application's event filter).
pub fn select_tab_number(window: &Shared, n: usize) {
    let weak = Rc::downgrade(window);
    with(&weak, move |w| w.select_number(n));
}

/// ⌃Tab / ⌃⇧Tab for the key window (called from the application's event filter).
pub fn select_tab_relative(window: &Shared, offset: isize) {
    let weak = Rc::downgrade(window);
    with(&weak, move |w| w.select_relative(offset));
}

thread_local! {
    /// Web views that may hold the keyboard on a stage: their first load has finished (anywhere: a tab of the user's
    /// lent to an agent was loaded in their window), or an agent's press or key reached them first.
    static AGENT_FOCUSED: std::cell::RefCell<Vec<objc2::rc::Weak<WKWebView>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether a page may hold the keyboard on a stage (`AGENT_FOCUSED`).
pub fn agent_focused(wv: &WKWebView) -> bool {
    AGENT_FOCUSED.with(|f| {
        f.borrow()
            .iter()
            .any(|w| w.load().is_some_and(|v| std::ptr::eq(&*v, wv)))
    })
}

/// An agent's page whose document is ready (parsed, or loaded) takes the keyboard a moment later, as one opened by an
/// address typed into Safari does: there the window's `focus` came 0.1 to 1.1 s after the page started, never right
/// at its first script. Main thread; out of WebKit's callbacks.
pub fn agent_focus_when_ready(wv: &WKWebView) {
    // Noted at once (a tab of the user's lent to an agent right after its load has the keyboard on its stage at once);
    // only the keyboard itself comes a moment later, unless the page was given another address meanwhile.
    note_focusable(wv);
    let view = wv.retain();
    let blurred = blurs_of(wv);
    let wait = crate::pointer::between((Duration::from_millis(120), Duration::from_millis(400)));
    after(wait.as_secs_f64(), move || {
        if blurs_of(&view) == blurred {
            agent_focus(&view);
        }
    });
}

thread_local! {
    /// How often each agent's page was given an address (`agent_blur`): a keyboard on its way for the document
    /// before (`agent_focus_when_ready`) doesn't come to the next one.
    static BLURS: std::cell::RefCell<Vec<(objc2::rc::Weak<WKWebView>, u64)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn blurs_of(wv: &WKWebView) -> u64 {
    BLURS.with(|b| {
        b.borrow()
            .iter()
            .find(|(w, _)| w.load().is_some_and(|v| std::ptr::eq(&*v, wv)))
            .map_or(0, |(_, n)| *n)
    })
}

/// An agent's page about to go to an address it was given loses the keyboard, as a page does while an address is
/// typed into Safari's field: the new document starts without it (`agent_focus_when_ready`). Only on its stage.
pub fn agent_blur(wv: &WKWebView) {
    BLURS.with(|b| {
        let mut b = b.borrow_mut();
        b.retain(|(w, _)| w.load().is_some());
        match b
            .iter_mut()
            .find(|(w, _)| w.load().is_some_and(|v| std::ptr::eq(&*v, wv)))
        {
            Some((_, n)) => *n += 1,
            None => b.push((objc2::rc::Weak::from(wv), 1)),
        }
    });
    if let Some(window) = wv.window()
        && crate::app::is_agent_stage(window.windowNumber())
    {
        window.makeFirstResponder(None);
    }
}

/// Notes that a page may hold the keyboard on a stage (it takes it there at once), changing no window.
pub fn note_focusable(wv: &WKWebView) {
    if !agent_focused(wv) {
        AGENT_FOCUSED.with(|f| {
            let mut f = f.borrow_mut();
            f.retain(|w| w.load().is_some());
            f.push(objc2::rc::Weak::from(wv));
        });
    }
}

/// A page on an agent's stage gets the keyboard: once its first load has finished, as a page opened by an address
/// typed into Safari does, or at an agent's press or key if that comes first. The window's `focus` comes then. Not
/// in a window of the user's (watched there, the page keeps out of their keyboard): there it is only noted, so that
/// on a stage it has the keyboard at once, as a tab a person switches to does.
pub fn agent_focus(wv: &WKWebView) {
    note_focusable(wv);
    let Some(window) = wv.window() else {
        return;
    };
    if !crate::app::is_agent_stage(window.windowNumber()) {
        return;
    }
    let already = window.firstResponder().is_some_and(|r| {
        std::ptr::eq(
            std::ptr::from_ref(&*r).cast::<u8>(),
            std::ptr::from_ref(wv).cast::<u8>(),
        )
    });
    if !already {
        window.makeFirstResponder(Some(wv));
    }
}
