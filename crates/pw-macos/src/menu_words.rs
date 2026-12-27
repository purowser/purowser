//! The items the system puts into menus, in the chosen language. The bundle declares English alone (declaring more
//! also steers what pages are told of the user's languages), so WebKit and AppKit write theirs in English; their
//! titles are said again from the language packs. What an item does, its picture and its key stay the system's own.
//!
//! An item is the system's by its identifier or its action, never by its words: a bookmark's folder, a window or a
//! page may have any of these names. A spelling guess is left as it is: its title is what goes into the text.

use std::cell::RefCell;
use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::{MainThreadOnly, Message};
use objc2_app_kit::{
    NSApplication, NSMenu, NSMenuDidAddItemNotification, NSMenuDidBeginTrackingNotification,
    NSMenuDidChangeItemNotification, NSMenuItem, NSUserInterfaceItemIdentification,
};
use objc2_foundation::{
    NSNotification, NSNotificationCenter, NSNotificationName, NSNumber, NSObjectProtocol, NSString,
};
use pw_i18n as l;

/// WebKit's tag of a spelling guess.
const GUESS: isize = 15;

/// AppKit's own actions whose items these words are of.
const APPKIT: &[&str] = &[
    "_handleInsertFromContactsCommand:",
    "_handleInsertFromCreditCardsCommand:",
    "_handleInsertFromPasswordsCommand:",
    "_moveToDisplay:",
    "_moveToScreen:",
    "_openLinkFromMenu:",
    "_performStandardShareMenuItem:",
    "_removeWindowFromStageManagerSet:",
    "alternateArrangeInFront:",
    "arrangeInFront:",
    "capitalizeWord:",
    "checkSpelling:",
    "closeAll:",
    // (Every item of a PDF's menu.)
    "contextMenuAction:",
    "copy:",
    "cut:",
    "ignoreSpelling:",
    "learnSpelling:",
    "lowercaseWord:",
    "miniaturizeAll:",
    "orderFrontCharacterPalette:",
    "orderFrontSubstitutionsPanel:",
    "paste:",
    "pasteAsPlainText:",
    "replaceDashesInSelection:",
    "replaceQuotesInSelection:",
    "replaceTextInSelection:",
    "showGuessPanel:",
    "showWritingTools:",
    "startDictation:",
    "startSpeaking:",
    "stopDictation:",
    "stopSpeaking:",
    "terminate:",
    "toggleFullScreen:",
    "redo:",
    "undo:",
    "uppercaseWord:",
    "performZoom:",
    "zoomAll:",
];

/// The system's words for an item, in the chosen language.
fn words(title: &str) -> Option<&'static str> {
    Some(match title {
        "Undo" => l::MENU_EDIT_UNDO(),
        "Redo" => l::MENU_EDIT_REDO(),
        "Search with Google" => l::PAGE_MENU_SEARCH_GOOGLE(),
        "Zoom In" => l::MENU_VIEW_ZOOM_IN(),
        "Zoom Out" => l::MENU_VIEW_ZOOM_OUT(),
        "Actual Size" => l::MENU_VIEW_ACTUAL_SIZE(),
        "Zoom" => l::MENU_WINDOW_ZOOM(),
        "Cut" => l::MENU_EDIT_CUT(),
        "Copy" => l::MENU_EDIT_COPY(),
        "Paste" => l::MENU_EDIT_PASTE(),
        "Paste and Match Style" => l::MENU_EDIT_PASTE_MATCH_STYLE(),
        "Spelling and Grammar" => l::MENU_EDIT_SPELLING(),
        "Check Spelling While Typing" => l::MENU_EDIT_SPELLING_CHECK_WHILE_TYPING(),
        "Open Link" => l::SYSTEM_MENU_OPEN_LINK(),
        "Open With" => l::SYSTEM_MENU_OPEN_WITH(),
        "Download Linked File" => l::SYSTEM_MENU_DOWNLOAD_LINK(),
        "Copy Link" => l::SYSTEM_MENU_COPY_LINK(),
        "Copy Link with Highlight" => l::SYSTEM_MENU_COPY_LINK_HIGHLIGHT(),
        "Share…" => l::SYSTEM_MENU_SHARE(),
        "Open Image in New Window" => l::SYSTEM_MENU_OPEN_IMAGE(),
        "Download Image" => l::SYSTEM_MENU_DOWNLOAD_IMAGE(),
        "Copy Image" => l::SYSTEM_MENU_COPY_IMAGE(),
        "Copy Subject" => l::SYSTEM_MENU_COPY_SUBJECT(),
        "Show Text" => l::SYSTEM_MENU_SHOW_TEXT(),
        "Look Up" => l::SYSTEM_MENU_LOOK_UP(),
        "Open Frame in New Window" => l::SYSTEM_MENU_OPEN_FRAME(),
        "Back" => l::SYSTEM_MENU_BACK(),
        "Forward" => l::SYSTEM_MENU_FORWARD(),
        "Stop" => l::SYSTEM_MENU_STOP(),
        "Reload" => l::SYSTEM_MENU_RELOAD(),
        "Inspect Element" => l::SYSTEM_MENU_INSPECT(),
        "Play" => l::SYSTEM_MENU_PLAY(),
        "Pause" => l::SYSTEM_MENU_PAUSE(),
        "Mute" => l::SYSTEM_MENU_MUTE(),
        "Unmute" => l::SYSTEM_MENU_UNMUTE(),
        "Loop" => l::SYSTEM_MENU_LOOP(),
        "Show Controls" => l::SYSTEM_MENU_SHOW_CONTROLS(),
        "Hide Controls" => l::SYSTEM_MENU_HIDE_CONTROLS(),
        "Enter Full Screen" => l::SYSTEM_MENU_ENTER_FULL_SCREEN(),
        "Exit Full Screen" => l::SYSTEM_MENU_EXIT_FULL_SCREEN(),
        "Enter Picture in Picture" => l::SYSTEM_MENU_ENTER_PICTURE(),
        "Exit Picture in Picture" => l::SYSTEM_MENU_EXIT_PICTURE(),
        "Enter Viewer" => l::SYSTEM_MENU_ENTER_VIEWER(),
        "Exit Viewer" => l::SYSTEM_MENU_EXIT_VIEWER(),
        "Copy Video Address" => l::SYSTEM_MENU_COPY_VIDEO(),
        "Open Video in New Window" => l::SYSTEM_MENU_OPEN_VIDEO(),
        "Download Video" => l::SYSTEM_MENU_DOWNLOAD_VIDEO(),
        "Copy Audio Address" => l::SYSTEM_MENU_COPY_AUDIO(),
        "Open Audio in New Window" => l::SYSTEM_MENU_OPEN_AUDIO(),
        "Download Audio" => l::SYSTEM_MENU_DOWNLOAD_AUDIO(),
        "Show Media Stats" => l::SYSTEM_MENU_SHOW_MEDIA_STATS(),
        "Hide Media Stats" => l::SYSTEM_MENU_HIDE_MEDIA_STATS(),
        "Play Animation" => l::SYSTEM_MENU_PLAY_ANIMATION(),
        "Pause Animation" => l::SYSTEM_MENU_PAUSE_ANIMATION(),
        "Play All Animations" => l::SYSTEM_MENU_PLAY_ANIMATIONS(),
        "Pause All Animations" => l::SYSTEM_MENU_PAUSE_ANIMATIONS(),
        "No Guesses Found" => l::SYSTEM_MENU_NO_GUESSES(),
        "Ignore Spelling" => l::SYSTEM_MENU_IGNORE_SPELLING(),
        "Learn Spelling" => l::SYSTEM_MENU_LEARN_SPELLING(),
        "Ignore Grammar" => l::SYSTEM_MENU_IGNORE_GRAMMAR(),
        "Show Spelling and Grammar" => l::SYSTEM_MENU_SHOW_SPELLING(),
        "Hide Spelling and Grammar" => l::SYSTEM_MENU_HIDE_SPELLING(),
        "Check Document Now" => l::SYSTEM_MENU_CHECK_DOCUMENT(),
        "Check Grammar With Spelling" => l::SYSTEM_MENU_CHECK_GRAMMAR(),
        "Correct Spelling Automatically" => l::SYSTEM_MENU_CORRECT_SPELLING(),
        "Substitutions" => l::SYSTEM_MENU_SUBSTITUTIONS(),
        "Show Substitutions" => l::SYSTEM_MENU_SHOW_SUBSTITUTIONS(),
        "Hide Substitutions" => l::SYSTEM_MENU_HIDE_SUBSTITUTIONS(),
        "Replace Quotes" => l::SYSTEM_MENU_REPLACE_QUOTES(),
        "Replace Dashes" => l::SYSTEM_MENU_REPLACE_DASHES(),
        "Replace Text" => l::SYSTEM_MENU_REPLACE_TEXT(),
        "Smart Copy/Paste" => l::SYSTEM_MENU_SMART_COPY(),
        "Smart Quotes" => l::SYSTEM_MENU_SMART_QUOTES(),
        "Smart Dashes" => l::SYSTEM_MENU_SMART_DASHES(),
        "Smart Links" => l::SYSTEM_MENU_SMART_LINKS(),
        "Data Detectors" => l::SYSTEM_MENU_DATA_DETECTORS(),
        "Text Replacement" => l::SYSTEM_MENU_TEXT_REPLACEMENT(),
        "Transformations" => l::SYSTEM_MENU_TRANSFORMATIONS(),
        "Make Upper Case" => l::SYSTEM_MENU_UPPER_CASE(),
        "Make Lower Case" => l::SYSTEM_MENU_LOWER_CASE(),
        "Capitalize" => l::SYSTEM_MENU_CAPITALIZE(),
        "Font" => l::SYSTEM_MENU_FONT(),
        "Show Fonts" => l::SYSTEM_MENU_SHOW_FONTS(),
        "Bold" => l::SYSTEM_MENU_BOLD(),
        "Italic" => l::SYSTEM_MENU_ITALIC(),
        "Underline" => l::SYSTEM_MENU_UNDERLINE(),
        "Outline" => l::SYSTEM_MENU_OUTLINE(),
        "Styles…" => l::SYSTEM_MENU_STYLES(),
        "Show Colors" => l::SYSTEM_MENU_SHOW_COLORS(),
        "Speech" => l::SYSTEM_MENU_SPEECH(),
        "Start Speaking" => l::SYSTEM_MENU_START_SPEAKING(),
        "Stop Speaking" => l::SYSTEM_MENU_STOP_SPEAKING(),
        "Paragraph Direction" => l::SYSTEM_MENU_PARAGRAPH_DIRECTION(),
        "Selection Direction" => l::SYSTEM_MENU_SELECTION_DIRECTION(),
        "Default" => l::SYSTEM_MENU_DIRECTION_DEFAULT(),
        "Left to Right" => l::SYSTEM_MENU_LEFT_TO_RIGHT(),
        "Right to Left" => l::SYSTEM_MENU_RIGHT_TO_LEFT(),
        "Writing Tools" => l::SYSTEM_MENU_WRITING_TOOLS(),
        "Show Writing Tools" => l::SYSTEM_MENU_SHOW_WRITING_TOOLS(),
        "Proofread" => l::SYSTEM_MENU_PROOFREAD(),
        "Rewrite" => l::SYSTEM_MENU_REWRITE(),
        "Compose…" => l::SYSTEM_MENU_COMPOSE(),
        "Summarize" => l::SYSTEM_MENU_SUMMARIZE(),
        "AutoFill" => l::SYSTEM_MENU_AUTOFILL(),
        "Contact…" => l::SYSTEM_MENU_AUTOFILL_CONTACT(),
        "Passwords…" => l::SYSTEM_MENU_AUTOFILL_PASSWORDS(),
        "Credit Card…" => l::SYSTEM_MENU_AUTOFILL_CARD(),
        "Start Dictation…" => l::SYSTEM_MENU_START_DICTATION(),
        "Stop Dictation" => l::SYSTEM_MENU_STOP_DICTATION(),
        "Emoji & Symbols" => l::SYSTEM_MENU_EMOJI(),
        "Close All" => l::SYSTEM_MENU_CLOSE_ALL(),
        "Minimize All" => l::SYSTEM_MENU_MINIMIZE_ALL(),
        "Zoom All" => l::SYSTEM_MENU_ZOOM_ALL(),
        "Arrange in Front" => l::SYSTEM_MENU_ARRANGE_IN_FRONT(),
        "Fill" => l::SYSTEM_MENU_FILL(),
        "Center" => l::SYSTEM_MENU_CENTER(),
        "Move & Resize" => l::SYSTEM_MENU_MOVE_RESIZE(),
        "Full Screen Tile" => l::SYSTEM_MENU_FULL_SCREEN_TILE(),
        "Halves" => l::SYSTEM_MENU_HALVES(),
        "Quarters" => l::SYSTEM_MENU_QUARTERS(),
        "Arrange" => l::SYSTEM_MENU_ARRANGE(),
        "Left" => l::SYSTEM_MENU_LEFT(),
        "Right" => l::SYSTEM_MENU_RIGHT(),
        "Top" => l::SYSTEM_MENU_TOP(),
        "Bottom" => l::SYSTEM_MENU_BOTTOM(),
        "Top Left" => l::SYSTEM_MENU_TOP_LEFT(),
        "Top Right" => l::SYSTEM_MENU_TOP_RIGHT(),
        "Bottom Left" => l::SYSTEM_MENU_BOTTOM_LEFT(),
        "Bottom Right" => l::SYSTEM_MENU_BOTTOM_RIGHT(),
        "Left & Right" => l::SYSTEM_MENU_LEFT_AND_RIGHT(),
        "Right & Left" => l::SYSTEM_MENU_RIGHT_AND_LEFT(),
        "Top & Bottom" => l::SYSTEM_MENU_TOP_AND_BOTTOM(),
        "Bottom & Top" => l::SYSTEM_MENU_BOTTOM_AND_TOP(),
        "Return to Previous Size" => l::SYSTEM_MENU_PREVIOUS_SIZE(),
        "Left of Screen" => l::SYSTEM_MENU_LEFT_OF_SCREEN(),
        "Right of Screen" => l::SYSTEM_MENU_RIGHT_OF_SCREEN(),
        "Left & Quarters" => l::SYSTEM_MENU_LEFT_AND_QUARTERS(),
        "Right & Quarters" => l::SYSTEM_MENU_RIGHT_AND_QUARTERS(),
        "Top & Quarters" => l::SYSTEM_MENU_TOP_AND_QUARTERS(),
        "Bottom & Quarters" => l::SYSTEM_MENU_BOTTOM_AND_QUARTERS(),
        "Quit and Keep Windows" => l::SYSTEM_MENU_QUIT_KEEP(),
        "Quit and Close All Windows" => l::SYSTEM_MENU_QUIT_CLOSE(),
        "Open with Preview" => l::SYSTEM_MENU_OPEN_WITH_PREVIEW(),
        "Automatically Resize" => l::SYSTEM_MENU_RESIZE_AUTOMATICALLY(),
        "Single Page" => l::SYSTEM_MENU_SINGLE_PAGE(),
        "Single Page Continuous" => l::SYSTEM_MENU_SINGLE_PAGE_CONTINUOUS(),
        "Two Pages" => l::SYSTEM_MENU_TWO_PAGES(),
        "Two Pages Continuous" => l::SYSTEM_MENU_TWO_PAGES_CONTINUOUS(),
        "Next Page" => l::SYSTEM_MENU_NEXT_PAGE(),
        "Previous Page" => l::SYSTEM_MENU_PREVIOUS_PAGE(),
        "Remove Window from Set" => l::SYSTEM_MENU_REMOVE_FROM_SET(),
        _ => return None,
    })
}

/// An item's title again, where the system's holds the words it is about.
fn around(title: &str) -> Option<String> {
    for (before, ours) in [
        ("Look Up “", l::SYSTEM_MENU_LOOK_UP_WORDS()),
        ("Translate “", l::SYSTEM_MENU_TRANSLATE_WORDS()),
    ] {
        if let Some(about) = title.strip_prefix(before).and_then(|t| t.strip_suffix('”')) {
            return Some(l::fill(ours, &[("words", about)]));
        }
    }
    // ("Undo Typing": what it is about has the system's own names, in English. It says more than our word for it, where
    // that is the English one.)
    for (english, ours) in [("Undo", l::MENU_EDIT_UNDO()), ("Redo", l::MENU_EDIT_REDO())] {
        if title
            .strip_prefix(english)
            .is_some_and(|t| t.starts_with(' '))
            && ours != english
        {
            return Some(ours.to_string());
        }
    }
    let place = title.strip_prefix("Move to ")?;
    Some(l::fill(l::SYSTEM_MENU_MOVE_TO(), &[("place", place)]))
}

fn action(item: &NSMenuItem) -> String {
    let action = item.action();
    action
        .map(|a| a.name().to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Whether WebKit put the item there.
fn webkits(item: &NSMenuItem, action: &str) -> bool {
    let id = item.identifier();
    item.tag() != GUESS
        && (["forwardContextMenuAction:", "performShare:"].contains(&action)
            || id.is_some_and(|i| i.to_string().starts_with("WKMenuItemIdentifier")))
}

fn systems(item: &NSMenuItem) -> bool {
    let action = action(item);
    webkits(item, &action)
        || APPKIT.contains(&action.as_str())
        || action.starts_with("_zoom")
        || action.starts_with("toggleAutomatic")
        || [
            "toggleContinuousSpellChecking:",
            "toggleGrammarChecking:",
            "toggleSmartInsertDelete:",
        ]
        .contains(&action.as_str())
}

fn holds_systems(menu: &NSMenu) -> bool {
    let items = menu.itemArray();
    items.iter().any(|i| systems(&i) || action(&i) == "invoke")
}

/// Says one item of `menu` in the chosen language, if it is the system's.
fn say(menu: &NSMenu, item: &NSMenuItem) {
    // (AppKit writes this one in the Mac's language, whatever the app's is.)
    if action(item) == "_searchWithGoogleFromMenu:" {
        return name(item, l::PAGE_MENU_SEARCH_GOOGLE());
    }
    let title = item.title().to_string();
    let Some(ours) = words(&title).map(str::to_string).or_else(|| around(&title)) else {
        return;
    };
    let its = match item.submenu() {
        // A submenu is the system's when what is in it is.
        Some(sub) => holds_systems(&sub),
        // (A heading among the window's places does nothing itself, nor does the page before a PDF's first.)
        None if item.action().is_none() => menu
            .itemArray()
            .iter()
            .any(|i| action(&i).starts_with("_zoom") || action(&i) == "contextMenuAction:"),
        None => systems(item),
    };
    if its {
        name(item, &ours);
    }
}

fn name(item: &NSMenuItem, title: &str) {
    if item.title().to_string() != title {
        item.setTitle(&NSString::from_str(title));
    }
}

/// Says the system's items of `menu` and of its submenus in the chosen language. Doing it again changes nothing.
pub fn translate(menu: &NSMenu) {
    for item in menu.itemArray().iter() {
        say(menu, &item);
        if let Some(sub) = item.submenu() {
            translate(&sub);
        }
    }
}

/// An item came into a menu of the menu bar, or changed there: AppKit adds the window's places and names Dictation as
/// the menu opens. (Not in a page's menu: an item may be seen there before it is known for a guess.)
fn in_bar(menu: &NSMenu, index: isize) {
    let mtm = menu.mtm();
    let mut top = menu.retain();
    while let Some(above) = unsafe { top.supermenu() } {
        top = above;
    }
    if NSApplication::sharedApplication(mtm).mainMenu().as_ref() != Some(&top) {
        return;
    }
    if let Some(item) = menu.itemAtIndex(index) {
        say(menu, &item);
        // (A submenu may come whole, made before it was in the bar, to an item that has its words already.)
        if let Some(sub) = item.submenu().filter(|s| holds_systems(s)) {
            translate(&sub);
        }
    }
    // What is in a submenu says whose it is.
    if let Some(above) = unsafe { menu.supermenu() } {
        let at = above.indexOfItemWithSubmenu(Some(menu));
        if let Some(item) = above.itemAtIndex(at) {
            say(&above, &item);
        }
    }
}

type Observer = Retained<objc2::runtime::ProtocolObject<dyn NSObjectProtocol>>;

thread_local! {
    static OBSERVERS: RefCell<Vec<Observer>> = const { RefCell::new(Vec::new()) };
}

/// From now on every menu that opens in the app is in the chosen language: the menu bar, a field's, a page's.
pub fn install() {
    let menu_of = |n: &NSNotification| n.object().and_then(|o| o.downcast::<NSMenu>().ok());
    let opened = block2::RcBlock::new(move |n: NonNull<NSNotification>| {
        if let Some(menu) = menu_of(unsafe { n.as_ref() }) {
            translate(&menu);
        }
    });
    let changed = block2::RcBlock::new(move |n: NonNull<NSNotification>| {
        let n = unsafe { n.as_ref() };
        let index = n
            .userInfo()
            .and_then(|i| i.objectForKey(&NSString::from_str("NSMenuItemIndex")))
            .and_then(|i| i.downcast::<NSNumber>().ok());
        if let (Some(menu), Some(index)) = (menu_of(n), index) {
            in_bar(&menu, index.integerValue());
        }
    });
    let center = NSNotificationCenter::defaultCenter();
    let observe = |name: &NSNotificationName, block| unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(name), None, None, block)
    };
    let observers = unsafe {
        [
            observe(NSMenuDidBeginTrackingNotification, &opened),
            observe(NSMenuDidAddItemNotification, &changed),
            observe(NSMenuDidChangeItemNotification, &changed),
        ]
    };
    OBSERVERS.with(|o| o.borrow_mut().extend(observers));
}
