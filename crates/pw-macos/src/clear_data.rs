//! Clear Browsing Data: History → Clear Browsing Data… asks what to remove (history, cookies and site data,
//! cached files, the agents' journal) and from when (the last hour, today, all time), then removes it from this
//! profile. Open tabs, bookmarks, settings and the journals the user keeps stay. Agents' tabs share the profile's sign-ins, so clearing cookies signs them out too;
//! the dialog says so. It starts with the least: the last hour, history and cached files.

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSAlert, NSButton, NSPopUpButton, NSView, NSWindow};
use objc2_foundation::{NSDate, NSSet, NSString};

use crate::control::steps;

/// From when.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Hour,
    Today,
    Day,
    Week,
    All,
}

impl Range {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "hour" => Some(Self::Hour),
            "today" => Some(Self::Today),
            "day" => Some(Self::Day),
            "week" => Some(Self::Week),
            "all" => Some(Self::All),
            _ => None,
        }
    }

    /// The moment it starts, in seconds since the Unix epoch.
    fn since(self) -> f64 {
        let now = NSDate::new();
        match self {
            Range::Hour => now.timeIntervalSince1970() - 3600.0,
            Range::Today => objc2_foundation::NSCalendar::currentCalendar()
                .startOfDayForDate(&now)
                .timeIntervalSince1970(),
            Range::Day => now.timeIntervalSince1970() - 86_400.0,
            Range::Week => now.timeIntervalSince1970() - 7.0 * 86_400.0,
            Range::All => 0.0,
        }
    }
}

/// What to remove.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct What {
    pub history: bool,
    pub site_data: bool,
    pub cache: bool,
    pub journal: bool,
}

/// Removes what agents did in `range` from the journal, and with it the steps and the pictures the Agent Inspector has in
/// memory. What the user keeps of it goes only with `all`. Whether it is gone. Not for the main thread.
pub fn clear_journal(range: Range, all: bool) -> bool {
    let since = range.since();
    let kept = |page: &_| {
        let works = crate::journal::on_page(page);
        !all && !works.is_empty() && works.iter().all(|w| w.kept)
    };
    let mut pages = steps::pages();
    pages.retain(|p| !kept(p));
    let cleared = crate::journal::clear((since * 1000.0) as u64, all);
    if !cleared {
        crate::log::log("clear data: the journal wasn't cleared");
    }
    let since = std::time::UNIX_EPOCH + std::time::Duration::from_secs_f64(since);
    let now = std::time::SystemTime::now();
    pages.iter().for_each(|p| steps::clear(p, since..=now));
    cleared
}

/// Removes the history of `range`: the pages last visited in it (a page visited before it too goes whole).
pub fn clear_history(range: Range) {
    let since = range.since();
    crate::app::with_state(|s| {
        if range == Range::All {
            s.history.clear();
        } else {
            s.history.remove_since(since as u64);
        }
        s.history_dirty = true;
    });
    // The sites an agent pressed on, by when they reacted: kept per site, not by time, so all of them go.
    crate::control::forget_site_waits();
}

/// Removes `what` from `range` in this profile. `done` runs once the data store has finished.
pub fn clear(mtm: MainThreadMarker, what: What, range: Range, done: impl FnOnce() + 'static) {
    let since = range.since();
    if what.history {
        clear_history(range);
    }
    if what.journal {
        std::thread::spawn(move || clear_journal(range, false));
    }
    let Some(store) = crate::app::with_state(|s| crate::page::PageConfig::for_profile(&s.profile))
        .map(|c| c.data_store(mtm))
    else {
        return done();
    };
    let all = unsafe { objc2_web_kit::WKWebsiteDataStore::allWebsiteDataTypes(mtm) };
    let caches = unsafe {
        [
            objc2_web_kit::WKWebsiteDataTypeDiskCache,
            objc2_web_kit::WKWebsiteDataTypeMemoryCache,
            objc2_web_kit::WKWebsiteDataTypeFetchCache,
            objc2_web_kit::WKWebsiteDataTypeOfflineWebApplicationCache,
        ]
    };
    let types: Vec<Retained<NSString>> = all
        .allObjects()
        .iter()
        .filter(|t| {
            let is_cache = caches.iter().any(|c| t.isEqualToString(c));
            (is_cache && what.cache) || (!is_cache && what.site_data)
        })
        .collect();
    if types.is_empty() {
        return done();
    }
    let set = NSSet::from_retained_slice(&types);
    let date = NSDate::dateWithTimeIntervalSince1970(since);
    let done = std::cell::Cell::new(Some(done));
    let block = block2::RcBlock::new(move || {
        if let Some(d) = done.take() {
            d();
        }
    });
    unsafe { store.removeDataOfTypes_modifiedSince_completionHandler(&set, &date, &block) };
}

/// Asks what to clear (a sheet on `window`), then clears it.
pub fn ask(mtm: MainThreadMarker, window: &NSWindow) {
    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(pw_i18n::CLEAR_DATA_TITLE()));
    alert.setInformativeText(&NSString::from_str(pw_i18n::CLEAR_DATA_MESSAGE()));
    alert.addButtonWithTitle(&NSString::from_str(pw_i18n::CLEAR_DATA_CONFIRM()));
    alert.addButtonWithTitle(&NSString::from_str(pw_i18n::DIALOG_CANCEL()));

    let view = NSView::new(mtm);
    view.setFrame(crate::ui::rect(0.0, 0.0, 300.0, 132.0));
    let range = NSPopUpButton::new(mtm);
    for title in [
        pw_i18n::CLEAR_DATA_HOUR(),
        pw_i18n::CLEAR_DATA_TODAY(),
        pw_i18n::CLEAR_DATA_ALL(),
    ] {
        range.addItemWithTitle(&NSString::from_str(title));
    }
    range.setFrame(crate::ui::rect(0.0, 104.0, 220.0, 26.0));
    view.addSubview(&range);
    let checkbox = |title: &str, y: f64, on: bool| -> Retained<NSButton> {
        let b = unsafe {
            NSButton::checkboxWithTitle_target_action(&NSString::from_str(title), None, None, mtm)
        };
        b.setState(if on { 1 } else { 0 });
        b.setFrame(crate::ui::rect(0.0, y, 300.0, 20.0));
        view.addSubview(&b);
        b
    };
    // NSView isn't flipped: y grows upwards.
    let history = checkbox(pw_i18n::CLEAR_DATA_HISTORY(), 78.0, true);
    let site_data = checkbox(pw_i18n::CLEAR_DATA_SITE_DATA(), 54.0, false);
    let cache = checkbox(pw_i18n::CLEAR_DATA_CACHE(), 30.0, true);
    let journal = checkbox(pw_i18n::CLEAR_DATA_JOURNAL(), 6.0, false);
    alert.setAccessoryView(Some(&view));

    let block = block2::RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
        if response != objc2_app_kit::NSAlertFirstButtonReturn {
            return;
        }
        let what = What {
            history: history.state() == 1,
            site_data: site_data.state() == 1,
            cache: cache.state() == 1,
            journal: journal.state() == 1,
        };
        let range = match range.indexOfSelectedItem() {
            1 => Range::Today,
            2 => Range::All,
            _ => Range::Hour,
        };
        crate::window::defer(move || {
            let mtm = MainThreadMarker::new().expect("main thread");
            clear(mtm, what, range, || {});
        });
    });
    alert.beginSheetModalForWindow_completionHandler(window, Some(&block));
}
