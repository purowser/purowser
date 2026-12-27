//! A pop-up list (`<select>`) an agent picks from. Pressed, a list asks the app for its menu; for an agent's page the
//! menu is answered here and never shown: an expected pick is chosen after the moment a hand takes over a menu, and
//! WebKit then tells the page as it does after a person's pick (`input`, `change`, no `mouseup` or `click`: the menu
//! took the button's release). A menu an agent's page asks for with no pick expected (a press on a list by
//! `act.click`) is closed unchanged, never shown. The user's own lists open their menu as ever.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::{NSApplication, NSEvent, NSEventMask, NSEventType, NSMenu};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSPoint};

/// The pick an agent expects for the next menu a page's web view opens.
#[derive(Debug, Clone, Copy)]
pub struct Pick {
    /// The menu item's index (an option's index among the list's items, group labels included).
    pub item: isize,
    /// How long a hand takes over the menu.
    pub dwell: Duration,
}

/// What became of a pick once its menu came.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Answered {
    /// The item that was chosen when the menu came.
    pub was: isize,
    /// The item asked for, if the menu had it.
    pub chosen: Option<isize>,
}

thread_local! {
    /// By web view address.
    static PICKS: RefCell<HashMap<usize, Pick>> = RefCell::new(HashMap::new());
    static ANSWERS: RefCell<HashMap<usize, Answered>> = RefCell::new(HashMap::new());
    /// Windows whose made-up pointer events after a menu answered here are being looked for, until when.
    static AFTER: RefCell<HashMap<isize, Instant>> = RefCell::new(HashMap::new());
    /// A pick is waiting out its dwell: another menu meanwhile gets none (waits never nest).
    static LINGERING: Cell<bool> = const { Cell::new(false) };
}

/// The system's `popUpMenu:…` of each class it was taken from.
static SHOWN: Mutex<Vec<(usize, Imp)>> = Mutex::new(Vec::new());

const POP_UP: &str =
    "popUpMenu:atLocation:width:forView:withSelectedItem:withFont:withFlags:withOptions:";

type PopUp = unsafe extern "C-unwind" fn(
    *mut AnyObject,
    Sel,
    *mut AnyObject,
    NSPoint,
    f64,
    *mut AnyObject,
    isize,
    *mut AnyObject,
    usize,
    *mut AnyObject,
);

/// The system's implementation for `this`'s class (or the nearest class above it that was taken).
fn shown_for(this: *mut AnyObject) -> Option<Imp> {
    let shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    let mut class = unsafe { objc2::ffi::object_getClass(this) };
    while !class.is_null() {
        if let Some((_, imp)) = shown.iter().find(|(c, _)| *c == class as usize) {
            return Some(*imp);
        }
        class = unsafe { objc2::ffi::class_getSuperclass(class) };
    }
    None
}

unsafe extern "C-unwind" fn pop_up(
    this: *mut AnyObject,
    cmd: Sel,
    menu: *mut AnyObject,
    location: NSPoint,
    width: f64,
    view: *mut AnyObject,
    selected: isize,
    font: *mut AnyObject,
    flags: usize,
    options: *mut AnyObject,
) {
    // The view a list's menu is shown for is one WebKit adds to the page's web view for the purpose.
    let host: usize = if view.is_null() {
        0
    } else {
        let sup: *mut AnyObject = unsafe { msg_send![view, superview] };
        sup as usize
    };
    let pick = (host != 0)
        .then(|| PICKS.with(|p| p.borrow_mut().remove(&host)))
        .flatten();
    let agents = host != 0 && crate::net::agent_view(host);
    let Some(pick) = pick else {
        if agents {
            // An agent's page never shows a menu on the user's screen: it closes unchanged.
            return;
        }
        if crate::unseen::on() {
            return crate::kept_menus::keep(menu, view, None);
        }
        if let Some(shown) = shown_for(this) {
            let shown: PopUp = unsafe { std::mem::transmute(shown) };
            unsafe {
                shown(
                    this, cmd, menu, location, width, view, selected, font, flags, options,
                )
            };
        }
        return;
    };
    linger(pick.dwell);
    let count: isize = unsafe { msg_send![menu, numberOfItems] };
    let chosen = (0..count)
        .contains(&pick.item)
        .then_some(pick.item)
        .filter(|&i| {
            let item: *mut AnyObject = unsafe { msg_send![menu, itemAtIndex: i] };
            !item.is_null() && unsafe { msg_send![item, isEnabled] }
        });
    if let Some(i) = chosen {
        // The item's own action, as a person's choice sends it: the list's cell takes it as its selection.
        let _: () = unsafe { msg_send![menu, performActionForItemAtIndex: i] };
    }
    ANSWERS.with(|a| {
        a.borrow_mut().insert(
            host,
            Answered {
                was: selected,
                chosen,
            },
        )
    });
    // WebKit follows a menu with a made-up release, then a move to wherever the user's real pointer is (`after`).
    let window: isize = unsafe {
        let w: *mut AnyObject = msg_send![view, window];
        if w.is_null() {
            0
        } else {
            msg_send![w, windowNumber]
        }
    };
    AFTER.with(|a| {
        a.borrow_mut()
            .insert(window, Instant::now() + Duration::from_millis(500))
    });
}

/// Waits as long as a hand takes over a menu, the app answering everything else meanwhile (the user's own input
/// included: unlike a shown menu, this one takes none of it). Never inside another wait: a second one is cut to
/// nothing.
fn linger(dwell: Duration) {
    if dwell.is_zero() || LINGERING.with(Cell::get) {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    LINGERING.with(|l| l.set(true));
    let app = NSApplication::sharedApplication(mtm);
    let until = Instant::now() + dwell;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let date = NSDate::dateWithTimeIntervalSinceNow(left.as_secs_f64().min(0.05));
        let event: Option<Retained<NSEvent>> = unsafe {
            app.nextEventMatchingMask_untilDate_inMode_dequeue(
                NSEventMask::Any,
                Some(&date),
                NSDefaultRunLoopMode,
                true,
            )
        };
        if let Some(event) = event {
            app.sendEvent(&event);
        }
    }
    LINGERING.with(|l| l.set(false));
}

/// Once, at launch: the app's menus come through `pop_up`. Without AppKit's entry for them (another macOS), picks
/// go another way (`ready` says so), and an agent's page could show a menu: `act.select` never presses a list then.
pub fn install(mtm: MainThreadMarker) {
    let sel = Sel::register(&std::ffi::CString::new(POP_UP).expect("no NUL"));
    // The menu a list's cell shows, and a plain one: the same implementation class on the systems seen, each taken
    // if not.
    let cell: Option<Retained<AnyObject>> =
        AnyClass::get(c"NSPopUpButtonCell").and_then(|c| unsafe {
            let cell: Option<Retained<AnyObject>> = msg_send![c, new];
            cell
        });
    let from_cell: Option<Retained<NSMenu>> = cell.and_then(|c| unsafe { msg_send![&*c, menu] });
    let menus: Vec<Retained<NSMenu>> = from_cell
        .into_iter()
        .chain(Some(NSMenu::new(mtm)))
        .collect();
    let mut classes: Vec<*const AnyClass> = vec![];
    for menu in &menus {
        let has: bool = unsafe { msg_send![&**menu, respondsToSelector: sel!(_menuImpl)] };
        if !has {
            continue;
        }
        let imp: *mut AnyObject = unsafe { msg_send![&**menu, _menuImpl] };
        if imp.is_null() {
            continue;
        }
        let class = unsafe { objc2::ffi::object_getClass(imp) };
        if !class.is_null() && !classes.contains(&class) {
            classes.push(class);
        }
    }
    let ours: Imp = unsafe { std::mem::transmute(pop_up as *const ()) };
    let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    for class in classes {
        // SAFETY: the method exists on the class (checked), and the replacement has its signature.
        unsafe {
            let method = objc2::ffi::class_getInstanceMethod(class, sel);
            if method.is_null() {
                continue;
            }
            // A class that inherits the method from another taken here shares that one's entry: replaced once.
            let current = objc2::ffi::method_getImplementation(method);
            if current.is_some_and(|c| c as usize == ours as usize) {
                continue;
            }
            if let Some(system) = objc2::ffi::method_setImplementation(method.cast_mut(), ours) {
                shown.push((class as usize, system));
            }
        }
    }
}

/// Whether `imp` is this module's entry for AppKit's `popUpMenu:…`.
pub fn is_ours(imp: Imp) -> bool {
    imp as usize == pop_up as *const () as usize
}

/// Whether an agent's pick can be answered without a menu on screen.
pub fn ready() -> bool {
    !SHOWN.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

/// The next menu the web view at `view` opens is answered with `pick` (main thread). `None` clears it.
pub fn expect(view: usize, pick: Option<Pick>) {
    PICKS.with(|p| match pick {
        Some(k) => {
            p.borrow_mut().insert(view, k);
        }
        None => {
            p.borrow_mut().remove(&view);
        }
    });
    ANSWERS.with(|a| a.borrow_mut().remove(&view));
}

/// The answer to `view`'s last expected pick, once its menu came (main thread).
pub fn answered(view: usize) -> Option<Answered> {
    ANSWERS.with(|a| a.borrow().get(&view).copied())
}

/// What `sendEvent:` does with WebKit's made-up events after a menu answered here: the move to the user's real
/// pointer (carried into a page that never saw it go there) is dropped (`Some(true)`); the release goes straight to
/// its window (`Some(false)`), past the filter that keeps the user's input from a watched agent's page: it ends the
/// press as for a person. `None`: not one of them.
pub fn after_menu(event: &NSEvent) -> Option<bool> {
    let kind = event.r#type();
    if !matches!(kind, NSEventType::MouseMoved | NSEventType::LeftMouseUp) {
        return None;
    }
    let window = event.windowNumber();
    AFTER.with(|a| {
        let mut a = a.borrow_mut();
        let until = *a.get(&window)?;
        if Instant::now() > until {
            a.remove(&window);
            return None;
        }
        match kind {
            NSEventType::MouseMoved if event.eventNumber() == 0 => {
                a.remove(&window);
                Some(true)
            }
            NSEventType::LeftMouseUp => Some(false),
            _ => None,
        }
    })
}
