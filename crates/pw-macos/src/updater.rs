//! The updater: Sparkle 2, in a build that carries it (`cargo xtask dist` puts the framework in
//! `Contents/Frameworks` and the feed and public key in Info.plist). Loaded at run time, never linked: a bundle without
//! it (every development and test build) has no updater and no menu item. Sparkle checks the feed on its own schedule
//! (automatic checks on, automatic install off: the user says when), verifies an update against the bundle's public
//! key and its code signature, and installs it when the app quits.
//!
//! Never in a browser nobody watches (headless, background, unseen) nor in a test build.

use std::cell::RefCell;

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{NSApplication, NSMenuItem};
use objc2_foundation::{NSBundle, NSString};

thread_local! {
    /// The running updater, for the app's life.
    static CONTROLLER: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Starts the updater if this build carries it, and puts "Check for Updates…" in the app menu.
pub fn start(mtm: MainThreadMarker) {
    if cfg!(feature = "test-hooks")
        || crate::app::headless()
        || crate::app::background_mode()
        || crate::unseen::on()
    {
        return;
    }
    let path =
        NSBundle::mainBundle().bundlePath().to_string() + "/Contents/Frameworks/Sparkle.framework";
    if !std::path::Path::new(&path).exists() {
        return;
    }
    let Some(bundle) = NSBundle::bundleWithPath(&NSString::from_str(&path)) else {
        return;
    };
    if !unsafe { bundle.load() } {
        crate::log::log("updater: Sparkle.framework didn't load");
        return;
    }
    let Some(class) = AnyClass::get(c"SPUStandardUpdaterController") else {
        crate::log::log("updater: no SPUStandardUpdaterController");
        return;
    };
    let none: *const AnyObject = std::ptr::null();
    let controller: Option<Retained<AnyObject>> = unsafe {
        let allocated: Allocated<AnyObject> = msg_send![class, alloc];
        msg_send![allocated, initWithStartingUpdater: true, updaterDelegate: none, userDriverDelegate: none]
    };
    let Some(controller) = controller else {
        crate::log::log("updater: Sparkle didn't start");
        return;
    };
    add_menu_item(mtm, &controller);
    // `PUROWSER_CHECK_FOR_UPDATES=1`: a check at once, as "Check for Updates…" makes (to try an update against a
    // feed of one's own).
    if std::env::var_os("PUROWSER_CHECK_FOR_UPDATES").is_some() {
        let none: *const AnyObject = std::ptr::null();
        let _: () = unsafe { msg_send![&*controller, checkForUpdates: none] };
    }
    CONTROLLER.with(|c| *c.borrow_mut() = Some(controller));
}

/// Whether this build updates itself (a distributed build, its updater running).
pub fn active() -> bool {
    CONTROLLER.with(|c| c.borrow().is_some())
}

/// A check at once, as "Check for Updates…" makes. False when this build has no updater.
pub fn check_now() -> bool {
    CONTROLLER.with(|c| {
        let c = c.borrow();
        let Some(controller) = c.as_ref() else {
            return false;
        };
        let none: *const AnyObject = std::ptr::null();
        let _: () = unsafe { msg_send![&**controller, checkForUpdates: none] };
        true
    })
}

/// "Check for Updates…" after "About Purowser", sent to the updater.
fn add_menu_item(mtm: MainThreadMarker, controller: &AnyObject) {
    let app = NSApplication::sharedApplication(mtm);
    let Some(app_menu) = app
        .mainMenu()
        .and_then(|m| m.itemAtIndex(0))
        .and_then(|i| i.submenu())
    else {
        return;
    };
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(pw_i18n::MENU_APP_CHECK_UPDATES()),
            Some(sel!(checkForUpdates:)),
            &NSString::from_str(""),
        )
    };
    unsafe { item.setTarget(Some(controller)) };
    app_menu.insertItem_atIndex(&item, 1);
}
