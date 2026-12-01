//! A private window's mark on its new tab: a cat's head in glasses, one flat shape in the label color. The head and
//! its ears are one outline; the glasses' rims and bridge and the nose are cut out of it (even-odd fill), so the
//! lenses read as dark glass; the whiskers stand outside the head.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::{NSBezierPath, NSColor};
use objc2_foundation::{NSAffineTransform, NSPoint, NSRect, NSSize, NSString};

use crate::ui::{self, PwView};

/// The drawing's own square (flipped: y grows down, as in the view it goes in).
const BOX: f64 = 100.0;

fn p(x: f64, y: f64) -> NSPoint {
    NSPoint::new(x, y)
}

fn oval(path: &NSBezierPath, cx: f64, cy: f64, r: f64) {
    path.appendBezierPath(&NSBezierPath::bezierPathWithOvalInRect(NSRect::new(
        p(cx - r, cy - r),
        NSSize::new(2.0 * r, 2.0 * r),
    )));
}

fn bar(path: &NSBezierPath, x: f64, y: f64, w: f64, h: f64) {
    path.appendBezierPath(&NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
        NSRect::new(p(x, y), NSSize::new(w, h)),
        h / 2.0,
        h / 2.0,
    ));
}

/// The mark's outline in the 100 × 100 box.
fn outline() -> Retained<NSBezierPath> {
    let path = NSBezierPath::bezierPath();
    // Head and ears, one contour.
    path.moveToPoint(p(14.0, 58.0));
    path.curveToPoint_controlPoint1_controlPoint2(p(18.0, 34.0), p(12.0, 48.0), p(14.0, 40.0));
    path.lineToPoint(p(21.0, 9.0));
    path.lineToPoint(p(40.0, 25.0));
    path.curveToPoint_controlPoint1_controlPoint2(p(60.0, 25.0), p(46.0, 22.0), p(54.0, 22.0));
    path.lineToPoint(p(79.0, 9.0));
    path.lineToPoint(p(82.0, 34.0));
    path.curveToPoint_controlPoint1_controlPoint2(p(86.0, 58.0), p(86.0, 40.0), p(88.0, 48.0));
    path.curveToPoint_controlPoint1_controlPoint2(p(50.0, 86.0), p(84.0, 76.0), p(68.0, 86.0));
    path.curveToPoint_controlPoint1_controlPoint2(p(14.0, 58.0), p(32.0, 86.0), p(16.0, 76.0));
    path.closePath();
    // The glasses: each rim a ring cut out (outer then inner circle), the bridge and the arms cut out too.
    for cx in [33.0, 67.0] {
        oval(&path, cx, 50.0, 14.0);
        oval(&path, cx, 50.0, 10.5);
    }
    bar(&path, 47.0, 47.5, 6.0, 3.5);
    bar(&path, 15.5, 47.5, 4.0, 3.5);
    bar(&path, 80.5, 47.5, 4.0, 3.5);
    // The nose, cut out.
    path.moveToPoint(p(46.0, 66.0));
    path.lineToPoint(p(54.0, 66.0));
    path.lineToPoint(p(50.0, 71.0));
    path.closePath();
    // Whiskers, outside the head.
    for (y, dy) in [(64.0, -2.0), (71.0, 1.5)] {
        let left = NSBezierPath::bezierPath();
        bar(&left, 0.0, y, 12.0, 2.2);
        let t = NSAffineTransform::transform();
        t.translateXBy_yBy(12.0, y + 1.1);
        t.rotateByDegrees(dy * 4.0);
        t.translateXBy_yBy(-12.0, -(y + 1.1));
        left.transformUsingAffineTransform(&t);
        path.appendBezierPath(&left);
        let right = NSBezierPath::bezierPath();
        bar(&right, 88.0, y, 12.0, 2.2);
        let t = NSAffineTransform::transform();
        t.translateXBy_yBy(88.0, y + 1.1);
        t.rotateByDegrees(-dy * 4.0);
        t.translateXBy_yBy(-88.0, -(y + 1.1));
        right.transformUsingAffineTransform(&t);
        path.appendBezierPath(&right);
    }
    path
}

/// A view `size` points square showing the mark; its color follows the appearance.
pub fn view(mtm: MainThreadMarker, size: f64) -> Retained<PwView> {
    let mark = PwView::new(mtm);
    mark.setWantsLayer(true);
    mark.setFrame(ui::rect(0.0, 0.0, size, size));
    let Some(class) = objc2::runtime::AnyClass::get(c"CAShapeLayer") else {
        return mark;
    };
    let path = outline();
    let t = NSAffineTransform::transform();
    t.scaleBy(size / BOX);
    path.transformUsingAffineTransform(&t);
    let shape: Retained<AnyObject> = unsafe { msg_send![class, layer] };
    unsafe {
        let get: unsafe extern "C" fn(*const std::ffi::c_void, Sel) -> *const std::ffi::c_void =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let set: unsafe extern "C" fn(*const std::ffi::c_void, Sel, *const std::ffi::c_void) =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let cg = get(Retained::as_ptr(&path).cast(), sel!(CGPath)); // NSBezierPath.CGPath: macOS 14
        set(Retained::as_ptr(&shape).cast(), sel!(setPath:), cg);
        let rule = NSString::from_str("even-odd");
        let _: () = msg_send![&*shape, setFillRule: &*rule];
        let _: () = msg_send![&*shape, setFrame: ui::rect(0.0, 0.0, size, size)];
        let layer: Option<Retained<AnyObject>> = msg_send![&*mark, layer];
        if let Some(layer) = layer {
            let _: () = msg_send![&*layer, addSublayer: &*shape];
        }
    }
    mark.on_layer(move |_, _| {
        let fill = NSColor::secondaryLabelColor().CGColor();
        let _: () = unsafe { msg_send![&*shape, setFillColor: &*fill] };
    });
    mark
}
