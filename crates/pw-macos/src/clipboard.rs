//! The Mac clipboard for agents, only when the user allows it (Purowser → Let Agents Use the Mac Clipboard).
//! Agents have their own clipboard by default (`act.copy_image` / `act.paste`); with this on, `act.paste` with
//! `clipboard: "system"` puts the copied image on the Mac clipboard just for the paste, pastes it the way the user
//! would (WebKit's own Paste command: a trusted paste every site accepts), and puts back what was there, unless
//! the user copied something else meanwhile.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, msg_send};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSMenuItem, NSPasteboard};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSString};

/// The menu choice, saved per profile: present = on.
const SETTING_FILE: &str = "agent-system-clipboard";

static ALLOWED: AtomicBool = AtomicBool::new(false);

thread_local! {
    static MENU_ITEM: std::cell::RefCell<Option<Retained<NSMenuItem>>> = const { std::cell::RefCell::new(None) };
    /// What was on the clipboard before an agent's paste, until it is put back.
    static SAVED: std::cell::RefCell<Option<Saved>> = const { std::cell::RefCell::new(None) };
}

/// On at launch when left on from the menu, or for a headless host that sets `PUROWSER_AGENT_SYSTEM_CLIPBOARD=1`.
pub fn load(profile: &Path) {
    let on = std::env::var_os("PUROWSER_AGENT_SYSTEM_CLIPBOARD").is_some_and(|v| v == "1")
        || profile.join(SETTING_FILE).exists();
    ALLOWED.store(on, Ordering::SeqCst);
}

/// Whether the Mac clipboard holds something copied as concealed (`org.nspasteboard.ConcealedType`: a password).
pub fn holds_concealed() -> bool {
    let board = NSPasteboard::generalPasteboard();
    let Some(types) = board.types() else {
        return false;
    };
    types
        .iter()
        .any(|t| t.to_string() == "org.nspasteboard.ConcealedType")
}

/// The clipboard the user's paste into the assistant's chat reads: the Mac's; in a test build, a clipboard of its own
/// (`TEST_PASTEBOARD`), so that no test touches the user's.
fn paste_board() -> Retained<NSPasteboard> {
    #[cfg(feature = "test-hooks")]
    return NSPasteboard::pasteboardWithName(&NSString::from_str(TEST_PASTEBOARD));
    #[cfg(not(feature = "test-hooks"))]
    NSPasteboard::generalPasteboard()
}

#[cfg(feature = "test-hooks")]
const TEST_PASTEBOARD: &str = "dev.purowser.test-clipboard";

/// Test builds: puts a PNG on their own clipboard (`paste_board`).
#[cfg(feature = "test-hooks")]
pub fn put_test_image(png: &[u8]) {
    let board = paste_board();
    board.clearContents();
    board.setData_forType(
        Some(&objc2_foundation::NSData::with_bytes(png)),
        &NSString::from_str("public.png"),
    );
}

/// The image on the Mac clipboard, for the user's own paste into the assistant's chat (a screenshot, an image copied
/// from a page or a file copied in Finder: the page there only sees files, not image data): its bytes as they are
/// there. Never what was copied as concealed.
pub fn image_for_paste() -> Option<Vec<u8>> {
    let board = paste_board();
    let concealed = board.types().is_some_and(|t| {
        t.iter()
            .any(|t| t.to_string() == "org.nspasteboard.ConcealedType")
    });
    if concealed {
        return None;
    }
    for ty in ["public.png", "public.jpeg", "public.heic", "public.tiff"] {
        if let Some(data) = board.dataForType(&NSString::from_str(ty)) {
            return Some(data.to_vec());
        }
    }
    // A file copied in Finder: its address, read if it is an image.
    let url = board.stringForType(&NSString::from_str("public.file-url"))?;
    let url = objc2_foundation::NSURL::URLWithString(&url)?;
    let path = url.path()?.to_string();
    // io-ok: once, for the user's own paste, of a file they copied (an image: its size looked at first)
    let size = std::fs::metadata(&path).ok()?.len();
    if size > 30 << 20 {
        return None;
    }
    std::fs::read(&path).ok() // io-ok: the same paste
}

pub fn allowed() -> bool {
    ALLOWED.load(Ordering::SeqCst)
}

/// The menu toggle: switches and remembers the choice in the profile.
pub fn toggle(profile: &Path) {
    let on = !allowed();
    ALLOWED.store(on, Ordering::SeqCst);
    let file = profile.join(SETTING_FILE);
    let saved = if on {
        std::fs::write(&file, b"") // io-ok: one empty file, on the user's menu click.
    } else {
        std::fs::remove_file(&file) // io-ok: the same file, on the user's menu click.
    };
    if let Err(e) = saved
        && e.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("purowser: could not save the clipboard setting: {e}");
    }
    show_state();
}

pub fn set_menu_item(item: Retained<NSMenuItem>) {
    MENU_ITEM.with(|m| *m.borrow_mut() = Some(item));
    show_state();
}

fn show_state() {
    MENU_ITEM.with(|m| {
        if let Some(item) = m.borrow().as_ref() {
            item.setState(if allowed() { 1 } else { 0 });
        }
    });
}

/// What was on the clipboard: each item's types and data, and the change count after we wrote ours.
struct Saved {
    items: Vec<Vec<(Retained<NSString>, Retained<NSData>)>>,
    ours: isize,
}

/// Puts an image on the Mac clipboard (as PNG, and in its own type when the clipboard knows it), keeping what was
/// there for `restore`. Main thread.
pub fn put_image(bytes: &[u8], mime: &str) -> Result<(), String> {
    // A paste that never got its content back (shouldn't happen) still gets the user's, not ours, restored.
    if SAVED.with(|s| s.borrow().is_some()) {
        restore();
    }
    let board = NSPasteboard::generalPasteboard();
    let mut items = Vec::new();
    if let Some(list) = board.pasteboardItems() {
        for item in list.iter() {
            let mut kept = Vec::new();
            for ty in item.types().iter() {
                if let Some(data) = item.dataForType(&ty) {
                    kept.push((ty.clone(), data));
                }
            }
            items.push(kept);
        }
    }
    let data = NSData::with_bytes(bytes);
    let image =
        NSImage::initWithData(NSImage::alloc(), &data).ok_or("not an image the Mac can read")?;
    let png = image
        .TIFFRepresentation()
        .and_then(|tiff| NSBitmapImageRep::imageRepWithData(&tiff))
        .and_then(|rep| unsafe {
            rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
        })
        .ok_or("could not convert the image")?;
    board.clearContents();
    let wrote = board.setData_forType(Some(&png), &NSString::from_str("public.png"));
    let own = match mime {
        "image/jpeg" => Some("public.jpeg"),
        "image/gif" => Some("com.compuserve.gif"),
        _ => None,
    };
    if let Some(ty) = own {
        board.setData_forType(Some(&data), &NSString::from_str(ty));
    }
    if !wrote {
        return Err("the clipboard refused the image".into());
    }
    let saved = Saved {
        items,
        ours: board.changeCount(),
    };
    SAVED.with(|s| *s.borrow_mut() = Some(saved));
    Ok(())
}

/// Puts back what was on the clipboard, unless something else was copied since we wrote. Main thread.
pub fn restore() {
    let Some(saved) = SAVED.with(|s| s.borrow_mut().take()) else {
        return;
    };
    let board = NSPasteboard::generalPasteboard();
    if board.changeCount() != saved.ours {
        return;
    }
    board.clearContents();
    let mut objects: Vec<Retained<AnyObject>> = Vec::new();
    for kept in saved.items {
        let item: Retained<AnyObject> = unsafe { msg_send![objc2::class!(NSPasteboardItem), new] };
        for (ty, data) in kept {
            let _: bool = unsafe { msg_send![&*item, setData: &*data, forType: &*ty] };
        }
        objects.push(item);
    }
    if !objects.is_empty() {
        let refs: Vec<&AnyObject> = objects.iter().map(|o| &**o).collect();
        let array = NSArray::from_slice(&refs);
        let _: bool = unsafe { msg_send![&*board, writeObjects: &*array] };
    }
}

// ── An agent's page never writes the user's clipboard ───────────────────────────────────────────────────────────
//
// A page in an agent tab can copy on a trusted click or key (the async Clipboard API, `execCommand('copy')`, a ⌘C the
// agent sends), and WebKit writes that to the Mac clipboard: the user's. So the clipboard is noted when an agent's
// input goes out (`native_ui::agent_input`) and, when the action has settled, anything written since that the user
// didn't copy (no user click or key in between) is replaced by what the user had. The user's contents are copied
// only when they changed since the last look, so most actions copy nothing.

type Items = Vec<Vec<(Retained<NSString>, Retained<NSData>)>>;

thread_local! {
    /// The user's clipboard as last seen: its change count and contents.
    static USERS: std::cell::RefCell<Option<(isize, Items)>> = const { std::cell::RefCell::new(None) };
    /// Set by an agent's input until the action that sent it is checked: when, by `native_ui`'s clock.
    static ARMED: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
}

fn items_of(board: &NSPasteboard) -> Items {
    let mut items = Vec::new();
    if let Some(list) = board.pasteboardItems() {
        for item in list.iter() {
            let mut kept = Vec::new();
            for ty in item.types().iter() {
                if let Some(data) = item.dataForType(&ty) {
                    kept.push((ty.clone(), data));
                }
            }
            items.push(kept);
        }
    }
    items
}

fn write_items(board: &NSPasteboard, items: &Items) {
    board.clearContents();
    let mut objects: Vec<Retained<AnyObject>> = Vec::new();
    for kept in items {
        let item: Retained<AnyObject> = unsafe { msg_send![objc2::class!(NSPasteboardItem), new] };
        for (ty, data) in kept {
            let _: bool = unsafe { msg_send![&*item, setData: &**data, forType: &**ty] };
        }
        objects.push(item);
    }
    if !objects.is_empty() {
        let refs: Vec<&AnyObject> = objects.iter().map(|o| &**o).collect();
        let _: bool = unsafe { msg_send![board, writeObjects: &*NSArray::from_slice(&refs)] };
    }
}

/// Right before an agent's trusted input reaches its page. Main thread.
pub fn note_before_agent_input(now: f64) {
    if ARMED.with(|a| a.get()).is_none() {
        ARMED.with(|a| a.set(Some(now)));
    }
    let board = NSPasteboard::generalPasteboard();
    let count = board.changeCount();
    USERS.with(|u| {
        let stale = u.borrow().as_ref().is_none_or(|(c, _)| *c != count);
        if stale {
            *u.borrow_mut() = Some((count, items_of(&board)));
        }
    });
}

/// After an agent's action settled: puts back the user's clipboard if the page wrote it. `true`: it did. Main thread.
pub fn keep_users_after_agent_input(user_input_since: impl Fn(f64) -> bool) -> bool {
    let Some(since) = ARMED.with(|a| a.take()) else {
        return false;
    };
    // An agent's own paste through the Mac clipboard (allowed by the user) puts things back itself.
    if SAVED.with(|s| s.borrow().is_some()) {
        return false;
    }
    let board = NSPasteboard::generalPasteboard();
    let count = board.changeCount();
    USERS.with(|u| {
        let mut u = u.borrow_mut();
        let Some((seen, items)) = u.as_ref() else {
            return false;
        };
        if count == *seen {
            return false;
        }
        if user_input_since(since) {
            // The user copied something meanwhile: theirs now.
            *u = Some((count, items_of(&board)));
            return false;
        }
        write_items(&board, items);
        let restored = board.changeCount();
        let items = std::mem::take(&mut u.as_mut().unwrap().1);
        *u = Some((restored, items));
        true
    })
}
