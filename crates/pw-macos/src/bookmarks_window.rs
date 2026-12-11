//! Bookmarks editor: Bookmarks → Edit Bookmarks (⌥⌘B). A window listing the bookmarks in their order (the
//! bookmarks bar's order): drag a row to move it, double-click to open it in a new tab, the pencil (or Edit…) to
//! change its name and address, the trash (or Delete) to remove it. The same Edit Bookmark sheet and Delete serve
//! the bookmarks bar's right-click menu. Built when first opened and kept, like the history window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSScrollView, NSTextField,
    NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSString};
use pw_core::bookmarks::Bookmark;

use crate::ui::{self, Mouse, PwView, colors};

const WIDTH: f64 = 560.0;
const HEIGHT: f64 = 520.0;
const ROW: f64 = 44.0;
const TOP: f64 = 6.0;
/// How far the pointer moves with the button down before a press becomes a drag.
const DRAG_THRESHOLD: f64 = 4.0;

struct Row {
    view: Retained<PwView>,
    url: String,
}

struct Open {
    window: Retained<NSWindow>,
    list: Retained<PwView>,
    scroll: Retained<NSScrollView>,
    empty: Retained<NSTextField>,
    rows: RefCell<Vec<Row>>,
}

thread_local! {
    static OPEN: RefCell<Option<Rc<Open>>> = const { RefCell::new(None) };
}

fn open_window() -> Option<Rc<Open>> {
    OPEN.with(|o| o.borrow().clone())
}

/// Opens the window (builds it on first use), or brings it front.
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
    rebuild(mtm, &open);
    open.window.makeKeyAndOrderFront(None);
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

/// The bookmark list changed: the window, when it shows, lists it again.
pub fn refresh_if_open() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if let Some(open) = open_window()
        && open.window.isVisible()
    {
        rebuild(mtm, &open);
    }
}

fn bookmarks() -> Vec<Bookmark> {
    crate::app::with_state(|s| s.bookmarks.items().to_vec()).unwrap_or_default()
}

fn row_y(index: usize) -> f64 {
    TOP + index as f64 * ROW
}

fn rebuild(mtm: MainThreadMarker, open: &Open) {
    for row in open.rows.borrow_mut().drain(..) {
        row.view.removeFromSuperview();
    }
    let list = bookmarks();
    let width = open.scroll.contentSize().width;
    open.empty.setHidden(!list.is_empty());
    let mut rows = Vec::new();
    for (i, b) in list.iter().enumerate() {
        let view = make_row(mtm, b, i, width);
        open.list.addSubview(&view);
        rows.push(Row {
            view,
            url: b.url.clone(),
        });
    }
    let height = (row_y(list.len()) + TOP).max(open.scroll.contentSize().height);
    open.list.setFrame(ui::rect(0.0, 0.0, width, height));
    *open.rows.borrow_mut() = rows;
}

fn make_row(mtm: MainThreadMarker, b: &Bookmark, index: usize, width: f64) -> Retained<PwView> {
    let row = PwView::new(mtm);
    row.setFrame(ui::rect(8.0, row_y(index), width - 16.0, ROW));
    row.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    let hover = Rc::new(Cell::new(false));
    let h = hover.clone();
    row.on_layer(move |_, l| {
        let fill = h.get().then(colors::fill_hover);
        ui::style_layer(l, fill.as_deref(), None, 7.0);
    });
    row.set_accessibility(
        unsafe { objc2_app_kit::NSAccessibilityButtonRole },
        &b.title,
    );
    let row_w = width - 16.0;

    let grip = ui::passive_image_view(mtm, ui::symbol("line.3.horizontal", "").as_deref());
    grip.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
    grip.setFrame(ui::rect(10.0, (ROW - 14.0) / 2.0, 14.0, 14.0));
    row.addSubview(&grip);
    let icon = ui::passive_image_view(
        mtm,
        crate::favicon::key(&b.url)
            .and_then(|k| crate::favicon::get(&k))
            .or_else(|| ui::symbol("globe", ""))
            .as_deref(),
    );
    icon.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    icon.setFrame(ui::rect(34.0, (ROW - 16.0) / 2.0, 16.0, 16.0));
    row.addSubview(&icon);
    let text_w = row_w - 60.0 - 70.0;
    let name = ui::passive_label(mtm, &b.title, 13.0);
    name.setFrame(ui::rect(60.0, 6.0, text_w, 17.0));
    name.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    row.addSubview(&name);
    let address = ui::passive_label(mtm, &b.url, 11.0);
    address.setTextColor(Some(&NSColor::secondaryLabelColor()));
    address.setFrame(ui::rect(60.0, 24.0, text_w, 14.0));
    address.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    row.addSubview(&address);

    // Edit and delete show while the pointer is over the row.
    let url = b.url.clone();
    let edit = ui::circle_button(mtm, "pencil", pw_i18n::BOOKMARKS_EDIT(), 12.0, move || {
        let url = url.clone();
        crate::window::defer(move || edit_in_manager(&url));
    });
    let url = b.url.clone();
    let delete = ui::circle_button(mtm, "trash", pw_i18n::BOOKMARKS_DELETE(), 12.0, move || {
        let url = url.clone();
        crate::window::defer(move || delete_bookmark(&url));
    });
    for (b, x) in [(&edit, row_w - 62.0), (&delete, row_w - 34.0)] {
        b.setFrame(ui::rect(x, (ROW - 24.0) / 2.0, 24.0, 24.0));
        b.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        b.setHidden(true);
        row.addSubview(b);
    }

    let url = b.url.clone();
    row.on_mouse(move |v, m| match m {
        Mouse::Entered | Mouse::Exited => {
            let on = m == Mouse::Entered;
            hover.set(on);
            edit.setHidden(!on);
            delete.setHidden(!on);
            v.setNeedsDisplay(true);
        }
        Mouse::Down { clicks } if clicks >= 2 => {
            let url = url.clone();
            crate::window::defer(move || open_in_new_tab(&url, true));
        }
        Mouse::Down { .. } => track_press(&url),
        _ => {}
    });
    let url = b.url.clone();
    row.on_press(move || {
        let url = url.clone();
        crate::window::defer(move || open_in_new_tab(&url, true));
    });
    let url = b.url.clone();
    row.on_context_menu(move || bookmark_menu(mtm, &url, false));
    row
}

/// A press on a row: past a few points it becomes a drag that moves the row, and the others make room; the list
/// takes the new order when the button goes up.
fn track_press(url: &str) {
    use objc2_app_kit::{NSEventMask, NSEventType};
    let Some(open) = open_window() else { return };
    let Some(from) = open.rows.borrow().iter().position(|r| r.url == url) else {
        return;
    };
    let mtm = open.window.mtm();
    let Some(start) = objc2_app_kit::NSApplication::sharedApplication(mtm).currentEvent() else {
        return;
    };
    let start = open
        .list
        .convertPoint_fromView(start.locationInWindow(), None)
        .y;
    let count = open.rows.borrow().len();
    let mut dragging = false;
    let mut target = from;
    loop {
        let Some(e) = open
            .window
            .nextEventMatchingMask(NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp)
        else {
            break;
        };
        if e.r#type() == NSEventType::LeftMouseUp {
            break;
        }
        let y = open
            .list
            .convertPoint_fromView(e.locationInWindow(), None)
            .y;
        if !dragging && (y - start).abs() < DRAG_THRESHOLD {
            continue;
        }
        if !dragging {
            dragging = true;
            let rows = open.rows.borrow();
            open.list.addSubview_positioned_relativeTo(
                &rows[from].view,
                objc2_app_kit::NSWindowOrderingMode::Above,
                None,
            );
        }
        let top = (row_y(from) + y - start).clamp(row_y(0), row_y(count.saturating_sub(1)));
        target = (((top - TOP) / ROW).round().max(0.0) as usize).min(count.saturating_sub(1));
        lay_out_drag(&open, from, target, top);
        open.list.autoscroll(&e);
    }
    if !dragging {
        return;
    }
    let url = url.to_string();
    // After this event: the list is rebuilt, and this row's view goes with it.
    crate::window::defer(move || {
        if target == from || !move_bookmark(&url, target) {
            refresh_if_open();
        }
    });
}

/// The rows while one moves: it follows the pointer (`top`), the others shift to make room at `target`.
fn lay_out_drag(open: &Open, from: usize, target: usize, top: f64) {
    for (i, row) in open.rows.borrow().iter().enumerate() {
        let f = row.view.frame();
        let y = if i == from {
            top
        } else {
            let slot = match (i, from < target) {
                (i, true) if i > from && i <= target => i - 1,
                (i, false) if i >= target && i < from => i + 1,
                (i, _) => i,
            };
            row_y(slot)
        };
        row.view.setFrameOrigin(NSPoint::new(f.origin.x, y));
    }
}

fn move_bookmark(url: &str, to: usize) -> bool {
    crate::app::edit_bookmarks(|b| b.move_to(url, to))
}

fn delete_bookmark(url: &str) {
    crate::app::edit_bookmarks(|b| {
        let had = b.contains(url);
        b.remove(url);
        had
    });
}

/// Opens a bookmark in a new tab of the frontmost browser window.
fn open_in_new_tab(url: &str, activate: bool) {
    let url = url.to_string();
    crate::app::in_front_window(|w| {
        w.open_tab(pw_core::tabs::Owner::Human, Some(&url), activate);
    });
}

fn edit_in_manager(url: &str) {
    if let Some(open) = open_window() {
        edit_sheet(open.window.mtm(), &open.window, url);
    }
}

/// A bookmark's right-click menu: Open in New Tab, Edit…, Delete; on the bookmarks bar also Edit Bookmarks….
pub fn bookmark_menu(
    mtm: MainThreadMarker,
    url: &str,
    on_bar: bool,
) -> Retained<objc2_app_kit::NSMenu> {
    let menu = objc2_app_kit::NSMenu::new(mtm);
    let u = url.to_string();
    menu.addItem(&ui::menu_item(
        mtm,
        pw_i18n::BOOKMARKS_OPEN_NEW_TAB(),
        move || {
            let u = u.clone();
            crate::window::defer(move || open_in_new_tab(&u, false));
        },
    ));
    let u = url.to_string();
    menu.addItem(&ui::menu_item(mtm, pw_i18n::BOOKMARKS_EDIT(), move || {
        let u = u.clone();
        crate::window::defer(move || {
            // On the bookmarks bar the sheet comes down from that window; in the editor, from it.
            if on_bar {
                let mut done = false;
                crate::app::in_front_window(|w| {
                    edit_sheet(mtm, w.ns_window(), &u);
                    done = true;
                });
                if !done {
                    edit_in_manager(&u);
                }
            } else {
                edit_in_manager(&u);
            }
        });
    }));
    let u = url.to_string();
    menu.addItem(&ui::menu_item(
        mtm,
        pw_i18n::BOOKMARKS_DELETE(),
        move || {
            let u = u.clone();
            crate::window::defer(move || delete_bookmark(&u));
        },
    ));
    if on_bar {
        menu.addItem(&objc2_app_kit::NSMenuItem::separatorItem(mtm));
        menu.addItem(&ui::menu_item(
            mtm,
            pw_i18n::MENU_BOOKMARKS_EDIT_ALL(),
            move || {
                crate::window::defer(move || show(mtm));
            },
        ));
    }
    menu
}

/// The Edit Bookmark sheet on `window`: the bookmark's name and address; Save changes them. An address that isn't
/// one (words to search for) keeps the old address.
pub fn edit_sheet(mtm: MainThreadMarker, window: &NSWindow, url: &str) {
    let Some(bookmark) = bookmarks().into_iter().find(|b| b.url == url) else {
        return;
    };
    if window.attachedSheet().is_some() {
        return;
    }
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(pw_i18n::BOOKMARKS_EDIT_TITLE()));
    alert.addButtonWithTitle(&NSString::from_str(pw_i18n::BOOKMARKS_SAVE()));
    alert.addButtonWithTitle(&NSString::from_str(pw_i18n::DIALOG_CANCEL()));
    let view = NSView::new(mtm);
    view.setFrame(ui::rect(0.0, 0.0, 320.0, 60.0));
    let field = |caption: &str, value: &str, y: f64| -> Retained<NSTextField> {
        let label = ui::label(mtm, caption, 12.0);
        label.setAlignment(objc2_app_kit::NSTextAlignment::Right);
        label.setFrame(ui::rect(0.0, y + 3.0, 64.0, 16.0));
        view.addSubview(&label);
        let f = NSTextField::new(mtm);
        f.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
        f.setStringValue(&NSString::from_str(value));
        f.setFrame(ui::rect(72.0, y, 248.0, 22.0));
        if let Some(cell) = f.cell() {
            cell.setScrollable(true);
            cell.setWraps(false);
        }
        view.addSubview(&f);
        f
    };
    // NSView isn't flipped: y grows upwards.
    let name = field(pw_i18n::BOOKMARKS_NAME(), &bookmark.title, 34.0);
    let address = field(pw_i18n::BOOKMARKS_ADDRESS(), &bookmark.url, 4.0);
    unsafe { name.setNextKeyView(Some(&address)) };
    alert.setAccessoryView(Some(&view));
    alert.layout();
    alert.window().setInitialFirstResponder(Some(&name));
    let url = bookmark.url.clone();
    let block = block2::RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
        if response != objc2_app_kit::NSAlertFirstButtonReturn {
            return;
        }
        let title = name.stringValue().to_string();
        let new_url = address.stringValue().to_string();
        let url = url.clone();
        crate::window::defer(move || {
            save_edit(&url, &title, &new_url);
        });
    });
    alert.beginSheetModalForWindow_completionHandler(window, Some(&block));
}

/// Saves an edited bookmark: its name, and its address when the text is one (resolved as typed in the address field).
fn save_edit(url: &str, title: &str, new_url: &str) -> bool {
    let resolved = match pw_core::input::resolve(new_url, pw_core::input::DEFAULT_SEARCH) {
        Some(pw_core::input::Resolved::Url(u)) => Some(u),
        _ => None,
    };
    crate::app::edit_bookmarks(|b| {
        let mut changed = b.rename(url, title);
        if let Some(new) = resolved.as_deref()
            && new != url
        {
            changed |= b.set_url(url, new);
        }
        changed
    })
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
    window.setTitle(&NSString::from_str(pw_i18n::BOOKMARKS_WINDOW_TITLE()));
    window.setContentMinSize(objc2_foundation::NSSize::new(380.0, 280.0));

    let root = PwView::new(mtm);
    root.setFrame(ui::rect(0.0, 0.0, WIDTH, HEIGHT));
    let scroll = NSScrollView::new(mtm);
    scroll.setFrame(ui::rect(0.0, 0.0, WIDTH, HEIGHT));
    scroll.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setDrawsBackground(false);
    let list = PwView::new(mtm);
    list.setFrame(ui::rect(0.0, 0.0, WIDTH, HEIGHT));
    list.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    scroll.setDocumentView(Some(&list));
    root.addSubview(&scroll);

    let empty = ui::label(mtm, pw_i18n::BOOKMARKS_EMPTY(), 13.0);
    empty.setTextColor(Some(&NSColor::secondaryLabelColor()));
    empty.setAlignment(objc2_app_kit::NSTextAlignment::Center);
    empty.setFrame(ui::rect(20.0, 40.0, WIDTH - 40.0, 18.0));
    empty.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    list.addSubview(&empty);

    window.setContentView(Some(&root));
    Open {
        window,
        list,
        scroll,
        empty,
        rows: RefCell::new(Vec::new()),
    }
}

/// Test hooks: whether it shows, and its rows (name, address) in order.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_state() -> serde_json::Value {
    let rows: Vec<serde_json::Value> = bookmarks()
        .iter()
        .map(|b| serde_json::json!({ "title": b.title, "url": b.url }))
        .collect();
    let shown = open_window().map(|o| (o.window.isVisible(), o.rows.borrow().len()));
    serde_json::json!({
        "open": shown.is_some_and(|(v, _)| v),
        "listed": shown.map(|(_, n)| n).unwrap_or(0),
        "rows": rows,
    })
}

/// Test hooks: "move:<from>:<to>" (a drag ending there), "delete:<n>", "edit:<n>:<name>\t<address>" (the Edit
/// Bookmark sheet saved), "menu:<n>" (the row's right-click menu titles), "open:<n>" (a double-click).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_action(mtm: MainThreadMarker, action: &str) -> Result<serde_json::Value, String> {
    let list = bookmarks();
    let at = |n: &str| -> Result<String, String> {
        n.parse::<usize>()
            .ok()
            .and_then(|i| list.get(i))
            .map(|b| b.url.clone())
            .ok_or_else(|| format!("no bookmark {n}"))
    };
    let (verb, rest) = action.split_once(':').ok_or("action:<args>")?;
    match verb {
        "move" => {
            let (from, to) = rest.split_once(':').ok_or("move:<from>:<to>")?;
            let to = to.parse::<usize>().map_err(|e| e.to_string())?;
            Ok(serde_json::json!(move_bookmark(&at(from)?, to)))
        }
        "delete" => {
            delete_bookmark(&at(rest)?);
            Ok(serde_json::Value::Null)
        }
        "edit" => {
            let (n, values) = rest.split_once(':').ok_or("edit:<n>:<name>\\t<address>")?;
            let (title, address) = values.split_once('\t').ok_or("<name>\\t<address>")?;
            Ok(serde_json::json!(save_edit(&at(n)?, title, address)))
        }
        "menu" => {
            let menu = bookmark_menu(mtm, &at(rest)?, false);
            let titles: Vec<String> = menu
                .itemArray()
                .iter()
                .map(|i| i.title().to_string())
                .collect();
            Ok(serde_json::json!(titles))
        }
        "open" => {
            open_in_new_tab(&at(rest)?, true);
            Ok(serde_json::Value::Null)
        }
        other => Err(format!("unknown bookmarks window action: {other}")),
    }
}
