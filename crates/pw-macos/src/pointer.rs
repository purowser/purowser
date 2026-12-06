//! The pointer an agent has in its page: where it is, the path it travels to a target, the press, the wheel.
//!
//! A person's pointer is somewhere on the page all the time. It travels to what they click, the page sees it move
//! (`pointermove`, `mouseover`, CSS `:hover`), a press holds for a moment with its button reported down, and a
//! scroll is a run of wheel steps. An agent's actions have the same parts, sent to its web view as native events:
//! nothing is dispatched from script, nothing takes the user's keyboard or pointer, and no window comes forward.
//!
//! Moves reach a page only while WebKit counts it active (`window::park` sees to that for a parked page) and go
//! in through the view's own entry for a pointer move, with the event as the app's current one. The button a press
//! holds is asked of the system, which never saw our event: `install` answers for it while one is being handed over.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::time::Duration;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, Imp, Sel};
use objc2::{ClassType as _, MainThreadMarker, MainThreadOnly as _, msg_send, sel};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
use objc2_foundation::{NSObjectProtocol as _, NSPoint, NSProcessInfo};
use objc2_web_kit::WKWebView;

/// The system's event behind an AppKit one (`CGEventRef`), as the two frameworks pass it.
#[repr(C)]
struct CGEvent {
    _opaque: [u8; 0],
}

// SAFETY: the system's own name for the type; only ever behind a pointer.
unsafe impl objc2::RefEncode for CGEvent {
    const ENCODING_REF: objc2::Encoding =
        objc2::Encoding::Pointer(&objc2::Encoding::Struct("__CGEvent", &[]));
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSetIntegerValueField(event: *mut c_void, field: u32, value: i64);
    fn CGEventCreateScrollWheelEvent2(
        source: *const c_void,
        units: u32,
        wheel_count: u32,
        wheel1: i32,
        wheel2: i32,
        wheel3: i32,
    ) -> *mut c_void;
    fn CGEventSetLocation(event: *mut c_void, location: NSPoint);
    fn CGEventSetTimestamp(event: *mut c_void, timestamp: u64);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
}

/// `kCGMouseEventDeltaX` / `Y`: how far the pointer came since its last event (a page's `movementX` / `Y`).
const DELTA_X: u32 = 4;
const DELTA_Y: u32 = 5;
/// `kCGScrollEventUnitPixel`.
const PIXELS: u32 = 0;
/// `kCGMouseEventWindowUnderMousePointer` and `…ThatCanHandleThisEvent`.
const WINDOW_UNDER_POINTER: u32 = 91;
const WINDOW_FOR_EVENT: u32 = 92;

thread_local! {
    /// Where each page's pointer is, in CSS pixels of its viewport, by the web view's address.
    static AT: RefCell<HashMap<usize, (f64, f64)>> = RefCell::new(HashMap::new());
    /// The buttons held by the event being handed to a web view right now (a mask); `None`: none of ours is.
    static HANDING: Cell<Option<usize>> = const { Cell::new(None) };
    static NUMBER: Cell<isize> = const { Cell::new(0) };
}

static PRESSED_BUTTONS: std::sync::OnceLock<Imp> = std::sync::OnceLock::new();

extern "C-unwind" fn pressed_buttons(class: &AnyClass, cmd: Sel) -> usize {
    if let Some(mask) = HANDING.with(Cell::get) {
        return mask;
    }
    let system: extern "C-unwind" fn(&AnyClass, Sel) -> usize =
        unsafe { std::mem::transmute(*PRESSED_BUTTONS.get().expect("installed")) };
    system(class, cmd)
}

/// Once, at launch. WebKit fills a mouse event's `buttons` from the system's record of what is held, and the
/// system never saw an agent's press: a page would read a `mousedown` with no button down. While one of our events
/// is being handed to a web view (and only then), the question gets that event's own answer. The user's events are
/// answered by the system, as before.
pub fn install() {
    let class = AnyClass::get(c"NSEvent").expect("AppKit");
    // SAFETY: the class method exists, and the replacement has its signature.
    unsafe {
        let method = objc2::ffi::class_getClassMethod(class, sel!(pressedMouseButtons));
        if method.is_null() {
            return;
        }
        let ours: Imp = std::mem::transmute(pressed_buttons as *const ());
        if let Some(system) = objc2::ffi::method_setImplementation(method.cast_mut(), ours) {
            let _ = PRESSED_BUTTONS.set(system);
        }
    }
}

fn key(wv: &WKWebView) -> usize {
    std::ptr::from_ref(wv) as usize
}

/// The page is gone: its pointer too.
pub fn forget(wv: &WKWebView) {
    // A page dropped as the process ends finds this thread's storage gone already.
    let _ = AT.try_with(|a| a.borrow_mut().remove(&key(wv)));
}

/// Where `wv`'s pointer is. A page nobody pointed at yet has it where a hand resting on a trackpad leaves it: over
/// the page, off its center.
pub fn at(wv: &WKWebView) -> (f64, f64) {
    AT.with(|a| a.borrow().get(&key(wv)).copied())
        .unwrap_or_else(|| {
            let size = wv.bounds().size;
            (size.width * 0.62, size.height * 0.38)
        })
}

/// What a step of the pointer is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// The pointer comes to this point, no button down.
    Move,
    /// The same with the left button held (a drag).
    Drag,
    /// The left button goes down; `1`: a first press, `2`: the second of a double click.
    Down(isize),
    Up(isize),
}

fn event(
    wv: &WKWebView,
    ty: NSEventType,
    x: f64,
    y: f64,
    clicks: isize,
    pressure: f32,
) -> Option<Retained<NSEvent>> {
    let window = wv.window()?;
    let h = wv.bounds().size.height;
    let local = if wv.isFlipped() { (x, y) } else { (x, h - y) };
    let in_window = wv.convertPoint_toView(NSPoint::new(local.0, local.1), None);
    let number = NUMBER.with(|n| n.replace(n.get() + 1));
    NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        ty,
        in_window,
        NSEventModifierFlags::empty(),
        NSProcessInfo::processInfo().systemUptime(),
        window.windowNumber(),
        None,
        number,
        clicks,
        pressure,
    )
}

/// `ev` with the distance the pointer came since its last event, as a real pointer's events carry it.
fn with_distance(ev: Retained<NSEvent>, dx: f64, dy: f64) -> Retained<NSEvent> {
    // SAFETY: the event's own system event, changed before anything else reads it; AppKit makes a new event of it.
    unsafe {
        let cg: *mut CGEvent = msg_send![&*ev, CGEvent];
        if cg.is_null() {
            return ev;
        }
        CGEventSetIntegerValueField(cg.cast(), DELTA_X, dx.round() as i64);
        CGEventSetIntegerValueField(cg.cast(), DELTA_Y, dy.round() as i64);
        let made: Option<Retained<NSEvent>> = msg_send![NSEvent::class(), eventWithCGEvent: cg];
        made.unwrap_or(ev)
    }
}

/// Hands `wv` one step of its pointer at (`x`, `y`) (CSS pixels in the viewport). Main thread.
pub fn step(
    mtm: MainThreadMarker,
    wv: &WKWebView,
    x: f64,
    y: f64,
    step: Step,
) -> Result<(), &'static str> {
    let (ty, clicks, pressure, held) = match step {
        Step::Move => (NSEventType::MouseMoved, 0, 0.0, 0),
        Step::Drag => (NSEventType::LeftMouseDragged, 1, 1.0, 1),
        Step::Down(n) => (NSEventType::LeftMouseDown, n, 1.0, 1),
        Step::Up(n) => (NSEventType::LeftMouseUp, n, 0.0, 0),
    };
    let mut ev = event(wv, ty, x, y, clicks, pressure).ok_or("page is not in a window")?;
    // While an agent's HTML5 drag runs, its pointer moves the drag and its release drops (`native_drag`): the page
    // gets no mouse events then, as under a person's drag.
    if matches!(step, Step::Drag | Step::Up(_))
        && crate::native_drag::pointer(wv, ev.locationInWindow(), matches!(step, Step::Up(_)))
    {
        AT.with(|a| a.borrow_mut().insert(key(wv), (x, y)));
        return Ok(());
    }
    if matches!(step, Step::Move | Step::Drag) {
        let (fx, fy) = at(wv);
        ev = with_distance(ev, x - fx, y - fy);
    }
    crate::native_ui::agent_input();
    HANDING.with(|h| h.set(Some(held)));
    // SAFETY: AppKit's and WebKit's own entries for these events, each checked to exist where it is private.
    unsafe {
        match step {
            Step::Move => {
                let app = NSApplication::sharedApplication(mtm);
                let (current, simulate) = (sel!(_setCurrentEvent:), sel!(_simulateMouseMove:));
                if wv.respondsToSelector(simulate) && app.respondsToSelector(current) {
                    let _: () = msg_send![&*app, _setCurrentEvent: &*ev];
                    let _: () = msg_send![wv, _simulateMouseMove: &*ev];
                    let _: () = msg_send![&*app, _setCurrentEvent: Option::<&NSEvent>::None];
                } else {
                    let _: () = msg_send![wv, mouseMoved: &*ev];
                }
            }
            Step::Drag => {
                let _: () = msg_send![wv, mouseDragged: &*ev];
            }
            Step::Down(_) => {
                // A press into an agent's page before its load has finished gives it the keyboard, as a person's
                // click does.
                crate::window::agent_focus(wv);
                let _: () = msg_send![wv, mouseDown: &*ev];
            }
            Step::Up(_) => {
                let _: () = msg_send![wv, mouseUp: &*ev];
            }
        }
    }
    HANDING.with(|h| h.set(None));
    AT.with(|a| a.borrow_mut().insert(key(wv), (x, y)));
    Ok(())
}

/// Hands `wv` one wheel step at (`x`, `y`): the content under that point scrolls by (`dx`, `dy`) CSS pixels, the
/// page or a list inside it, as under a person's pointer. Main thread.
pub fn wheel(wv: &WKWebView, x: f64, y: f64, dx: f64, dy: f64) -> Result<(), &'static str> {
    let window = wv.window().ok_or("page is not in a window")?;
    let h = wv.bounds().size.height;
    let local = if wv.isFlipped() { (x, y) } else { (x, h - y) };
    let in_window = wv.convertPoint_toView(NSPoint::new(local.0, local.1), None);
    let frame = window.frame();
    // The system's events count from the top of the first screen.
    let top = objc2_app_kit::NSScreen::screens(window.mtm())
        .firstObject()
        .map_or(0.0, |s| s.frame().size.height);
    crate::native_ui::agent_input();
    // SAFETY: a system scroll event of our own making, released here; AppKit keeps what it needs of it.
    unsafe {
        // A wheel turned towards the user scrolls the content down: the system's sign is the opposite of the page's.
        let cg = CGEventCreateScrollWheelEvent2(
            std::ptr::null(),
            PIXELS,
            2,
            (-dy).round() as i32,
            (-dx).round() as i32,
            0,
        );
        if cg.is_null() {
            return Err("could not create a scroll event");
        }
        CGEventSetLocation(
            cg,
            NSPoint::new(
                frame.origin.x + in_window.x,
                top - (frame.origin.y + in_window.y),
            ),
        );
        // When it happened (nanoseconds since the Mac started, as the system counts an event's time): a page reads
        // an event's time, and one made here would otherwise say the Mac had just started.
        CGEventSetTimestamp(
            cg,
            (NSProcessInfo::processInfo().systemUptime() * 1e9) as u64,
        );
        // The window under the pointer, and the one that takes the event.
        CGEventSetIntegerValueField(cg, WINDOW_UNDER_POINTER, window.windowNumber() as i64);
        CGEventSetIntegerValueField(cg, WINDOW_FOR_EVENT, window.windowNumber() as i64);
        let made: Option<Retained<NSEvent>> =
            msg_send![NSEvent::class(), eventWithCGEvent: cg.cast::<CGEvent>()];
        CFRelease(cg);
        let ev = made.ok_or("could not create a scroll event")?;
        // The event knows no window: the same event as this window would have received it.
        let relative = sel!(_eventRelativeToWindow:);
        let ev: Retained<NSEvent> = if ev.respondsToSelector(relative) {
            let placed: Option<Retained<NSEvent>> =
                msg_send![&*ev, _eventRelativeToWindow: &*window];
            placed.unwrap_or(ev)
        } else {
            ev
        };
        let _: () = msg_send![wv, scrollWheel: &*ev];
    }
    AT.with(|a| a.borrow_mut().insert(key(wv), (x, y)));
    Ok(())
}

/// How quick an agent's hand is: the gaps between the events of its actions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace {
    /// Points on the pointer's way to a target, the fewest and the most.
    pub move_steps: (u32, u32),
    /// About how far apart they lie, in CSS pixels: a longer way has more of them.
    pub stride: f64,
    /// Between two of them.
    pub move_gap: Duration,
    /// Between the pointer arriving at a target and pressing: a hand rests there a moment first.
    pub aim: (Duration, Duration),
    /// How long a press holds its button, the shortest and the longest.
    pub hold: (Duration, Duration),
    /// Between a key going down and coming up.
    pub key_dwell: (Duration, Duration),
    /// From one key going down to the next going down.
    pub key_gap: (Duration, Duration),
    /// Whether a key held longer than the way to the next may still be down when the next goes down (two at most),
    /// as under a quick hand: holds as long as a person's without typing slower.
    pub rollover: bool,
    /// Between two wheel steps.
    pub wheel_gap: Duration,
    /// From the press that opens a list's menu to the pick: a hand going down the menu to its item.
    pub menu: (Duration, Duration),
}

impl Pace {
    /// Nothing waits: the events of an action back to back, the pointer in one step. For runs that measure the
    /// browser, not a site.
    pub const INSTANT: Self = Self {
        move_steps: (1, 1),
        stride: f64::MAX,
        move_gap: Duration::ZERO,
        aim: (Duration::ZERO, Duration::ZERO),
        hold: (Duration::ZERO, Duration::ZERO),
        key_dwell: (Duration::ZERO, Duration::ZERO),
        key_gap: (Duration::ZERO, Duration::ZERO),
        rollover: false,
        wheel_gap: Duration::ZERO,
        menu: (Duration::ZERO, Duration::ZERO),
    };
    /// A quick hand: every part of an action is there and takes a time a practised hand takes, at its short end.
    pub const QUICK: Self = Self {
        move_steps: (3, 14),
        stride: 40.0,
        move_gap: Duration::from_millis(7),
        aim: (Duration::from_millis(12), Duration::from_millis(30)),
        hold: (Duration::from_millis(40), Duration::from_millis(68)),
        // As long as a person's in Safari (median 80 to 100 ms, from 40 to 180): longer than the way to the next
        // key at this pace, so the keys overlap (`rollover`) rather than slow down.
        key_dwell: (Duration::from_millis(55), Duration::from_millis(115)),
        key_gap: (Duration::from_millis(62), Duration::from_millis(98)),
        rollover: true,
        wheel_gap: Duration::from_millis(9),
        menu: (Duration::from_millis(320), Duration::from_millis(560)),
    };
    /// A person's pace: a pointer that takes a third of a second to arrive, presses near a tenth, keys a few a second.
    pub const PERSON: Self = Self {
        move_steps: (12, 60),
        stride: 13.0,
        move_gap: Duration::from_millis(9),
        aim: (Duration::from_millis(90), Duration::from_millis(220)),
        hold: (Duration::from_millis(70), Duration::from_millis(150)),
        key_dwell: (Duration::from_millis(60), Duration::from_millis(120)),
        key_gap: (Duration::from_millis(70), Duration::from_millis(210)),
        rollover: false,
        wheel_gap: Duration::from_millis(14),
        menu: (Duration::from_millis(700), Duration::from_millis(1600)),
    };
}

impl Pace {
    /// The pace of that name: `instant`, `quick` or `person`.
    pub fn named(name: &str) -> Option<Self> {
        match name {
            "instant" => Some(Self::INSTANT),
            "quick" => Some(Self::QUICK),
            "person" => Some(Self::PERSON),
            _ => None,
        }
    }
}

thread_local! {
    /// The pace of the call this thread is running, where its agent asked for one (`for_call`).
    static CALL: Cell<Option<Pace>> = const { Cell::new(None) };
}

/// Agents that asked for a pace of their own when they connected (`hello`), by id.
static AGENTS: std::sync::Mutex<Option<std::collections::HashMap<String, Pace>>> =
    std::sync::Mutex::new(None);

/// An agent's own pace: set with `Some`, forgotten with `None` (its last connection closed).
pub fn set_agent(agent: &str, pace: Option<Pace>) {
    if let Ok(mut agents) = AGENTS.lock() {
        let agents = agents.get_or_insert_with(Default::default);
        match pace {
            Some(pace) => agents.insert(agent.to_owned(), pace),
            None => agents.remove(agent),
        };
    }
}

/// While the answer lives, `pace()` on this thread is `agent`'s own, if it asked for one: held for the length of
/// one call of that agent.
pub fn for_call(agent: &str) -> ForCall {
    let own = AGENTS
        .lock()
        .ok()
        .and_then(|agents| agents.as_ref().and_then(|a| a.get(agent).copied()));
    ForCall(CALL.replace(own))
}

/// See `for_call`: puts back what was there before (a script's call runs inside its agent's).
pub struct ForCall(Option<Pace>);

impl Drop for ForCall {
    fn drop(&mut self) {
        CALL.set(self.0);
    }
}

/// The pace of an agent's input: the one its agent asked for when it connected (`hello`'s `pace`), else the
/// browser's (`PUROWSER_PACE`: `instant`, `quick` (the default) or `person`).
pub fn pace() -> Pace {
    static PACE: std::sync::LazyLock<Pace> = std::sync::LazyLock::new(|| {
        std::env::var("PUROWSER_PACE")
            .ok()
            .and_then(|name| Pace::named(&name))
            .unwrap_or(Pace::QUICK)
    });
    if let Some(own) = CALL.get() {
        return own;
    }
    *PACE
}

/// A number in `0..1` that differs from call to call: gaps and paths that repeat exactly are a machine's.
pub fn vary() -> f64 {
    thread_local! {
        static SEED: Cell<u64> = const { Cell::new(0) };
    }
    SEED.with(|s| {
        let mut x = s.get();
        if x == 0 {
            x = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0x9E37_79B9_7F4A_7C15, |d| d.as_nanos() as u64)
                | 1;
        }
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.set(x);
        (x >> 11) as f64 / (1u64 << 53) as f64
    })
}

/// A time between `range`'s ends.
pub fn between(range: (Duration, Duration)) -> Duration {
    let (lo, hi) = (range.0.as_secs_f64(), range.1.as_secs_f64());
    Duration::from_secs_f64(lo + (hi - lo).max(0.0) * vary())
}

/// The points a pointer passes on its way from `from` to `to`, the last one `to` itself: more of them for a longer
/// way, close together at both ends and wide apart in the middle, on a line that bows a little to one side (`bow`
/// in `-1..1`), as a hand's does.
pub fn path(from: (f64, f64), to: (f64, f64), pace: &Pace, bow: f64) -> Vec<(f64, f64)> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let distance = dx.hypot(dy);
    if distance < 1.0 || pace.move_steps.1 <= 1 {
        return vec![to];
    }
    let (least, most) = (pace.move_steps.0.max(2), pace.move_steps.1.max(2));
    let steps = ((distance / pace.stride).round() as u32).clamp(least, most);
    // At a right angle to the way, at most a twentieth of it.
    let (nx, ny) = (-dy / distance, dx / distance);
    let reach = distance * 0.05 * bow.clamp(-1.0, 1.0);
    (1..=steps)
        .map(|i| {
            if i == steps {
                return to;
            }
            let t = f64::from(i) / f64::from(steps);
            let eased = t * t * (3.0 - 2.0 * t);
            let side = reach * (std::f64::consts::PI * t).sin();
            (
                from.0 + dx * eased + nx * side,
                from.1 + dy * eased + ny * side,
            )
        })
        .collect()
}

/// A scroll of `distance` CSS pixels as the wheel steps two fingers on a trackpad make: a pixel or two, a fast rise,
/// a moment at full speed, then a long fade as the scroll coasts down to a few pixels a step and the last ones a
/// pixel each. They add up to `distance` exactly. No step goes faster than a quick flick's: a long scroll takes more
/// of them. The fade costs a scroll a few steps more than a plain hump did (a few tens of milliseconds at `quick`).
pub fn wheel_steps(distance: f64, pace: &Pace) -> Vec<f64> {
    wheel_shape(distance, pace, &mut vary)
}

fn wheel_shape(distance: f64, pace: &Pace, rnd: &mut dyn FnMut() -> f64) -> Vec<f64> {
    let whole = distance.round();
    if whole == 0.0 {
        return Vec::new();
    }
    if pace.wheel_gap.is_zero() {
        return vec![whole];
    }
    let size = whole.abs();
    if size <= 4.0 {
        return vec![1.0_f64.copysign(whole); size as usize];
    }
    // A short scroll still rises and fades over a few steps (one jump of most of it is no finger's).
    let least = if size >= 60.0 {
        6
    } else if size >= 20.0 {
        5
    } else {
        3
    };
    let count = ((size / 38.0).ceil() as usize).clamp(least, 24);
    // The first touch moves a pixel or two; the last steps of a long one are a pixel each.
    let first = if rnd() < 0.4 { 2.0 } else { 1.0 };
    let tail: Vec<f64> = if size >= 60.0 {
        if rnd() < 0.5 {
            vec![2.0, 1.0, 1.0]
        } else {
            vec![1.0, 1.0]
        }
    } else {
        Vec::new()
    };
    let main = size - first - tail.iter().sum::<f64>();
    // Each later step's share: the rise, full speed, the fade at least twice as long as the rise, coasting down to
    // about four pixels a step wherever full speed was (found in two passes).
    let plan = |count: usize| -> Vec<f64> {
        let mut rise: Vec<f64> = match count {
            3 => vec![],
            4 | 5 => vec![0.6],
            6 | 7 => vec![0.35, 0.8],
            _ => vec![0.12, 0.45, 0.85],
        };
        rise.extend(std::iter::repeat_n(
            1.0,
            1 + usize::from(count >= 12) + usize::from(count >= 24),
        ));
        let fade = count
            .saturating_sub(1 + rise.len())
            .max(2 * rise.len())
            .max(1);
        let faded = |end: f64| -> Vec<f64> {
            let ratio = end.powf(1.0 / fade as f64);
            let mut all = rise.clone();
            let mut w = 1.0;
            for _ in 0..fade {
                w *= ratio;
                all.push(w);
            }
            all
        };
        let peak = main / faded(0.06).iter().sum::<f64>();
        faded((4.0 / peak).clamp(0.01, 0.2))
    };
    // A long scroll takes more steps rather than faster ones: a fast flick's steps reach about this.
    const FASTEST: f64 = 160.0;
    let mut count = count;
    let mut shares = plan(count);
    while count < 40 && main / shares.iter().sum::<f64>() > FASTEST {
        count += 2;
        shares = plan(count);
    }
    for s in shares.iter_mut() {
        *s *= 0.96 + 0.08 * rnd();
    }
    let total: f64 = shares.iter().sum();
    let mut steps: Vec<f64> = shares.iter().map(|s| (main * s / total).floor()).collect();
    // What rounding left goes to the fastest steps.
    let mut left = main - steps.iter().sum::<f64>();
    let fastest = shares
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(i, _)| i);
    let (mut i, n) = (fastest, steps.len());
    while left >= 1.0 {
        steps[i % n] += 1.0;
        left -= 1.0;
        i += 1;
    }
    std::iter::once(first)
        .chain(steps.into_iter().filter(|s| *s >= 1.0))
        .chain(tail)
        .map(|s| s.copysign(whole))
        .collect()
}

/// The farthest one stroke of the fingers goes with no step faster than a quick flick's (40 steps).
pub const STROKE: f64 = 2000.0;

/// A scroll by (`dx`, `dy`) as strokes of the fingers, each at most `STROKE` long (a long scroll is a few strokes,
/// the fingers lifting and coming back between them), each stroke's steps as `wheel_gesture` makes them.
pub fn wheel_strokes(dx: f64, dy: f64, pace: &Pace) -> Vec<Vec<(f64, f64)>> {
    let longest = dx.abs().max(dy.abs()).round();
    let n = if pace.wheel_gap.is_zero() || longest <= STROKE {
        1
    } else {
        (longest / STROKE).ceil() as usize
    };
    let piece = |total: f64, i: usize| -> f64 {
        let each = (total / n as f64).trunc();
        if i + 1 == n {
            total.round() - each * (n - 1) as f64
        } else {
            each
        }
    };
    (0..n)
        .map(|i| {
            let (px, py) = (piece(dx, i), piece(dy, i));
            let mut g = wheel_gesture(px, py, pace);
            // The fingers drift sideways on the first stroke only: two pixels in all, which nothing waits for.
            if i > 0 {
                for step in &mut g {
                    if px == 0.0 {
                        step.0 = 0.0;
                    }
                    if py == 0.0 {
                        step.1 = 0.0;
                    }
                }
            }
            g
        })
        .filter(|g| !g.is_empty())
        .collect()
}

/// The steps of a scroll by (`dx`, `dy`): both ways at once when both are asked for; otherwise the other way drifts
/// by a pixel now and then early on, as fingers do (at most two in all, which nothing waits for).
pub fn wheel_gesture(dx: f64, dy: f64, pace: &Pace) -> Vec<(f64, f64)> {
    let (ys, xs) = (wheel_steps(dy, pace), wheel_steps(dx, pace));
    let n = ys.len().max(xs.len());
    let mut steps: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            (
                xs.get(i).copied().unwrap_or(0.0),
                ys.get(i).copied().unwrap_or(0.0),
            )
        })
        .collect();
    if !pace.wheel_gap.is_zero() && n >= 4 && (xs.is_empty() || ys.is_empty()) && vary() < 0.5 {
        let sign = if vary() < 0.5 { -1.0 } else { 1.0 };
        let drifts = 1 + usize::from(vary() < 0.5);
        for k in 0..drifts {
            let at = (1 + k * 2 + (vary() * 2.0) as usize).min(n - 1);
            if xs.is_empty() {
                steps[at].0 = sign;
            } else {
                steps[at].1 = sign;
            }
        }
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_ends_at_its_target_and_never_jumps() {
        let p = path((10.0, 10.0), (610.0, 410.0), &Pace::QUICK, 0.7);
        assert_eq!(*p.last().unwrap(), (610.0, 410.0));
        assert!(p.len() >= 5 && p.len() <= 22, "{}", p.len());
        let mut last = (10.0, 10.0);
        let whole = 600.0_f64.hypot(400.0);
        for point in &p {
            let hop = (point.0 - last.0).hypot(point.1 - last.1);
            assert!(hop < whole * 0.45, "a hop of {hop}");
            last = *point;
        }
    }

    #[test]
    fn a_short_way_is_one_step_and_instant_is_always_one() {
        assert_eq!(
            path((5.0, 5.0), (5.4, 5.2), &Pace::PERSON, 1.0),
            vec![(5.4, 5.2)]
        );
        assert_eq!(
            path((0.0, 0.0), (900.0, 0.0), &Pace::INSTANT, 0.0),
            vec![(900.0, 0.0)]
        );
    }

    #[test]
    fn a_longer_way_has_more_points_at_a_persons_pace() {
        let near = path((0.0, 0.0), (120.0, 0.0), &Pace::PERSON, 0.0).len();
        let far = path((0.0, 0.0), (1200.0, 0.0), &Pace::PERSON, 0.0).len();
        assert!(far > near, "{far} against {near}");
    }

    #[test]
    fn wheel_steps_add_up_to_the_distance() {
        for distance in [500.0, -500.0, 37.0, -3.0, 1900.0, 1.0] {
            let steps = wheel_steps(distance, &Pace::QUICK);
            assert_eq!(steps.iter().sum::<f64>(), distance, "{steps:?}");
            assert!(
                steps
                    .iter()
                    .all(|s| s.signum() == distance.signum() && s.abs() >= 1.0)
            );
        }
        assert!(wheel_steps(0.2, &Pace::QUICK).is_empty());
        assert_eq!(wheel_steps(640.0, &Pace::INSTANT), vec![640.0]);
    }

    #[test]
    fn a_trackpads_wheel_rises_fast_and_fades_long() {
        let mut seed = 0.0_f64;
        let mut rnd = move || {
            seed = (seed + 0.618_034) % 1.0;
            seed
        };
        for distance in [80.0, 500.0, 900.0, 1900.0, -700.0] {
            let steps = wheel_shape(distance, &Pace::QUICK, &mut rnd);
            assert_eq!(steps.iter().sum::<f64>(), distance, "{steps:?}");
            let size: Vec<f64> = steps.iter().map(|s| s.abs()).collect();
            let peak = size
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap()
                .0;
            assert!(size[0] <= 2.0, "a touch first: {steps:?}");
            assert!(peak <= size.len() / 3, "full speed early: {steps:?}");
            assert!(*size.last().unwrap() <= 2.0, "coasts to a stop: {steps:?}");
            // The fade is longer than the rise.
            assert!(size.len() - peak > peak * 2, "{steps:?}");
            // The fade coasts: no cliff from full speed to the last pixels.
            for pair in size[peak..].windows(2) {
                assert!(pair[1] >= pair[0] * 0.5 - 2.0, "{steps:?}");
            }
            assert!(size.len() <= 44, "{} steps", size.len());
            assert!(
                size.iter().all(|s| *s <= 170.0) || size.len() > 40,
                "no step faster than a flick: {steps:?}"
            );
        }
    }

    #[test]
    fn a_gesture_drifts_a_pixel_or_two_at_most() {
        for _ in 0..200 {
            let g = wheel_gesture(0.0, 600.0, &Pace::QUICK);
            let drift: f64 = g.iter().map(|s| s.0).sum();
            assert!(
                drift.abs() <= 2.0 && g.iter().all(|s| s.0.abs() <= 1.0),
                "{g:?}"
            );
            assert_eq!(g.iter().map(|s| s.1).sum::<f64>(), 600.0);
        }
        let both = wheel_gesture(300.0, 200.0, &Pace::QUICK);
        assert_eq!(both.iter().map(|s| s.0).sum::<f64>(), 300.0);
        assert_eq!(both.iter().map(|s| s.1).sum::<f64>(), 200.0);
        assert!(
            both[1].0 != 0.0 && both[1].1 != 0.0,
            "both ways at once: {both:?}"
        );
        assert_eq!(
            wheel_gesture(0.0, 640.0, &Pace::INSTANT),
            vec![(0.0, 640.0)]
        );
    }

    #[test]
    fn a_long_scroll_is_a_few_strokes_none_faster_than_a_flick() {
        for (dx, dy) in [
            (0.0, 3000.0),
            (0.0, -6000.0),
            (2500.0, 900.0),
            (0.0, 2000.0),
        ] {
            let strokes = wheel_strokes(dx, dy, &Pace::QUICK);
            let sum = |f: fn(&(f64, f64)) -> f64| -> f64 { strokes.iter().flatten().map(f).sum() };
            assert!((sum(|s| s.1) - dy).abs() <= 2.0, "{dy}: {strokes:?}");
            assert!((sum(|s| s.0) - dx).abs() <= 2.0, "{dx}: {strokes:?}");
            assert!(
                strokes
                    .iter()
                    .flatten()
                    .all(|s| s.0.abs() <= 170.0 && s.1.abs() <= 170.0),
                "{strokes:?}"
            );
            assert_eq!(
                strokes.len(),
                (dx.abs().max(dy.abs()) / STROKE).ceil() as usize
            );
        }
        assert_eq!(
            wheel_strokes(0.0, 9000.0, &Pace::INSTANT),
            vec![vec![(0.0, 9000.0)]]
        );
    }

    #[test]
    fn an_agents_own_pace_holds_for_its_call() {
        assert_eq!(Pace::named("instant"), Some(Pace::INSTANT));
        assert_eq!(Pace::named("fast"), None);
        let browsers = pace();
        set_agent("pace-test-agent", Some(Pace::PERSON));
        {
            let _call = for_call("pace-test-agent");
            assert_eq!(pace(), Pace::PERSON);
            {
                // Another agent's call on the same thread (a script's): the browser's pace, then back.
                let _inner = for_call("pace-test-other");
                assert_eq!(pace(), browsers);
            }
            assert_eq!(pace(), Pace::PERSON);
        }
        assert_eq!(pace(), browsers);
        set_agent("pace-test-agent", None);
        let _call = for_call("pace-test-agent");
        assert_eq!(pace(), browsers);
    }

    #[test]
    fn gaps_stay_in_their_range() {
        for _ in 0..200 {
            let d = between(Pace::QUICK.hold);
            assert!(d >= Pace::QUICK.hold.0 && d <= Pace::QUICK.hold.1);
            let v = vary();
            assert!((0.0..1.0).contains(&v));
        }
    }
}
