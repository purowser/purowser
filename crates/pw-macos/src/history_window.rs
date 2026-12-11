//! Show All History: History → Show All History (⌘Y). A window with a search field and the user's history
//! by day, the latest visit first; a click opens the page in a new tab of the frontmost browser window. Clear
//! History… asks first, then forgets it all. Built when first opened and kept, like the settings window. Rows are
//! made for at most `MAX_ROWS` pages, again on each search.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSColor, NSFont, NSScrollView,
    NSSearchField, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSDate, NSDateFormatter, NSString};
use pw_core::history::Entry;

use crate::ui::{self, Mouse, PwView, Target, colors};

const WIDTH: f64 = 620.0;
const HEIGHT: f64 = 560.0;
const TOP: f64 = 56.0;
const ROW: f64 = 40.0;
const DAY: f64 = 32.0;
const PAD: f64 = 20.0;
/// Pages listed at most (the latest), for any search.
const MAX_ROWS: usize = 200;

struct Open {
    window: Retained<NSWindow>,
    search: Retained<NSSearchField>,
    list: Retained<PwView>,
    scroll: Retained<NSScrollView>,
    /// What the list shows: day headings and page rows (test hooks), and each row's address.
    shown: RefCell<Vec<(bool, String)>>,
    urls: RefCell<Vec<String>>,
    _targets: Vec<Retained<Target>>,
}

thread_local! {
    static OPEN: RefCell<Option<Rc<Open>>> = const { RefCell::new(None) };
}

fn open_window() -> Option<Rc<Open>> {
    OPEN.with(|o| o.borrow().clone())
}

/// Opens the window (builds it on first use) with the latest history, or brings it front.
pub fn show(mtm: MainThreadMarker) {
    if crate::app::headless() {
        return;
    }
    let open = match open_window() {
        Some(o) => o,
        None => {
            let o = Rc::new(build(mtm));
            o.window.center();
            OPEN.with(|slot| *slot.borrow_mut() = Some(o.clone()));
            o
        }
    };
    open.search.setStringValue(&NSString::from_str(""));
    refresh(mtm, &open);
    open.window.makeKeyAndOrderFront(None);
    open.window.makeFirstResponder(Some(&open.search));
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
pub fn ns_window() -> Option<Retained<NSWindow>> {
    open_window().map(|o| o.window.clone())
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
pub fn close() {
    if let Some(o) = open_window() {
        o.window.close();
    }
}

/// Lists the pages matching the search field again.
fn refresh(mtm: MainThreadMarker, open: &Open) {
    let query = open.search.stringValue().to_string();
    let entries =
        crate::app::with_state(|s| s.history.recent(&query, MAX_ROWS)).unwrap_or_default();
    rebuild(mtm, open, &entries);
}

fn day_heading(secs: u64) -> String {
    thread_local! {
        static DAY_FORMAT: Retained<NSDateFormatter> = {
            let f = NSDateFormatter::new();
            f.setLocalizedDateFormatFromTemplate(&NSString::from_str("EEEEdMMMMy"));
            f
        };
    }
    let date = NSDate::dateWithTimeIntervalSince1970(secs as f64);
    let calendar = objc2_foundation::NSCalendar::currentCalendar();
    if calendar.isDateInToday(&date) {
        return pw_i18n::HISTORY_TODAY().to_string();
    }
    if calendar.isDateInYesterday(&date) {
        return pw_i18n::HISTORY_YESTERDAY().to_string();
    }
    DAY_FORMAT.with(|f| f.stringFromDate(&date).to_string())
}

fn time_of(secs: u64) -> String {
    thread_local! {
        static TIME_FORMAT: Retained<NSDateFormatter> = {
            let f = NSDateFormatter::new();
            f.setLocalizedDateFormatFromTemplate(&NSString::from_str("jmm"));
            f
        };
    }
    let date = NSDate::dateWithTimeIntervalSince1970(secs as f64);
    TIME_FORMAT.with(|f| f.stringFromDate(&date).to_string())
}

fn host_of(url: &str) -> String {
    crate::favicon::key(url).unwrap_or_else(|| url.to_string())
}

fn rebuild(mtm: MainThreadMarker, open: &Open, entries: &[Entry]) {
    for v in open.list.subviews().iter() {
        v.removeFromSuperview();
    }
    let width = open.scroll.contentSize().width;
    let mut shown = Vec::new();
    let mut urls = Vec::new();
    let mut y = 6.0;
    let mut last_day = String::new();
    if entries.is_empty() {
        let empty = ui::label(mtm, pw_i18n::HISTORY_EMPTY(), 13.0);
        empty.setTextColor(Some(&NSColor::secondaryLabelColor()));
        empty.setAlignment(objc2_app_kit::NSTextAlignment::Center);
        empty.setFrame(ui::rect(PAD, 40.0, width - 2.0 * PAD, 18.0));
        empty.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        open.list.addSubview(&empty);
        y = 100.0;
    }
    for e in entries {
        let day = day_heading(e.last_visit);
        if day != last_day {
            let heading = ui::label(mtm, &day, 12.0);
            heading.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe {
                objc2_app_kit::NSFontWeightSemibold
            })));
            heading.setTextColor(Some(&NSColor::secondaryLabelColor()));
            heading.setFrame(ui::rect(PAD, y + 12.0, width - 2.0 * PAD, 16.0));
            open.list.addSubview(&heading);
            shown.push((false, day.clone()));
            last_day = day;
            y += DAY;
        }
        let row = PwView::new(mtm);
        row.setFrame(ui::rect(8.0, y, width - 16.0, ROW));
        row.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        let hover = Rc::new(Cell::new(false));
        let h = hover.clone();
        row.on_layer(move |_, l| {
            let fill = h.get().then(colors::fill_hover);
            ui::style_layer(l, fill.as_deref(), None, 7.0);
        });
        let url = e.url.clone();
        row.on_mouse(move |v, m| match m {
            Mouse::Entered | Mouse::Exited => {
                hover.set(m == Mouse::Entered);
                v.setNeedsDisplay(true);
            }
            Mouse::Up => open_page(&url),
            _ => {}
        });
        let url = e.url.clone();
        row.on_press(move || open_page(&url));
        let title = if e.title.is_empty() { &e.url } else { &e.title };
        row.set_accessibility(unsafe { objc2_app_kit::NSAccessibilityButtonRole }, title);

        let icon = ui::passive_image_view(
            mtm,
            crate::favicon::key(&e.url)
                .and_then(|k| crate::favicon::get(&k))
                .or_else(|| ui::symbol("globe", ""))
                .as_deref(),
        );
        icon.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        icon.setFrame(ui::rect(12.0, (ROW - 16.0) / 2.0, 16.0, 16.0));
        row.addSubview(&icon);
        let time = ui::passive_label(mtm, &time_of(e.last_visit), 11.5);
        time.setTextColor(Some(&NSColor::secondaryLabelColor()));
        time.setAlignment(objc2_app_kit::NSTextAlignment::Right);
        time.setFrame(ui::rect(width - 16.0 - 12.0 - 70.0, 12.0, 70.0, 15.0));
        time.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        row.addSubview(&time);
        let text_w = width - 16.0 - 40.0 - 100.0;
        let name = ui::passive_label(mtm, title, 13.0);
        name.setFrame(ui::rect(40.0, 4.0, text_w, 17.0));
        name.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        row.addSubview(&name);
        let host = ui::passive_label(mtm, &host_of(&e.url), 11.0);
        host.setTextColor(Some(&NSColor::secondaryLabelColor()));
        host.setFrame(ui::rect(40.0, 21.0, text_w, 14.0));
        host.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        row.addSubview(&host);
        open.list.addSubview(&row);
        shown.push((true, title.to_string()));
        urls.push(e.url.clone());
        y += ROW;
    }
    let height = (y + 10.0).max(open.scroll.contentSize().height);
    open.list.setFrame(ui::rect(0.0, 0.0, width, height));
    open.list
        .scrollPoint(objc2_foundation::NSPoint::new(0.0, 0.0));
    *open.shown.borrow_mut() = shown;
    *open.urls.borrow_mut() = urls;
}

/// A click on a row: the page in a new tab of the frontmost browser window.
fn open_page(url: &str) {
    let url = url.to_string();
    crate::window::defer(move || {
        crate::app::in_front_window(|w| {
            w.open_tab(pw_core::tabs::Owner::Human, Some(&url), true);
        });
    });
}

/// Clear History…: asks first (a sheet on this window), then forgets it all.
fn ask_to_clear(mtm: MainThreadMarker) {
    let Some(open) = open_window() else { return };
    let alert = objc2_app_kit::NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(pw_i18n::HISTORY_CLEAR_TITLE()));
    alert.setInformativeText(&NSString::from_str(pw_i18n::HISTORY_CLEAR_MESSAGE()));
    alert.addButtonWithTitle(&NSString::from_str(pw_i18n::HISTORY_CLEAR_CONFIRM()));
    alert.addButtonWithTitle(&NSString::from_str(pw_i18n::DIALOG_CANCEL()));
    let block = block2::RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
        if response == objc2_app_kit::NSAlertFirstButtonReturn {
            crate::window::defer(move || clear_now(mtm));
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&open.window, Some(&block));
}

/// Forgets all history and shows the empty list.
fn clear_now(mtm: MainThreadMarker) {
    crate::app::clear_history();
    if let Some(open) = open_window() {
        refresh(mtm, &open);
    }
}

fn build(mtm: MainThreadMarker) -> Open {
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            ui::rect(0.0, 0.0, WIDTH, HEIGHT),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Resizable
                | NSWindowStyleMask::Miniaturizable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str(pw_i18n::HISTORY_TITLE()));
    window.setContentMinSize(objc2_foundation::NSSize::new(420.0, 320.0));

    let root = PwView::new(mtm);
    root.setFrame(ui::rect(0.0, 0.0, WIDTH, HEIGHT));
    let mut targets = Vec::new();

    let search = NSSearchField::new(mtm);

    search.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
    search.setPlaceholderString(Some(&NSString::from_str(pw_i18n::HISTORY_SEARCH())));
    search.setSendsSearchStringImmediately(true);
    search.setFrame(ui::rect(PAD, 16.0, WIDTH - 2.0 * PAD - 150.0, 26.0));
    search.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    let search_target = Target::new(mtm, move || {
        if let Some(open) = open_window() {
            refresh(mtm, &open);
        }
    });
    unsafe {
        search.setTarget(Some(&search_target));
        search.setAction(Some(Target::selector()));
    }
    targets.push(search_target);
    root.addSubview(&search);

    let clear_target = Target::new(mtm, move || ask_to_clear(mtm));
    let clear = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(pw_i18n::HISTORY_CLEAR()),
            Some(&clear_target),
            Some(Target::selector()),
            mtm,
        )
    };
    clear.setFrame(ui::rect(WIDTH - PAD - 140.0, 15.0, 140.0, 28.0));
    clear.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
    targets.push(clear_target);
    root.addSubview(&clear);

    let line = PwView::new(mtm);
    line.on_layer(|_, l| ui::style_layer(l, Some(&colors::border()), None, 0.0));
    line.setFrame(ui::rect(0.0, TOP - 0.5, WIDTH, 0.5));
    line.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    root.addSubview(&line);

    let scroll = NSScrollView::new(mtm);
    scroll.setFrame(ui::rect(0.0, TOP, WIDTH, HEIGHT - TOP));
    scroll.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setDrawsBackground(false);
    let list = PwView::new(mtm);
    list.setFrame(ui::rect(0.0, 0.0, WIDTH, HEIGHT - TOP));
    list.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    scroll.setDocumentView(Some(&list));
    root.addSubview(&scroll);

    window.setContentView(Some(&root));
    Open {
        window,
        search,
        list,
        scroll,
        shown: RefCell::new(Vec::new()),
        urls: RefCell::new(Vec::new()),
        _targets: targets,
    }
}

/// Test hooks: whether it shows, and its list (day headings and page titles).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_state() -> serde_json::Value {
    match open_window() {
        None => serde_json::json!({ "open": false, "rows": [] }),
        Some(o) => {
            let rows: Vec<serde_json::Value> = o
                .shown
                .borrow()
                .iter()
                .map(|(page, text)| serde_json::json!({ "kind": if *page { "page" } else { "day" }, "text": text }))
                .collect();
            serde_json::json!({ "open": o.window.isVisible(), "rows": rows })
        }
    }
}

/// Test hooks: "search:<text>", "open_row:<n>" (the n-th page row), "clear" (as confirmed).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_action(mtm: MainThreadMarker, action: &str) -> bool {
    let Some(open) = open_window() else {
        return false;
    };
    if let Some(q) = action.strip_prefix("search:") {
        open.search.setStringValue(&NSString::from_str(q));
        refresh(mtm, &open);
        return true;
    }
    if let Some(n) = action
        .strip_prefix("open_row:")
        .and_then(|n| n.parse::<usize>().ok())
    {
        let url = open.urls.borrow().get(n).cloned();
        return match url {
            Some(u) => {
                open_page(&u);
                true
            }
            None => false,
        };
    }
    if action == "clear" {
        clear_now(mtm);
        return true;
    }
    false
}
