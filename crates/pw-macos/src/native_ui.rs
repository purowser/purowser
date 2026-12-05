//! The browser's own UI that a page in an agent tab would put on the user's screen: a drop-down list's menu, a
//! context menu, a date picker, a list's suggestions, a popover, the color panel. Agent tabs live on the agent stage,
//! a transparent window behind the user's (`BrowserWindow::park`), but WebKit draws these as menus and windows of
//! their own, above everything, wherever the user is working. They never show:
//!
//! - child windows of an agent stage (date pickers, `<datalist>` suggestions) are refused by the stage itself
//!   (`AgentStage`);
//! - a menu, popover or the color panel that starts while an agent's input is the latest input (its clicks and keys
//!   go straight to its web view, never through `sendEvent:`) and no user click or key came just before it, is
//!   closed as it opens.
//!
//! What was kept off the screen is told to the agent with its action (`effects.blocked_ui`). The action layer avoids
//! most of these in the first place: a click on a drop-down list or a color field is refused with what to use
//! instead (`popsUp` in `control.js`).

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2::{ClassType as _, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSApplication, NSColorPanel, NSMenu, NSMenuDidBeginTrackingNotification, NSPopover,
    NSPopoverDidShowNotification, NSResponder, NSWindow,
    NSWindowDidChangeOcclusionStateNotification, NSWindowOrderingMode,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObject, NSProcessInfo};

/// An agent's input counts this long for what opens after it (a page answers a click within this).
const AGENT_WINDOW_S: f64 = 3.0;
/// A user's click or key this recent means what opens is theirs.
const USER_WINDOW_S: f64 = 1.0;

/// What was kept off the screen, for the action under way (read by the control thread).
static BLOCKED: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

thread_local! {
    static LAST_AGENT_INPUT: Cell<f64> = const { Cell::new(f64::NEG_INFINITY) };
    static LAST_USER_INPUT: Cell<f64> = const { Cell::new(f64::NEG_INFINITY) };
    static OBSERVERS: RefCell<Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>> = const { RefCell::new(Vec::new()) };
}

fn now() -> f64 {
    NSProcessInfo::processInfo().systemUptime()
}

/// An agent's trusted click or key, about to be sent to its web view.
pub fn agent_input() {
    let t = now();
    LAST_AGENT_INPUT.with(|l| l.set(t));
    crate::clipboard::note_before_agent_input(t);
}

/// Whether the user clicked or pressed a key since `t` (this module's clock).
pub fn user_input_since(t: f64) -> bool {
    LAST_USER_INPUT.with(Cell::get) >= t
}

/// After an agent's action settled: a copy its page made is kept off the user's clipboard, and said.
pub fn keep_users_clipboard() {
    if crate::clipboard::keep_users_after_agent_input(user_input_since) {
        blocked("a copy to the clipboard (the user's clipboard was left as it was)");
    }
}

/// A user's click or key (`sendEvent:`).
pub fn user_input() {
    LAST_USER_INPUT.with(|t| t.set(now()));
}

/// Whether what opens now comes from an agent's input rather than the user's.
fn from_agent() -> bool {
    let (agent, user, t) = (
        LAST_AGENT_INPUT.with(Cell::get),
        LAST_USER_INPUT.with(Cell::get),
        now(),
    );
    t - agent < AGENT_WINDOW_S && t - user > USER_WINDOW_S && agent > user
}

fn blocked(what: &'static str) {
    let mut b = BLOCKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !b.contains(&what) {
        b.push(what);
    }
}

/// What was kept off the user's screen since the last call (for the action that caused it).
pub fn take_blocked() -> Vec<String> {
    let mut b = BLOCKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    b.drain(..).map(str::to_string).collect()
}

/// Forgets what an earlier action left, so an action reports only its own.
pub fn clear_blocked() {
    BLOCKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clear();
}

/// Whether `menu` is the menu bar or one of its menus (the user's, whatever input came last).
fn in_menu_bar(mtm: MainThreadMarker, menu: &NSMenu) -> bool {
    let Some(main) = NSApplication::sharedApplication(mtm).mainMenu() else {
        return false;
    };
    if std::ptr::eq(menu, &*main) {
        return true;
    }
    let mut m = unsafe { menu.supermenu() };
    while let Some(cur) = m {
        if std::ptr::eq(&*cur, &*main) {
            return true;
        }
        m = unsafe { cur.supermenu() };
    }
    false
}

/// Watches for menus, popovers and the color panel opening from an agent's input. Once, at launch.
pub fn install(mtm: MainThreadMarker) {
    let center = NSNotificationCenter::defaultCenter();
    let menu = block2::RcBlock::new(move |n: NonNull<NSNotification>| {
        let n = unsafe { n.as_ref() };
        let Some(menu) = n.object().and_then(|o| o.downcast::<NSMenu>().ok()) else {
            return;
        };
        if from_agent() && !in_menu_bar(mtm, &menu) {
            // Said as it begins, a menu may not take the cancel yet (a drop-down list's starts tracking a moment
            // later): cancelled again from inside its tracking loop.
            menu.cancelTrackingWithoutAnimation();
            let modes = objc2_foundation::NSArray::from_slice(&[unsafe {
                objc2_foundation::NSRunLoopCommonModes
            }]);
            for delay in [0.0_f64, 0.02, 0.1, 0.3] {
                let _: () = unsafe {
                    msg_send![&*menu, performSelector: objc2::sel!(cancelTrackingWithoutAnimation),
                        withObject: Option::<&objc2::runtime::AnyObject>::None, afterDelay: delay, inModes: &*modes]
                };
            }
            blocked("a menu (a drop-down list's or the page's context menu)");
        }
    });
    let popover = block2::RcBlock::new(move |n: NonNull<NSNotification>| {
        let n = unsafe { n.as_ref() };
        if let Some(p) = n.object().and_then(|o| o.downcast::<NSPopover>().ok())
            && from_agent()
        {
            p.close();
            blocked("a popover (a color or date picker)");
        }
    });
    let window = block2::RcBlock::new(move |n: NonNull<NSNotification>| {
        let n = unsafe { n.as_ref() };
        if let Some(w) = n.object().and_then(|o| o.downcast::<NSWindow>().ok())
            && w.isKindOfClass(NSColorPanel::class())
            && w.isVisible()
            && from_agent()
        {
            w.orderOut(None);
            blocked("the color panel");
        }
    });
    let observers = unsafe {
        [
            center.addObserverForName_object_queue_usingBlock(
                Some(NSMenuDidBeginTrackingNotification),
                None,
                None,
                &menu,
            ),
            center.addObserverForName_object_queue_usingBlock(
                Some(NSPopoverDidShowNotification),
                None,
                None,
                &popover,
            ),
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidChangeOcclusionStateNotification),
                None,
                None,
                &window,
            ),
        ]
    };
    OBSERVERS.with(|o| o.borrow_mut().extend(observers));
}

define_class!(
    /// The agent stage: a window that takes no child windows. WebKit opens a date picker and a list's suggestions
    /// as child windows of the page's window, drawn above everything; here they stay hidden.
    #[unsafe(super(NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWAgentStage"]
    pub struct AgentStage;

    impl AgentStage {
        #[unsafe(method(addChildWindow:ordered:))]
        fn add_child_window(&self, child: &NSWindow, _place: NSWindowOrderingMode) {
            child.orderOut(None);
            blocked("a pop-up window (a date picker or a list's suggestions)");
        }

        /// A sheet over the page (a payment sheet, a sharing panel) would show on the user's screen for a page
        /// they aren't looking at: it never opens, and whoever asked for it is told it was dismissed.
        #[unsafe(method(beginSheet:completionHandler:))]
        fn begin_sheet(&self, _sheet: &NSWindow, done: Option<&block2::DynBlock<dyn Fn(isize)>>) {
            blocked("a sheet over the page (a payment or sharing panel)");
            if let Some(done) = done {
                // `NSModalResponseCancel`.
                done.call((0,));
            }
        }
    }
);

define_class!(
    /// The window a parked page is told it is in, where WebKit asks whether the page's window is the one in front:
    /// it answers yes, and never is. A page counts as focused only in the front window, and gets pointer moves only
    /// there; a person's page is in one whenever they act in it, so an agent's is too. The page's real window (the
    /// stage) stays one that isn't: WebKit turns on the system's secure keyboard entry for a password field focused
    /// in a key window, and it asks the real window for that, so an agent's sign-in page never switches it on behind
    /// the user's back. Never shown, never takes the keyboard or the pointer.
    #[unsafe(super(NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWStageFront"]
    pub struct StageFront;

    impl StageFront {
        #[unsafe(method(isKeyWindow))]
        fn is_key_window(&self) -> bool {
            true
        }

        #[unsafe(method(isMainWindow))]
        fn is_main_window(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            false
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            false
        }
    }
);

impl StageFront {
    pub fn create(mtm: MainThreadMarker, rect: objc2_foundation::NSRect) -> Retained<NSWindow> {
        let this = Self::alloc(mtm).set_ivars(());
        let window: Retained<Self> = unsafe {
            msg_send![super(this), initWithContentRect: rect, styleMask: objc2_app_kit::NSWindowStyleMask::Borderless,
                backing: objc2_app_kit::NSBackingStoreType::Buffered, defer: false]
        };
        Retained::into_super(window)
    }
}

/// Tells `wv`'s page that `front` is its window, for what WebKit asks a page's window about being in front, on
/// screen and on which display (its entry for a view about to move to another window, which this view then never
/// does). The view stays where it is; moving it to a window for real ends this.
pub fn take_for_front(wv: &objc2_web_kit::WKWebView, front: &NSWindow) {
    let prepare = objc2::sel!(_prepareForMoveToWindow:completionHandler:);
    if !wv.respondsToSelector(prepare) {
        return;
    }
    let done = block2::RcBlock::new(|| {});
    let _: () = unsafe { msg_send![wv, _prepareForMoveToWindow: front, completionHandler: &*done] };
}

impl AgentStage {
    /// A new stage window (as `NSWindow`: callers use it as one).
    pub fn create(
        mtm: MainThreadMarker,
        rect: objc2_foundation::NSRect,
        style: objc2_app_kit::NSWindowStyleMask,
    ) -> Retained<NSWindow> {
        let this = Self::alloc(mtm).set_ivars(());
        let window: Retained<Self> = unsafe {
            msg_send![super(this), initWithContentRect: rect, styleMask: style,
                backing: objc2_app_kit::NSBackingStoreType::Buffered, defer: false]
        };
        Retained::into_super(window)
    }
}
