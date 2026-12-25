//! The window's side of the Agent Inspector (`crate::inspector`): where it opens and which tab it follows, the page
//! drawn smaller beside the list, the pointer over the page, and when the page is looked at again.
//!
//! The page keeps its size. Its view sits in `hole`, a view whose frame is the smaller place and whose own measure is
//! the page's, so what is drawn, pressed and scrolled there is scaled on the way and the page hears of nothing. A
//! locked agent's page is shown through its stage (`show_glass`), whose window then does the same.
//!
//! A step the user goes back to is a picture over the page (`photo`), which stays where it is: hidden, it would be
//! slowed down, and its agent is still at work in it. Nothing the user does reaches it meanwhile.

use std::sync::atomic::{AtomicBool, Ordering};

use objc2_app_kit::{
    NSBezierPath, NSCursor, NSEvent, NSEventModifierFlags, NSEventType, NSGraphicsContext, NSImage,
    NSWindowOrderingMode,
};
use objc2_foundation::NSRect;
use pw_protocol::error::RpcError;
use pw_protocol::methods::ExportFormat;
use pw_protocol::types::{AgentId, PageId};
use pw_protocol::workflow::WorkflowSpec;

use super::*;
use crate::control::look::{self, Look, SendRule};
use crate::control::steps::{self, Row, Shown, Touched, Work};
use crate::control::{For, Made};
use crate::inspector::{self, Event, Make, Panel, Scene, Seen, Tag, Then};

/// A page that keeps changing by itself is looked at again after this many times as long as the last look took, so that
/// looking costs it a tenth of its time. Scrolled, it is looked at after the least: the frames are gone until then.
const REST: u32 = 10;
const REST_LEAST: Duration = Duration::from_millis(160);
/// While the page can't be looked at for now (a dialog holds it, it answers slowly): asked again after this long; on a
/// site the user blocks for agents, whose setting may change, after the second.
const REST_WAITING: Duration = Duration::from_millis(500);
const REST_BLOCKED: Duration = Duration::from_secs(2);
/// ⌥ darkens the page after this long while keys are typed somewhere: held to type a sign, it doesn't.
const OPTION_WAITS: Duration = Duration::from_millis(300);
/// Escape's key code, and the arrows'.
const ESCAPE: u16 = 53;
const ARROWS: std::ops::RangeInclusive<u16> = 123..=126;
/// What agents do comes in bursts (a call begins, names its element, ends): told together.
const TOGETHER: Duration = Duration::from_millis(30);

/// Whether an agent's steps show where there are some: what the user chose last, in any window.
static STRIP: AtomicBool = AtomicBool::new(true);

thread_local! {
    /// The windows with an inspector open: what other threads have to say reaches them by their number.
    static OPEN: RefCell<HashMap<usize, Weak<RefCell<BrowserWindow>>>> = RefCell::default();
}

/// An agent did something on `page`, or more is known of what it did. Main thread.
pub fn stepped(page: &PageId) {
    let open: Vec<_> = OPEN.with(|o| o.borrow().values().cloned().collect());
    for window in open {
        let page = page.clone();
        with(&window, move |w| w.steps_changed(&page));
    }
}

/// Runs `f` on the main thread in the window with this number, if its inspector is still open. Any thread.
fn in_window(window: usize, f: impl FnOnce(&mut BrowserWindow) + Send + 'static) {
    dispatch2::DispatchQueue::main().exec_async(move || {
        if let Some(w) = OPEN.with(|o| o.borrow().get(&window).cloned()) {
            with(&w, f);
        }
    });
}

/// The tab the inspector shows.
struct On {
    tab: TabId,
    /// Its web view, by address: a tab may get another (a restarted page).
    view: usize,
    page: PageId,
    /// Why there is nothing to show: agents don't see this page at all, or not now.
    why: Option<&'static str>,
    /// More about it.
    note: Option<String>,
}

/// The step the user went back to, and which side of it.
struct Back {
    id: u64,
    after: bool,
    /// What the panel was told of it: nothing until it came.
    told: serde_json::Value,
}

/// A page's picture, and where it is drawn in the page's place.
type Photo = Rc<RefCell<Option<(Retained<NSImage>, NSRect)>>>;

pub struct Inspector {
    panel: Panel,
    /// Fills the page area, under the page: holds the panel.
    seat: Retained<PwView>,
    /// The page's smaller place: its own measure is the page's size.
    hole: Retained<PwView>,
    /// Over the page: takes the pointer while it points instead of pressing.
    catcher: Retained<PwView>,
    /// The frames over the page, in the page's measure.
    marks: Retained<PwView>,
    scene: Rc<RefCell<Scene>>,
    /// Between the page and the frames: the page as it was at the step the user went back to.
    photo: Retained<PwView>,
    image: Photo,
    on: Option<On>,
    /// `None`: the page is shown as it is now.
    back: Option<Back>,
    /// A thread reads a step; another was asked for meanwhile, or it changed.
    reading: bool,
    read_again: bool,
    /// The steps the panel was told, and what they come to; `None`: nothing yet.
    steps: Option<(Vec<Row>, Work)>,
    /// They changed, and a timer will tell.
    steps_due: bool,
    /// The workflow made of them, until it has a name: whose, and of which page.
    unnamed: Option<(PageId, AgentId, WorkflowSpec)>,
    /// The pieces of work the journal has of the page shown, as the panel was told.
    works: Option<Vec<crate::journal::Work>>,
    /// A click on the page keeps the element there and doesn't press it. Off, the page is the user's to use, but for an
    /// agent's they haven't taken over. Pointing lights an element either way.
    picking: bool,
    /// The pointer is over the page (what it points at was said last by the page, not by the list).
    over: bool,
    /// ⌥ counts once every modifier key was let go of: not the one of the shortcut that opened the inspector.
    option_ready: bool,
    /// Bumped with every change of the modifier keys: a wait for ⌥ that isn't over by then is void.
    option_turn: u64,
    /// What the last look found.
    found: Option<Look>,
    /// Bumped with what is to be shown: a look that comes back for something else is dropped.
    turn: u64,
    looking: bool,
    /// Something changed since the last look began; it was scrolled.
    again: bool,
    scrolled: bool,
    /// When a timer will ask.
    waiting: Option<Instant>,
    /// When a timer draws the frames again, for the box around what an agent touched last.
    fading: Option<Instant>,
    looked_at: Instant,
    rest_until: Instant,
    /// What the panel was told last, so that the same isn't told twice.
    told: String,
}

/// Why a look gave nothing, as the panel says it.
fn reason(e: &RpcError) -> Option<&'static str> {
    match e.data.detail.get("reason")?.as_str()? {
        "dialog" => Some("dialog"),
        "site_blocked" => Some("site_blocked"),
        "no_page" => Some("no_page"),
        _ => None,
    }
}

impl BrowserWindow {
    /// Whether the menu's entry does something: the inspector is open, or there is a page to open it on.
    pub fn can_toggle_inspector(&self) -> bool {
        self.inspector.is_some() || self.model.active().is_some_and(|t| self.can_inspect(t))
    }

    /// Opens the Agent Inspector on the tab shown, or closes it.
    pub fn toggle_inspector(&mut self) {
        if self.close_inspector() || !self.can_toggle_inspector() {
            return;
        }
        // The Web Inspector takes its part of the page area by resizing the page: one of the two at a time.
        if let Some(p) = self.active_page().filter(|p| p.inspector_state().0) {
            p.close_inspector();
        }
        let mtm = self.mtm;
        let weak = self.me.clone();
        let panel = Panel::open(mtm, move |event| {
            // From a WebKit callback: never the window's state in place.
            let w = weak.clone();
            defer(move || with(&w, move |w| w.on_inspector(event)));
        });
        // (Until the panel says what stands beside the page: no frames that would go again at once.)
        let scene = Rc::new(RefCell::new(Scene::default()));
        scene.borrow_mut().quiet = true;
        let marks = PwView::new(mtm);
        marks.set_passthrough(true);
        let drawn = scene.clone();
        marks.on_paint(move |v, _| drawn.borrow().draw(v));
        let photo = PwView::new(mtm);
        photo.set_passthrough(true);
        let image = Photo::default();
        let shown = image.clone();
        photo.on_paint(move |v, _| paint_photo(v, &shown));
        let catcher = PwView::new(mtm);
        catcher.follow_pointer(NSCursor::crosshairCursor());
        let (seat, hole) = (PwView::new(mtm), PwView::new(mtm));
        seat.addSubview(panel.view());
        // The page is drawn past the hole's bottom by less than a point (its height isn't a whole one there).
        hole.setClipsToBounds(true);
        for view in [&seat, &hole, &catcher] {
            view.setHidden(true);
            self.content.addSubview_positioned_relativeTo(
                view,
                NSWindowOrderingMode::Below,
                Some(&self.overlay_view),
            );
        }
        OPEN.with(|o| o.borrow_mut().insert(self.id, self.me.clone()));
        self.inspector = Some(Inspector {
            panel,
            seat,
            hole,
            catcher,
            marks,
            scene,
            photo,
            image,
            on: None,
            back: None,
            reading: false,
            read_again: false,
            steps: None,
            steps_due: false,
            unnamed: None,
            works: None,
            picking: false,
            over: false,
            option_ready: false,
            option_turn: 0,
            found: None,
            turn: 0,
            looking: false,
            again: false,
            scrolled: false,
            waiting: None,
            fading: None,
            looked_at: Instant::now(),
            rest_until: Instant::now(),
            told: String::new(),
        });
        self.sync_inspector();
        self.layout_content();
    }

    /// Closes the Agent Inspector; whether it was open. The page has its whole area back.
    pub fn close_inspector(&mut self) -> bool {
        let Some(i) = self.inspector.take() else {
            return false;
        };
        OPEN.with(|o| o.borrow_mut().remove(&self.id));
        if let Some(page) = i.on.as_ref().and_then(|on| self.page_of(on.tab)) {
            look::watch(&page, false);
        }
        let typed_in_it = self.first_responder_in(&i.seat);
        self.empty_hole(&i.hole, None);
        for view in [&i.marks, &i.photo, &i.catcher, &i.hole, &i.seat] {
            view.removeFromSuperview();
        }
        self.place_shown_page();
        self.layout_content();
        if typed_in_it && let Some(page) = self.active_page() {
            self.focus_page(page.webview());
        }
        // Released outside the current callback.
        defer(move || drop(i));
        true
    }

    /// Moves the pages in the hole back to the content area, but `keep`.
    fn empty_hole(&self, hole: &NSView, keep: Option<&WKWebView>) {
        for view in hole.subviews().iter() {
            let Some(wv) = view.downcast_ref::<WKWebView>() else {
                continue;
            };
            if keep.is_some_and(|k| std::ptr::eq(k, wv)) {
                continue;
            }
            self.move_page(wv, &self.content);
        }
    }

    /// Puts a page's view into `into`, under everything there. The page keeps the keyboard if it had it.
    fn move_page(&self, wv: &WKWebView, into: &NSView) {
        let typing = self.first_responder_in(wv);
        into.addSubview_positioned_relativeTo(wv, NSWindowOrderingMode::Below, None);
        if typing && !self.first_responder_in(wv) {
            self.window.makeFirstResponder(Some(wv));
        }
    }

    /// Whether `tab` has something for the inspector: a page that shows (not a new tab, an error, a crash), and not one
    /// of the browser's own, which no agent ever sees.
    fn can_inspect(&self, tab: TabId) -> bool {
        self.tabs.get(&tab).is_some_and(|e| {
            e.overlay == Overlay::None && e.page.as_ref().is_some_and(|p| !p.shows_own_page())
        })
    }

    /// Whether the inspector lays `tab`'s page beside its list. Where it doesn't, the page has its whole area.
    fn inspects(&self, tab: TabId) -> bool {
        self.inspector.is_some() && self.model.active() == Some(tab) && self.can_inspect(tab)
    }

    /// Where the page is laid while the inspector shows it, in the content area, and how much smaller it is drawn.
    pub(super) fn hole(&self, tab: TabId) -> Option<(objc2_foundation::NSRect, f64)> {
        if !self.inspects(tab) {
            return None;
        }
        let area = self.page_frame(tab);
        if area.size.width < 1.0 {
            return None;
        }
        // A narrow window: the list takes at most half of the room.
        let list = inspector::WIDTH.min((area.size.width / 2.0).floor());
        let k = (area.size.width - list) / area.size.width;
        Some((
            ui::rect(
                area.origin.x,
                area.origin.y,
                area.size.width - list,
                area.size.height * k,
            ),
            k,
        ))
    }

    /// Whether the page's view sits where this window keeps pages it shows: the content area, or the hole in it.
    pub(super) fn in_hole(&self, view: &NSView) -> bool {
        self.inspector.as_ref().is_some_and(|i| {
            let hole: &NSView = &i.hole;
            std::ptr::eq(view, hole)
        })
    }

    /// The frame of `tab`'s page in the view it belongs in.
    pub(super) fn frame_of_page(&self, tab: TabId) -> objc2_foundation::NSRect {
        let area = self.page_frame(tab);
        match self.hole(tab) {
            Some(_) => ui::rect(0.0, 0.0, area.size.width, area.size.height),
            None => area,
        }
    }

    /// Puts a page the user sees where it belongs: in the content area, or in the inspector's smaller place there.
    pub(super) fn place_page(&self, tab: TabId, wv: &WKWebView) {
        let hole = self.hole(tab);
        if let Some((at, _)) = hole {
            self.shape_hole(at, self.page_frame(tab).size);
        }
        let into: &NSView = match (&self.inspector, hole) {
            (Some(i), Some(_)) => &i.hole,
            _ => &self.content,
        };
        if !unsafe { wv.superview() }.is_some_and(|s| std::ptr::eq(&*s, into)) {
            self.move_page(wv, into);
        }
        let want = self.frame_of_page(tab);
        if wv.frame() != want {
            wv.setFrame(want);
        }
    }

    /// The hole at `at`, measuring `page` inside.
    fn shape_hole(&self, at: objc2_foundation::NSRect, page: NSSize) {
        let Some(i) = &self.inspector else { return };
        if i.hole.frame() != at {
            i.hole.setFrame(at);
        }
        if i.hole.bounds().size != page {
            i.hole.setBoundsSize(page);
        }
    }

    /// The shown page's view back where the layout has it (`layout_in`, `layout_side`).
    pub(super) fn place_shown_page(&self) {
        if self.glass_tab.is_none()
            && let Some(id) = self.shown_page
            && let Some(page) = self.tabs.get(&id).and_then(|e| e.page.clone())
            && self.in_content(page.webview())
        {
            self.place_page(id, page.webview());
        }
    }

    /// The inspector's own views, for the tab shown; hidden while there is no page to show beside them.
    pub(super) fn place_inspector(&self) {
        let Some(i) = &self.inspector else { return };
        let tab = self.model.active();
        let place = tab.and_then(|t| Some((t, self.hole(t)?)));
        let Some((tab, (at, k))) = place else {
            for view in [&i.seat, &i.hole, &i.catcher] {
                view.setHidden(true);
            }
            return;
        };
        let area = self.page_frame(tab);
        i.seat.setFrame(area);
        i.seat.setHidden(false);
        i.panel
            .view()
            .setFrame(ui::rect(0.0, 0.0, area.size.width, area.size.height));
        self.shape_hole(at, area.size);
        i.hole.setHidden(self.glass_tab.is_some());
        i.catcher.setFrame(at);
        let past = i.back.as_ref().is_some_and(|b| !b.told.is_null());
        let why = !past && i.on.as_ref().is_some_and(|on| on.why.is_some());
        i.catcher
            .setHidden(why || !(past || i.picking || self.is_locked(tab)));
        // Over the page: in the hole, or in the stage the page is shown through.
        let stage = self
            .glass_tab
            .and_then(|t| self.agent_stages.borrow().get(&t)?.contentView());
        let over: &NSView = match &stage {
            Some(content) => content,
            None => &i.hole,
        };
        if !unsafe { i.marks.superview() }.is_some_and(|s| std::ptr::eq(&*s, over)) {
            over.addSubview(&i.marks);
            over.addSubview_positioned_relativeTo(
                &i.photo,
                NSWindowOrderingMode::Below,
                Some(&i.marks),
            );
        }
        for view in [&i.photo, &i.marks] {
            view.setFrame(ui::rect(0.0, 0.0, area.size.width, area.size.height));
        }
        i.photo.setHidden(!past);
        i.marks.setHidden(why);
        {
            let mut scene = i.scene.borrow_mut();
            scene.shown_at = k;
            if past {
                let place = scene.fit(area.size);
                if let (Some((_, at)), Some(place)) = (&mut *i.image.borrow_mut(), place) {
                    *at = place;
                }
            } else if let Some(page) = self.tabs.get(&tab).and_then(|e| e.page.as_ref()) {
                scene.zoom = unsafe { page.webview().pageZoom() };
            }
        }
        i.photo.setNeedsDisplay(true);
        i.marks.setNeedsDisplay(true);
        i.panel.tell(
            "layout",
            &serde_json::json!({
                "hole": [at.size.width, at.size.height],
                "side": area.size.width - at.size.width,
            }),
        );
    }

    /// The page's stage goes back behind the user's windows: nothing of the inspector's stays in it, and what it holds
    /// measures as before.
    pub(super) fn leave_stage(&self, stage: &NSWindow) {
        if let Some(i) = &self.inspector {
            i.photo.removeFromSuperview();
            i.marks.removeFromSuperview();
        }
        if let Some(content) = stage.contentView()
            && content.bounds().size != content.frame().size
        {
            let page = content.bounds().size;
            // The page's size, as `park` has it.
            let frame = stage.frame();
            stage.setFrame_display(objc2_foundation::NSRect::new(frame.origin, page), false);
            content.setBoundsSize(page);
        }
    }

    /// The inspector follows the tab shown, and closes with it.
    pub(super) fn sync_inspector(&mut self) {
        let Some(i) = &self.inspector else { return };
        if i.on
            .as_ref()
            .is_some_and(|on| self.model.get(on.tab).is_none())
        {
            self.close_inspector();
            return;
        }
        let tab = self.model.active().filter(|t| self.inspects(*t));
        let page = tab.and_then(|t| self.page_of(t));
        let key = |p: &Rc<Page>| std::ptr::from_ref(p.webview()) as usize;
        let now = tab.zip(page.as_ref().map(key));
        let i = self.inspector.as_ref().expect("checked");
        if now != i.on.as_ref().map(|on| (on.tab, on.view)) {
            self.inspect(now);
        }
        self.place_shown_page();
        // A page shown before stays in the hole while another is put there: back it goes.
        let i = self.inspector.as_ref().expect("checked");
        self.empty_hole(&i.hole, page.as_ref().map(|p| p.webview()));
        self.place_inspector();
        // Put off while the window was in the Dock.
        if i.again && !i.looking && i.waiting.is_none() {
            self.look_again();
        }
    }

    /// The inspector shows another tab, or another page in it (`None`: nothing). A step of the same tab stays shown.
    fn inspect(&mut self, now: Option<(TabId, usize)>) {
        let id = now.map(|(tab, _)| crate::control::page_id(self.id, tab));
        let before = self.inspector.as_mut().and_then(|i| {
            if i.on.as_ref().map(|on| &on.page) != id.as_ref() {
                i.back = None;
                (i.steps, i.works) = (None, None);
                i.scene.borrow_mut().then = None;
                *i.image.borrow_mut() = None;
                i.panel.tell("past", &serde_json::Value::Null);
            }
            if i.back.is_none() {
                i.scene.borrow_mut().clear();
                i.over = false;
            }
            i.found = None;
            i.turn += 1;
            i.on.take()
        });
        if let Some(on) = before
            && now.is_none_or(|(tab, view)| (tab, view) != (on.tab, on.view))
            && let Some(page) = self.page_of(on.tab)
        {
            look::watch(&page, false);
        }
        let Some((tab, view)) = now else { return };
        let Some(page) = self.page_of(tab) else {
            return;
        };
        let why = self.config.private.then_some("private");
        let i = self.inspector.as_mut().expect("open");
        i.on = Some(On {
            tab,
            view,
            page: crate::control::page_id(self.id, tab),
            why,
            note: None,
        });
        i.rest_until = Instant::now();
        self.tell_state(false);
        self.tell_steps();
        if why.is_none() {
            look::watch(&page, true);
            self.look_again();
        }
    }

    /// The agent whose tab this is, or that was let work in it.
    fn agent_of(&self, tab: TabId) -> Option<String> {
        match &self.model.get(tab)?.owner {
            Owner::Agent(name) => Some(name.clone()),
            Owner::Human => self.access_holder(tab),
        }
    }

    /// Tells the panel whose tab this is, or why there is nothing to show. `same`: still the same page.
    fn tell_state(&self, same: bool) {
        let Some(i) = &self.inspector else { return };
        let Some(on) = &i.on else { return };
        let agent = self.agent_of(on.tab);
        i.panel.tell(
            "state",
            &serde_json::json!({
                "same": same,
                "agent": agent.as_deref().map(crate::control::agent_name),
                "usable": !self.is_locked(on.tab),
                "why": on.why,
                "note": on.note,
                "picking": i.picking,
            }),
        );
    }

    /// Tells the panel what the last look found.
    fn tell_look(&mut self) {
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        let (Some(on), Some(look)) = (&i.on, &i.found) else {
            return;
        };
        let touched = steps::touched(&on.page).map(
            |t| serde_json::json!({ "ref": t.node, "agent": crate::control::agent_name(&t.agent) }),
        );
        let v = serde_json::json!({ "look": look, "touched": touched });
        let text = v.to_string();
        if i.told != text && i.panel.ready() {
            i.told = text;
            i.panel.tell("show", &v);
        }
    }

    fn redraw_marks(&self) {
        if let Some(i) = &self.inspector {
            i.marks.setNeedsDisplay(true);
        }
    }

    /// The page isn't as it was: looked at again, now or once the last look is long enough ago.
    fn look_again(&mut self) {
        let locked_out = self.window.isMiniaturized();
        let me = self.me.clone();
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        let Some(on) = i.on.as_ref() else { return };
        // Never looked at.
        if on.why == Some("private") {
            return;
        }
        // While a step is shown nobody sees the page.
        if i.looking || locked_out || i.back.is_some() {
            i.again = true;
            return;
        }
        let until = match i.scrolled {
            true => i.rest_until.min(i.looked_at + REST_LEAST),
            false => i.rest_until,
        };
        let rest = until.saturating_duration_since(Instant::now());
        if !rest.is_zero() {
            i.again = true;
            if i.waiting.is_none_or(|at| at > until) {
                i.waiting = Some(until);
                after(rest.as_secs_f64(), move || {
                    with(&me, move |w| {
                        if let Some(i) = w.inspector.as_mut() {
                            i.waiting = i.waiting.filter(|at| *at != until);
                            if i.again {
                                w.look_again();
                            }
                        }
                    });
                });
            }
            return;
        }
        i.again = false;
        i.scrolled = false;
        i.looking = true;
        let (window, turn, page) = (self.id, i.turn, on.page.clone());
        let agent = self
            .inspector
            .as_ref()
            .and_then(|i| self.agent_of(i.on.as_ref()?.tab));
        std::thread::spawn(move || {
            let found = look::look(&page, agent.as_deref());
            in_window(window, move |w| w.looked(turn, found));
        });
    }

    /// Draws what the last look found, and tells the panel.
    fn show_found(&mut self) {
        let ground = self
            .active_page()
            .map(|p| unsafe { p.webview().underPageBackgroundColor() });
        let Some(i) = self.inspector.as_mut().filter(|i| i.back.is_none()) else {
            return;
        };
        let (Some(on), Some(look)) = (&i.on, &i.found) else {
            i.scene.borrow_mut().clear();
            return;
        };
        let mut scene = i.scene.borrow_mut();
        scene.set_elements(&look.elements, look.sends != SendRule::Goes);
        scene.moving = false;
        let [x, y, k] = look.seen;
        scene.seen = Seen { x, y, k };
        scene.touched = steps::touched(&on.page).map(|t| Touched {
            agent: crate::control::agent_name(&t.agent).to_string(),
            ..t
        });
        scene.touched_at = look.touched_at;
        scene.dark = ground.is_some_and(|c| inspector::is_dark_ground(&c));
        drop(scene);
        self.tell_look();
    }

    /// A look came back.
    fn looked(&mut self, turn: u64, found: Result<Look, RpcError>) {
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        i.looking = false;
        let now = Instant::now();
        i.looked_at = now;
        let Some(on) = i.on.as_mut().filter(|_| turn == i.turn) else {
            // Of something else than what is shown now.
            i.again = false;
            return self.look_again();
        };
        match found {
            Ok(look) => {
                i.rest_until = now + REST_LEAST.max(look.took * REST);
                i.found = Some(look);
                let shows_again = on.why.take().is_some();
                if shows_again {
                    on.note = None;
                }
                self.show_found();
                if shows_again {
                    self.tell_state(true);
                    self.place_inspector();
                }
            }
            Err(e) => {
                let why = reason(&e);
                i.rest_until = now
                    + match why {
                        Some("site_blocked") => REST_BLOCKED,
                        _ => REST_WAITING,
                    };
                i.again = true;
                if let Some(why) = why
                    && on.why != Some(why)
                {
                    on.why = Some(why);
                    let said = |key: &str| {
                        let v = e.data.detail.get(key)?.as_str()?;
                        Some(v.to_string()).filter(|v| !v.is_empty())
                    };
                    on.note = said("site").or_else(|| said("message"));
                    i.told.clear();
                    self.tell_state(true);
                    self.place_inspector();
                }
            }
        }
        self.redraw_marks();
        self.fade_touched();
        if self.inspector.as_ref().is_some_and(|i| i.again) {
            self.look_again();
        }
    }

    /// The box around what an agent touched last goes after a while: drawn again when it begins to, and as it does.
    fn fade_touched(&mut self) {
        let me = self.me.clone();
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        let Some(due) = i.scene.borrow().touched_changes_at() else {
            return;
        };
        // (The box of a tab touched earlier goes sooner than the one waited for.)
        if i.fading.is_some_and(|waited| waited <= due) {
            return;
        }
        i.fading = Some(due);
        let rest = due.saturating_duration_since(Instant::now());
        after(rest.as_secs_f64(), move || {
            with(&me, move |w| {
                if let Some(i) = w.inspector.as_mut().filter(|i| i.fading == Some(due)) {
                    i.fading = None;
                    w.redraw_marks();
                    w.fade_touched();
                }
            });
        });
    }

    /// What the page says of itself while the inspector is open on it (`look::watch`).
    pub(super) fn on_inspected(&mut self, tab: TabId, scrolling: bool) {
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        if i.on.as_ref().map(|on| on.tab) != Some(tab) {
            return;
        }
        if scrolling {
            i.scrolled = true;
            if i.back.is_some() {
                i.again = true;
                return;
            }
            i.scene.borrow_mut().moving = true;
            self.redraw_marks();
        } else {
            self.look_again();
        }
    }

    /// Another document came into `tab`, or its load ended, or it opened a dialog.
    pub(super) fn inspected_changed(&mut self, tab: TabId, new_document: bool) {
        let shown = self.inspector.as_ref().and_then(|i| i.on.as_ref());
        let Some(on) = shown.filter(|on| on.tab == tab) else {
            return;
        };
        if new_document {
            let now = (on.tab, on.view);
            self.inspect(Some(now));
            self.place_inspector();
        } else {
            self.look_again();
        }
    }

    // ── The steps ──

    /// Something was done on `page` by an agent, or more is known of it.
    fn steps_changed(&mut self, page: &PageId) {
        let me = self.me.clone();
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        if i.on.as_ref().is_none_or(|on| on.page != *page)
            || std::mem::replace(&mut i.steps_due, true)
        {
            return;
        }
        after(TOGETHER.as_secs_f64(), move || {
            with(&me, |w| {
                if let Some(i) = w.inspector.as_mut() {
                    i.steps_due = false;
                    w.tell_steps();
                    w.read_step();
                    w.look_again();
                }
            });
        });
    }

    /// Tells the panel the steps on this page that it doesn't have yet, or not as they are now.
    fn tell_steps(&mut self) {
        self.tell_age();
        let Some(i) = self.inspector.as_mut().filter(|i| i.panel.ready()) else {
            return;
        };
        let Some(on) = &i.on else { return };
        let (rows, work) = steps::rows(&on.page);
        let same = match &i.steps {
            None => 0,
            Some((had, was)) => {
                let same = rows.iter().zip(had).take_while(|(a, b)| a == b).count();
                if same == rows.len() && same == had.len() && work == *was {
                    return;
                }
                same
            }
        };
        i.panel.tell(
            "steps",
            &serde_json::json!({
                "from": same,
                "rows": &rows[same..],
                "work": work,
                // Of another page than the ones it was told before, and whether it shows them then.
                "fresh": i.steps.is_none(),
                "open": STRIP.load(Ordering::Relaxed),
            }),
        );
        i.steps = Some((rows, work));
        self.tag_past();
    }

    /// Says which moment the page is shown at, on the page's own place: beside it the address field and the agent's bar
    /// go on saying how things are now.
    pub(super) fn tag_past(&self) {
        let Some(i) = &self.inspector else { return };
        let Some(back) = i.back.as_ref().filter(|b| !b.told.is_null()) else {
            return;
        };
        let after = back.told["after"] == true;
        let (rows, all) = i.steps.as_ref().map_or((&[][..], 0), |(r, w)| (r, w.steps));
        let nth = rows.iter().find(|r| r.id == back.id).and_then(|r| r.nth);
        let text = match (nth, after) {
            (Some(n), _) => pw_i18n::fill(
                match after {
                    true => pw_i18n::STEP_TAG_AFTER(),
                    false => pw_i18n::STEP_TAG_BEFORE(),
                },
                &[("n", &n.to_string()), ("all", &all.to_string())],
            ),
            // (What the user did there themselves isn't one of the agent's steps.)
            (None, true) => pw_i18n::INSPECTOR_AFTER().to_string(),
            (None, false) => pw_i18n::INSPECTOR_BEFORE().to_string(),
        };
        let now = self.active_page().and_then(|p| p.url());
        let address = back.told["url"]
            .as_str()
            .filter(|then| !then.is_empty() && now.as_deref() != Some(then))
            .map(|then| {
                let rest = then.split_once("://").map_or(then, |(_, rest)| rest);
                let rest = rest.strip_prefix("www.").unwrap_or(rest);
                rest.trim_end_matches('/').to_string()
            });
        let tag = Tag { text, address };
        let mut scene = i.scene.borrow_mut();
        if scene.tag != tag {
            scene.tag = tag;
            #[cfg(feature = "test-hooks")]
            scene.tag_drawn.set(None);
            i.marks.setNeedsDisplay(true);
        }
    }

    /// To the page as it was before a step, or after it.
    fn go_back_to(&mut self, id: u64, after: bool) {
        let Some(i) = self.inspector.as_mut().filter(|i| i.on.is_some()) else {
            return;
        };
        match &mut i.back {
            Some(back) => (back.id, back.after) = (id, after),
            None => {
                i.back = Some(Back {
                    id,
                    after,
                    told: serde_json::Value::Null,
                });
                self.keys_to_panel();
            }
        }
        self.read_step();
    }

    /// Reads the step shown, on a thread: it was chosen, or something of it changed.
    fn read_step(&mut self) {
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        let (Some(on), Some(back)) = (&i.on, &i.back) else {
            return;
        };
        if std::mem::replace(&mut i.reading, true) {
            i.read_again = true;
            return;
        }
        let (window, page) = (self.id, on.page.clone());
        let (id, after) = (back.id, back.after);
        std::thread::spawn(move || {
            let shown = steps::show(&page, id, after);
            let told = serde_json::json!(shown);
            in_window(window, move |w| {
                w.step_read(&page, (id, after), shown, told)
            });
        });
    }

    /// A step was read. `None`: it is no longer kept.
    fn step_read(
        &mut self,
        page: &PageId,
        of: (u64, bool),
        shown: Option<Shown>,
        told: serde_json::Value,
    ) {
        let dark = ui::is_dark(&self.content);
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        i.reading = false;
        let again = std::mem::take(&mut i.read_again);
        let here = i.on.as_ref().is_some_and(|on| on.page == *page);
        let Some(back) = i.back.as_mut() else { return };
        if !here || of != (back.id, back.after) {
            return self.read_step();
        }
        let Some(shown) = shown else {
            return self.go_live();
        };
        if back.told != told {
            let same = |key: &str| back.told[key] == told[key];
            let moved = !same("id") || !same("after");
            let Shown {
                elements,
                sends,
                mine,
                fresh,
                scene: mut past,
                ..
            } = shown;
            let photo = past.as_ref().and_then(|p| {
                let data = objc2_foundation::NSData::with_bytes(p.picture.as_deref()?);
                NSImage::initWithData(<NSImage as objc2::AnyThread>::alloc(), &data)
            });
            if let (Some(past), None) = (&mut past, &photo) {
                past.picture = None;
            }
            let mut scene = i.scene.borrow_mut();
            scene.moving = false;
            scene.dark = match &past {
                Some(past) if photo.is_some() => past.dark,
                _ => dark,
            };
            let asks = sends.is_some_and(|s| s != SendRule::Goes);
            scene.set_elements(elements.as_deref().unwrap_or_default(), asks);
            scene.then = Some(Then { past, mine, fresh });
            if moved {
                // The pointer is where something else was.
                scene.hot = None;
                i.over = false;
            }
            drop(scene);
            // (Its place comes with the layout, right below.)
            *i.image.borrow_mut() = photo.map(|image| (image, NSRect::ZERO));
            i.panel.tell("past", &told);
            back.told = told;
            self.tag_past();
            self.place_inspector();
        }
        if again {
            self.read_step();
        }
    }

    // ── How long the journal has it ──

    /// Tells the panel when the journal of what was done on this page is deleted, or that it is kept.
    fn tell_age(&self) {
        let i = self.inspector.as_ref().filter(|i| i.panel.ready());
        let Some(on) = i.and_then(|i| i.on.as_ref()) else {
            return;
        };
        let (window, page) = (self.id, on.page.clone());
        std::thread::spawn(move || {
            let works = crate::journal::on_page(&page);
            in_window(window, move |w| {
                let i = w.inspector.as_mut();
                let Some(i) = i.filter(|i| i.on.as_ref().is_some_and(|on| on.page == page)) else {
                    return;
                };
                if i.works.as_ref() == Some(&works) {
                    return;
                }
                i.panel.tell(
                    "age",
                    &serde_json::json!({
                        "ends": works.iter().filter_map(|w| w.ends).min(),
                        "kept": !works.is_empty() && works.iter().all(|w| w.kept),
                    }),
                );
                i.works = Some(works);
            });
        });
    }

    fn keep_journal(&mut self, on: bool) {
        let Some(i) = self.inspector.as_ref() else {
            return;
        };
        let works = i.works.iter().flatten().filter(|w| w.kept != on);
        let works: Vec<i64> = works.map(|w| w.id).collect();
        let window = self.id;
        std::thread::spawn(move || {
            crate::journal::keep(works, on);
            in_window(window, |w| w.tell_age());
        });
    }

    // ── What was done, to do it again ──

    /// Has a workflow, a test or a program made of what the agent did on the page shown.
    fn make_of_steps(&mut self, what: Make) {
        let Some(on) = self.inspector.as_ref().and_then(|i| i.on.as_ref()) else {
            return;
        };
        let (window, page) = (self.id, on.page.clone());
        let goal = match what {
            Make::Workflow => For::User,
            _ => For::Code,
        };
        std::thread::spawn(move || {
            let made = crate::control::made(&page, goal);
            in_window(window, move |w| w.made_of_steps(&page, what, made));
        });
    }

    fn made_of_steps(&mut self, page: &PageId, what: Make, made: Option<Made>) {
        // Another tab is shown by now: its steps are other ones.
        let on = self.inspector.as_mut();
        let Some(i) = on.filter(|i| i.on.as_ref().is_some_and(|on| on.page == *page)) else {
            return;
        };
        let Some(made) = made else {
            return i
                .panel
                .tell("made", &serde_json::json!({ "why": "nothing" }));
        };
        let format = match what {
            Make::Python => ExportFormat::Python,
            Make::Typescript => ExportFormat::Typescript,
            Make::Test => return self.save_test(page, made),
            Make::Workflow => {
                let mut told = made.told(None);
                let (agent, spec) = made.workflow();
                told["name"] = spec.name.clone().into();
                told["asks"] = spec.params.clone().into();
                i.panel.tell("name", &told);
                i.unnamed = Some((page.clone(), agent, spec));
                return;
            }
        };
        crate::clipboard::put_text(&made.code(format, &made.name));
        i.panel.tell("made", &made.told(Some(format)));
    }

    /// Asks where the test goes, and writes it there.
    fn save_test(&self, page: &PageId, made: Made) {
        let (me, page) = (self.me.clone(), page.clone());
        self.save_as_test(made, move |said| {
            let page = page.clone();
            with(&me, move |w| {
                let i = w.inspector.as_ref();
                if let Some(i) = i.filter(|i| i.on.as_ref().is_some_and(|on| on.page == page)) {
                    i.panel.tell("made", &said.unwrap_or_default());
                }
            });
        });
    }

    /// (`done` gets what the user should know of it; nothing when they chose no place.)
    pub fn save_as_test(&self, made: Made, done: impl Fn(Option<serde_json::Value>) + 'static) {
        let name = format!("test_{}.py", made.name.replace('-', "_"));
        self.ask_where(&name, move |path| {
            done(path.map(|path| {
                let (format, name) = test_file(&path);
                let wrote = std::fs::write(&path, made.code(format, &name)); // io-ok: the user's save, on their click
                let mut told = made.told(Some(format));
                match wrote {
                    Ok(()) => {
                        let file = path.file_name().unwrap_or_default();
                        told["file"] = file.to_string_lossy().into();
                    }
                    Err(e) => {
                        eprintln!("purowser: a test wasn't saved: {e}");
                        told["why"] = "unsaved".into();
                    }
                }
                told
            }));
        });
    }

    /// Opens the inspector with the steps.
    pub fn show_strip(&mut self) {
        STRIP.store(true, Ordering::Relaxed);
        match &mut self.inspector {
            // Told again, also the steps it has: they say whether they show.
            Some(i) => {
                i.steps = None;
                self.tell_steps();
            }
            None => self.toggle_inspector(),
        }
    }

    fn keep_workflow(&mut self, name: String) {
        let Some(i) = self.inspector.as_ref() else {
            return;
        };
        let Some((page, agent, spec)) = i.unnamed.clone() else {
            return;
        };
        let window = self.id;
        std::thread::spawn(move || {
            let kept = crate::control::keep(&agent, spec, &name);
            in_window(window, move |w| {
                let Some(i) = w.inspector.as_mut() else {
                    return;
                };
                if i.unnamed.as_ref().is_none_or(|(of, ..)| *of != page) {
                    return;
                }
                let told = match kept {
                    Ok(name) => {
                        i.unnamed = None;
                        serde_json::json!({ "kept": name })
                    }
                    Err(why) => serde_json::json!({ "why": why }),
                };
                i.panel.tell("kept", &told);
            });
        });
    }

    /// From a step to the page as it is now.
    fn go_live(&mut self) {
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        if i.back.take().is_none() {
            return;
        }
        *i.image.borrow_mut() = None;
        i.scene.borrow_mut().then = None;
        i.over = false;
        i.rest_until = Instant::now();
        i.panel.tell("past", &serde_json::Value::Null);
        self.show_found();
        if let Some(i) = &self.inspector {
            let mut scene = i.scene.borrow_mut();
            scene.hot = None;
            // It changed meanwhile: its frames come with the next look.
            scene.moving = i.again;
        }
        self.place_inspector();
        self.look_again();
    }

    /// What is typed goes to the panel from here on, not to the page or nowhere. (A field of the browser's keeps it.)
    fn keys_to_panel(&self) {
        let page = self.active_page();
        if let Some(i) = &self.inspector
            && (self.has_no_keys() || page.is_some_and(|p| self.first_responder_in(p.webview())))
        {
            self.window.makeFirstResponder(Some(i.panel.view()));
        }
    }

    /// Nothing in the window has the keyboard.
    fn has_no_keys(&self) -> bool {
        self.window.firstResponder().is_some_and(|r| {
            let window: &AnyObject = &self.window;
            let first: &AnyObject = &r;
            std::ptr::eq(first, window)
        })
    }

    fn on_inspector(&mut self, event: Event) {
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        match event {
            Event::Ready => {
                i.told.clear();
                (i.steps, i.works) = (None, None);
                if let Some(back) = &mut i.back {
                    back.told = serde_json::Value::Null;
                }
                i.panel.tell("words", &inspector::words());
                self.tell_state(false);
                self.place_inspector();
                self.tell_look();
                self.tell_steps();
                self.read_step();
            }
            Event::Close => {
                self.close_inspector();
            }
            Event::Steps(on) => STRIP.store(on, Ordering::Relaxed),
            Event::View { steps } => {
                i.scene.borrow_mut().quiet = steps;
                self.redraw_marks();
            }
            Event::Step { id, after } => self.go_back_to(id, after),
            Event::ToLive => self.go_live(),
            Event::Make(what) => self.make_of_steps(what),
            Event::Keep(name) => self.keep_workflow(name),
            Event::Workflows => self.show_internal("purowser://workflows"),
            Event::KeepJournal(on) => self.keep_journal(on),
            Event::JournalPage => {
                let work = i.works.iter().flatten().last();
                let part = work.map_or(String::new(), |w| format!("#w{}", w.id));
                self.show_internal(&format!("purowser://journal{part}"));
            }
            Event::Hover(node) => {
                i.over = false;
                i.scene.borrow_mut().hot = node;
                self.redraw_marks();
            }
            Event::Pin(node) => {
                i.scene.borrow_mut().pinned = node;
                self.redraw_marks();
            }
            Event::Pick(on) => {
                // On an agent's page a click picks until the user takes it over: that is what is to be done.
                let tab = i.on.as_ref().map(|on| on.tab);
                if tab.is_some_and(|t| self.is_locked(t)) {
                    return self.tell_missed();
                }
                let i = self.inspector.as_mut().expect("checked");
                i.picking = on;
                i.over = false;
                i.scene.borrow_mut().hot = None;
                self.place_inspector();
            }
            Event::TakeOver => {
                // Asked something meanwhile: that is answered first.
                if self.bar_asks() {
                    return self.tell_missed();
                }
                // To use the page: a click on it doesn't pick from here on either.
                let i = self.inspector.as_mut().expect("checked");
                i.picking = false;
                if let Some(tab) = i.on.as_ref().map(|on| on.tab) {
                    self.set_taken_over(tab, true);
                }
            }
            Event::Bring(node) => {
                if let Some(tab) = i.on.as_ref().map(|on| on.tab)
                    && !self.is_locked(tab)
                    && let Some(page) = self.page_of(tab)
                {
                    look::bring(&page, node);
                }
            }
        }
    }

    // ── The pointer and the keys ──

    /// Whether the pointer over the page is the inspector's: while the user picks elements, and on an agent's page they
    /// haven't taken over. Else the page has it.
    fn inspector_has_pointer(&self) -> bool {
        self.inspector
            .as_ref()
            .is_some_and(|i| !i.catcher.isHidden())
    }

    /// Where an event is on the page (its CSS pixels), if it is over the page and the page is looked at.
    fn on_inspected_page(&self, event: &NSEvent) -> Option<(f64, f64)> {
        let i = self.inspector.as_ref()?;
        let page = self.active_page();
        let over: &NSView = match &page {
            _ if !i.catcher.isHidden() => &i.catcher,
            Some(page) if i.on.as_ref().is_some_and(|on| on.why.is_none()) => page.webview(),
            _ => return None,
        };
        if !self.event_hits(over, event) {
            return None;
        }
        let p = i
            .catcher
            .convertPoint_fromView(event.locationInWindow(), None);
        i.scene.borrow().on_page(p.x, p.y)
    }

    /// An event for this window while the inspector is open: true when it is the inspector's, and goes no further.
    pub(super) fn inspector_filter(&mut self, event: &NSEvent) -> bool {
        use NSEventType as T;
        if self.inspector.is_none() {
            return false;
        }
        let ty = event.r#type();
        let mine = self.inspector_has_pointer();
        if ty == T::KeyDown && event.modifierFlags().contains(NSEventModifierFlags::Option) {
            self.option_spent();
        }
        let past = self.inspector.as_ref().is_some_and(|i| i.back.is_some());
        let arrow = || {
            let others = NSEventModifierFlags::Command
                | NSEventModifierFlags::Control
                | NSEventModifierFlags::Option;
            ARROWS.contains(&event.keyCode()) && !event.modifierFlags().intersects(others)
        };
        match ty {
            T::FlagsChanged => {
                let keys = NSEventModifierFlags::Shift
                    | NSEventModifierFlags::Control
                    | NSEventModifierFlags::Option
                    | NSEventModifierFlags::Command;
                self.option_changed(event.modifierFlags() & keys);
                false
            }
            // The page under a picture of itself hears of no key. The arrows go through the steps and the list, also
            // while nothing has the keyboard.
            T::KeyDown if past || mine && self.has_no_keys() && arrow() => {
                self.keys_to_panel();
                false
            }
            T::KeyDown if event.keyCode() == ESCAPE => {
                // While the page or nothing has the keyboard: a field of the browser's keeps its own Escape, and so
                // does a page the user uses.
                let page = self.active_page();
                let mine = mine
                    && self.window.attachedSheet().is_none()
                    && (page.is_some_and(|p| self.first_responder_in(p.webview()))
                        || self.has_no_keys());
                if mine {
                    self.close_inspector();
                }
                mine
            }
            T::MouseMoved => {
                let at = self.on_inspected_page(event);
                self.point_at(at);
                mine && at.is_some()
            }
            T::MouseEntered | T::MouseExited | T::CursorUpdate => {
                // The page's own tracking areas hear the pointer through whatever lies over the page.
                let Some(page) = self.active_page() else {
                    return false;
                };
                let i = self.inspector.as_ref().expect("checked");
                let over: &NSView = if mine { &i.catcher } else { page.webview() };
                if ty == T::MouseExited && tracked_by(over, event) {
                    self.point_at(None);
                    return false;
                }
                mine && tracked_by(page.webview(), event)
            }
            // The page's own, from here on, while it is the user's to use.
            _ if !mine => false,
            T::LeftMouseDown | T::RightMouseDown | T::OtherMouseDown => {
                let Some((x, y)) = self.on_inspected_page(event) else {
                    return false;
                };
                self.dropped_press = true;
                if ty == T::LeftMouseDown {
                    self.keep_at(x, y);
                }
                // Why the page doesn't get it is said beside what was picked, and on an agent's page in its bar too, as
                // with the inspector closed. (A picture is no page to press.)
                if !past {
                    self.tell_missed();
                    self.refuse_if_locked();
                }
                true
            }
            T::ScrollWheel => {
                if self.on_inspected_page(event).is_none() {
                    return false;
                }
                // The user's own page scrolls under the frames; an agent's isn't theirs to move.
                if !past
                    && !self.active_locked()
                    && let Some(page) = self.active_page()
                {
                    page.webview().scrollWheel(event);
                }
                true
            }
            T::Magnify | T::SmartMagnify | T::Rotate | T::Swipe | T::Pressure | T::QuickLook => {
                self.on_inspected_page(event).is_some()
            }
            _ => false,
        }
    }

    /// A question of an agent's is up in the bar, whose buttons answer it: a page is taken over after that.
    pub(super) fn bar_asks(&self) -> bool {
        !self.fork_requests.is_empty() || !self.secret_requests.is_empty()
    }

    /// Tells the panel that a press on the page was kept from it.
    fn tell_missed(&self) {
        if let Some(i) = &self.inspector {
            let free = !self.bar_asks();
            i.panel.tell("missed", &serde_json::json!({ "free": free }));
        }
    }

    /// Whether what is typed now goes somewhere: into the page while it is the user's to use, or into the browser's own
    /// fields.
    fn is_typing(&self) -> bool {
        let page = self.active_page();
        if page.is_some_and(|p| self.first_responder_in(p.webview())) {
            return !self.inspector_has_pointer();
        }
        let first = self.window.firstResponder();
        first.is_some_and(|r| r.downcast_ref::<NSView>().is_some())
    }

    /// The modifier keys changed: ⌥ alone darkens what an agent can't press or fill in, for as long as it is held.
    fn option_changed(&mut self, keys: NSEventModifierFlags) {
        let typing = self.is_typing();
        let me = self.me.clone();
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        if keys.is_empty() {
            i.option_ready = true;
        } else if keys != NSEventModifierFlags::Option {
            i.option_ready = false;
        }
        i.option_turn += 1;
        let (held, turn) = (
            i.option_ready && keys == NSEventModifierFlags::Option,
            i.option_turn,
        );
        if held && typing {
            return after(OPTION_WAITS.as_secs_f64(), move || {
                with(&me, move |w| {
                    if w.inspector.as_ref().is_some_and(|i| i.option_turn == turn) {
                        w.darken(true);
                    }
                });
            });
        }
        self.darken(held);
    }

    /// ⌥ came with another key (a sign typed, a shortcut): it counts again once it was let go of.
    fn option_spent(&mut self) {
        if let Some(i) = self.inspector.as_mut() {
            i.option_ready = false;
            i.option_turn += 1;
        }
        self.darken(false);
    }

    fn darken(&mut self, xray: bool) {
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        let changed = std::mem::replace(&mut i.scene.borrow_mut().xray, xray) != xray;
        if changed {
            self.redraw_marks();
        }
    }

    /// The user took this tab over from its agent, or gave it back: whose the page is to use is another.
    pub(super) fn inspected_lock_changed(&mut self, tab: TabId) {
        if self.inspects(tab) {
            self.point_at(None);
            self.tell_state(true);
            self.place_inspector();
        }
    }

    /// The window no longer has the keyboard: a key held then is let go of somewhere else.
    pub(super) fn inspector_lost_keys(&mut self) {
        self.option_spent();
    }

    /// The pointer is over the page at a point of it, or has left it.
    fn point_at(&mut self, at: Option<(f64, f64)>) {
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        // Off the page for longer: what the list points at is not the page's to take back.
        if at.is_none() && !std::mem::replace(&mut i.over, false) {
            return;
        }
        i.over = at.is_some();
        let mut scene = i.scene.borrow_mut();
        let hot = at.and_then(|(x, y)| scene.at(x, y));
        if scene.hot == hot {
            return;
        }
        scene.hot = hot;
        drop(scene);
        i.panel.tell("point", &serde_json::json!(hot));
        self.redraw_marks();
    }

    /// A click on the page: keeps the element there, or lets go of the one kept. Where the list has nothing, the panel
    /// says what is there.
    fn keep_at(&mut self, x: f64, y: f64) {
        // The pointer is there, whether or not a move told so.
        self.point_at(Some((x, y)));
        let Some(i) = self.inspector.as_mut() else {
            return;
        };
        let mut scene = i.scene.borrow_mut();
        let hit = scene.at(x, y);
        scene.pinned = hit.filter(|_| scene.pinned != hit);
        let pinned = scene.pinned;
        drop(scene);
        i.panel.tell("pin", &serde_json::json!(pinned));
        if hit.is_none()
            && i.back.is_none()
            && let Some(on) = i.on.as_ref().filter(|on| on.why.is_none())
        {
            let (window, turn, page) = (self.id, i.turn, on.page.clone());
            std::thread::spawn(move || {
                let Ok(what) = look::what_at(&page, x, y) else {
                    return;
                };
                in_window(window, move |w| {
                    if let Some(i) = w.inspector.as_ref().filter(|i| i.turn == turn) {
                        i.panel.tell("nothing", &what);
                    }
                });
            });
        }
        self.redraw_marks();
    }

    // ── A picture of the window ──

    /// What the window shows of the inspector, for a picture of it: the panel's page and where it is, then what lies
    /// over the site's page. `root`: the window's content view.
    pub(super) fn inspector_picture(&self, root: &NSView) -> Option<InspectorPicture> {
        let i = self.inspector.as_ref()?;
        let tab = self.model.active()?;
        let (at, _) = self.hole(tab)?;
        let in_root = |r| self.content.convertRect_toView(r, Some(root));
        let over = [&i.photo, &i.marks];
        Some(InspectorPicture {
            panel: i.panel.view().retain(),
            panel_at: in_root(self.page_frame(tab)),
            page_at: in_root(at),
            over: over
                .into_iter()
                .filter_map(|v| Some((picture_of(v)?, in_root(at))))
                .collect(),
        })
    }
}

pub(super) struct InspectorPicture {
    pub panel: Retained<WKWebView>,
    pub panel_at: NSRect,
    pub page_at: NSRect,
    pub over: Vec<(Retained<NSImage>, NSRect)>,
}

/// The page as it was, on the panel's ground; without a picture, the paper its elements are drawn on.
fn paint_photo(view: &NSView, photo: &Photo) {
    let (dark, photo) = (ui::is_dark(view), photo.borrow());
    match &*photo {
        Some(_) => inspector::ground(dark).setFill(),
        None => inspector::sheet(dark).setFill(),
    }
    NSBezierPath::fillRect(view.bounds());
    if let Some((image, at)) = &*photo {
        if let Some(context) = NSGraphicsContext::currentContext() {
            context.setImageInterpolation(objc2_app_kit::NSImageInterpolation::High);
        }
        inspector::draw_image(image, *at);
    }
}

fn picture_of(view: &NSView) -> Option<Retained<NSImage>> {
    if view.isHidden() {
        return None;
    }
    let bounds = view.bounds();
    let rep = view.bitmapImageRepForCachingDisplayInRect(bounds)?;
    view.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
    let image = NSImage::initWithSize(<NSImage as objc2::AnyThread>::alloc(), bounds.size);
    image.addRepresentation(&rep);
    Some(image)
}

/// What the tests ask of the inspector.
#[cfg(feature = "test-hooks")]
impl BrowserWindow {
    /// Where things are, as the window has them.
    pub fn inspector_state(&self) -> serde_json::Value {
        let Some(i) = &self.inspector else {
            return serde_json::Value::Null;
        };
        let scene = i.scene.borrow();
        let frame = |v: &NSView| {
            let f = v.frame();
            [f.origin.x, f.origin.y, f.size.width, f.size.height]
        };
        let on_screen = |v: &NSView| {
            let r = v.convertRect_toView(v.bounds(), None);
            let r = v.window().map_or(r, |w| w.convertRectToScreen(r));
            [r.origin.x, r.origin.y, r.size.width, r.size.height]
        };
        let page = self.active_page();
        let past = i.back.as_ref().map(|back| {
            let then = scene.then.as_ref();
            let past = then.and_then(|t| t.past.as_ref());
            serde_json::json!({
                "id": back.id,
                "after": back.after,
                "shown": [back.told["id"], back.told["after"]],
                "picture": i.image.borrow().as_ref().map(|(_, at)| {
                    [at.origin.x, at.origin.y, at.size.width, at.size.height]
                }),
                "mine": then.and_then(|t| t.mine),
                "mine_at": past.and_then(|p| p.mine).map(|(at, _)| at),
                "away": past.and_then(|p| p.away.as_ref()).map(|(_, name)| name),
                "fresh": then.map(|t| &t.fresh),
                "tag": [Some(&scene.tag.text), scene.tag.address.as_ref()],
                "tag_drawn": scene.tag_drawn.get(),
            })
        });
        serde_json::json!({
            "ready": i.panel.ready(),
            "tab": i.on.as_ref().map(|on| on.tab.0),
            "why": i.on.as_ref().and_then(|on| on.why),
            "past": past,
            "steps": i.steps.as_ref().map(|(rows, _)| rows.len()),
            "looks": i.found.is_some(),
            "took_ms": i.found.as_ref().map(|look| look.took.as_secs_f64() * 1000.0),
            // (While a step is shown the page waits to be looked at, however much it changes.)
            "resting": i.on.as_ref().is_none_or(|on| on.why.is_some())
                || !i.looking && (!i.again || i.back.is_some()),
            "hidden": i.seat.isHidden(),
            "catching": !i.catcher.isHidden(),
            "picking": i.picking,
            "hole": frame(&i.hole),
            "in_hole": page.as_ref().is_some_and(|p| {
                unsafe { p.webview().superview() }.is_some_and(|s| self.in_hole(&s))
            }),
            "glass": self.glass_tab.map(|t| t.0),
            "page_on_screen": page.as_ref().map(|p| on_screen(p.webview())),
            "hole_on_screen": on_screen(&i.catcher),
            "marks_on_screen": on_screen(&i.marks),
            "page_keys": page.as_ref().is_some_and(|p| self.first_responder_in(p.webview())),
            "panel_keys": self.first_responder_in(i.panel.view()),
            "frames": scene.frames(),
            "drawn": scene.drawn(),
            "hot": scene.hot,
            "pinned": scene.pinned,
            "touched": scene.touched.as_ref().map(|t| t.node),
            "touched_at": scene.touched_at.map(|(at, _)| at),
            "touched_drawn": scene.touched_drawn.get(),
            "xray": scene.xray,
            "lit": scene.lit(),
            "moving": scene.moving,
            "dark": scene.dark,
            "scale": scene.shown_at,
            "zoom": scene.zoom,
            "seen": [scene.seen.x, scene.seen.y, scene.seen.k],
        })
    }

    /// Where an element shows in the window, from its content's top left.
    pub fn inspected_place(&self, node: u32) -> Option<[f64; 4]> {
        let i = self.inspector.as_ref()?;
        let scene = i.scene.borrow();
        let [x, y, w, h] = scene.place(node)?;
        let ((left, top), (right, bottom)) = (scene.on_view(x, y), scene.on_view(x + w, y + h));
        let root = self.window.contentView()?;
        let r = i
            .catcher
            .convertRect_toView(ui::rect(left, top, right - left, bottom - top), Some(&root));
        let top = match root.isFlipped() {
            true => r.origin.y,
            false => root.bounds().size.height - r.origin.y - r.size.height,
        };
        Some([r.origin.x, top, r.size.width, r.size.height])
    }

    /// The pointer over the page at a point of it (its CSS pixels), or off it.
    pub fn inspector_point(&mut self, at: Option<(f64, f64)>) {
        self.point_at(at);
    }

    pub fn inspector_press(&mut self, x: f64, y: f64) {
        self.keep_at(x, y);
    }

    /// The pointer coming into each tracking area of the page's view and of the catcher over it, as AppKit tells it:
    /// whether the window takes the event before the area's owner hears it.
    pub fn inspector_enters(&mut self) -> Option<[Vec<bool>; 2]> {
        let page = self.active_page()?;
        let catcher = self.inspector.as_ref()?.catcher.clone();
        let mut taken = |v: &NSView| {
            v.trackingAreas()
                .iter()
                .filter_map(|area| {
                    let event = unsafe {
                        NSEvent::enterExitEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_trackingNumber_userData(
                            NSEventType::MouseEntered,
                            catcher.convertPoint_toView(objc2_foundation::NSPoint::new(5.0, 5.0), None),
                            NSEventModifierFlags::empty(),
                            0.0,
                            self.window.windowNumber(),
                            None,
                            0,
                            std::ptr::from_ref(&*area) as isize,
                            std::ptr::null_mut(),
                        )
                    }?;
                    // (An event made here may not lead to its area: then this says nothing.)
                    event
                        .trackingArea()
                        .is_some_and(|a| std::ptr::eq(&*a, &*area))
                        .then(|| self.watch_filter(&event))
                })
                .collect::<Vec<bool>>()
        };
        Some([taken(page.webview()), taken(&catcher)])
    }

    /// ⌥ held or let go of.
    pub fn inspector_option(&mut self, held: bool) {
        self.option_changed(NSEventModifierFlags::empty());
        if held {
            self.option_changed(NSEventModifierFlags::Option);
        }
    }

    pub fn inspector_eval(&self, js: &str, done: impl FnOnce(Result<String, String>) + 'static) {
        match &self.inspector {
            Some(i) => i.panel.eval(js, done),
            None => done(Err("the inspector is closed".into())),
        }
    }
}
