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

/// Puts text on the Mac clipboard: the user pressed a copy button of the browser's own. Main thread.
pub fn put_text(text: &str) {
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    board.setString_forType(&NSString::from_str(text), unsafe {
        objc2_app_kit::NSPasteboardTypeString
    });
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
// agent sends), and WebKit writes that to the Mac clipboard, from this app: the user's. So while an agent's action is
// under way (from its input, `native_ui::agent_input`, until it settled), a write this app makes to the clipboard is
// noticed as it starts, and what the clipboard held right then is kept; when the action has settled, that comes back,
// unless another app wrote the clipboard after (the user copied elsewhere: theirs stands) or the user clicked or typed
// here meanwhile. Nothing is read from the clipboard unless this app writes it.

type Items = Vec<Vec<(Retained<NSString>, Retained<NSData>)>>;

thread_local! {
    /// Set by an agent's input until the action that sent it is checked: when, by `native_ui`'s clock.
    static ARMED: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(None) };
    /// What the clipboard held right before this app wrote it while an agent's action was under way.
    static BEFORE_OURS: std::cell::RefCell<Option<Items>> = const { std::cell::RefCell::new(None) };
    /// The clipboard's change count after this app's last write to it (a page's copy goes through this app: WebKit
    /// writes it here). Another app's copy (the user's, in another browser) moves the count past it.
    static OURS: std::cell::Cell<isize> = const { std::cell::Cell::new(-1) };
}

/// The system's `clearContents` and `declareTypes:owner:` (the two ways a write to a pasteboard starts).
static CLEAR: std::sync::OnceLock<objc2::runtime::Imp> = std::sync::OnceLock::new();
static DECLARE: std::sync::OnceLock<objc2::runtime::Imp> = std::sync::OnceLock::new();

/// Whether `board` is the Mac clipboard: by its name (WebKit asks for it by name, which need not give the same object
/// as `generalPasteboard`).
fn general(board: *mut AnyObject) -> bool {
    if board.is_null() {
        return false;
    }
    // SAFETY: a pasteboard AppKit called us on.
    let name = unsafe { &*board.cast::<NSPasteboard>() }.name();
    name == NSPasteboard::generalPasteboard().name()
}

/// Before this app writes the Mac clipboard: during an agent's action, what it held is kept (once) to be put back.
fn before_write(board: *mut AnyObject) {
    if !general(board) || ARMED.with(std::cell::Cell::get).is_none() {
        return;
    }
    if BEFORE_OURS.with(|b| b.borrow().is_none()) {
        // SAFETY: the general pasteboard, a live object.
        let held = items_of(unsafe { &*board.cast::<NSPasteboard>() });
        BEFORE_OURS.with(|b| *b.borrow_mut() = Some(held));
    }
}

fn after_write(board: *mut AnyObject) {
    if general(board) {
        // SAFETY: as above.
        let count = unsafe { &*board.cast::<NSPasteboard>() }.changeCount();
        OURS.with(|o| o.set(count));
    }
}

unsafe extern "C-unwind" fn clear_contents(
    this: *mut AnyObject,
    cmd: objc2::runtime::Sel,
) -> isize {
    before_write(this);
    let system: unsafe extern "C-unwind" fn(*mut AnyObject, objc2::runtime::Sel) -> isize =
        unsafe { std::mem::transmute(*CLEAR.get().expect("installed")) };
    let count = unsafe { system(this, cmd) };
    after_write(this);
    count
}

unsafe extern "C-unwind" fn declare_types(
    this: *mut AnyObject,
    cmd: objc2::runtime::Sel,
    types: *mut AnyObject,
    owner: *mut AnyObject,
) -> isize {
    before_write(this);
    let system: unsafe extern "C-unwind" fn(
        *mut AnyObject,
        objc2::runtime::Sel,
        *mut AnyObject,
        *mut AnyObject,
    ) -> isize = unsafe { std::mem::transmute(*DECLARE.get().expect("installed")) };
    let count = unsafe { system(this, cmd, types, owner) };
    after_write(this);
    count
}

/// Test builds: the Mac clipboard is a clipboard of the build's own (`TEST_PASTEBOARD`) for everything in this app,
/// WebKit's copies and pastes included, so that no test ever touches the user's.
#[cfg(feature = "test-hooks")]
mod test_board {
    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2_foundation::NSString;

    static WITH_NAME: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();

    fn named(class: *mut AnyObject, name: *mut AnyObject) -> *mut AnyObject {
        let system: unsafe extern "C-unwind" fn(
            *mut AnyObject,
            Sel,
            *mut AnyObject,
        ) -> *mut AnyObject = unsafe { std::mem::transmute(*WITH_NAME.get().expect("installed")) };
        unsafe { system(class, objc2::sel!(pasteboardWithName:), name) }
    }

    fn test_name() -> objc2::rc::Retained<NSString> {
        NSString::from_str(super::TEST_PASTEBOARD)
    }

    unsafe extern "C-unwind" fn general(class: *mut AnyObject, _cmd: Sel) -> *mut AnyObject {
        let name = test_name();
        named(class, objc2::rc::Retained::as_ptr(&name).cast_mut().cast())
    }

    unsafe extern "C-unwind" fn with_name(
        class: *mut AnyObject,
        _cmd: Sel,
        name: *mut AnyObject,
    ) -> *mut AnyObject {
        let is_general = !name.is_null()
            && unsafe { &*name.cast::<NSString>() }.to_string()
                == unsafe { objc2_app_kit::NSPasteboardNameGeneral }.to_string();
        if is_general {
            let test = test_name();
            return named(class, objc2::rc::Retained::as_ptr(&test).cast_mut().cast());
        }
        named(class, name)
    }

    pub fn install() {
        let class = objc2::class!(NSPasteboard);
        // SAFETY: NSPasteboard's own class methods, replaced by functions of the same signature.
        unsafe {
            let m = objc2::ffi::class_getClassMethod(class, objc2::sel!(pasteboardWithName:));
            if m.is_null() || WITH_NAME.get().is_some() {
                return;
            }
            let ours: Imp = std::mem::transmute(with_name as *const ());
            if let Some(system) = objc2::ffi::method_setImplementation(m.cast_mut(), ours) {
                let _ = WITH_NAME.set(system);
            }
            let g = objc2::ffi::class_getClassMethod(class, objc2::sel!(generalPasteboard));
            if !g.is_null() {
                let ours: Imp = std::mem::transmute(general as *const ());
                objc2::ffi::method_setImplementation(g.cast_mut(), ours);
            }
        }
    }
}

/// Test builds: the text on the build's own clipboard; `set` puts text there first.
#[cfg(feature = "test-hooks")]
pub fn test_text(set: Option<&str>) -> String {
    if let Some(text) = set {
        put_text(text);
    }
    NSPasteboard::generalPasteboard()
        .stringForType(unsafe { objc2_app_kit::NSPasteboardTypeString })
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// Once, at launch: this app's writes to the Mac clipboard are noticed (`before_write`, `after_write`), so that only
/// a copy made inside this app is ever undone, never another app's.
pub fn install() {
    #[cfg(feature = "test-hooks")]
    test_board::install();
    let class = objc2::class!(NSPasteboard);
    for (name, ours, slot) in [
        (
            objc2::sel!(clearContents),
            clear_contents as *const (),
            &CLEAR,
        ),
        (
            objc2::sel!(declareTypes:owner:),
            declare_types as *const (),
            &DECLARE,
        ),
    ] {
        // SAFETY: NSPasteboard's own instance methods, replaced by functions of the same signature.
        unsafe {
            let method = objc2::ffi::class_getInstanceMethod(class, name);
            if method.is_null() || slot.get().is_some() {
                continue;
            }
            let ours: objc2::runtime::Imp = std::mem::transmute(ours);
            if let Some(system) = objc2::ffi::method_setImplementation(method.cast_mut(), ours) {
                let _ = slot.set(system);
            }
        }
    }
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
}

/// After an agent's action settled: a copy its page made (written through this app while the action was under way)
/// is undone, the clipboard holding again what it held right before. Never when another app wrote the clipboard after
/// (the user's copy elsewhere stands), nor when the user clicked or typed in this app meanwhile (their copy). `true`:
/// undone. Main thread.
pub fn keep_users_after_agent_input(user_input_since: impl Fn(f64) -> bool) -> bool {
    let Some(since) = ARMED.with(|a| a.take()) else {
        return false;
    };
    let Some(before) = BEFORE_OURS.with(|b| b.borrow_mut().take()) else {
        return false;
    };
    // An agent's own paste through the Mac clipboard (allowed by the user) puts things back itself.
    if SAVED.with(|s| s.borrow().is_some()) || user_input_since(since) {
        return false;
    }
    let board = NSPasteboard::generalPasteboard();
    if board.changeCount() != OURS.with(std::cell::Cell::get) {
        return false;
    }
    write_items(&board, &before);
    true
}
