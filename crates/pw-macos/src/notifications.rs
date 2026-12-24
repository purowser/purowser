//! Web notifications in the user's tabs.
//!
//! WebKit has no public API for them. The question to show them comes through its private UI delegate method
//! (`page.rs`). The notifications come through its C API provider, set on each web context's notification
//! manager. A shown one goes to Notification Center (UserNotifications) under Purowser's bundle. A click brings
//! its tab forward and gives the page its `onclick`.
//!
//! - Only the user's tabs: an agent's tab, or a headless host, notifies no one.
//! - Nothing at launch: the provider is set when the first page is made. UserNotifications is touched only when the
//!   user allows a site or a notification is shown.
//! - Every C symbol is looked up once (`dlsym`): without one, notifications stay off and their question is
//!   declined.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, c_char, c_void};
use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
use objc2::{AnyThread, define_class, msg_send, sel};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol, NSString};

use pw_core::tabs::TabId;

type Ref = *const c_void;

#[link(name = "UserNotifications", kind = "framework")]
unsafe extern "C" {}

unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// WebKit's C API, as far as notifications need it.
struct Api {
    page_context: unsafe extern "C" fn(Ref) -> Ref,
    context_manager: unsafe extern "C" fn(Ref) -> Ref,
    set_provider: unsafe extern "C" fn(Ref, *const c_void),
    copy_title: unsafe extern "C" fn(Ref) -> Ref,
    copy_body: unsafe extern "C" fn(Ref) -> Ref,
    copy_tag: unsafe extern "C" fn(Ref) -> Ref,
    get_id: unsafe extern "C" fn(Ref) -> u64,
    get_origin: unsafe extern "C" fn(Ref) -> Ref,
    origin_to_string: unsafe extern "C" fn(Ref) -> Ref,
    origin_from_string: unsafe extern "C" fn(Ref) -> Ref,
    string_to_cf: unsafe extern "C" fn(*const c_void, Ref) -> *const c_void,
    string_create: unsafe extern "C" fn(*const c_char) -> Ref,
    dictionary_create: unsafe extern "C" fn() -> Ref,
    dictionary_set: unsafe extern "C" fn(Ref, Ref, Ref) -> bool,
    boolean_create: unsafe extern "C" fn(bool) -> Ref,
    array_adopting: unsafe extern "C" fn(*const Ref, usize) -> Ref,
    release: unsafe extern "C" fn(Ref),
    did_show: unsafe extern "C" fn(Ref, u64),
    did_click: unsafe extern "C" fn(Ref, u64),
    update_policy: unsafe extern "C" fn(Ref, Ref, bool),
    remove_policies: unsafe extern "C" fn(Ref, Ref),
}

// The C functions are plain function pointers into the system WebKit.
unsafe impl Send for Api {}
unsafe impl Sync for Api {}

// Each transmute's target is the type of the `Api` field it fills.
#[allow(clippy::missing_transmute_annotations)]
fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let wk = dlopen(
            c"/System/Library/Frameworks/WebKit.framework/WebKit".as_ptr(),
            1,
        );
        if wk.is_null() {
            return None;
        }
        macro_rules! f {
            ($name:literal) => {{
                let p = dlsym(wk, $name.as_ptr());
                if p.is_null() {
                    return None;
                }
                std::mem::transmute::<*mut c_void, _>(p)
            }};
        }
        Some(Api {
            page_context: f!(c"WKPageGetContext"),
            context_manager: f!(c"WKContextGetNotificationManager"),
            set_provider: f!(c"WKNotificationManagerSetProvider"),
            copy_title: f!(c"WKNotificationCopyTitle"),
            copy_body: f!(c"WKNotificationCopyBody"),
            copy_tag: f!(c"WKNotificationCopyTag"),
            get_id: f!(c"WKNotificationGetID"),
            get_origin: f!(c"WKNotificationGetSecurityOrigin"),
            origin_to_string: f!(c"WKSecurityOriginCopyToString"),
            origin_from_string: f!(c"WKSecurityOriginCreateFromString"),
            string_to_cf: f!(c"WKStringCopyCFString"),
            string_create: f!(c"WKStringCreateWithUTF8CString"),
            dictionary_create: f!(c"WKMutableDictionaryCreate"),
            dictionary_set: f!(c"WKDictionarySetItem"),
            boolean_create: f!(c"WKBooleanCreate"),
            array_adopting: f!(c"WKArrayCreateAdoptingValues"),
            release: f!(c"WKRelease"),
            did_show: f!(c"WKNotificationManagerProviderDidShowNotification"),
            did_click: f!(c"WKNotificationManagerProviderDidClickNotification"),
            update_policy: f!(c"WKNotificationManagerProviderDidUpdateNotificationPolicy"),
            remove_policies: f!(c"WKNotificationManagerProviderDidRemoveNotificationPolicies"),
        })
    })
    .as_ref()
}

/// WebKit's `WKNotificationProviderV0`.
#[repr(C)]
struct Provider {
    version: i32,
    client_info: *const c_void,
    show: unsafe extern "C" fn(Ref, Ref, *const c_void),
    cancel: unsafe extern "C" fn(Ref, *const c_void),
    did_destroy: unsafe extern "C" fn(Ref, *const c_void),
    add_manager: unsafe extern "C" fn(Ref, *const c_void),
    remove_manager: unsafe extern "C" fn(Ref, *const c_void),
    permissions: unsafe extern "C" fn(*const c_void) -> Ref,
    clear: unsafe extern "C" fn(Ref, *const c_void),
}

unsafe impl Sync for Provider {}

static PROVIDER: Provider = Provider {
    version: 0,
    client_info: std::ptr::null(),
    show: on_show,
    cancel: on_cancel,
    did_destroy: on_destroy,
    add_manager: on_nothing,
    remove_manager: on_remove_manager,
    permissions: on_permissions,
    clear: on_nothing,
};

/// A notification a page showed, by its Notification Center identifier.
#[derive(Clone)]
struct Shown {
    /// The page's notification (0 once it is gone: a click then only brings the tab forward).
    id: u64,
    manager: usize,
    window: usize,
    tab: TabId,
    title: String,
    site: String,
    body: String,
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // read by test hooks
    tag: String,
}

thread_local! {
    /// The notification managers the provider is set on (one per web context).
    static MANAGERS: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    static SHOWN: RefCell<HashMap<String, Shown>> = RefCell::new(HashMap::new());
    /// The order notifications were delivered in (test hooks).
    static ORDER: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static ASKED_SYSTEM: Cell<bool> = const { Cell::new(false) };
    static DELEGATE: RefCell<Option<Retained<NotificationDelegate>>> = const { RefCell::new(None) };
}

/// Whether notifications can be shown here: WebKit's API is there, and this is the user's browser (an app bundle).
pub fn supported() -> bool {
    !crate::app::headless() && api().is_some() && (stand_in() || in_bundle())
}

fn in_bundle() -> bool {
    let bundle = objc2_foundation::NSBundle::mainBundle();
    bundle.bundleIdentifier().is_some() && bundle.bundlePath().to_string().ends_with(".app")
}

/// Test builds deliver to a list instead of Notification Center (`PUROWSER_TEST_NOTIFICATIONS`).
fn stand_in() -> bool {
    cfg!(feature = "test-hooks") && std::env::var_os("PUROWSER_TEST_NOTIFICATIONS").is_some()
}

/// Sets the provider on the web context of `webview`'s page (once per context).
pub fn install(webview: &objc2_web_kit::WKWebView) {
    if !supported() {
        return;
    }
    let Some(api) = api() else { return };
    let page = page_ref(webview);
    if page.is_null() {
        return;
    }
    let manager = unsafe { (api.context_manager)((api.page_context)(page)) };
    if manager.is_null() {
        return;
    }
    let new = MANAGERS.with(|m| m.borrow_mut().insert(manager as usize));
    if new {
        unsafe { (api.set_provider)(manager, (&raw const PROVIDER).cast()) };
    }
}

/// The C API page of a web view (WebKit's private `_pageRefForTransitionToWKWebView`).
pub fn page_ref(webview: &objc2_web_kit::WKWebView) -> Ref {
    let selector = sel!(_pageRefForTransitionToWKWebView);
    let responds: bool = unsafe { msg_send![webview, respondsToSelector: selector] };
    if !responds {
        return std::ptr::null();
    }
    // Untyped: the method returns a C pointer whose encoding the typed `msg_send!` would reject.
    let send: unsafe extern "C" fn(*const AnyObject, Sel) -> Ref =
        unsafe { std::mem::transmute(objc2::ffi::objc_msgSend as *const c_void) };
    unsafe {
        send(
            (webview as *const objc2_web_kit::WKWebView).cast(),
            selector,
        )
    }
}

fn take_string(api: &Api, s: Ref) -> String {
    if s.is_null() {
        return String::new();
    }
    let cf = unsafe { (api.string_to_cf)(std::ptr::null(), s) };
    unsafe { (api.release)(s) };
    if cf.is_null() {
        return String::new();
    }
    // A CFString is toll-free bridged to NSString; this takes over its +1 reference.
    let ns: Retained<NSString> =
        unsafe { Retained::from_raw(cf as *mut NSString) }.expect("a string");
    crate::words::of(&ns)
}

unsafe extern "C" fn on_nothing(_: Ref, _: *const c_void) {}

/// A web context's manager is going (Purowser keeps one process pool, so not before quitting): nothing calls it after.
/// It can come as the process ends, after this thread's storage went (`try_with`: a panic here can't unwind out of
/// WebKit's call, it would abort the quit).
unsafe extern "C" fn on_remove_manager(manager: Ref, _: *const c_void) {
    let manager = manager as usize;
    let _ = MANAGERS.try_with(|m| m.borrow_mut().remove(&manager));
    let _ = SHOWN.try_with(|s| {
        for v in s.borrow_mut().values_mut().filter(|v| v.manager == manager) {
            v.id = 0;
        }
    });
}

/// The origins' decisions, which a starting web process reads (a +1 dictionary, as WebKit adopts it).
unsafe extern "C" fn on_permissions(_: *const c_void) -> Ref {
    let Some(api) = api() else {
        return std::ptr::null();
    };
    unsafe {
        let dict = (api.dictionary_create)();
        for (origin, allowed) in crate::permissions::notification_decisions() {
            let Ok(key) = std::ffi::CString::new(origin) else {
                continue;
            };
            let key = (api.string_create)(key.as_ptr());
            let value = (api.boolean_create)(allowed);
            (api.dictionary_set)(dict, key, value);
            (api.release)(key);
            (api.release)(value);
        }
        dict
    }
}

unsafe extern "C" fn on_show(page: Ref, notification: Ref, _: *const c_void) {
    let Some(api) = api() else { return };
    let (id, title, body, tag, origin, manager) = unsafe {
        let origin = (api.get_origin)(notification);
        (
            (api.get_id)(notification),
            take_string(api, (api.copy_title)(notification)),
            take_string(api, (api.copy_body)(notification)),
            take_string(api, (api.copy_tag)(notification)),
            if origin.is_null() {
                String::new()
            } else {
                take_string(api, (api.origin_to_string)(origin))
            },
            (api.context_manager)((api.page_context)(page)) as usize,
        )
    };
    let page = page as usize;
    // Off WebKit's call: windows may be borrowed further up.
    crate::window::defer(move || deliver(page, manager, id, title, body, tag, origin));
}

unsafe extern "C" fn on_cancel(notification: Ref, _: *const c_void) {
    let Some(api) = api() else { return };
    let id = unsafe { (api.get_id)(notification) };
    crate::window::defer(move || {
        let gone: Vec<String> = SHOWN.with(|s| {
            let mut s = s.borrow_mut();
            let keys: Vec<String> = s
                .iter()
                .filter(|(_, v)| v.id == id)
                .map(|(k, _)| k.clone())
                .collect();
            for k in &keys {
                s.remove(k);
            }
            keys
        });
        ORDER.with(|o| o.borrow_mut().retain(|k| !gone.contains(k)));
        if !gone.is_empty() && !stand_in() {
            remove_delivered(&gone);
        }
    });
}

unsafe extern "C" fn on_destroy(notification: Ref, _: *const c_void) {
    let Some(api) = api() else { return };
    let id = unsafe { (api.get_id)(notification) };
    crate::window::defer(move || {
        SHOWN.with(|s| {
            for v in s.borrow_mut().values_mut().filter(|v| v.id == id) {
                v.id = 0;
            }
        })
    });
}

/// Shows a page's notification, if it came from a user's tab of a site the user allowed.
fn deliver(
    page: usize,
    manager: usize,
    id: u64,
    title: String,
    body: String,
    tag: String,
    origin: String,
) {
    let Some((window, tab)) = crate::app::user_tab_of_page(page) else {
        return;
    };
    let allowed = crate::permissions::decision(&origin, crate::permissions::Capture::Notifications);
    if allowed != Some(true) {
        return;
    }
    let site =
        pw_core::site_notes::site_of(&format!("{origin}/")).unwrap_or_else(|| origin.clone());
    // A tag replaces the site's earlier notification with it.
    let key = if tag.is_empty() {
        format!("purowser-{id}")
    } else {
        format!("purowser-{origin}#{tag}")
    };
    let shown = Shown {
        id,
        manager,
        window,
        tab,
        title,
        site,
        body,
        tag,
    };
    SHOWN.with(|s| s.borrow_mut().insert(key.clone(), shown.clone()));
    ORDER.with(|o| {
        let mut o = o.borrow_mut();
        o.retain(|k| k != &key);
        o.push(key.clone());
    });
    if !stand_in() {
        post(&key, &shown);
    }
    if let Some(api) = api() {
        unsafe { (api.did_show)(manager as Ref, id) };
    }
}

fn class(name: &CStr) -> Option<&'static AnyClass> {
    AnyClass::get(name)
}

fn center() -> Option<Retained<AnyObject>> {
    if !in_bundle() {
        return None;
    }
    let cls = class(c"UNUserNotificationCenter")?;
    let center: Retained<AnyObject> = unsafe { msg_send![cls, currentNotificationCenter] };
    DELEGATE.with(|d| {
        let mut d = d.borrow_mut();
        if d.is_none() {
            let delegate = NotificationDelegate::new();
            let _: () = unsafe { msg_send![&*center, setDelegate: &*delegate] };
            *d = Some(delegate);
        }
    });
    Some(center)
}

/// macOS asks the user once whether Purowser may notify: after they allow a site, never at launch.
pub fn ask_system() {
    if stand_in() || ASKED_SYSTEM.with(|a| a.replace(true)) {
        return;
    }
    let Some(center) = center() else { return };
    let done = block2::RcBlock::new(|_granted: Bool, _err: *mut NSError| {});
    // Alert, sound and badge.
    let options: usize = (1 << 2) | (1 << 1) | 1;
    let _: () = unsafe {
        msg_send![&*center, requestAuthorizationWithOptions: options, completionHandler: &*done]
    };
}

fn post(key: &str, shown: &Shown) {
    let Some(center) = center() else { return };
    ask_system();
    let (Some(content_class), Some(request_class), Some(sound_class)) = (
        class(c"UNMutableNotificationContent"),
        class(c"UNNotificationRequest"),
        class(c"UNNotificationSound"),
    ) else {
        return;
    };
    unsafe {
        let content: Retained<AnyObject> = msg_send![content_class, new];
        let _: () = msg_send![&*content, setTitle: &*NSString::from_str(&shown.title)];
        let _: () = msg_send![&*content, setSubtitle: &*NSString::from_str(&shown.site)];
        let _: () = msg_send![&*content, setBody: &*NSString::from_str(&shown.body)];
        let _: () = msg_send![&*content, setThreadIdentifier: &*NSString::from_str(&shown.site)];
        let sound: Retained<AnyObject> = msg_send![sound_class, defaultSound];
        let _: () = msg_send![&*content, setSound: &*sound];
        let request: Retained<AnyObject> = msg_send![
            request_class,
            requestWithIdentifier: &*NSString::from_str(key),
            content: &*content,
            trigger: std::ptr::null::<AnyObject>()
        ];
        let done = block2::RcBlock::new(|_err: *mut NSError| {});
        let _: () =
            msg_send![&*center, addNotificationRequest: &*request, withCompletionHandler: &*done];
    }
}

fn remove_delivered(keys: &[String]) {
    let Some(center) = center() else { return };
    let ids: Vec<Retained<NSString>> = keys.iter().map(|k| NSString::from_str(k)).collect();
    let ids = NSArray::from_retained_slice(&ids);
    let _: () = unsafe { msg_send![&*center, removeDeliveredNotificationsWithIdentifiers: &*ids] };
}

/// A click on a delivered notification: its tab comes forward, then the page hears the click.
fn clicked(key: &str) {
    let Some(shown) = SHOWN.with(|s| s.borrow_mut().remove(key)) else {
        crate::app::bring_forward(None);
        return;
    };
    ORDER.with(|o| o.borrow_mut().retain(|k| k != key));
    crate::app::bring_forward(Some((shown.window, shown.tab)));
    let live = MANAGERS.with(|m| m.borrow().contains(&shown.manager));
    if shown.id != 0
        && live
        && let Some(api) = api()
    {
        unsafe { (api.did_click)(shown.manager as Ref, shown.id) };
    }
}

/// The user's decision for a site changed: pages already open hear it.
pub fn policy_changed(origin: &str, allowed: bool) {
    let Some(api) = api() else { return };
    with_origin(api, origin, |o| {
        for m in MANAGERS.with(|m| m.borrow().clone()) {
            unsafe { (api.update_policy)(m as Ref, o, allowed) };
        }
    });
}

/// A site's decision was reset (the site panel): it asks again.
pub fn forget_policy(origin: &str) {
    let Some(api) = api() else { return };
    let managers = MANAGERS.with(|m| m.borrow().clone());
    for m in managers {
        with_origin(api, origin, |o| unsafe {
            // The array adopts the origin it is given: one of its own.
            let own = {
                let s = (api.origin_to_string)(o);
                let o2 = (api.origin_from_string)(s);
                (api.release)(s);
                o2
            };
            let array = (api.array_adopting)(&own, 1);
            (api.remove_policies)(m as Ref, array);
            (api.release)(array);
        });
    }
}

fn with_origin(api: &Api, origin: &str, f: impl FnOnce(Ref)) {
    let Ok(c) = std::ffi::CString::new(origin) else {
        return;
    };
    unsafe {
        let s = (api.string_create)(c.as_ptr());
        let o = (api.origin_from_string)(s);
        (api.release)(s);
        if !o.is_null() {
            f(o);
            (api.release)(o);
        }
    }
}

define_class!(
    // Not main-thread-only: Notification Center calls its delegate on a queue of its own.
    #[unsafe(super(NSObject))]
    #[name = "PWNotificationDelegate"]
    struct NotificationDelegate;

    unsafe impl NSObjectProtocol for NotificationDelegate {}

    impl NotificationDelegate {
        /// Shown even while Purowser is in front: banner, list and sound.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &AnyObject,
            _notification: &AnyObject,
            done: &block2::DynBlock<dyn Fn(usize)>,
        ) {
            done.call(((1 << 4) | (1 << 3) | (1 << 1),));
        }

        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(&self, _center: &AnyObject, response: &AnyObject, done: &block2::DynBlock<dyn Fn()>) {
            let key: Option<String> = unsafe {
                let notification: Option<Retained<AnyObject>> = msg_send![response, notification];
                notification.and_then(|n| {
                    let request: Option<Retained<AnyObject>> = msg_send![&*n, request];
                    request.map(|r| {
                        let id: Retained<NSString> = msg_send![&*r, identifier];
                        id.to_string()
                    })
                })
            };
            if let Some(key) = key {
                dispatch2::DispatchQueue::main().exec_async(move || clicked(&key));
            }
            done.call(());
        }
    }
);

impl NotificationDelegate {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

/// Test hooks: what was delivered (title, site, body, tag, window and tab), the latest last.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_delivered() -> serde_json::Value {
    let order = ORDER.with(|o| o.borrow().clone());
    SHOWN.with(|s| {
        let s = s.borrow();
        serde_json::Value::Array(
            order
                .iter()
                .filter_map(|k| s.get(k))
                .map(|v| {
                    serde_json::json!({
                        "title": v.title, "site": v.site, "body": v.body, "tag": v.tag,
                        "window": v.window, "tab": v.tab.0,
                    })
                })
                .collect(),
        )
    })
}

/// Test hooks: a click on the n-th delivered notification.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_click(n: usize) -> bool {
    let Some(key) = ORDER.with(|o| o.borrow().get(n).cloned()) else {
        return false;
    };
    clicked(&key);
    true
}
