//! Address bar suggestions: a borderless child window under the address field. Its first row is what Return does
//! with the typed text (the address it opens, or a search for it); then the window's open tabs that match ("Switch
//! to Tab"), bookmarks, history (site icon, title, URL), and search suggestions (`search_suggest`: a magnifying glass
//! and the text). It never becomes key, so the field keeps keyboard focus; ↑/↓ move the selection, Enter opens it,
//! Esc closes. There is one selection: the pointer over a row takes it (and gives it up on leaving), the arrows move
//! it on from where it is. With none, the first row shows highlighted when it is what Return does, and ↓ goes on
//! from it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFont, NSTextField, NSView, NSWindow, NSWindowOrderingMode,
    NSWindowStyleMask,
};
use objc2_foundation::{NSRect, NSString};

use crate::ui::{self, Mouse, PwView, metrics};

const ROW_HEIGHT: f64 = 40.0;
/// A search suggestion's row: one line.
const SEARCH_ROW_HEIGHT: f64 = 30.0;
const PADDING: f64 = 6.0;
/// Rows of tabs, bookmarks and history at most, under the first row (what Return does).
pub const MAX_ROWS: usize = 6;
/// History rows kept when search suggestions show too.
pub const HISTORY_WITH_SEARCHES: usize = 3;
/// Open tabs and bookmarks listed at most, each.
pub const TABS_OR_BOOKMARKS: usize = 2;

/// What a row is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// What Return does with the typed text: the address it opens.
    Go,
    /// What Return does with the typed text: a search for it.
    Search,
    /// An open tab of this window: picked, it comes to the front.
    Tab,
    Bookmark,
    History,
    /// A search engine's suggestion.
    Suggestion,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Go => "go",
            Kind::Search => "search",
            Kind::Tab => "tab",
            Kind::Bookmark => "bookmark",
            Kind::History => "history",
            Kind::Suggestion => "suggestion",
        }
    }

    /// A row of one line (what is typed, a search): the others have an address under their title.
    fn one_line(self) -> bool {
        matches!(self, Kind::Go | Kind::Search | Kind::Suggestion)
    }
}

/// A row of the list.
#[derive(Clone, Debug)]
pub struct Item {
    pub kind: Kind,
    /// Its first line.
    pub title: String,
    /// Its second line; empty for a row of one line.
    pub detail: String,
    /// What it opens (an address, or the words to search); for a tab, its address. What the field shows while the
    /// arrows have it.
    pub target: String,
    /// The site whose icon it shows (`Kind::Go`, `Tab`, `Bookmark`, `History`).
    pub icon_url: Option<String>,
    /// A tab's id (`Kind::Tab`).
    pub tab: Option<u64>,
}

/// What a pick does.
pub enum Pick {
    Open(String),
    Tab(u64),
}

struct Row {
    view: Retained<PwView>,
    icon: Retained<objc2_app_kit::NSImageView>,
    title: Retained<NSTextField>,
    url: Retained<NSTextField>,
    /// A search suggestion: one centered line, no URL.
    search: Rc<Cell<bool>>,
}

pub struct SuggestPopup {
    window: Retained<NSWindow>,
    list: Retained<PwView>,
    rows: RefCell<Vec<Row>>,
    items: RefCell<Vec<Item>>,
    selected: Rc<Cell<Option<usize>>>,
    /// The row that shows highlighted while none is selected: the first, when it is what Return does with the typed
    /// text (`Kind::Go`, `Kind::Search`). ↓ goes on from it.
    default: Rc<Cell<Option<usize>>>,
    /// The selection is the pointer's (a row it rests on), not the arrows': the field keeps what was typed.
    hovered: Cell<bool>,
    on_pick: Rc<dyn Fn(Pick)>,
}

impl SuggestPopup {
    pub fn new(mtm: MainThreadMarker, on_pick: impl Fn(Pick) + 'static) -> Rc<Self> {
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                ui::rect(0.0, 0.0, 400.0, 100.0),
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(true);

        let list = PwView::new(mtm);
        list.on_layer(|_, l| {
            ui::style_layer(
                l,
                Some(&NSColor::windowBackgroundColor()),
                Some((&ui::colors::border(), 1.0)),
                12.0,
            )
        });
        window.setContentView(Some(&list));

        Rc::new(Self {
            window,
            list,
            rows: RefCell::new(Vec::new()),
            items: RefCell::new(Vec::new()),
            selected: Rc::new(Cell::new(None)),
            default: Rc::new(Cell::new(None)),
            hovered: Cell::new(false),
            on_pick: Rc::new(on_pick),
        })
    }

    pub fn is_visible(&self) -> bool {
        self.window.isVisible()
    }

    pub fn items(&self) -> Vec<Item> {
        self.items.borrow().clone()
    }

    pub fn hide(&self) {
        if let Some(parent) = self.window.parentWindow() {
            parent.removeChildWindow(&self.window);
        }
        self.window.orderOut(None);
        self.select(None, false);
    }

    /// Sets the selection and shows it: the row's fill, and its words in the selection's text color. With none,
    /// the default row shows so (`default`).
    fn select(&self, row: Option<usize>, by_pointer: bool) {
        self.selected.set(row);
        self.hovered.set(by_pointer && row.is_some());
        let shown = row.or(self.default.get());
        for (i, r) in self.rows.borrow().iter().enumerate() {
            let on = shown == Some(i);
            let (main, second) = if on {
                (
                    NSColor::alternateSelectedControlTextColor(),
                    NSColor::alternateSelectedControlTextColor(),
                )
            } else {
                (NSColor::labelColor(), NSColor::secondaryLabelColor())
            };
            r.title.setTextColor(Some(&main));
            r.url.setTextColor(Some(&second));
            // A site's own icon keeps its colors; a symbol follows the text.
            if r.icon.contentTintColor().is_some() {
                r.icon.setContentTintColor(Some(&second));
            }
            r.view.setNeedsDisplay(true);
        }
    }

    /// The pointer came over `row` (`None`: it left the rows).
    pub fn hover(&self, row: Option<usize>) {
        if !self.is_visible() || row.is_some_and(|r| r >= self.count()) {
            return;
        }
        match row {
            Some(_) => self.select(row, true),
            // Leaving gives up only the pointer's own selection: one the arrows made stays.
            None if self.hovered.get() => self.select(None, false),
            None => {}
        }
    }

    /// A press on `row`: opens it.
    pub fn press(&self, row: usize) -> bool {
        let Some(pick) = self.is_visible().then(|| self.pick(row)).flatten() else {
            return false;
        };
        self.hide();
        (self.on_pick)(pick);
        true
    }

    /// What picking the row at `index` does: a tab comes to the front, anything else opens.
    fn pick(&self, index: usize) -> Option<Pick> {
        let items = self.items.borrow();
        let item = items.get(index)?;
        Some(match (item.kind, item.tab) {
            (Kind::Tab, Some(tab)) => Pick::Tab(tab),
            _ => Pick::Open(item.target.clone()),
        })
    }

    /// What Enter does with the highlighted row.
    pub fn selected_pick(&self) -> Option<Pick> {
        self.pick(self.selected.get()?)
    }

    /// The selected row and whether the pointer chose it (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn selection(&self) -> Option<(usize, bool)> {
        self.selected.get().map(|i| (i, self.hovered.get()))
    }

    /// The row that shows highlighted: the selected one, else the default (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn highlighted(&self) -> Option<usize> {
        self.selected.get().or(self.default.get())
    }

    /// What the row at `index` opens: an address, or the words to search.
    fn target(&self, index: usize) -> Option<String> {
        self.items.borrow().get(index).map(|i| i.target.clone())
    }

    fn count(&self) -> usize {
        self.items.borrow().len()
    }

    /// Shows the rows `items` under `anchor` (a view in `parent`); hides the popup when there are none.
    pub fn show(
        self: &Rc<Self>,
        mtm: MainThreadMarker,
        parent: &NSWindow,
        anchor: &NSView,
        items: Vec<Item>,
    ) {
        let n = items.len();
        *self.items.borrow_mut() = items;
        if n == 0 {
            self.hide();
            return;
        }
        self.ensure_rows(mtm, n);
        // What Return does with the typed text shows highlighted until another row is chosen.
        let default = self.items.borrow()[0].kind;
        self.default
            .set(matches!(default, Kind::Go | Kind::Search).then_some(0));
        let mut height = PADDING;
        {
            let items = self.items.borrow();
            for (i, row) in self.rows.borrow().iter().enumerate() {
                let visible = i < n;
                row.view.setHidden(!visible);
                if !visible {
                    continue;
                }
                let item = &items[i];
                row.title.setStringValue(&NSString::from_str(&item.title));
                row.url.setStringValue(&NSString::from_str(&item.detail));
                // The site's own icon where it is known; else a symbol for what the row is.
                let site = item
                    .icon_url
                    .as_deref()
                    .and_then(crate::favicon::key)
                    .and_then(|k| crate::favicon::get(&k));
                let symbol = match item.kind {
                    Kind::Search | Kind::Suggestion => "magnifyingglass",
                    Kind::Tab => "square.on.square",
                    Kind::Bookmark => "star",
                    Kind::Go | Kind::History => "globe",
                };
                let tint = site.is_none();
                row.icon
                    .setImage(site.or_else(|| ui::symbol(symbol, "")).as_deref());
                row.icon
                    .setContentTintColor(tint.then(NSColor::secondaryLabelColor).as_deref());
                row.search.set(item.kind.one_line());
                let row_height = if item.kind.one_line() {
                    SEARCH_ROW_HEIGHT
                } else {
                    ROW_HEIGHT
                };
                row.view
                    .setFrame(ui::rect(PADDING, height, 0.0, row_height));
                height += row_height;
            }
        }
        // The highlighted row's colours, once its symbol and text are set (they would otherwise be the plain ones).
        self.select(None, false);
        height += PADDING;

        // Place it right under the anchor, in screen coordinates (y up).
        let in_window = anchor.convertRect_toView(anchor.bounds(), None);
        let on_screen = parent.convertRectToScreen(in_window);
        let frame = NSRect::new(
            objc2_foundation::NSPoint::new(on_screen.origin.x, on_screen.origin.y - height - 4.0),
            objc2_foundation::NSSize::new(on_screen.size.width, height),
        );
        self.window.setFrame_display(frame, true);
        let width = frame.size.width;
        for row in self.rows.borrow().iter() {
            let f = row.view.frame();
            row.view.setFrame(ui::rect(
                PADDING,
                f.origin.y,
                width - 2.0 * PADDING,
                f.size.height,
            ));
            row.view.relayout();
            row.view.setNeedsDisplay(true);
        }
        if self.window.parentWindow().is_none() {
            unsafe { parent.addChildWindow_ordered(&self.window, NSWindowOrderingMode::Above) };
        }
        self.window.orderFront(None);
    }

    /// Moves the highlighted row; returns false when the popup isn't showing.
    pub fn move_selection(&self, delta: isize) -> bool {
        let n = self.count();
        if !self.is_visible() || n == 0 {
            return false;
        }
        let next = match self.selected.get() {
            // ↓ goes on from the row that shows highlighted.
            None if delta > 0 => match self.default.get() {
                Some(d) if d + 1 < n => d + 1,
                _ => 0,
            },
            None => n - 1,
            Some(i) => (i as isize + delta).rem_euclid(n as isize) as usize,
        };
        self.select(Some(next), false);
        true
    }

    /// The highlighted row's address or words.
    pub fn selected_url(&self) -> Option<String> {
        self.target(self.selected.get()?)
    }

    /// The row the arrows chose, as the field shows it while it is chosen (not a row the pointer only rests on).
    pub fn chosen_by_keys(&self) -> Option<String> {
        (!self.hovered.get()).then(|| self.selected_url()).flatten()
    }

    fn ensure_rows(self: &Rc<Self>, mtm: MainThreadMarker, n: usize) {
        let mut rows = self.rows.borrow_mut();
        while rows.len() < n {
            let index = rows.len();
            let view = PwView::new(mtm);
            let (selected, default) = (self.selected.clone(), self.default.clone());
            view.on_layer(move |_, l| {
                let shown = selected.get().or(default.get());
                let fill = (shown == Some(index)).then(NSColor::selectedContentBackgroundColor);
                ui::style_layer(l, fill.as_deref(), None, metrics::TAB_RADIUS)
            });
            let icon = ui::image_view(mtm, None);
            icon.setImageScaling(objc2_app_kit::NSImageScaling::ScaleProportionallyDown);
            let title = ui::label(mtm, "", 13.0);
            let url = ui::label(mtm, "", 11.5);
            url.setTextColor(Some(&NSColor::secondaryLabelColor()));
            title.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, 0.23)));
            view.addSubview(&icon);
            view.addSubview(&title);
            view.addSubview(&url);
            let search = Rc::new(Cell::new(false));
            let (i, t, u, sr) = (icon.clone(), title.clone(), url.clone(), search.clone());
            view.on_layout(move |v| {
                let b = v.bounds();
                let w = b.size.width - 44.0;
                i.setFrame(ui::rect(12.0, (b.size.height - 16.0) / 2.0, 16.0, 16.0));
                if sr.get() {
                    t.setFrame(ui::rect(36.0, (b.size.height - 17.0) / 2.0, w, 17.0));
                    u.setFrame(ui::rect(36.0, 0.0, 0.0, 0.0));
                } else {
                    t.setFrame(ui::rect(36.0, 4.0, w, 17.0));
                    u.setFrame(ui::rect(36.0, 21.0, w, 15.0));
                }
            });
            let weak = Rc::downgrade(self);
            view.on_mouse(move |_, m| {
                let Some(popup) = weak.upgrade() else {
                    return;
                };
                match m {
                    Mouse::Down { .. } => {
                        popup.press(index);
                    }
                    Mouse::Entered => popup.hover(Some(index)),
                    Mouse::Exited if popup.selected.get() == Some(index) => popup.hover(None),
                    _ => {}
                }
            });
            self.list.addSubview(&view);
            rows.push(Row {
                view,
                icon,
                title,
                url,
                search,
            });
        }
    }
}
