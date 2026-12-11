//! The new tab page. It's native, never a web page (that would cost a WebContent process), and built the first
//! time a window shows it, so windows that never show one (agent hosts) never pay for it.
//!
//! From the top: the paw (the app icon's own shape), today's date, a large greeting, the search field on the page's
//! only raised surface, then the sites visited most (or the bookmarks) as tiles aligned to the search field.
//! Everything is layer properties and a few labels; nothing draws per frame. docs/design.md, "New tab page".

use std::cell::RefCell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSFont, NSImageScaling, NSTextAlignment, NSTextField, NSView,
};
use objc2_foundation::{NSAffineTransform, NSPoint, NSRect, NSString};

use crate::address::{AddressBar, AddressEvent};
use crate::ui::{self, Mouse, PwView, colors};

/// One tile: what it opens and how it is named.
#[derive(Clone, PartialEq)]
pub struct Site {
    pub url: String,
    pub title: String,
}

/// Page metrics (docs/design.md, "New tab page").
const MARK: f64 = 44.0;
const SEARCH_HEIGHT: f64 = 52.0;
const SEARCH_MAX_WIDTH: f64 = 680.0;
const SEARCH_RADIUS: f64 = crate::address::LARGE_RADIUS;
const TILE_W: f64 = 84.0;
const TILE_H: f64 = 86.0;
const TILE_PLATE: f64 = 56.0;
const TILE_GAP: f64 = 8.0;
const MAX_TILES: usize = 8;

pub struct NewTabPage {
    pub view: Retained<PwView>,
    mark: Retained<PwView>,
    date: Retained<NSTextField>,
    greeting: Retained<NSTextField>,
    plate: Retained<PwView>,
    pub search: AddressBar,
    section: Retained<NSTextField>,
    grid: Retained<PwView>,
    tiles: RefCell<Vec<Retained<PwView>>>,
    /// The sites (and whether they are the frequent ones) and the favicon generation the tiles were built for.
    built: RefCell<Option<(Vec<Site>, bool, u64)>>,
}

impl NewTabPage {
    pub fn new(mtm: MainThreadMarker, search: impl Fn(AddressEvent) + 'static) -> Self {
        let view = PwView::new(mtm);
        view.setWantsLayer(true);

        let mark = PwView::new(mtm);
        let paw = paw_layer(MARK);
        mark.setWantsLayer(true);
        if let Some(paw) = &paw {
            let layer: Option<Retained<AnyObject>> = unsafe { msg_send![&*mark, layer] };
            if let Some(layer) = layer {
                let _: () = unsafe { msg_send![&*layer, addSublayer: &**paw] };
            }
        }
        // The paw's fill follows the appearance (set where colors resolve for the view).
        let paw_fill = paw.clone();
        mark.on_layer(move |_, _| {
            if let Some(paw) = &paw_fill {
                let fill = NSColor::labelColor().CGColor();
                let _: () = unsafe { msg_send![&**paw, setFillColor: &*fill] };
            }
        });

        let date = ui::label(mtm, "", 13.0);
        date.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
            objc2_app_kit::NSFontWeightMedium
        })));
        date.setTextColor(Some(&NSColor::secondaryLabelColor()));
        date.setAlignment(NSTextAlignment::Center);
        let greeting = ui::label(mtm, "", 40.0);
        greeting.setFont(Some(&NSFont::systemFontOfSize_weight(40.0, unsafe {
            objc2_app_kit::NSFontWeightBold
        })));
        greeting.setAlignment(NSTextAlignment::Center);

        // The page's one raised surface: the search field's plate, with a shadow whose path is given (no offscreen
        // pass).
        let plate = PwView::new(mtm);
        plate.on_layer(|v, l| {
            let dark = ui::is_dark(v);
            let border = colors::border();
            ui::style_layer(
                l,
                Some(&colors::card(dark)),
                Some((&border, 0.5)),
                SEARCH_RADIUS,
            );
            set_shadow(l, v.bounds(), SEARCH_RADIUS, if dark { 0.45 } else { 0.10 });
        });
        let search = AddressBar::new(mtm, search);
        search.set_large();

        let section = ui::label(mtm, "", 12.0);
        section.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe {
            objc2_app_kit::NSFontWeightSemibold
        })));
        section.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let grid = PwView::new(mtm);

        for v in [
            &*mark as &NSView,
            &date,
            &greeting,
            &plate,
            &search.container,
            &section,
            &grid,
        ] {
            view.addSubview(v);
        }
        Self {
            view,
            mark,
            date,
            greeting,
            plate,
            search,
            section,
            grid,
            tiles: RefCell::new(Vec::new()),
            built: RefCell::new(None),
        }
    }

    /// The date and the greeting, as of now.
    pub fn refresh_text(&self, greeting: &str, date: &str) {
        self.greeting.setStringValue(&NSString::from_str(greeting));
        self.date.setStringValue(&NSString::from_str(date));
    }

    /// The tiles: rebuilt only when the sites or the known favicons changed. `frequent` names the section.
    pub fn set_sites(
        &self,
        mtm: MainThreadMarker,
        sites: Vec<Site>,
        frequent: bool,
        open: Rc<dyn Fn(String)>,
    ) {
        let icons = crate::favicon::generation();
        if self.built.borrow().as_ref() == Some(&(sites.clone(), frequent, icons)) {
            return;
        }
        for t in self.tiles.borrow_mut().drain(..) {
            t.removeFromSuperview();
        }
        self.section
            .setStringValue(&NSString::from_str(if frequent {
                pw_i18n::NEWTAB_FREQUENT()
            } else {
                pw_i18n::NEWTAB_BOOKMARKS()
            }));
        self.section.setHidden(sites.is_empty());
        let tiles: Vec<Retained<PwView>> = sites
            .iter()
            .take(MAX_TILES)
            .map(|s| tile(mtm, s, open.clone()))
            .collect();
        for t in &tiles {
            self.grid.addSubview(t);
        }
        *self.tiles.borrow_mut() = tiles;
        *self.built.borrow_mut() = Some((sites, frequent, icons));
        self.layout();
    }

    /// Rebuilds the tiles for the same sites when icons arrived since (no history read).
    pub fn refresh_icons(&self, mtm: MainThreadMarker, open: Rc<dyn Fn(String)>) {
        let stale = self
            .built
            .borrow()
            .as_ref()
            .filter(|(_, _, icons)| *icons != crate::favicon::generation())
            .map(|(sites, frequent, _)| (sites.clone(), *frequent));
        if let Some((sites, frequent)) = stale {
            self.set_sites(mtm, sites, frequent, open);
        }
    }

    pub fn layout(&self) {
        let b = self.view.bounds();
        let (w, h) = (b.size.width, b.size.height);
        let cx = w / 2.0;
        let sw = (w - 80.0).clamp(240.0, SEARCH_MAX_WIDTH);
        let tiles = self.tiles.borrow();
        let cols = (((sw + TILE_GAP) / (TILE_W + TILE_GAP)).floor() as usize).max(1);
        let rows = tiles.len().div_ceil(cols);
        let grid_h = if tiles.is_empty() {
            0.0
        } else {
            26.0 + rows as f64 * (TILE_H + TILE_GAP)
        };
        // The hero block (mark, date, greeting, search) sits a little above the middle; the tiles hang below it.
        let hero_h = MARK + 18.0 + 18.0 + 50.0 + 24.0 + SEARCH_HEIGHT;
        let top = ((h - hero_h - grid_h - 28.0) / 2.0 - 20.0).max(24.0);
        self.mark
            .setFrame(ui::rect(cx - MARK / 2.0, top, MARK, MARK));
        self.mark.relayout();
        let mut y = top + MARK + 18.0;
        self.date.setFrame(ui::rect(cx - sw / 2.0, y, sw, 18.0));
        y += 18.0;
        self.greeting.setFrame(ui::rect(cx - sw / 2.0, y, sw, 50.0));
        y += 50.0 + 24.0;
        let search = ui::rect(cx - sw / 2.0, y, sw, SEARCH_HEIGHT);
        self.plate.setFrame(search);
        self.plate.setNeedsDisplay(true);
        self.search.container.setFrame(search);
        self.search.container.relayout();
        y += SEARCH_HEIGHT + 28.0;
        self.section
            .setFrame(ui::rect(cx - sw / 2.0 + 2.0, y, sw, 16.0));
        self.grid
            .setFrame(ui::rect(cx - sw / 2.0, y + 26.0, sw, grid_h));
        for (i, t) in tiles.iter().enumerate() {
            let (row, col) = (i / cols, i % cols);
            t.setFrame(ui::rect(
                col as f64 * (TILE_W + TILE_GAP),
                row as f64 * (TILE_H + TILE_GAP),
                TILE_W,
                TILE_H,
            ));
            t.relayout();
        }
    }
}

/// A tile: the site's icon on a small plate, its host under it, the page title in the tooltip.
fn tile(mtm: MainThreadMarker, site: &Site, open: Rc<dyn Fn(String)>) -> Retained<PwView> {
    let view = PwView::new(mtm);
    let hover = Rc::new(std::cell::Cell::new(false));
    let plate = PwView::new(mtm);
    let hv = hover.clone();
    plate.on_layer(move |v, l| {
        let dark = ui::is_dark(v);
        let fill = if hv.get() {
            colors::fill_active()
        } else {
            colors::card(dark)
        };
        let border = colors::border();
        ui::style_layer(l, Some(&fill), Some((&border, 0.5)), 14.0)
    });
    let favicon = crate::favicon::key(&site.url).and_then(|k| crate::favicon::get(&k));
    let icon = ui::image_view(mtm, favicon.as_deref());
    // Never larger than the icon itself: a 16 px icon blown up blurs.
    icon.setImageScaling(NSImageScaling::ScaleProportionallyDown);
    let host = crate::favicon::key(&site.url)
        .map(|h| short_name(&h))
        .unwrap_or_else(|| site.title.clone());
    let monogram = ui::label(mtm, "", 22.0);
    if favicon.is_none() {
        let letter: String = host
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_default();
        monogram.setStringValue(&NSString::from_str(&letter));
        monogram.setFont(Some(&NSFont::systemFontOfSize_weight(22.0, unsafe {
            objc2_app_kit::NSFontWeightSemibold
        })));
        monogram.setTextColor(Some(&NSColor::secondaryLabelColor()));
        monogram.setAlignment(NSTextAlignment::Center);
    }
    let name = ui::label(mtm, &host, 11.5);
    name.setAlignment(NSTextAlignment::Center);
    name.setTextColor(Some(&NSColor::secondaryLabelColor()));
    plate.addSubview(&icon);
    plate.addSubview(&monogram);
    view.addSubview(&plate);
    view.addSubview(&name);
    let (p, i, m, n) = (plate.clone(), icon.clone(), monogram.clone(), name.clone());
    view.on_layout(move |v| {
        let w = v.bounds().size.width;
        p.setFrame(ui::rect(
            (w - TILE_PLATE) / 2.0,
            4.0,
            TILE_PLATE,
            TILE_PLATE,
        ));
        i.setFrame(ui::rect(16.0, 16.0, 24.0, 24.0));
        m.setFrame(ui::rect(0.0, 14.0, TILE_PLATE, 28.0));
        n.setFrame(ui::rect(2.0, TILE_PLATE + 12.0, w - 4.0, 15.0));
    });
    let url = site.url.clone();
    let pl = plate.clone();
    view.on_mouse(move |_, m| match m {
        Mouse::Down { .. } => open(url.clone()),
        Mouse::Entered | Mouse::Exited => {
            hover.set(m == Mouse::Entered);
            pl.setNeedsDisplay(true);
        }
        _ => {}
    });
    view.setToolTip(Some(&NSString::from_str(&site.title)));
    view.set_accessibility(
        unsafe { objc2_app_kit::NSAccessibilityButtonRole },
        &site.title,
    );
    view
}

/// A site's short name for its tile: the registrable label ("news.ycombinator.com" → "ycombinator", "bbc.co.uk" →
/// "bbc"); an IP address or a one-label host stays whole.
fn short_name(host: &str) -> String {
    let host = host.split(':').next().unwrap_or(host);
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return host.to_string();
    }
    let labels: Vec<&str> = host.split('.').collect();
    let n = labels.len();
    if n < 2 {
        return host.to_string();
    }
    let second = labels[n - 2];
    if n >= 3 && ["co", "com", "org", "net", "ac", "gov", "edu"].contains(&second) {
        labels[n - 3].to_string()
    } else {
        second.to_string()
    }
}

/// The app icon's paw (crates/pw-macos/resources/icon.svg) as one shape layer `size` points tall. The view it goes in
/// is flipped, like the SVG, so the SVG's coordinates map straight across.
fn paw_layer(size: f64) -> Option<Retained<AnyObject>> {
    let class = objc2::runtime::AnyClass::get(c"CAShapeLayer")?;
    let path = NSBezierPath::bezierPath();
    // The toes: (cx, cy, rx, ry, degrees), the icon's group shifted up by 46.
    for (cx, cy, rx, ry, deg) in [
        (334.0, 476.0, 56.0, 72.0, -28.0),
        (443.0, 362.0, 60.0, 80.0, -10.0),
        (581.0, 362.0, 60.0, 80.0, 10.0),
        (690.0, 476.0, 56.0, 72.0, 28.0),
    ] {
        let toe = NSBezierPath::bezierPathWithOvalInRect(NSRect::new(
            NSPoint::new(cx - rx, cy - ry),
            objc2_foundation::NSSize::new(2.0 * rx, 2.0 * ry),
        ));
        let t = NSAffineTransform::transform();
        t.translateXBy_yBy(cx, cy);
        t.rotateByDegrees(deg);
        t.translateXBy_yBy(-cx, -cy);
        toe.transformUsingAffineTransform(&t);
        path.appendBezierPath(&toe);
    }
    let pad: [(f64, f64); 25] = [
        (512.0, 506.0),
        (584.0, 506.0),
        (622.0, 558.0),
        (650.0, 600.0),
        (678.0, 640.0),
        (706.0, 660.0),
        (706.0, 706.0),
        (706.0, 752.0),
        (664.0, 772.0),
        (624.0, 764.0),
        (588.0, 757.0),
        (562.0, 746.0),
        (512.0, 746.0),
        (462.0, 746.0),
        (436.0, 757.0),
        (400.0, 764.0),
        (360.0, 772.0),
        (318.0, 752.0),
        (318.0, 706.0),
        (318.0, 660.0),
        (346.0, 640.0),
        (374.0, 600.0),
        (402.0, 558.0),
        (440.0, 506.0),
        (512.0, 506.0),
    ];
    path.moveToPoint(NSPoint::new(pad[0].0, pad[0].1));
    for c in pad[1..].chunks(3) {
        path.curveToPoint_controlPoint1_controlPoint2(
            NSPoint::new(c[2].0, c[2].1),
            NSPoint::new(c[0].0, c[0].1),
            NSPoint::new(c[1].0, c[1].1),
        );
    }
    path.closePath();
    // The paw spans x 274–750 and y 282–770 in the SVG: centre it in `size` × `size`.
    let scale = size / 488.0;
    let t = NSAffineTransform::transform();
    t.translateXBy_yBy(size / 2.0, size / 2.0);
    t.scaleBy(scale);
    t.translateXBy_yBy(-512.0, -526.0);
    path.transformUsingAffineTransform(&t);
    unsafe {
        let shape: Retained<AnyObject> = msg_send![class, layer];
        let get: unsafe extern "C" fn(*const std::ffi::c_void, Sel) -> *const std::ffi::c_void =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let set: unsafe extern "C" fn(*const std::ffi::c_void, Sel, *const std::ffi::c_void) =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let cg = get(Retained::as_ptr(&path).cast(), sel!(CGPath)); // NSBezierPath.CGPath: macOS 14
        set(Retained::as_ptr(&shape).cast(), sel!(setPath:), cg);
        let _: () = msg_send![&*shape, setFrame: ui::rect(0.0, 0.0, size, size)];
        Some(shape)
    }
}

/// A shadow under a rounded layer, along a given path (Core Animation then needs no offscreen pass).
fn set_shadow(layer: &AnyObject, bounds: NSRect, radius: f64, opacity: f32) {
    let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(bounds, radius, radius);
    unsafe {
        let get: unsafe extern "C" fn(*const std::ffi::c_void, Sel) -> *const std::ffi::c_void =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let set: unsafe extern "C" fn(*const std::ffi::c_void, Sel, *const std::ffi::c_void) =
            std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        let cg = get(Retained::as_ptr(&path).cast(), sel!(CGPath));
        set((layer as *const AnyObject).cast(), sel!(setShadowPath:), cg);
        let black = NSColor::blackColor().CGColor();
        let _: () = msg_send![layer, setShadowColor: &*black];
        let _: () = msg_send![layer, setShadowOpacity: opacity];
        let _: () = msg_send![layer, setShadowRadius: 14.0f64];
        let _: () = msg_send![layer, setShadowOffset: objc2_foundation::NSSize::new(0.0, 4.0)];
        let _: () = msg_send![layer, setMasksToBounds: false];
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn short_names() {
        for (host, name) in [
            ("news.ycombinator.com", "ycombinator"),
            ("www.rust-lang.org", "rust-lang"),
            ("bbc.co.uk", "bbc"),
            ("127.0.0.1:8080", "127.0.0.1"),
            ("localhost:3000", "localhost"),
        ] {
            assert_eq!(super::short_name(host), name);
        }
    }
}
