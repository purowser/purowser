//! App lifecycle: the `NSApplication` subclass, app delegate, profile, window registry.

use std::cell::RefCell;
use std::path::PathBuf;
use std::process::ExitCode;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAlert, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSEvent,
    NSMenuItem,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSString};
use pw_core::profile::{Profile, ProfileError};
use pw_core::settings::TabLayout;

use crate::window::{self, BrowserWindow, Shared};

/// App-wide main-thread state.
pub struct AppState {
    pub profile: Profile,
    pub windows: Vec<Shared>,
    pub saver: crate::persist::Saver,
    pub bookmarks: pw_core::bookmarks::Bookmarks,
    /// How many times the bookmark list changed (`edit_bookmarks`): what the windows' bars and open bookmarks pages
    /// follow.
    pub bookmarks_changes: u64,
    pub bookmarks_bar: bool,
    /// The user's settings; saved off the main thread when dirty.
    pub settings: pw_core::settings::Settings,
    pub settings_dirty: bool,
    /// Human browsing history (address bar suggestions); saved off the main thread when dirty.
    pub history: pw_core::history::History,
    /// The user's own notes per site; never shown to agents.
    pub site_notes: pw_core::site_notes::SiteNotes,
    pub site_notes_dirty: bool,
    pub history_dirty: bool,
    /// Origins of pages opened in this profile (human and agent tabs), for exporting their site data.
    pub origins: pw_core::origins::Origins,
    pub origins_dirty: bool,
    /// Set when the saved session was unreadable; shown once the first window is up.
    pub session_notice: Option<String>,
    /// Address the first window opens (from the command line).
    pub initial_url: Option<String>,
}

thread_local! {
    static STATE: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

/// Access to app state on the main thread. To avoid reentrancy, closures must not call back into AppKit work that
/// can re-enter this state.
pub fn with_state<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

/// Like `with_state`, but `None` instead of a panic when the state is already borrowed further up the stack
/// (e.g. a window refreshing while it is being created). For reads that may be skipped.
pub fn try_with_state<R>(f: impl FnOnce(&mut AppState) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

define_class!(
    /// The app's `NSApplication` subclass. `sendEvent:` is the single place for app-wide key handling: ⌘1–⌘9 tab
    /// selection, and dropping keyboard events from agent windows so they never leak into the user's
    /// window.
    #[unsafe(super(NSApplication, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWApplication"]
    pub struct PwApplication;

    impl PwApplication {
        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            // WebKit's made-up events after an agent's list menu answered without being shown.
            match crate::popup::after_menu(event) {
                Some(true) => return,
                Some(false) => {
                    return crate::unseen::with_mouse(event, || unsafe {
                        msg_send![super(self), sendEvent: event]
                    });
                }
                None => {}
            }
            if is_agent_key_event(event) {
                // Keys WebKit didn't handle in an agent tab come back here; never route them to the user's window
                // (not even ⌘1–9, handled next).
                return;
            }
            if handle_tab_number_shortcut(self.mtm(), event) || handle_inspector_key(self.mtm(), event) {
                return;
            }
            note_user_input(event);
            if watch_lock(self.mtm(), event) {
                // Meant for an agent's page the user is watching: it never gets there.
                return;
            }
            if is_context_click(event) && crate::ui::PwView::titlebar_context_menu(self.mtm(), event) {
                return;
            }
            crate::unseen::with_mouse(event, || unsafe {
                msg_send![super(self), sendEvent: event]
            })
        }
    }
);

thread_local! {
    /// Window numbers of agent stages (`BrowserWindow::park`).
    static AGENT_STAGES: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

pub fn register_agent_stage(window_number: isize) {
    AGENT_STAGES.with(|s| s.borrow_mut().push(window_number));
}

pub fn unregister_agent_stage(window_number: isize) {
    AGENT_STAGES.with(|s| s.borrow_mut().retain(|n| *n != window_number));
}

pub fn is_agent_stage(window_number: isize) -> bool {
    AGENT_STAGES.with(|s| s.borrow().contains(&window_number))
}

/// An agent's keyboard event coming back: addressed to an agent stage, or made by `keys::send` (which
/// remembers its events by their time) for a browser window showing an agent's tab, where the user watches it.
fn is_agent_key_event(event: &NSEvent) -> bool {
    use objc2_app_kit::NSEventType;
    if !matches!(
        event.r#type(),
        NSEventType::KeyDown | NSEventType::KeyUp | NSEventType::FlagsChanged
    ) {
        return false;
    }
    if AGENT_STAGES.with(|s| s.borrow().contains(&event.windowNumber())) {
        return true;
    }
    crate::keys::is_ours(event.timestamp())
        && window_for(event).is_some_and(|w| w.try_borrow().is_ok_and(|w| w.shows_agent_tab()))
}

thread_local! {
    static DOCK_SCHEDULED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static DOCK_SHOWN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The Dock's count follows the requests waiting for the user: recounted on the next turn, once.
pub fn schedule_dock_badge() {
    if DOCK_SCHEDULED.with(|s| s.replace(true)) {
        return;
    }
    crate::window::defer(|| {
        DOCK_SCHEDULED.with(|s| s.set(false));
        refresh_dock_badge();
    });
}

/// The Dock icon's badge: the number of requests waiting for the user in every window; none at 0.
fn refresh_dock_badge() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if headless() {
        return;
    }
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    let count: usize = windows
        .iter()
        .filter_map(|w| w.try_borrow().ok().map(|w| w.open_requests()))
        .sum();
    if DOCK_SHOWN.with(|d| d.replace(count)) == count {
        return;
    }
    let label = (count > 0).then(|| NSString::from_str(&count.to_string()));
    NSApplication::sharedApplication(mtm)
        .dockTile()
        .setBadgeLabel(label.as_deref());
}

/// The Dock badge's text (test hooks).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn dock_badge() -> Option<String> {
    let mtm = MainThreadMarker::new()?;
    NSApplication::sharedApplication(mtm)
        .dockTile()
        .badgeLabel()
        .map(|l| l.to_string())
}

/// Whether `window` is a browser window showing the page in `wv` locked (an agent's tab the user watches).
pub fn watched_locked(window: &objc2_app_kit::NSWindow, wv: &objc2_web_kit::WKWebView) -> bool {
    let number = window.windowNumber();
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    windows.iter().any(|w| {
        w.try_borrow()
            .is_ok_and(|w| w.ns_window().windowNumber() == number && w.shows_locked(wv))
    })
}

/// A web view of the profile's, from any window: resuming a download needs one, and so does a change WebKit keeps one
/// state of for all its pages (`typing_changes`).
pub fn any_webview() -> Option<Retained<objc2_web_kit::WKWebView>> {
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    windows
        .iter()
        .find_map(|w| w.try_borrow().ok()?.any_webview())
}

/// The window and user's tab of a WebKit C API page (notifications).
pub fn user_tab_of_page(page: usize) -> Option<(usize, pw_core::tabs::TabId)> {
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    windows.iter().find_map(|w| {
        let w = w.try_borrow().ok()?;
        Some((w.id(), w.user_tab_with_page_ref(page)?))
    })
}

/// Purowser comes forward, on `to`'s window and tab when it is still open (a notification's click).
pub fn bring_forward(to: Option<(usize, pw_core::tabs::TabId)>) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    // Never a browser nobody watches: it doesn't take the user's keyboard.
    if !crate::unseen::on() {
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }
    let Some((window, tab)) = to else { return };
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    if let Some(w) = windows
        .iter()
        .find(|w| w.try_borrow().is_ok_and(|w| w.id() == window))
        && let Ok(mut w) = w.try_borrow_mut()
    {
        if w.ns_window().isMiniaturized() {
            w.ns_window().deminiaturize(None);
        }
        w.select_tab(tab);
        w.ns_window().makeKeyAndOrderFront(None);
    }
}

/// The browser window an event is for.
fn window_for(event: &NSEvent) -> Option<Shared> {
    let number = event.windowNumber();
    with_state(|s| {
        s.windows
            .iter()
            .find(|w| {
                w.try_borrow()
                    .is_ok_and(|w| w.ns_window().windowNumber() == number)
            })
            .cloned()
    })
    .flatten()
}

/// The pointer's events: moves, hover, presses, drags, scrolling, gestures.
fn is_pointer_event(event: &NSEvent) -> bool {
    use objc2_app_kit::NSEventType as T;
    matches!(
        event.r#type(),
        T::MouseMoved
            | T::MouseEntered
            | T::MouseExited
            | T::CursorUpdate
            | T::LeftMouseDown
            | T::LeftMouseUp
            | T::LeftMouseDragged
            | T::RightMouseDown
            | T::RightMouseUp
            | T::RightMouseDragged
            | T::OtherMouseDown
            | T::OtherMouseUp
            | T::OtherMouseDragged
            | T::ScrollWheel
            | T::Magnify
            | T::SmartMagnify
            | T::Swipe
            | T::Rotate
            | T::BeginGesture
            | T::EndGesture
            | T::Pressure
            | T::QuickLook
    )
}

/// Watch mode: a real event meant for a locked agent's page is dropped there (the window decides).
fn watch_lock(_mtm: MainThreadMarker, event: &NSEvent) -> bool {
    // A parked or watched agent's page lives in a stage window of its own. Nothing of the real pointer belongs
    // there: its moves reach that window through the page's tracking areas even though it ignores the mouse, and
    // the page would show hover. An agent's own input never comes this way (it is handed to its web view).
    if is_agent_stage(event.windowNumber()) && is_pointer_event(event) {
        return true;
    }
    let Some(w) = window_for(event) else {
        return false;
    };
    w.try_borrow_mut().is_ok_and(|mut w| w.watch_filter(event))
}

/// Notes a real user click or key press (what opens next is the user's doing). Agent input never passes through
/// here: it is sent straight to the agent's web view.
fn note_user_input(event: &NSEvent) {
    use objc2_app_kit::NSEventType;
    if !matches!(
        event.r#type(),
        NSEventType::LeftMouseDown
            | NSEventType::RightMouseDown
            | NSEventType::OtherMouseDown
            | NSEventType::KeyDown
    ) {
        return;
    }
    crate::native_ui::user_input();
    // Does the page the user is acting on still answer? (a stuck page takes clicks and shows nothing.)
    if let Some(w) = window_for(event)
        && let Ok(mut w) = w.try_borrow_mut()
    {
        w.ping_active();
    }
}

/// Right click, or ⌃-click, outside web content.
fn is_context_click(event: &NSEvent) -> bool {
    use objc2_app_kit::{NSEventModifierFlags, NSEventType};
    match event.r#type() {
        NSEventType::RightMouseDown => true,
        NSEventType::LeftMouseDown => event
            .modifierFlags()
            .contains(NSEventModifierFlags::Control),
        _ => false,
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWAppDelegate"]
    pub struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn did_finish_launching(&self, _n: &NSNotification) {
            let mtm = self.mtm();
            // The theme before the first window: no flash of the system's appearance.
            if let Some(settings) = with_state(|s| s.settings.clone()) {
                crate::theme::apply(mtm, &settings);
            }
            let url = with_state(|s| s.initial_url.take()).flatten();
            // An explicit URL opens just that; otherwise the previous session comes back.
            if url.is_some() || !restore_session(mtm) {
                open_window(mtm, url.as_deref());
            }
            show_session_notice(mtm);
            // Check even before the first agent connects, once the notice has a window.
            crate::site_policy::any();
            // Links another app sent while launching (Purowser as the default browser).
            for url in PENDING_URLS.with(|p| std::mem::take(&mut *p.borrow_mut())) {
                open_from_elsewhere(mtm, &url);
            }
            crate::memory::install();
            crate::persist::install();
            quit_on_sigterm();
            crate::metrics::install_watchdog();
            // Automated test runs open windows without taking focus from whatever the user is doing.
            if !background_mode() {
                #[allow(deprecated)]
                NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
            }
            if cfg!(debug_assertions) {
                debug_snapshot_on_request(mtm);
            }
            LAUNCHED.store(true, std::sync::atomic::Ordering::Release);
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn will_terminate(&self, _n: &NSNotification) {
            #[cfg(feature = "test-hooks")]
            crate::hooks::stop();
            crate::persist::flush_on_quit();
            crate::passwords::drain();
            // What the journal holds but hasn't written yet (entries are written in batches): kept.
            crate::journal::commit();
        }

        /// Browsers keep running after the last window closes (⌘N opens a new one).
        #[unsafe(method(applicationShouldTerminateAfterLastWindowClosed:))]
        fn should_terminate_after_last_window(&self, _app: &NSApplication) -> bool {
            false
        }

        /// A link or web page from another app (Purowser as the default browser, or Open With): a new tab of the
        /// front normal window. Before the first window exists, kept until it does.
        #[unsafe(method(application:openURLs:))]
        fn open_urls(
            &self,
            _app: &NSApplication,
            urls: &objc2_foundation::NSArray<objc2_foundation::NSURL>,
        ) {
            let list: Vec<String> = urls
                .iter()
                .filter_map(|u| u.absoluteString().map(|s| s.to_string()))
                .filter(|u| {
                    u.starts_with("http://")
                        || u.starts_with("https://")
                        || u.starts_with("file://")
                })
                .collect();
            if !launched() {
                PENDING_URLS.with(|p| p.borrow_mut().extend(list));
                return;
            }
            for url in list {
                open_from_elsewhere(self.mtm(), &url);
            }
        }

        /// Clicking the Dock icon with no open windows opens a new one.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _app: &NSApplication, has_visible: bool) -> bool {
            if !has_visible {
                open_window(self.mtm(), None);
            }
            true
        }
    }

    /// Menu actions (target nil → responder chain → app delegate).
    impl AppDelegate {
        #[unsafe(method(newWindow:))]
        fn new_window(&self, _sender: Option<&AnyObject>) {
            open_window(self.mtm(), None);
        }

        #[unsafe(method(newPrivateWindow:))]
        fn new_private_window(&self, _sender: Option<&AnyObject>) {
            open_private_window(self.mtm());
        }

        #[unsafe(method(toggleAgentControl:))]
        fn toggle_agent_control(&self, _sender: Option<&AnyObject>) {
            let Some(profile) = with_state(|s| s.profile.dir().to_path_buf()) else {
                return;
            };
            crate::control::toggle(&profile);
        }

        #[unsafe(method(toggleMemorySaver:))]
        fn toggle_memory_saver(&self, _sender: Option<&AnyObject>) {
            crate::memory::toggle_auto();
        }

        /// The View menu's tab layout items (their tag: 0 top, 1 left, 2 right).
        #[unsafe(method(setTabLayout:))]
        fn set_tab_layout_action(&self, sender: Option<&AnyObject>) {
            let tag = sender
                .and_then(|s| s.downcast_ref::<NSMenuItem>())
                .map(|m| m.tag())
                .unwrap_or(0);
            let layout = match tag {
                1 => TabLayout::Left,
                2 => TabLayout::Right,
                _ => TabLayout::Top,
            };
            set_tab_layout(layout, tab_layout().1);
        }

        #[unsafe(method(toggleTabColumnCollapsed:))]
        fn toggle_tab_column_collapsed(&self, _sender: Option<&AnyObject>) {
            let (layout, rail) = tab_layout();
            set_tab_layout(layout, !rail);
        }

        #[unsafe(method(toggleWebInspector:))]
        fn toggle_web_inspector(&self, _sender: Option<&AnyObject>) {
            set_web_inspector(!web_inspector_allowed());
        }

        #[unsafe(method(showBookmarks:))]
        fn show_bookmarks(&self, _sender: Option<&AnyObject>) {
            show_internal_page(self.mtm(), "purowser://bookmarks");
        }

        #[unsafe(method(showPasswords:))]
        fn show_passwords(&self, _sender: Option<&AnyObject>) {
            show_internal_page(self.mtm(), "purowser://passwords");
        }

        #[unsafe(method(showAbout:))]
        fn show_about(&self, _sender: Option<&AnyObject>) {
            show_internal_page(self.mtm(), "purowser://about");
        }

        #[unsafe(method(showUsage:))]
        fn show_usage(&self, _sender: Option<&AnyObject>) {
            show_internal_page(self.mtm(), "purowser://usage");
        }

        #[unsafe(method(showAllHistory:))]
        fn show_all_history(&self, _sender: Option<&AnyObject>) {
            show_internal_page(self.mtm(), crate::internal_pages::HISTORY);
        }

        #[unsafe(method(showWorkflows:))]
        fn show_workflows(&self, _sender: Option<&AnyObject>) {
            show_internal_page(self.mtm(), "purowser://workflows");
        }

        #[unsafe(method(showJournal:))]
        fn show_journal(&self, _sender: Option<&AnyObject>) {
            show_internal_page(self.mtm(), "purowser://journal");
        }

        #[unsafe(method(showSettings:))]
        fn show_settings(&self, _sender: Option<&AnyObject>) {
            show_internal_page(self.mtm(), "purowser://settings");
        }

        #[unsafe(method(importFromBrowser:))]
        fn import_from_browser(&self, _sender: Option<&AnyObject>) {
            show_internal_page(self.mtm(), "purowser://settings#import");
        }

        #[unsafe(method(toggleSearchSuggestions:))]
        fn toggle_search_suggestions(&self, _sender: Option<&AnyObject>) {
            crate::search_suggest::toggle();
        }

        #[unsafe(method(toggleAgentClipboard:))]
        fn toggle_agent_clipboard(&self, _sender: Option<&AnyObject>) {
            if let Some(profile) = with_state(|s| s.profile.dir().to_path_buf()) {
                crate::clipboard::toggle(&profile);
            }
        }

        #[unsafe(method(showNetworkPanel:))]
        fn show_network_panel(&self, _sender: Option<&AnyObject>) {
            crate::network_panel::show(self.mtm());
        }

        #[unsafe(method(toggleRecording:))]
        fn toggle_recording(&self, _sender: Option<&AnyObject>) {
            if let Some(w) = front_window(self.mtm())
                && let Ok(mut w) = w.try_borrow_mut()
            {
                w.toggle_recording();
            }
        }

        /// AppKit asks before it shows one of the app's own entries, or presses it by its shortcut. All of them can be
        /// chosen; the one that records has a tick while the shown tab is being recorded.
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            if item.action() == Some(objc2::sel!(toggleRecording:)) {
                let on = front_window(self.mtm())
                    .is_some_and(|w| w.try_borrow().is_ok_and(|w| w.is_recording()));
                item.setState(if on { 1 } else { 0 });
            }
            true
        }

        #[unsafe(method(exportRecording:))]
        fn export_recording(&self, _sender: Option<&AnyObject>) {
            if let Some(w) = front_window(self.mtm())
                && let Ok(w) = w.try_borrow()
            {
                w.export_recording_dialog();
            }
        }

        #[unsafe(method(toggleNetworkDecryption:))]
        fn toggle_network_decryption(&self, _sender: Option<&AnyObject>) {
            crate::net::set_decrypt(!crate::net::decrypt());
        }
    }
);

impl AppDelegate {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

static LAUNCHED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether `applicationDidFinishLaunching` has run (the first window exists).
pub fn launched() -> bool {
    LAUNCHED.load(std::sync::atomic::Ordering::Acquire)
}

pub fn open_window(mtm: MainThreadMarker, url: Option<&str>) {
    open_window_of_kind(mtm, url, false);
}

thread_local! {
    /// Links another app sent before the first window existed.
    static PENDING_URLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// One of the browser's own pages in the front normal window (a private window keeps nothing to show there): its
/// tab if one shows it, else a new one; a new window when there is none.
pub fn show_internal_page(mtm: MainThreadMarker, url: &str) {
    let window = key_window(mtm)
        .filter(|w| w.try_borrow().is_ok_and(|w| !w.is_private()))
        .or_else(|| {
            with_state(|s| {
                s.windows
                    .iter()
                    .find(|w| w.try_borrow().is_ok_and(|w| !w.is_private()))
                    .cloned()
            })
            .flatten()
        });
    match window {
        Some(w) => {
            if let Ok(mut w) = w.try_borrow_mut() {
                w.show_internal(url);
                w.ns_window().makeKeyAndOrderFront(None);
            }
        }
        None => open_window(mtm, Some(url)),
    }
}

/// A link from another app: a new tab, shown, in the front normal window (never a private one); a new window when
/// there is none.
fn open_from_elsewhere(mtm: MainThreadMarker, url: &str) {
    let window = key_window(mtm)
        .filter(|w| w.try_borrow().is_ok_and(|w| !w.is_private()))
        .or_else(|| {
            with_state(|s| {
                s.windows
                    .iter()
                    .find(|w| w.try_borrow().is_ok_and(|w| !w.is_private()))
                    .cloned()
            })
            .flatten()
        });
    match window {
        Some(w) => {
            if let Ok(mut w) = w.try_borrow_mut() {
                if let Some(path) = url.strip_prefix("file://") {
                    let path = objc2_foundation::NSString::from_str(path);
                    let path = path
                        .stringByRemovingPercentEncoding()
                        .map(|p| p.to_string());
                    if let Some(p) = path {
                        w.open_file(std::path::Path::new(&p));
                    }
                } else {
                    w.open_tab(pw_core::tabs::Owner::Human, Some(url), true);
                }
                w.ns_window().makeKeyAndOrderFront(None);
            }
        }
        None => open_window(mtm, Some(url)),
    }
    NSApplication::sharedApplication(mtm).activate();
}

/// Whether an NSWindow is a private browser window.
pub fn is_private_window(window: &objc2_app_kit::NSWindow) -> bool {
    with_state(|s| {
        s.windows.iter().any(|w| {
            w.try_borrow()
                .is_ok_and(|w| w.is_private() && std::ptr::eq(w.ns_window(), window))
        })
    })
    .unwrap_or(false)
}

/// File → New Private Window (D-43).
pub fn open_private_window(mtm: MainThreadMarker) {
    open_window_of_kind(mtm, None, true);
}

fn open_window_of_kind(mtm: MainThreadMarker, url: Option<&str>, private: bool) {
    let Some(mut config) = with_state(|s| crate::page::PageConfig::for_profile(&s.profile)) else {
        return;
    };
    if private {
        config = config.private();
        // Its pages follow the system's look even while the app's is set (its chrome is always dark).
        crate::theme::watch_system();
    }
    let window = BrowserWindow::new(mtm, config);
    {
        let mut w = window.borrow_mut();
        w.apply_theme();
        let url = url.and_then(|u| pw_core::input::resolve(u, pw_core::input::DEFAULT_SEARCH));
        w.open_tab(
            pw_core::tabs::Owner::Human,
            url.as_ref().map(|r| r.url()),
            true,
        );
        w.show();
    }
    with_state(|s| s.windows.push(window));
}

/// A new window whose tab continues another window's (Move Tab to New Window).
pub fn open_window_with_tab(
    mtm: MainThreadMarker,
    state: Option<Vec<u8>>,
    url: Option<String>,
    private: bool,
) {
    open_window_with_tab_at(mtm, state, url, None, private);
}

/// The same, its top left near `at` (a screen point: where a torn-off tab was dropped).
pub fn open_window_with_tab_at(
    mtm: MainThreadMarker,
    state: Option<Vec<u8>>,
    url: Option<String>,
    at: Option<objc2_foundation::NSPoint>,
    private: bool,
) {
    let Some(mut config) = with_state(|s| crate::page::PageConfig::for_profile(&s.profile)) else {
        return;
    };
    if private {
        config = config.private();
        // Its pages follow the system's look even while the app's is set (its chrome is always dark).
        crate::theme::watch_system();
    }
    let window = BrowserWindow::new(mtm, config);
    {
        let mut w = window.borrow_mut();
        w.apply_theme();
        w.adopt_tab(state, url);
        w.show();
        if let Some(at) = at {
            // The tab under the pointer, as if the window came out with it.
            w.ns_window()
                .setFrameTopLeftPoint(objc2_foundation::NSPoint::new(at.x - 80.0, at.y + 20.0));
        }
    }
    with_state(|s| s.windows.push(window));
}

/// Queued from the policy reader so it never opens a sheet while holding the cache lock.
pub fn site_policy_notice(fallback: bool) {
    if headless() {
        return;
    }
    let mtm = MainThreadMarker::new().expect("main queue");
    let Some(window) =
        key_window(mtm).or_else(|| with_state(|s| s.windows.first().cloned()).flatten())
    else {
        return;
    };
    let Ok(w) = window.try_borrow() else { return };
    let message = if fallback {
        pw_i18n::SITE_POLICY_UNREADABLE_PREVIOUS()
    } else {
        pw_i18n::SITE_POLICY_UNREADABLE_ASK()
    };
    crate::requests::log(format!("site-policy-notice:{message}"));
    if std::env::var_os("PUROWSER_NO_DIALOGS").is_some() {
        return;
    }
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(pw_i18n::SITE_POLICY_UNREADABLE_TITLE()));
    alert.setInformativeText(&NSString::from_str(message));
    alert.beginSheetModalForWindow_completionHandler(w.ns_window(), None);
}

/// Tells the user (as a sheet on the first window) that the previous session was damaged and where it was kept.
fn show_session_notice(mtm: MainThreadMarker) {
    let Some(path) = with_state(|s| s.session_notice.take()).flatten() else {
        return;
    };
    if std::env::var_os("PUROWSER_NO_DIALOGS").is_some() {
        return;
    }
    let Some(window) = with_state(|s| s.windows.first().cloned()).flatten() else {
        return;
    };
    let Ok(w) = window.try_borrow() else { return };
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(pw_i18n::SESSION_CORRUPT_TITLE()));
    alert.setInformativeText(&NSString::from_str(&pw_i18n::fill(
        pw_i18n::SESSION_CORRUPT_MESSAGE(),
        &[("path", &path)],
    )));
    alert.beginSheetModalForWindow_completionHandler(w.ns_window(), None);
}

/// Reopens the saved session; tabs come back suspended and only each window's active tab loads.
/// Returns false when there was nothing to restore.
fn restore_session(mtm: MainThreadMarker) -> bool {
    let Some((dir, config)) = with_state(|s| {
        (
            s.profile.dir().to_path_buf(),
            crate::page::PageConfig::for_profile(&s.profile),
        )
    }) else {
        return false;
    };
    let session = match pw_core::session::load(&dir) {
        pw_core::session::Loaded::Ok(s) => s,
        pw_core::session::Loaded::Missing => return false,
        pw_core::session::Loaded::Corrupt { backup, reason } => {
            eprintln!(
                "purowser: the saved session was unreadable ({reason}); moved to {}",
                backup.display()
            );
            crate::log::log(format!(
                "session unreadable ({reason}), moved to {}",
                backup.display()
            ));
            with_state(|s| s.session_notice = Some(backup.display().to_string()));
            return false;
        }
    };
    let mut restored = false;
    for state in session.windows {
        let window = BrowserWindow::new(mtm, config.clone());
        {
            let mut w = window.borrow_mut();
            w.apply_theme();
            w.restore(&state);
            w.show();
        }
        with_state(|s| s.windows.push(window));
        restored = true;
    }
    restored
}

/// Debug builds: `PUROWSER_DEBUG_SNAPSHOT=<file.png>` captures the first window after `PUROWSER_DEBUG_DELAY`
/// seconds (default 4) and quits. Used to check the UI without screen recording permission until test hooks land.
fn debug_snapshot_on_request(mtm: MainThreadMarker) {
    let Some(path) = std::env::var_os("PUROWSER_DEBUG_SNAPSHOT") else {
        return;
    };
    let delay: f64 = std::env::var("PUROWSER_DEBUG_DELAY")
        .ok()
        .and_then(|d| d.parse().ok())
        .unwrap_or(4.0);
    let path = std::path::PathBuf::from(path);
    let block = block2::RcBlock::new(move |_t: std::ptr::NonNull<objc2_foundation::NSTimer>| {
        let Some(window) = with_state(|s| s.windows.first().cloned()).flatten() else {
            return;
        };
        let path = path.clone();
        window.borrow().capture_png(move |png| {
            match png {
                // io-ok: debug-only snapshot request, the app quits right after.
                Some(bytes) => match std::fs::write(&path, bytes) {
                    Ok(()) => eprintln!("[debug] snapshot written to {}", path.display()),
                    Err(e) => eprintln!("[debug] snapshot write failed: {e}"),
                },
                None => eprintln!("[debug] snapshot failed"),
            }
            NSApplication::sharedApplication(mtm).terminate(None);
        });
    });
    unsafe {
        objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(
            delay, false, &block,
        )
    };
}

/// Adds or removes a bookmark, saves off the main thread, and refreshes every window on the next turn.
pub fn toggle_bookmark(url: &str, title: &str) {
    edit_bookmarks(|b| {
        b.toggle(url, title);
        true
    });
}

/// Changes the bookmark list; when `edit` says it changed, saves it (off the main thread) and updates every window
/// (the bar, the star, an open bookmarks page). Returns what `edit` said.
pub fn edit_bookmarks(edit: impl FnOnce(&mut pw_core::bookmarks::Bookmarks) -> bool) -> bool {
    let saved = with_state(|s| {
        let changed = edit(&mut s.bookmarks);
        if changed {
            s.bookmarks_changes += 1;
        }
        changed.then(|| (s.bookmarks.clone(), s.profile.dir().to_path_buf()))
    })
    .flatten();
    let Some((bookmarks, dir)) = saved else {
        return false;
    };
    std::thread::spawn(move || {
        if let Err(e) = bookmarks.save(&dir) {
            eprintln!("purowser: saving bookmarks failed: {e}");
        }
    });
    refresh_windows_later();
    true
}

/// Records a visit in a human tab.
pub fn record_visit(url: &str, title: &str) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    with_state(|s| {
        s.history.record(url, title, now);
        s.history_dirty = true;
    });
}

/// A page's title arrived after its visit was recorded.
pub fn history_title(url: &str, title: &str) {
    with_state(|s| {
        if s.history.title_of(url).is_some_and(|t| t != title) {
            s.history.set_title(url, title);
            s.history_dirty = true;
        }
    });
}

/// Changes the theme (each part only when given), remembers it, and puts it in force everywhere.
pub fn set_theme(
    mtm: MainThreadMarker,
    appearance: Option<pw_core::settings::Appearance>,
    accent: Option<Option<pw_core::settings::Swatch>>,
    tint: Option<Option<pw_core::settings::Swatch>>,
) {
    let settings = with_state(|s| {
        let before = s.settings.clone();
        if let Some(a) = appearance {
            s.settings.appearance = a;
        }
        if let Some(a) = accent {
            s.settings.accent = a;
        }
        if let Some(t) = tint {
            s.settings.tint = t;
        }
        s.settings_dirty |= s.settings != before;
        s.settings.clone()
    });
    if let Some(settings) = settings {
        crate::theme::apply(mtm, &settings);
    }
    crate::internal_pages::changed("settings");
}

/// Whether windows' frames show what is behind them (Settings).
pub fn set_translucent(mtm: MainThreadMarker, on: bool) {
    let settings = with_state(|s| {
        if s.settings.translucent != on {
            s.settings.translucent = on;
            s.settings_dirty = true;
        }
        s.settings.clone()
    });
    if let Some(settings) = settings {
        crate::theme::apply(mtm, &settings);
    }
    crate::internal_pages::changed("settings");
}

/// How tall the tab row and the toolbar are with the tabs on top (Settings): in force at once in every window, and
/// remembered.
pub fn set_bars(size: pw_core::settings::BarSize) {
    let changed = with_state(|s| {
        let changed = s.settings.bars != size;
        if changed {
            s.settings.bars = size;
            s.settings_dirty = true;
        }
        changed
    })
    .unwrap_or(false);
    crate::internal_pages::changed("settings");
    if changed {
        crate::ui::metrics::set_roomy(size == pw_core::settings::BarSize::Roomy);
        let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
        for w in windows {
            if let Ok(w) = w.try_borrow() {
                w.bars_changed();
            }
        }
    }
}

/// Where the tabs are (the View menu), and whether a side column is collapsed to icons.
pub fn tab_layout() -> (TabLayout, bool) {
    try_with_state(|s| (s.settings.tabs, s.settings.tabs_collapsed)).unwrap_or_default()
}

thread_local! {
    /// The View menu's tab layout items, to tick the current one.
    static TAB_LAYOUT_ITEMS: RefCell<Vec<(TabLayout, Retained<NSMenuItem>)>> = const { RefCell::new(Vec::new()) };
    /// The View menu's "Collapse Tab Column".
    static COLLAPSE_ITEM: RefCell<Option<Retained<NSMenuItem>>> = const { RefCell::new(None) };
}

pub fn set_tab_layout_items(
    items: Vec<(TabLayout, Retained<NSMenuItem>)>,
    collapse: Retained<NSMenuItem>,
) {
    TAB_LAYOUT_ITEMS.with(|m| *m.borrow_mut() = items);
    COLLAPSE_ITEM.with(|m| *m.borrow_mut() = Some(collapse));
    let (layout, rail) = tab_layout();
    tick_tab_layout(layout, rail);
}

fn tick_tab_layout(layout: TabLayout, rail: bool) {
    TAB_LAYOUT_ITEMS.with(|m| {
        for (l, item) in m.borrow().iter() {
            item.setState(if *l == layout { 1 } else { 0 });
        }
    });
    COLLAPSE_ITEM.with(|m| {
        if let Some(item) = m.borrow().as_ref() {
            item.setState(if rail { 1 } else { 0 });
        }
    });
}

/// Moves the tabs in every window and remembers the choice; `rail`: a side column collapsed to icons (kept for
/// when the tabs go to a side while they are on top).
pub fn set_tab_layout(layout: TabLayout, rail: bool) {
    let changed = with_state(|s| {
        let changed = (s.settings.tabs, s.settings.tabs_collapsed) != (layout, rail);
        if changed {
            s.settings.tabs = layout;
            s.settings.tabs_collapsed = rail;
            s.settings_dirty = true;
        }
        changed
    })
    .unwrap_or(false);
    tick_tab_layout(layout, rail);
    crate::internal_pages::changed("settings");
    if changed {
        let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
        for w in windows {
            if let Ok(mut w) = w.try_borrow_mut() {
                w.set_tab_layout(layout, rail);
            }
        }
    }
}

/// The page menu's "Search with Google" in the window with this number.
pub fn search_selection(window_number: isize) {
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    for w in windows {
        if let Ok(w) = w.try_borrow()
            && w.ns_window().windowNumber() == window_number
        {
            w.search_selection();
            return;
        }
    }
}

pub fn toggle_bookmarks_bar() {
    with_state(|s| s.bookmarks_bar = !s.bookmarks_bar);
    refresh_windows_later();
}

/// Every window's downloads button follows the downloads (progress, how the last one ended).
pub fn refresh_download_badges() {
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    for w in windows {
        if let Ok(mut w) = w.try_borrow_mut() {
            w.refresh_download_badge();
        }
    }
}

pub fn refresh_windows_later() {
    window::defer(|| {
        let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
        for w in windows {
            if let Ok(mut w) = w.try_borrow_mut() {
                w.refresh_tabs();
                w.refresh_bookmarks();
            }
        }
    });
}

/// `SIGTERM` (the session daemon closing a session, a plain `kill`) quits the way ⌘Q does: the session and the
/// small stores are written first (`applicationWillTerminate:`). The default action ended the process at once,
/// and whatever changed since the last save (up to a second: the page an agent had just opened) was lost.
fn quit_on_sigterm() {
    use dispatch2::{DispatchObject, DispatchQueue, DispatchSource};
    unsafe { libc::signal(libc::SIGTERM, libc::SIG_IGN) };
    let source = unsafe {
        DispatchSource::new(
            (&raw const dispatch2::_dispatch_source_type_signal).cast_mut(),
            libc::SIGTERM as usize,
            0,
            Some(DispatchQueue::main()),
        )
    };
    let handler = block2::RcBlock::new(|| {
        if let Some(mtm) = MainThreadMarker::new() {
            NSApplication::sharedApplication(mtm).terminate(None);
        }
    });
    // The source copies the block.
    unsafe { source.set_event_handler_with_block(block2::RcBlock::as_ptr(&handler)) };
    source.resume();
    // It watches for the rest of the process.
    std::mem::forget(source);
}

/// The user's answer to the built-in assistant reading the page beside it.
pub fn assistant_read() -> pw_core::settings::AssistantRead {
    with_state(|s| s.settings.assistant_read).unwrap_or_default()
}

/// The model the user chose for the assistant at `provider`, and its reasoning effort.
pub fn assistant_choice(provider: &str) -> pw_core::settings::AssistantChoice {
    with_state(|s| s.settings.choice_at(provider)).unwrap_or_default()
}

/// Remembers the user's choice of provider, model and effort.
pub fn set_assistant_model(provider: String, model: String, thinking: String) {
    with_state(|s| {
        let moved = s.settings.talk_to(&provider);
        let (model, thinking) = (Some(model), Some(thinking));
        if moved || s.settings.assistant_model != model || s.settings.assistant_thinking != thinking
        {
            (s.settings.assistant_model, s.settings.assistant_thinking) = (model, thinking);
            s.settings_dirty = true;
        }
    });
}

/// The provider the user chose for the assistant; `None`: whichever can be reached.
pub fn assistant_provider() -> Option<String> {
    with_state(|s| s.settings.assistant_provider.clone()).flatten()
}

/// Remembers the provider the user means to talk to (chosen, signed in with, or a key just given), with the model they
/// had there last.
pub fn set_assistant_provider(provider: &str) {
    with_state(|s| {
        if s.settings.talk_to(provider) {
            s.settings_dirty = true;
        }
    });
}

/// Remembers the user's answer.
pub fn set_assistant_read(answer: pw_core::settings::AssistantRead) {
    with_state(|s| {
        if s.settings.assistant_read != answer {
            s.settings.assistant_read = answer;
            s.settings_dirty = true;
        }
    });
}

/// The assistant's sign-in changed or was read: every open panel is told its model. `outcome`: how a sign-in the
/// user started ended, if one just did.
pub fn assistant_account_changed(outcome: Option<crate::assistant::SignIn>) {
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    // Called from the provider's answer or a WebKit callback: the windows are told a moment later.
    crate::window::defer(move || {
        for w in windows {
            if let Ok(mut w) = w.try_borrow_mut() {
                w.assistant_model_changed(outcome);
            }
        }
    });
}

/// The browser asks the user something about a step of the assistant's, in window `window`'s panel. No such
/// window: no.
pub fn assistant_ask(window: usize, id: u64, ask: serde_json::Value) {
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    for w in windows {
        if let Ok(mut w) = w.try_borrow_mut()
            && w.id() == window
        {
            return w.assistant_ask(id, ask);
        }
    }
    crate::assistant::answer_ask(id, crate::assistant::Choice::Refuse);
}

/// Whether the built-in assistant is on: yes, unless `PUROWSER_ASSISTANT=0` turns it off (its button then
/// isn't in the toolbar).
pub fn assistant_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PUROWSER_ASSISTANT").is_none_or(|v| v != "0"))
}

/// `PUROWSER_BACKGROUND=1` (set by the test harness): never activate the app or steal keyboard focus.
pub fn background_mode() -> bool {
    std::env::var_os("PUROWSER_BACKGROUND").is_some() || headless()
}

/// Engine host mode: no Dock icon or menu bar, never activates, and its window is on screen
/// but fully transparent and mouse-transparent, behind everything (so pages run at full speed). Agent
/// control is always on. `--headless` or `PUROWSER_HEADLESS=1`.
/// Whether anyone can answer an agent's question in the window's bar. Not in a headless host (its window is
/// invisible), nor when automation started the browser without dialogs (`PUROWSER_NO_DIALOGS`): no one watches
/// it. The test harness answers the bar itself and says so with `PUROWSER_TEST_ANSWERS=1` (test builds).
pub fn can_ask_user() -> bool {
    (cfg!(feature = "test-hooks") && std::env::var("PUROWSER_TEST_ANSWERS").is_ok_and(|v| v == "1"))
        || (!headless() && std::env::var_os("PUROWSER_NO_DIALOGS").is_none())
}

pub fn headless() -> bool {
    std::env::var_os("PUROWSER_HEADLESS").is_some() || std::env::args().any(|a| a == "--headless")
}

thread_local! {
    /// View → Developer → Allow Web Inspector, to tick.
    static INSPECTOR_ITEM: RefCell<Option<Retained<NSMenuItem>>> = const { RefCell::new(None) };
}

pub fn web_inspector_allowed() -> bool {
    try_with_state(|s| s.settings.web_inspector).unwrap_or(false)
}

pub fn set_web_inspector_item(item: Retained<NSMenuItem>) {
    item.setState(if web_inspector_allowed() { 1 } else { 0 });
    INSPECTOR_ITEM.with(|i| *i.borrow_mut() = Some(item));
}

/// Whether the Mac may change what is typed (Settings → Typing; `typing_changes`).
pub fn typing_changes() -> bool {
    try_with_state(|s| s.settings.typing_changes).unwrap_or(false)
}

/// Settings → Typing's switch: in force at once, in every page and field.
pub fn set_typing_changes(mtm: MainThreadMarker, on: bool) {
    with_state(|s| {
        if s.settings.typing_changes != on {
            s.settings.typing_changes = on;
            s.settings_dirty = true;
        }
    });
    crate::typing_changes::apply(mtm, on);
    crate::internal_pages::changed("settings");
}

/// Every web view of the profile's, from every window: tabs' pages and the assistant's.
pub fn all_webviews() -> Vec<Retained<objc2_web_kit::WKWebView>> {
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    windows
        .iter()
        .filter_map(|w| w.try_borrow().ok().map(|w| w.webviews()))
        .flatten()
        .collect()
}

/// Whether View Source wraps long lines (its switch, remembered).
pub fn source_wrap() -> bool {
    try_with_state(|s| s.settings.source_wrap).unwrap_or(true)
}

/// View Source's wrap switch: remembered for the next source shown.
pub fn set_source_wrap(on: bool) {
    with_state(|s| {
        if s.settings.source_wrap != on {
            s.settings.source_wrap = on;
            s.settings_dirty = true;
        }
    });
}

/// Whether a trackpad pinch magnifies the user's pages (Settings).
pub fn pinch_zoom() -> bool {
    try_with_state(|s| s.settings.pinch_zoom).unwrap_or(true)
}

/// Lets a trackpad pinch magnify the user's pages (or stops it), in every window, and remembers it.
pub fn set_pinch_zoom(on: bool) {
    with_state(|s| {
        if s.settings.pinch_zoom != on {
            s.settings.pinch_zoom = on;
            s.settings_dirty = true;
        }
    });
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    for w in windows {
        if let Ok(w) = w.try_borrow() {
            w.apply_pinch_zoom(on);
        }
    }
    crate::internal_pages::changed("settings");
}

/// The interface's language: `PUROWSER_UI_LANG` when set (a test pins it), else the user's choice, else the first
/// of the Mac's languages a built-in pack speaks (English when none does).
fn ui_language(chosen: Option<String>) -> String {
    std::env::var("PUROWSER_UI_LANG")
        .ok()
        .filter(|l| !l.is_empty())
        .or(chosen)
        .unwrap_or_else(|| system_language().to_string())
}

/// The pack the Mac's own languages ask for.
pub fn system_language() -> &'static str {
    let preferred: Vec<String> = objc2_foundation::NSLocale::preferredLanguages()
        .iter()
        .map(|l| l.to_string())
        .collect();
    pw_i18n::pick(&preferred)
}

/// The language the interface will speak once Purowser opens again, when it isn't the one in force: what it is chosen
/// by, and its name.
pub fn language_to_come() -> Option<(&'static str, &'static str)> {
    let chosen = with_state(|s| s.settings.language.clone())?;
    // As at the start: a language that isn't there any more leaves the Mac's.
    let next = pw_i18n::found(&ui_language(chosen)).or_else(|| pw_i18n::found(&ui_language(None)));
    next.filter(|(code, _)| *code != pw_i18n::language())
}

/// The interface's language the user chose (`None`: the Mac's), kept; in force when Purowser opens again.
pub fn set_language(choice: Option<String>) {
    with_state(|s| {
        if s.settings.language != choice {
            s.settings.language = choice;
            s.settings_dirty = true;
        }
    });
    crate::internal_pages::changed("settings");
}

/// Allows (or stops) inspecting the user's pages, in every window, and remembers it.
pub fn set_web_inspector(on: bool) {
    with_state(|s| {
        if s.settings.web_inspector != on {
            s.settings.web_inspector = on;
            s.settings_dirty = true;
        }
    });
    INSPECTOR_ITEM.with(|i| {
        if let Some(item) = i.borrow().as_ref() {
            item.setState(if on { 1 } else { 0 });
        }
    });
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    for w in windows {
        if let Ok(w) = w.try_borrow() {
            w.apply_web_inspector(on);
        }
    }
}

/// Settings → the loop guard: remembered; pages opened from now on have it.
pub fn set_loop_guard(on: bool) {
    with_state(|s| {
        if s.settings.loop_guard != on {
            s.settings.loop_guard = on;
            s.settings_dirty = true;
        }
    });
    crate::page::set_loop_guard(on);
    crate::internal_pages::changed("settings");
}

/// Settings → how long journals are kept: remembered, and in force at once.
pub fn set_journal_days(age: pw_core::settings::JournalAge) {
    with_state(|s| {
        if s.settings.journal_days != age {
            s.settings.journal_days = age;
            s.settings_dirty = true;
        }
    });
    crate::journal::set_days(age);
    crate::internal_pages::changed("settings");
}

/// Settings → Share saved passwords with agents: remembered, and in force at once.
pub fn set_share_passwords(on: bool) {
    with_state(|s| {
        if s.settings.share_passwords_with_agents != on {
            s.settings.share_passwords_with_agents = on;
            s.settings_dirty = true;
        }
    });
    let flag = std::env::args().any(|a| a == crate::passwords::SHARE_FLAG);
    crate::passwords::set_shared(on || flag);
    crate::internal_pages::changed("settings");
}

/// Settings → Passwords: saved passwords fill in private windows (pages opened after the change).
pub fn set_private_passwords(on: bool) {
    with_state(|s| {
        if s.settings.private_passwords != on {
            s.settings.private_passwords = on;
            s.settings_dirty = true;
        }
    });
    crate::internal_pages::changed("settings");
}

/// Whether saved passwords fill in private windows.
pub fn private_passwords() -> bool {
    try_with_state(|s| s.settings.private_passwords).unwrap_or(false)
}

/// A find result for the page whose web view is at `key` (whichever window shows it).
pub fn find_result(key: usize, found: crate::find_bar::Found) {
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    for w in windows {
        if let Ok(w) = w.try_borrow() {
            w.find_result(key, found);
        }
    }
}

/// Runs `f` on the frontmost browser window by window order (another app's window may be key), bringing it front.
pub fn in_front_window(f: impl FnOnce(&mut BrowserWindow)) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let windows = with_state(|s| s.windows.clone()).unwrap_or_default();
    let ordered = NSApplication::sharedApplication(mtm).orderedWindows();
    let front = ordered.iter().find_map(|ns| {
        windows
            .iter()
            .find(|w| {
                w.try_borrow()
                    .is_ok_and(|w| std::ptr::eq(w.ns_window(), &*ns))
            })
            .cloned()
    });
    if let Some(w) = front.or_else(|| windows.first().cloned())
        && let Ok(mut w) = w.try_borrow_mut()
    {
        w.ns_window().makeKeyAndOrderFront(None);
        f(&mut w);
    }
}

/// The window registry entry for the key window, if it's one of ours.
/// The key window, or (while the app is in the background) the first one.
pub fn front_window(mtm: MainThreadMarker) -> Option<Shared> {
    key_window(mtm).or_else(|| with_state(|s| s.windows.first().cloned()).flatten())
}

pub fn key_window(mtm: MainThreadMarker) -> Option<Shared> {
    let key = NSApplication::sharedApplication(mtm).keyWindow()?;
    with_state(|s| {
        s.windows
            .iter()
            .find(|w| {
                w.try_borrow()
                    .is_ok_and(|w| std::ptr::eq(w.ns_window(), &*key))
            })
            .cloned()
    })
    .flatten()
}

/// App-wide tab shortcuts handled before AppKit routes the key: ⌘1–⌘9 (tab by position), ⌘⇧[ / ⌘⇧], and ⌃Tab / ⌃⇧Tab
/// (AppKit would otherwise use ⌃Tab for key-view navigation). Returns true when the event was consumed.
/// F12 (no other modifier): the Web Inspector, as View → Developer → Show Web Inspector (⌥⌘I).
fn handle_inspector_key(mtm: MainThreadMarker, event: &NSEvent) -> bool {
    use objc2_app_kit::NSEventModifierFlags as M;
    const F12: u16 = 111;
    if event.r#type() != objc2_app_kit::NSEventType::KeyDown || event.keyCode() != F12 {
        return false;
    }
    let mods = event.modifierFlags() & (M::Command | M::Option | M::Control | M::Shift);
    if !mods.is_empty() {
        return false;
    }
    unsafe {
        NSApplication::sharedApplication(mtm).sendAction_to_from(
            objc2::sel!(showWebInspector:),
            None,
            None,
        )
    }
}

fn handle_tab_number_shortcut(mtm: MainThreadMarker, event: &NSEvent) -> bool {
    use objc2_app_kit::NSEventModifierFlags as M;
    if event.r#type() != objc2_app_kit::NSEventType::KeyDown {
        return false;
    }
    let mods = event.modifierFlags() & M::DeviceIndependentFlagsMask;
    let chars = event
        .charactersIgnoringModifiers()
        .map(|c| c.to_string())
        .unwrap_or_default();
    let action: Box<dyn FnOnce(&Shared)> = if mods == M::Command {
        let Some(n) = chars.parse::<usize>().ok().filter(|n| (1..=9).contains(n)) else {
            return false;
        };
        Box::new(move |w| window::select_tab_number(w, n))
    } else if mods == M::Command | M::Shift && matches!(chars.as_str(), "{" | "}" | "[" | "]") {
        // ⌘⇧[ / ⌘⇧]: keyboards report the shifted character ("{") or the base one depending on layout.
        let offset = if matches!(chars.as_str(), "{" | "[") {
            -1
        } else {
            1
        };
        Box::new(move |w| window::select_tab_relative(w, offset))
    } else if chars == "\t" && (mods == M::Control || mods == M::Control | M::Shift) {
        let offset = if mods.contains(M::Shift) { -1 } else { 1 };
        Box::new(move |w| window::select_tab_relative(w, offset))
    } else {
        return false;
    };
    // The event's own window (works whether or not the app is active), else the key window.
    let number = event.windowNumber();
    let target = with_state(|s| {
        s.windows
            .iter()
            .find(|w| {
                w.try_borrow()
                    .is_ok_and(|w| w.ns_window().windowNumber() == number)
            })
            .cloned()
    })
    .flatten()
    .or_else(|| key_window(mtm));
    match target {
        Some(w) => {
            action(&w);
            true
        }
        None => false,
    }
}

/// Removes a closing window from the registry. Called from `windowWillClose:`; the release is deferred to the next
/// run loop turn (no teardown inside callbacks).
pub fn forget_window(id: usize) {
    let removed = with_state(|s| {
        let i = s
            .windows
            .iter()
            .position(|w| w.try_borrow().is_ok_and(|w| w.id() == id))?;
        Some(s.windows.remove(i))
    })
    .flatten();
    if let Some(window) = removed {
        window::defer(move || {
            if let Ok(mut w) = window.try_borrow_mut() {
                w.forget_tabs();
            }
            drop(window);
            // The last private window gone: its store goes too, and with it what its pages kept (D-43).
            let private_left = with_state(|s| {
                s.windows
                    .iter()
                    .any(|w| w.try_borrow().is_ok_and(|w| w.is_private()))
            })
            .unwrap_or(false);
            if !private_left {
                crate::page::forget_private_store();
                crate::downloads::forget_private();
            }
        });
    }
}

struct Args {
    profile: PathBuf,
    url: Option<String>,
    /// Delete the profile's site data (its WebKit data store) and exit.
    remove_data: bool,
}

/// Pages' requests go out through the same HTTP loader as Safari's, where Safari uses the system's newer one.
///
/// WebKit gives that loader to Safari by name, and to any other app that asks with a default; without it a server
/// sees another HTTP/2 preface and another order of request headers than Safari sends, from every web view. Safari
/// gets it only while the system's own switch for it is on, so that switch decides here too: on a Mac where Safari
/// keeps the older loader, so do we. A registered default: one the user set (`defaults write`) wins either way.
fn safari_http_loader() {
    if crate::own_client::safari_uses_newer_loader() != Some(true) {
        return;
    }
    let key = NSString::from_str("WebKitExperimentalCFNetworkNetworkLoaderEnabled");
    let yes = objc2_foundation::NSNumber::new_bool(true);
    let dict = objc2_foundation::NSDictionary::from_slices(
        &[&*key],
        &[&*yes as &objc2::runtime::AnyObject],
    );
    unsafe { objc2_foundation::NSUserDefaults::standardUserDefaults().registerDefaults(&dict) };
}

fn parse_args() -> Result<Args, String> {
    let mut profile = None;
    let mut url = None;
    let mut remove_data = false;
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--profile" => {
                profile = Some(PathBuf::from(
                    it.next().ok_or("--profile requires a directory")?,
                ))
            }
            // Arguments added by LaunchServices
            s if s.starts_with("-psn_") || s.starts_with("-NS") || s.starts_with("-Apple") => {
                it.next();
            }
            "--remove-data" => remove_data = true,
            "--control" => {}  // read by `control::wanted_at_launch`
            "--headless" => {} // read by `headless`
            s if s == crate::passwords::SHARE_FLAG => {} // read with the passwords
            // Speculative workflows on for every connection (read by the control plane).
            s if s == pw_protocol::features::SPECULATIVE_WORKFLOWS_FLAG => {}
            // The user's answers to what agents ask, for this host (a daemon's session; D-42).
            s if s == pw_core::approvals::FLAG => {
                pw_core::approvals::parse_flag(
                    &it.next().ok_or("--approval needs <name>=<answer>")?,
                )?;
            }
            // What agents may do on a site, for this host (read by `site_policy`).
            s if s == pw_core::site_policies::FLAG => {
                pw_core::site_policies::parse_flag(
                    &it.next().ok_or("--site-policy needs <site>=<policy>")?,
                )?;
            }
            s if !s.starts_with('-') => url = Some(s.to_string()),
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    let profile = match profile {
        Some(p) => p,
        None => {
            let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
            PathBuf::from(home).join("Library/Application Support/Purowser/default")
        }
    };
    Ok(Args {
        profile,
        url,
        remove_data,
    })
}

/// `--remove-data`: deletes the profile's WebKit data store (cookies, storage, caches, service workers; WebKit keeps
/// it outside the profile directory), without opening a window. Run when nothing uses the profile (the lock is held
/// here); the daemon does before deleting a session.
fn remove_data(mtm: MainThreadMarker, profile: &Profile) -> ExitCode {
    use std::cell::Cell;
    let uuid = objc2_foundation::NSUUID::from_string(&NSString::from_str(
        &pw_core::profile::format_uuid(&profile.store_id()),
    ));
    let Some(uuid) = uuid else {
        eprintln!("purowser: bad data store id");
        return ExitCode::FAILURE;
    };
    let done: std::rc::Rc<Cell<Option<bool>>> = Default::default();
    let d = done.clone();
    let block = block2::RcBlock::new(move |error: *mut objc2_foundation::NSError| {
        if let Some(e) = unsafe { error.as_ref() } {
            eprintln!(
                "purowser: removing the data store failed: {}",
                e.localizedDescription()
            );
        }
        d.set(Some(error.is_null()));
    });
    // WebKit sets up its main-thread machinery with its first object; removing a store before that crashes in
    // WebKit's I/O queue. A non-persistent store touches nothing on disk.
    let _warm = unsafe { objc2_web_kit::WKWebsiteDataStore::nonPersistentDataStore(mtm) };
    unsafe {
        objc2_web_kit::WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(
            &uuid, &block, mtm,
        )
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while done.get().is_none() && std::time::Instant::now() < deadline {
        let until = objc2_foundation::NSDate::dateWithTimeIntervalSinceNow(0.05);
        unsafe {
            objc2_foundation::NSRunLoop::currentRunLoop()
                .runMode_beforeDate(objc2_foundation::NSDefaultRunLoopMode, &until)
        };
    }
    match done.get() {
        Some(true) => ExitCode::SUCCESS,
        Some(false) => ExitCode::FAILURE,
        None => {
            eprintln!("purowser: removing the data store timed out");
            ExitCode::FAILURE
        }
    }
}

fn fatal_alert(mtm: MainThreadMarker, message: &str, info: &str) {
    // No modal dialogs in automated tests (the stderr message is enough).
    if std::env::var_os("PUROWSER_NO_DIALOGS").is_some() {
        return;
    }
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(message));
    alert.setInformativeText(&NSString::from_str(info));
    if !crate::unseen::on() {
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }
    alert.runModal();
}

pub fn run() -> ExitCode {
    let mtm = MainThreadMarker::new().expect("main thread");
    // The subclass must become the shared application before NSApplication::sharedApplication is called.
    let app: Retained<PwApplication> =
        unsafe { msg_send![PwApplication::class(), sharedApplication] };
    let app: Retained<NSApplication> = Retained::into_super(app);
    app.setActivationPolicy(if headless() {
        NSApplicationActivationPolicy::Accessory
    } else {
        NSApplicationActivationPolicy::Regular
    });

    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("purowser: {e}");
            return ExitCode::FAILURE;
        }
    };

    #[cfg(feature = "test-hooks")]
    if let Ok(lang) = std::env::var("PUROWSER_LANG") {
        prefer_language(&lang);
    }
    crate::languages::load();
    // The interface's language, until the profile says: the Mac's (an alert about the profile speaks it).
    pw_i18n::set_language(&ui_language(None));
    // Spike the scroll bar style of this run's pages, whatever the system says.
    #[cfg(feature = "test-hooks")]
    if let Ok(style) = std::env::var("PUROWSER_SCROLLERS") {
        set_scroll_bars(&style);
    }

    let profile = match Profile::open(&args.profile) {
        Ok(p) => {
            // A test run's store is noted as it is made: a run killed before it could remove it leaves it named.
            #[cfg(feature = "test-hooks")]
            pw_hooks::note_test_store(&args.profile);
            p
        }
        Err(ProfileError::Locked(dir)) => {
            eprintln!("purowser: profile in use: {}", dir.display());
            autoreleasepool(|_| {
                fatal_alert(
                    mtm,
                    pw_i18n::ERROR_PROFILE_LOCKED_TITLE(),
                    &pw_i18n::fill(
                        pw_i18n::ERROR_PROFILE_LOCKED_MESSAGE(),
                        &[("path", &dir.display().to_string())],
                    ),
                )
            });
            return ExitCode::FAILURE;
        }
        Err(ProfileError::TooNew { dir, format }) => {
            eprintln!(
                "purowser: profile format {format} is newer than this build: {}",
                dir.display()
            );
            autoreleasepool(|_| {
                fatal_alert(
                    mtm,
                    pw_i18n::ERROR_PROFILE_TOO_NEW_TITLE(),
                    &pw_i18n::fill(
                        pw_i18n::ERROR_PROFILE_TOO_NEW_MESSAGE(),
                        &[("path", &dir.display().to_string())],
                    ),
                )
            });
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("purowser: {e}");
            return ExitCode::FAILURE;
        }
    };

    // The language the user chose in Settings, if any: in force from here on (menus and windows are built after).
    pw_i18n::set_language(&ui_language(
        pw_core::settings::Settings::load(profile.dir()).language,
    ));

    if args.remove_data {
        return remove_data(mtm, &profile);
    }

    #[cfg(feature = "test-hooks")]
    if let Err(e) = crate::hooks::start(profile.dir()) {
        eprintln!("purowser: test hooks failed to start: {e}");
        return ExitCode::FAILURE;
    }

    crate::log::init(profile.dir().to_path_buf());
    crate::languages::tell_the_log();
    crate::control::log_timing_overrides();
    crate::log::log(format!(
        "start {} pid {}",
        pw_version::VERSION,
        std::process::id()
    ));

    // The proxy before the control socket: an agent connecting at once can use `net.*` right away.
    crate::net::start(profile.dir());
    crate::permissions::open(profile.dir());
    crate::favicon::open(profile.dir());
    crate::search_suggest::load(profile.dir());
    crate::memory::load(profile.dir());

    // With settings that can't be read nothing is deleted by its age.
    if let Some(s) = pw_core::settings::Settings::read(profile.dir()) {
        crate::journal::set_days(s.journal_days);
    }
    crate::journal::open_if_there(profile.dir());
    if crate::control::wanted_at_launch(profile.dir()) {
        crate::control::set_enabled(true, profile.dir());
    }
    // The user's passwords: opened now, read the first time they are needed. A host started to share the user's
    // passwords with agents (the daemon's sessions) uses the user's default profile's.
    crate::approvals::open(profile.dir());
    crate::site_policy::open(profile.dir());
    let share_flag = std::env::args().any(|a| a == crate::passwords::SHARE_FLAG);
    match crate::passwords::default_profile().filter(|_| share_flag && headless()) {
        Some(user) => crate::passwords::open(&user),
        None => crate::passwords::open(profile.dir()),
    }
    // The waits sites earned in earlier launches (a small file, read once before the run loop starts).
    crate::control::load_site_waits(pw_core::site_waits::SiteWaits::load(profile.dir()));

    STATE.with(|s| {
        *s.borrow_mut() = Some(AppState {
            saver: crate::persist::Saver::start(profile.dir().to_path_buf()),
            // Small file, read once before the run loop starts.
            bookmarks: pw_core::bookmarks::Bookmarks::load(profile.dir()),
            bookmarks_changes: 0,
            bookmarks_bar: true,
            // Small file, read once before the run loop starts.
            settings: {
                let s = pw_core::settings::Settings::load(profile.dir());
                crate::passwords::set_shared(s.share_passwords_with_agents || share_flag);
                crate::page::set_loop_guard(s.loop_guard);
                // Before the first window is laid out.
                crate::ui::metrics::set_roomy(s.bars == pw_core::settings::BarSize::Roomy);
                s
            },
            settings_dirty: false,
            history: pw_core::history::History::load(profile.dir()),
            // Small file, read once before the run loop starts.
            site_notes: pw_core::site_notes::SiteNotes::load(profile.dir()),
            site_notes_dirty: false,
            // Small file, read once before the run loop starts.
            origins: pw_core::origins::Origins::load(profile.dir()),
            origins_dirty: false,
            history_dirty: false,
            session_notice: None,
            profile,
            windows: Vec::new(),
            initial_url: args.url,
        });
    });

    safari_http_loader();

    // What is typed stays as typed unless the user lets the Mac change it (Settings → Typing): set before WebKit and
    // AppKit read it.
    crate::typing_changes::apply_at_launch(typing_changes());

    if cfg!(debug_assertions) {
        let defaults = objc2_foundation::NSUserDefaults::standardUserDefaults();
        // The Web Inspector opens docked to the right of the page, not in a window of its own. Registered defaults:
        // once the user docks it elsewhere or detaches it, WebKit keeps their choice.
        let yes = objc2_foundation::NSNumber::new_bool(true);
        let right = objc2_foundation::NSNumber::new_i32(1);
        let starts =
            NSString::from_str("__WebInspectorPageGroupLevel1__.WebKit2InspectorStartsAttached");
        let side =
            NSString::from_str("__WebInspectorPageGroupLevel1__.WebKit2InspectorAttachmentSide");
        let inspector = objc2_foundation::NSDictionary::from_slices(
            &[&*starts, &*side],
            &[
                &*yes as &objc2::runtime::AnyObject,
                &*right as &objc2::runtime::AnyObject,
            ],
        );
        unsafe { defaults.registerDefaults(&inspector) };
    }

    // Rule: setup before app.run runs inside an autorelease pool.
    let delegate = autoreleasepool(|_| {
        let delegate = AppDelegate::new(mtm);
        app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        crate::menu::install(mtm, &app);
        crate::menu_words::install();
        crate::updater::start(mtm);
        crate::native_ui::install(mtm);
        crate::pointer::install();
        crate::popup::install(mtm);
        crate::clipboard::install();
        crate::unseen::install(mtm);
        crate::full_screen::install();
        full_screen_comes_back(mtm);
        delegate
    });
    app.run();
    drop(delegate);
    ExitCode::SUCCESS
}

/// The scroll bar style AppKit reads for this process (`WhenScrolling`, `Always`, `Automatic`): the argument
/// domain wins over the system's setting and is never written to disk.
#[cfg(feature = "test-hooks")]
fn set_scroll_bars(style: &str) {
    use objc2_foundation::{NSArgumentDomain, NSMutableDictionary, NSString, NSUserDefaults};
    let defaults = NSUserDefaults::standardUserDefaults();
    unsafe {
        let domain = NSMutableDictionary::<NSString, objc2::runtime::AnyObject>::new();
        let current = defaults.volatileDomainForName(NSArgumentDomain);
        domain.addEntriesFromDictionary(&current);
        domain.setObject_forKey(
            &*NSString::from_str(style),
            objc2::runtime::ProtocolObject::from_ref(&*NSString::from_str("AppleShowScrollBars")),
        );
        defaults.setVolatileDomain_forName(&domain, NSArgumentDomain);
    }
}

/// Tests and benchmarks: pages are asked for in `lang` (an `Accept-Language` like every other tool's), not the
/// system's languages. Set in the volatile argument domain, before WebKit starts: nothing is written to the
/// user's defaults.
#[cfg(feature = "test-hooks")]
fn prefer_language(lang: &str) {
    use objc2_foundation::{
        NSArgumentDomain, NSArray, NSMutableDictionary, NSString, NSUserDefaults,
    };
    let defaults = NSUserDefaults::standardUserDefaults();
    unsafe {
        let domain = NSMutableDictionary::<NSString, objc2::runtime::AnyObject>::new();
        let current = defaults.volatileDomainForName(NSArgumentDomain);
        domain.addEntriesFromDictionary(&current);
        let langs = NSArray::from_retained_slice(&[NSString::from_str(lang)]);
        domain.setObject_forKey(
            &*langs,
            objc2::runtime::ProtocolObject::from_ref(&*NSString::from_str("AppleLanguages")),
        );
        defaults.setVolatileDomain_forName(&domain, NSArgumentDomain);
    }
}

thread_local! {
    /// WebKit's full-screen window, when it had the keyboard as the app stopped being the active one (its window
    /// number; 0: none).
    static FULL_SCREEN_AT_LEAVE: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// Whether `w` is WebKit's full-screen window (KVO may have subclassed it), not one of AppKit's own full-screen
/// windows (the browser window in the system's full screen has some).
pub fn is_webkit_full_screen(w: &objc2_app_kit::NSWindow) -> bool {
    w.class()
        .name()
        .to_string_lossy()
        .ends_with("WebCoreFullScreenWindow")
}

/// Coming back to the app (its Dock icon, the app switcher), the page the user left in full screen is where they are
/// taken, as in Safari. WebKit's full-screen window can be key but never main (its own choice), so the window the
/// system brings back on activation is the browser window behind it, which only shows WebKit's "click to exit full
/// screen" there. So when the app turns active again, a full-screen window that had the keyboard as the user left
/// is made key and brought forward (taking them to its Space). Only that one: a page they had left for another of
/// the app's windows, or one that went full screen while they were away (an agent's), stays where it is; and not
/// when they clicked one of the app's windows to come back, which is theirs to pick. Not in a run nobody watches
/// (`unseen`).
fn full_screen_comes_back(mtm: MainThreadMarker) {
    if crate::unseen::on() {
        return;
    }
    let leaving = block2::RcBlock::new(
        move |_: std::ptr::NonNull<objc2_foundation::NSNotification>| {
            let app = NSApplication::sharedApplication(mtm);
            let full = app
                .keyWindow()
                .filter(|w| is_webkit_full_screen(w))
                .map_or(0, |w| w.windowNumber());
            FULL_SCREEN_AT_LEAVE.with(|f| f.set(full));
        },
    );
    let left = unsafe {
        objc2_foundation::NSNotificationCenter::defaultCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(&NSString::from_str(
                    "NSApplicationWillResignActiveNotification",
                )),
                None,
                None,
                &leaving,
            )
    };
    std::mem::forget(left);
    let block = block2::RcBlock::new(
        move |_: std::ptr::NonNull<objc2_foundation::NSNotification>| {
            // What brought the app forward is the event being handled now; the windows are looked at on the next turn.
            let app = NSApplication::sharedApplication(mtm);
            let clicked = app.currentEvent().is_some_and(|e| {
                matches!(
                    e.r#type(),
                    objc2_app_kit::NSEventType::LeftMouseDown
                        | objc2_app_kit::NSEventType::RightMouseDown
                ) && e.windowNumber() > 0
            });
            let left = FULL_SCREEN_AT_LEAVE.with(|f| f.replace(0));
            if clicked || left == 0 {
                return;
            }
            crate::window::defer(move || {
                let app = NSApplication::sharedApplication(mtm);
                if let Some(full) = app.windowWithWindowNumber(left)
                    && is_webkit_full_screen(&full)
                    && full.isVisible()
                    && !full.isKeyWindow()
                {
                    full.makeKeyAndOrderFront(None);
                }
            });
        },
    );
    let observer = unsafe {
        objc2_foundation::NSNotificationCenter::defaultCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(&NSString::from_str(
                    "NSApplicationDidBecomeActiveNotification",
                )),
                None,
                None,
                &block,
            )
    };
    // Watched for the rest of the run.
    std::mem::forget(observer);
}
