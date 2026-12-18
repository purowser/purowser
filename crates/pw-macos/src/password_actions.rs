//! What the passwords page asks the browser to do that stays the system's: proving it is the user (Touch ID or the
//! login password, LocalAuthentication), copying a password to the clipboard (concealed, cleared after a while),
//! deleting one (after a sheet), importing an export (the file panel, then a sheet). The sheets come down from the
//! front browser window. The page itself is `internal_passwords`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{NSPasteboard, NSWindow};
use objc2_foundation::{NSError, NSString};
use pw_core::passwords::Saved;

/// How long a proof unlocks the page that asked (its document): Show and Copy ask nothing more meanwhile.
pub const UNLOCKED_SECS: f64 = 120.0;
/// How long a copied password stays on the clipboard if nothing else is copied.
const CLIPBOARD_SECS: f64 = 90.0;

/// An authentication waiting for its answer: its context (kept alive), and what the answer does.
type Pending = (Retained<AnyObject>, Box<dyn FnOnce(bool)>);

thread_local! {
    /// What an authentication in progress does when it is answered, by id (the reply comes on another queue).
    static PENDING: RefCell<HashMap<u64, Pending>> = RefCell::new(HashMap::new());
    static NEXT: Cell<u64> = const { Cell::new(1) };
    /// Test hooks: the answer an authentication gets, without asking (`auth:yes` / `auth:no`). Unset in a test
    /// build, it is no: a test never puts a real Touch ID question on the screen.
    #[cfg(feature = "test-hooks")]
    static TEST_AUTH: Cell<Option<bool>> = const { Cell::new(None) };
    /// Test hooks: what a copy put on the clipboard, in place of the real one (tests never touch the user's).
    #[cfg(feature = "test-hooks")]
    static TEST_CLIPBOARD: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Test hooks: what the last import did (or why it couldn't), and the last password that couldn't be opened.
    static LAST_IMPORT: RefCell<Option<serde_json::Value>> = const { RefCell::new(None) };
    static UNREAD: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn now() -> f64 {
    objc2_foundation::NSDate::now().timeIntervalSinceReferenceDate()
}

/// The front browser window, where the sheets come down from.
fn front_window() -> Option<Retained<NSWindow>> {
    let mut window = None;
    crate::app::in_front_window(|w| window = Some(objc2::Message::retain(w.ns_window())));
    window
}

fn dialogs() -> bool {
    std::env::var_os("PUROWSER_NO_DIALOGS").is_none()
}

/// Asks the user to prove it is them (Touch ID, or the login password), then runs `then` with the answer.
pub fn authenticate(then: impl FnOnce(bool) + 'static) {
    #[cfg(feature = "test-hooks")]
    {
        return then(TEST_AUTH.with(Cell::get).unwrap_or(false));
    }
    #[allow(unreachable_code)]
    let Some(class) = objc2::runtime::AnyClass::get(c"LAContext") else {
        return then(false);
    };
    let context: Retained<AnyObject> = unsafe { msg_send![class, new] };
    let id = NEXT.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    });
    // The context stays alive until the answer comes (a released one cancels).
    PENDING.with(|p| p.borrow_mut().insert(id, (context.clone(), Box::new(then))));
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

/// Why a saved password couldn't be opened, in the user's words (kept for the test hooks too).
pub fn unread_text(s: &Saved, failure: crate::passwords::Failure) -> String {
    let text = pw_i18n::fill(pw_i18n::PASSWORDS_READ_FAILED(), &[("site", &s.site)]);
    let full = format!("{text} {}", failure.reason());
    UNREAD.with(|u| *u.borrow_mut() = Some(full.clone()));
    full
}

/// On the clipboard, marked concealed (clipboard managers and history skip it), and gone after `CLIPBOARD_SECS` if
/// nothing else was copied since.
pub fn copy_concealed(password: &str) {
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

/// Delete asks first, on a sheet with the stored record's words; yes deletes it and tells the page.
pub fn ask_to_delete(mtm: MainThreadMarker, s: Saved) {
    let Some(window) = front_window() else { return };
    if window.attachedSheet().is_some() {
        return;
    }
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
            crate::window::defer(move || delete_now(&s));
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&block));
}

pub fn delete_now(s: &Saved) {
    if let Err(e) = crate::passwords::remove(&s.site, &s.username) {
        eprintln!("purowser: deleting a password failed: {e}");
    }
    crate::internal_pages::changed("passwords");
}

/// Import…: the user picks the exported file, in a panel on the front browser window.
pub fn choose_import(mtm: MainThreadMarker) {
    let Some(window) = front_window() else { return };
    if window.attachedSheet().is_some() {
        return;
    }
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
    panel.beginSheetModalForWindow_completionHandler(&window, &block);
}

/// Reads the file off the main thread; `ask`: the user confirms what will be added (test hooks don't ask).
pub fn read_import(mtm: MainThreadMarker, path: std::path::PathBuf, ask: bool) {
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
            Ok(found) if ask && dialogs() => confirm_import(mtm, path, found),
            Ok(found) => import_now(mtm, path, found),
        },
    );
}

fn confirm_import(
    mtm: MainThreadMarker,
    path: std::path::PathBuf,
    found: pw_core::password_tools::Import,
) {
    let Some(window) = front_window() else { return };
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
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&block));
}

fn import_now(
    mtm: MainThreadMarker,
    path: std::path::PathBuf,
    found: pw_core::password_tools::Import,
) {
    let skipped = found.skipped;
    crate::passwords::import_then(found.passwords, move |done| {
        crate::internal_pages::changed("passwords");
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
    if !dialogs() {
        return;
    }
    let Some(window) = front_window() else { return };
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
    if window.attachedSheet().is_none() {
        alert.beginSheetModalForWindow_completionHandler(&window, Some(&block));
    }
}

/// Test hooks: "auth:yes|no|ask" (how authentication answers; ask: the real question), "import:<path>" (that file,
/// without the panel or the confirming sheet), "delete:<site>\t<username>" (as confirmed), "state" (the last import,
/// the last password that couldn't be opened, and how long the test clipboard's password is).
#[cfg(feature = "test-hooks")]
pub fn hook(mtm: MainThreadMarker, action: &str) -> Result<serde_json::Value, String> {
    if let Some(a) = action.strip_prefix("auth:") {
        TEST_AUTH.with(|t| {
            t.set(match a {
                "yes" => Some(true),
                "no" => Some(false),
                _ => None,
            })
        });
        return Ok(serde_json::Value::Null);
    }
    if let Some(path) = action.strip_prefix("import:") {
        LAST_IMPORT.with(|l| *l.borrow_mut() = None);
        read_import(mtm, std::path::PathBuf::from(path), false);
        return Ok(serde_json::Value::Null);
    }
    if let Some(who) = action.strip_prefix("delete:") {
        let (site, username) = who.split_once('\t').unwrap_or((who, ""));
        let s = crate::passwords::list("")
            .into_iter()
            .find(|s| s.site == site && s.username == username)
            .ok_or("no such password")?;
        delete_now(&s);
        return Ok(serde_json::Value::Null);
    }
    if action == "state" {
        return Ok(serde_json::json!({
            "import": LAST_IMPORT.with(|l| l.borrow().clone()),
            "unread": UNREAD.with(|u| u.borrow().clone()),
            "copied_chars": TEST_CLIPBOARD.with(|c| c.borrow().as_ref().map(|p| p.chars().count())),
        }));
    }
    Err(format!("unknown passwords page action: {action}"))
}
