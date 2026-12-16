//! A page's full screen where nobody is to see it: in a browser nobody watches (a headless host, a background run),
//! and in an agent's page, or a tab an agent was granted, in a browser a person watches.
//!
//! WebKit's element full screen moves the page's view into a window of its own, orders it in, makes it key, and asks
//! the system to take it full screen: its own Space, the menu bar and the Dock hidden, the keyboard taken. A video ad
//! that went full screen after an agent's click did that to the person using the Mac (the Dock stayed hidden after
//! the browser ended).
//!
//! For such a page the full screen happens and nothing reaches the screen. The full-screen window's own methods are
//! replaced (only for WebKit's window class): it is ordered in fully transparent and deaf to the mouse, never key;
//! its request to the system is answered at once by telling WebKit's controller it is done (`windowDidEnterFullScreen:`
//! / `windowDidExitFullScreen:` on the next turn of the main loop), with the window the size a real full screen gives
//! it and no title bar taking height from the page. When full screen ends, WebKit makes the browser's own window key
//! and front again: that one call is skipped. The page sees what it sees in Safari: the promise kept,
//! `fullscreenchange`, `:fullscreen`, the screen's size, the same steps on leaving (by script or Esc).
//!
//! The user's own pages in a browser a person watches go full screen as always. Where these methods aren't there
//! (`available` false), a browser nobody watches gets element full screen turned off instead (`page.rs`).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{msg_send, sel};
use objc2_app_kit::{NSView, NSWindow, NSWindowStyleMask};
use objc2_foundation::{NSNotification, NSString};
use objc2_web_kit::WKWebView;

/// NSWindow's own implementations of the methods replaced on WebKit's full-screen window class.
static KEY_FRONT: OnceLock<Imp> = OnceLock::new();
static ENTER: OnceLock<Imp> = OnceLock::new();
static LEAVE: OnceLock<Imp> = OnceLock::new();
static ORDER_OUT: OnceLock<Imp> = OnceLock::new();
/// NSWindow's `makeKeyAndOrderFront:` as it was, for every other window.
static WINDOW_KEY_FRONT: OnceLock<Imp> = OnceLock::new();
static AVAILABLE: OnceLock<bool> = OnceLock::new();

thread_local! {
    /// Full-screen windows (by window number) holding a page nobody is to see.
    static QUIET: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
    /// When a quiet full-screen window was ordered out: WebKit's next call makes the browser's window key and front.
    static LEFT: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Whether a page nobody is to see can be given a full screen that never reaches the screen.
pub fn available() -> bool {
    AVAILABLE.get().copied().unwrap_or(false)
}

/// Whether `webview` is in a quiet full screen now.
pub fn is_quiet(webview: &WKWebView) -> bool {
    webview
        .window()
        .is_some_and(|w| QUIET.with(|q| q.borrow().contains(&w.windowNumber())))
}

/// Whose page gets the quiet full screen: every page of a browser nobody watches; elsewhere a page known to be an
/// agent's, or a user's tab an agent was granted. A view the browser doesn't know (a popup's, say) is the user's.
fn quiet_for(webview: &WKWebView) -> bool {
    crate::unseen::on() || crate::net::agents_or_granted_view(std::ptr::from_ref(webview) as usize)
}

fn web_view_in(view: &NSView) -> Option<Retained<WKWebView>> {
    if let Some(wv) = view.downcast_ref::<WKWebView>() {
        return Some(objc2::rc::Retained::from(wv));
    }
    view.subviews().iter().find_map(|v| web_view_in(&v))
}

/// The page's view in a full-screen window.
fn page_of(window: &NSWindow) -> Option<Retained<WKWebView>> {
    web_view_in(&*window.contentView()?)
}

fn quiet(window: &NSWindow) -> bool {
    QUIET.with(|q| q.borrow().contains(&window.windowNumber()))
}

/// Calls `imp` as `-[NSWindow sel:arg]`.
unsafe fn call(imp: &OnceLock<Imp>, this: *mut AnyObject, cmd: Sel, arg: *mut AnyObject) {
    let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) =
        unsafe { std::mem::transmute(*imp.get().expect("installed")) };
    unsafe { f(this, cmd, arg) }
}

/// Tells the window's delegate (WebKit's controller) that the system is done, on the next turn of the main loop.
fn tell_delegate(window: &NSWindow, done: Sel, name: &NSString) {
    let Some(delegate) = window.delegate() else {
        return;
    };
    let note = unsafe { NSNotification::notificationWithName_object(name, Some(window)) };
    let delegate: &AnyObject = (*delegate).as_ref();
    let _: () = unsafe {
        msg_send![delegate, performSelector: done, withObject: &*note, afterDelay: 0.0f64]
    };
}

unsafe extern "C-unwind" fn full_screen_key_front(
    this: *mut AnyObject,
    cmd: Sel,
    sender: *mut AnyObject,
) {
    let window: &NSWindow = unsafe { &*this.cast() };
    let page = page_of(window);
    if page.as_deref().is_some_and(quiet_for) {
        QUIET.with(|q| q.borrow_mut().insert(window.windowNumber()));
        // In its place, painted, its page visible to itself; never key, never seen, never in the mouse's way.
        window.setAlphaValue(0.0);
        window.setIgnoresMouseEvents(true);
        window.orderFront(None);
        return;
    }
    unsafe { call(&KEY_FRONT, this, cmd, sender) }
}

unsafe extern "C-unwind" fn full_screen_enter(
    this: *mut AnyObject,
    cmd: Sel,
    sender: *mut AnyObject,
) {
    let window: &NSWindow = unsafe { &*this.cast() };
    if !quiet(window) {
        return unsafe { call(&ENTER, this, cmd, sender) };
    }
    // What a real full screen gives the window: the whole screen (WebKit set its safe part, without the menu bar's
    // height), and the page all of it (no title bar left over it).
    if let Some(screen) = window.screen() {
        window.setFrame_display(screen.frame(), false);
    }
    if let Some(page) = page_of(window)
        && let Some(holder) = unsafe { page.superview() }
    {
        page.setFrame(holder.bounds());
    }
    window.setStyleMask(window.styleMask() | NSWindowStyleMask::FullSizeContentView);
    window.setTitlebarAppearsTransparent(true);
    tell_delegate(window, sel!(windowDidEnterFullScreen:), unsafe {
        objc2_app_kit::NSWindowDidEnterFullScreenNotification
    });
}

unsafe extern "C-unwind" fn full_screen_leave(
    this: *mut AnyObject,
    cmd: Sel,
    sender: *mut AnyObject,
) {
    let window: &NSWindow = unsafe { &*this.cast() };
    if !quiet(window) {
        return unsafe { call(&LEAVE, this, cmd, sender) };
    }
    tell_delegate(window, sel!(windowDidExitFullScreen:), unsafe {
        objc2_app_kit::NSWindowDidExitFullScreenNotification
    });
}

unsafe extern "C-unwind" fn full_screen_order_out(
    this: *mut AnyObject,
    cmd: Sel,
    sender: *mut AnyObject,
) {
    let window: &NSWindow = unsafe { &*this.cast() };
    if QUIET.with(|q| q.borrow_mut().remove(&window.windowNumber())) {
        // WebKit's next call, in the same step, makes the browser's own window key and front.
        LEFT.with(|l| l.set(Some(Instant::now())));
    }
    unsafe { call(&ORDER_OUT, this, cmd, sender) }
}

unsafe extern "C-unwind" fn window_key_front(
    this: *mut AnyObject,
    cmd: Sel,
    sender: *mut AnyObject,
) {
    let just_left = LEFT
        .with(|l| l.take())
        .is_some_and(|at| at.elapsed() < Duration::from_millis(250));
    if just_left {
        return;
    }
    unsafe { call(&WINDOW_KEY_FRONT, this, cmd, sender) }
}

/// Once, at launch (main thread).
pub fn install() {
    if AVAILABLE.get().is_some() {
        return;
    }
    let ok = unsafe { replace() };
    let _ = AVAILABLE.set(ok);
    if !ok {
        crate::log::log(
            "full screen: WebKit's full-screen window or AppKit's full-screen methods are missing; pages nobody watches get no element full screen",
        );
    }
}

unsafe fn replace() -> bool {
    let (Some(full), Some(controller)) = (
        AnyClass::get(c"WebCoreFullScreenWindow"),
        AnyClass::get(c"WKFullScreenWindowController"),
    ) else {
        return false;
    };
    let window = objc2::class!(NSWindow);
    let key_front = sel!(makeKeyAndOrderFront:);
    let enter = sel!(enterFullScreenMode:);
    let leave = sel!(exitFullScreenMode:);
    let order_out = sel!(orderOut:);
    for (cls, s) in [
        (controller, sel!(windowDidEnterFullScreen:)),
        (controller, sel!(windowDidExitFullScreen:)),
        (window, enter),
        (window, leave),
    ] {
        if unsafe { objc2::ffi::class_getInstanceMethod(cls, s) }.is_null() {
            return false;
        }
    }
    // On WebKit's full-screen window class only: added there (calling NSWindow's own), or, where the class has its
    // own, replacing that one (calling it).
    let types = c"v@:@";
    for (s, ours, slot) in [
        (key_front, full_screen_key_front as *const (), &KEY_FRONT),
        (enter, full_screen_enter as *const (), &ENTER),
        (leave, full_screen_leave as *const (), &LEAVE),
        (order_out, full_screen_order_out as *const (), &ORDER_OUT),
    ] {
        let inherited = unsafe { objc2::ffi::class_getInstanceMethod(window, s) };
        let own = unsafe { objc2::ffi::class_getInstanceMethod(full, s) };
        if inherited.is_null() || own.is_null() {
            return false;
        }
        let ours: Imp = unsafe { std::mem::transmute(ours) };
        if own == inherited {
            let Some(system) = (unsafe { objc2::ffi::method_getImplementation(inherited) }) else {
                return false;
            };
            let _ = slot.set(system);
            let full_mut = std::ptr::from_ref(full).cast_mut();
            if !unsafe { objc2::ffi::class_addMethod(full_mut, s, ours, types.as_ptr()) }.as_bool()
            {
                return false;
            }
        } else if let Some(theirs) =
            unsafe { objc2::ffi::method_setImplementation(own.cast_mut(), ours) }
        {
            let _ = slot.set(theirs);
        } else {
            return false;
        }
    }
    // Every other window: only the one call right after a quiet full screen ends is skipped.
    let m = unsafe { objc2::ffi::class_getInstanceMethod(window, key_front) };
    let ours: Imp = unsafe { std::mem::transmute(window_key_front as *const ()) };
    if let Some(system) = unsafe { objc2::ffi::method_setImplementation(m.cast_mut(), ours) } {
        let _ = WINDOW_KEY_FRONT.set(system);
    }
    true
}
