//! Tab hover card: when the pointer rests on a tab, a small card under it shows the page's title, its site, the agent
//! it belongs to, and how much memory and CPU its page uses (the WebContent process's footprint, and its CPU time over
//! the last second, one core being 100 % as in Activity Monitor). While a card shows, moving to another tab updates it
//! at once, as when the pointer comes back right after leaving. A click or leaving the strip hides it. (All of
//! Purowser's use is on its own page, purowser://usage.)
//!
//! One borderless child window, made the first time and reused. It ignores the mouse, so the tab keeps its hover.
//! Nothing runs until the pointer rests on a tab: one timer per rest, and while a card shows one that reads its
//! numbers again each second. Hidden, nothing runs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFont, NSTextField, NSWindow, NSWindowOrderingMode,
    NSWindowStyleMask,
};
use objc2_foundation::{NSRect, NSString, NSTimer};

use crate::ui::{self, PwView, colors, metrics};

/// What the card says about a tab.
pub struct CardInfo {
    pub title: String,
    pub site: String,
    /// The page's process, when it has a live page: its memory and CPU show.
    pub process: Option<i32>,
    /// The tab sleeps: no page, no memory.
    pub sleeping: bool,
    /// The agent the tab belongs to.
    pub agent: Option<String>,
    /// That agent waits for the user's answer.
    pub needs_you: bool,
}

const WIDTH: f64 = 264.0;
const PAD: f64 = 12.0;
/// How long the pointer rests on a tab before the first card.
const REST: f64 = 0.45;
/// After a card hid, how long another one may come without the rest.
const WARM: Duration = Duration::from_millis(400);
/// While a card shows, how often its numbers are read again.
const REFRESH_EVERY: f64 = 1.0;
/// The shortest span a CPU share is measured over (shorter ones swing too much).
const CPU_SPAN: Duration = Duration::from_millis(300);
/// A reading older than this starts over: the share is of the last moments, not an average since the last hover.
const CPU_STALE: Duration = Duration::from_secs(3);
/// The text column right of a row's symbol.
const TEXT_X: f64 = PAD + 19.0;
const TEXT_W: f64 = WIDTH - 2.0 * PAD - 19.0;

struct Card {
    window: Retained<NSWindow>,
    root: Retained<PwView>,
    title: Retained<NSTextField>,
    site: Retained<NSTextField>,
    detail: Retained<NSTextField>,
    icon: Retained<objc2_app_kit::NSImageView>,
    /// The agent the tab belongs to (or that it waits for the user), up to two lines.
    agent: Retained<NSTextField>,
    agent_icon: Retained<objc2_app_kit::NSImageView>,
}

/// A page process's CPU time at the last reading, and the share it gave.
#[derive(Clone, Copy)]
struct Cpu {
    pid: i32,
    used: Duration,
    at: Instant,
    share: Option<u32>,
}

/// What the card shows, read again while it shows.
struct Showing {
    parent: Retained<NSWindow>,
    anchor: NSRect,
    place: Place,
    info: Rc<dyn Fn() -> Option<CardInfo>>,
}

thread_local! {
    static CARD: RefCell<Option<Card>> = const { RefCell::new(None) };
    /// Moves on every hover change: a timer whose number is old does nothing.
    static TURN: Cell<u64> = const { Cell::new(0) };
    static HIDDEN_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    static TIMER: RefCell<Option<Retained<NSTimer>>> = const { RefCell::new(None) };
    static CPU: Cell<Option<Cpu>> = const { Cell::new(None) };
    static SHOWING: RefCell<Option<Showing>> = const { RefCell::new(None) };
    static REFRESH: RefCell<Option<Retained<NSTimer>>> = const { RefCell::new(None) };
    /// Refreshes so far (a test build's look: none while no card shows).
    static REFRESHES: Cell<u64> = const { Cell::new(0) };
}

fn shown() -> bool {
    CARD.with(|c| c.borrow().as_ref().is_some_and(|c| c.window.isVisible()))
}

fn next_turn() -> u64 {
    TURN.with(|t| {
        t.set(t.get() + 1);
        t.get()
    })
}

fn cancel_timer() {
    if let Some(timer) = TIMER.with(|t| t.borrow_mut().take()) {
        timer.invalidate();
    }
}

fn stop_refresh() {
    if let Some(timer) = REFRESH.with(|t| t.borrow_mut().take()) {
        timer.invalidate();
    }
    SHOWING.with(|s| *s.borrow_mut() = None);
}

/// The share of one core `pid` used since the last reading (Activity Monitor's "% CPU"), once that reading is at
/// least `CPU_SPAN` old; until then the share it gave last. A new process starts its first reading here.
fn cpu_share(pid: i32) -> Option<u32> {
    let used = crate::metrics::cpu_time(pid)?;
    let now = Instant::now();
    CPU.with(|c| {
        let fresh = Cpu {
            pid,
            used,
            at: now,
            share: None,
        };
        match c.get() {
            Some(last) if last.pid == pid && now.duration_since(last.at) <= CPU_STALE => {
                let span = now.duration_since(last.at);
                if span < CPU_SPAN {
                    return last.share;
                }
                let share = (used.saturating_sub(last.used).as_secs_f64() / span.as_secs_f64()
                    * 100.0)
                    .round() as u32;
                c.set(Some(Cpu {
                    share: Some(share),
                    ..fresh
                }));
                Some(share)
            }
            _ => {
                c.set(Some(fresh));
                None
            }
        }
    })
}

/// Shows the card for `card_info`, and keeps its numbers current while it shows.
fn open(
    mtm: MainThreadMarker,
    parent: Retained<NSWindow>,
    anchor: NSRect,
    place: Place,
    info: Rc<dyn Fn() -> Option<CardInfo>>,
    card_info: &CardInfo,
) {
    show(mtm, &parent, anchor, place, card_info);
    SHOWING.with(|s| {
        *s.borrow_mut() = Some(Showing {
            parent,
            anchor,
            place,
            info,
        })
    });
    if REFRESH.with(|t| t.borrow().is_none()) {
        let block = RcBlock::new(move |_t: std::ptr::NonNull<NSTimer>| refresh(mtm));
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(REFRESH_EVERY, true, &block)
        };
        REFRESH.with(|t| *t.borrow_mut() = Some(timer));
    }
}

/// The card's numbers, read again.
fn refresh(mtm: MainThreadMarker) {
    REFRESHES.with(|r| r.set(r.get() + 1));
    let showing = SHOWING.with(|s| {
        s.borrow()
            .as_ref()
            .map(|s| (s.parent.clone(), s.anchor, s.place, s.info.clone()))
    });
    let Some((parent, anchor, place, info)) = showing.filter(|_| shown()) else {
        stop_refresh();
        return;
    };
    // A window busy right now gives nothing: the card stays as it is until the next reading.
    if let Some(card_info) = info() {
        show(mtm, &parent, anchor, place, &card_info);
    }
}

/// The pointer is on a tab whose frame on screen is `anchor`. `info` is read when the card shows.
/// Where the card goes from its tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Place {
    /// Under it (tabs on top).
    Below,
    /// To its right (a tab column on the left).
    Right,
    /// To its left (a tab column on the right).
    Left,
}

pub fn hover(
    mtm: MainThreadMarker,
    parent: &NSWindow,
    anchor: NSRect,
    place: Place,
    info: impl Fn() -> Option<CardInfo> + 'static,
) {
    let info: Rc<dyn Fn() -> Option<CardInfo>> = Rc::new(info);
    let turn = next_turn();
    cancel_timer();
    let warm = HIDDEN_AT.with(|h| h.get().is_some_and(|t| t.elapsed() < WARM));
    let parent = parent.retain();
    if shown() || warm {
        // On the next turn of the run loop: `info` reads the window, which is busy with this hover right now.
        crate::window::defer(move || {
            if TURN.with(|t| t.get()) != turn {
                return;
            }
            // Onto a tab with nothing to tell (a new tab): the card that showed goes.
            match info() {
                Some(card_info) => open(mtm, parent, anchor, place, info, &card_info),
                None => leave(),
            }
        });
        return;
    }
    // A CPU share needs two readings: the first while the pointer rests.
    {
        let info = info.clone();
        crate::window::defer(move || {
            if TURN.with(|t| t.get()) == turn
                && let Some(pid) = info().and_then(|i| i.process)
            {
                cpu_share(pid);
            }
        });
    }
    let block = RcBlock::new(move |_t: std::ptr::NonNull<NSTimer>| {
        if TURN.with(|t| t.get()) == turn
            && let Some(card_info) = info()
        {
            open(mtm, parent.clone(), anchor, place, info.clone(), &card_info);
        }
    });
    let timer =
        unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(REST, false, &block) };
    TIMER.with(|t| *t.borrow_mut() = Some(timer));
}

/// The pointer left the tab, or clicked it.
pub fn leave() {
    next_turn();
    cancel_timer();
    stop_refresh();
    if shown() {
        HIDDEN_AT.with(|h| h.set(Some(Instant::now())));
    }
    CARD.with(|c| {
        if let Some(card) = c.borrow().as_ref() {
            if let Some(parent) = card.window.parentWindow() {
                parent.removeChildWindow(&card.window);
            }
            card.window.orderOut(None);
        }
    });
}

fn show(mtm: MainThreadMarker, parent: &NSWindow, anchor: NSRect, place: Place, info: &CardInfo) {
    CARD.with(|c| {
        let mut c = c.borrow_mut();
        let card = c.get_or_insert_with(|| make(mtm));
        card.title.setStringValue(&NSString::from_str(&info.title));
        card.site.setStringValue(&NSString::from_str(&info.site));
        let (symbol, detail) = if info.sleeping {
            ("moon.zzz", pw_i18n::TAB_CARD_SLEEPING().to_string())
        } else {
            let memory = info
                .process
                .and_then(crate::metrics::footprint)
                .map(|b| format!("{} MB", b / (1024 * 1024)));
            let cpu = info.process.and_then(cpu_share);
            let detail = match (memory, cpu) {
                (Some(size), Some(percent)) => pw_i18n::fill(
                    pw_i18n::TAB_CARD_MEMORY_CPU(),
                    &[("size", &size), ("percent", &percent.to_string())],
                ),
                (Some(size), None) => pw_i18n::fill(pw_i18n::TAB_CARD_MEMORY(), &[("size", &size)]),
                (None, _) => String::new(),
            };
            ("memorychip", detail)
        };
        // The agent the tab belongs to, on its own line; in the attention color when it waits for the user.
        let agent = info.agent.as_ref().map(|agent| {
            if info.needs_you {
                (
                    "exclamationmark.circle.fill",
                    crate::ui::colors::attention(),
                    pw_i18n::fill(
                        pw_i18n::TAB_CARD_NEEDS_YOU(),
                        &[("agent", crate::control::agent_name(agent))],
                    ),
                )
            } else {
                (
                    "cursorarrow.rays",
                    crate::ui::colors::agent(),
                    pw_i18n::fill(
                        pw_i18n::TAB_CARD_AGENT(),
                        &[("agent", crate::control::agent_name(agent))],
                    ),
                )
            }
        });
        card.agent.setHidden(agent.is_none());
        card.agent_icon.setHidden(agent.is_none());
        if let Some((symbol, tint, text)) = &agent {
            card.agent.setStringValue(&NSString::from_str(text));
            card.agent_icon.setImage(ui::symbol(symbol, "").as_deref());
            card.agent_icon.setContentTintColor(Some(tint));
        }
        card.detail.setStringValue(&NSString::from_str(&detail));
        card.icon.setImage(ui::symbol(symbol, "").as_deref());
        card.detail.setHidden(detail.is_empty());
        card.icon.setHidden(detail.is_empty());

        // The title takes up to two lines; the rows follow it, a symbol each: the agent, then the page's numbers.
        let title_h = ui::wrapped_height(&card.title, WIDTH - 2.0 * PAD).min(36.0);
        let mut y = PAD;
        card.title
            .setFrame(ui::rect(PAD, y, WIDTH - 2.0 * PAD, title_h));
        y += title_h + 2.0;
        card.site
            .setFrame(ui::rect(PAD, y, WIDTH - 2.0 * PAD, 15.0));
        y += 15.0;
        // 8 pt under the site, 4 pt between rows.
        let mut gap = 8.0;
        if agent.is_some() {
            y += gap;
            let h = ui::wrapped_height(&card.agent, TEXT_W).clamp(15.0, 30.0);
            card.agent_icon.setFrame(ui::rect(PAD, y, 14.0, 15.0));
            card.agent.setFrame(ui::rect(TEXT_X, y, TEXT_W, h));
            y += h;
            gap = 4.0;
        }
        if !detail.is_empty() {
            y += gap;
            card.icon.setFrame(ui::rect(PAD, y, 14.0, 15.0));
            card.detail.setFrame(ui::rect(TEXT_X, y, TEXT_W, 15.0));
            y += 15.0;
        }
        let height = y + PAD;
        card.root.setFrame(ui::rect(0.0, 0.0, WIDTH, height));
        // Under the tab, aligned to its leading edge; beside a tab in a column, aligned to its top (screen
        // coordinates, y up).
        let top = anchor.origin.y + anchor.size.height;
        let origin = match place {
            Place::Below => (anchor.origin.x, anchor.origin.y - height - 6.0),
            Place::Right => (anchor.origin.x + anchor.size.width + 6.0, top - height),
            Place::Left => (anchor.origin.x - WIDTH - 6.0, top - height),
        };
        let frame = NSRect::new(
            objc2_foundation::NSPoint::new(origin.0, origin.1),
            objc2_foundation::NSSize::new(WIDTH, height),
        );
        card.window.setFrame_display(frame, true);
        if card.window.parentWindow().is_none() {
            unsafe { parent.addChildWindow_ordered(&card.window, NSWindowOrderingMode::Above) };
        }
        card.window.orderFront(None);
    });
}

fn make(mtm: MainThreadMarker) -> Card {
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            ui::rect(0.0, 0.0, WIDTH, 80.0),
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setOpaque(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    window.setHasShadow(true);
    window.setIgnoresMouseEvents(true);
    let root = PwView::new(mtm);
    root.on_layer(|v, l| {
        ui::style_layer(
            l,
            Some(&colors::panel(ui::is_dark(v))),
            Some((&colors::border(), 0.5)),
            metrics::CONTENT_RADIUS,
        )
    });
    let title = NSTextField::wrappingLabelWithString(&NSString::from_str(""), mtm);
    title.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
        objc2_app_kit::NSFontWeightSemibold
    })));
    // Up to two lines, the second cut with an ellipsis.
    title.setMaximumNumberOfLines(2);
    title.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByWordWrapping);
    if let Some(cell) = title.cell() {
        cell.setTruncatesLastVisibleLine(true);
    }
    let site = ui::label(mtm, "", 11.5);
    site.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let detail = ui::label(mtm, "", 11.5);
    detail.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let icon = ui::image_view(mtm, None);
    icon.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    let agent = NSTextField::wrappingLabelWithString(&NSString::from_str(""), mtm);
    agent.setFont(Some(&NSFont::systemFontOfSize(11.5)));
    agent.setTextColor(Some(&NSColor::secondaryLabelColor()));
    agent.setMaximumNumberOfLines(2);
    agent.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByWordWrapping);
    if let Some(cell) = agent.cell() {
        cell.setTruncatesLastVisibleLine(true);
    }
    let agent_icon = ui::image_view(mtm, None);
    for v in [
        &*title as &objc2_app_kit::NSView,
        &site,
        &detail,
        &icon,
        &agent,
        &agent_icon,
    ] {
        root.addSubview(v);
    }
    window.setContentView(Some(&root));
    Card {
        window,
        root,
        title,
        site,
        detail,
        icon,
        agent,
        agent_icon,
    }
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
/// The card's texts while it shows, top to bottom: title, site, agent ("" for none), the page's numbers.
pub fn texts() -> Option<Vec<String>> {
    CARD.with(|c| {
        let c = c.borrow();
        let card = c.as_ref().filter(|c| c.window.isVisible())?;
        let shown = |l: &NSTextField| {
            if l.isHidden() {
                String::new()
            } else {
                l.stringValue().to_string()
            }
        };
        Some(vec![
            shown(&card.title),
            shown(&card.site),
            shown(&card.agent),
            shown(&card.detail),
        ])
    })
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
/// Whether every text on the card shows whole (a test build's look): one-line texts fit their width, the agent's its
/// two lines.
pub fn fits() -> Option<bool> {
    CARD.with(|c| {
        let c = c.borrow();
        let card = c.as_ref().filter(|c| c.window.isVisible())?;
        let one_line = [&card.site, &card.detail]
            .iter()
            .filter(|l| !l.isHidden())
            .all(|l| l.intrinsicContentSize().width <= l.frame().size.width + 0.5);
        let agent = card.agent.isHidden() || {
            // Its whole height, without the two-line limit.
            card.agent.setMaximumNumberOfLines(0);
            let whole = ui::wrapped_height(&card.agent, TEXT_W);
            card.agent.setMaximumNumberOfLines(2);
            whole <= card.agent.frame().size.height + 0.5
        };
        Some(one_line && agent)
    })
}

#[cfg(feature = "test-hooks")]
/// The card as it shows, as a PNG (a test build's picture).
pub fn png() -> Option<Vec<u8>> {
    CARD.with(|c| {
        let c = c.borrow();
        let card = c.as_ref().filter(|c| c.window.isVisible())?;
        let bounds = card.root.bounds();
        let rep = card.root.bitmapImageRepForCachingDisplayInRect(bounds)?;
        card.root.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
        crate::window::encode_png(&rep)
    })
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
/// How many times a card's numbers were read again so far.
pub fn refreshes() -> u64 {
    REFRESHES.with(Cell::get)
}
