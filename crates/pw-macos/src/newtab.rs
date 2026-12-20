//! The new tab page. It's native, never a web page (that would cost a WebContent process), and built the first
//! time a window shows it, so windows that never show one (agent hosts) never pay for it.
//!
//! On one axis, from the top: today's date, the greeting, a light search field in the toolbar field's own fill (no
//! border, no shadow), then the sites visited most (or the bookmarks) as small tiles under it. Everything is layer
//! properties and a few labels; nothing draws per frame. docs/design.md, "New tab page".

use std::cell::RefCell;
use std::rc::Rc;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSColor, NSFont, NSImageScaling, NSTextAlignment, NSTextField, NSView};
use objc2_foundation::NSString;

use crate::address::{AddressBar, AddressEvent};
use crate::ui::{self, Mouse, PwView, colors};

/// One tile: what it opens and how it is named.
#[derive(Clone, PartialEq)]
pub struct Site {
    pub url: String,
    pub title: String,
}

/// Page metrics (docs/design.md, "New tab page").
const DATE_H: f64 = 16.0;
const GREETING: f64 = 26.0;
const GREETING_H: f64 = 32.0;
const SEARCH_HEIGHT: f64 = crate::address::LARGE_HEIGHT;
const SEARCH_MAX_WIDTH: f64 = 600.0;
const TILE_W: f64 = 66.0;
const TILE_PLATE: f64 = 44.0;
const TILE_ICON: f64 = 20.0;
/// A tile: its plate, the gap, its name.
const TILE_H: f64 = TILE_PLATE + 9.0 + 15.0;
const TILE_GAP: f64 = 10.0;
const MAX_TILES: usize = 8;

pub struct NewTabPage {
    pub view: Retained<PwView>,
    date: Retained<NSTextField>,
    greeting: Retained<NSTextField>,
    pub search: AddressBar,
    grid: Retained<PwView>,
    tiles: RefCell<Vec<Retained<PwView>>>,
    /// The sites and the favicon generation the tiles were built for.
    built: RefCell<Option<(Vec<Site>, u64)>>,
}

impl NewTabPage {
    pub fn new(mtm: MainThreadMarker, search: impl Fn(AddressEvent) + 'static) -> Self {
        let view = PwView::new(mtm);
        view.setWantsLayer(true);

        let date = ui::label(mtm, "", 13.0);
        date.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
            objc2_app_kit::NSFontWeightMedium
        })));
        date.setTextColor(Some(&NSColor::secondaryLabelColor()));
        date.setAlignment(NSTextAlignment::Center);
        let greeting = ui::label(mtm, "", GREETING);
        greeting.setFont(Some(&NSFont::systemFontOfSize_weight(GREETING, unsafe {
            objc2_app_kit::NSFontWeightSemibold
        })));
        greeting.setAlignment(NSTextAlignment::Center);

        let search = AddressBar::new(mtm, search);
        search.set_large();
        let grid = PwView::new(mtm);

        for v in [&*date as &NSView, &greeting, &search.container, &grid] {
            view.addSubview(v);
        }
        Self {
            view,
            date,
            greeting,
            search,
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

    /// The tiles: rebuilt only when the sites or the known favicons changed.
    pub fn set_sites(&self, mtm: MainThreadMarker, sites: Vec<Site>, open: Rc<dyn Fn(String)>) {
        let icons = crate::favicon::generation();
        if self.built.borrow().as_ref() == Some(&(sites.clone(), icons)) {
            return;
        }
        for t in self.tiles.borrow_mut().drain(..) {
            t.removeFromSuperview();
        }
        let tiles: Vec<Retained<PwView>> = sites
            .iter()
            .take(MAX_TILES)
            .map(|s| tile(mtm, s, open.clone()))
            .collect();
        for t in &tiles {
            self.grid.addSubview(t);
        }
        *self.tiles.borrow_mut() = tiles;
        *self.built.borrow_mut() = Some((sites, icons));
        self.layout();
    }

    /// Rebuilds the tiles for the same sites when icons arrived since (no history read).
    pub fn refresh_icons(&self, mtm: MainThreadMarker, open: Rc<dyn Fn(String)>) {
        let stale = self
            .built
            .borrow()
            .as_ref()
            .filter(|(_, icons)| *icons != crate::favicon::generation())
            .map(|(sites, _)| sites.clone());
        if let Some(sites) = stale {
            self.set_sites(mtm, sites, open);
        }
    }

    /// Everything on one axis, a little above the middle: the date, the greeting, the field, and the tiles centred
    /// under the field, as many to a row as its width takes.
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
            30.0 + rows as f64 * TILE_H + (rows - 1) as f64 * TILE_GAP
        };
        let hero_h = DATE_H + 2.0 + GREETING_H + 22.0 + SEARCH_HEIGHT;
        let top = ((h - hero_h - grid_h) / 2.0 - 20.0).max(24.0).round();
        let left = (cx - sw / 2.0).round();
        self.date.setFrame(ui::rect(left, top, sw, DATE_H));
        let mut y = top + DATE_H + 2.0;
        self.greeting.setFrame(ui::rect(left, y, sw, GREETING_H));
        y += GREETING_H + 22.0;
        self.search
            .container
            .setFrame(ui::rect(left, y, sw, SEARCH_HEIGHT));
        self.search.container.relayout();
        y += SEARCH_HEIGHT + 30.0;
        self.grid
            .setFrame(ui::rect(left, y, sw, (grid_h - 30.0).max(0.0)));
        for (row, chunk) in tiles.chunks(cols).enumerate() {
            // Each row centred under the field.
            let n = chunk.len() as f64;
            let row_w = n * TILE_W + (n - 1.0) * TILE_GAP;
            let x0 = ((sw - row_w) / 2.0).round();
            for (i, t) in chunk.iter().enumerate() {
                t.setFrame(ui::rect(
                    x0 + i as f64 * (TILE_W + TILE_GAP),
                    row as f64 * (TILE_H + TILE_GAP),
                    TILE_W,
                    TILE_H,
                ));
                t.relayout();
            }
        }
    }

    /// Test hooks: where the page's parts are (in the page), the field's corner radius, and each tile's frame.
    #[cfg(feature = "test-hooks")]
    pub fn state(&self) -> serde_json::Value {
        let frame = |v: &NSView| {
            let f = v.frame();
            [f.origin.x, f.origin.y, f.size.width, f.size.height]
        };
        let grid = self.grid.frame();
        serde_json::json!({
            "date": frame(&self.date),
            "greeting": frame(&self.greeting),
            "greeting_text": self.greeting.stringValue().to_string(),
            "field": frame(&self.search.container),
            "field_radius": self.search.large_radius(),
            "page": frame(&self.view),
            "tiles": self.tiles.borrow().iter().map(|t| {
                let f = t.frame();
                [grid.origin.x + f.origin.x, grid.origin.y + f.origin.y, f.size.width, f.size.height]
            }).collect::<Vec<_>>(),
            // Nothing else is on the page: no mark, no section title.
            "parts": self.view.subviews().len(),
        })
    }
}

/// A tile: the site's icon on a small plate in the field's fill, its short name under it, the page title in the
/// tooltip.
fn tile(mtm: MainThreadMarker, site: &Site, open: Rc<dyn Fn(String)>) -> Retained<PwView> {
    let view = PwView::new(mtm);
    let hover = Rc::new(std::cell::Cell::new(false));
    let plate = PwView::new(mtm);
    let hv = hover.clone();
    plate.on_layer(move |_, l| {
        let fill = if hv.get() {
            colors::fill_active()
        } else {
            colors::fill_field()
        };
        ui::style_layer(l, Some(&fill), None, 12.0)
    });
    let favicon = crate::favicon::key(&site.url).and_then(|k| crate::favicon::get(&k));
    let icon = ui::image_view(mtm, favicon.as_deref());
    // Never larger than the icon itself: a 16 px icon blown up blurs.
    icon.setImageScaling(NSImageScaling::ScaleProportionallyDown);
    let host = crate::favicon::key(&site.url)
        .map(|h| short_name(&h))
        .unwrap_or_else(|| site.title.clone());
    let monogram = ui::label(mtm, "", 18.0);
    if favicon.is_none() {
        let letter: String = host
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_uppercase().collect())
            .unwrap_or_default();
        monogram.setStringValue(&NSString::from_str(&letter));
        monogram.setFont(Some(&NSFont::systemFontOfSize_weight(18.0, unsafe {
            objc2_app_kit::NSFontWeightSemibold
        })));
        monogram.setTextColor(Some(&NSColor::secondaryLabelColor()));
        monogram.setAlignment(NSTextAlignment::Center);
    }
    let name = ui::label(mtm, &host, 11.0);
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
            0.0,
            TILE_PLATE,
            TILE_PLATE,
        ));
        let inset = (TILE_PLATE - TILE_ICON) / 2.0;
        i.setFrame(ui::rect(inset, inset, TILE_ICON, TILE_ICON));
        m.setFrame(ui::rect(0.0, (TILE_PLATE - 22.0) / 2.0, TILE_PLATE, 22.0));
        n.setFrame(ui::rect(0.0, TILE_PLATE + 9.0, w, 15.0));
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
