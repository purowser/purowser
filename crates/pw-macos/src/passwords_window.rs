//! Purowser → Passwords…: the user's saved passwords, searchable, with Show, Copy and Delete. Showing
//! or copying a password asks for Touch ID or the login password first (LocalAuthentication); once passed, the
//! window stays unlocked for `UNLOCKED_SECS` or until it closes. Built when first opened and kept, like the history
//! window.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSColor, NSFont, NSPasteboard,
    NSScrollView, NSSearchField, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSError, NSString};
use pw_core::passwords::Saved;

use crate::ui::{self, PwView, Target, colors};

const WIDTH: f64 = 600.0;
const HEIGHT: f64 = 500.0;
const TOP: f64 = 56.0;
const ROW: f64 = 44.0;
const PAD: f64 = 20.0;
/// How long one authentication keeps the window unlocked.
const UNLOCKED_SECS: f64 = 120.0;
/// A copied password leaves the clipboard after this long, if nothing else was copied since.
const CLIPBOARD_SECS: f64 = 90.0;
/// How long Copied shows after a copy.
const COPIED_SECS: f64 = 1.5;

#[link(name = "LocalAuthentication", kind = "framework")]
unsafe extern "C" {}

struct Open {
    window: Retained<NSWindow>,
    search: Retained<NSSearchField>,
    list: Retained<PwView>,
    scroll: Retained<NSScrollView>,
    rows: RefCell<Vec<Saved>>,
    row_views: RefCell<Vec<Retained<PwView>>>,
    /// The rows whose password shows, and the buttons that show it (a click copies it).
    revealed: RefCell<HashMap<usize, Retained<NSButton>>>,
    /// Each row's Copy button (it says Copied for a moment), its Show button (Hide while shown), and where its
    /// username line ends.
    copy_buttons: RefCell<Vec<Retained<NSButton>>>,
    show_buttons: RefCell<Vec<Retained<NSButton>>>,
    user_ends: RefCell<Vec<f64>>,
    /// `NSDate.timeIntervalSinceReferenceDate` until which the window is unlocked.
    unlocked_until: Cell<f64>,
    _targets: RefCell<Vec<Retained<Target>>>,
    _fixed: Vec<Retained<Target>>,
}

/// An authentication waiting for its answer: its context (kept alive), and what the answer does.
type Pending = (Retained<AnyObject>, Box<dyn FnOnce(bool)>);

thread_local! {
    static OPEN: RefCell<Option<Rc<Open>>> = const { RefCell::new(None) };
    /// What an authentication in progress does when it is answered, by id (the reply comes on another queue).
    static PENDING: RefCell<HashMap<u64, Pending>> =
        RefCell::new(HashMap::new());
    static NEXT: Cell<u64> = const { Cell::new(1) };
    /// Test hooks: the answer an authentication gets, without asking (`auth:yes` / `auth:no`).
    #[cfg(feature = "test-hooks")]
    static TEST_AUTH: Cell<Option<bool>> = const { Cell::new(None) };
    /// Test hooks: what a copy put on the clipboard, in place of the real one (tests never touch the user's).
    #[cfg(feature = "test-hooks")]
    static TEST_CLIPBOARD: RefCell<Option<String>> = const { RefCell::new(None) };
}

fn open_window() -> Option<Rc<Open>> {
    OPEN.with(|o| o.borrow().clone())
}

fn now() -> f64 {
    objc2_foundation::NSDate::now().timeIntervalSinceReferenceDate()
}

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
pub fn close() {
    if let Some(o) = open_window() {
        o.window.close();
    }
}

/// Asks the user to prove it is them (Touch ID, or the login password), then runs `then` with the answer.
fn authenticate(mtm: MainThreadMarker, open: &Open, then: impl FnOnce(bool) + 'static) {
    if open.unlocked_until.get() > now() {
        return then(true);
    }
    #[cfg(feature = "test-hooks")]
    if let Some(ok) = TEST_AUTH.with(Cell::get) {
        if ok {
            open.unlocked_until.set(now() + UNLOCKED_SECS);
        }
        return then(ok);
    }
    let _ = mtm;
    let Some(class) = objc2::runtime::AnyClass::get(c"LAContext") else {
        return then(false);
    };
    let context: Retained<AnyObject> = unsafe { msg_send![class, new] };
    let id = NEXT.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    });
    let unlock = {
        let then = Box::new(then);
        Box::new(move |ok: bool| {
            if ok && let Some(o) = open_window() {
                o.unlocked_until.set(now() + UNLOCKED_SECS);
            }
            then(ok)
        }) as Box<dyn FnOnce(bool)>
    };
    // The context stays alive until the answer comes (a released one cancels).
    PENDING.with(|p| p.borrow_mut().insert(id, (context.clone(), unlock)));
    // Called on a private queue: the answer goes back to the main thread.
    let reply = block2::RcBlock::new(move |ok: Bool, _err: *mut NSError| {
        let ok = ok.as_bool();
        dispatch2::DispatchQueue::main().exec_async(move || {
            if let Some((_, f)) = PENDING.with(|p| p.borrow_mut().remove(&id)) {
                f(ok);
            }
        });
    });
    // LAPolicyDeviceOwnerAuthentication (2): Touch ID, or the login password.
    let reason = NSString::from_str(pw_i18n::PASSWORDS_AUTH_REASON());
    let _: () = unsafe {
        msg_send![&*context, evaluatePolicy: 2isize, localizedReason: &*reason, reply: &*reply]
    };
}

fn refresh(mtm: MainThreadMarker, open: &Open) {
    let query = open.search.stringValue().to_string();
    let rows = crate::passwords::list(&query);
    rebuild(mtm, open, rows);
}

fn rebuild(mtm: MainThreadMarker, open: &Open, rows: Vec<Saved>) {
    for v in open.list.subviews().iter() {
        v.removeFromSuperview();
    }
    open.revealed.borrow_mut().clear();
    let mut targets = Vec::new();
    let mut views = Vec::new();
    let mut copy_buttons = Vec::new();
    let mut show_buttons = Vec::new();
    let mut user_ends = Vec::new();
    let width = open.scroll.contentSize().width;
    let mut y = 6.0;
    if rows.is_empty() {
        let empty = ui::label(mtm, pw_i18n::PASSWORDS_EMPTY(), 13.0);
        empty.setTextColor(Some(&NSColor::secondaryLabelColor()));
        empty.setAlignment(objc2_app_kit::NSTextAlignment::Center);
        empty.setFrame(ui::rect(PAD, 40.0, width - 2.0 * PAD, 18.0));
        empty.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        open.list.addSubview(&empty);
        y = 100.0;
    }
    for (i, s) in rows.iter().enumerate() {
        let row = PwView::new(mtm);
        row.setFrame(ui::rect(8.0, y, width - 16.0, ROW));
        row.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        let url = format!("https://{}/", s.site);
        let icon = ui::passive_image_view(
            mtm,
            crate::favicon::key(&url)
                .and_then(|k| crate::favicon::get(&k))
                .or_else(|| ui::symbol("key", ""))
                .as_deref(),
        );
        icon.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        icon.setFrame(ui::rect(12.0, (ROW - 16.0) / 2.0, 16.0, 16.0));
        row.addSubview(&icon);
        let text_w = width - 16.0 - 40.0 - 230.0;
        let site = ui::passive_label(mtm, &s.site, 13.0);
        site.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
            objc2_app_kit::NSFontWeightMedium
        })));
        site.setFrame(ui::rect(40.0, 5.0, text_w, 17.0));
        site.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        row.addSubview(&site);
        let user = if s.username.is_empty() {
            pw_i18n::PASSWORDS_NO_USERNAME()
        } else {
            &s.username
        };
        let user = ui::passive_label(mtm, user, 11.5);
        user.setTextColor(Some(&NSColor::secondaryLabelColor()));
        user.setFrame(ui::rect(40.0, 23.0, text_w, 15.0));
        user.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        user_ends.push(40.0 + user.fittingSize().width.min(text_w * 0.6));
        row.addSubview(&user);
        let mut right = width - 16.0 - 8.0;
        for (title, act) in [
            (pw_i18n::PASSWORDS_DELETE(), Act::Delete),
            (pw_i18n::PASSWORDS_COPY(), Act::Copy),
            (pw_i18n::PASSWORDS_SHOW(), Act::Show),
        ] {
            let target = Target::new(mtm, move || {
                crate::window::defer(move || act_on(mtm, i, act));
            });
            let b = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(title),
                    Some(&target),
                    Some(Target::selector()),
                    mtm,
                )
            };
            b.setControlSize(objc2_app_kit::NSControlSize::Small);
            let bw = b.fittingSize().width.max(62.0);
            right -= bw;
            b.setFrame(ui::rect(right, (ROW - 24.0) / 2.0, bw, 24.0));
            b.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
            row.addSubview(&b);
            right -= 6.0;
            targets.push(target);
            match act {
                Act::Copy => copy_buttons.push(b.clone()),
                Act::Show => show_buttons.push(b.clone()),
                Act::Delete => {}
            }
        }
        let line = PwView::new(mtm);
        line.on_layer(|_, l| ui::style_layer(l, Some(&colors::border()), None, 0.0));
        line.setFrame(ui::rect(40.0, ROW - 0.5, width - 16.0 - 40.0, 0.5));
        line.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        row.addSubview(&line);
        open.list.addSubview(&row);
        views.push(row);
        y += ROW;
    }
    let height = (y + 10.0).max(open.scroll.contentSize().height);
    open.list.setFrame(ui::rect(0.0, 0.0, width, height));
    *open.rows.borrow_mut() = rows;
    *open.row_views.borrow_mut() = views;
    *open.copy_buttons.borrow_mut() = copy_buttons;
    *open.show_buttons.borrow_mut() = show_buttons;
    *open.user_ends.borrow_mut() = user_ends;
    *open._targets.borrow_mut() = targets;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Show,
    Copy,
    Delete,
}

fn act_on(mtm: MainThreadMarker, i: usize, act: Act) {
    let Some(open) = open_window() else { return };
    let Some(s) = open.rows.borrow().get(i).cloned() else {
        return;
    };
    match act {
        Act::Show => {
            if let Some(label) = open.revealed.borrow_mut().remove(&i) {
                label.removeFromSuperview();
                if let Some(b) = open.show_buttons.borrow().get(i) {
                    b.setTitle(&NSString::from_str(pw_i18n::PASSWORDS_SHOW()));
                }
                return;
            }
            authenticate(mtm, &open, move |ok| {
                if ok {
                    reveal(mtm, i, &s);
                }
            });
        }
        Act::Copy => authenticate(mtm, &open, move |ok| {
            if ok {
                let s2 = s.clone();
                // The user's own request: a question refused earlier is put again.
                crate::passwords::ask_again();
                crate::passwords::read_then(&s.site, &s.username, move |p| match p {
                    Ok(p) => {
                        copy_concealed(&p);
                        say_copied(i);
                    }
                    Err(f) => tell_unread(mtm, &s2, f.failure),
                });
            }
        }),
        Act::Delete => ask_to_delete(mtm, &open, s),
    }
}

/// The password, in place of the username line, until Show is pressed again or the list changes.
fn reveal(mtm: MainThreadMarker, i: usize, s: &Saved) {
    let Some(open) = open_window() else { return };
    let Some(row) = open.row_views.borrow().get(i).cloned() else {
        return;
    };
    // Read off the main thread (the Keychain may ask the user first), then shown. The user's own request: a
    // question refused earlier is put again.
    let s2 = s.clone();
    crate::passwords::ask_again();
    crate::passwords::read_then(&s.site, &s.username, move |p| match p {
        Ok(p) => show_revealed(mtm, i, &row, &s2, &p),
        Err(f) => tell_unread(mtm, &s2, f.failure),
    });
}

thread_local! {
    /// The last password that couldn't be opened, and why (for test hooks).
    static UNREAD: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Tells the user a saved password couldn't be opened (Show, Copy), and why: on a sheet, unless no one watches dialogs.
fn tell_unread(mtm: MainThreadMarker, s: &Saved, failure: crate::passwords::Failure) {
    let text = pw_i18n::fill(pw_i18n::PASSWORDS_READ_FAILED(), &[("site", &s.site)]);
    UNREAD.with(|u| *u.borrow_mut() = Some(format!("{text} {}", failure.reason())));
    let Some(open) = open_window() else { return };
    if std::env::var_os("PUROWSER_NO_DIALOGS").is_some() {
        return;
    }
    let alert = objc2_app_kit::NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(&text));
    alert.setInformativeText(&NSString::from_str(failure.reason()));
    alert.addButtonWithTitle(&NSString::from_str(pw_i18n::PASSWORDS_OK()));
    alert.beginSheetModalForWindow_completionHandler(&open.window, None);
}

fn show_revealed(mtm: MainThreadMarker, i: usize, row: &PwView, _s: &Saved, p: &str) {
    let Some(open) = open_window() else { return };
    // The list was rebuilt meanwhile: this row is gone.
    if !open
        .row_views
        .borrow()
        .get(i)
        .is_some_and(|r| std::ptr::eq(&**r, row))
    {
        return;
    }
    // After the username, on its line: the username stays, and nothing is drawn behind the password.
    let x = open.user_ends.borrow().get(i).copied().unwrap_or(40.0) + 12.0;
    let w = (row.frame().size.width - 230.0 - x).max(60.0);
    let password = p.to_string();
    let target = Target::new(mtm, move || {
        copy_concealed(&password);
        say_copied(i);
    });
    let b = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(p),
            Some(&target),
            Some(Target::selector()),
            mtm,
        )
    };
    b.setBordered(false);
    b.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(
        12.0,
        unsafe { objc2_app_kit::NSFontWeightRegular },
    )));
    b.setAlignment(objc2_app_kit::NSTextAlignment::Left);
    b.setToolTip(Some(
        &NSString::from_str(pw_i18n::PASSWORDS_CLICK_TO_COPY()),
    ));
    b.setContentTintColor(Some(&NSColor::labelColor()));
    b.setFrame(ui::rect(x, 21.0, w, 17.0));
    row.addSubview(&b);
    if let Some(show) = open.show_buttons.borrow().get(i) {
        show.setTitle(&NSString::from_str(pw_i18n::PASSWORDS_HIDE()));
    }
    open._targets.borrow_mut().push(target);
    open.revealed.borrow_mut().insert(i, b);
}

/// After a copy: the row's Copy button, and its shown password, say Copied for a moment.
fn say_copied(i: usize) {
    let Some(open) = open_window() else { return };
    let copied = NSString::from_str(pw_i18n::PASSWORDS_COPIED());
    let mut back = Vec::new();
    if let Some(b) = open.copy_buttons.borrow().get(i) {
        back.push((b.clone(), b.title()));
        b.setTitle(&copied);
    }
    if let Some(b) = open.revealed.borrow().get(&i) {
        back.push((b.clone(), b.title()));
        b.setTitle(&copied);
    }
    crate::window::after(COPIED_SECS, move || {
        for (b, title) in back {
            b.setTitle(&title);
        }
    });
}

/// On the clipboard, marked concealed (clipboard managers and history skip it), and gone after `CLIPBOARD_SECS` if
/// nothing else was copied since.
fn copy_concealed(password: &str) {
    #[cfg(feature = "test-hooks")]
    if std::env::var_os("PUROWSER_TEST_CLIPBOARD").is_some() {
        TEST_CLIPBOARD.with(|c| *c.borrow_mut() = Some(password.to_string()));
        return;
    }
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    let text = NSString::from_str(password);
    unsafe {
        board.setString_forType(&text, objc2_app_kit::NSPasteboardTypeString);
        board.setString_forType(
            &NSString::from_str(""),
            &NSString::from_str("org.nspasteboard.ConcealedType"),
        );
    }
    let count = board.changeCount();
    crate::window::after(CLIPBOARD_SECS, move || {
        let board = NSPasteboard::generalPasteboard();
        if board.changeCount() == count {
            board.clearContents();
        }
    });
}

fn ask_to_delete(mtm: MainThreadMarker, open: &Open, s: Saved) {
    let alert = objc2_app_kit::NSAlert::new(mtm);
    let who = if s.username.is_empty() {
        s.site.clone()
    } else {
        format!("{} ({})", s.username, s.site)
    };
    alert.setMessageText(&NSString::from_str(&pw_i18n::fill(
        pw_i18n::PASSWORDS_DELETE_TITLE(),
        &[("who", &who)],
    )));
    alert.setInformativeText(&NSString::from_str(pw_i18n::PASSWORDS_DELETE_MESSAGE()));
    alert.addButtonWithTitle(&NSString::from_str(pw_i18n::PASSWORDS_DELETE()));
    alert.addButtonWithTitle(&NSString::from_str(pw_i18n::DIALOG_CANCEL()));
    let block = block2::RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
        if response == objc2_app_kit::NSAlertFirstButtonReturn {
            let s = s.clone();
            crate::window::defer(move || delete_now(mtm, &s));
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&open.window, Some(&block));
}

fn delete_now(mtm: MainThreadMarker, s: &Saved) {
    if let Err(e) = crate::passwords::remove(&s.site, &s.username) {
        eprintln!("purowser: deleting a password failed: {e}");
    }
    if let Some(open) = open_window() {
        refresh(mtm, &open);
    }
}

const IMPORT_W: f64 = 96.0;

thread_local! {
    /// Test hooks: what the last import did (or why it couldn't).
    static LAST_IMPORT: RefCell<Option<serde_json::Value>> = const { RefCell::new(None) };
}

/// Import…: the user picks the exported file.
fn choose_import(mtm: MainThreadMarker) {
    let Some(open) = open_window() else { return };
    let panel = objc2_app_kit::NSOpenPanel::openPanel(mtm);
    panel.setCanChooseDirectories(false);
    panel.setAllowsMultipleSelection(false);
    panel.setMessage(Some(&NSString::from_str(pw_i18n::PASSWORDS_IMPORT_PICK())));
    let panel_c = panel.clone();
    let block = block2::RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
        if response != objc2_app_kit::NSModalResponseOK {
            return;
        }
        let Some(path) = panel_c
            .URL()
            .and_then(|u| u.path())
            .map(|p| std::path::PathBuf::from(p.to_string()))
        else {
            return;
        };
        crate::window::defer(move || read_import(mtm, path, true));
    });
    panel.beginSheetModalForWindow_completionHandler(&open.window, &block);
}

/// Reads the file off the main thread; `ask`: the user confirms what will be added (test hooks don't ask).
fn read_import(mtm: MainThreadMarker, path: std::path::PathBuf, ask: bool) {
    let p = path.clone();
    crate::passwords::off_main(
        false,
        move || {
            // io-ok: off the main thread (off_main's worker), the file the user picked
            std::fs::read(&p)
                .map_err(|e| e.to_string())
                .and_then(|b| String::from_utf8(b).map_err(|_| "not a text file".to_string()))
                .and_then(|t| pw_core::password_tools::read_csv(&t))
        },
        move |read| match read {
            Err(why) => tell_import(
                mtm,
                &pw_i18n::fill(pw_i18n::PASSWORDS_IMPORT_UNREADABLE(), &[("reason", &why)]),
                None,
                None,
            ),
            Ok(found) if found.passwords.is_empty() => {
                tell_import(mtm, pw_i18n::PASSWORDS_IMPORT_NONE(), None, None)
            }
            Ok(found) if ask && std::env::var_os("PUROWSER_NO_DIALOGS").is_none() => {
                confirm_import(mtm, path, found)
            }
            Ok(found) => import_now(mtm, path, found),
        },
    );
}

fn confirm_import(
    mtm: MainThreadMarker,
    path: std::path::PathBuf,
    found: pw_core::password_tools::Import,
) {
    let Some(open) = open_window() else { return };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let alert = objc2_app_kit::NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(&pw_i18n::fill(
        pw_i18n::PASSWORDS_IMPORT_CONFIRM(),
        &[
            ("count", &found.passwords.len().to_string()),
            ("file", &name),
        ],
    )));
    let mut info = pw_i18n::PASSWORDS_IMPORT_CONFIRM_INFO().to_string();
    if found.skipped > 0 {
        info.push(' ');
        info.push_str(&pw_i18n::fill(
            pw_i18n::PASSWORDS_IMPORT_SKIPPED(),
            &[("count", &found.skipped.to_string())],
        ));
    }
    alert.setInformativeText(&NSString::from_str(&info));
    alert.addButtonWithTitle(&NSString::from_str(pw_i18n::PASSWORDS_IMPORT_GO()));
    alert.addButtonWithTitle(&NSString::from_str(pw_i18n::DIALOG_CANCEL()));
    let found = RefCell::new(Some(found));
    let block = block2::RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
        if response != objc2_app_kit::NSAlertFirstButtonReturn {
            return;
        }
        if let Some(found) = found.borrow_mut().take() {
            let path = path.clone();
            crate::window::defer(move || import_now(mtm, path, found));
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&open.window, Some(&block));
}

fn import_now(
    mtm: MainThreadMarker,
    path: std::path::PathBuf,
    found: pw_core::password_tools::Import,
) {
    let skipped = found.skipped;
    crate::passwords::import_then(found.passwords, move |done| {
        if let Some(open) = open_window() {
            refresh(mtm, &open);
        }
        match done {
            Ok(r) => {
                LAST_IMPORT.with(|l| {
                    *l.borrow_mut() = Some(
                        serde_json::json!({ "added": r.added, "kept": r.kept, "skipped": skipped }),
                    )
                });
                let mut text = pw_i18n::fill(
                    pw_i18n::PASSWORDS_IMPORT_DONE(),
                    &[("added", &r.added.to_string())],
                );
                if r.kept > 0 {
                    text.push(' ');
                    text.push_str(&pw_i18n::fill(
                        pw_i18n::PASSWORDS_IMPORT_KEPT(),
                        &[("count", &r.kept.to_string())],
                    ));
                }
                tell_import(
                    mtm,
                    &text,
                    Some(pw_i18n::PASSWORDS_IMPORT_TRASH_INFO()),
                    Some(path),
                );
            }
            Err(f) => tell_import(
                mtm,
                &pw_i18n::fill(
                    pw_i18n::PASSWORDS_IMPORT_FAILED(),
                    &[("reason", f.failure.reason())],
                ),
                None,
                None,
            ),
        }
    });
}

/// Says how it went; after an import, offers to move the file (passwords in plain text) to the Trash.
fn tell_import(
    mtm: MainThreadMarker,
    text: &str,
    info: Option<&str>,
    trash: Option<std::path::PathBuf>,
) {
    if trash.is_none() {
        LAST_IMPORT.with(|l| *l.borrow_mut() = Some(serde_json::json!({ "error": text })));
    }
    let Some(open) = open_window() else { return };
    if std::env::var_os("PUROWSER_NO_DIALOGS").is_some() {
        return;
    }
    let alert = objc2_app_kit::NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(text));
    if let Some(info) = info {
        alert.setInformativeText(&NSString::from_str(info));
    }
    if trash.is_some() {
        alert.addButtonWithTitle(&NSString::from_str(pw_i18n::PASSWORDS_IMPORT_TRASH()));
        alert.addButtonWithTitle(&NSString::from_str(pw_i18n::PASSWORDS_IMPORT_KEEP_FILE()));
    } else {
        alert.addButtonWithTitle(&NSString::from_str(pw_i18n::PASSWORDS_OK()));
    }
    let block = block2::RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
        if response != objc2_app_kit::NSAlertFirstButtonReturn {
            return;
        }
        if let Some(path) = &trash {
            let url = objc2_foundation::NSURL::fileURLWithPath(&NSString::from_str(
                &path.to_string_lossy(),
            ));
            let _ = objc2_foundation::NSFileManager::defaultManager()
                .trashItemAtURL_resultingItemURL_error(&url, None);
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&open.window, Some(&block));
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
    window.setTitle(&NSString::from_str(pw_i18n::PASSWORDS_TITLE()));
    window.setContentMinSize(objc2_foundation::NSSize::new(460.0, 300.0));

    let root = PwView::new(mtm);
    root.setFrame(ui::rect(0.0, 0.0, WIDTH, HEIGHT));
    let mut fixed = Vec::new();

    let search = NSSearchField::new(mtm);

    search.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
    search.setPlaceholderString(Some(&NSString::from_str(pw_i18n::PASSWORDS_SEARCH())));
    search.setSendsSearchStringImmediately(true);
    search.setFrame(ui::rect(
        PAD,
        16.0,
        WIDTH - 2.0 * PAD - IMPORT_W - 8.0,
        26.0,
    ));
    search.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
    // Import…: passwords exported from another browser or password manager (CSV).
    let import_target = Target::new(mtm, move || choose_import(mtm));
    let import = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(pw_i18n::PASSWORDS_IMPORT()),
            Some(&import_target),
            Some(Target::selector()),
            mtm,
        )
    };
    import.setFrame(ui::rect(WIDTH - PAD - IMPORT_W, 14.0, IMPORT_W, 30.0));
    import.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
    fixed.push(import_target);
    root.addSubview(&import);
    let search_target = Target::new(mtm, move || {
        if let Some(open) = open_window() {
            refresh(mtm, &open);
        }
    });
    unsafe {
        search.setTarget(Some(&search_target));
        search.setAction(Some(Target::selector()));
    }
    fixed.push(search_target);
    root.addSubview(&search);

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
        rows: RefCell::new(Vec::new()),
        row_views: RefCell::new(Vec::new()),
        revealed: RefCell::new(HashMap::new()),
        copy_buttons: RefCell::new(Vec::new()),
        show_buttons: RefCell::new(Vec::new()),
        user_ends: RefCell::new(Vec::new()),
        unlocked_until: Cell::new(0.0),
        _targets: RefCell::new(Vec::new()),
        _fixed: fixed,
    }
}

/// Test hooks: whether it shows, and its rows (site, username, and how many characters a shown password has: never
/// the password).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_state() -> serde_json::Value {
    match open_window() {
        None => serde_json::json!({ "open": false, "rows": [] }),
        Some(o) => {
            let revealed = o.revealed.borrow();
            let rows: Vec<serde_json::Value> = o
                .rows
                .borrow()
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    serde_json::json!({
                        "site": s.site,
                        "username": s.username,
                        "shown_chars": revealed.get(&i).map(|b| b.title().to_string().chars().count()),
                    })
                })
                .collect();
            let unread = UNREAD.with(|u| u.borrow().clone());
            let copy_titles: Vec<String> = o
                .copy_buttons
                .borrow()
                .iter()
                .map(|b| b.title().to_string())
                .collect();
            #[cfg(feature = "test-hooks")]
            let copied = TEST_CLIPBOARD.with(|c| c.borrow().as_ref().map(|p| p.chars().count()));
            #[cfg(not(feature = "test-hooks"))]
            let copied: Option<usize> = None;
            serde_json::json!({
                "open": o.window.isVisible(),
                "rows": rows,
                "unread": unread,
                "copy_titles": copy_titles,
                "copied_chars": copied,
                "import": LAST_IMPORT.with(|l| l.borrow().clone()),
            })
        }
    }
}

/// Test hooks: "auth:yes|no|ask" (how authentication answers), "search:<text>", "show:<n>", "delete:<n>" (as
/// confirmed), "lock" (forget the unlock).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_action(mtm: MainThreadMarker, action: &str) -> bool {
    #[cfg(feature = "test-hooks")]
    if let Some(a) = action.strip_prefix("auth:") {
        TEST_AUTH.with(|t| {
            t.set(match a {
                "yes" => Some(true),
                "no" => Some(false),
                _ => None,
            })
        });
        return true;
    }
    let Some(open) = open_window() else {
        return false;
    };
    let nth = |p: &str| action.strip_prefix(p).and_then(|n| n.parse::<usize>().ok());
    if let Some(q) = action.strip_prefix("search:") {
        open.search.setStringValue(&NSString::from_str(q));
        refresh(mtm, &open);
        return true;
    }
    if let Some(i) = nth("show:") {
        act_on(mtm, i, Act::Show);
        return true;
    }
    if let Some(i) = nth("copy:") {
        act_on(mtm, i, Act::Copy);
        return true;
    }
    if let Some(i) = nth("click:") {
        let b = open.revealed.borrow().get(&i).cloned();
        return b.is_some_and(|b| {
            // SAFETY: a click on our own button, on the main thread.
            unsafe { b.performClick(None) };
            true
        });
    }
    if let Some(i) = nth("delete:") {
        let Some(s) = open.rows.borrow().get(i).cloned() else {
            return false;
        };
        delete_now(mtm, &s);
        return true;
    }
    if action == "lock" {
        open.unlocked_until.set(0.0);
        return true;
    }
    if let Some(path) = action.strip_prefix("import:") {
        LAST_IMPORT.with(|l| *l.borrow_mut() = None);
        read_import(mtm, std::path::PathBuf::from(path), false);
        return true;
    }
    false
}
