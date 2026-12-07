//! An HTML5 drag an agent makes (a draggable element, a link, a picture, selected text). WebKit starts a page's drag
//! by handing it to the system, which then follows the user's real pointer. For an agent's drag the web view keeps
//! it instead (`PWWebView`'s `dragImage:…`): the drag runs here, on the main thread's turns (a timer, nothing waits
//! inside WebKit), with a dragging info of our own; the agent's pointer steps become the drag's moves and its release
//! the drop, and the page gets what WebKit makes of them, as in a person's drag (`dragstart`, `drag` / `dragover`,
//! `dragenter` / `dragleave`, `drop`, `dragend`, and no `mouseup`). The drag's data leaves the shared drag pasteboard
//! for one of its own at once; nothing shows on screen, and the user's pointer and drags are left alone.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{NSImage, NSPasteboard, NSView};
use objc2_foundation::{NSData, NSPoint, NSString, NSTimer};

pub struct InfoIvars {
    /// Where the drag is, in the window's coordinates.
    location: Cell<NSPoint>,
    pasteboard: Retained<NSPasteboard>,
    source: Retained<NSView>,
    mask: usize,
    image: Option<Retained<NSImage>>,
    image_at: NSPoint,
    sequence: isize,
    valid: Cell<isize>,
    formation: Cell<isize>,
}

define_class!(
    /// What the destination asks of a drag (`NSDraggingInfo`), answered for a drag run here.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWDraggingInfo"]
    #[ivars = InfoIvars]
    struct DraggingInfo;

    impl DraggingInfo {
        #[unsafe(method(draggingLocation))]
        fn location(&self) -> NSPoint {
            self.ivars().location.get()
        }

        #[unsafe(method_id(draggingPasteboard))]
        fn pasteboard(&self) -> Retained<NSPasteboard> {
            self.ivars().pasteboard.clone()
        }

        #[unsafe(method(draggingSourceOperationMask))]
        fn mask(&self) -> usize {
            self.ivars().mask
        }

        #[unsafe(method_id(draggingSource))]
        fn source(&self) -> Option<Retained<NSView>> {
            Some(self.ivars().source.clone())
        }

        #[unsafe(method_id(draggingDestinationWindow))]
        fn window(&self) -> Option<Retained<objc2_app_kit::NSWindow>> {
            self.ivars().source.window()
        }

        #[unsafe(method(draggedImageLocation))]
        fn image_location(&self) -> NSPoint {
            self.ivars().image_at
        }

        #[unsafe(method_id(draggedImage))]
        fn image(&self) -> Option<Retained<NSImage>> {
            self.ivars().image.clone()
        }

        #[unsafe(method(draggingSequenceNumber))]
        fn sequence(&self) -> isize {
            self.ivars().sequence
        }

        #[unsafe(method(numberOfValidItemsForDrop))]
        fn valid(&self) -> isize {
            self.ivars().valid.get()
        }

        #[unsafe(method(setNumberOfValidItemsForDrop:))]
        fn set_valid(&self, n: isize) {
            self.ivars().valid.set(n);
        }

        #[unsafe(method(draggingFormation))]
        fn formation(&self) -> isize {
            self.ivars().formation.get()
        }

        #[unsafe(method(setDraggingFormation:))]
        fn set_formation(&self, f: isize) {
            self.ivars().formation.set(f);
        }

        #[unsafe(method(animatesToDestination))]
        fn animates(&self) -> bool {
            false
        }

        #[unsafe(method(setAnimatesToDestination:))]
        fn set_animates(&self, _on: bool) {}

        #[unsafe(method(slideDraggedImageTo:))]
        fn slide(&self, _to: NSPoint) {}

        #[unsafe(method(springLoadingHighlight))]
        fn spring(&self) -> isize {
            0
        }

        #[unsafe(method(resetSpringLoading))]
        fn reset_spring(&self) {}

        #[unsafe(method(enumerateDraggingItemsWithOptions:forView:classes:searchOptions:usingBlock:))]
        fn enumerate(
            &self,
            _options: usize,
            _view: *mut AnyObject,
            _classes: *mut AnyObject,
            _search: *mut AnyObject,
            _block: *mut AnyObject,
        ) {
        }

        #[unsafe(method_id(namesOfPromisedFilesDroppedAtDestination:))]
        fn promised(&self, _at: *mut AnyObject) -> Option<Retained<AnyObject>> {
            None
        }
    }
);

/// What the agent's pointer does while its drag runs (window coordinates).
#[derive(Debug, Clone, Copy)]
enum Move {
    To(NSPoint),
    Drop(NSPoint),
}

struct Running {
    view: Retained<NSView>,
    info: Retained<DraggingInfo>,
    /// The destination has been told the drag entered (on the first turn, never inside WebKit's own call).
    entered: bool,
    op: usize,
    timer: Retained<NSTimer>,
    last_update: Instant,
    deadline: Instant,
}

/// An agent's drag on a web view: expected, then running, then over.
struct Session {
    moves: VecDeque<Move>,
    running: Option<Running>,
    started: bool,
    ended: Option<usize>,
    /// The page has handled the drop (WebKit sends it the drop after the drag ended).
    handled: bool,
    /// The release is on its way to the page (`released`), and has reached it.
    up: bool,
    delivered: bool,
    /// The drag came another way than the one run here, and was ended with no drop.
    refused: bool,
}

/// What a web view does with a drag its page starts.
pub enum Handover {
    /// The agent's drag: run here (`begin`).
    Run,
    /// An agent's page with no drag of the agent's expected, or one that came another way: ended with no drop
    /// (`refuse`). Never the system's: its drag would follow the user's real pointer.
    Refuse,
    /// The user's: the system's drag as ever.
    System,
}

/// What became of the agent's drag, as far as it has gone.
#[derive(Debug, Clone, Copy, Default)]
pub struct State {
    pub started: bool,
    /// The pointer has got where it was going, and the page's last answer about the drag there would take a drop.
    pub accepts: bool,
    /// Over for the page: ended with no drop, or its drop handled, and the release handed on.
    pub over: bool,
    pub dropped: bool,
    pub refused: bool,
}

thread_local! {
    /// By web view address.
    static SESSIONS: RefCell<HashMap<usize, Session>> = RefCell::new(HashMap::new());
    static SEQUENCE: Cell<isize> = const { Cell::new(0x5000) };
}

/// AppKit asks the destination about a drag every few milliseconds while it lasts, the pointer moving or not (a
/// person's drag in Safari gave 200 to 310 `dragover` a second).
const UPDATE_EVERY: Duration = Duration::from_millis(3);
/// Copy, generic and move (`NSDragOperation`): what WebKit offers for a drag within the app.
const COPY_MOVE_GENERIC: usize = 1 | 2 | 16;
/// A drag the agent never drops ends (with no drop) after this.
const LONGEST: Duration = Duration::from_secs(20);

fn key(view: &NSView) -> usize {
    std::ptr::from_ref(view) as usize
}

/// The next drag `view` starts is the agent's (main thread).
pub fn expect(view: &NSView) {
    SESSIONS.with(|s| {
        s.borrow_mut().insert(
            key(view),
            Session {
                moves: VecDeque::new(),
                running: None,
                started: false,
                ended: None,
                handled: false,
                up: false,
                delivered: false,
                refused: false,
            },
        )
    });
}

/// The agent is done with its drag on `view`: forgotten (a running one is ended, no drop).
pub fn forget(view: &NSView) {
    let Some(x) = SESSIONS.with(|s| s.borrow_mut().remove(&key(view))) else {
        return;
    };
    if let Some(r) = x.running {
        finish(r, false);
        released(view);
    } else if x.ended.is_some() && !x.up && !x.refused {
        // A drop the page never reported handled.
        released(view);
    }
}

/// What became of the agent's drag on `view`.
pub fn state(view: &NSView) -> Option<State> {
    SESSIONS.with(|s| {
        s.borrow().get(&key(view)).map(|x| State {
            started: x.started,
            accepts: x.moves.is_empty()
                && x.running.as_ref().is_some_and(|r| r.entered && r.op != 0),
            over: x.refused
                || (x.delivered
                    && (matches!(x.ended, Some(0)) || (x.ended.is_some() && x.handled))),
            dropped: x.handled && x.ended.is_some_and(|op| op != 0),
            refused: x.refused,
        })
    })
}

/// WebKit says the page handled a drop on `view`.
pub fn dropped(view: &NSView) {
    let due = SESSIONS.with(|s| {
        s.borrow_mut().get_mut(&key(view)).is_some_and(|x| {
            x.handled = true;
            let due = x.ended.is_some() && !x.up;
            x.up |= due;
            due
        })
    });
    if due {
        released(view);
    }
}

/// A step of the agent's pointer on `view` (window coordinates): taken by its running drag (`true`), or not (`false`:
/// the pointer goes on as usual). `drop`: the button's release.
pub fn pointer(view: &NSView, at: NSPoint, drop: bool) -> bool {
    SESSIONS.with(|s| match s.borrow_mut().get_mut(&key(view)) {
        Some(x) if x.started && x.ended.is_none() => {
            x.moves
                .push_back(if drop { Move::Drop(at) } else { Move::To(at) });
            true
        }
        _ => false,
    })
}

/// What `view` does with the drag its page is starting.
pub fn handover(view: &NSView) -> Handover {
    if SESSIONS.with(|s| s.borrow().get(&key(view)).is_some_and(|x| !x.started)) {
        Handover::Run
    } else if crate::net::agent_view(key(view)) {
        Handover::Refuse
    } else {
        Handover::System
    }
}

/// Ends the drag `view`'s page started with no drop, on the next turn (never inside WebKit's own call), as a drag
/// let go where nothing takes it ends. `clear`: the page's data is on the shared drag pasteboard (the deprecated
/// entry), and leaves it unless the user's button is down.
pub fn refuse(view: &NSView, clear: bool) {
    if clear && objc2_app_kit::NSEvent::pressedMouseButtons() == 0 {
        NSPasteboard::pasteboardWithName(unsafe { objc2_app_kit::NSPasteboardNameDrag })
            .clearContents();
    }
    SESSIONS.with(|s| {
        if let Some(x) = s.borrow_mut().get_mut(&key(view)) {
            x.started = true;
            x.refused = true;
            x.ended = Some(0);
        }
    });
    let view = view.retain();
    next_turn(move || {
        let at = view
            .window()
            .map(|w| w.convertPointToScreen(w.mouseLocationOutsideOfEventStream()))
            .unwrap_or_default();
        let ends: bool = unsafe {
            msg_send![&*view, respondsToSelector: objc2::sel!(draggedImage:endedAt:operation:)]
        };
        if ends {
            let none: Option<&NSImage> = None;
            let _: () =
                unsafe { msg_send![&*view, draggedImage: none, endedAt: at, operation: 0usize] };
        }
    });
}

/// `f` on the main thread's next turn.
fn next_turn(f: impl FnOnce() + 'static) {
    let f = Cell::new(Some(f));
    let block = RcBlock::new(move |_t: std::ptr::NonNull<NSTimer>| {
        if let Some(f) = f.take() {
            f();
        }
    });
    let _ = unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.0, false, &block) };
}

/// Starts the agent's drag that `view` is starting: the page has put its data on the shared drag pasteboard; `start`
/// is where the press was (window coordinates). Returns at once: the drag goes on from a timer.
pub fn begin(view: &NSView, image: Option<Retained<NSImage>>, image_at: NSPoint, start: NSPoint) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let shared = NSPasteboard::pasteboardWithName(unsafe { objc2_app_kit::NSPasteboardNameDrag });
    let own = NSPasteboard::pasteboardWithUniqueName();
    // The user's own drag, if their button is down, keeps the shared pasteboard (the agent's drag isn't started
    // then: `act.drag` waits for it; this is the last guard).
    let user_drags = objc2_app_kit::NSEvent::pressedMouseButtons() != 0;
    move_contents(&shared, &own, !user_drags);
    // What the system asks the source for in a drag within the app (WebKit's own answer: copy, move, generic).
    let mask: usize = unsafe {
        let session = objc2::sel!(draggingSession:sourceOperationMaskForDraggingContext:);
        let legacy = objc2::sel!(draggingSourceOperationMaskForLocal:);
        let none: Option<&AnyObject> = None;
        if msg_send![view, respondsToSelector: session] {
            msg_send![view, draggingSession: none, sourceOperationMaskForDraggingContext: 1isize]
        } else if msg_send![view, respondsToSelector: legacy] {
            msg_send![view, draggingSourceOperationMaskForLocal: true]
        } else {
            COPY_MOVE_GENERIC
        }
    };
    let sequence = SEQUENCE.with(|n| n.replace(n.get() + 1));
    let info: Retained<DraggingInfo> = {
        let this = DraggingInfo::alloc(mtm).set_ivars(InfoIvars {
            location: Cell::new(start),
            pasteboard: own,
            source: view.retain(),
            mask,
            image,
            image_at,
            sequence,
            valid: Cell::new(0),
            formation: Cell::new(0),
        });
        unsafe { msg_send![super(this), init] }
    };
    let k = key(view);
    let block = RcBlock::new(move |_t: std::ptr::NonNull<NSTimer>| tick(k));
    let timer = unsafe {
        NSTimer::scheduledTimerWithTimeInterval_repeats_block(
            UPDATE_EVERY.as_secs_f64() / 2.0,
            true,
            &block,
        )
    };
    // On time: the system may otherwise gather a repeating timer's firings with others.
    timer.setTolerance(0.0);
    SESSIONS.with(|s| {
        if let Some(x) = s.borrow_mut().get_mut(&k) {
            x.started = true;
            x.running = Some(Running {
                view: view.retain(),
                info,
                entered: false,
                op: 0,
                timer,
                last_update: Instant::now(),
                deadline: Instant::now() + LONGEST,
            });
        }
    });
}

/// One turn of a running drag: the agent's moves since the last, or AppKit's periodic update; the drop.
fn tick(k: usize) {
    loop {
        // Taken out while WebKit is called (it may call back into the app).
        let step = SESSIONS.with(|s| {
            let mut s = s.borrow_mut();
            let x = s.get_mut(&k)?;
            let r = x.running.as_ref()?;
            // Nothing is taken before the destination knows the drag entered.
            let next = if r.entered { x.moves.pop_front() } else { None };
            let due = r.last_update.elapsed() >= UPDATE_EVERY;
            let late = Instant::now() > r.deadline;
            Some((next, due, late))
        });
        let Some((next, due, late)) = step else {
            return;
        };
        let with = |f: &dyn Fn(&mut Running)| {
            SESSIONS.with(|s| {
                if let Some(r) = s.borrow_mut().get_mut(&k).and_then(|x| x.running.as_mut()) {
                    f(r);
                }
            })
        };
        let view_info = SESSIONS.with(|s| {
            s.borrow()
                .get(&k)
                .and_then(|x| x.running.as_ref())
                .map(|r| (r.view.clone(), r.info.clone()))
        });
        let Some((view, info)) = view_info else {
            return;
        };
        let entered = SESSIONS.with(|s| {
            s.borrow()
                .get(&k)
                .and_then(|x| x.running.as_ref())
                .is_some_and(|r| r.entered)
        });
        if !entered {
            let op: usize = unsafe { msg_send![&*view, draggingEntered: &*info] };
            with(&|r| {
                r.entered = true;
                r.op = op;
                r.last_update = Instant::now();
            });
            continue;
        }
        match next {
            Some(Move::To(p)) => {
                info.ivars().location.set(p);
                let op: usize = unsafe { msg_send![&*view, draggingUpdated: &*info] };
                with(&|r| {
                    r.op = op;
                    r.last_update = Instant::now();
                });
            }
            Some(Move::Drop(p)) => {
                info.ivars().location.set(p);
                let op: usize = unsafe { msg_send![&*view, draggingUpdated: &*info] };
                with(&|r| r.op = op);
                end(k, true);
                return;
            }
            None if late => {
                end(k, false);
                return;
            }
            None => {
                if due {
                    let op: usize = unsafe { msg_send![&*view, draggingUpdated: &*info] };
                    with(&|r| {
                        r.op = op;
                        r.last_update = Instant::now();
                    });
                }
                return;
            }
        }
    }
}

fn end(k: usize, dropped: bool) {
    let running = SESSIONS.with(|s| s.borrow_mut().get_mut(&k).and_then(|x| x.running.take()));
    let Some(r) = running else {
        return;
    };
    let view = r.view.clone();
    let op = finish(r, dropped);
    // With a drop, the release reaches the page once it has handled the drop (WebKit sends the drop on after the
    // drag's end: a release before it would end the page's drag first).
    let now = SESSIONS.with(|s| {
        s.borrow_mut().get_mut(&k).is_some_and(|x| {
            x.ended = Some(op);
            let now = op == 0 || x.handled;
            x.up |= now;
            now
        })
    });
    if now {
        released(&view);
    }
}

/// The release that ended the drag reaches the page where it was let go, as Safari often hands it on: `pointerup`
/// and `mouseup` (no click), and the page's pointer is up again (its next press starts with `pointerdown`). On the
/// next turn: never input into WebKit from inside its own call.
fn released(view: &NSView) {
    let view = view.retain();
    next_turn(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // SAFETY: drags run here only for `PWWebView`, a web view.
        let wv: &objc2_web_kit::WKWebView =
            unsafe { &*std::ptr::from_ref::<NSView>(&view).cast::<objc2_web_kit::WKWebView>() };
        let (x, y) = crate::pointer::at(wv);
        let _ = crate::pointer::step(mtm, wv, x, y, crate::pointer::Step::Up(1));
        SESSIONS.with(|s| {
            if let Some(x) = s.borrow_mut().get_mut(&key(&view)) {
                x.delivered = true;
            }
        });
    });
}

/// The drop (or not) and the drag's end at its source, as the system ends one. Returns the operation done.
fn finish(r: Running, dropped: bool) -> usize {
    r.timer.invalidate();
    let (view, info) = (&r.view, &r.info);
    let performed = dropped && r.op != 0 && {
        let ready: bool = unsafe { msg_send![&**view, prepareForDragOperation: &**info] };
        ready && {
            let done: bool = unsafe { msg_send![&**view, performDragOperation: &**info] };
            done
        }
    };
    if !performed {
        let _: () = unsafe { msg_send![&**view, draggingExited: &**info] };
    }
    let end = info.ivars().location.get();
    let screen = view
        .window()
        .map(|w| w.convertPointToScreen(end))
        .unwrap_or(end);
    let op = if performed { r.op } else { 0 };
    let image = info.ivars().image.clone();
    unsafe {
        let _: () =
            msg_send![&**view, draggedImage: image.as_deref(), endedAt: screen, operation: op];
    }
    // The drop reads the pasteboard after this returns (WebKit grants the page access, then sends it the drop): it
    // goes a while later.
    let pasteboard = info.ivars().pasteboard.clone();
    let release = move || {
        let _: () = unsafe { msg_send![&*pasteboard, releaseGlobally] };
    };
    let block = RcBlock::new(move |_t: std::ptr::NonNull<NSTimer>| release());
    let _ = unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(30.0, false, &block) };
    op
}

/// Everything on `from` goes to `to`; `from` is emptied with `clear` (the shared drag pasteboard keeps nothing of an
/// agent's).
fn move_contents(from: &NSPasteboard, to: &NSPasteboard, clear: bool) {
    let Some(types) = from.types() else {
        return;
    };
    let types: Vec<Retained<NSString>> = types.iter().collect();
    let refs: Vec<&NSString> = types.iter().map(|t| &**t).collect();
    let array = objc2_foundation::NSArray::from_slice(&refs);
    unsafe { to.declareTypes_owner(&array, None) };
    for t in &types {
        let data: Option<Retained<NSData>> = from.dataForType(t);
        if let Some(d) = data {
            to.setData_forType(Some(&d), t);
        }
    }
    if clear {
        from.clearContents();
    }
}
