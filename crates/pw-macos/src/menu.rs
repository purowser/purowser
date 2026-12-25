//! Main menu. The Edit menu is required: without it ⌘C/⌘V/⌘Z don't work in web page text fields.
//! Actions target nil: the responder chain (first responder → window → window delegate → app delegate) finds the
//! receiver. Titles come from the language pack (`pw_i18n`).

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{NSApplication, NSEventModifierFlags, NSMenu, NSMenuItem, NSView};
use objc2_foundation::{NSPoint, NSString};
use pw_i18n as l;

const CMD: NSEventModifierFlags = NSEventModifierFlags::Command;

/// A menu entry: title, action, key equivalent, modifiers. `None` is a separator.
type Entry = Option<(&'static str, Sel, &'static str, NSEventModifierFlags)>;

fn submenu(mtm: MainThreadMarker, title: &str, entries: &[Entry]) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
    for entry in entries {
        match entry {
            None => menu.addItem(&NSMenuItem::separatorItem(mtm)),
            Some((title, action, key, modifiers)) => {
                let mi = unsafe {
                    NSMenuItem::initWithTitle_action_keyEquivalent(
                        NSMenuItem::alloc(mtm),
                        &NSString::from_str(title),
                        Some(*action),
                        &NSString::from_str(key),
                    )
                };
                mi.setKeyEquivalentModifierMask(*modifiers);
                menu.addItem(&mi);
            }
        }
    }
    menu
}

/// Zoom In's keys. The menu shows ⌘+; ⌘= does it too (the same key on a US keyboard, without Shift). On a
/// layout where "+" and "=" both need Shift (Turkish Q: "+" is ⇧4, and ⌘⇧4 is the system's screenshot) neither can
/// work: there the unshifted key beside "-" stands in (`keyboard::zoom_in_stand_in`), and the menu shows that one.
/// As the layout was at launch.
/// The toolbar's menu: the commands people look for at the toolbar's end, as copies of the menu bar's own items
/// (their actions, keys and states), in groups. An item the menu bar doesn't have is left out.
pub fn toolbar_menu(mtm: MainThreadMarker) -> Retained<NSMenu> {
    use pw_i18n as l;
    fn find(menu: &NSMenu, title: &str) -> Option<Retained<NSMenuItem>> {
        if let Some(item) = menu.itemWithTitle(&NSString::from_str(title)) {
            return Some(item);
        }
        menu.itemArray()
            .iter()
            .filter_map(|i| i.submenu())
            .find_map(|sub| find(&sub, title))
    }
    let out = NSMenu::new(mtm);
    let Some(main) = NSApplication::sharedApplication(mtm).mainMenu() else {
        return out;
    };
    let groups: [&[&str]; 5] = [
        &[
            l::MENU_FILE_NEW_TAB(),
            l::MENU_FILE_NEW_WINDOW(),
            l::MENU_FILE_NEW_PRIVATE_WINDOW(),
        ],
        &[
            l::MENU_HISTORY_SHOW_ALL(),
            l::MENU_BOOKMARKS_EDIT_ALL(),
            l::MENU_APP_PASSWORDS(),
            l::MENU_APP_WORKFLOWS(),
            l::MENU_APP_JOURNAL(),
        ],
        &[
            l::MENU_VIEW_ZOOM_IN(),
            l::MENU_VIEW_ZOOM_OUT(),
            l::MENU_VIEW_ACTUAL_SIZE(),
        ],
        &[
            l::MENU_EDIT_FIND_FIND(),
            l::MENU_FILE_PRINT(),
            l::MENU_FILE_SAVE_PAGE(),
        ],
        &[l::MENU_APP_SETTINGS()],
    ];
    for group in groups {
        let items: Vec<Retained<NSMenuItem>> = group
            .iter()
            .filter_map(|title| find(&main, title))
            .map(|item| objc2_foundation::NSCopying::copy(&*item))
            .collect();
        if items.is_empty() {
            continue;
        }
        if out.numberOfItems() > 0 {
            out.addItem(&NSMenuItem::separatorItem(mtm));
        }
        for item in items {
            out.addItem(&item);
        }
    }
    out
}

/// Opens `menu` under `button`, its right edge under the button's: it opens inward, over the window, not past its edge.
/// The menu's loop runs inside this call, and the app goes on in it, so nobody calls this with a window held: that one
/// couldn't take what is chosen, nor what pages and agents ask of it while the menu is open.
pub fn open_under(menu: &NSMenu, button: &NSView) {
    #[cfg(feature = "test-hooks")]
    if crate::hooks::plays_menu(menu) {
        return;
    }
    let b = button.bounds();
    let at = NSPoint::new(b.size.width - menu.size().width, b.size.height + 4.0);
    menu.popUpMenuPositioningItem_atLocation_inView(None, at, Some(button));
}

fn zoom_in_keys(mtm: MainThreadMarker, view: &NSMenu) {
    let items = view.itemArray();
    let Some((index, item)) = items
        .iter()
        .enumerate()
        .find(|(_, i)| i.action() == Some(sel!(zoomInPage:)))
    else {
        return;
    };
    let shown = crate::keyboard::zoom_in_stand_in().map_or("+".to_string(), |c| c.to_string());
    item.setKeyEquivalent(&NSString::from_str(&shown));
    // The other keys do it too, without a line of their own.
    for key in ["+", "="].into_iter().filter(|k| *k != shown) {
        let also = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &item.title(),
                Some(sel!(zoomInPage:)),
                &NSString::from_str(key),
            )
        };
        also.setKeyEquivalentModifierMask(CMD);
        also.setHidden(true);
        also.setAllowsKeyEquivalentWhenHidden(true);
        view.insertItem_atIndex(&also, index as isize + 1);
    }
}

pub fn install(mtm: MainThreadMarker, app: &NSApplication) {
    let opt_cmd = CMD | NSEventModifierFlags::Option;
    let ctrl_cmd = CMD | NSEventModifierFlags::Control;
    let ctrl = NSEventModifierFlags::Control;
    let ctrl_shift = NSEventModifierFlags::Control | NSEventModifierFlags::Shift;

    #[rustfmt::skip]
    let app_menu = submenu(mtm, l::APP_NAME(), &[
        Some((l::MENU_APP_ABOUT(), sel!(showAbout:), "", CMD)),
        Some((l::MENU_APP_USAGE(), sel!(showUsage:), "", CMD)),
        None,
        Some((l::MENU_APP_SETTINGS(), sel!(showSettings:), ",", CMD)),
        Some((l::MENU_APP_PASSWORDS(), sel!(showPasswords:), "", CMD)),
        Some((l::MENU_APP_WORKFLOWS(), sel!(showWorkflows:), "", CMD)),
        Some((l::MENU_APP_JOURNAL(), sel!(showJournal:), "", CMD)),
        None,
        Some((l::MENU_APP_AGENT_CONTROL(), sel!(toggleAgentControl:), "", CMD)),
        Some((l::MENU_APP_AGENT_CLIPBOARD(), sel!(toggleAgentClipboard:), "", CMD)),
        Some((l::MENU_APP_DECRYPT_TRAFFIC(), sel!(toggleNetworkDecryption:), "", CMD)),
        Some((l::MENU_APP_MEMORY_SAVER(), sel!(toggleMemorySaver:), "", CMD)),
        Some((l::MENU_APP_SEARCH_SUGGESTIONS(), sel!(toggleSearchSuggestions:), "", CMD)),
        None,
        Some((l::MENU_APP_HIDE(), sel!(hide:), "h", CMD)),
        Some((l::MENU_APP_HIDE_OTHERS(), sel!(hideOtherApplications:), "h", opt_cmd)),
        Some((l::MENU_APP_SHOW_ALL(), sel!(unhideAllApplications:), "", CMD)),
        None,
        Some((l::MENU_APP_QUIT(), sel!(terminate:), "q", CMD)),
    ]);
    #[rustfmt::skip]
    let file_menu = submenu(mtm, l::MENU_FILE(), &[
        Some((l::MENU_FILE_NEW_TAB(), sel!(newTab:), "t", CMD)),
        Some((l::MENU_FILE_NEW_WINDOW(), sel!(newWindow:), "n", CMD)),
        Some((l::MENU_FILE_NEW_PRIVATE_WINDOW(), sel!(newPrivateWindow:), "N", CMD)),
        Some((l::MENU_FILE_OPEN_FILE(), sel!(openFile:), "o", CMD)),
        Some((l::MENU_FILE_OPEN_LOCATION(), sel!(openLocation:), "l", CMD)),
        Some((l::MENU_FILE_IMPORT(), sel!(importFromBrowser:), "", CMD)),
        None,
        Some((l::MENU_FILE_CLOSE_TAB(), sel!(closeTab:), "w", CMD)),
        Some((l::MENU_FILE_CLOSE_WINDOW(), sel!(performClose:), "W", CMD)),
        Some((l::MENU_FILE_REOPEN_CLOSED_TAB(), sel!(reopenClosedTab:), "T", CMD)),
        None,
        Some((l::MENU_FILE_SAVE_PAGE(), sel!(savePage:), "s", CMD)),
        Some((l::MENU_FILE_EXPORT_PDF(), sel!(exportPDF:), "", CMD)),
        Some((l::MENU_FILE_PRINT(), sel!(printPage:), "p", CMD)),
        None,
        Some((l::MENU_FILE_RECORD_ACTIONS(), sel!(toggleRecording:), "", CMD)),
        Some((l::MENU_FILE_EXPORT_RECORDING(), sel!(exportRecording:), "", CMD)),
    ]);
    #[rustfmt::skip]
    let edit_menu = submenu(mtm, l::MENU_EDIT(), &[
        Some((l::MENU_EDIT_UNDO(), sel!(undo:), "z", CMD)),
        Some((l::MENU_EDIT_REDO(), sel!(redo:), "Z", CMD)),
        None,
        Some((l::MENU_EDIT_CUT(), sel!(cut:), "x", CMD)),
        Some((l::MENU_EDIT_COPY(), sel!(copy:), "c", CMD)),
        Some((l::MENU_EDIT_PASTE(), sel!(paste:), "v", CMD)),
        Some((l::MENU_EDIT_PASTE_MATCH_STYLE(), sel!(pasteAsPlainText:), "V", opt_cmd)),
        Some((l::MENU_EDIT_SELECT_ALL(), sel!(selectAll:), "a", CMD)),
    ]);
    #[rustfmt::skip]
    let view_menu = submenu(mtm, l::MENU_VIEW(), &[
        Some((l::MENU_VIEW_RELOAD(), sel!(reload:), "r", CMD)),
        Some((l::MENU_VIEW_STOP(), sel!(stopLoading:), ".", CMD)),
        None,
        Some((l::MENU_VIEW_ZOOM_IN(), sel!(zoomInPage:), "+", CMD)),
        Some((l::MENU_VIEW_ZOOM_OUT(), sel!(zoomOutPage:), "-", CMD)),
        Some((l::MENU_VIEW_ACTUAL_SIZE(), sel!(resetPageZoom:), "0", CMD)),
        None,
        Some((l::MENU_VIEW_FULL_SCREEN(), sel!(toggleFullScreen:), "f", ctrl_cmd)),
        None,
        Some((l::MENU_VIEW_TABS_TOP(), sel!(setTabLayout:), "", CMD)),
        Some((l::MENU_VIEW_TABS_LEFT(), sel!(setTabLayout:), "", CMD)),
        Some((l::MENU_VIEW_TABS_RIGHT(), sel!(setTabLayout:), "", CMD)),
        Some((l::MENU_VIEW_TABS_COLLAPSE(), sel!(toggleTabColumnCollapsed:), "", CMD)),
        None,
        Some((l::MENU_VIEW_NETWORK(), sel!(showNetworkPanel:), "n", opt_cmd)),
        Some((l::MENU_VIEW_SOURCE(), sel!(viewSource:), "u", opt_cmd)),
    ]);
    zoom_in_keys(mtm, &view_menu);
    #[rustfmt::skip]
    let history_menu = submenu(mtm, l::MENU_HISTORY(), &[
        Some((l::MENU_HISTORY_BACK(), sel!(goBack:), "[", CMD)),
        Some((l::MENU_HISTORY_FORWARD(), sel!(goForward:), "]", CMD)),
        None,
        Some((l::MENU_HISTORY_SHOW_ALL(), sel!(showAllHistory:), "y", CMD)),
        Some((l::MENU_HISTORY_CLEAR_DATA(), sel!(clearBrowsingData:), "\u{8}", CMD | NSEventModifierFlags::Shift)),
        None,
        Some((l::MENU_FILE_REOPEN_CLOSED_TAB(), sel!(reopenClosedTab:), "", CMD)),
    ]);
    #[rustfmt::skip]
    let bookmarks_menu = submenu(mtm, l::MENU_BOOKMARKS(), &[
        Some((l::MENU_BOOKMARKS_TOGGLE(), sel!(toggleBookmark:), "d", CMD)),
        Some((l::MENU_BOOKMARKS_SHOW_BAR(), sel!(toggleBookmarksBar:), "B", CMD)),
        Some((l::MENU_BOOKMARKS_EDIT_ALL(), sel!(showBookmarks:), "b", opt_cmd)),
    ]);
    let window_menu = submenu(
        mtm,
        l::MENU_WINDOW(),
        &[
            Some((
                l::MENU_WINDOW_MINIMIZE(),
                sel!(performMiniaturize:),
                "m",
                CMD,
            )),
            Some((l::MENU_WINDOW_ZOOM(), sel!(performZoom:), "", CMD)),
            None,
            Some((l::MENU_WINDOW_NEXT_TAB(), sel!(selectNextTab:), "}", CMD)),
            Some((
                l::MENU_WINDOW_PREVIOUS_TAB(),
                sel!(selectPreviousTab:),
                "{",
                CMD,
            )),
            Some((l::MENU_WINDOW_NEXT_TAB(), sel!(selectNextTab:), "\t", ctrl)),
            Some((
                l::MENU_WINDOW_PREVIOUS_TAB(),
                sel!(selectPreviousTab:),
                "\t",
                ctrl_shift,
            )),
            None,
            Some((
                l::MENU_WINDOW_BRING_ALL_TO_FRONT(),
                sel!(arrangeInFront:),
                "",
                CMD,
            )),
        ],
    );
    let help_menu = submenu(mtm, l::MENU_HELP(), &[]);

    // Spelling marked while typing: WKWebView handles the action and WebKit keeps the choice. What changes the typed
    // text (correction, replacements, smart quotes and dashes) is Settings → Typing's, one switch for all.
    #[rustfmt::skip]
    let spelling = submenu(mtm, l::MENU_EDIT_SPELLING(), &[
        Some((l::MENU_EDIT_SPELLING_CHECK_WHILE_TYPING(), sel!(toggleContinuousSpellChecking:), "", CMD)),
    ]);
    // View → Developer: a page as agents are given it, and inspecting the user's pages, off until allowed.
    #[rustfmt::skip]
    let developer = submenu(mtm, l::MENU_VIEW_DEVELOPER(), &[
        Some((l::MENU_VIEW_DEVELOPER_AGENT_INSPECTOR(), sel!(toggleAgentInspector:), "a", opt_cmd)),
        None,
        Some((l::MENU_VIEW_DEVELOPER_ALLOW(), sel!(toggleWebInspector:), "", CMD)),
        Some((l::MENU_VIEW_DEVELOPER_SHOW(), sel!(showWebInspector:), "i", opt_cmd)),
    ]);
    {
        let mi = NSMenuItem::new(mtm);
        mi.setTitle(&NSString::from_str(l::MENU_VIEW_DEVELOPER()));
        mi.setSubmenu(Some(&developer));
        view_menu.addItem(&mi);
        if let Some(item) =
            developer.itemWithTitle(&NSString::from_str(l::MENU_VIEW_DEVELOPER_ALLOW()))
        {
            crate::app::set_web_inspector_item(item);
        }
    }
    // Find in page: the window controller handles these; WKWebView's own find actions aren't used.
    #[rustfmt::skip]
    let find = submenu(mtm, l::MENU_EDIT_FIND(), &[
        Some((l::MENU_EDIT_FIND_FIND(), sel!(findInPage:), "f", CMD)),
        Some((l::MENU_EDIT_FIND_NEXT(), sel!(findNextInPage:), "g", CMD)),
        Some((l::MENU_EDIT_FIND_PREVIOUS(), sel!(findPreviousInPage:), "G", CMD)),
        Some((l::MENU_EDIT_FIND_SELECTION(), sel!(useSelectionForFindInPage:), "e", CMD)),
    ]);
    edit_menu.addItem(&NSMenuItem::separatorItem(mtm));
    for (title, sub) in [
        (l::MENU_EDIT_FIND(), &find),
        (l::MENU_EDIT_SPELLING(), &spelling),
    ] {
        let mi = NSMenuItem::new(mtm);
        mi.setTitle(&NSString::from_str(title));
        mi.setSubmenu(Some(sub));
        edit_menu.addItem(&mi);
    }

    if let Some(item) = app_menu.itemWithTitle(&NSString::from_str(l::MENU_APP_AGENT_CONTROL())) {
        crate::control::set_menu_item(item);
    }
    if let Some(item) = app_menu.itemWithTitle(&NSString::from_str(l::MENU_APP_AGENT_CLIPBOARD())) {
        crate::clipboard::set_menu_item(item);
    }
    if let Some(item) = app_menu.itemWithTitle(&NSString::from_str(l::MENU_APP_MEMORY_SAVER())) {
        crate::memory::set_menu_item(item);
    }
    if let Some(item) =
        app_menu.itemWithTitle(&NSString::from_str(l::MENU_APP_SEARCH_SUGGESTIONS()))
    {
        crate::search_suggest::set_menu_item(item);
    }
    {
        use pw_core::settings::TabLayout;
        let mut items = Vec::new();
        for (tag, layout, title) in [
            (0, TabLayout::Top, l::MENU_VIEW_TABS_TOP()),
            (1, TabLayout::Left, l::MENU_VIEW_TABS_LEFT()),
            (2, TabLayout::Right, l::MENU_VIEW_TABS_RIGHT()),
        ] {
            if let Some(item) = view_menu.itemWithTitle(&NSString::from_str(title)) {
                item.setTag(tag);
                items.push((layout, item));
            }
        }
        if let Some(collapse) =
            view_menu.itemWithTitle(&NSString::from_str(l::MENU_VIEW_TABS_COLLAPSE()))
        {
            crate::app::set_tab_layout_items(items, collapse);
        }
    }
    if let Some(item) = app_menu.itemWithTitle(&NSString::from_str(l::MENU_APP_DECRYPT_TRAFFIC())) {
        crate::net::set_menu_item(item);
    }

    let main = NSMenu::new(mtm);
    for (title, sub) in [
        (l::APP_NAME(), &app_menu),
        (l::MENU_FILE(), &file_menu),
        (l::MENU_EDIT(), &edit_menu),
        (l::MENU_VIEW(), &view_menu),
        (l::MENU_HISTORY(), &history_menu),
        (l::MENU_BOOKMARKS(), &bookmarks_menu),
        (l::MENU_WINDOW(), &window_menu),
        (l::MENU_HELP(), &help_menu),
    ] {
        let mi = NSMenuItem::new(mtm);
        mi.setTitle(&NSString::from_str(title));
        mi.setSubmenu(Some(sub));
        main.addItem(&mi);
    }
    app.setMainMenu(Some(&main));
    app.setWindowsMenu(Some(&window_menu));
    app.setHelpMenu(Some(&help_menu));
}
