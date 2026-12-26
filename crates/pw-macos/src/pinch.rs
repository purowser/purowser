//! A trackpad pinch on the user's pages, scaled by the browser (when the user turned the pinch on in Settings).
//!
//! WebKit's own pinch stays off (`allowsMagnification` is never set): it starts a pinch from the last scale it
//! committed, and the end of a pinch past its range is animated for a quarter of a second before it is committed, so
//! a pinch begun in that time starts from the scale before it and the page jumps; while a pinch runs it draws the
//! page moved, put back only when the end is committed; and it applies the end event's own step, often a large one,
//! at once.
//!
//! With WebKit's pinch off, WebKit still gives every pinch event to the page first (a map zooms itself), and the
//! events the page doesn't use come back to the web view (`_gestureEventWasNotHandledByWebCore:`). Those are
//! handled here:
//! - a pinch starts from the scale the page has at its begin (after Actual Size, a navigation, back or forward);
//! - each step multiplies a target, as WebKit's pinch does (a step out boosted), held between the page's normal size
//!   and three times it, so the page never goes under its normal size; the end event's own step is left out (the
//!   page stays where the fingers left it);
//! - one scale is set at a time, the latest target only, and the next once the page has drawn the last (two of its
//!   animation frames later, asked in the browser's own script world, which the page can't see): a page that takes
//!   long to lay itself out gets fewer, larger steps, never a queue of them, and a frame of its own between them
//!   (answering at once to WebKit's word that an update was shown left a very large page more of its frames over
//!   100 ms while pinching: 211 and 164 against 34 and 40, in two runs of the same recorded pinches);
//! - the content under the fingers stays where it is (on a PDF too, which takes the point differently).
//!
//! Only a page of the user's own that no agent holds (never an agent's page, nor one lent to an agent).

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use objc2::rc::{Retained, Weak};
use objc2::{msg_send, sel};
use objc2_app_kit::{NSEvent, NSEventPhase, NSEventType};
use objc2_foundation::{NSPoint, NSString};
use objc2_web_kit::WKWebView;

/// The page's normal size and the most a pinch magnifies it (WebKit's own pinch has the same range).
const MIN: f64 = 1.0;
const MAX: f64 = 3.0;
/// WebKit's pinch makes a step out larger than a step in by this much; the same here, so a pinch feels as it did.
const OUT_GAIN: f64 = 1.6;
/// A page that hasn't answered it drew a scale by then (busy, hidden, its process gone) no longer holds the next.
const DRAWN_WAIT: Duration = Duration::from_millis(500);
/// Answers once the page has drawn: the first animation frame comes before the paint with the new scale.
const DRAWN: &str =
    "await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));";

#[derive(Default)]
struct Pinch {
    /// The current gesture is scaled here (decided at its begin).
    on: bool,
    /// The scale the fingers ask for.
    target: f64,
    /// The scale last set (what the page's process has, or will have once it takes the one set).
    applied: f64,
    /// Where the fingers were at the begin, in the view (top-left origin: the view is flipped).
    anchor: NSPoint,
    /// A scale was set and the page hasn't drawn it yet.
    drawing: bool,
    /// Tells a set's own report from an older set's.
    generation: u64,
}

thread_local! {
    static PINCHES: RefCell<HashMap<usize, Pinch>> = RefCell::new(HashMap::new());
}

fn key(webview: &WKWebView) -> usize {
    std::ptr::from_ref(webview) as usize
}

fn with<R>(webview: &WKWebView, f: impl FnOnce(&mut Pinch) -> R) -> R {
    PINCHES.with(|p| f(p.borrow_mut().entry(key(webview)).or_default()))
}

/// A gesture event the page didn't use, from `webview`. True when it was handled here.
pub fn unhandled(webview: &WKWebView, event: &NSEvent) -> bool {
    if event.r#type() != NSEventType::Magnify {
        return false;
    }
    let phase = event.phase();
    if phase.contains(NSEventPhase::Began) {
        let on = crate::app::pinch_zoom() && crate::net::users_own_view(key(webview));
        let now = unsafe { webview.magnification() };
        let anchor = webview.convertPoint_fromView(event.locationInWindow(), None);
        with(webview, |p| {
            p.on = on;
            // From the scale the page has, unless one of the last pinch is still being drawn.
            if !p.drawing {
                p.applied = now;
                p.target = now.clamp(MIN, MAX);
            }
            p.anchor = anchor;
        });
        return on;
    }
    let ending = phase.contains(NSEventPhase::Ended) || phase.contains(NSEventPhase::Cancelled);
    let d = event.magnification();
    let (ours, moved) = with(webview, |p| {
        if !p.on {
            return (false, false);
        }
        let mut moved = false;
        if !ending && d.is_finite() && d != 0.0 {
            let gain = if d < 0.0 { OUT_GAIN } else { 1.0 };
            let next = (p.target * (1.0 + gain * d)).clamp(MIN, MAX);
            moved = next != p.target;
            p.target = next;
        }
        if ending {
            p.on = false;
        }
        (true, moved)
    });
    if moved {
        apply(webview);
    }
    ours
}

/// Sets the latest target, unless the page is still drawing the last one set.
fn apply(webview: &WKWebView) {
    let Some((from, to, anchor, generation)) = with(webview, |p| {
        if p.drawing || (p.target - p.applied).abs() < 1e-4 {
            return None;
        }
        p.drawing = true;
        p.generation += 1;
        let from = p.applied;
        p.applied = p.target;
        Some((from, p.target, p.anchor, p.generation))
    }) else {
        return;
    };
    set(webview, from, to, anchor);
    let weak = Weak::from(webview);
    let answered = weak.clone();
    crate::page::call_isolated_on(webview, None, DRAWN, move |answer| match answer {
        Ok(_) => drawn(&answered, generation),
        // No script runs in this page (a site that turns them off): WebKit's word that an update was shown.
        Err(_) => after_shown(&answered, generation),
    });
    // On the main thread's run loop (the view lives there).
    let late = block2::RcBlock::new(move |_: std::ptr::NonNull<objc2_foundation::NSTimer>| {
        drawn(&weak, generation)
    });
    unsafe {
        objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_repeats_block(
            DRAWN_WAIT.as_secs_f64(),
            false,
            &late,
        );
    }
}

/// The next target once WebKit has shown an update of the page (without its call, once `DRAWN_WAIT` is up).
fn after_shown(webview: &Weak<WKWebView>, generation: u64) {
    let Some(webview) = webview.load() else {
        return;
    };
    let can: bool =
        unsafe { msg_send![&*webview, respondsToSelector: sel!(_doAfterNextPresentationUpdate:)] };
    if !can {
        return;
    }
    let weak = Weak::from(&*webview);
    let block = block2::RcBlock::new(move || drawn(&weak, generation));
    let _: () = unsafe { msg_send![&*webview, _doAfterNextPresentationUpdate: &*block] };
}

/// The page drew the scale set as `generation` (or gave no word in time): the next target, if there is one.
fn drawn(webview: &Weak<WKWebView>, generation: u64) {
    let Some(webview) = webview.load() else {
        return;
    };
    let next = with(&webview, |p| {
        let mine = p.drawing && p.generation == generation;
        if mine {
            p.drawing = false;
        }
        mine
    });
    if next {
        apply(&webview);
    }
}

/// Scales the page from `from` to `to`, keeping the content under `anchor` (a point in the view) where it is.
/// `setMagnification:centeredAtPoint:` doesn't keep its point in place: the page's process turns the point into
/// (scroll − point) × (to / from) and takes that as the new scroll position, so the point that keeps the content
/// under `anchor` is anchor × (from / to − 1). A PDF takes it as the point to keep (its own scrolling, none of the
/// page's): there the point is −anchor × (from / to).
fn set(webview: &WKWebView, from: f64, to: f64, anchor: NSPoint) {
    let k = match (from > 0.0 && to > 0.0, is_pdf(webview)) {
        (false, _) => 0.0,
        (true, false) => from / to - 1.0,
        (true, true) => -from / to,
    };
    let point = NSPoint::new(anchor.x * k, anchor.y * k);
    unsafe { webview.setMagnification_centeredAtPoint(to, point) };
}

/// Whether the page shown is a PDF (WebKit's own word where it has one, else the document's type).
pub fn is_pdf(webview: &WKWebView) -> bool {
    let says: bool = unsafe { msg_send![webview, respondsToSelector: sel!(_isDisplayingPDF)] };
    if says {
        return unsafe { msg_send![webview, _isDisplayingPDF] };
    }
    let has: bool = unsafe { msg_send![webview, respondsToSelector: sel!(_MIMEType)] };
    if !has {
        return false;
    }
    let mime: Option<Retained<NSString>> = unsafe { msg_send![webview, _MIMEType] };
    mime.is_some_and(|m| m.to_string().eq_ignore_ascii_case("application/pdf"))
}

/// Back to the page's normal size (Actual Size; the pinch turned off), around the view's middle. A pinch going on
/// stops.
pub fn reset(webview: &WKWebView) {
    let from = unsafe { webview.magnification() };
    with(webview, |p| {
        p.on = false;
        p.drawing = false;
        p.generation += 1;
        p.target = MIN;
        p.applied = MIN;
    });
    if (from - MIN).abs() > 1e-6 {
        let b = webview.bounds();
        set(
            webview,
            from,
            MIN,
            NSPoint::new(b.size.width / 2.0, b.size.height / 2.0),
        );
    }
}

/// The page is gone: what was kept about its pinch goes.
pub fn forget(webview: &WKWebView) {
    let _ = PINCHES.try_with(|p| p.borrow_mut().remove(&key(webview)));
}
