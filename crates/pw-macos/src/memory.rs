//! Memory pressure and tab sleep (redesigned 2026-11-07 and 2026-11-14). The system memory pressure dispatch
//! source and a periodic check both run the `pw_core::suspend` policy over the tabs of every window
//! together: agents' tabs sleep after their idle time. The user's tabs sleep only for memory: when Purowser's pages
//! use more than their budget or macOS warns, the memory saver offers (in a bar) to put the tabs the user hasn't
//! used for a while to sleep, or does so at once when they chose "always" (Purowser → Put Unused Tabs to Sleep
//! Automatically); on critical pressure they sleep without asking, the least harmful first, and the bar says so.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

use block2::{Block, RcBlock};
use objc2::rc::Retained;
use objc2_app_kit::NSMenuItem;
use objc2_foundation::NSTimer;
use pw_core::suspend::{Policy, Pressure};

unsafe extern "C" {
    static _dispatch_source_type_memorypressure: c_void;
    static _dispatch_main_q: c_void;
    fn dispatch_source_create(
        kind: *const c_void,
        handle: usize,
        mask: usize,
        queue: *const c_void,
    ) -> *mut c_void;
    fn dispatch_source_set_event_handler(source: *mut c_void, handler: &Block<dyn Fn()>);
    fn dispatch_source_get_data(source: *mut c_void) -> usize;
    fn dispatch_resume(object: *mut c_void);
}

const NORMAL: usize = 0x1;
const WARN: usize = 0x2;
const CRITICAL: usize = 0x4;

/// How often agents' tabs are checked for idleness.
const SLEEP_CHECK_SECS: f64 = 60.0;

/// The check's interval: `PUROWSER_SLEEP_CHECK_MS` in test builds (tests shorten it), else `SLEEP_CHECK_SECS`.
fn sleep_check_secs() -> f64 {
    if cfg!(feature = "test-hooks")
        && let Some(ms) = std::env::var("PUROWSER_SLEEP_CHECK_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|ms| *ms > 0)
    {
        return ms as f64 / 1000.0;
    }
    SLEEP_CHECK_SECS
}

/// Purowser's pages may use this share of physical memory before the memory saver steps in.
const BUDGET_PERCENT: u64 = 40;
/// "Not Now" holds the offer back this long.
const SNOOZE: Duration = Duration::from_secs(60 * 60);
/// The "always" choice, saved per profile: present = on.
const SAVER_FILE: &str = "memory-saver-auto";

/// The system's last reported level (`Pressure as u8`); the periodic check keeps applying it.
static SYSTEM: AtomicU8 = AtomicU8::new(Pressure::Normal as u8);
static AUTO: AtomicBool = AtomicBool::new(false);

thread_local! {
    static MENU_ITEM: RefCell<Option<Retained<NSMenuItem>>> = const { RefCell::new(None) };
    static SNOOZED_UNTIL: Cell<Option<Instant>> = const { Cell::new(None) };
    /// What the bar shows: `Some(true)` a notice, `Some(false)` the offer, `None` nothing.
    static BAR: Cell<Option<bool>> = const { Cell::new(None) };
}

/// The user's answer in the memory saver's bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Put to Sleep: the tabs offered, now.
    Sleep,
    /// Always: now, and from now on without asking.
    Always,
    /// Not Now (the offer comes back in an hour), or OK on a notice.
    Later,
}

fn level_of(p: Pressure) -> u8 {
    p as u8
}

fn system_level() -> Pressure {
    match SYSTEM.load(Ordering::SeqCst) {
        l if l == level_of(Pressure::Critical) => Pressure::Critical,
        l if l == level_of(Pressure::Warn) => Pressure::Warn,
        _ => Pressure::Normal,
    }
}

/// Bytes Purowser's pages may use: `BUDGET_PERCENT` of physical memory (`PUROWSER_SAVER_BUDGET_MB` in test builds).
fn budget() -> u64 {
    if cfg!(feature = "test-hooks")
        && let Some(mb) = std::env::var("PUROWSER_SAVER_BUDGET_MB")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
    {
        return mb << 20;
    }
    objc2_foundation::NSProcessInfo::processInfo().physicalMemory() / 100 * BUDGET_PERCENT
}

/// How long a tab must be left alone to be offered (`PUROWSER_SAVER_IDLE_SECS` in test builds).
fn saver_idle_secs() -> u64 {
    if cfg!(feature = "test-hooks")
        && let Some(s) = std::env::var("PUROWSER_SAVER_IDLE_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
    {
        return s;
    }
    pw_core::suspend::DEFAULT_SAVER_IDLE_SECS
}

/// On at launch when the user chose "always" before.
pub fn load(profile: &Path) {
    AUTO.store(profile.join(SAVER_FILE).exists(), Ordering::SeqCst);
}

pub fn saver_auto() -> bool {
    AUTO.load(Ordering::SeqCst)
}

fn set_auto(on: bool) {
    AUTO.store(on, Ordering::SeqCst);
    if let Some(profile) = crate::app::with_state(|s| s.profile.dir().to_path_buf()) {
        let file = profile.join(SAVER_FILE);
        let saved = if on {
            std::fs::write(&file, b"") // io-ok: one empty file, on the user's choice.
        } else {
            std::fs::remove_file(&file) // io-ok: the same file, on the user's choice.
        };
        if let Err(e) = saved
            && e.kind() != std::io::ErrorKind::NotFound
        {
            crate::log::log(format!("could not save the memory saver setting: {e}"));
        }
    }
    MENU_ITEM.with(|m| {
        if let Some(item) = m.borrow().as_ref() {
            item.setState(if on { 1 } else { 0 });
        }
    });
}

/// The menu toggle (Purowser → Put Unused Tabs to Sleep Automatically).
pub fn toggle_auto() {
    set_auto(!saver_auto());
    if saver_auto() {
        apply(system_level());
    }
}

pub fn set_menu_item(item: Retained<NSMenuItem>) {
    item.setState(if saver_auto() { 1 } else { 0 });
    MENU_ITEM.with(|m| *m.borrow_mut() = Some(item));
}

/// Every window's tab facts, with the window each belongs to.
fn gather() -> (
    Vec<crate::window::Shared>,
    Vec<usize>,
    Vec<pw_core::suspend::TabFacts>,
) {
    let windows = crate::app::with_state(|s| s.windows.clone()).unwrap_or_default();
    let mut owners = Vec::new();
    let mut facts = Vec::new();
    for (w, window) in windows.iter().enumerate() {
        // A window busy in a callback is left for the next pass.
        if let Ok(window) = window.try_borrow() {
            for f in window.sleep_facts() {
                owners.push(w);
                facts.push(f);
            }
        }
    }
    (windows, owners, facts)
}

fn put_to_sleep(
    windows: &[crate::window::Shared],
    owners: &[usize],
    facts: &[pw_core::suspend::TabFacts],
    chosen: &[(usize, pw_core::suspend::Reason)],
) -> usize {
    let mut n = 0;
    for (w, window) in windows.iter().enumerate() {
        let mine: Vec<_> = chosen
            .iter()
            .filter(|(i, _)| owners[*i] == w)
            .map(|(i, reason)| (facts[*i].id, *reason))
            .collect();
        if !mine.is_empty()
            && let Ok(mut window) = window.try_borrow_mut()
        {
            n += window.sleep_tabs(&mine);
        }
    }
    n
}

fn policy() -> Policy {
    Policy {
        saver_auto: saver_auto(),
        saver_idle_secs: saver_idle_secs(),
        in_use_secs: in_use_secs(),
        ..Policy::default()
    }
}

/// `IN_USE_SECS`; tests set a shorter one (`PUROWSER_IN_USE_SECS`) so a tab is left alone without a minute's wait.
pub fn in_use_secs() -> u64 {
    #[cfg(feature = "test-hooks")]
    if let Some(s) = std::env::var("PUROWSER_IN_USE_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        return s;
    }
    pw_core::suspend::IN_USE_SECS
}

/// Applies the sleep policy to the tabs of every window at once (agents' tabs before the user's in any window), and
/// shows or takes back the memory saver's offer. Returns the number of tabs put to sleep.
pub fn apply(pressure: Pressure) -> usize {
    if pressure >= Pressure::Warn {
        crate::control::steps::ease(pressure == Pressure::Critical);
    }
    let (windows, owners, facts) = gather();
    let used: u64 = facts.iter().filter(|f| f.live).map(|f| f.footprint).sum();
    let pressure = if pressure < Pressure::High && used > budget() {
        Pressure::High
    } else {
        pressure
    };
    let policy = policy();
    let chosen = pw_core::suspend::select(&facts, pressure, &policy);
    let n = put_to_sleep(&windows, &owners, &facts, &chosen);
    if n > 0 {
        crate::log::log(format!("memory {pressure:?}: {n} tab(s) asleep"));
    }
    let users_slept = chosen.iter().filter(|(i, _)| !facts[*i].agent).count();
    if pressure == Pressure::Critical && users_slept > 0 {
        show_bar(
            &pw_i18n::fill(
                pw_i18n::MEMORY_NOTICE(),
                &[("count", &users_slept.to_string())],
            ),
            true,
        );
    } else if !policy.saver_auto {
        let offer: Vec<usize> = pw_core::suspend::saver_offer(&facts, pressure, &policy)
            .into_iter()
            .filter(|i| !chosen.iter().any(|(c, _)| c == i))
            .collect();
        let snoozed = SNOOZED_UNTIL.with(|s| s.get().is_some_and(|t| Instant::now() < t));
        if !offer.is_empty() && !snoozed {
            show_bar(
                &pw_i18n::fill(
                    pw_i18n::MEMORY_OFFER(),
                    &[
                        ("used", &format_gb(used)),
                        ("minutes", &(policy.saver_idle_secs / 60).max(1).to_string()),
                    ],
                ),
                false,
            );
        } else if BAR.with(|b| b.get()) == Some(false) {
            // The offer is moot: memory came back, or nothing is left to offer.
            hide_bar();
        }
    }
    n
}

fn format_gb(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64)
}

/// A tab's memory for the user: GB from 1 GB up, MB below.
pub fn format_size(bytes: u64) -> String {
    if bytes >= 1 << 30 {
        format_gb(bytes)
    } else {
        format!("{} MB", bytes >> 20)
    }
}

/// Shows the bar in the front window only.
fn show_bar(text: &str, notice: bool) {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let front = crate::app::key_window(mtm)
        .or_else(|| crate::app::with_state(|s| s.windows.first().cloned()).flatten());
    let windows = crate::app::with_state(|s| s.windows.clone()).unwrap_or_default();
    for w in &windows {
        let is_front = front.as_ref().is_some_and(|f| std::rc::Rc::ptr_eq(f, w));
        if let Ok(mut w) = w.try_borrow_mut() {
            if is_front {
                w.show_memory_bar(text, notice);
            } else {
                w.hide_memory_bar();
            }
        }
    }
    BAR.with(|b| b.set(Some(notice)));
}

fn hide_bar() {
    for w in crate::app::with_state(|s| s.windows.clone()).unwrap_or_default() {
        if let Ok(mut w) = w.try_borrow_mut() {
            w.hide_memory_bar();
        }
    }
    BAR.with(|b| b.set(None));
}

/// The user answered in the bar.
pub fn answer(answer: Answer) {
    let notice = BAR.with(|b| b.get()) == Some(true);
    hide_bar();
    match answer {
        Answer::Later if notice => {}
        Answer::Later => SNOOZED_UNTIL.with(|s| s.set(Some(Instant::now() + SNOOZE))),
        Answer::Sleep | Answer::Always => {
            if answer == Answer::Always {
                set_auto(true);
            }
            // The user said yes: what was offered goes, whatever the memory does meanwhile.
            let (windows, owners, facts) = gather();
            let chosen: Vec<_> = pw_core::suspend::saver_offer(&facts, Pressure::High, &policy())
                .into_iter()
                .map(|i| (i, pw_core::suspend::Reason::Memory))
                .collect();
            let n = put_to_sleep(&windows, &owners, &facts, &chosen);
            crate::log::log(format!("memory saver ({answer:?}): {n} tab(s) asleep"));
        }
    }
}

/// Memory guard: a single tab may use at most this share of physical memory before it is stopped (25%).
const GUARD_PERCENT: u64 = 25;
/// The same for a tab being worked on (the one the user looks at, an agent's tab in use), unless the system is
/// critical (40%): a heavy web app mid-task (a chat app reaches 2.3 GB on its way to a conversation) isn't a
/// runaway, and stopping it costs the task a reload. A runaway (growing by gigabytes a second) is still stopped
/// within the second; at critical pressure every tab gets the 25% again, and sleeping frees the rest.
const GUARD_IN_USE_PERCENT: u64 = 40;

fn guard() {
    let physical = objc2_foundation::NSProcessInfo::processInfo().physicalMemory();
    #[cfg_attr(not(feature = "test-hooks"), allow(unused_mut))]
    let mut limit = physical / 100 * GUARD_PERCENT;
    // Tests set a small limit (MB) so a page reaches it without straining the machine.
    #[cfg(feature = "test-hooks")]
    if let Some(mb) = std::env::var("PUROWSER_GUARD_MB")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    {
        limit = mb << 20;
    }
    let in_use = if system_level() == Pressure::Critical {
        limit
    } else {
        limit / GUARD_PERCENT * GUARD_IN_USE_PERCENT
    };
    let windows = crate::app::with_state(|s| s.windows.clone()).unwrap_or_default();
    let mut warning = None;
    for w in windows {
        if let Ok(mut w) = w.try_borrow_mut() {
            let (_, warned) = w.enforce_memory_limit(limit, in_use);
            warning = warning.or(warned);
        }
    }
    // A notice (OK only), in the front window: the tab the user looks at is nearing the limit.
    if let Some(text) = warning {
        show_bar(&text, true);
    }
}

pub fn install() {
    // The dispatch source lives for the whole process: it is intentionally never released.
    unsafe {
        let source = dispatch_source_create(
            &_dispatch_source_type_memorypressure,
            0,
            NORMAL | WARN | CRITICAL,
            &_dispatch_main_q,
        );
        if source.is_null() {
            eprintln!("purowser: memory pressure source unavailable");
        } else {
            let addr = source as usize;
            let handler = RcBlock::new(move || {
                let level = match dispatch_source_get_data(addr as *mut c_void) {
                    l if l & CRITICAL != 0 => {
                        guard();
                        Pressure::Critical
                    }
                    l if l & WARN != 0 => Pressure::Warn,
                    _ => Pressure::Normal,
                };
                SYSTEM.store(level_of(level), Ordering::SeqCst);
                apply(level);
            });
            dispatch_source_set_event_handler(source, &handler);
            dispatch_resume(source);
        }
    }
    let tick = RcBlock::new(|_t: NonNull<NSTimer>| {
        apply(system_level());
        // Refresh media state for the next check (playing tabs count as busy).
        let windows = crate::app::with_state(|s| s.windows.clone()).unwrap_or_default();
        for w in windows {
            if let Ok(mut w) = w.try_borrow_mut() {
                w.refresh_media_state();
            }
        }
    });
    unsafe {
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(sleep_check_secs(), true, &tick)
    };
    // A runaway page can grow by gigabytes per second (ST-06); check every second.
    let guard_tick = RcBlock::new(|_t: NonNull<NSTimer>| guard());
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(1.0, true, &guard_tick) };
}
