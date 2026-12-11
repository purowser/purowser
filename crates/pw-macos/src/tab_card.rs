//! Tab hover card: when the pointer rests on a tab, a small card under it shows the page's title, its site and
//! how much memory its page uses (the WebContent process's footprint, read when the card shows). While a card shows,
//! moving to another tab updates it at once, as when the pointer comes back right after leaving. A click or leaving
//! the strip hides it.
//!
//! One borderless child window, made the first time and reused. It ignores the mouse, so the tab keeps its hover.
//! Nothing runs until the pointer rests on a tab: one timer per rest, nothing repeating.

use std::cell::{Cell, RefCell};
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
    /// The page's memory in bytes, when it has a live page.
    pub memory: Option<u64>,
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

struct Card {
    window: Retained<NSWindow>,
    root: Retained<PwView>,
    title: Retained<NSTextField>,
    site: Retained<NSTextField>,
    detail: Retained<NSTextField>,
    icon: Retained<objc2_app_kit::NSImageView>,
}

thread_local! {
    static CARD: RefCell<Option<Card>> = const { RefCell::new(None) };
    /// Moves on every hover change: a timer whose number is old does nothing.
    static TURN: Cell<u64> = const { Cell::new(0) };
    static HIDDEN_AT: Cell<Option<Instant>> = const { Cell::new(None) };
    static TIMER: RefCell<Option<Retained<NSTimer>>> = const { RefCell::new(None) };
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
                Some(info) => show(mtm, &parent, anchor, place, &info),
                None => leave(),
            }
        });
        return;
    }
    let block = RcBlock::new(move |_t: std::ptr::NonNull<NSTimer>| {
        if TURN.with(|t| t.get()) == turn
            && let Some(info) = info()
        {
            show(mtm, &parent, anchor, place, &info);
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
                .memory
                .map(|b| format!("{} MB", b / (1024 * 1024)))
                .map(|size| pw_i18n::fill(pw_i18n::TAB_CARD_MEMORY(), &[("size", &size)]))
                .unwrap_or_default();
            ("memorychip", memory)
        };
        let detail = match &info.agent {
            Some(agent) if detail.is_empty() => {
                pw_i18n::fill(pw_i18n::TAB_CARD_AGENT(), &[("agent", agent)])
            }
            Some(agent) => format!(
                "{} · {detail}",
                pw_i18n::fill(pw_i18n::TAB_CARD_AGENT(), &[("agent", agent)])
            ),
            None => detail,
        };
        // An agent that waits for the user says so first, in the attention color.
        let (symbol, detail) = match &info.agent {
            Some(agent) if info.needs_you => (
                "exclamationmark.circle.fill",
                pw_i18n::fill(pw_i18n::TAB_CARD_NEEDS_YOU(), &[("agent", agent)]),
            ),
            _ => (symbol, detail),
        };
        let tint = if info.needs_you {
            crate::ui::colors::attention()
        } else {
            objc2_app_kit::NSColor::secondaryLabelColor()
        };
        card.icon.setContentTintColor(Some(&tint));
        card.detail.setStringValue(&NSString::from_str(&detail));
        card.icon.setImage(ui::symbol(symbol, "").as_deref());
        card.detail.setHidden(detail.is_empty());
        card.icon.setHidden(detail.is_empty());

        // The title takes up to two lines; the rest follows it.
        card.title.setPreferredMaxLayoutWidth(WIDTH - 2.0 * PAD);
        let title_h = card.title.fittingSize().height.ceil().min(36.0);
        let mut y = PAD;
        card.title
            .setFrame(ui::rect(PAD, y, WIDTH - 2.0 * PAD, title_h));
        y += title_h + 2.0;
        card.site
            .setFrame(ui::rect(PAD, y, WIDTH - 2.0 * PAD, 15.0));
        y += 15.0;
        if !detail.is_empty() {
            y += 8.0;
            card.icon.setFrame(ui::rect(PAD, y, 14.0, 15.0));
            card.detail
                .setFrame(ui::rect(PAD + 19.0, y, WIDTH - 2.0 * PAD - 19.0, 15.0));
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
    for v in [&*title as &objc2_app_kit::NSView, &site, &detail, &icon] {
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
    }
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
/// The card's texts while it shows: title, site, detail.
pub fn texts() -> Option<Vec<String>> {
    CARD.with(|c| {
        let c = c.borrow();
        let card = c.as_ref().filter(|c| c.window.isVisible())?;
        Some(vec![
            card.title.stringValue().to_string(),
            card.site.stringValue().to_string(),
            card.detail.stringValue().to_string(),
        ])
    })
}
