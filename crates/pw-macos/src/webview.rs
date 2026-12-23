//! `PWWebView`: WKWebView with the browser's context menu adjustments.
//! - "Open Link in New Window" becomes "Open Link in New Tab", which opens the link in a tab behind the one the user
//!   is in, as in other browsers (WebKit's action, hidden, still does the opening, through the popup hook).
//! - Cut / Copy / Paste are always present in text contexts (editable fields, selections).
//! - "Search With Google" searches in a new tab here. WebKit's own item calls the macOS service, which opens the
//!   default browser.

use std::cell::Cell;

use objc2::rc::{Retained, Weak};
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSEvent, NSMenu, NSMenuItem, NSUserInterfaceItemIdentification,
};
use objc2_foundation::{NSRect, NSString};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};

thread_local! {
    /// Set by "Open Link in New Tab" just before WebKit's open-link action runs; the popup hook reads it.
    /// When it was set: WebKit asks for the popup after a round trip to the web process, so it holds briefly.
    /// The flags name the web view whose menu set them: only that page's next popup is meant (another tab's, an
    /// agent's above all, isn't).
    static NEXT_POPUP_IN_BACKGROUND: Cell<Option<(std::time::Instant, usize)>> = const { Cell::new(None) };
    /// "Open Link" was chosen: a popup WebKit asks for next (a `target=_blank` link) opens in the same tab.
    static NEXT_POPUP_HERE: Cell<Option<(std::time::Instant, usize)>> = const { Cell::new(None) };
    /// Test hooks: the item to choose in the next page context menu, and the titles that menu had.
    static PICK: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    static SEEN: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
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
const RELOAD: &str = "WKMenuItemIdentifierReload";
const INSPECT: &str = "WKMenuItemIdentifierInspectElement";
const SPELLING_MENU: &str = "WKMenuItemIdentifierSpellingMenu";
/// What marks the editing group a right click on one of the browser's own pages keeps (in a field being typed in).
const OWN_PAGE_KEEPS: &[&str] = &["WKMenuItemIdentifierCopy", "WKMenuItemIdentifierPaste"];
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
        /// WebKit hands a page's drag to the system here; an agent's drag is kept and run by the browser
        /// (`native_drag`): the system's would follow the user's real pointer.
        #[allow(deprecated)]
        #[unsafe(method(dragImage:at:offset:event:pasteboard:source:slideBack:))]
        fn drag_image(
            &self,
            image: Option<&objc2_app_kit::NSImage>,
            at: objc2_foundation::NSPoint,
            offset: objc2_foundation::NSSize,
            event: Option<&NSEvent>,
            pasteboard: Option<&objc2_app_kit::NSPasteboard>,
            source: Option<&objc2::runtime::AnyObject>,
            slide: bool,
        ) {
            let view: &objc2_app_kit::NSView = self;
            match crate::native_drag::handover(view) {
                crate::native_drag::Handover::Run => {
                    let start = event.map(|e| e.locationInWindow()).unwrap_or(at);
                    crate::native_drag::begin(view, image.map(|i| i.retain()), at, start);
                    return;
                }
                crate::native_drag::Handover::Refuse => {
                    crate::native_drag::refuse(view, true);
                    return;
                }
                crate::native_drag::Handover::System => {}
            }
            unsafe {
                let _: () = msg_send![
                    super(self),
                    dragImage: image,
                    at: at,
                    offset: offset,
                    event: event,
                    pasteboard: pasteboard,
                    source: source,
                    slideBack: slide
                ];
            }
        }

        /// A pinch event the page didn't use comes back here (WebKit's own pinch is off): the browser may scale
        /// the page itself (`pinch`). Anything else goes to WebKit's own handling.
        #[unsafe(method(_gestureEventWasNotHandledByWebCore:))]
        fn gesture_not_handled(&self, event: &NSEvent) {
            if crate::pinch::unhandled(self, event) {
                return;
            }
            // WebKit's own (checked: an override of a method the class lost would call nothing).
            let theirs: bool = unsafe {
                msg_send![
                    <WKWebView as objc2::ClassType>::class(),
                    instancesRespondToSelector: sel!(_gestureEventWasNotHandledByWebCore:)
                ]
            };
            if theirs {
                let _: () = unsafe { msg_send![super(self), _gestureEventWasNotHandledByWebCore: event] };
            }
        }

        /// The page has handled a drop: an agent's drag is over for it then.
        #[unsafe(method(_web_didPerformDragOperation:))]
        fn did_perform_drag(&self, handled: bool) {
            // WebKit's own (checked: an override of a method the class lost would call nothing).
            let theirs: bool = unsafe {
                msg_send![
                    <WKWebView as objc2::ClassType>::class(),
                    instancesRespondToSelector: sel!(_web_didPerformDragOperation:)
                ]
            };
            if theirs {
                unsafe {
                    let _: () = msg_send![super(self), _web_didPerformDragOperation: handled];
                }
            }
            crate::native_drag::dropped(self);
        }

        /// The same for a drag WebKit starts as a session (an attachment's): an agent's is ended, never the system's.
        #[unsafe(method_id(beginDraggingSessionWithItems:event:source:))]
        fn begin_dragging(
            &self,
            items: &objc2_foundation::NSArray<objc2::runtime::AnyObject>,
            event: &NSEvent,
            source: &objc2::runtime::AnyObject,
        ) -> Option<Retained<objc2::runtime::AnyObject>> {
            // Its data is in the items, not on the drag pasteboard: an agent's isn't run here, only ended.
            let view: &objc2_app_kit::NSView = self;
            if !matches!(
                crate::native_drag::handover(view),
                crate::native_drag::Handover::System
            ) {
                crate::native_drag::refuse(view, false);
                None
            } else {
                unsafe { msg_send![super(self), beginDraggingSessionWithItems: items, event: event, source: source] }
            }
        }

        #[unsafe(method(willOpenMenu:withEvent:))]
        fn will_open_menu(&self, menu: &NSMenu, event: &NSEvent) {
            unsafe {
                let _: () = msg_send![super(self), willOpenMenu: menu, withEvent: event];
            }
            adjust_menu(self.mtm(), menu, self as *const PwWebView as usize);
            search_here(self, menu);
            page_items(self, menu);
            own_page_items(self, menu);
            typing_items(menu);
            if let Some(title) = PICK.with(|p| p.borrow_mut().take()) {
                choose(menu, &title);
            }
        }

        #[unsafe(method(didCloseMenu:withEvent:))]
        fn did_close_menu(&self, menu: &NSMenu, event: Option<&NSEvent>) {
            unsafe {
                let _: () = msg_send![super(self), didCloseMenu: menu, withEvent: event];
            }
            // What changes typed text is Settings → Typing's: a choice the menu made (after it closes) is undone.
            let (mtm, me) = (self.mtm(), self.retain());
            crate::window::defer(move || crate::typing_changes::reassert(mtm, &me));
        }
    }
);

/// The items of WebKit's menu in a field that change what is typed (Spelling and Grammar → Correct Spelling
/// Automatically, and Substitutions): Settings → Typing has them, one switch for every page. WebKit marks neither
/// with an identifier: the first is the spelling menu's item without one, the second the menu without one that comes
/// right after the spelling menu.
fn typing_items(menu: &NSMenu) {
    let items: Vec<Retained<NSMenuItem>> = menu.itemArray().iter().collect();
    let Some(at) = items.iter().position(|i| identifier(i) == SPELLING_MENU) else {
        return;
    };
    if let Some(spelling) = items[at].submenu() {
        let inside: Vec<Retained<NSMenuItem>> = spelling.itemArray().iter().collect();
        for item in inside {
            if !item.isSeparatorItem() && identifier(&item).is_empty() && item.submenu().is_none() {
                spelling.removeItem(&item);
            }
        }
    }
    if let Some(next) = items.get(at + 1)
        && next.submenu().is_some()
        && identifier(next).is_empty()
    {
        menu.removeItem(next);
    }
}

/// The page's own menu (a right click on the page, not on a link, image or selection: WebKit's has Reload then): Save
/// Page As…, Print… and View Source after it, through the same commands as the menus. "Inspect Element" is WebKit's
/// (developer extras are on); last, after a separator.
fn page_items(webview: &PwWebView, menu: &NSMenu) {
    let mtm = webview.mtm();
    let items: Vec<Retained<NSMenuItem>> = menu.itemArray().iter().collect();
    let Some(reload) = items.iter().position(|i| identifier(i) == RELOAD) else {
        return;
    };
    // To this page's window (its controller), whichever window is key.
    let weak = Weak::from_retained(&webview.retain());
    let send = |sel: objc2::runtime::Sel| {
        let weak = weak.clone();
        move || {
            if let Some(window) = weak.load().and_then(|w| w.window()) {
                let _ = unsafe { window.tryToPerform_with(sel, None) };
            }
        }
    };
    let mut at = reload as isize + 1;
    menu.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), at);
    at += 1;
    for (title, sel) in [
        (pw_i18n::MENU_FILE_SAVE_PAGE(), sel!(savePage:)),
        (pw_i18n::MENU_FILE_PRINT(), sel!(printPage:)),
        (pw_i18n::PAGE_MENU_VIEW_SOURCE(), sel!(viewSource:)),
    ] {
        menu.insertItem_atIndex(&crate::ui::menu_item(mtm, title, send(sel)), at);
        at += 1;
    }
    // Inspect Element last, on its own.
    let items: Vec<Retained<NSMenuItem>> = menu.itemArray().iter().collect();
    if let Some(inspect) = items.iter().find(|i| identifier(i) == INSPECT) {
        let i = menu.indexOfItem(inspect);
        if i > 0 && !menu.itemAtIndex(i - 1).is_some_and(|p| p.isSeparatorItem()) {
            menu.insertItem_atIndex(&NSMenuItem::separatorItem(mtm), i);
        }
        inspect_alone(webview, menu, inspect);
    }
}

/// The Web Inspector takes its part of the page's area by resizing the page: while the Agent Inspector draws the page
/// smaller, the menu's item closes that first, and then does what WebKit's own does.
fn inspect_alone(webview: &PwWebView, menu: &NSMenu, inspect: &Retained<NSMenuItem>) {
    let smaller = unsafe { webview.superview() }.is_some_and(|s| s.frame().size != s.bounds().size);
    let (Some(action), true) = (inspect.action(), smaller) else {
        return;
    };
    let mtm = webview.mtm();
    let weak = Weak::from_retained(&webview.retain());
    let own = inspect.clone();
    let item = crate::ui::menu_item(mtm, &inspect.title().to_string(), move || {
        if let Some(window) = weak.load().and_then(|w| w.window()) {
            let _ = unsafe { window.tryToPerform_with(sel!(closeAgentInspector:), None) };
        }
        let app = NSApplication::sharedApplication(mtm);
        unsafe { app.sendAction_to_from(action, own.target().as_deref(), Some(&own)) };
    });
    let i = menu.indexOfItem(inspect);
    menu.removeItem(inspect);
    menu.insertItem_atIndex(&item, i);
}

/// On one of the browser's own pages a right click opens no menu, except in a field being typed in: there, Cut, Copy
/// and Paste alone. Nothing that would show, save, search or inspect what the page holds (the user's history,
/// passwords).
fn own_page_items(webview: &PwWebView, menu: &NSMenu) {
    if !crate::internal_pages::shows_own(webview) {
        return;
    }
    // The editing group (Cut, Copy, Paste: WebKit names Copy and Paste, not Cut) stays; the rest goes.
    let items: Vec<Retained<NSMenuItem>> = menu.itemArray().iter().collect();
    let editing = |item: &NSMenuItem| {
        let id = identifier(item);
        let action = item
            .action()
            .map(|a| a.name().to_string_lossy().into_owned())
            .unwrap_or_default();
        OWN_PAGE_KEEPS.contains(&id.as_str())
            || ["cut:", "copy:", "paste:"].contains(&action.as_str())
    };
    let mut keep = vec![false; items.len()];
    let mut start = 0;
    for end in 0..=items.len() {
        if end == items.len() || items[end].isSeparatorItem() {
            if items[start..end].iter().any(|i| editing(i)) {
                keep[start..end].fill(true);
            }
            start = end + 1;
        }
    }
    for (item, keep) in items.iter().zip(keep) {
        if !keep {
            menu.removeItem(item);
        }
    }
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
    let item = crate::ui::menu_item(
        webview.mtm(),
        pw_i18n::PAGE_MENU_SEARCH_GOOGLE(),
        move || {
            if let Some(window) = weak.load().and_then(|w| w.window()) {
                crate::app::search_selection(window.windowNumber());
            }
        },
    );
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

        let weak_menu = Weak::from_retained(&menu.retain());
        let weak_item = Weak::from_retained(open);
        let background =
            crate::ui::menu_item(mtm, pw_i18n::PAGE_MENU_OPEN_LINK_NEW_TAB(), move || {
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
        // In WebKit's place (the list was read before ours went in above it: find it again).
        open.setHidden(true);
        let at = menu.indexOfItem(open);
        menu.insertItem_atIndex(&background, at);
    }

    let has = |action: Sel| items.iter().any(|i| i.action() == Some(action));
    let text_context = items
        .iter()
        .any(|i| TEXT_CONTEXT.contains(&identifier(i).as_str()));
    if text_context && !(has(sel!(cut:)) && has(sel!(copy:)) && has(sel!(paste:))) {
        // Standard edit items, routed through the responder chain; AppKit disables what doesn't apply.
        let entries = [
            (pw_i18n::MENU_EDIT_CUT(), sel!(cut:)),
            (pw_i18n::MENU_EDIT_COPY(), sel!(copy:)),
            (pw_i18n::MENU_EDIT_PASTE(), sel!(paste:)),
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
