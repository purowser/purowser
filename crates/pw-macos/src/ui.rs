//! UI building blocks: a closure-driven general view (`PwView`), a button target, color / icon / drawing helpers.
//! Design tokens: docs/design.md.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, Sel};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSAccessibility, NSAccessibilityRole, NSBezelStyle, NSBezierPath, NSButton, NSColor,
    NSDraggingSource, NSEvent, NSFont, NSImage, NSImageView, NSLineBreakMode, NSTextField,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSWorkspace,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};

/// Metrics (docs/design.md).
pub mod metrics {
    use std::cell::Cell;

    /// The bars at the window's top while the tabs are on top.
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Bars {
        /// The tab row's height.
        pub tab_row: f64,
        pub toolbar: f64,
        /// A tab in the top row: it stands on the sheet (the toolbar and the page), so the active one can run into it.
        pub tab_joined: f64,
        /// The address field, a capsule: its ends' radius is half of this.
        pub address_height: f64,
    }

    /// The default.
    pub const COMPACT: Bars = Bars {
        tab_row: 38.0,
        toolbar: 40.0,
        tab_joined: 31.0,
        address_height: 30.0,
    };
    /// The user's choice in Settings: taller tabs, a taller toolbar and a taller address field.
    pub const ROOMY: Bars = Bars {
        tab_row: 39.0,
        toolbar: 46.0,
        tab_joined: 34.0,
        address_height: 34.0,
    };
    /// The title band beside a column of tabs: the system's tall title bar (its height with a unified toolbar), so
    /// the traffic lights are centred in it. The toolbar is in it, at the compact sizes whatever the setting.
    pub const TITLE_BAND: f64 = 52.0;

    thread_local! {
        /// The user's setting; set when the settings are read and when it changes.
        static ROOMY_BARS: Cell<bool> = const { Cell::new(false) };
    }

    pub fn set_roomy(on: bool) {
        ROOMY_BARS.with(|r| r.set(on));
    }

    /// The bars' sizes with the tabs on top, as the setting says.
    pub fn bars() -> Bars {
        if ROOMY_BARS.with(|r| r.get()) {
            ROOMY
        } else {
            COMPACT
        }
    }

    pub const CONTENT_INSET: f64 = 8.0;
    pub const CONTENT_RADIUS: f64 = 10.0;
    /// The room the traffic lights take from the window's left edge, in the tab row and in the title band (the tall
    /// title bar sets them further in).
    pub const TRAFFIC_LIGHTS: f64 = 78.0;
    pub const TRAFFIC_LIGHTS_BAND: f64 = 85.0;
    pub const TAB_HEIGHT: f64 = 28.0;
    /// The active top tab's upper corners, and the curve its lower corners make into the sheet.
    pub const TAB_SHOULDER: f64 = 10.0;
    pub const TAB_FOOT: f64 = 8.0;
    pub const TAB_RADIUS: f64 = 7.0;
    pub const TAB_MIN: f64 = 96.0;
    pub const TAB_MAX: f64 = 220.0;
    /// A pinned tab: its icon only.
    pub const TAB_PINNED: f64 = 40.0;
    pub const TAB_GAP: f64 = 4.0;
    pub const ICON_BUTTON: f64 = 28.0;
    pub const PROGRESS: f64 = 2.0;
    pub const BOOKMARKS_BAR: f64 = 32.0;
}

/// Colors derive from system semantic colors and are resolved at draw time, so light/dark mode just works.
pub mod colors {
    use super::*;

    /// Increase Contrast is on (System Settings → Accessibility → Display).
    pub fn high_contrast() -> bool {
        NSWorkspace::sharedWorkspace().accessibilityDisplayShouldIncreaseContrast()
    }

    pub fn fill_active() -> Retained<NSColor> {
        NSColor::labelColor().colorWithAlphaComponent(if high_contrast() { 0.16 } else { 0.10 })
    }

    pub fn fill_hover() -> Retained<NSColor> {
        NSColor::labelColor().colorWithAlphaComponent(0.06)
    }

    pub fn fill_field() -> Retained<NSColor> {
        NSColor::labelColor().colorWithAlphaComponent(if high_contrast() { 0.12 } else { 0.06 })
    }

    pub fn border() -> Retained<NSColor> {
        if high_contrast() {
            NSColor::labelColor().colorWithAlphaComponent(0.4)
        } else {
            NSColor::separatorColor()
        }
    }

    pub fn agent() -> Retained<NSColor> {
        NSColor::systemPurpleColor()
    }

    /// A hairline between two quiet tabs. Not `separatorColor`: over the window's material that one blends in its own
    /// way (lighter than the strip in light, darker in dark), all but gone.
    pub fn hairline() -> Retained<NSColor> {
        NSColor::labelColor().colorWithAlphaComponent(if high_contrast() { 0.4 } else { 0.10 })
    }

    /// The sheet: the one surface the active tab, the toolbar and the page share. White in light, the window's own
    /// background in dark (lighter than the strip behind it either way).
    /// Call while drawing or styling a layer: it follows the appearance being drawn in.
    pub fn sheet() -> Retained<NSColor> {
        use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua};
        let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
        let names = objc2_foundation::NSArray::from_slice(&[light, dark]);
        let dark = NSAppearance::currentDrawingAppearance()
            .bestMatchFromAppearancesWithNames(&names)
            .is_some_and(|n| n.isEqualToString(dark));
        if dark {
            // Lighter than the strip behind it, as a raised surface reads in dark (the system's window
            // background is darker than the strip's material there).
            NSColor::colorWithWhite_alpha(0.215, 1.0)
        } else {
            NSColor::controlBackgroundColor()
        }
    }

    /// An agent that needs the user: the attention dot.
    pub fn attention() -> Retained<NSColor> {
        NSColor::systemOrangeColor()
    }

    pub fn agent_fill() -> Retained<NSColor> {
        NSColor::systemPurpleColor().colorWithAlphaComponent(0.14)
    }

    /// A panel's own surface (popovers draw it instead of the system material, so text stays legible over any page):
    /// a light grey under white cards in light, the window background in dark.
    pub fn panel(dark: bool) -> Retained<NSColor> {
        let window = NSColor::windowBackgroundColor();
        if dark {
            window
        } else {
            window
                .blendedColorWithFraction_ofColor(0.045, &NSColor::blackColor())
                .unwrap_or(window)
        }
    }

    /// A group of rows on a panel: white on the light grey surface, a faint lift on the dark one.
    pub fn card(dark: bool) -> Retained<NSColor> {
        if dark {
            fill_field()
        } else {
            NSColor::controlBackgroundColor()
        }
    }

    /// A tinted badge or chip behind a state color.
    pub fn tint(color: &NSColor) -> Retained<NSColor> {
        color.colorWithAlphaComponent(if high_contrast() { 0.26 } else { 0.16 })
    }
}

/// A popover kept for the app's life and reused by one kind of panel. macOS keeps about 1.6 MB of surfaces for every
/// `NSPopover` after it closes, for good: a test app showing 30 new popovers grew from 29 to 75 MB, and one popover
/// shown 30 times stayed at 27 MB. The site and notes panels grew the same way, by 2 to 2.5 MB per opening.
pub struct ReusedPopover(RefCell<Option<Retained<objc2_app_kit::NSPopover>>>);

impl ReusedPopover {
    pub const fn new() -> Self {
        Self(RefCell::new(None))
    }

    /// The popover, ready for new content: made on first use, closed at once if it still shows (or is still closing).
    /// The panel it showed doesn't hear that close: its "closed" handling could run after the next panel opened.
    pub fn prepare(&self, mtm: MainThreadMarker) -> Retained<objc2_app_kit::NSPopover> {
        let popover = self
            .0
            .borrow_mut()
            .get_or_insert_with(|| objc2_app_kit::NSPopover::new(mtm))
            .clone();
        if popover.isShown() {
            popover.setDelegate(None);
            popover.close();
        }
        popover
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// The popover's address once made (the same one every time it is reused).
    pub fn id(&self) -> Option<usize> {
        self.0
            .borrow()
            .as_ref()
            .map(|p| Retained::as_ptr(p) as usize)
    }
}

/// Plain text in a popover by `anchor` (selectable, scrolling when long), for a bar that shows only the start of it.
pub fn show_text_popover(anchor: &NSView, text: &str) {
    use objc2_app_kit::{NSPopover, NSPopoverBehavior, NSScrollView, NSTextView, NSViewController};
    use objc2_foundation::{NSRectEdge, NSSize};
    thread_local! {
        static SHOWN: ReusedPopover = const { ReusedPopover::new() };
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let (w, h) = (440.0, 240.0);
    let scroll = NSScrollView::new(mtm);
    scroll.setFrame(rect(0.0, 0.0, w, h));
    scroll.setHasVerticalScroller(true);
    scroll.setDrawsBackground(false);
    let view = NSTextView::new(mtm);
    view.setFrame(rect(0.0, 0.0, w, h));
    view.setEditable(false);
    view.setSelectable(true);
    view.setDrawsBackground(false);
    view.setTextContainerInset(NSSize::new(12.0, 12.0));
    view.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize(12.5)));
    view.setString(&NSString::from_str(text));
    view.setVerticallyResizable(true);
    view.setAutoresizingMask(objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable);
    scroll.setDocumentView(Some(&view));
    let controller = NSViewController::new(mtm);
    controller.setView(&scroll);
    let popover: Retained<NSPopover> = SHOWN.with(|p| p.prepare(mtm));
    popover.setContentViewController(Some(&controller));
    popover.setContentSize(NSSize::new(w, h));
    popover.setBehavior(NSPopoverBehavior::Transient);
    popover.showRelativeToRect_ofView_preferredEdge(anchor.bounds(), anchor, NSRectEdge::MaxY);
}

/// The loading ring: a three-quarter arc that Core Animation turns in the render server, so the app does no work per
/// frame. Still when the user asked for reduced motion. It costs nothing once its view is removed.
pub fn spinner(mtm: MainThreadMarker, size: f64, color: &NSColor) -> Retained<NSView> {
    use std::ffi::c_void;
    // Ours, taking no presses and never saying the window moves from here (a plain view would: it isn't opaque).
    let view = PwView::new(mtm);
    view.set_passthrough(true);
    let view: Retained<NSView> = Retained::into_super(view);
    view.setFrame(rect(0.0, 0.0, size, size));
    view.setWantsLayer(true);
    let (Some(shape_class), Some(animation_class)) = (
        objc2::runtime::AnyClass::get(c"CAShapeLayer"),
        objc2::runtime::AnyClass::get(c"CABasicAnimation"),
    ) else {
        return view;
    };
    let path = NSBezierPath::bezierPath();
    path.appendBezierPathWithArcWithCenter_radius_startAngle_endAngle_clockwise(
        NSPoint::new(size / 2.0, size / 2.0),
        size / 2.0 - 1.5,
        0.0,
        270.0,
        false,
    );
    unsafe {
        let shape: Retained<AnyObject> = msg_send![shape_class, layer];
        // Untyped sends: a `CGPathRef` isn't an Objective-C object, and typed sends check the encoding.
        let get: unsafe extern "C" fn(*const c_void, Sel) -> *const c_void =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let set: unsafe extern "C" fn(*const c_void, Sel, *const c_void) =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let cg_path = get(Retained::as_ptr(&path).cast(), sel!(CGPath)); // NSBezierPath.CGPath: macOS 14
        set(Retained::as_ptr(&shape).cast(), sel!(setPath:), cg_path);
        let clear = NSColor::clearColor().CGColor();
        let stroke = color.CGColor();
        let _: () = msg_send![&*shape, setFillColor: &*clear];
        let _: () = msg_send![&*shape, setStrokeColor: &*stroke];
        let _: () = msg_send![&*shape, setLineWidth: 1.75f64];
        let _: () = msg_send![&*shape, setLineCap: &*NSString::from_str("round")];
        let _: () = msg_send![&*shape, setFrame: rect(0.0, 0.0, size, size)];
        if !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion() {
            let spin: Retained<AnyObject> = msg_send![
                animation_class,
                animationWithKeyPath: &*NSString::from_str("transform.rotation.z")
            ];
            // The view is flipped (y down), and so is its layer: a growing angle turns clockwise on screen.
            let (from, to) = (
                objc2_foundation::NSNumber::new_f64(0.0),
                objc2_foundation::NSNumber::new_f64(2.0 * std::f64::consts::PI),
            );
            let _: () = msg_send![&*spin, setFromValue: &*from];
            let _: () = msg_send![&*spin, setToValue: &*to];
            let _: () = msg_send![&*spin, setDuration: 0.9f64];
            let _: () = msg_send![&*spin, setRepeatCount: f32::INFINITY];
            let _: () = msg_send![&*spin, setRemovedOnCompletion: false];
            let _: () =
                msg_send![&*shape, addAnimation: &*spin, forKey: &*NSString::from_str("spin")];
        }
        let layer: Option<Retained<AnyObject>> = msg_send![&*view, layer];
        if let Some(layer) = layer {
            let _: () = msg_send![&*layer, addSublayer: &*shape];
        }
    }
    view
}

/// Copy when the view takes drops and the drag carries something to open, else nothing.
fn drop_operation(
    takes: bool,
    info: &objc2::runtime::ProtocolObject<dyn objc2_app_kit::NSDraggingInfo>,
) -> objc2_app_kit::NSDragOperation {
    if takes && dropped_text(info).is_some() {
        objc2_app_kit::NSDragOperation::Copy
    } else {
        objc2_app_kit::NSDragOperation::None
    }
}

/// What a drag carries: a link's address, else its text (trimmed; none when empty).
fn dropped_text(
    info: &objc2::runtime::ProtocolObject<dyn objc2_app_kit::NSDraggingInfo>,
) -> Option<String> {
    let pb = objc2_app_kit::NSDraggingInfo::draggingPasteboard(info);
    let text = unsafe {
        pb.stringForType(objc2_app_kit::NSPasteboardTypeURL)
            .or_else(|| pb.stringForType(objc2_app_kit::NSPasteboardTypeString))
    }?;
    let text = text.to_string().trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// A ring (a circle's stroke) centred in `bounds`, starting at the top and going clockwise, for `strokeEnd`
/// progress. A `CAShapeLayer`; `None` if Core Animation's class is missing.
pub fn ring_layer(bounds: NSRect, radius: f64, width: f64) -> Option<Retained<AnyObject>> {
    use std::ffi::c_void;
    let class = objc2::runtime::AnyClass::get(c"CAShapeLayer")?;
    let path = NSBezierPath::bezierPath();
    // The button's layer is flipped (y down): from -90° (the top) with growing angles is clockwise on screen.
    path.appendBezierPathWithArcWithCenter_radius_startAngle_endAngle_clockwise(
        NSPoint::new(bounds.size.width / 2.0, bounds.size.height / 2.0),
        radius,
        -90.0,
        270.0,
        false,
    );
    unsafe {
        let shape: Retained<AnyObject> = msg_send![class, layer];
        let get: unsafe extern "C" fn(*const c_void, Sel) -> *const c_void =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let set: unsafe extern "C" fn(*const c_void, Sel, *const c_void) =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let cg_path = get(Retained::as_ptr(&path).cast(), sel!(CGPath)); // NSBezierPath.CGPath: macOS 14
        set(Retained::as_ptr(&shape).cast(), sel!(setPath:), cg_path);
        let clear = NSColor::clearColor().CGColor();
        let _: () = msg_send![&*shape, setFillColor: &*clear];
        let _: () = msg_send![&*shape, setLineWidth: width];
        let _: () = msg_send![&*shape, setLineCap: &*NSString::from_str("round")];
        let _: () = msg_send![&*shape, setFrame: bounds];
        Some(shape)
    }
}

fn basic_animation(key_path: &str) -> Option<Retained<AnyObject>> {
    let class = objc2::runtime::AnyClass::get(c"CABasicAnimation")?;
    Some(unsafe { msg_send![class, animationWithKeyPath: &*NSString::from_str(key_path)] })
}

fn ease(animation: &AnyObject, name: &str) {
    if let Some(timing) = objc2::runtime::AnyClass::get(c"CAMediaTimingFunction") {
        unsafe {
            let f: Retained<AnyObject> =
                msg_send![timing, functionWithName: &*NSString::from_str(name)];
            let _: () = msg_send![animation, setTimingFunction: &*f];
        }
    }
}

/// Turns the layer around its centre, one turn per `seconds`, until the "spin" animation is removed.
pub fn spin_forever(layer: &AnyObject, seconds: f64) {
    let Some(spin) = basic_animation("transform.rotation.z") else {
        return;
    };
    unsafe {
        let _: () = msg_send![&*spin, setFromValue: &*objc2_foundation::NSNumber::new_f64(0.0)];
        let to = objc2_foundation::NSNumber::new_f64(2.0 * std::f64::consts::PI);
        let _: () = msg_send![&*spin, setToValue: &*to];
        let _: () = msg_send![&*spin, setDuration: seconds];
        let _: () = msg_send![&*spin, setRepeatCount: f32::INFINITY];
        let _: () = msg_send![layer, addAnimation: &*spin, forKey: &*NSString::from_str("spin")];
    }
}

/// The view's layer drops in from a few points above (once, ~0.35 s): something arrived there.
/// A view that appears to ask for attention: it fades in and out twice, then stays (0.9 s). Nothing when motion is
/// reduced.
pub fn pulse_once(view: &NSView) {
    if !motion_allowed() {
        return;
    }
    let layer: Option<Retained<AnyObject>> = unsafe { msg_send![view, layer] };
    let (Some(layer), Some(fade)) = (layer, basic_animation("opacity")) else {
        return;
    };
    unsafe {
        let _: () = msg_send![&*fade, setFromValue: &*objc2_foundation::NSNumber::new_f64(0.2)];
        let _: () = msg_send![&*fade, setToValue: &*objc2_foundation::NSNumber::new_f64(1.0)];
        let _: () = msg_send![&*fade, setDuration: 0.45f64];
        let _: () = msg_send![&*fade, setRepeatCount: 2.0f32];
        ease(&fade, "easeInEaseOut");
        let _: () = msg_send![&*layer, addAnimation: &*fade, forKey: &*NSString::from_str("pulse")];
    }
}

pub fn drop_in(view: &NSView) {
    let layer: Option<Retained<AnyObject>> = unsafe { msg_send![view, layer] };
    let (Some(layer), Some(drop), Some(fade)) = (
        layer,
        basic_animation("transform.translation.y"),
        basic_animation("opacity"),
    ) else {
        return;
    };
    unsafe {
        let _: () = msg_send![&*drop, setFromValue: &*objc2_foundation::NSNumber::new_f64(-7.0)];
        let _: () = msg_send![&*drop, setToValue: &*objc2_foundation::NSNumber::new_f64(0.0)];
        let _: () = msg_send![&*drop, setDuration: 0.35f64];
        ease(&drop, "easeOut");
        let _: () = msg_send![&*fade, setFromValue: &*objc2_foundation::NSNumber::new_f64(0.25)];
        let _: () = msg_send![&*fade, setToValue: &*objc2_foundation::NSNumber::new_f64(1.0)];
        let _: () = msg_send![&*fade, setDuration: 0.25f64];
        let _: () = msg_send![&*layer, addAnimation: &*drop, forKey: &*NSString::from_str("drop")];
        let _: () =
            msg_send![&*layer, addAnimation: &*fade, forKey: &*NSString::from_str("drop-fade")];
    }
    FADES.with(|f| f.set(f.get() + 1));
}

/// Moves `layer` from `dx` points beside its place back to it over `seconds`: its frame is already where it ends, and
/// only its transform moves (Core Animation runs it; nothing per frame here). A slide still running goes on from
/// where it shows, so a second change in the middle of one doesn't jump.
pub fn slide_from(layer: &AnyObject, dx: f64, seconds: f64) {
    let Some(slide) = basic_animation("transform.translation.x") else {
        return;
    };
    let running = unsafe {
        let shown: Option<Retained<AnyObject>> = msg_send![layer, presentationLayer];
        shown
            .and_then(|p| -> Option<Retained<AnyObject>> {
                msg_send![
                    &*p,
                    valueForKeyPath: &*NSString::from_str("transform.translation.x")
                ]
            })
            .map(|n| -> f64 { msg_send![&*n, doubleValue] })
            .unwrap_or(0.0)
    };
    let from = dx + running;
    if from.abs() < 0.5 {
        return;
    }
    unsafe {
        let _: () = msg_send![&*slide, setFromValue: &*objc2_foundation::NSNumber::new_f64(from)];
        let _: () = msg_send![&*slide, setToValue: &*objc2_foundation::NSNumber::new_f64(0.0)];
        let _: () = msg_send![&*slide, setDuration: seconds];
        ease(&slide, "easeOut");
        let _: () = msg_send![layer, addAnimation: &*slide, forKey: &*NSString::from_str("slide")];
    }
    FADES.with(|f| f.set(f.get() + 1));
}

/// Brings `layer` in over `seconds`: from transparent, and from `dx` points beside its place.
pub fn appear(layer: &AnyObject, dx: f64, seconds: f64) {
    let Some(fade) = basic_animation("opacity") else {
        return;
    };
    unsafe {
        let _: () = msg_send![&*fade, setFromValue: &*objc2_foundation::NSNumber::new_f64(0.0)];
        let _: () = msg_send![&*fade, setToValue: &*objc2_foundation::NSNumber::new_f64(1.0)];
        let _: () = msg_send![&*fade, setDuration: seconds];
        ease(&fade, "easeOut");
        let _: () = msg_send![layer, addAnimation: &*fade, forKey: &*NSString::from_str("appear")];
    }
    slide_from(layer, dx, seconds);
}

/// Fades `view` out over `seconds`, then takes it out of its superview. Taking it out is all the animation's end
/// does: nothing else holds the view by then, and nothing else changes with it.
pub fn fade_out_and_remove(view: &NSView, seconds: f64) {
    let layer: Option<Retained<AnyObject>> = unsafe { msg_send![view, layer] };
    let (Some(layer), Some(transaction), Some(fade)) = (
        layer,
        objc2::runtime::AnyClass::get(c"CATransaction"),
        basic_animation("opacity"),
    ) else {
        view.removeFromSuperview();
        return;
    };
    let gone: Retained<NSView> =
        unsafe { Retained::retain(std::ptr::from_ref(view).cast_mut()) }.expect("a live view");
    let done = block2::RcBlock::new(move || gone.removeFromSuperview());
    unsafe {
        let _: () = msg_send![transaction, begin];
        let _: () = msg_send![transaction, setCompletionBlock: &*done];
        let _: () = msg_send![&*fade, setFromValue: &*objc2_foundation::NSNumber::new_f64(1.0)];
        let _: () = msg_send![&*fade, setToValue: &*objc2_foundation::NSNumber::new_f64(0.0)];
        let _: () = msg_send![&*fade, setDuration: seconds];
        ease(&fade, "easeIn");
        view.setAlphaValue(0.0);
        let _: () = msg_send![&*layer, addAnimation: &*fade, forKey: &*NSString::from_str("leave")];
        let _: () = msg_send![transaction, commit];
    }
    FADES.with(|f| f.set(f.get() + 1));
}

/// Fades the layer out over `seconds` (its opacity stays 0 until set again).
pub fn fade_out(layer: &AnyObject, seconds: f64) {
    let Some(fade) = basic_animation("opacity") else {
        return;
    };
    unsafe {
        let _: () = msg_send![&*fade, setFromValue: &*objc2_foundation::NSNumber::new_f64(1.0)];
        let _: () = msg_send![&*fade, setToValue: &*objc2_foundation::NSNumber::new_f64(0.0)];
        let _: () = msg_send![&*fade, setDuration: seconds];
        ease(&fade, "easeIn");
        let _: () = msg_send![layer, setOpacity: 0.0f32];
        let _: () = msg_send![layer, addAnimation: &*fade, forKey: &*NSString::from_str("fade")];
    }
    FADES.with(|f| f.set(f.get() + 1));
}

thread_local! {
    /// Fades started so far (test hooks: agent-caused changes must start none).
    static FADES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
pub fn fades_started() -> u64 {
    FADES.with(|f| f.get())
}

/// Whether a change may animate at all: not with Reduce Motion, not in a window nobody looks at.
pub fn motion_allowed() -> bool {
    // Tests run in background mode; `PUROWSER_TEST_MOTION` lets them watch motion anyway (test builds only).
    let test_motion =
        cfg!(feature = "test-hooks") && std::env::var_os("PUROWSER_TEST_MOTION").is_some();
    !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
        && (!crate::app::background_mode() || test_motion)
}

/// Makes the layer's next background color change fade in over `seconds`, from the color it has now. Call just before
/// setting the new color, only for a change the user's own input caused. Core Animation runs it; nothing repeats.
pub fn fade_background(layer: &AnyObject, seconds: f64) {
    let Some(class) = objc2::runtime::AnyClass::get(c"CABasicAnimation") else {
        return;
    };
    unsafe {
        // Untyped read: a `CGColorRef` isn't an Objective-C object to a typed send.
        let get: unsafe extern "C" fn(*const AnyObject, Sel) -> *const AnyObject =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let from = get(layer, sel!(backgroundColor));
        let fade: Retained<AnyObject> = msg_send![
            class,
            animationWithKeyPath: &*NSString::from_str("backgroundColor")
        ];
        let set: unsafe extern "C" fn(*const AnyObject, Sel, *const AnyObject) =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        set(Retained::as_ptr(&fade), sel!(setFromValue:), from);
        let _: () = msg_send![&*fade, setDuration: seconds];
        if let Some(timing) = objc2::runtime::AnyClass::get(c"CAMediaTimingFunction") {
            let ease: Retained<AnyObject> =
                msg_send![timing, functionWithName: &*NSString::from_str("easeOut")];
            let _: () = msg_send![&*fade, setTimingFunction: &*ease];
        }
        let _: () = msg_send![layer, addAnimation: &*fade, forKey: &*NSString::from_str("fill")];
    }
    FADES.with(|f| f.set(f.get() + 1));
}

/// A shape layer under everything else `host` (a view's layer) draws. `None` if Core Animation's class is missing.
pub fn shape_sublayer(host: &AnyObject) -> Option<Retained<AnyObject>> {
    let class = objc2::runtime::AnyClass::get(c"CAShapeLayer")?;
    unsafe {
        let shape: Retained<AnyObject> = msg_send![class, layer];
        let _: () = msg_send![host, insertSublayer: &*shape, atIndex: 0u32];
        Some(shape)
    }
}

/// Gives a shape layer its outline and fill. `fade`: the fill changes over that many seconds from what it shows now
/// (Core Animation runs it; nothing per frame here); `None` snaps. The outline always snaps.
pub fn set_shape(shape: &AnyObject, path: &NSBezierPath, fill: &NSColor, fade: Option<f64>) {
    use std::ffi::c_void;
    let Some(transaction) = objc2::runtime::AnyClass::get(c"CATransaction") else {
        return;
    };
    unsafe {
        let _: () = msg_send![transaction, begin];
        let _: () = msg_send![transaction, setDisableActions: fade.is_none()];
        if let Some(seconds) = fade {
            let _: () = msg_send![transaction, setAnimationDuration: seconds];
            FADES.with(|f| f.set(f.get() + 1));
        }
        // Untyped sends: a `CGPathRef` isn't an Objective-C object, and typed sends check the encoding.
        let get: unsafe extern "C" fn(*const c_void, Sel) -> *const c_void =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let set: unsafe extern "C" fn(*const c_void, Sel, *const c_void) =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let cg_path = get(std::ptr::from_ref(path).cast(), sel!(CGPath)); // NSBezierPath.CGPath: macOS 14
        set(std::ptr::from_ref(shape).cast(), sel!(setPath:), cg_path);
        let color = fill.CGColor();
        let _: () = msg_send![shape, setFillColor: &*color];
        let _: () = msg_send![transaction, commit];
    }
}

/// Which of a view's corners its layer rounds: all four, or the lower two only (`lower_only`; y runs down in our
/// views, so those are Core Animation's max-y corners).
pub fn round_corners(view: &NSView, lower_only: bool) {
    let layer: Option<Retained<AnyObject>> = unsafe { msg_send![view, layer] };
    if let Some(layer) = layer {
        let mask: usize = if lower_only { 4 | 8 } else { 15 };
        let _: () = unsafe { msg_send![&*layer, setMaskedCorners: mask] };
    }
}

/// Whether the view shows in a dark appearance.
pub fn is_dark(view: &NSView) -> bool {
    use objc2_app_kit::{
        NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    };
    let (light, dark) = unsafe { (NSAppearanceNameAqua, NSAppearanceNameDarkAqua) };
    let names = objc2_foundation::NSArray::from_slice(&[light, dark]);
    view.effectiveAppearance()
        .bestMatchFromAppearancesWithNames(&names)
        .is_some_and(|n| n.isEqualToString(dark))
}

/// A layer's fill (clear when `None`), border (color and width, drawn inside the bounds) and corner radius. Call from
/// an `on_layer` closure, where colors resolve for the view's appearance.
pub fn style_layer(
    layer: &AnyObject,
    fill: Option<&NSColor>,
    border: Option<(&NSColor, f64)>,
    radius: f64,
) {
    let clear = NSColor::clearColor();
    let fill = fill.unwrap_or(&clear).CGColor();
    let (border_color, border_width) = border.unwrap_or((&clear, 0.0));
    let border_color = border_color.CGColor();
    unsafe {
        let _: () = msg_send![layer, setBackgroundColor: &*fill];
        let _: () = msg_send![layer, setBorderColor: &*border_color];
        let _: () = msg_send![layer, setBorderWidth: border_width];
        let _: () = msg_send![layer, setCornerRadius: radius];
    }
}

pub fn fill_rounded(rect: NSRect, radius: f64, color: &NSColor) {
    color.setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, radius, radius).fill();
}

pub fn symbol(name: &str, description: &str) -> Option<Retained<NSImage>> {
    NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        Some(&NSString::from_str(description)),
    )
}

/// `image` turned a quarter (a row of dots made a column), still a template image that takes the control's tint.
#[allow(deprecated)] // `lockFocus`: the one way to draw into an image here without a block
pub fn upright(image: Option<&NSImage>) -> Option<Retained<NSImage>> {
    let image = image?;
    let size = image.size();
    let side = size.width.max(size.height);
    let out = NSImage::initWithSize(NSImage::alloc(), NSSize::new(side, side));
    out.lockFocus();
    let turn = objc2_foundation::NSAffineTransform::transform();
    turn.translateXBy_yBy(side / 2.0, side / 2.0);
    turn.rotateByDegrees(90.0);
    objc2_app_kit::NSAffineTransformNSAppKitAdditions::concat(&*turn);
    image.drawInRect(rect(
        -size.width / 2.0,
        -size.height / 2.0,
        size.width,
        size.height,
    ));
    out.unlockFocus();
    out.setTemplate(true);
    Some(out)
}

/// A symbol drawn in its own colors (one per layer, e.g. the arrow, then the circle of `arrow.down.circle.fill`). A
/// toolbar button's bezel ignores `contentTintColor`, so a colored state needs a colored image (not a template).
pub fn colored_symbol(
    name: &str,
    description: &str,
    palette: &[&NSColor],
) -> Option<Retained<NSImage>> {
    let image = symbol(name, description)?;
    let colors: Vec<Retained<NSColor>> =
        palette.iter().map(|c| objc2::Message::retain(*c)).collect();
    let config = objc2_app_kit::NSImageSymbolConfiguration::configurationWithPaletteColors(
        &objc2_foundation::NSArray::from_retained_slice(&colors),
    );
    image.imageWithSymbolConfiguration(&config)
}

/// A button's symbol, label and tooltip, in `palette`'s colors (a template image, taking the bezel's color, without).
pub fn set_button_symbol_colored(
    button: &NSButton,
    symbol_name: &str,
    label: &str,
    palette: Option<&[&NSColor]>,
) {
    let image = match palette {
        Some(p) => colored_symbol(symbol_name, label, p),
        None => symbol(symbol_name, label),
    };
    if let Some(img) = image {
        button.setImage(Some(&img));
    }
    button.setToolTip(Some(&NSString::from_str(label)));
    button.setAccessibilityLabel(Some(&NSString::from_str(label)));
}

/// Corner radius + clipping on a layer-backed view (the content area clips the WKWebView to rounded corners).
pub fn clip_corners(view: &NSView, radius: f64) {
    view.setWantsLayer(true);
    let layer: Option<Retained<AnyObject>> = unsafe { msg_send![view, layer] };
    if let Some(layer) = layer {
        unsafe {
            let _: () = msg_send![&*layer, setCornerRadius: radius];
            let _: () = msg_send![&*layer, setMasksToBounds: true];
            let _: () = msg_send![&*layer, setCornerCurve: &*NSString::from_str("continuous")];
        }
    }
}

pub fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w.max(0.0), h.max(0.0)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mouse {
    Down {
        clicks: isize,
    },
    Up,
    Entered,
    Exited,
    /// Middle button (closes tabs).
    OtherUp,
}

type Paint = Box<dyn Fn(&NSView, NSRect)>;
type LayerStyle = Box<dyn Fn(&NSView, &AnyObject)>;
type Layout = Box<dyn Fn(&NSView)>;
type MouseHandler = Box<dyn Fn(&NSView, Mouse)>;
type MenuFn = Box<dyn Fn() -> Retained<objc2_app_kit::NSMenu>>;
type Press = Box<dyn Fn()>;
type KeyHandler = Box<dyn Fn(&NSView, u16) -> bool>;
/// Scroll wheel: the vertical delta in points (positive: towards the top) → handled.
type ScrollHandler = Box<dyn Fn(&NSView, f64) -> bool>;
/// A link or text dropped on the view (its address or the text) → taken.
type DropHandler = Box<dyn Fn(&NSView, String) -> bool>;
/// The file a drag from the view carries, if it carries one now.
type DragFile = Box<dyn Fn() -> Option<std::path::PathBuf>>;

#[cfg(feature = "test-hooks")]
thread_local! {
    /// Test hooks: where a pretended pointer is (window coordinates), from `PwView::pretend_mouse`.
    static PRETEND_POINTER: std::cell::Cell<Option<(f64, f64)>> = const { std::cell::Cell::new(None) };
}

#[derive(Default)]
pub struct PwViewIvars {
    paint: RefCell<Option<Paint>>,
    /// Sets layer properties (fill, border) instead of drawing; see `on_layer`.
    layer_style: RefCell<Option<LayerStyle>>,
    layout: RefCell<Option<Layout>>,
    mouse: RefCell<Option<MouseHandler>>,
    press: RefCell<Option<Press>>,
    /// Keyboard handler (key code → handled). A view with one accepts first responder.
    keys: RefCell<Option<KeyHandler>>,
    scroll: RefCell<Option<ScrollHandler>>,
    drop: RefCell<Option<DropHandler>>,
    /// Dragged, the view hands over a file (as a file dragged from Finder): `on_drag_file`.
    drag_file: RefCell<Option<DragFile>>,
    /// Where the mouse went down (window coordinates) while no drag has begun from that press.
    drag_from: std::cell::Cell<Option<(f64, f64)>>,
    /// Pass mouse events through to the view below (e.g. an overlay that only draws a border).
    passthrough: std::cell::Cell<bool>,
    /// Presses on its texts and pictures are its own (`set_owns_presses`).
    owns_presses: std::cell::Cell<bool>,
    /// Dragging empty space moves the window (tab row background).
    moves_window: std::cell::Cell<bool>,
    tracking: RefCell<Option<Retained<NSTrackingArea>>>,
    /// The pointer is over the view, as its mouse handler last heard (`Entered` without an `Exited` since).
    pointer_in: std::cell::Cell<bool>,
    /// Builds the context menu on right-click / control-click.
    context_menu: RefCell<Option<MenuFn>>,
    /// The pointer's moves over the view make events (the window's filter takes them), and it is drawn as this there.
    pointer: RefCell<Option<Retained<objc2_app_kit::NSCursor>>>,
}

define_class!(
    /// A view that delegates drawing, layout, mouse events and the accessibility "press" action to Rust closures.
    /// Flipped coordinates (origin at top left).
    #[unsafe(super(NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWView"]
    #[ivars = PwViewIvars]
    pub struct PwView;

    impl PwView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            if let Some(p) = self.ivars().paint.borrow().as_ref() {
                p(self, dirty);
            }
        }

        /// A view that doesn't paint holds no backing store: AppKit calls `updateLayer` instead of `drawRect:`
        /// (a window-sized view that draws nothing would otherwise keep a window-sized bitmap).
        #[unsafe(method(wantsUpdateLayer))]
        fn wants_update_layer(&self) -> bool {
            self.ivars().paint.borrow().is_none()
        }

        /// Layer colors are resolved once (a CGColor doesn't follow the appearance): style the layer again.
        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn view_did_change_effective_appearance(&self) {
            unsafe {
                let _: () = msg_send![super(self), viewDidChangeEffectiveAppearance];
            }
            if self.ivars().layer_style.borrow().is_some() {
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(updateLayer))]
        fn update_layer(&self) {
            if let Some(style) = self.ivars().layer_style.borrow().as_ref() {
                let layer: Option<Retained<AnyObject>> = unsafe { msg_send![self, layer] };
                if let Some(layer) = layer {
                    style(self, &layer);
                }
            }
        }

        #[unsafe(method(resizeSubviewsWithOldSize:))]
        fn resize_subviews(&self, _old: NSSize) {
            if let Some(l) = self.ivars().layout.borrow().as_ref() {
                l(self);
            }
        }

        #[unsafe(method(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> *mut NSView {
            if self.ivars().passthrough.get() {
                return std::ptr::null_mut();
            }
            let hit: *mut NSView = unsafe { msg_send![super(self), hitTest: point] };
            if self.ivars().owns_presses.get() && !hit.is_null() {
                // A label or an image in it is the view's: it takes the press (and says the window doesn't move
                // from there). A view of ours inside it (a button, with its symbol in it) keeps its own: the nearest
                // one above what was hit.
                let me = self as *const Self as *const NSView;
                let mut at: Option<Retained<NSView>> = Some(unsafe { Retained::retain(hit) }.unwrap());
                while let Some(v) = at {
                    if std::ptr::eq(&*v, me) {
                        break;
                    }
                    if v.downcast_ref::<PwView>().is_some() {
                        return Retained::as_ptr(&v) as *mut NSView;
                    }
                    at = unsafe { v.superview() };
                }
                return me as *mut NSView;
            }
            hit
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn mouse_down_can_move_window(&self) -> bool {
            self.ivars().moves_window.get()
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _e: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, e: &NSEvent) {
            let at = e.locationInWindow();
            self.ivars().drag_from.set(Some((at.x, at.y)));
            if !self.emit(Mouse::Down { clicks: e.clickCount() }) {
                unsafe { msg_send![super(self), mouseDown: e] }
            }
        }

        #[unsafe(method(draggingEntered:))]
        fn dragging_entered(&self, info: &objc2::runtime::ProtocolObject<dyn objc2_app_kit::NSDraggingInfo>) -> objc2_app_kit::NSDragOperation {
            drop_operation(self.ivars().drop.borrow().is_some(), info)
        }

        #[unsafe(method(draggingUpdated:))]
        fn dragging_updated(&self, info: &objc2::runtime::ProtocolObject<dyn objc2_app_kit::NSDraggingInfo>) -> objc2_app_kit::NSDragOperation {
            drop_operation(self.ivars().drop.borrow().is_some(), info)
        }

        #[unsafe(method(performDragOperation:))]
        fn perform_drag(&self, info: &objc2::runtime::ProtocolObject<dyn objc2_app_kit::NSDraggingInfo>) -> Bool {
            let Some(text) = dropped_text(info) else {
                return Bool::NO;
            };
            let taken = self.ivars().drop.borrow().as_ref().is_some_and(|f| f(self, text));
            Bool::new(taken)
        }

        /// A view with a file to give (`on_drag_file`): a press moved a few points starts dragging the file. The drag
        /// takes the mouse up with it, so the press's own action (on `Mouse::Up`) doesn't happen.
        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, e: &NSEvent) {
            if self.ivars().drag_file.borrow().is_none() {
                return unsafe { msg_send![super(self), mouseDragged: e] };
            }
            let Some((x, y)) = self.ivars().drag_from.get() else { return };
            let at = e.locationInWindow();
            if (at.x - x).hypot(at.y - y) < DRAG_START {
                return;
            }
            self.ivars().drag_from.set(None);
            let path = self.ivars().drag_file.borrow().as_ref().and_then(|f| f());
            if let Some(path) = path {
                begin_file_drag(self, e, &path);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, e: &NSEvent) {
            if !self.emit(Mouse::Up) {
                unsafe { msg_send![super(self), mouseUp: e] }
            }
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, e: &NSEvent) {
            if !self.emit(Mouse::OtherUp) {
                unsafe { msg_send![super(self), otherMouseUp: e] }
            }
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _e: &NSEvent) {
            self.emit(Mouse::Entered);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _e: &NSEvent) {
            self.emit(Mouse::Exited);
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            unsafe {
                let _: () = msg_send![super(self), updateTrackingAreas];
            }
            let moves = self.ivars().pointer.borrow().is_some();
            if self.ivars().mouse.borrow().is_none() && !moves {
                return;
            }
            if let Some(old) = self.ivars().tracking.borrow_mut().take() {
                self.removeTrackingArea(&old);
            }
            // A new area starts out thinking the pointer is outside, so it never tells of leaving a view the
            // pointer was over (a button that moved when clicked kept its hover). Over the view still: the area is
            // told so, and tells when it leaves. Gone from it (the view moved away): it is told now, once this
            // round of AppKit's work is done.
            let was_in = self.ivars().pointer_in.get();
            let still_in = was_in && self.pointer_inside();
            let mut options = NSTrackingAreaOptions::MouseEnteredAndExited
                | NSTrackingAreaOptions::ActiveInActiveApp
                | NSTrackingAreaOptions::InVisibleRect;
            if still_in {
                options |= NSTrackingAreaOptions::AssumeInside;
            }
            if moves {
                options |= NSTrackingAreaOptions::MouseMoved;
            }
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    NSTrackingArea::alloc(),
                    self.bounds(),
                    options,
                    Some(self),
                    None,
                )
            };
            self.addTrackingArea(&area);
            *self.ivars().tracking.borrow_mut() = Some(area);
            if was_in && !still_in {
                let view = objc2::Message::retain(self);
                crate::window::defer(move || {
                    if view.ivars().pointer_in.get() && !view.pointer_inside() {
                        view.emit(Mouse::Exited);
                    }
                });
            }
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            if let Some(cursor) = &*self.ivars().pointer.borrow() {
                self.addCursorRect_cursor(self.bounds(), cursor);
            }
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            self.ivars().keys.borrow().is_some()
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            self.setNeedsDisplay(true);
            self.ivars().keys.borrow().is_some()
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            self.setNeedsDisplay(true);
            true
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, e: &NSEvent) {
            let handled = self.ivars().keys.borrow().as_ref().is_some_and(|k| k(self, e.keyCode()));
            if !handled {
                unsafe { msg_send![super(self), keyDown: e] }
            }
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, e: &NSEvent) {
            // A mouse wheel reports lines; a trackpad, points.
            let dy = if e.hasPreciseScrollingDeltas() {
                e.scrollingDeltaY()
            } else {
                e.scrollingDeltaY() * 16.0
            };
            let handled = self.ivars().scroll.borrow().as_ref().is_some_and(|f| f(self, dy));
            if !handled {
                unsafe { msg_send![super(self), scrollWheel: e] }
            }
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu_for_event(&self, _e: &NSEvent) -> Option<Retained<objc2_app_kit::NSMenu>> {
            self.ivars().context_menu.borrow().as_ref().map(|f| f())
        }

        #[unsafe(method(accessibilityPerformPress))]
        fn accessibility_perform_press(&self) -> Bool {
            match self.ivars().press.borrow().as_ref() {
                Some(p) => {
                    p();
                    Bool::YES
                }
                None => Bool::NO,
            }
        }
    }

    unsafe impl NSObjectProtocol for PwView {}

    unsafe impl NSDraggingSource for PwView {
        /// A file dragged from the view is copied where it goes (a page takes it as a file the user chose).
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn source_operations(
            &self,
            _session: &objc2_app_kit::NSDraggingSession,
            _context: objc2_app_kit::NSDraggingContext,
        ) -> objc2_app_kit::NSDragOperation {
            objc2_app_kit::NSDragOperation::Copy
        }
    }
);

/// How far a press must move before it drags (points).
const DRAG_START: f64 = 4.0;

/// Starts dragging the file at `path` from `view`: what a drag from Finder carries (its address), its icon under the
/// pointer.
fn begin_file_drag(view: &PwView, e: &NSEvent, path: &std::path::Path) {
    let url =
        objc2_foundation::NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let writer =
        objc2::runtime::ProtocolObject::<dyn objc2_app_kit::NSPasteboardWriting>::from_ref(&*url);
    let item = objc2_app_kit::NSDraggingItem::initWithPasteboardWriter(
        objc2_app_kit::NSDraggingItem::alloc(),
        writer,
    );
    let icon =
        NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(&path.to_string_lossy()));
    let at = view.convertPoint_fromView(e.locationInWindow(), None);
    unsafe {
        item.setDraggingFrame_contents(rect(at.x - 16.0, at.y - 16.0, 32.0, 32.0), Some(&icon))
    };
    let items = objc2_foundation::NSArray::from_retained_slice(&[item]);
    let source = objc2::runtime::ProtocolObject::<dyn NSDraggingSource>::from_ref(view);
    view.beginDraggingSessionWithItems_event_source(&items, e, source);
}

impl PwView {
    pub fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(PwViewIvars::default());
        unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] }
    }

    pub fn on_paint(&self, f: impl Fn(&NSView, NSRect) + 'static) -> &Self {
        *self.ivars().paint.borrow_mut() = Some(Box::new(f));
        self.setNeedsDisplay(true);
        self
    }

    /// Styles the view's layer (see `style_layer`) instead of painting it: no backing store. Runs again on
    /// `setNeedsDisplay` and when the appearance changes (colors are resolved for the view's appearance then). The
    /// layer is the view's own, so property changes don't animate.
    pub fn on_layer(&self, f: impl Fn(&NSView, &AnyObject) + 'static) -> &Self {
        *self.ivars().layer_style.borrow_mut() = Some(Box::new(f));
        self.setWantsLayer(true);
        self.setNeedsDisplay(true);
        self
    }

    pub fn on_layout(&self, f: impl Fn(&NSView) + 'static) -> &Self {
        *self.ivars().layout.borrow_mut() = Some(Box::new(f));
        self
    }

    pub fn on_mouse(&self, f: impl Fn(&NSView, Mouse) + 'static) -> &Self {
        *self.ivars().mouse.borrow_mut() = Some(Box::new(f));
        self.updateTrackingAreas();
        self
    }

    /// The pointer's moves over the view come as events from now on, and it looks like `cursor` there.
    pub fn follow_pointer(&self, cursor: Retained<objc2_app_kit::NSCursor>) -> &Self {
        *self.ivars().pointer.borrow_mut() = Some(cursor);
        self.updateTrackingAreas();
        self
    }

    pub fn on_keys(&self, f: impl Fn(&NSView, u16) -> bool + 'static) -> &Self {
        *self.ivars().keys.borrow_mut() = Some(Box::new(f));
        self
    }

    /// Dragged, the view gives the file `f` names (if it names one then), as a file dragged from Finder: a page or an
    /// app it is dropped on takes it. The press's own action belongs on `Mouse::Up`, which a drag doesn't get.
    pub fn on_drag_file(&self, f: impl Fn() -> Option<std::path::PathBuf> + 'static) -> &Self {
        *self.ivars().drag_file.borrow_mut() = Some(Box::new(f));
        self
    }

    /// Takes links (and text) dropped on the view: the handler gets the address (or the text).
    pub fn on_drop(&self, f: impl Fn(&NSView, String) -> bool + 'static) -> &Self {
        *self.ivars().drop.borrow_mut() = Some(Box::new(f));
        let kinds = unsafe {
            [
                objc2_app_kit::NSPasteboardTypeURL,
                objc2_app_kit::NSPasteboardTypeString,
            ]
        };
        let types = objc2_foundation::NSArray::from_slice(&kinds);
        self.registerForDraggedTypes(&types);
        self
    }

    /// Scroll wheel handler (vertical delta in points, positive towards the top → handled); unhandled scrolls go up
    /// the responder chain.
    pub fn on_scroll(&self, f: impl Fn(&NSView, f64) -> bool + 'static) -> &Self {
        *self.ivars().scroll.borrow_mut() = Some(Box::new(f));
        self
    }

    /// True while this view is its window's first responder (for drawing a focus ring).
    pub fn has_focus(&self) -> bool {
        self.window()
            .and_then(|w| w.firstResponder())
            .is_some_and(|r| {
                std::ptr::eq(
                    Retained::as_ptr(&r) as *const AnyObject,
                    self as *const Self as *const AnyObject,
                )
            })
    }

    /// Context menu for a right click in the window's title bar area. The tab strip sits under the transparent
    /// title bar, which swallows right clicks before they reach our views, so `sendEvent:` routes them here.
    pub fn titlebar_context_menu(self_mtm: MainThreadMarker, event: &NSEvent) -> bool {
        let Some(window) = event.window(self_mtm) else {
            return false;
        };
        let Some(content) = window.contentView() else {
            return false;
        };
        let point = event.locationInWindow();
        let Some(frame) = (unsafe { content.superview() }) else {
            return false;
        };
        let local = frame.convertPoint_fromView(point, None);
        let hit: Option<Retained<NSView>> = unsafe { msg_send![&*content, hitTest: local] };
        let mut view = hit;
        while let Some(v) = view {
            if let Some(button) = v.downcast_ref::<HoldButton>() {
                if button.isEnabled() {
                    button.show_menu();
                }
                return true;
            }
            if let Some(pw) = v.downcast_ref::<PwView>() {
                // An empty menu: nothing here for this spot (e.g. between bookmarks); ask the view under it.
                let menu = pw.ivars().context_menu.borrow().as_ref().map(|f| f());
                if let Some(menu) = menu.filter(|m| m.numberOfItems() > 0) {
                    objc2_app_kit::NSMenu::popUpContextMenu_withEvent_forView(&menu, event, &v);
                    return true;
                }
            }
            view = unsafe { v.superview() };
        }
        false
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// Builds the view's context menu, as a right click would.
    pub fn context_menu(&self) -> Option<Retained<objc2_app_kit::NSMenu>> {
        self.ivars().context_menu.borrow().as_ref().map(|f| f())
    }

    pub fn on_context_menu(
        &self,
        f: impl Fn() -> Retained<objc2_app_kit::NSMenu> + 'static,
    ) -> &Self {
        *self.ivars().context_menu.borrow_mut() = Some(Box::new(f));
        self
    }

    pub fn on_press(&self, f: impl Fn() + 'static) -> &Self {
        *self.ivars().press.borrow_mut() = Some(Box::new(f));
        self
    }

    pub fn set_passthrough(&self, v: bool) -> &Self {
        self.ivars().passthrough.set(v);
        self
    }

    /// Presses on its texts and pictures go to the view itself (a tab: a press on its title is the tab's, and the
    /// window never moves from there); views of ours inside it keep theirs.
    pub fn set_owns_presses(&self, v: bool) -> &Self {
        self.ivars().owns_presses.set(v);
        self
    }

    pub fn set_moves_window(&self, v: bool) -> &Self {
        self.ivars().moves_window.set(v);
        self
    }

    /// Runs the layout closure now.
    pub fn relayout(&self) {
        if let Some(l) = self.ivars().layout.borrow().as_ref() {
            l(self);
        }
    }

    pub fn set_accessibility(&self, role: &NSAccessibilityRole, label: &str) {
        self.setAccessibilityElement(true);
        self.setAccessibilityRole(Some(role));
        self.setAccessibilityLabel(Some(&NSString::from_str(label)));
    }

    /// True if a mouse handler consumed the event.
    /// Test hooks: the view's mouse handler, as the pointer would call it (hover without moving the real pointer).
    #[cfg(feature = "test-hooks")]
    pub fn pretend_mouse(&self, m: Mouse) {
        // The pretended pointer stays where it was put (the view's middle, in its window) when the view moves.
        match m {
            Mouse::Entered => {
                let b = self.bounds();
                let middle = objc2_foundation::NSPoint::new(
                    b.origin.x + b.size.width / 2.0,
                    b.origin.y + b.size.height / 2.0,
                );
                let at = self.convertPoint_toView(middle, None);
                PRETEND_POINTER.with(|p| p.set(Some((at.x, at.y))));
            }
            Mouse::Exited => PRETEND_POINTER.with(|p| p.set(None)),
            _ => {}
        }
        self.emit(m);
    }

    /// Test hooks: the pointer is over the view, as its mouse handler last heard.
    #[cfg(feature = "test-hooks")]
    pub fn pointer_in(&self) -> bool {
        self.ivars().pointer_in.get()
    }

    /// The pointer is over the view's visible part now (its window's last known pointer position).
    fn pointer_inside(&self) -> bool {
        let Some(window) = self.window() else {
            return false;
        };
        if self.isHiddenOrHasHiddenAncestor() {
            return false;
        }
        let at = window.mouseLocationOutsideOfEventStream();
        // A test's pretended pointer, where it put one (its windows never see the real one).
        #[cfg(feature = "test-hooks")]
        let at = PRETEND_POINTER
            .with(std::cell::Cell::get)
            .map_or(at, |(x, y)| objc2_foundation::NSPoint::new(x, y));
        let p = self.convertPoint_fromView(at, None);
        objc2_foundation::NSPointInRect(p, self.visibleRect())
    }

    fn emit(&self, m: Mouse) -> bool {
        match m {
            Mouse::Entered => self.ivars().pointer_in.set(true),
            Mouse::Exited => self.ivars().pointer_in.set(false),
            _ => {}
        }
        let guard = self.ivars().mouse.borrow();
        match guard.as_ref() {
            Some(h) => {
                h(self, m);
                true
            }
            None => false,
        }
    }
}

pub struct TargetIvars {
    action: Box<dyn Fn()>,
}

define_class!(
    /// Closure target for AppKit target-action. The owner must keep it alive (controls hold targets weakly).
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWTarget"]
    #[ivars = TargetIvars]
    pub struct Target;

    impl Target {
        #[unsafe(method(fire:))]
        fn fire(&self, _sender: Option<&AnyObject>) {
            (self.ivars().action)();
        }
    }
);

impl Target {
    pub fn new(mtm: MainThreadMarker, action: impl Fn() + 'static) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetIvars {
            action: Box::new(action),
        });
        unsafe { msg_send![super(this), init] }
    }

    pub fn selector() -> Sel {
        sel!(fire:)
    }
}

pub struct HoldButtonIvars {
    menu: Box<dyn Fn() -> Option<Retained<objc2_app_kit::NSMenu>>>,
}

define_class!(
    /// A toolbar button with a menu behind it, as back and forward have: a click does the button's action; held a
    /// moment, dragged down off it, or right-clicked, it opens its menu (made when it opens) under it instead.
    #[unsafe(super(NSButton, objc2_app_kit::NSControl, NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWHoldButton"]
    #[ivars = HoldButtonIvars]
    pub struct HoldButton;

    impl HoldButton {
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            if !self.isEnabled() {
                return;
            }
            let app = objc2_app_kit::NSApplication::sharedApplication(self.mtm());
            let deadline = objc2_foundation::NSDate::dateWithTimeIntervalSinceNow(HOLD_FOR_MENU);
            self.highlight(true);
            loop {
                let next = unsafe {
                    app.nextEventMatchingMask_untilDate_inMode_dequeue(
                        objc2_app_kit::NSEventMask::LeftMouseUp | objc2_app_kit::NSEventMask::LeftMouseDragged,
                        Some(&deadline),
                        objc2_app_kit::NSEventTrackingRunLoopMode,
                        true,
                    )
                };
                let Some(event) = next else {
                    // Held: the menu.
                    self.highlight(false);
                    self.show_menu();
                    return;
                };
                let at = self.convertPoint_fromView(event.locationInWindow(), None);
                let inside = self.mouse_inRect(at, self.bounds());
                if event.r#type() == objc2_app_kit::NSEventType::LeftMouseUp {
                    self.highlight(false);
                    if inside {
                        unsafe { self.sendAction_to(self.action(), self.target().as_deref()) };
                    }
                    return;
                }
                // Dragged off it: down opens the menu at once; elsewhere the button lets go (no click on release).
                let bounds = self.bounds();
                let below = if self.isFlipped() { at.y > bounds.size.height } else { at.y < 0.0 };
                if !inside && below {
                    self.highlight(false);
                    self.show_menu();
                    return;
                }
                self.highlight(inside);
            }
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _event: &NSEvent) {
            if self.isEnabled() {
                self.show_menu();
            }
        }
    }
);

/// How long a toolbar button is held before its menu opens (as other browsers do).
const HOLD_FOR_MENU: f64 = 0.45;

impl HoldButton {
    /// Opens the button's menu under it; nothing when there's nothing to list.
    pub fn show_menu(&self) {
        let Some(menu) = (self.ivars().menu)() else {
            return;
        };
        if menu.numberOfItems() == 0 {
            return;
        }
        let b = self.bounds();
        let y = if self.isFlipped() {
            b.size.height + 4.0
        } else {
            -4.0
        };
        menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(0.0, y), Some(self));
    }
}

/// An icon button (as `icon_button`) with a menu behind it (`HoldButton`): `menu` makes it each time it opens.
pub fn hold_icon_button(
    mtm: MainThreadMarker,
    symbol_name: &str,
    label: &str,
    action: impl Fn() + 'static,
    menu: impl Fn() -> Option<Retained<objc2_app_kit::NSMenu>> + 'static,
) -> (Retained<NSButton>, Retained<Target>) {
    let target = Target::new(mtm, action);
    let this = HoldButton::alloc(mtm).set_ivars(HoldButtonIvars {
        menu: Box::new(menu),
    });
    let button: Retained<HoldButton> = unsafe { msg_send![super(this), init] };
    let image = symbol(symbol_name, label).unwrap_or_default();
    button.setImage(Some(&image));
    button.setImagePosition(objc2_app_kit::NSCellImagePosition::ImageOnly);
    unsafe {
        button.setTarget(Some(&target));
        button.setAction(Some(Target::selector()));
    }
    button.setBezelStyle(NSBezelStyle::AccessoryBarAction);
    button.setShowsBorderOnlyWhileMouseInside(true);
    button.setToolTip(Some(&NSString::from_str(label)));
    button.setAccessibilityLabel(Some(&NSString::from_str(label)));
    (Retained::into_super(button), target)
}

/// Icon button with an SF Symbol. Returns the target too; the caller must keep it (NSButton holds it weakly).
pub fn icon_button(
    mtm: MainThreadMarker,
    symbol_name: &str,
    label: &str,
    action: impl Fn() + 'static,
) -> (Retained<NSButton>, Retained<Target>) {
    let target = Target::new(mtm, action);
    let image = symbol(symbol_name, label).unwrap_or_default();
    let button = unsafe {
        NSButton::buttonWithImage_target_action(
            &image,
            Some(&target),
            Some(Target::selector()),
            mtm,
        )
    };
    button.setBezelStyle(NSBezelStyle::AccessoryBarAction);
    button.setShowsBorderOnlyWhileMouseInside(true);
    button.setToolTip(Some(&NSString::from_str(label)));
    button.setAccessibilityLabel(Some(&NSString::from_str(label)));
    (button, target)
}

/// The plate that comes up behind a borderless toolbar button under the pointer, and goes as it leaves, fading
/// both ways (Core Animation runs it). It takes no clicks: the button in front of it does. Give it the button's frame.
/// `round`: fully round ends (a circle behind a lone symbol, as the new tab button; a pill behind a wider button, as
/// a bookmark), else a rounded square.
pub fn hover_plate(mtm: MainThreadMarker, button: &NSButton, round: bool) -> Retained<PwView> {
    let plate = PwView::new(mtm);
    plate.set_passthrough(true);
    let hover = std::rc::Rc::new(std::cell::Cell::new(false));
    let h = hover.clone();
    plate.on_layer(move |v, l| {
        let fill = h.get().then(colors::fill_active);
        let b = v.bounds().size;
        let radius = if round {
            b.width.min(b.height) / 2.0
        } else {
            7.0
        };
        style_layer(l, fill.as_deref(), None, radius)
    });
    let button: Retained<NSButton> =
        unsafe { Retained::retain(std::ptr::from_ref(button).cast_mut()) }.expect("a live button");
    plate.on_mouse(move |v, m| {
        let on = match m {
            Mouse::Entered => button.isEnabled(),
            Mouse::Exited => false,
            _ => return,
        };
        if hover.replace(on) == on {
            return;
        }
        if motion_allowed() {
            let layer: Option<Retained<AnyObject>> = unsafe { msg_send![v, layer] };
            if let Some(layer) = layer {
                fade_background(&layer, 0.15);
            }
        }
        v.setNeedsDisplay(true);
    });
    plate
}

#[derive(Clone, Copy)]
pub struct InsetCellIvars {
    /// Room before the content and after it, in points.
    lead: f64,
    trail: f64,
}

define_class!(
    /// A button cell that draws its image and title `lead` in from its frame's start and `trail` from its end (and
    /// counts that room in its size). A borderless button with a pill behind it keeps its content, a cut title's
    /// ellipsis too, clear of the pill's round ends, while the whole frame still takes the click.
    #[unsafe(super(objc2_app_kit::NSButtonCell, objc2_app_kit::NSActionCell, objc2_app_kit::NSCell, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWInsetButtonCell"]
    #[ivars = InsetCellIvars]
    struct InsetButtonCell;

    impl InsetButtonCell {
        #[unsafe(method(drawWithFrame:inView:))]
        fn draw_with_frame(&self, frame: NSRect, view: &NSView) {
            let InsetCellIvars { lead, trail } = *self.ivars();
            let inner = NSRect::new(
                NSPoint::new(frame.origin.x + lead, frame.origin.y),
                NSSize::new((frame.size.width - lead - trail).max(0.0), frame.size.height),
            );
            unsafe { msg_send![super(self), drawWithFrame: inner, inView: view] }
        }

        #[unsafe(method(cellSize))]
        fn cell_size(&self) -> NSSize {
            let size: NSSize = unsafe { msg_send![super(self), cellSize] };
            NSSize::new(size.width + self.ivars().lead + self.ivars().trail, size.height)
        }
    }
);

/// A borderless button titled `title` whose content sits `lead` in from its start and `trail` from its end (see
/// `InsetButtonCell`).
pub fn inset_button(
    mtm: MainThreadMarker,
    title: &str,
    lead: f64,
    trail: f64,
) -> Retained<NSButton> {
    let cell = InsetButtonCell::alloc(mtm).set_ivars(InsetCellIvars { lead, trail });
    let cell: Retained<InsetButtonCell> =
        unsafe { msg_send![super(cell), initTextCell: &*NSString::from_str(title)] };
    let button = NSButton::new(mtm);
    button.setCell(Some(&cell));
    button.setTitle(&NSString::from_str(title));
    button.setBordered(false);
    button
}

pub fn set_button_symbol(button: &NSButton, symbol_name: &str, label: &str) {
    if let Some(img) = symbol(symbol_name, label) {
        button.setImage(Some(&img));
    }
    button.setToolTip(Some(&NSString::from_str(label)));
    button.setAccessibilityLabel(Some(&NSString::from_str(label)));
}

/// Text from a page or an agent (a field's name, a title, a site, a reason) made fit for one line of the browser's
/// own bars: line breaks, tabs and other control characters become spaces, characters that change the direction
/// of what follows (U+202A–U+202E, U+2066–U+2069, the marks U+200E, U+200F, U+061C) are taken out, and runs of
/// spaces become one. Such text can't draw a second line in the bar, or show itself reversed.
pub fn one_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        if matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{61c}')
        {
            continue;
        }
        if c.is_control() || c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    out
}

/// Text whose line breaks and direction marks the user must see, not have applied (what an agent's send would put
/// in a form): a line break becomes ⏎, a direction mark ⟨RTL⟩, ⟨LTR⟩ or ⟨/⟩ (its end), any other control character
/// U+FFFD. Then `one_line` has nothing left to take out silently.
pub fn visible_marks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' | '\u{2028}' | '\u{2029}' => out.push('⏎'),
            '\t' => out.push(' '),
            '\u{202b}' | '\u{202e}' | '\u{2067}' | '\u{200f}' | '\u{61c}' => out.push_str("⟨RTL⟩"),
            '\u{202a}' | '\u{202d}' | '\u{2066}' | '\u{200e}' => out.push_str("⟨LTR⟩"),
            '\u{202c}' | '\u{2068}' | '\u{2069}' => out.push_str("⟨/⟩"),
            c if c.is_control() => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

/// The height a wrapping label needs in a frame `width` wide, measured as it draws. AppKit's fitting size with a
/// preferred width lets a line run a few points past that width, so a text that just fits that way wraps one line
/// more once drawn in a frame of that width, and its last line falls outside its frame.
pub fn wrapped_height(label: &NSTextField, width: f64) -> f64 {
    label.setPreferredMaxLayoutWidth(width);
    match label.cell() {
        Some(cell) => cell
            .cellSizeForBounds(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(width, 1e6)))
            .height
            .ceil(),
        None => label.fittingSize().height.ceil(),
    }
}

/// Where a label's text starts in its frame (its cell's own inset).
pub const LABEL_TEXT_INSET: f64 = 2.0;

pub fn label(mtm: MainThreadMarker, text: &str, size: f64) -> Retained<NSTextField> {
    let l = NSTextField::labelWithString(&NSString::from_str(text), mtm);
    l.setFont(Some(&NSFont::systemFontOfSize(size)));
    l.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    l
}

pub fn image_view(mtm: MainThreadMarker, image: Option<&NSImage>) -> Retained<NSImageView> {
    let v = NSImageView::new(mtm);
    v.setImage(image);
    v
}

define_class!(
    /// An image view that takes no clicks: they reach the view under it (which decides what a click on the image
    /// means). A plain image view swallows the first click in a window that isn't key.
    #[unsafe(super(NSImageView, objc2_app_kit::NSControl, NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWPassiveImageView"]
    struct PassiveImageView;

    impl PassiveImageView {
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }

        /// Whether a press here may move the window is the view under it's to say, as the press is.
        #[unsafe(method(mouseDownCanMoveWindow))]
        fn mouse_down_can_move_window(&self) -> bool {
            unsafe { self.superview() }.is_some_and(|v| v.mouseDownCanMoveWindow())
        }
    }
);

define_class!(
    /// A label that takes no clicks: they reach the view under it (a row that is clicked, dragged or double-clicked
    /// as a whole).
    #[unsafe(super(NSTextField, objc2_app_kit::NSControl, NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWPassiveLabel"]
    struct PassiveLabel;

    impl PassiveLabel {
        #[unsafe(method(hitTest:))]
        fn hit_test(&self, _point: NSPoint) -> *mut NSView {
            std::ptr::null_mut()
        }

        /// Whether a press here may move the window is the view under it's to say, as the press is (a plain
        /// label says yes: in a tab, its title made the window move from most of the tab).
        #[unsafe(method(mouseDownCanMoveWindow))]
        fn mouse_down_can_move_window(&self) -> bool {
            unsafe { self.superview() }.is_some_and(|v| v.mouseDownCanMoveWindow())
        }
    }
);

/// A press on an empty part of the title bar reached the app: the window server didn't move the window because it was
/// held still (the pointer was on a tab, `TabStrip::hold_window`, and left without saying so). It moves again, and
/// this press moves it, as the server would have.
pub fn move_window_from(view: &NSView) {
    let Some(window) = view.window() else {
        return;
    };
    if window.isMovable() {
        return;
    }
    window.setMovable(true);
    let mtm = MainThreadMarker::from(view);
    if let Some(event) = objc2_app_kit::NSApplication::sharedApplication(mtm).currentEvent()
        && event.r#type() == objc2_app_kit::NSEventType::LeftMouseDown
    {
        window.performWindowDragWithEvent(&event);
    }
}

/// A label (as `label`) whose clicks go to the view under it.
pub fn passive_label(mtm: MainThreadMarker, text: &str, size: f64) -> Retained<NSTextField> {
    let l: Retained<PassiveLabel> = unsafe { msg_send![PassiveLabel::alloc(mtm), init] };
    let l = Retained::into_super(l);
    l.setStringValue(&NSString::from_str(text));
    l.setBezeled(false);
    l.setDrawsBackground(false);
    l.setEditable(false);
    l.setSelectable(false);
    l.setFont(Some(&NSFont::systemFontOfSize(size)));
    l.setTextColor(Some(&objc2_app_kit::NSColor::labelColor()));
    l.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    if let Some(cell) = l.cell() {
        cell.setWraps(false);
        cell.setScrollable(false);
        cell.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    }
    l
}

/// An image view whose clicks go to the view under it (see `PassiveImageView`).
pub fn passive_image_view(mtm: MainThreadMarker, image: Option<&NSImage>) -> Retained<NSImageView> {
    let v: Retained<PassiveImageView> = unsafe { msg_send![PassiveImageView::alloc(mtm), init] };
    let v = Retained::into_super(v);
    v.setImage(image);
    v
}

/// A flat icon button: just the symbol, centered; a circle appears behind it on hover and darkens while pressed.
/// Used where a bezel would be too heavy (tab close).
pub fn circle_button(
    mtm: MainThreadMarker,
    symbol_name: &str,
    label: &str,
    point_size: f64,
    action: impl Fn() + 'static,
) -> Retained<PwView> {
    let view = PwView::new(mtm);
    let hover = std::rc::Rc::new(std::cell::Cell::new(false));
    let pressed = std::rc::Rc::new(std::cell::Cell::new(false));
    let (h, p) = (hover.clone(), pressed.clone());
    view.on_paint(move |v, _| {
        if h.get() || p.get() {
            let b = v.bounds();
            let d = b.size.width.min(b.size.height);
            let circle = rect((b.size.width - d) / 2.0, (b.size.height - d) / 2.0, d, d);
            let color = if p.get() {
                colors::fill_active()
            } else {
                colors::fill_hover()
            };
            fill_rounded(circle, d / 2.0, &color);
        }
    });
    let config = objc2_app_kit::NSImageSymbolConfiguration::configurationWithPointSize_weight(
        point_size,
        unsafe { objc2_app_kit::NSFontWeightSemibold },
    );
    let image = symbol(symbol_name, label).and_then(|i| i.imageWithSymbolConfiguration(&config));
    let icon = image_view(mtm, image.as_deref());
    icon.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
    view.addSubview(&icon);
    let icon_l = icon.clone();
    view.on_layout(move |v| icon_l.setFrame(v.bounds()));
    let action = std::rc::Rc::new(action);
    let (h, p, a) = (hover, pressed, action.clone());
    view.on_mouse(move |v, m| {
        match m {
            Mouse::Entered => h.set(true),
            Mouse::Exited => {
                h.set(false);
                p.set(false);
            }
            Mouse::Down { .. } => {
                // Inactive windows get no hover events; the press itself shows the circle.
                h.set(true);
                p.set(true);
            }
            Mouse::Up => {
                // Dragging out (Exited) cancels the press; releasing over the button fires.
                if p.get() {
                    a();
                }
                p.set(false);
            }
            Mouse::OtherUp => {}
        }
        v.setNeedsDisplay(true);
    });
    view.on_press(move || action());
    view.setToolTip(Some(&NSString::from_str(label)));
    view.set_accessibility(unsafe { objc2_app_kit::NSAccessibilityButtonRole }, label);
    view
}

/// A menu item that runs `action`. The closure target is stored as the item's represented object, so it lives as
/// long as the item (menu items hold their target weakly).
pub fn menu_item(
    mtm: MainThreadMarker,
    title: &str,
    action: impl Fn() + 'static,
) -> Retained<objc2_app_kit::NSMenuItem> {
    let target = Target::new(mtm, action);
    let item = unsafe {
        objc2_app_kit::NSMenuItem::initWithTitle_action_keyEquivalent(
            objc2_app_kit::NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(Target::selector()),
            &NSString::from_str(""),
        )
    };
    unsafe {
        item.setTarget(Some(&target));
        item.setRepresentedObject(Some(&target));
    }
    item
}

#[cfg(test)]
mod tests {
    use super::{one_line, visible_marks};

    #[test]
    fn page_text_is_one_plain_line() {
        assert_eq!(one_line("Card\nnumber"), "Card number");
        assert_eq!(one_line("  a \t\r\n b  "), "a b");
        // A reversed name can't pass for another one.
        assert_eq!(one_line("invoice\u{202e}fdp.exe"), "invoicefdp.exe");
        assert_eq!(one_line("x\u{2067}y\u{2069}\u{200f}"), "xy");
        assert_eq!(one_line("Café Zürich"), "Café Zürich");
    }

    #[test]
    fn a_sends_marks_are_shown_not_applied() {
        assert_eq!(
            visible_marks("Hi\r\nthere\u{202e}gnp.exe\u{202c}\tok\u{7}"),
            "Hi⏎there⟨RTL⟩gnp.exe⟨/⟩ ok\u{fffd}"
        );
        // Nothing left for one_line to drop.
        let shown = visible_marks("a\nb\u{2066}c");
        assert_eq!(one_line(&shown), shown);
    }
}
