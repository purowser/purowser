//! The windows of a browser nobody is meant to watch: a headless host (a daemon's session), and a run started with
//! `PUROWSER_BACKGROUND` (the test harness, stress runs, benchmarks). They stay on screen at their usual level, so
//! their pages paint and run at full speed, but fully transparent and deaf to the mouse: nobody sees them, and
//! no click or pointer of the user's reaches them.
//!
//! Two things were on the user's screen before this:
//! - a background run's windows, shown: in front of every app but the front one, and over the desktop, a new one with
//!   every launch;
//! - in a headless host, whose own window was transparent already, the agent stage: opaque over the page area
//!   whenever an agent's tab was the active one (the way a watched tab is shown), a white page on the screen.
//!
//! A window level under the desktop picture hides a window too, but where the picture sits differs between macOS
//! versions (26.1: two levels under the "desktop" level); a transparent window is what the headless host already
//! relies on. Measured on the same pages: 312–317 ms an open unseen, 302–309 shown, 310 headless.
//!
//! Such a browser is silent too: a key nothing handled plays no alert sound (`silence`, as in every run), and in a
//! test build it never takes the front or the user's keyboard, even when a test sends it keys (`play_key`), and
//! can't play the alert sound at all (`mute`).
//!
//! One place decides it for every window the app opens, AppKit's own too (a popup's, a sheet, a popover, a child window,
//! a panel): transparent and deaf from its making on (`born`), and looked at again whenever it shows or updates
//! (`install`). Menus don't open at all (`kept_menus`).
//! `PUROWSER_BACKGROUND=shown` keeps a background run's windows where a person can watch them; a headless host's
//! never show.

use std::cell::RefCell;
use std::ptr::NonNull;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_app_kit::{
    NSApplication, NSEvent, NSWindow, NSWindowCollectionBehavior,
    NSWindowDidChangeOcclusionStateNotification, NSWindowDidUpdateNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter};

#[cfg(feature = "test-hooks")]
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowLevelForKey(key: i32) -> i32;
}

/// `kCGMinimumWindowLevelKey`: the lowest level a window can have. The desktop picture is not at the "desktop" level
/// on every macOS (26.1: two levels under it, with a backstop one further down), so only the lowest is under it for
/// sure.
#[cfg(feature = "test-hooks")]
const MINIMUM_LEVEL_KEY: i32 = 1;

thread_local! {
    static OBSERVERS: RefCell<Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>> =
        const { RefCell::new(Vec::new()) };
}

/// Whether this browser's windows are kept off the user's screen.
pub fn on() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        asked(
            std::env::var("PUROWSER_BACKGROUND").ok().as_deref(),
            crate::app::headless(),
        )
    });
    *ON
}

/// A headless host, or `PUROWSER_BACKGROUND` set to anything but `shown`.
fn asked(background: Option<&str>, headless: bool) -> bool {
    headless || background.is_some_and(|v| v != "shown")
}

/// The alpha a window that would show with `alpha` gets: none, in a run nobody watches.
pub fn alpha(alpha: f64) -> f64 {
    if on() { 0.0 } else { alpha }
}

/// Makes `window` unseen, when this run isn't to be watched. Before it shows, it never appears.
pub fn place(window: &NSWindow) {
    if !on() {
        return;
    }
    // Only what differs is set: this runs on every window update.
    if window.alphaValue() != 0.0 {
        window.setAlphaValue(0.0);
    }
    born::deafen(window);
    // Not in Mission Control, Exposé or window cycling: an empty tile there would be the only trace of it.
    let quiet = NSWindowCollectionBehavior::Transient | NSWindowCollectionBehavior::IgnoresCycle;
    let behavior = window.collectionBehavior();
    if !behavior.contains(quiet)
        && !behavior.intersects(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::MoveToActiveSpace
                | NSWindowCollectionBehavior::FullScreenPrimary
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        )
    {
        window.setCollectionBehavior(behavior | quiet);
    }
}

/// Every window of the app, the ones another's opening brought with it too (a sheet, a child window).
fn place_all(mtm: MainThreadMarker) {
    for w in NSApplication::sharedApplication(mtm).windows().iter() {
        #[cfg(feature = "test-hooks")]
        if w.isVisible() && w.class().name().to_bytes().ends_with(b"MenuWindow") {
            MENUS_SHOWN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        place(&w);
    }
}

/// Once, at launch. A key nothing takes makes no sound, in every run (`silence`). In a run nobody watches,
/// every window the app opens is kept off the screen for the rest of the run, and a test's browser can make no
/// sound at all (`mute`).
pub fn install(mtm: MainThreadMarker) {
    silence();
    if !on() {
        return;
    }
    #[cfg(feature = "test-hooks")]
    mute::apply();
    born::install();
    crate::kept_menus::install();
    let center = NSNotificationCenter::defaultCenter();
    // A window that shows (its occlusion state changes) or updates: it and the app's others.
    let sweep = block2::RcBlock::new(move |_: NonNull<NSNotification>| place_all(mtm));
    let observers = unsafe {
        [
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidChangeOcclusionStateNotification),
                None,
                None,
                &sweep,
            ),
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowDidUpdateNotification),
                None,
                None,
                &sweep,
            ),
        ]
    };
    OBSERVERS.with(|o| o.borrow_mut().extend(observers));
}

/// `window` takes the keyboard of this browser, as a test's key needs, without the app coming forward.
/// Activating the app for it took the user's keyboard from whatever they were doing, for a window they can't see.
///
/// From the first call on, the app plays active to itself: `NSApp.isActive`, its key and main window, and each
/// window's `isKeyWindow` / `isMainWindow` answer for the window that plays key, and a window the app makes key takes
/// the part over. The system's front app and the user's keyboard are never touched. (WebKit's own test runner plays
/// key the same way.) Test builds only.
#[cfg(feature = "test-hooks")]
pub fn play_key(mtm: MainThreadMarker, window: &NSWindow) -> bool {
    if !on() {
        return false;
    }
    mute::apply();
    playing::start(mtm);
    playing::give(mtm, Some(window))
}

#[cfg(feature = "test-hooks")]
#[cfg(feature = "test-hooks")]
mod playing {
    use std::cell::Cell;
    use std::sync::OnceLock;

    use objc2::MainThreadMarker;
    use objc2::ffi::{class_getInstanceMethod, method_setImplementation};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
    use objc2::{msg_send, sel};
    use objc2_app_kit::{NSApplication, NSEvent, NSEventType, NSWindow};
    use objc2_foundation::{NSNotificationCenter, NSString};

    thread_local! {
        /// The window that plays key (its number); `None`: none does (not started, or its window closed).
        static KEY: Cell<Option<isize>> = const { Cell::new(None) };
        static STARTED: Cell<bool> = const { Cell::new(false) };
    }

    /// The methods as AppKit has them, to answer with while nothing plays.
    struct Originals {
        window_is_key: Imp,
        window_is_main: Imp,
        app_is_active: Imp,
        app_key_window: Imp,
        app_main_window: Imp,
    }
    static ORIGINALS: OnceLock<Originals> = OnceLock::new();

    fn key() -> Option<isize> {
        KEY.with(Cell::get)
    }

    fn replace(class: &AnyClass, name: Sel, with: Imp) -> Imp {
        // SAFETY: the method exists on AppKit's class, and `with` has its signature.
        unsafe {
            let method = class_getInstanceMethod(class, name);
            assert!(!method.is_null(), "{name:?}");
            method_setImplementation(method.cast_mut(), with).expect("it had one")
        }
    }

    extern "C-unwind" fn window_is_key(this: &NSWindow, cmd: Sel) -> Bool {
        match key() {
            Some(k) => Bool::new(this.windowNumber() == k),
            None => {
                let orig: extern "C-unwind" fn(&NSWindow, Sel) -> Bool =
                    unsafe { std::mem::transmute(ORIGINALS.get().expect("started").window_is_key) };
                orig(this, cmd)
            }
        }
    }

    extern "C-unwind" fn window_is_main(this: &NSWindow, cmd: Sel) -> Bool {
        match key() {
            Some(k) => Bool::new(this.windowNumber() == k),
            None => {
                let orig: extern "C-unwind" fn(&NSWindow, Sel) -> Bool = unsafe {
                    std::mem::transmute(ORIGINALS.get().expect("started").window_is_main)
                };
                orig(this, cmd)
            }
        }
    }

    /// A window the app makes key takes the part over (a new window, a sheet's parent).
    extern "C-unwind" fn window_make_key(this: &NSWindow, _cmd: Sel) {
        if let Some(mtm) = MainThreadMarker::new()
            && this.canBecomeKeyWindow()
        {
            give(mtm, Some(this));
        }
    }

    extern "C-unwind" fn window_make_key_front(this: &NSWindow, _cmd: Sel, sender: *mut AnyObject) {
        let _: () = unsafe { msg_send![this, orderFront: sender] };
        window_make_key(this, sel!(makeKeyWindow));
    }

    extern "C-unwind" fn app_is_active(this: &NSApplication, cmd: Sel) -> Bool {
        if STARTED.with(Cell::get) {
            return Bool::YES;
        }
        let orig: extern "C-unwind" fn(&NSApplication, Sel) -> Bool =
            unsafe { std::mem::transmute(ORIGINALS.get().expect("started").app_is_active) };
        orig(this, cmd)
    }

    fn playing_window(mtm: MainThreadMarker) -> *mut NSWindow {
        let Some(k) = key() else {
            return std::ptr::null_mut();
        };
        NSApplication::sharedApplication(mtm)
            .windowWithWindowNumber(k)
            .map_or(std::ptr::null_mut(), Retained::autorelease_return)
    }

    extern "C-unwind" fn app_key_window(this: &NSApplication, cmd: Sel) -> *mut NSWindow {
        if STARTED.with(Cell::get)
            && let Some(mtm) = MainThreadMarker::new()
        {
            return playing_window(mtm);
        }
        let orig: extern "C-unwind" fn(&NSApplication, Sel) -> *mut NSWindow =
            unsafe { std::mem::transmute(ORIGINALS.get().expect("started").app_key_window) };
        orig(this, cmd)
    }

    extern "C-unwind" fn app_main_window(this: &NSApplication, cmd: Sel) -> *mut NSWindow {
        if STARTED.with(Cell::get)
            && let Some(mtm) = MainThreadMarker::new()
        {
            return playing_window(mtm);
        }
        let orig: extern "C-unwind" fn(&NSApplication, Sel) -> *mut NSWindow =
            unsafe { std::mem::transmute(ORIGINALS.get().expect("started").app_main_window) };
        orig(this, cmd)
    }

    /// Once: AppKit's answers about who is key and active become this module's.
    pub fn start(mtm: MainThreadMarker) {
        if STARTED.with(|s| s.replace(true)) {
            return;
        }
        let (window, app) = (
            AnyClass::get(c"NSWindow").expect("AppKit"),
            AnyClass::get(c"NSApplication").expect("AppKit"),
        );
        // SAFETY: each replacement has the replaced method's signature.
        let imp = |f: *const ()| -> Imp { unsafe { std::mem::transmute(f) } };
        replace(
            window,
            sel!(makeKeyWindow),
            imp(window_make_key as *const ()),
        );
        replace(
            window,
            sel!(makeKeyAndOrderFront:),
            imp(window_make_key_front as *const ()),
        );
        let _ = ORIGINALS.set(Originals {
            window_is_key: replace(window, sel!(isKeyWindow), imp(window_is_key as *const ())),
            window_is_main: replace(window, sel!(isMainWindow), imp(window_is_main as *const ())),
            app_is_active: replace(app, sel!(isActive), imp(app_is_active as *const ())),
            app_key_window: replace(app, sel!(keyWindow), imp(app_key_window as *const ())),
            app_main_window: replace(app, sel!(mainWindow), imp(app_main_window as *const ())),
        });
        // AppKit hands a key to the window its private `_keyWindow` names, not the one `keyWindow` does (seen: with
        // only the public one answered, a test's key never reached the page, and AppKit asked for the alert sound
        // instead). Where AppKit has it, it answers the same.
        // SAFETY: the same signature as `keyWindow`; the replacement needs nothing of the original once started.
        unsafe {
            let method = class_getInstanceMethod(app, sel!(_keyWindow));
            if !method.is_null() {
                method_setImplementation(method.cast_mut(), imp(app_key_window as *const ()));
            }
        }
        // The window that plays key closes: the part goes to the app's next window, as the key window does.
        let closing = block2::RcBlock::new(
            move |n: std::ptr::NonNull<objc2_foundation::NSNotification>| {
                let closed = unsafe { n.as_ref() }
                    .object()
                    .and_then(|o| o.downcast::<NSWindow>().ok());
                let Some(closed) = closed.filter(|w| Some(w.windowNumber()) == key()) else {
                    return;
                };
                let next = NSApplication::sharedApplication(mtm)
                    .orderedWindows()
                    .iter()
                    .find(|w| {
                        w.windowNumber() != closed.windowNumber()
                            && w.isVisible()
                            && w.canBecomeKeyWindow()
                    });
                give(mtm, next.as_deref());
            },
        );
        let observer = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(objc2_app_kit::NSWindowWillCloseNotification),
                None,
                None,
                &closing,
            )
        };
        // Watched for the rest of the run.
        std::mem::forget(observer);
        // Told as AppKit tells it: what listens for the app turning active (WebKit, the browser itself) hears it.
        let app = NSApplication::sharedApplication(mtm);
        unsafe {
            NSNotificationCenter::defaultCenter().postNotificationName_object(
                &NSString::from_str("NSApplicationDidBecomeActiveNotification"),
                Some(&app),
            );
        }
    }

    /// Before an event of the test's own reaches the window that plays key: the window is key by AppKit's own
    /// books too. AppKit keeps those apart from what `isKeyWindow` answers, and takes a window off them by itself
    /// (seen: a moment after launch, the app not having come forward, the window resigned key right after it was
    /// given the part). A press in a window that isn't key by its books only "activates" it: AppKit asks the view
    /// whether it takes a first click, a page says no, and the click never reaches the page.
    pub fn hold(mtm: MainThreadMarker, event: &NSEvent) {
        if !matches!(
            event.r#type(),
            NSEventType::LeftMouseDown
                | NSEventType::RightMouseDown
                | NSEventType::OtherMouseDown
                | NSEventType::KeyDown
        ) {
            return;
        }
        let (Some(k), Some(o)) = (key(), ORIGINALS.get()) else {
            return;
        };
        if event.windowNumber() != k {
            return;
        }
        let Some(window) = NSApplication::sharedApplication(mtm).windowWithWindowNumber(k) else {
            return;
        };
        // SAFETY: AppKit's own `isKeyWindow`, with its signature.
        let by_the_books: extern "C-unwind" fn(&NSWindow, Sel) -> Bool =
            unsafe { std::mem::transmute(o.window_is_key) };
        if !by_the_books(&window, sel!(isKeyWindow)).as_bool() {
            window.becomeMainWindow();
            window.becomeKeyWindow();
        }
    }

    /// The part goes to `window` (or to nobody): the one that had it resigns, as AppKit has a window resign and
    /// become key.
    pub fn give(mtm: MainThreadMarker, window: Option<&NSWindow>) -> bool {
        let new = window.map(NSWindow::windowNumber);
        let old = key();
        if old == new {
            return false;
        }
        let app = NSApplication::sharedApplication(mtm);
        // The old one answers "not key" before it is told so.
        KEY.with(|k| k.set(new));
        if let Some(old) = old.and_then(|n| app.windowWithWindowNumber(n)) {
            old.resignKeyWindow();
            old.resignMainWindow();
        }
        if let Some(window) = window {
            window.becomeMainWindow();
            window.becomeKeyWindow();
        }
        true
    }
}

/// Hands a mouse event to its window (`send` is the app's own `sendEvent:`). In a run nobody watches, a mouse event
/// that reaches the app is one of the test's own: the window server sends none to a window deaf to the mouse. The
/// window stays deaf meanwhile (`born`): hearing for as long as the event took, it was in the way of the user's
/// pointer when that was over it.
pub fn with_mouse(event: &NSEvent, send: impl FnOnce()) {
    #[cfg(feature = "test-hooks")]
    if let Some(mtm) = MainThreadMarker::new() {
        playing::hold(mtm, event);
    }
    #[cfg(not(feature = "test-hooks"))]
    let _ = event;
    send();
}

/// How many times a menu's window was found on the screen (none, in a run nobody watches: `kept_menus`).
#[cfg(feature = "test-hooks")]
static MENUS_SHOWN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(feature = "test-hooks")]
pub fn menus_shown() -> usize {
    MENUS_SHOWN.load(std::sync::atomic::Ordering::Relaxed)
}

/// In a run nobody watches every window is transparent and deaf to the mouse from its making on, AppKit's own too
/// (a popover's, a sheet's), so none shows before `place` gets to it. What the app asks of a window is kept beside
/// it and answered: to the app, to AppKit and to WebKit it is a window like any other, and only the window server
/// knows.
mod born {
    use std::sync::OnceLock;

    use objc2::ffi::{
        class_getInstanceMethod, method_setImplementation, objc_getAssociatedObject,
        objc_setAssociatedObject,
    };
    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
    use objc2::sel;
    use objc2_app_kit::NSWindow;
    use objc2_foundation::NSRect;

    type Init =
        extern "C-unwind" fn(*mut AnyObject, Sel, NSRect, usize, usize, Bool) -> *mut AnyObject;
    type SetAlpha = extern "C-unwind" fn(*mut AnyObject, Sel, f64);
    type Deaf = extern "C-unwind" fn(*mut AnyObject, Sel) -> Bool;
    type SetDeaf = extern "C-unwind" fn(*mut AnyObject, Sel, Bool);

    struct Originals {
        init: Init,
        set_alpha: SetAlpha,
        set_deaf: SetDeaf,
        deaf: Deaf,
    }
    static ORIGINALS: OnceLock<Originals> = OnceLock::new();
    /// Its address marks a window the app itself made deaf (the agent stage, a tab's card).
    static ASKED: u8 = 0;

    extern "C-unwind" fn init(
        this: *mut AnyObject,
        cmd: Sel,
        rect: NSRect,
        style: usize,
        backing: usize,
        defer: Bool,
    ) -> *mut AnyObject {
        let o = ORIGINALS.get().expect("installed");
        let window = (o.init)(this, cmd, rect, style, backing, defer);
        if !window.is_null() {
            (o.set_alpha)(window, sel!(setAlphaValue:), 0.0);
            (o.set_deaf)(window, sel!(setIgnoresMouseEvents:), Bool::YES);
        }
        window
    }

    extern "C-unwind" fn set_alpha(this: *mut AnyObject, cmd: Sel, _: f64) {
        (ORIGINALS.get().expect("installed").set_alpha)(this, cmd, 0.0);
    }

    extern "C-unwind" fn set_deaf(this: *mut AnyObject, cmd: Sel, deaf: Bool) {
        // SAFETY: a mark of this module's own on a live window (a class outlives it).
        unsafe {
            let mark = if deaf.as_bool() {
                std::ptr::from_ref(AnyClass::get(c"NSObject").expect("there")).cast_mut()
            } else {
                std::ptr::null_mut()
            };
            objc_setAssociatedObject(this, (&raw const ASKED).cast(), mark.cast(), 0);
        }
        (ORIGINALS.get().expect("installed").set_deaf)(this, cmd, Bool::YES);
    }

    extern "C-unwind" fn deaf(this: *mut AnyObject, _: Sel) -> Bool {
        // SAFETY: as in `set_deaf`.
        Bool::new(unsafe { !objc_getAssociatedObject(this, (&raw const ASKED).cast()).is_null() })
    }

    /// `window` hears no mouse, whatever it was made before.
    pub fn deafen(window: &NSWindow) {
        let Some(o) = ORIGINALS.get() else { return };
        let window = std::ptr::from_ref(window).cast_mut().cast::<AnyObject>();
        if !(o.deaf)(window, sel!(ignoresMouseEvents)).as_bool() {
            (o.set_deaf)(window, sel!(setIgnoresMouseEvents:), Bool::YES);
        }
    }

    pub fn install() {
        let class = AnyClass::get(c"NSWindow").expect("AppKit");
        // SAFETY: public methods of NSWindow, each replaced by one with its signature.
        unsafe {
            let method = |name: Sel| {
                let m = class_getInstanceMethod(class, name);
                assert!(!m.is_null(), "{name:?}");
                m.cast_mut()
            };
            let init_sel = sel!(initWithContentRect:styleMask:backing:defer:);
            let current =
                |name: Sel| objc2::ffi::method_getImplementation(method(name)).expect("it has one");
            let _ = ORIGINALS.set(Originals {
                init: std::mem::transmute::<Imp, Init>(current(init_sel)),
                set_alpha: std::mem::transmute::<Imp, SetAlpha>(current(sel!(setAlphaValue:))),
                set_deaf: std::mem::transmute::<Imp, SetDeaf>(current(
                    sel!(setIgnoresMouseEvents:),
                )),
                deaf: std::mem::transmute::<Imp, Deaf>(current(sel!(ignoresMouseEvents))),
            });
            // (Set before any of them is replaced.)
            for (name, with) in [
                (init_sel, init as *const ()),
                (sel!(setAlphaValue:), set_alpha as *const ()),
                (sel!(setIgnoresMouseEvents:), set_deaf as *const ()),
                (sel!(ignoresMouseEvents), deaf as *const ()),
            ] {
                let with: Imp = std::mem::transmute(with);
                method_setImplementation(method(name), with);
            }
        }
    }
}

/// Whether this app holds the system's keyboard focus, by AppKit's own account (its private `_hasKeyFocus`; `None`
/// where a later AppKit has none). An app can hold it without being the front one: the user's keys then go to a
/// window they can't see, and none to their own app.
#[cfg(feature = "test-hooks")]
pub fn holds_keyboard(mtm: MainThreadMarker) -> Option<bool> {
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    let sel = objc2::sel!(_hasKeyFocus);
    app.respondsToSelector(sel)
        .then(|| unsafe { objc2::msg_send![&*app, _hasKeyFocus] })
}

/// A test's browser makes no sound at all. `silence` covers the ends of the responder chain; AppKit and WebKit
/// call `NSBeep` from many more places (seen: AppKit's `sendEvent:` for a key it had no key window for, some 75 of
/// its methods in all, WebKit for a page's refused edit), and a C function can't be replaced. `NSBeep` plays according to a private flag word of AppKit's (bit 0 the sound,
/// bit 1 the screen flash): found by reading the function's own first instructions, and cleared. Where a later AppKit
/// reads differently nothing is touched and `muted` says so, which fails IT-351.
#[cfg(feature = "test-hooks")]
mod mute {
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {
        fn NSBeep();
    }

    /// Where the flag word is; 0: not found (or not looked for yet).
    static FLAGS: AtomicUsize = AtomicUsize::new(0);

    /// `mov rax, [rip + offset]` · `test al, 1` near the start of `NSBeep`: the word it tests.
    #[cfg(target_arch = "x86_64")]
    fn find() -> Option<usize> {
        let code = NSBeep as *const u8;
        (0..48).find_map(|i| {
            // SAFETY: the first bytes of a function of at least 96.
            let bytes: [u8; 9] = std::array::from_fn(|k| unsafe { *code.add(i + k) });
            let [0x48, 0x8b, 0x05, a, b, c, d, 0xa8, 0x01] = bytes else {
                return None;
            };
            let offset = i32::from_le_bytes([a, b, c, d]) as isize;
            Some((code as usize + i + 7).wrapping_add_signed(offset))
        })
    }

    /// `adrp xN, page` · `ldr x8, [xN, #offset]` · `tbz w8, #0, …` near the start of `NSBeep`: the word it tests.
    #[cfg(not(target_arch = "x86_64"))]
    fn find() -> Option<usize> {
        let code = NSBeep as *const u32;
        (0..16).find_map(|i| {
            // SAFETY: the first instructions of a function of at least 60.
            let (adrp, ldr, tbz) = unsafe { (*code.add(i), *code.add(i + 1), *code.add(i + 2)) };
            let register = adrp & 31;
            let matches = adrp & 0x9f00_0000 == 0x9000_0000
                && ldr & 0xffc0_0000 == 0xf940_0000
                && (ldr >> 5) & 31 == register
                && ldr & 31 == 8
                && tbz & 0xfff8_001f == 0x3600_0008;
            if !matches {
                return None;
            }
            let pages = ((((adrp >> 5) & 0x7_ffff) << 2) | ((adrp >> 29) & 3)) as i32;
            let pages = (pages << 11) >> 11; // 21 bits, signed
            let at = (code as usize + i * 4) & !0xfff;
            let page = at.wrapping_add_signed((pages as isize) << 12);
            Some(page + (((ldr >> 10) & 0xfff) as usize) * 8)
        })
    }

    /// Clears the flags (again: AppKit may set them anew when the user's sound settings change).
    pub fn apply() {
        let mut at = FLAGS.load(Ordering::Relaxed);
        if at == 0 {
            at = find().unwrap_or(0);
            FLAGS.store(at, Ordering::Relaxed);
        }
        if at != 0 {
            // SAFETY: AppKit's own writable word, as `NSBeep` reads it.
            unsafe { (at as *mut u64).write_volatile(0) };
        }
    }

    /// Whether the alert is off: `None` where the flags weren't found.
    pub fn muted() -> Option<bool> {
        let at = FLAGS.load(Ordering::Relaxed);
        // SAFETY: as in `apply`.
        (at != 0).then(|| unsafe { (at as *const u64).read_volatile() } & 3 == 0)
    }
}

/// Whether this test's browser can play the alert sound at all (`mute`).
#[cfg(feature = "test-hooks")]
pub fn muted() -> Option<bool> {
    mute::muted()
}

/// How many alert sounds were kept from playing (`silence`).
static KEPT_BEEPS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(feature = "test-hooks")]
pub fn kept_beeps() -> usize {
    KEPT_BEEPS.load(std::sync::atomic::Ordering::Relaxed)
}

/// A key nothing handled makes AppKit play the system's alert sound: a key-down that falls off the end of the
/// responder chain (`noResponderFor:`), and a command nothing takes (`doCommandBySelector:`; Escape's
/// `cancelOperation:` on a page with nothing to cancel). A browser stays silent there: a page takes the keys
/// it wants, and the rest mean nothing. And the sound plays whichever app is in front: a test that sent Escape to a
/// page, or an agent's key a page didn't take, beeped at the user from a browser they can't see. Here both
/// ends do nothing. Sounds AppKit makes for other reasons (an edit a text field refuses) stay.
fn silence() {
    use objc2::ffi::{class_getInstanceMethod, method_setImplementation};
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    extern "C-unwind" fn no_responder(_this: &AnyObject, _cmd: Sel, _for: Sel) {
        KEPT_BEEPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    // SAFETY: the replacement has `noResponderFor:`'s signature and needs nothing of the original.
    let imp: Imp = unsafe { std::mem::transmute(no_responder as *const ()) };
    // Each class that has its own (a class that inherits it gives the inherited one, replaced once more).
    for class in [c"NSResponder", c"NSView", c"NSWindow", c"NSApplication"] {
        let Some(class) = AnyClass::get(class) else {
            continue;
        };
        unsafe {
            let method = class_getInstanceMethod(class, objc2::sel!(noResponderFor:));
            if !method.is_null() {
                method_setImplementation(method.cast_mut(), imp);
            }
        }
    }
    // The other end: a command nothing takes (Escape's `cancelOperation:` on a page with nothing to cancel) plays
    // the same sound from `-[NSResponder doCommandBySelector:]`, when the receiver doesn't respond and has no next
    // responder. There it does nothing; everywhere else it is AppKit's own.
    static ORIGINAL: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();
    extern "C-unwind" fn do_command(this: &objc2_app_kit::NSResponder, cmd: Sel, command: Sel) {
        if !this.respondsToSelector(command) && unsafe { this.nextResponder() }.is_none() {
            KEPT_BEEPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        // SAFETY: AppKit's own method, with its signature.
        let original: extern "C-unwind" fn(&objc2_app_kit::NSResponder, Sel, Sel) =
            unsafe { std::mem::transmute(*ORIGINAL.get().expect("set before it is called")) };
        original(this, cmd, command);
    }
    if let Some(class) = AnyClass::get(c"NSResponder") {
        // SAFETY: the replacement has the method's signature.
        unsafe {
            let method = class_getInstanceMethod(class, objc2::sel!(doCommandBySelector:));
            if !method.is_null() && ORIGINAL.get().is_none() {
                let imp: Imp = std::mem::transmute(do_command as *const ());
                if let Some(original) = method_setImplementation(method.cast_mut(), imp) {
                    let _ = ORIGINAL.set(original);
                }
            }
        }
    }
}

/// Covers `window` entirely, or uncovers it, without showing anything: under the desktop picture, which hides
/// whatever is below it (the test hook that needs a window to count as occluded whatever else the screen shows).
#[cfg(feature = "test-hooks")]
pub fn cover(window: &NSWindow, cover: bool) {
    let under = unsafe { CGWindowLevelForKey(MINIMUM_LEVEL_KEY) as isize };
    window.setLevel(if cover { under } else { 0 });
}

/// For the test hooks: the app's windows a person could see (none, in a run nobody watches).
#[cfg(feature = "test-hooks")]
pub fn seen(mtm: MainThreadMarker) -> usize {
    NSApplication::sharedApplication(mtm)
        .windows()
        .iter()
        .filter(|w| w.isVisible() && w.alphaValue() > 0.0)
        .count()
}

#[cfg(test)]
mod tests {
    use super::asked;

    #[test]
    fn headless_hosts_and_background_runs_are_unseen() {
        assert!(asked(Some("1"), false));
        assert!(asked(Some(""), false));
        assert!(!asked(None, false), "the user's browser");
        assert!(!asked(Some("shown"), false), "a test watched by eye");
        assert!(asked(None, true), "a headless host");
        assert!(asked(Some("shown"), true), "a headless host never shows");
    }
}
