//! `PWWebView`: WKWebView with the browser's context menu adjustments.
//! - "Open Link in New Window" becomes "Open Link in New Tab" (WebKit's action already opens a tab through the
//!   popup hook) plus "Open Link in Background Tab".
//! - Cut / Copy / Paste are always present in text contexts (editable fields, selections).
//! - "Search With Google" searches in a new tab here. WebKit's own item calls the macOS service, which opens the
//!   default browser.

use std::cell::Cell;

use objc2::rc::{Retained, Weak};
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{NSEvent, NSMenu, NSMenuItem, NSUserInterfaceItemIdentification};
use objc2_foundation::{NSRect, NSString};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};

thread_local! {
    /// Set by "Open Link in Background Tab" just before WebKit's open-link action runs; the popup hook reads it.
    /// When it was set: WebKit asks for the popup after a round trip to the web process, so it holds briefly.
    /// The flags name the web view whose menu set them: only that page's next popup is meant (another tab's, an
    /// agent's above all, isn't).
    static NEXT_POPUP_IN_BACKGROUND: Cell<Option<(std::time::Instant, usize)>> = const { Cell::new(None) };
    /// "Open Link" was chosen: a popup WebKit asks for next (a `target=_blank` link) opens in the same tab.
    static NEXT_POPUP_HERE: Cell<Option<(std::time::Instant, usize)>> = const { Cell::new(None) };
    /// Test hooks: the item to choose in the next page context menu, and the titles that menu had.
    static PICK: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static SEEN: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
    /// Per web view: its pinch (see `Pinch`).
    static PINCH: std::cell::RefCell<std::collections::HashMap<usize, Pinch>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

/// A web view's pinch: whether one is under way and how magnified it has made the page so far, and which one ended
/// last (only that one's look-after may set the size).
#[derive(Clone, Copy, Default)]
struct Pinch {
    on: bool,
    live: f64,
    ended: u64,
}

#[cfg(feature = "test-hooks")]
/// Test hooks: the next page context menu chooses the item titled `title` as soon as it opens.
pub fn pick_next_menu_item(title: String) {
    PICK.with(|p| *p.borrow_mut() = Some(title));
    SEEN.with(|s| *s.borrow_mut() = None);
}

#[cfg(feature = "test-hooks")]
/// Test hooks: the titles of the last menu `pick_next_menu_item` chose from.
pub fn picked_menu_titles() -> Option<Vec<String>> {
    SEEN.with(|s| s.borrow().clone())
}

/// Consumes the "open the next popup in this tab" flag ("Open Link" on a `target=_blank` link).
pub fn take_popup_here(webview: &WKWebView) -> bool {
    take(&NEXT_POPUP_HERE, webview)
}

/// Consumes a flag set by `webview`'s menu in the last 2 s (another web view's leaves it be).
fn take(
    flag: &'static std::thread::LocalKey<Cell<Option<(std::time::Instant, usize)>>>,
    webview: &WKWebView,
) -> bool {
    let me = webview as *const WKWebView as usize;
    flag.with(|c| match c.get() {
        Some((t, w)) if w == me => {
            c.set(None);
            t.elapsed() < std::time::Duration::from_secs(2)
        }
        _ => false,
    })
}

/// Consumes the "open the next popup in the background" flag.
pub fn take_background_popup(opener: &WKWebView) -> bool {
    take(&NEXT_POPUP_IN_BACKGROUND, opener)
}

const OPEN_LINK: &str = "WKMenuItemIdentifierOpenLink";
const OPEN_LINK_NEW_WINDOW: &str = "WKMenuItemIdentifierOpenLinkInNewWindow";
const SEARCH_WEB: &str = "WKMenuItemIdentifierSearchWeb";
/// Items WebKit adds when the context menu is about text (a selection or an editable field).
const TEXT_CONTEXT: &[&str] = &[
    "WKMenuItemIdentifierLookUp",
    "WKMenuItemIdentifierTranslate",
    "WKMenuItemIdentifierSearchWeb",
    "WKMenuItemIdentifierSpellingMenu",
    "WKMenuItemIdentifierFontMenu",
    "WKMenuItemIdentifierSpeechMenu",
];

define_class!(
    #[unsafe(super(WKWebView, objc2_app_kit::NSView, objc2_app_kit::NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWWebView"]
    pub struct PwWebView;

    impl PwWebView {
        #[unsafe(method(willOpenMenu:withEvent:))]
        fn will_open_menu(&self, menu: &NSMenu, event: &NSEvent) {
            unsafe {
                let _: () = msg_send![super(self), willOpenMenu: menu, withEvent: event];
            }
            adjust_menu(self.mtm(), menu, self as *const PwWebView as usize);
            search_here(self, menu);
            if let Some(title) = PICK.with(|p| p.borrow_mut().take()) {
                choose(menu, &title);
            }
        }

        /// A pinch magnifies the page, never below its normal size. WebKit lets a pinch pull a page in to
        /// three quarters and springs it back: the page caved in from the window's edges, and on a site with a
        /// sticky header the header stayed while the rest moved. Here a step that would take the page under its
        /// normal size isn't passed on, so at normal size pinching out does nothing. The gesture's beginning and end
        /// always are: WebKit ends the gesture (and brings a page under its size back to it) only on its end, and a
        /// swallowed end left the page magnified, with nothing to bring it back (2026-11-28).
        #[unsafe(method(magnifyWithEvent:))]
        fn magnify(&self, event: &NSEvent) {
            use objc2_app_kit::NSEventPhase;
            let key = self as *const PwWebView as usize;
            let phase = event.phase();
            let delta = event.magnification();
            // How magnified the page is now. A hard pinch out from well over normal took the page far under it on a
            // trackpad (2026-11-29), which the web view's reading alone should have stopped: it may lag behind a fast
            // pinch. So the pinch's size is also followed here, as WebKit grows it: each step multiplies it.
            let now = PINCH.with(|p| {
                let mut p = p.borrow_mut();
                let e = p.entry(key).or_default();
                if phase.contains(NSEventPhase::Began) || !e.on {
                    *e = Pinch {
                        on: true,
                        live: unsafe { self.magnification() },
                        ..*e
                    };
                }
                // Whichever is smaller: the web view's reading when it follows the pinch, the pinch's own when not.
                e.live.min(unsafe { self.magnification() })
            });
            let edge = phase
                .intersects(NSEventPhase::Began | NSEventPhase::Ended | NSEventPhase::Cancelled);
            if !edge && pinch_would_shrink(now, delta) {
                return;
            }
            PINCH.with(|p| {
                if let Some(e) = p.borrow_mut().get_mut(&key) {
                    e.live = now * (1.0 + delta);
                }
            });
            let _: () = unsafe { msg_send![super(self), magnifyWithEvent: event] };
            // The steps not passed on can leave the page a little over its size when the fingers lift: back to it,
            // once WebKit has settled the gesture. It settles in its own time (its committed size reads in between),
            // so it is looked at for a while. Only after the last pinch, and never while another is under way: a
            // size set in the middle of WebKit's own (a pinch draws the page scaled until it ends) left the page
            // drawn in pieces at different sizes, some black, and wider than the window (2026-11-29).
            if phase.intersects(NSEventPhase::Ended | NSEventPhase::Cancelled) {
                let pinch = PINCH.with(|p| {
                    let mut p = p.borrow_mut();
                    let e = p.entry(key).or_default();
                    e.on = false;
                    e.ended += 1;
                    e.ended
                });
                let me = Weak::from_retained(&self.retain());
                let looks = std::cell::Cell::new(0u32);
                let last = std::cell::Cell::new(None::<f64>);
                let snap = block2::RcBlock::new(move |timer: std::ptr::NonNull<objc2_foundation::NSTimer>| {
                    looks.set(looks.get() + 1);
                    let latest = PINCH.with(|p| {
                        p.borrow()
                            .get(&key)
                            .is_some_and(|e| !e.on && e.ended == pinch)
                    });
                    let done = match me.load() {
                        _ if !latest => true,
                        Some(me) => {
                            let m = unsafe { me.magnification() };
                            // Settled: the same reading twice. A page under its normal size goes back too, whatever
                            // left it there.
                            let settled = last.replace(Some(m)) == Some(m);
                            if settled && (m < 1.0 || (m > 1.0 && m < PINCH_SNAP)) {
                                unsafe {
                                    me.setMagnification_centeredAtPoint(
                                        1.0,
                                        objc2_foundation::NSPoint::new(0.0, 0.0),
                                    );
                                }
                                true
                            } else {
                                looks.get() >= PINCH_SETTLE_LOOKS
                            }
                        }
                        None => true,
                    };
                    if done {
                        unsafe { timer.as_ref().invalidate() };
                    }
                });
                unsafe {
                    objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.1, true, &snap);
                }
            }
        }
    }
);

/// A page left magnified by less than this after a pinch goes back to its normal size: what the steps not passed on
/// (each would have taken it under) can leave over it.
const PINCH_SNAP: f64 = 1.16;
/// How many times (0.1 s apart) the page is looked at after a pinch, for WebKit to settle it.
const PINCH_SETTLE_LOOKS: u32 = 15;

/// Whether a pinch step of `delta` (an event's magnification: what it adds as a share of the current one) would take
/// a page magnified `now` times under its normal size.
fn pinch_would_shrink(now: f64, delta: f64) -> bool {
    delta < 0.0 && now * (1.0 + delta) < 1.0
}

/// Chooses `title` in an opening menu, as a person would: once it is tracking, close it and run the item.
fn choose(menu: &NSMenu, title: &str) {
    let titles: Vec<String> = menu
        .itemArray()
        .iter()
        .map(|i| i.title().to_string())
        .collect();
    let index = titles.iter().position(|t| t == title);
    SEEN.with(|s| *s.borrow_mut() = Some(titles));
    let Some(index) = index else { return };
    let menu = menu.retain();
    let block = block2::RcBlock::new(move || {
        menu.cancelTrackingWithoutAnimation();
        menu.performActionForItemAtIndex(index as isize);
    });
    // Common modes: the menu's tracking loop doesn't run the default mode.
    unsafe {
        let modes =
            objc2_foundation::NSArray::from_slice(&[objc2_foundation::NSRunLoopCommonModes]);
        objc2_foundation::NSRunLoop::mainRunLoop().performInModes_block(&modes, &block);
    }
}

pub fn new(mtm: MainThreadMarker, config: &WKWebViewConfiguration) -> Retained<WKWebView> {
    let this = PwWebView::alloc(mtm);
    let this: Retained<PwWebView> =
        unsafe { msg_send![this, initWithFrame: NSRect::ZERO, configuration: config] };
    Retained::into_super(this)
}

fn identifier(item: &NSMenuItem) -> String {
    item.identifier().map(|i| i.to_string()).unwrap_or_default()
}

/// Replaces WebKit's "Search With Google" (the macOS service: the default browser) with a search in a new tab next to
/// this one, for the selection.
fn search_here(webview: &PwWebView, menu: &NSMenu) {
    let Some(index) = menu
        .itemArray()
        .iter()
        .position(|i| identifier(&i) == SEARCH_WEB)
    else {
        return;
    };
    let weak = Weak::from_retained(&webview.retain());
    let item = crate::ui::menu_item(webview.mtm(), pw_i18n::PAGE_MENU_SEARCH_GOOGLE, move || {
        if let Some(window) = weak.load().and_then(|w| w.window()) {
            crate::app::search_selection(window.windowNumber());
        }
    });
    menu.removeItemAtIndex(index as isize);
    menu.insertItem_atIndex(&item, index as isize);
}

fn adjust_menu(mtm: MainThreadMarker, menu: &NSMenu, webview: usize) {
    let items: Vec<Retained<NSMenuItem>> = menu.itemArray().iter().collect();

    // "Open Link" always opens here. WebKit follows the link's target, so a `target=_blank` link went to a new tab:
    // ours takes its place (WebKit's, hidden, still does the opening) and turns the popup it asks for into this tab.
    if let Some(index) = items.iter().position(|i| identifier(i) == OPEN_LINK) {
        let original = &items[index];
        let weak_menu = Weak::from_retained(&menu.retain());
        let weak_item = Weak::from_retained(original);
        let here = crate::ui::menu_item(mtm, &original.title().to_string(), move || {
            let (Some(menu), Some(item)) = (weak_menu.load(), weak_item.load()) else {
                return;
            };
            let index = menu.indexOfItem(&item);
            if index >= 0 {
                NEXT_POPUP_HERE.with(|c| c.set(Some((std::time::Instant::now(), webview))));
                menu.performActionForItemAtIndex(index);
            }
        });
        original.setHidden(true);
        menu.insertItem_atIndex(&here, index as isize);
    }

    if let Some(index) = items
        .iter()
        .position(|i| identifier(i) == OPEN_LINK_NEW_WINDOW)
    {
        let open = &items[index];
        open.setTitle(&NSString::from_str(pw_i18n::PAGE_MENU_OPEN_LINK_NEW_TAB));
        let weak_menu = Weak::from_retained(&menu.retain());
        let weak_item = Weak::from_retained(open);
        let background =
            crate::ui::menu_item(mtm, pw_i18n::PAGE_MENU_OPEN_LINK_BACKGROUND, move || {
                let (Some(menu), Some(item)) = (weak_menu.load(), weak_item.load()) else {
                    return;
                };
                let index = menu.indexOfItem(&item);
                if index >= 0 {
                    // Expires on its own if WebKit opens no popup, so an unrelated later one isn't affected.
                    NEXT_POPUP_IN_BACKGROUND
                        .with(|c| c.set(Some((std::time::Instant::now(), webview))));
                    menu.performActionForItemAtIndex(index);
                }
            });
        menu.insertItem_atIndex(&background, (index + 1) as isize);
    }

    let has = |action: Sel| items.iter().any(|i| i.action() == Some(action));
    let text_context = items
        .iter()
        .any(|i| TEXT_CONTEXT.contains(&identifier(i).as_str()));
    if text_context && !(has(sel!(cut:)) && has(sel!(copy:)) && has(sel!(paste:))) {
        // Standard edit items, routed through the responder chain; AppKit disables what doesn't apply.
        let entries = [
            (pw_i18n::MENU_EDIT_CUT, sel!(cut:)),
            (pw_i18n::MENU_EDIT_COPY, sel!(copy:)),
            (pw_i18n::MENU_EDIT_PASTE, sel!(paste:)),
        ];
        let mut at = 0isize;
        for (title, action) in entries {
            if has(action) {
                continue;
            }
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    Some(action),
                    &NSString::from_str(""),
                )
            };
            menu.insertItem_atIndex(&item, at);
            at += 1;
        }
        if at > 0 {
            menu.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pinch_would_shrink;

    #[test]
    fn a_pinch_never_goes_under_the_normal_size() {
        // At normal size, pinching out does nothing; pinching in magnifies.
        assert!(pinch_would_shrink(1.0, -0.01));
        assert!(!pinch_would_shrink(1.0, 0.05));
        assert!(!pinch_would_shrink(1.0, 0.0));
        // Magnified, a pinch out comes back toward normal, and stops there (what is left over is snapped back when
        // the gesture ends).
        assert!(!pinch_would_shrink(2.0, -0.1));
        assert!(!pinch_would_shrink(1.2, -0.1));
        assert!(pinch_would_shrink(1.05, -0.1));
    }
}
