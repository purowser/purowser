//! Tab strip: one view per tab (favicon, title, close button), selection / hover / agent styling, accessibility.
//! The strip owns no model; the window passes it `TabVisual`s and receives `TabAction`s.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityRadioButtonRole, NSButton, NSColor, NSFont, NSImageScaling,
    NSImageView, NSTextField, NSView,
};
use objc2_foundation::NSString;
use pw_core::tabs::TabId;

use crate::ui::{self, Mouse, PwView, Target, colors, metrics};

#[derive(Debug, Clone, PartialEq)]
pub struct TabVisual {
    pub id: TabId,
    pub title: String,
    pub active: bool,
    pub agent: bool,
    pub loading: bool,
    /// Favicon cache key (host), if the page has one.
    pub favicon: Option<String>,
    /// `favicon::generation()`: the picture under the same key may be another one now.
    pub icons: u64,
    pub muted: bool,
    /// The page plays sound (a speaker shows; a click on it mutes).
    pub audible: bool,
    /// Shown as its icon only, at the start.
    pub pinned: bool,
    /// An agent's tab whose agent waits for the user (a request in the bar): an orange dot on its icon.
    pub needs_you: bool,
    /// Asleep (its page put away to free memory): its icon faded, a small "zzz" over its corner, until it is opened.
    pub asleep: bool,
}

/// A fill fade (docs/design.md, "Motion").
const FILL_FADE: f64 = 0.12;
/// How long after the pointer's event a fill change still counts as its own.
const USER_INPUT_WINDOW: std::time::Duration = std::time::Duration::from_millis(150);
/// A hairline between two quiet top tabs: how tall, and how far its top stands below the top of the tabs' row (its
/// middle level with the middle of the titles' capitals and the icons).
const HAIRLINE: f64 = 14.0;
const HAIRLINE_TOP: f64 = 8.0;
/// Motion of the top row (docs/design.md, "Motion"): tabs moving to their places, a tab coming in (from this far
/// beside its place), a tab going.
const SLIDE: f64 = 0.18;
const COME_IN_FROM: f64 = -18.0;
const GO: f64 = 0.10;
/// How long after a click on "+" or a tab's close button the tab it opens or closes still counts as the user's (a new
/// tab's page takes a moment to make).
const ACTION_WINDOW: std::time::Duration = std::time::Duration::from_secs(1);

/// What the user's pointer just asked of the strip itself.
#[derive(Clone, Copy, PartialEq)]
enum UserAction {
    Open,
    Close(TabId),
}

pub enum TabAction {
    Select(TabId),
    Close(TabId),
    New,
    /// Double-click on empty strip space (zoom the window).
    Zoom,
    /// Arrow keys while the strip has keyboard focus.
    Step(isize),
    /// Context menu actions.
    NewTabRight(TabId),
    Reload(TabId),
    Duplicate(TabId),
    ToggleMute(TabId),
    TogglePin(TabId),
    CloseOthers(TabId),
    CloseRight(TabId),
    ReopenClosed,
    /// Give a connected agent its own copy of this (human) tab: same history and sign-ins.
    ShareWithAgent(TabId, String),
    /// The pointer came onto a tab (`Some`), or left it or clicked (`None`): the hover card.
    Hover(Option<TabId>),
    /// A tab dragged to a new place (its index among all tabs; pinned tabs stay among the pinned).
    Move(TabId, usize),
    /// The tab menu's "Move Tab to New Window".
    MoveToNewWindow(TabId),
    /// A link (or text) dropped on the strip: open it in a new tab.
    OpenDropped(String),
    /// A tab dragged out of the strip and dropped at this screen point: onto another window's strip, or into a
    /// new window there.
    TearOff(TabId, objc2_foundation::NSPoint),
}

/// A tab being dragged along the strip. Positions are along the strip's axis, in layout space (where the first tab
/// starts at 0, before the leading room and the scroll).
struct Drag {
    id: TabId,
    from: usize,
    target: usize,
    /// Where on the tab the pointer took it.
    grab: f64,
    /// Where the pointer is.
    at: f64,
    /// The pointer is away from the strip (`TEAR_OFF` across it): dropped there, the tab leaves the window. The
    /// screen point it is at.
    off: Option<objc2_foundation::NSPoint>,
}

/// How far across the strip the pointer goes before a dragged tab is torn off.
const TEAR_OFF: f64 = 40.0;

/// How far the pointer moves before a press on a tab becomes a drag.
const DRAG_THRESHOLD: f64 = 4.0;

struct Item {
    view: Retained<PwView>,
    title: Retained<NSTextField>,
    icon: Retained<NSImageView>,
    muted: Retained<NSImageView>,
    /// The "zzz" of a tab asleep (`asleep`), over its icon's top trailing corner.
    sleep: Retained<NSImageView>,
    _close: Retained<PwView>,
    state: Rc<RefCell<TabVisual>>,
    hover: Rc<Cell<bool>>,
    /// The loading ring over the icon, while a human tab loads (removed when it stops).
    spinner: RefCell<Option<Retained<NSView>>>,
    /// The site's icon inside the ring, smaller, when it is known while the tab loads.
    ringed: RefCell<Option<Retained<NSImageView>>>,
    /// The attention dot on the icon's top trailing corner (`needs_you`).
    badge: Retained<PwView>,
    /// How far the icon view stands above its place (`PAW_RAISE` while it shows the paw).
    raise: Rc<Cell<f64>>,
}

pub struct TabStrip {
    pub view: Retained<PwView>,
    plus: Retained<NSButton>,
    /// The new tab button's round plate under the pointer.
    plus_plate: Retained<PwView>,
    _plus_target: Retained<Target>,
    items: RefCell<HashMap<TabId, Item>>,
    order: RefCell<Vec<TabId>>,
    leading: Cell<f64>,
    /// Where a column's first tab starts, under the title band.
    column_top: Cell<f64>,
    /// Horizontal scroll of the tabs when they don't fit.
    scroll: Cell<f64>,
    /// Strip layouts so far (test hooks: a change that moves no tab must not lay the strip out).
    layouts: Cell<u64>,
    /// Tabs in a column (side tabs) instead of a row.
    vertical: Rc<Cell<bool>>,
    /// A press on a tab (which, and where along the axis) until it ends or becomes a drag; the drag.
    press: Cell<Option<(TabId, f64)>>,
    drag: RefCell<Option<Drag>>,
    me: RefCell<std::rc::Weak<TabStrip>>,
    /// A column of icons alone (side tabs collapsed); the tab views read it when they lay out.
    rail: Rc<Cell<bool>>,
    /// The user scrolled the column since the active tab last changed: it no longer scrolls the active tab into view.
    wheeled: Cell<bool>,
    /// The active tab the column last kept in view.
    followed: Cell<Option<TabId>>,
    /// When the user's pointer last changed a tab (hover, click): fills that change right after it fade.
    user_input: Rc<Cell<Option<std::time::Instant>>>,
    handler: Rc<dyn Fn(TabAction)>,
    /// The hairlines of the top row, one per gap between two tabs, and the two tabs each one stands between.
    hairlines: RefCell<Vec<Hairline>>,
    hairline_pairs: RefCell<Vec<(TabId, TabId)>>,
    /// A tab the user's pointer just opened or closed ("+", a tab's close button, a middle click), and when.
    user_action: Rc<Cell<Option<(UserAction, std::time::Instant)>>>,
    /// The next layout moves the top row, and these tabs come in (the update that brings the user's open or close
    /// sets it; a drag moves it too).
    motion: RefCell<Option<Vec<TabId>>>,
}

/// A hairline between two tabs: shown or not, and whether its next change fades (the user's pointer caused it).
struct Hairline {
    view: Retained<PwView>,
    shown: Rc<Cell<bool>>,
    fade: Rc<Cell<bool>>,
}

impl TabStrip {
    pub fn new(mtm: MainThreadMarker, handler: impl Fn(TabAction) + 'static) -> Rc<Self> {
        let handler: Rc<dyn Fn(TabAction)> = Rc::new(handler);
        let view = PwView::new(mtm);
        view.set_moves_window(true);
        view.setAccessibilityElement(true);
        view.setAccessibilityRole(Some(unsafe { objc2_app_kit::NSAccessibilityTabGroupRole }));

        let h = handler.clone();
        let user_action: Rc<Cell<Option<(UserAction, std::time::Instant)>>> =
            Rc::new(Cell::new(None));
        let user_input: Rc<Cell<Option<std::time::Instant>>> = Rc::new(Cell::new(None));
        let (ua, ui_in) = (user_action.clone(), user_input.clone());
        let (plus, plus_target) =
            ui::icon_button(mtm, "plus", pw_i18n::TOOLBAR_NEW_TAB(), move || {
                let now = std::time::Instant::now();
                ua.set(Some((UserAction::Open, now)));
                ui_in.set(Some(now));
                h(TabAction::New)
            });
        // No bezel of its own: a round plate behind it comes up under the pointer (as the toolbar's buttons do).
        plus.setBordered(false);
        let plus_plate = ui::hover_plate(mtm, &plus, true);
        view.addSubview(&plus_plate);
        view.addSubview(&plus);

        let strip = Rc::new(Self {
            view,
            plus,
            plus_plate,
            _plus_target: plus_target,
            items: RefCell::new(HashMap::new()),
            order: RefCell::new(Vec::new()),
            leading: Cell::new(metrics::TRAFFIC_LIGHTS),
            column_top: Cell::new(metrics::TITLE_BAND),
            scroll: Cell::new(0.0),
            layouts: Cell::new(0),
            user_input,
            vertical: Rc::new(Cell::new(false)),
            press: Cell::new(None),
            drag: RefCell::new(None),
            me: RefCell::new(std::rc::Weak::new()),
            rail: Rc::new(Cell::new(false)),
            wheeled: Cell::new(false),
            followed: Cell::new(None),
            handler,
            hairlines: RefCell::new(Vec::new()),
            hairline_pairs: RefCell::new(Vec::new()),
            user_action,
            motion: RefCell::new(None),
        });
        *strip.me.borrow_mut() = Rc::downgrade(&strip);
        // A link or text dropped on the strip opens in a new tab.
        let h = strip.handler.clone();
        strip.view.on_drop(move |_, text| {
            h(TabAction::OpenDropped(text));
            true
        });
        let weak = Rc::downgrade(&strip);
        strip.view.on_layout(move |_| {
            if let Some(s) = weak.upgrade() {
                s.layout();
            }
        });
        // Keyboard: the strip is focusable (Tab key loop); ←/→ switch tabs (↑/↓ in a column). It draws no ring of its
        // own around the strip: the active tab shows where the keys go.
        let h = strip.handler.clone();
        let weak = Rc::downgrade(&strip);
        strip.view.on_keys(move |_, code| {
            let vertical = weak.upgrade().is_some_and(|s| s.vertical.get());
            let step = match (code, vertical) {
                (123, false) | (126, true) => -1,
                (124, false) | (125, true) => 1,
                _ => return false,
            };
            h(TabAction::Step(step));
            true
        });
        // The wheel scrolls a column that doesn't fit (a row keeps the active tab in view).
        let weak = Rc::downgrade(&strip);
        strip.view.on_scroll(move |_, dy| {
            let Some(s) = weak.upgrade() else {
                return false;
            };
            if !s.vertical.get() {
                return false;
            }
            s.scroll.set(s.scroll.get() - dy);
            s.wheeled.set(true);
            s.layout();
            true
        });
        let h = strip.handler.clone();
        strip.view.on_mouse(move |v, m| match m {
            Mouse::Down { clicks: 2 } => h(TabAction::Zoom),
            Mouse::Down { .. } => ui::move_window_from(v),
            _ => {}
        });
        strip
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks (and the engine host)
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// A tab's context menu, as a right click on it would build it.
    pub fn context_menu(&self, tab: TabId) -> Option<Retained<objc2_app_kit::NSMenu>> {
        self.items.borrow().get(&tab)?.view.context_menu()
    }

    /// Test hooks: where a tab's icon and title are drawn, measured on the tab drawn into a bitmap: the middle of
    /// the rows holding the icon's ink and of the rows holding the title's (points from the tab's top). With a title
    /// of capitals the second is the middle of its letters, which the eye levels the icon with.
    #[cfg(feature = "test-hooks")]
    pub fn ink_middles(&self, tab: TabId) -> Option<serde_json::Value> {
        let items = self.items.borrow();
        let item = items.get(&tab)?;
        let v = &item.view;
        let b = v.bounds();
        let rep = v.bitmapImageRepForCachingDisplayInRect(b)?;
        v.cacheDisplayInRect_toBitmapImageRep(b, &rep);
        let scale = rep.pixelsHigh() as f64 / b.size.height;
        let srgb = objc2_app_kit::NSColorSpace::sRGBColorSpace();
        let px = |x: isize, y: isize| -> [f64; 4] {
            rep.colorAtX_y(x, y)
                .and_then(|c| c.colorUsingColorSpace(&srgb))
                .map_or([0.0; 4], |c| {
                    [
                        c.redComponent(),
                        c.greenComponent(),
                        c.blueComponent(),
                        c.alphaComponent(),
                    ]
                })
        };
        // The rows of a column range whose pixels differ from that range's top row (the tab's own ground).
        let rows = |frame: objc2_foundation::NSRect| -> Option<f64> {
            let (x0, x1) = (
                (frame.origin.x * scale) as isize,
                ((frame.origin.x + frame.size.width) * scale) as isize,
            );
            let height = rep.pixelsHigh();
            let ground = px(x0, 1);
            let (mut top, mut bottom) = (None, None);
            for y in 2..height - 1 {
                let ink = (x0..x1).any(|x| {
                    let p = px(x, y);
                    (0..4).map(|i| (p[i] - ground[i]).abs()).fold(0.0, f64::max) > 0.2
                });
                if ink {
                    top.get_or_insert(y);
                    bottom = Some(y);
                }
            }
            Some((top? + bottom?) as f64 / 2.0 / scale)
        };
        let title = item.title.frame();
        Some(serde_json::json!({
            "icon": rows(item.icon.frame()),
            "title": rows(objc2_foundation::NSRect::new(
                title.origin,
                objc2_foundation::NSSize::new(title.size.width.min(40.0), title.size.height),
            )),
        }))
    }

    /// Test hooks: the pointer onto the new tab button (`true`) or off it, as its plate hears it.
    #[cfg(feature = "test-hooks")]
    pub fn hover_new_tab(&self, on: bool) {
        self.user_input.set(Some(std::time::Instant::now()));
        self.plus_plate
            .pretend_mouse(if on { Mouse::Entered } else { Mouse::Exited });
    }

    /// Test hooks: the new tab button (its frame in the strip, its plate's corner radius) and, for comparing, the
    /// vertical middle of the first tab's icon's place in the strip; and the hairlines that show.
    #[cfg(feature = "test-hooks")]
    pub fn new_tab_state(&self) -> serde_json::Value {
        let f = self.plus.frame();
        let radius: f64 = {
            let layer: Option<Retained<objc2::runtime::AnyObject>> =
                unsafe { objc2::msg_send![&*self.plus_plate, layer] };
            layer.map_or(-1.0, |l| unsafe { objc2::msg_send![&*l, cornerRadius] })
        };
        let icon_mid = self.order.borrow().first().and_then(|id| {
            let items = self.items.borrow();
            let item = items.get(id)?;
            let (tab, icon) = (item.view.frame(), item.icon.frame());
            // The icon's own place: a raised paw stands above it.
            Some(tab.origin.y + icon.origin.y + item.raise.get() + icon.size.height / 2.0)
        });
        let last_end = self.order.borrow().last().and_then(|id| {
            let f = self.items.borrow().get(id)?.view.frame();
            Some(f.origin.x + f.size.width)
        });
        let p = self.plus_plate.frame();
        serde_json::json!({
            // The plate is lit: the pointer is over the button, as the plate last heard.
            "plate_lit": self.plus_plate.pointer_in(),
            "frame": [f.origin.x, f.origin.y, f.size.width, f.size.height],
            "middle": f.origin.y + f.size.height / 2.0,
            "plate_radius": radius,
            "plate_frame": [p.origin.x, p.origin.y, p.size.width, p.size.height],
            "bordered": self.plus.isBordered(),
            "tab_icon_middle": icon_mid,
            "last_tab_end": last_end,
            "strip_height": self.view.bounds().size.height,
            // The hairlines that show between quiet tabs: each one's left edge and top.
            "hairlines": self.hairlines_shown(),
            // The strip's views: its tabs, its hairlines, "+" and its plate, and any tab still fading out.
            "views": self.view.subviews().len(),
            "tab_views": self.items.borrow().len(),
            "hairline_views": self.hairlines.borrow().len(),
        })
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// Shows `tab` as the pointer over it would (and no other), for test hooks.
    pub fn set_hovered(&self, tab: Option<TabId>) {
        self.user_input.set(Some(std::time::Instant::now()));
        self.hold_window(tab.is_some());
        for (id, item) in self.items.borrow().iter() {
            let hovered = Some(*id) == tab;
            if item.hover.get() != hovered {
                item.hover.set(hovered);
                item.view.setNeedsDisplay(true);
                item.view.resizeSubviewsWithOldSize(item.view.bounds().size);
            }
        }
        self.show_hairlines();
    }

    /// Holds the window still while the pointer is on a tab (`on_tab`), and lets it move again off the tabs. The window
    /// server moves a window from its title bar before the app sees the press, wherever a view there says it may
    /// (AppKit's own views inside a label or an image do, whatever their tab says): held, the press is the tab's. Off
    /// the tabs the server moves it as it always did (snapping, Spaces); the strip's empty part moves it by hand if
    /// it was left held (`move_window_from`).
    fn hold_window(&self, on_tab: bool) {
        if let Some(window) = self.view.window()
            && window.isMovable() == on_tab
        {
            window.setMovable(!on_tab);
        }
    }

    /// A tab's frame on screen (the hover card goes under it).
    pub fn tab_frame_on_screen(&self, tab: TabId) -> Option<objc2_foundation::NSRect> {
        let items = self.items.borrow();
        let view = &items.get(&tab)?.view;
        let window = view.window()?;
        Some(window.convertRectToScreen(view.convertRect_toView(view.bounds(), None)))
    }

    /// What a tab says, the key of the icon it shows, and whether it draws the picture now under that key (test
    /// hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn says(&self, tab: TabId) -> Option<(String, Option<String>, bool)> {
        let items = self.items.borrow();
        let item = items.get(&tab)?;
        let icon = item.state.borrow().favicon.clone();
        let now = icon.as_deref().and_then(crate::favicon::get);
        let drawn = now.is_some() && item.icon.image() == now;
        Some((item.title.stringValue().to_string(), icon, drawn))
    }

    /// Whether a tab shows the "zzz" of a tab asleep (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn sleep_icon(&self, tab: TabId) -> bool {
        self.items
            .borrow()
            .get(&tab)
            .is_some_and(|i| !i.sleep.isHidden())
    }

    /// A tab's speaker while it shows: "playing" or "muted", and its frame in the window (x, y from the top left, w,
    /// h) (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    /// Where the "+" is in its window, as `tab_frame` (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn plus_frame(&self) -> Option<[f64; 4]> {
        let window = self.plus.window()?;
        let r = self.plus.convertRect_toView(self.plus.bounds(), None);
        let h = window.contentView()?.bounds().size.height;
        Some([
            r.origin.x,
            h - r.origin.y - r.size.height,
            r.size.width,
            r.size.height,
        ])
    }

    /// Where `tab`'s close button is in its window, as `tab_frame` (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn close_frame(&self, tab: TabId) -> Option<[f64; 4]> {
        let items = self.items.borrow();
        let close = &items.get(&tab)?._close;
        let window = close.window()?;
        let r = close.convertRect_toView(close.bounds(), None);
        let h = window.contentView()?.bounds().size.height;
        Some([
            r.origin.x,
            h - r.origin.y - r.size.height,
            r.size.width,
            r.size.height,
        ])
    }

    /// Whether `tab`'s layer cuts what is drawn past its bounds, where the active top tab's feet are (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn clips(&self, tab: TabId) -> Option<bool> {
        let items = self.items.borrow();
        let layer: Option<Retained<objc2::runtime::AnyObject>> =
            unsafe { objc2::msg_send![&*items.get(&tab)?.view, layer] };
        layer.map(|l| unsafe { objc2::msg_send![&*l, masksToBounds] })
    }

    /// Where `tab` is in its window: x, y from the content's top, width, height (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn tab_frame(&self, tab: TabId) -> Option<[f64; 4]> {
        let items = self.items.borrow();
        let item = items.get(&tab)?;
        let window = item.view.window()?;
        let r = item.view.convertRect_toView(item.view.bounds(), None);
        let h = window.contentView()?.bounds().size.height;
        Some([
            r.origin.x,
            h - r.origin.y - r.size.height,
            r.size.width,
            r.size.height,
        ])
    }

    pub fn sound_icon(&self, tab: TabId) -> Option<(&'static str, [f64; 4])> {
        let items = self.items.borrow();
        let item = items.get(&tab)?;
        if item.muted.isHidden() {
            return None;
        }
        let window = item.view.window()?;
        let r = item.muted.convertRect_toView(item.muted.bounds(), None);
        let h = window.contentView()?.bounds().size.height;
        let kind = if item.state.borrow().muted {
            "muted"
        } else {
            "playing"
        };
        Some((
            kind,
            [
                r.origin.x,
                h - r.origin.y - r.size.height,
                r.size.width,
                r.size.height,
            ],
        ))
    }

    pub fn new_tab_button(&self) -> Retained<NSButton> {
        self.plus.clone()
    }

    /// Space reserved for the traffic lights (0 + inset in full screen).
    pub fn set_leading(&self, leading: f64) {
        self.leading.set(leading);
        self.layout();
    }

    /// Side tabs: where the first one starts, level with what is under the toolbar beside it.
    pub fn set_column_top(&self, top: f64) {
        self.column_top.set(top);
        self.layout();
    }

    /// The tabs' height changed (the bars' size in Settings): each is drawn again, at its new shape.
    pub fn redraw(&self) {
        for item in self.items.borrow().values() {
            item.view.resizeSubviewsWithOldSize(item.view.bounds().size);
            item.view.setNeedsDisplay(true);
        }
        self.view.setNeedsDisplay(true);
    }

    /// Side tabs: the tabs in a column under the title band (`rail`: icons alone), or back in a row.
    pub fn set_vertical(&self, vertical: bool, rail: bool) {
        let rail = vertical && rail;
        // Only the rail changed: lay out again here (a change of orientation does below).
        if self.rail.replace(rail) != rail && self.vertical.get() == vertical {
            self.layout();
            for item in self.items.borrow().values() {
                item.view.resizeSubviewsWithOldSize(item.view.bounds().size);
            }
        }
        if self.vertical.get() != vertical {
            self.vertical.set(vertical);
            self.scroll.set(0.0);
            self.wheeled.set(false);
            self.followed.set(None);
            let orientation = if vertical {
                objc2_app_kit::NSAccessibilityOrientation::Vertical
            } else {
                objc2_app_kit::NSAccessibilityOrientation::Horizontal
            };
            self.view.setAccessibilityOrientation(orientation);
            self.view.setNeedsDisplay(true);
            self.layout();
        }
    }

    /// Syncs the item views with the given tabs (in order). The strip is laid out again only when a tab's place
    /// can change: tabs added, removed or reordered, or a pinned or active flag changed (the active tab is kept in
    /// view). A title, loading or favicon change redraws that tab alone; it runs on every page update.
    pub fn update(&self, mtm: MainThreadMarker, tabs: &[TabVisual]) {
        let mut items = self.items.borrow_mut();
        let wanted: Vec<TabId> = tabs.iter().map(|t| t.id).collect();
        let mut moved = *self.order.borrow() != wanted;
        // The user's own open or close moves the top row; anything else (an agent's, a key's, the page's) snaps.
        let asked = self
            .user_action
            .get()
            .filter(|(_, at)| at.elapsed() < ACTION_WINDOW)
            .map(|(a, _)| a);
        // Asked only after the user's own click: an agent's changes pay nothing for it.
        let moves = asked.is_some() && !self.vertical.get() && ui::motion_allowed();
        let closing = match asked {
            Some(UserAction::Close(id))
                if moves && items.contains_key(&id) && !wanted.contains(&id) =>
            {
                Some(id)
            }
            _ => None,
        };
        let added: Vec<TabId> = if moves && asked == Some(UserAction::Open) {
            wanted
                .iter()
                .filter(|id| !items.contains_key(id))
                .copied()
                .collect()
        } else {
            Vec::new()
        };
        let opening = !added.is_empty();
        items.retain(|id, item| {
            let keep = wanted.contains(id);
            if !keep {
                if Some(*id) == closing {
                    // It fades where it stands while the others close the gap; it takes no clicks meanwhile.
                    item.view.set_passthrough(true);
                    item.view.setAccessibilityElement(false);
                    ui::fade_out_and_remove(&item.view, GO);
                } else {
                    item.view.removeFromSuperview();
                }
            }
            keep
        });
        if opening || closing.is_some() {
            self.user_action.set(None);
            *self.motion.borrow_mut() = Some(if opening { added } else { Vec::new() });
        }
        for t in tabs {
            match items.get(&t.id) {
                Some(item) => {
                    if *item.state.borrow() != *t {
                        let old = item.state.replace(t.clone());
                        moved |= old.pinned != t.pinned || old.active != t.active;
                        apply(item, t);
                        // The speaker or the moon came or went: this tab lays out again (its title's room), the
                        // strip doesn't.
                        if (old.muted || old.audible) != (t.muted || t.audible) {
                            item.view.resizeSubviewsWithOldSize(item.view.bounds().size);
                        }
                    }
                }
                None => {
                    let item = self.make_item(mtm, t);
                    self.view.addSubview(&item.view);
                    items.insert(t.id, item);
                    moved = true;
                }
            }
        }
        drop(items);
        *self.order.borrow_mut() = wanted;
        if moved {
            self.layout();
        }
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    pub fn layout_count(&self) -> u64 {
        self.layouts.get()
    }

    fn make_item(&self, mtm: MainThreadMarker, t: &TabVisual) -> Item {
        let state = Rc::new(RefCell::new(t.clone()));
        let hover = Rc::new(Cell::new(false));
        let view = PwView::new(mtm);
        // A press anywhere on it (its title, its icon) is the tab's: a drag moves the tab, never the window.
        view.set_owns_presses(true);

        // The fill is the layer's color, not drawing: a tab holds no bitmap of its size. A change the user's pointer
        // just caused (hover, a click) fades in; everything else, agents' changes included, snaps.
        let (s, hv, user) = (state.clone(), hover.clone(), self.user_input.clone());
        let vertical = self.vertical.clone();
        // In the top row the fill is a shape under the tab's contents: the active tab's outline runs into the sheet
        // below it (its lower corners curve outward, past the tab's own bounds), the others get a soft plate under
        // the pointer.
        let shape: Rc<RefCell<Option<Retained<objc2::runtime::AnyObject>>>> =
            Rc::new(RefCell::new(None));
        view.on_layer(move |v, l| {
            let by_user =
                user.get().is_some_and(|t| t.elapsed() < USER_INPUT_WINDOW) && ui::motion_allowed();
            if !vertical.get() {
                ui::style_layer(l, None, None, 0.0);
                // The active tab's feet are past the tab's bounds: a layer that was a column's row cuts at them
                // until told not to.
                let _: () = unsafe { objc2::msg_send![l, setMasksToBounds: false] };
                let st = s.borrow();
                let size = v.bounds().size;
                let (path, fill) = if st.active {
                    (joined_outline(size), colors::sheet())
                } else {
                    let fill = if hv.get() {
                        colors::fill_hover()
                    } else {
                        NSColor::clearColor()
                    };
                    (plate_outline(size), fill)
                };
                let mut slot = shape.borrow_mut();
                if slot.is_none() {
                    *slot = ui::shape_sublayer(l);
                }
                if let Some(shape) = slot.as_ref() {
                    ui::set_shape(shape, &path, &fill, by_user.then_some(FILL_FADE));
                }
                return;
            }
            // A column's rows: the layer's own fill, and no shape.
            if let Some(shape) = shape.borrow_mut().take() {
                let _: () = unsafe { objc2::msg_send![&*shape, removeFromSuperlayer] };
            }
            if by_user {
                ui::fade_background(l, FILL_FADE);
            }
            // The active row is a plate in the sheet's color, an agent's too (its bar and icon say whose it is);
            // with Increase Contrast it gets the border as well, as the sheet is close to the strip's color.
            let st = s.borrow();
            let fill = if st.active {
                Some(colors::sheet())
            } else if hv.get() {
                Some(colors::fill_hover())
            } else {
                None
            };
            let border = colors::border();
            let outline = (st.active && colors::high_contrast()).then_some((&*border, 1.0));
            ui::style_layer(l, fill.as_deref(), outline, metrics::TAB_RADIUS);
        });
        // Agent marker: a short bar on the leading edge.
        let marker = PwView::new(mtm);
        marker.on_layer(|_, l| ui::style_layer(l, Some(&colors::agent()), None, 1.25));
        view.addSubview(&marker);

        let icon = ui::image_view(mtm, None);
        icon.setImageScaling(NSImageScaling::ScaleProportionallyDown);
        // Passive: a press on it is the tab's, and so is the say on whether the window moves from there (never).
        let title = ui::passive_label(mtm, "", 12.5);
        let h = self.handler.clone();
        let id = t.id;
        let (ua, ui_in) = (self.user_action.clone(), self.user_input.clone());
        let close = ui::circle_button(mtm, "xmark", pw_i18n::TAB_CLOSE(), 9.0, move || {
            let now = std::time::Instant::now();
            ua.set(Some((UserAction::Close(id), now)));
            ui_in.set(Some(now));
            h(TabAction::Close(id))
        });
        view.addSubview(&icon);
        view.addSubview(&title);
        view.addSubview(&close);
        // The speaker: sound playing, or muted (`apply` picks the symbol); a click on it mutes or unmutes.
        let muted = ui::passive_image_view(
            mtm,
            ui::symbol("speaker.slash.fill", pw_i18n::TAB_MUTED()).as_deref(),
        );
        muted.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        muted.setHidden(true);
        view.addSubview(&muted);
        let muted_l = muted.clone();
        // The "zzz" of a tab asleep: over the icon's corner, taking none of the title's room.
        let sleep = ui::passive_image_view(
            mtm,
            ui::symbol("zzz", pw_i18n::TAB_CARD_SLEEPING()).as_deref(),
        );
        sleep.setImageScaling(objc2_app_kit::NSImageScaling::ScaleProportionallyUpOrDown);
        sleep.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        sleep.setToolTip(Some(&NSString::from_str(pw_i18n::TAB_CARD_SLEEPING())));
        sleep.setHidden(true);
        view.addSubview(&sleep);
        let sleep_l = sleep.clone();
        // The attention dot: orange, ringed in the strip's background so it reads over any icon.
        let badge = PwView::new(mtm);
        badge.on_layer(|_, l| {
            let ring = NSColor::windowBackgroundColor();
            ui::style_layer(l, Some(&colors::attention()), Some((&ring, 1.5)), 4.5);
        });
        badge.setHidden(!t.needs_you);
        badge.set_passthrough(true);
        view.addSubview(&badge);
        let badge_l = badge.clone();
        let raise = Rc::new(Cell::new(0.0));
        let raise_l = raise.clone();

        let (icon_l, title_l, close_l, s_l, hv_l, marker_l) = (
            icon.clone(),
            title.clone(),
            close.clone(),
            state.clone(),
            hover.clone(),
            marker.clone(),
        );
        let rail = self.rail.clone();
        view.on_layout(move |v| {
            let b = v.bounds();
            let st = s_l.borrow();
            marker_l.setHidden(!st.agent);
            marker_l.setFrame(ui::rect(3.0, 7.0, 2.5, b.size.height - 14.0));
            // On the icon's top trailing corner, wherever the icon is.
            let place_badge = |icon: objc2_foundation::NSRect| {
                badge_l.setFrame(ui::rect(
                    icon.origin.x + icon.size.width - 5.0,
                    icon.origin.y - 3.0,
                    9.0,
                    9.0,
                ));
                // The "zzz" in the same corner, a little larger, rising from the icon.
                sleep_l.setFrame(ui::rect(
                    icon.origin.x + icon.size.width - 4.0,
                    icon.origin.y - 5.0,
                    10.0,
                    10.0,
                ));
            };
            // A pinned tab in the top row, and every tab in a collapsed column: the icon alone. A pinned tab in a
            // full column keeps its title (it has the room) without a close button.
            if rail.get() || (st.pinned && b.size.width <= metrics::TAB_PINNED) {
                // The icon alone, centred; closing is in the menu (and ⌘W, middle click).
                icon_l.setFrame(ui::rect(
                    (b.size.width - 16.0) / 2.0,
                    (b.size.height - 16.0) / 2.0 - raise_l.get(),
                    16.0,
                    16.0,
                ));
                place_badge(icon_l.frame());
                title_l.setHidden(true);
                close_l.setHidden(true);
                muted_l.setHidden(true);
                return;
            }
            title_l.setHidden(false);
            let left = if st.agent { 10.0 } else { 8.0 };
            icon_l.setFrame(ui::rect(
                left,
                (b.size.height - 16.0) / 2.0 - raise_l.get(),
                16.0,
                16.0,
            ));
            place_badge(icon_l.frame());
            let show_close = !st.pinned && (st.active || hv_l.get());
            close_l.setHidden(!show_close);
            close_l.setFrame(ui::rect(
                b.size.width - 26.0,
                (b.size.height - 20.0) / 2.0,
                20.0,
                20.0,
            ));
            close_l.relayout();
            // The close button's room is kept on every tab, so a title never
            // re-truncates when the button appears on hover.
            let mut right = 28.0;
            // Shown again after a collapsed column, which hides it.
            muted_l.setHidden(!(st.muted || st.audible));
            if st.muted || st.audible {
                muted_l.setFrame(ui::rect(
                    b.size.width - right - 17.0,
                    (b.size.height - 13.0) / 2.0,
                    17.0,
                    13.0,
                ));
                right += 21.0;
            }
            title_l.setFrame(ui::rect(
                left + 22.0,
                (b.size.height - 16.0) / 2.0,
                b.size.width - left - 22.0 - right,
                16.0,
            ));
        });

        let h = self.handler.clone();
        let hv_m = hover.clone();
        let user = self.user_input.clone();
        let ua_m = self.user_action.clone();
        let sound = muted.clone();
        let me = self.me.borrow().clone();
        let me_up = me.clone();
        view.on_mouse(move |v, m| match m {
            Mouse::Down { .. } => {
                user.set(Some(std::time::Instant::now()));
                h(TabAction::Hover(None));
                if hits(&sound) {
                    h(TabAction::ToggleMute(id));
                } else {
                    h(TabAction::Select(id));
                    // It may become a drag: follow the press until the button comes up.
                    if let Some(s) = me.upgrade() {
                        s.press.set(s.pointer_axis().map(|at| (id, at)));
                        s.track_press(id);
                    }
                }
            }
            Mouse::OtherUp => {
                let now = std::time::Instant::now();
                ua_m.set(Some((UserAction::Close(id), now)));
                user.set(Some(now));
                h(TabAction::Close(id))
            }
            Mouse::Entered | Mouse::Exited => {
                let entered = m == Mouse::Entered;
                user.set(Some(std::time::Instant::now()));
                hv_m.set(entered);
                v.setNeedsDisplay(true);
                v.resizeSubviewsWithOldSize(v.bounds().size);
                if let Some(s) = me.upgrade() {
                    s.hold_window(entered);
                    s.show_hairlines();
                }
                h(TabAction::Hover(entered.then_some(id)));
            }
            Mouse::Up => {
                if let Some(s) = me_up.upgrade() {
                    s.end_drag();
                }
            }
        });
        let h = self.handler.clone();
        view.on_press(move || h(TabAction::Select(id)));
        let (h, st, mtm2) = (self.handler.clone(), state.clone(), mtm);
        view.on_context_menu(move || {
            let menu = objc2_app_kit::NSMenu::new(mtm2);
            let (muted, pinned, agent) = {
                let s = st.borrow();
                (s.muted, s.pinned, s.agent)
            };
            let entries: [Option<(&str, TabAction)>; 10] = [
                Some((
                    pw_i18n::TAB_MENU_NEW_TAB_RIGHT(),
                    TabAction::NewTabRight(id),
                )),
                None,
                Some((pw_i18n::TAB_MENU_RELOAD(), TabAction::Reload(id))),
                Some((pw_i18n::TAB_MENU_DUPLICATE(), TabAction::Duplicate(id))),
                Some((
                    if muted {
                        pw_i18n::TAB_MENU_UNMUTE()
                    } else {
                        pw_i18n::TAB_MENU_MUTE()
                    },
                    TabAction::ToggleMute(id),
                )),
                None,
                Some((pw_i18n::TAB_MENU_CLOSE(), TabAction::Close(id))),
                Some((pw_i18n::TAB_MENU_CLOSE_OTHERS(), TabAction::CloseOthers(id))),
                Some((pw_i18n::TAB_MENU_CLOSE_RIGHT(), TabAction::CloseRight(id))),
                Some((pw_i18n::TAB_MENU_REOPEN(), TabAction::ReopenClosed)),
            ];
            // Copies for connected agents, on the user's own tabs only.
            let agents = if agent {
                Vec::new()
            } else {
                crate::control::connected_agents()
            };
            let mut entries: Vec<Option<(String, TabAction)>> = entries
                .into_iter()
                .map(|e| e.map(|(t, a)| (t.to_string(), a)))
                .collect();
            if !agent {
                let title = if pinned {
                    pw_i18n::TAB_MENU_UNPIN()
                } else {
                    pw_i18n::TAB_MENU_PIN()
                };
                entries.insert(4, Some((title.to_string(), TabAction::TogglePin(id))));
            }
            // The user's own tabs move to a window of their own (history and scroll kept).
            if !agent
                && let Some(at) = entries
                    .iter()
                    .position(|e| matches!(e, Some((_, TabAction::Duplicate(_)))))
            {
                entries.insert(
                    at + 1,
                    Some((
                        pw_i18n::TAB_MENU_MOVE_TO_NEW_WINDOW().to_string(),
                        TabAction::MoveToNewWindow(id),
                    )),
                );
            }
            if !agents.is_empty() {
                entries.insert(5, None);
                for (i, agent) in agents.into_iter().take(5).enumerate() {
                    let title =
                        pw_i18n::fill(pw_i18n::TAB_MENU_SHARE_WITH_AGENT(), &[("agent", &agent)]);
                    entries.insert(6 + i, Some((title, TabAction::ShareWithAgent(id, agent))));
                }
            }
            for entry in entries {
                match entry {
                    None => menu.addItem(&objc2_app_kit::NSMenuItem::separatorItem(mtm2)),
                    Some((title, action)) => {
                        let h = h.clone();
                        let action = std::cell::Cell::new(Some(action));
                        menu.addItem(&ui::menu_item(mtm2, &title, move || {
                            if let Some(a) = action.take() {
                                h(a);
                            }
                        }));
                    }
                }
            }
            menu
        });

        let item = Item {
            view,
            title,
            icon,
            muted,
            sleep,
            _close: close,
            state,
            hover,
            spinner: RefCell::new(None),
            ringed: RefCell::new(None),
            badge,
            raise,
        };
        apply(&item, t);
        item
    }

    fn layout(&self) {
        self.layouts.set(self.layouts.get() + 1);
        let motion = self.motion.borrow_mut().take();
        if self.vertical.get() {
            self.layout_column();
            return self.show_hairlines();
        }
        // Where the tabs and "+" stand now, when this layout is to move them: the user's open or close, or a drag.
        let moves = (motion.is_some() || self.drag.borrow().is_some()) && ui::motion_allowed();
        let before: HashMap<TabId, f64> = if moves {
            self.items
                .borrow()
                .iter()
                .map(|(id, item)| (*id, item.view.frame().origin.x))
                .collect()
        } else {
            HashMap::new()
        };
        let plus_before = self.plus.frame().origin.x;
        let b = self.view.bounds();
        let order = self.order.borrow();
        let items = self.items.borrow();
        let pinned = order
            .iter()
            .take_while(|id| items.get(id).is_some_and(|i| i.state.borrow().pinned))
            .count();
        let pinned_w = pinned as f64 * (metrics::TAB_PINNED + metrics::TAB_GAP);
        let n = (order.len() - pinned).max(1) as f64;
        let leading = self.leading.get();
        let plus_w = metrics::ICON_BUTTON;
        // After the last tab, the gap between tabs. The active tab's foot curves out into it only at the strip's
        // bottom edge, below the round plate.
        let plus_gap = metrics::TAB_GAP;
        let avail = (b.size.width - leading - plus_w - plus_gap - metrics::TAB_GAP - 8.0).max(0.0);
        let rest = (avail - pinned_w).max(0.0);
        let w = ((rest - metrics::TAB_GAP * (n - 1.0)) / n)
            .clamp(metrics::TAB_MIN.min(rest), metrics::TAB_MAX);
        let step = w + metrics::TAB_GAP;
        // Where the i-th tab starts and how wide it is: pinned ones first, at their fixed width.
        let place = |i: usize| -> (f64, f64) {
            if i < pinned {
                (
                    i as f64 * (metrics::TAB_PINNED + metrics::TAB_GAP),
                    metrics::TAB_PINNED,
                )
            } else {
                (pinned_w + (i - pinned) as f64 * step, w)
            }
        };
        let total = if order.is_empty() {
            0.0
        } else {
            let (x, w) = place(order.len() - 1);
            x + w
        };
        // A tab being dragged: the others make room where it would land.
        let order = self.drag_order(&order, pinned, |i| {
            let (x, w) = place(i);
            (x + w / 2.0, w)
        });
        // Overflow: scroll the strip so the active tab stays fully visible; "+" stays pinned at the end.
        let active = order
            .iter()
            .position(|id| items.get(id).is_some_and(|i| i.state.borrow().active))
            .unwrap_or(0);
        let offset = if total <= avail {
            0.0
        } else {
            let mut o = self.scroll.get();
            let (x, aw) = place(active);
            let (left, right) = (x, x + aw);
            if left < o {
                o = left;
            } else if right > o + avail {
                o = right - avail;
            }
            o.clamp(0.0, total - avail)
        };
        self.scroll.set(offset);
        // Standing on the sheet: no gap under the tabs.
        let tab_h = metrics::bars().tab_joined;
        let y = b.size.height - tab_h;
        for (i, id) in order.iter().enumerate() {
            if let Some(item) = items.get(id) {
                let (px, w) = place(i);
                let x = leading + px - offset;
                item.view.setFrame(ui::rect(x, y, w, tab_h));
                item.view
                    .setHidden(x < leading - 1.0 || x + w > leading + avail + 1.0);
                item.view.resizeSubviewsWithOldSize(item.view.bounds().size);
            }
        }
        // The dragged tab follows the pointer, within the strip.
        if let Some(d) = self.drag.borrow().as_ref()
            && let Some(item) = items.get(&d.id)
        {
            let f = item.view.frame();
            let x = (d.at - d.grab).clamp(0.0, (total - f.size.width).max(0.0));
            item.view.setFrameOrigin(objc2_foundation::NSPoint::new(
                leading + x - offset,
                f.origin.y,
            ));
            item.view.setHidden(false);
        }
        // Level with the tabs' icons and titles: centred on the tabs' row, not on the strip above it.
        let plus_x = leading + total.min(avail) + plus_gap;
        self.place_plus(ui::rect(
            plus_x,
            b.size.height - tab_h + (tab_h - plus_w) / 2.0,
            plus_w,
            plus_w,
        ));
        // A hairline in the middle of each gap between two tabs (none after the last: "+" follows it), on whole
        // pixels at 2x.
        // Only between tabs in view: a strip of 200 tabs keeps as many hairlines as it shows gaps, not 199.
        let shown = |id: &TabId| items.get(id).is_some_and(|i| !i.view.isHidden());
        let (pairs, frames): (Vec<(TabId, TabId)>, Vec<objc2_foundation::NSRect>) = order
            .windows(2)
            .enumerate()
            .filter(|(_, w)| shown(&w[0]) && shown(&w[1]))
            .map(|(i, w)| {
                let (px, width) = place(i);
                let x = leading + px - offset + width + (metrics::TAB_GAP - 1.0) / 2.0;
                (
                    (w[0], w[1]),
                    ui::rect((x * 2.0).round() / 2.0, y + HAIRLINE_TOP, 1.0, HAIRLINE),
                )
            })
            .unzip();
        drop(items);
        self.place_hairlines(pairs, &frames);
        if moves {
            self.move_to_places(&before, plus_before, &motion.unwrap_or_default());
        }
    }

    /// After a layout that moves the top row: each tab that changed place slides there from where it showed, a tab
    /// the user opened comes in, and "+" and the hairlines go with the tabs. The frames are already final; only the
    /// layers' transforms and opacity move (Core Animation runs it). The tab being dragged follows the pointer.
    fn move_to_places(&self, before: &HashMap<TabId, f64>, plus_before: f64, coming: &[TabId]) {
        let layer = |v: &NSView| -> Option<Retained<objc2::runtime::AnyObject>> {
            unsafe { objc2::msg_send![v, layer] }
        };
        let dragged = self.drag.borrow().as_ref().map(|d| d.id);
        let items = self.items.borrow();
        let mut moved: HashMap<TabId, f64> = HashMap::new();
        for (id, item) in items.iter() {
            if Some(*id) == dragged || item.view.isHidden() {
                continue;
            }
            let Some(l) = layer(&item.view) else { continue };
            if coming.contains(id) {
                ui::appear(&l, COME_IN_FROM, SLIDE);
            } else if let Some(was) = before.get(id) {
                let dx = was - item.view.frame().origin.x;
                if dx.abs() >= 0.5 {
                    ui::slide_from(&l, dx, SLIDE);
                    moved.insert(*id, dx);
                }
            }
        }
        let dx = plus_before - self.plus.frame().origin.x;
        if dx.abs() >= 0.5 {
            for v in [&*self.plus as &NSView, &self.plus_plate] {
                if let Some(l) = layer(v) {
                    ui::slide_from(&l, dx, SLIDE);
                }
            }
        }
        // A hairline goes with the tab before it.
        let pairs = self.hairline_pairs.borrow();
        for (line, (left, _)) in self.hairlines.borrow().iter().zip(pairs.iter()) {
            if let (Some(dx), Some(l)) = (moved.get(left), layer(&line.view)) {
                ui::slide_from(&l, *dx, SLIDE);
            }
        }
    }

    /// Gives the hairlines their places (making more when there are more gaps), then shows the right ones.
    fn place_hairlines(&self, pairs: Vec<(TabId, TabId)>, frames: &[objc2_foundation::NSRect]) {
        let mut lines = self.hairlines.borrow_mut();
        while lines.len() < frames.len() {
            let mtm = objc2::MainThreadOnly::mtm(&*self.view);
            let view = PwView::new(mtm);
            view.set_passthrough(true);
            let (shown, fade) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(false)));
            let (s, f) = (shown.clone(), fade.clone());
            view.on_layer(move |_, l| {
                if f.take() {
                    ui::fade_background(l, FILL_FADE);
                }
                let color = s.get().then(colors::hairline);
                ui::style_layer(l, color.as_deref(), None, 0.0);
            });
            // Under the tabs: a dragged tab passes over them.
            self.view.addSubview_positioned_relativeTo(
                &view,
                objc2_app_kit::NSWindowOrderingMode::Below,
                None,
            );
            lines.push(Hairline { view, shown, fade });
        }
        for (line, frame) in lines.iter().zip(frames) {
            line.view.setFrame(*frame);
        }
        drop(lines);
        *self.hairline_pairs.borrow_mut() = pairs;
        self.show_hairlines();
    }

    /// Which hairlines show: one between two quiet top tabs. None beside the active tab, the one under the pointer or
    /// the one being dragged, none before an agent's tab (its bar divides already), none between two pinned tabs,
    /// none beside a tab scrolled out of the strip, none in a column. A change the user's pointer just caused fades,
    /// as a tab's fill does; any other snaps.
    fn show_hairlines(&self) {
        let items = self.items.borrow();
        let pairs = self.hairline_pairs.borrow();
        let dragged = self.drag.borrow().as_ref().map(|d| d.id);
        let top_row = !self.vertical.get();
        let by_user = self
            .user_input
            .get()
            .is_some_and(|t| t.elapsed() < USER_INPUT_WINDOW)
            && ui::motion_allowed();
        let quiet = |id: &TabId| {
            items.get(id).is_some_and(|i| {
                !i.state.borrow().active
                    && !i.hover.get()
                    && Some(*id) != dragged
                    && !i.view.isHidden()
            })
        };
        let state = |id: &TabId, f: fn(&TabVisual) -> bool| {
            items.get(id).is_some_and(|i| f(&i.state.borrow()))
        };
        for (i, line) in self.hairlines.borrow().iter().enumerate() {
            let show = top_row
                && pairs.get(i).is_some_and(|(a, b)| {
                    quiet(a)
                        && quiet(b)
                        && !state(b, |s| s.agent)
                        && !(state(a, |s| s.pinned) && state(b, |s| s.pinned))
                });
            if line.shown.replace(show) != show {
                line.fade.set(by_user);
                line.view.setNeedsDisplay(true);
            }
        }
    }

    /// Test hooks: a tab's close button (pressing it is a click's action).
    #[cfg(feature = "test-hooks")]
    pub fn close_button(&self, tab: TabId) -> Option<Retained<PwView>> {
        self.items.borrow().get(&tab).map(|i| i._close.clone())
    }

    /// Test hooks: the hairlines that show, as the left edge and top of each in the strip.
    #[cfg(feature = "test-hooks")]
    pub fn hairlines_shown(&self) -> Vec<[f64; 2]> {
        self.hairlines
            .borrow()
            .iter()
            .filter(|l| l.shown.get())
            .map(|l| {
                let f = l.view.frame();
                [f.origin.x, f.origin.y]
            })
            .collect()
    }
}

impl TabStrip {
    /// Side tabs: one row per tab, as tall as a tab in the top strip, under the title band (the traffic lights'
    /// row) and inside the content inset; "+" follows the last tab. The column scrolls to keep the active tab in view.
    fn layout_column(&self) {
        let b = self.view.bounds();
        let order = self.order.borrow();
        let items = self.items.borrow();
        let inset = metrics::CONTENT_INSET;
        let top = self.column_top.get();
        let width = b.size.width - 2.0 * inset;
        let step = metrics::TAB_HEIGHT + metrics::TAB_GAP;
        let plus = metrics::ICON_BUTTON;
        let avail = (b.size.height - top - plus - 2.0 * metrics::TAB_GAP - inset).max(0.0);
        let total = order.len() as f64 * step;
        let pinned = order
            .iter()
            .take_while(|id| items.get(id).is_some_and(|i| i.state.borrow().pinned))
            .count();
        // A tab being dragged: the others make room where it would land.
        let order = self.drag_order(&order, pinned, |i| {
            (
                i as f64 * step + metrics::TAB_HEIGHT / 2.0,
                metrics::TAB_HEIGHT,
            )
        });
        let active = order
            .iter()
            .position(|id| items.get(id).is_some_and(|i| i.state.borrow().active))
            .unwrap_or(0);
        // A new active tab is scrolled into view; until then the wheel's position stays.
        let active_id = order.get(active).copied();
        if self.followed.replace(active_id) != active_id {
            self.wheeled.set(false);
        }
        let offset = if total <= avail {
            0.0
        } else {
            let mut o = self.scroll.get();
            let (y0, y1) = (
                active as f64 * step,
                active as f64 * step + metrics::TAB_HEIGHT,
            );
            if self.wheeled.get() {
                // Where the wheel left it.
            } else if y0 < o {
                o = y0;
            } else if y1 > o + avail {
                o = y1 - avail;
            }
            o.clamp(0.0, total - avail)
        };
        self.scroll.set(offset);
        for (i, id) in order.iter().enumerate() {
            if let Some(item) = items.get(id) {
                let y = top + i as f64 * step - offset;
                item.view
                    .setFrame(ui::rect(inset, y, width, metrics::TAB_HEIGHT));
                item.view
                    .setHidden(y < top - 1.0 || y + metrics::TAB_HEIGHT > top + avail + 1.0);
                item.view.resizeSubviewsWithOldSize(item.view.bounds().size);
            }
        }
        // The dragged tab follows the pointer, within the column.
        if let Some(d) = self.drag.borrow().as_ref()
            && let Some(item) = items.get(&d.id)
        {
            let y = (d.at - d.grab).clamp(0.0, (total - step).max(0.0));
            item.view
                .setFrameOrigin(objc2_foundation::NSPoint::new(inset, top + y - offset));
            item.view.setHidden(false);
        }
        let plus_x = if self.rail.get() {
            (b.size.width - plus) / 2.0
        } else {
            inset
        };
        self.place_plus(ui::rect(
            plus_x,
            top + total.min(avail) + metrics::TAB_GAP,
            plus,
            plus,
        ));
    }

    /// The new tab button and its plate, together.
    fn place_plus(&self, frame: objc2_foundation::NSRect) {
        self.plus.setFrame(frame);
        self.plus_plate.setFrame(frame);
        self.plus_plate.setHidden(self.plus.isHidden());
    }
}

impl TabStrip {
    /// Where the pointer is along the strip's axis, in layout space (from the app's current mouse event).
    fn pointer_axis(&self) -> Option<f64> {
        let event = objc2_app_kit::NSApplication::sharedApplication(objc2::MainThreadOnly::mtm(
            &*self.view,
        ))
        .currentEvent()?;
        let p = self
            .view
            .convertPoint_fromView(event.locationInWindow(), None);
        Some(self.to_layout(p.x, p.y))
    }

    /// A point in the strip's view, along its axis in layout space.
    fn to_layout(&self, x: f64, y: f64) -> f64 {
        if self.vertical.get() {
            y - self.column_top.get() + self.scroll.get()
        } else {
            x - self.leading.get() + self.scroll.get()
        }
    }

    /// The order to lay out: as it is, or with the dragged tab moved to the slot nearest the pointer (pinned tabs stay
    /// among the pinned, the others after them). `slot(i)` gives the i-th slot's centre and size along the axis.
    fn drag_order(
        &self,
        order: &[TabId],
        pinned: usize,
        slot: impl Fn(usize) -> (f64, f64),
    ) -> Vec<TabId> {
        let mut drag = self.drag.borrow_mut();
        let Some(d) = drag.as_mut() else {
            return order.to_vec();
        };
        let Some(from) = order.iter().position(|id| *id == d.id) else {
            return order.to_vec();
        };
        let (lo, hi) = if from < pinned {
            (0, pinned.saturating_sub(1))
        } else {
            (pinned, order.len().saturating_sub(1))
        };
        let center = d.at - d.grab + slot(from).1 / 2.0;
        d.target = (lo..=hi)
            .min_by(|a, b| {
                (slot(*a).0 - center)
                    .abs()
                    .total_cmp(&(slot(*b).0 - center).abs())
            })
            .unwrap_or(from);
        let mut v = order.to_vec();
        let id = v.remove(from);
        v.insert(d.target, id);
        v
    }

    /// Follows a press on `id` until the button comes up (AppKit's tracking loop: the moves and the release come here
    /// wherever the pointer goes, over other tabs or out of the strip).
    fn track_press(&self, id: TabId) {
        use objc2_app_kit::{NSEventMask, NSEventType};
        let Some(window) = self.view.window() else {
            return;
        };
        loop {
            let Some(e) = window
                .nextEventMatchingMask(NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp)
            else {
                break;
            };
            let p = self.view.convertPoint_fromView(e.locationInWindow(), None);
            if e.r#type() == NSEventType::LeftMouseUp {
                self.end_drag();
                break;
            }
            self.drag_to(id, self.to_layout(p.x, p.y));
            // Across the strip: how far out of it (above or below a row on top, beside a column).
            let b = self.view.bounds();
            let out = if self.vertical.get() {
                (-p.x).max(p.x - b.size.width)
            } else {
                (-p.y).max(p.y - b.size.height)
            };
            let screen = window.convertPointToScreen(e.locationInWindow());
            self.set_off((out > TEAR_OFF).then_some(screen));
        }
    }

    /// The pointer moved with the button down after a press on `id`: past a few points it is a drag, and the strip
    /// follows it.
    fn drag_to(&self, id: TabId, at: f64) {
        if self.drag.borrow().is_none() {
            let Some((pressed, start)) = self.press.get() else {
                return;
            };
            if pressed != id || (at - start).abs() < DRAG_THRESHOLD {
                return;
            }
            let items = self.items.borrow();
            let Some(item) = items.get(&id) else { return };
            let Some(from) = self.order.borrow().iter().position(|t| *t == id) else {
                return;
            };
            let f = item.view.frame();
            let tab_start = self.to_layout(f.origin.x, f.origin.y);
            *self.drag.borrow_mut() = Some(Drag {
                id,
                from,
                target: from,
                grab: start - tab_start,
                at,
                off: None,
            });
            // Above its neighbours while it moves; no hover card meanwhile.
            self.view.addSubview_positioned_relativeTo(
                &item.view,
                objc2_app_kit::NSWindowOrderingMode::Above,
                None,
            );
            drop(items);
            (self.handler)(TabAction::Hover(None));
        }
        if let Some(d) = self.drag.borrow_mut().as_mut() {
            d.at = at;
        }
        self.layout();
    }

    /// Whether the dragged tab is out of the strip (`Some`: the screen point): it shows faded while it is.
    fn set_off(&self, off: Option<objc2_foundation::NSPoint>) {
        let id = {
            let mut drag = self.drag.borrow_mut();
            let Some(d) = drag.as_mut() else { return };
            d.off = off;
            d.id
        };
        if let Some(item) = self.items.borrow().get(&id) {
            item.view
                .setAlphaValue(if off.is_some() { 0.45 } else { 1.0 });
        }
    }

    /// The press ended: a drag drops its tab where it is (the order changes here at once, so nothing snaps back).
    /// Out of the strip, it leaves the window.
    fn end_drag(&self) {
        self.press.set(None);
        let Some(d) = self.drag.borrow_mut().take() else {
            return;
        };
        if let Some(at) = d.off {
            if let Some(item) = self.items.borrow().get(&d.id) {
                item.view.setAlphaValue(1.0);
            }
            self.layout();
            (self.handler)(TabAction::TearOff(d.id, at));
            return;
        }
        if d.target != d.from {
            let mut order = self.order.borrow_mut();
            if let Some(i) = order.iter().position(|t| *t == d.id) {
                let id = order.remove(i);
                let to = d.target.min(order.len());
                order.insert(to, id);
            }
            drop(order);
            (self.handler)(TabAction::Move(d.id, d.target));
        }
        // The dropped tab settles into its place from where the pointer left it.
        *self.motion.borrow_mut() = Some(Vec::new());
        self.layout();
    }

    /// Drags a tab by `by` points along the strip as a hand would, in steps, and drops it (test hooks: the tab row
    /// takes no real click in a window that isn't key).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn simulate_drag(&self, id: TabId, by: f64) {
        let start = {
            let items = self.items.borrow();
            let Some(item) = items.get(&id) else { return };
            let f = item.view.frame();
            let (x, y) = (
                f.origin.x + f.size.width / 2.0,
                f.origin.y + f.size.height / 2.0,
            );
            self.to_layout(x, y)
        };
        self.press.set(Some((id, start)));
        for k in 1..=10 {
            self.drag_to(id, start + by * k as f64 / 10.0);
        }
        self.end_drag();
    }

    /// Drags a tab out of the strip and drops it at `screen` (test hooks, as `simulate_drag`).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn simulate_tear_off(&self, id: TabId, screen: objc2_foundation::NSPoint) {
        let start = {
            let items = self.items.borrow();
            let Some(item) = items.get(&id) else { return };
            let f = item.view.frame();
            self.to_layout(
                f.origin.x + f.size.width / 2.0,
                f.origin.y + f.size.height / 2.0,
            )
        };
        self.press.set(Some((id, start)));
        for k in 1..=5 {
            self.drag_to(id, start + DRAG_THRESHOLD * 2.0 * k as f64 / 5.0);
        }
        self.set_off(Some(screen));
        self.end_drag();
    }

    /// Whether a screen point is over this strip (a torn-off tab dropped there joins this window).
    pub fn contains_screen_point(&self, screen: objc2_foundation::NSPoint) -> bool {
        let Some(window) = self.view.window() else {
            return false;
        };
        if self.view.isHiddenOrHasHiddenAncestor() {
            return false;
        }
        let in_window = window.convertPointFromScreen(screen);
        let p = self.view.convertPoint_fromView(in_window, None);
        let b = self.view.bounds();
        p.x >= 0.0 && p.y >= 0.0 && p.x <= b.size.width && p.y <= b.size.height
    }
}

impl TabStrip {
    /// Test hooks: whether the tab's attention dot shows.
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn badge_shown(&self, tab: TabId) -> bool {
        self.items
            .borrow()
            .get(&tab)
            .is_some_and(|i| !i.badge.isHidden())
    }
}

/// Whether the press now being handled is on `view` (a few points of slack), while it shows.
/// The active top tab's outline, in its view (y down): the upper corners rounded, the lower ones curving outward
/// into the sheet the tab stands on, `TAB_FOOT` past the view on each side.
fn joined_outline(size: objc2_foundation::NSSize) -> Retained<objc2_app_kit::NSBezierPath> {
    use objc2_foundation::NSPoint;
    let (w, h) = (size.width, size.height);
    let (r, f) = (metrics::TAB_SHOULDER.min(w / 2.0), metrics::TAB_FOOT);
    let p = objc2_app_kit::NSBezierPath::bezierPath();
    p.moveToPoint(NSPoint::new(-f, h));
    p.appendBezierPathWithArcFromPoint_toPoint_radius(
        NSPoint::new(0.0, h),
        NSPoint::new(0.0, h - f),
        f,
    );
    p.appendBezierPathWithArcFromPoint_toPoint_radius(
        NSPoint::new(0.0, 0.0),
        NSPoint::new(r, 0.0),
        r,
    );
    p.appendBezierPathWithArcFromPoint_toPoint_radius(NSPoint::new(w, 0.0), NSPoint::new(w, r), r);
    p.appendBezierPathWithArcFromPoint_toPoint_radius(
        NSPoint::new(w, h),
        NSPoint::new(w + f, h),
        f,
    );
    p.lineToPoint(NSPoint::new(w + f, h));
    p.closePath();
    p
}

/// The plate under the pointer on a top tab that isn't active: inside the tab, clear of the sheet.
fn plate_outline(size: objc2_foundation::NSSize) -> Retained<objc2_app_kit::NSBezierPath> {
    objc2_app_kit::NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
        ui::rect(2.0, 3.0, size.width - 4.0, size.height - 7.0),
        8.0,
        8.0,
    )
}

fn hits(view: &NSImageView) -> bool {
    if view.isHidden() {
        return false;
    }
    let Some(event) =
        objc2_app_kit::NSApplication::sharedApplication(objc2::MainThreadOnly::mtm(view))
            .currentEvent()
    else {
        return false;
    };
    let p = view.convertPoint_fromView(event.locationInWindow(), None);
    let b = view.bounds();
    p.x >= -3.0 && p.y >= -3.0 && p.x <= b.size.width + 3.0 && p.y <= b.size.height + 3.0
}

/// How far a tab's icon view is raised while it shows the paw, measured (IT-430): the paw's drawing sits low in its
/// image, and centred like any icon its middle was 1.5 pt below the middle of the title's capitals (where the
/// agent's `cpu` sits exactly). Raising the view keeps the paw at its own size; a whole pixel on a 2x screen keeps
/// it sharp.
const PAW_RAISE: f64 = 1.5;

/// The side of a site's icon shown inside the loading ring (the ring is 16 pt across, its line 1.75).
const RINGED_ICON: f64 = 9.0;

fn apply(item: &Item, t: &TabVisual) {
    let title = if t.title.is_empty() {
        pw_i18n::TAB_NEW_TAB()
    } else {
        &t.title
    };
    item.title.setStringValue(&NSString::from_str(title));
    item.muted.setHidden(!(t.muted || t.audible));
    item.sleep.setHidden(!t.asleep);
    // Asleep, its icon fades, as a page put away does.
    item.icon.setAlphaValue(if t.asleep { 0.45 } else { 1.0 });
    if t.muted || t.audible {
        let (symbol, label, tip) = if t.muted {
            (
                "speaker.slash.fill",
                pw_i18n::TAB_MUTED(),
                pw_i18n::TAB_MENU_UNMUTE(),
            )
        } else {
            (
                "speaker.wave.2.fill",
                pw_i18n::TAB_AUDIBLE(),
                pw_i18n::TAB_MENU_MUTE(),
            )
        };
        item.muted.setImage(ui::symbol(symbol, label).as_deref());
        item.muted.setToolTip(Some(&NSString::from_str(tip)));
    }
    let weight = if t.active { 0.23 } else { 0.0 };
    item.title
        .setFont(Some(&NSFont::systemFontOfSize_weight(12.5, weight)));
    let color = if t.active {
        NSColor::labelColor()
    } else {
        NSColor::secondaryLabelColor()
    };
    item.title.setTextColor(Some(&color));
    // A human tab that loads shows the loading ring (never an agent's tab: it would turn for its whole work, and
    // never in a window nobody looks at). Its site's icon, when known, stays inside the ring, smaller: a site
    // seen before doesn't lose its icon until the page has loaded.
    let spin = t.loading && !t.agent && !crate::app::background_mode();
    let mut spinner = item.spinner.borrow_mut();
    let mut ringed = item.ringed.borrow_mut();
    let favicon = t
        .favicon
        .as_deref()
        .filter(|_| !t.agent)
        .and_then(crate::favicon::get);
    // How far the icon view stands above its place: only the paw asks for it.
    let mut raise = 0.0;
    if !spin && let Some(inner) = ringed.take() {
        inner.removeFromSuperview();
    }
    if spin {
        item.icon.setImage(None);
        if spinner.is_none() {
            let mtm = MainThreadMarker::from(&*item.icon);
            let ring = ui::spinner(mtm, 16.0, &crate::theme::accent());
            item.icon.addSubview(&ring);
            *spinner = Some(ring);
        }
        match (&favicon, ringed.as_ref()) {
            (Some(image), Some(inner)) => inner.setImage(Some(image)),
            (Some(image), None) => {
                let mtm = MainThreadMarker::from(&*item.icon);
                let inner = NSImageView::new(mtm);
                inner.setFrame(ui::rect(
                    (16.0 - RINGED_ICON) / 2.0,
                    (16.0 - RINGED_ICON) / 2.0,
                    RINGED_ICON,
                    RINGED_ICON,
                ));
                inner.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
                inner.setImage(Some(image));
                item.icon.addSubview(&inner);
                *ringed = Some(inner);
            }
            (None, Some(_)) => {
                if let Some(inner) = ringed.take() {
                    inner.removeFromSuperview();
                }
            }
            (None, None) => {}
        }
    } else if let Some(image) = favicon {
        if let Some(ring) = spinner.take() {
            ring.removeFromSuperview();
        }
        item.icon.setImage(Some(&image));
        item.icon.setContentTintColor(None);
    } else {
        if let Some(ring) = spinner.take() {
            ring.removeFromSuperview();
        }
        let (symbol, tint) = if t.agent {
            ("cpu", colors::agent())
        } else if t.loading {
            ("circle.dotted", NSColor::secondaryLabelColor())
        } else {
            // A page with no icon of its own (a new tab among them): the browser's own mark, an outline.
            ("pawprint", NSColor::secondaryLabelColor())
        };
        item.icon.setImage(ui::symbol(symbol, title).as_deref());
        item.icon.setContentTintColor(Some(&tint));
        raise = if symbol == "pawprint" { PAW_RAISE } else { 0.0 };
    }
    if item.raise.replace(raise) != raise {
        item.view.relayout();
    }
    let label = if t.agent {
        pw_i18n::fill(pw_i18n::TAB_AGENT_LABEL(), &[("title", title)])
    } else {
        title.to_string()
    };
    let label = if t.needs_you {
        format!("{label}, {}", pw_i18n::TAB_NEEDS_YOU())
    } else {
        label
    };
    if item.badge.isHidden() == t.needs_you {
        item.badge.setHidden(!t.needs_you);
        if t.needs_you {
            ui::pulse_once(&item.badge);
        }
    }
    item.view
        .set_accessibility(unsafe { NSAccessibilityRadioButtonRole }, &label);
    unsafe {
        item.view
            .setAccessibilityValue(Some(&objc2_foundation::NSNumber::new_bool(t.active)))
    };
    item.view.setNeedsDisplay(true);
    item.view.resizeSubviewsWithOldSize(item.view.bounds().size);
    let _ = &item.hover;
    let _: &NSView = &item.view;
}
