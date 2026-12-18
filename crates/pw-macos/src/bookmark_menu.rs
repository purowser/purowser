//! A bookmark's right-click menu on the bookmarks bar (Open in New Tab, Edit…, Delete, Edit Bookmarks…) and the
//! Edit Bookmark sheet it opens on the window. The bookmarks themselves are listed, moved and edited on the
//! browser's own page, `purowser://bookmarks`.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSAlert, NSTextField, NSView, NSWindow};
use objc2_foundation::NSString;
use pw_core::bookmarks::Bookmark;

use crate::ui;

fn bookmarks() -> Vec<Bookmark> {
    crate::app::with_state(|s| s.bookmarks.items().to_vec()).unwrap_or_default()
}

fn delete_bookmark(url: &str) {
    crate::app::edit_bookmarks(|b| {
        let had = b.contains(url);
        b.remove(url);
        had
    });
}

/// Opens a bookmark in a new background tab of the frontmost browser window.
fn open_in_new_tab(url: &str) {
    let url = url.to_string();
    crate::app::in_front_window(|w| {
        w.open_tab(pw_core::tabs::Owner::Human, Some(&url), false);
    });
}

/// Where the bookmarks are listed and edited.
const BOOKMARKS_PAGE: &str = "purowser://bookmarks";

/// A bookmark's right-click menu on the bookmarks bar: Open in New Tab, Edit…, Delete, then Edit Bookmarks….
pub fn bookmark_menu(mtm: MainThreadMarker, url: &str) -> Retained<objc2_app_kit::NSMenu> {
    let menu = objc2_app_kit::NSMenu::new(mtm);
    let u = url.to_string();
    menu.addItem(&ui::menu_item(
        mtm,
        pw_i18n::BOOKMARKS_OPEN_NEW_TAB(),
        move || {
            let u = u.clone();
            crate::window::defer(move || open_in_new_tab(&u));
        },
    ));
    let u = url.to_string();
    menu.addItem(&ui::menu_item(mtm, pw_i18n::BOOKMARKS_EDIT(), move || {
        let u = u.clone();
        // The sheet comes down from the window whose bar it is.
        crate::window::defer(move || {
            crate::app::in_front_window(|w| edit_sheet(mtm, w.ns_window(), &u));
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
    menu.addItem(&objc2_app_kit::NSMenuItem::separatorItem(mtm));
    menu.addItem(&ui::menu_item(
        mtm,
        pw_i18n::MENU_BOOKMARKS_EDIT_ALL(),
        move || {
            crate::window::defer(move || crate::app::show_internal_page(mtm, BOOKMARKS_PAGE));
        },
    ));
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
