//! The menus of a run nobody watches (`unseen`): none is ever opened. AppKit gives a menu a window of its own, above
//! everything, wherever there is room on the screen, and takes the mouse for as long as it is open: made transparent
//! as soon as it showed, it was still in the user's way (their pointer and the page under it jumped).
//!
//! Every way AppKit has to put a menu on the screen ends in one of the few methods below. Here they do what goes with
//! a menu that opens and is closed again: who made it, the view it is for and who listens for menus are told, and a
//! test's choice is made. No window, no wait, nothing taken of the mouse.

use std::sync::atomic::{AtomicUsize, Ordering};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{msg_send, sel};
use objc2_app_kit::{NSMenu, NSMenuDidBeginTrackingNotification, NSMenuDidEndTrackingNotification};
use objc2_foundation::{NSNotificationCenter, NSPoint, NSRect};

static KEPT: AtomicUsize = AtomicUsize::new(0);

/// How many menus were kept from opening.
#[cfg(feature = "test-hooks")]
pub fn kept() -> usize {
    KEPT.load(Ordering::Relaxed)
}

type Id = *mut AnyObject;

/// `menu`, asked for by `view` (a page's or a field's own menu: `event` asked for it).
pub fn keep(menu: Id, view: Id, event: Option<Id>) {
    // SAFETY: AppKit's arguments of a menu that opens; the menu is held until this is over.
    let Some(menu) = (unsafe { Retained::retain(menu) }).and_then(|m| m.downcast::<NSMenu>().ok())
    else {
        return;
    };
    KEPT.fetch_add(1, Ordering::Relaxed);
    let center = NSNotificationCenter::defaultCenter();
    let delegate: Option<Retained<AnyObject>> = unsafe { msg_send![&*menu, delegate] };
    let tell = |what: Sel| {
        if let Some(d) = &delegate
            && unsafe { msg_send![&**d, respondsToSelector: what] }
        {
            let _: Id = unsafe { msg_send![&**d, performSelector: what, withObject: &*menu] };
        }
    };
    tell(sel!(menuNeedsUpdate:));
    unsafe { center.postNotificationName_object(NSMenuDidBeginTrackingNotification, Some(&menu)) };
    if let Some(event) = event.filter(|_| !view.is_null()) {
        let _: () = unsafe { msg_send![view, willOpenMenu: &*menu, withEvent: event] };
    }
    tell(sel!(menuWillOpen:));
    menu.update();
    #[cfg(feature = "test-hooks")]
    crate::webview::answer(&menu);
    unsafe { center.postNotificationName_object(NSMenuDidEndTrackingNotification, Some(&menu)) };
    tell(sel!(menuDidClose:));
    if let Some(event) = event.filter(|_| !view.is_null()) {
        let _: () = unsafe { msg_send![view, didCloseMenu: &*menu, withEvent: event] };
    }
}

/// The menu of AppKit's object that shows it.
fn menu_of(this: Id) -> Id {
    let has: bool = unsafe { msg_send![this, respondsToSelector: sel!(menu)] };
    if has {
        unsafe { msg_send![this, menu] }
    } else {
        std::ptr::null_mut()
    }
}

extern "C-unwind" fn context(_: Id, _: Sel, menu: Id, event: Id, view: Id) {
    keep(menu, view, Some(event));
}

extern "C-unwind" fn context_font(_: Id, _: Sel, menu: Id, event: Id, view: Id, _: Id) {
    keep(menu, view, Some(event));
}

extern "C-unwind" fn positioned(
    this: Id,
    _: Sel,
    _: Id,
    _: usize,
    _: NSPoint,
    view: Id,
    _: usize,
    _: Id,
) -> Bool {
    keep(menu_of(this), view, None);
    Bool::NO
}

extern "C-unwind" fn beside(this: Id, _: Sel, _: NSRect, view: Id, _: usize) -> Bool {
    keep(menu_of(this), view, None);
    Bool::NO
}

extern "C-unwind" fn list(_: Id, _: Sel, menu: Id, _: NSPoint, _: f64, v: Id, _: isize, _: Id) {
    keep(menu, v, None);
}

#[allow(clippy::too_many_arguments)]
extern "C-unwind" fn list_options(
    _: Id,
    _: Sel,
    menu: Id,
    _: NSPoint,
    _: f64,
    view: Id,
    _: isize,
    _: Id,
    _: usize,
    _: Id,
) {
    keep(menu, view, None);
}

#[allow(clippy::too_many_arguments)]
extern "C-unwind" fn list_provider(
    _: Id,
    _: Sel,
    menu: Id,
    _: NSPoint,
    _: f64,
    view: Id,
    _: Id,
    _: Id,
    _: usize,
    _: Id,
) {
    keep(menu, view, None);
}

#[allow(clippy::too_many_arguments)]
extern "C-unwind" fn list_in_rect(
    _: Id,
    _: Sel,
    menu: Id,
    _: NSPoint,
    _: f64,
    view: Id,
    _: Id,
    _: Id,
    _: NSRect,
    _: usize,
    _: Id,
) {
    keep(menu, view, None);
}

/// Once, at launch, in a run nobody watches (after `popup::install`, whose own entry comes here by itself). A method
/// an AppKit doesn't have is one it can't open a menu with; were there another way, `unseen::menus_shown` tells.
pub fn install() {
    let entries: [(&std::ffi::CStr, *const ()); 8] = [
        (
            c"_popUpContextMenu:withEvent:forView:",
            context as *const (),
        ),
        (
            c"_popUpContextMenu:withEvent:forView:withFont:",
            context_font as *const (),
        ),
        (
            c"_popUpMenuPositioningItem:atCocoaIndex:atLocation:inView:withPrivateFlags:appearance:",
            positioned as *const (),
        ),
        (
            c"_popUpMenuRelativeToRect:inView:preferredEdge:",
            beside as *const (),
        ),
        (
            c"popUpMenu:atLocation:width:forView:withSelectedItem:withFont:",
            list as *const (),
        ),
        (
            c"popUpMenu:atLocation:width:forView:withSelectedItem:withFont:withFlags:withOptions:",
            list_options as *const (),
        ),
        (
            c"popUpMenu:atLocation:width:view:selectedItemIndexProvider:font:flags:options:",
            list_provider as *const (),
        ),
        (
            c"popUpMenu:atLocation:width:view:selectedItemIndexProvider:font:positioningRect:flags:options:",
            list_in_rect as *const (),
        ),
    ];
    for class in [
        c"NSCocoaMenuImpl",
        c"NSContextMenuImpl",
        c"NSCarbonMenuImpl",
    ] {
        let Some(class) = AnyClass::get(class) else {
            continue;
        };
        for (name, with) in entries {
            // SAFETY: each replacement has the signature AppKit's method has (`method_getTypeEncoding`).
            unsafe {
                let method = objc2::ffi::class_getInstanceMethod(class, Sel::register(name));
                if method.is_null()
                    || objc2::ffi::method_getImplementation(method)
                        .is_some_and(crate::popup::is_ours)
                {
                    continue;
                }
                let with: Imp = std::mem::transmute(with);
                objc2::ffi::method_setImplementation(method.cast_mut(), with);
            }
        }
    }
}
