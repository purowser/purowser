//! Address bar suggestions: a borderless child window under the address field listing history matches (site icon,
//! title, URL) and then search suggestions (`search_suggest`: a magnifying glass and the text). It never becomes key,
//! so the field keeps keyboard focus; ↑/↓ move the selection, Enter opens it, Esc closes. There is one selection:
//! the pointer over a row takes it (and gives it up on leaving), the arrows move it on from where it is.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSFont, NSTextField, NSView, NSWindow, NSWindowOrderingMode,
    NSWindowStyleMask,
};
use objc2_foundation::{NSRect, NSString};
use pw_core::history::Entry;

use crate::ui::{self, Mouse, PwView, metrics};

const ROW_HEIGHT: f64 = 40.0;
/// A search suggestion's row: one line.
const SEARCH_ROW_HEIGHT: f64 = 30.0;
const PADDING: f64 = 6.0;
pub const MAX_ROWS: usize = 6;
/// History rows kept when search suggestions show too.
pub const HISTORY_WITH_SEARCHES: usize = 3;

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
    items: RefCell<Vec<Entry>>,
    searches: RefCell<Vec<String>>,
    selected: Rc<Cell<Option<usize>>>,
    /// The selection is the pointer's (a row it rests on), not the arrows': the field keeps what was typed.
    hovered: Cell<bool>,
    on_pick: Rc<dyn Fn(String)>,
}

impl SuggestPopup {
    pub fn new(mtm: MainThreadMarker, on_pick: impl Fn(String) + 'static) -> Rc<Self> {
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
                metrics::ADDRESS_RADIUS,
            )
        });
        window.setContentView(Some(&list));

        Rc::new(Self {
            window,
            list,
            rows: RefCell::new(Vec::new()),
            items: RefCell::new(Vec::new()),
            searches: RefCell::new(Vec::new()),
            selected: Rc::new(Cell::new(None)),
            hovered: Cell::new(false),
            on_pick: Rc::new(on_pick),
        })
    }

    pub fn is_visible(&self) -> bool {
        self.window.isVisible()
    }

    pub fn items(&self) -> Vec<Entry> {
        self.items.borrow().clone()
    }

    pub fn hide(&self) {
        if let Some(parent) = self.window.parentWindow() {
            parent.removeChildWindow(&self.window);
        }
        self.window.orderOut(None);
        self.select(None, false);
    }

    /// Sets the selection and shows it: the row's fill, and its words in the selection's text color.
    fn select(&self, row: Option<usize>, by_pointer: bool) {
        self.selected.set(row);
        self.hovered.set(by_pointer && row.is_some());
        for (i, r) in self.rows.borrow().iter().enumerate() {
            let on = row == Some(i);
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
            if r.icon.contentTintColor().is_some() || r.search.get() {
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
        let Some(target) = self.is_visible().then(|| self.target(row)).flatten() else {
            return false;
        };
        self.hide();
        (self.on_pick)(target);
        true
    }

    /// The selected row and whether the pointer chose it (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn selection(&self) -> Option<(usize, bool)> {
        self.selected.get().map(|i| (i, self.hovered.get()))
    }

    /// What the row at `index` opens: a history entry's URL, or a search suggestion's text.
    fn target(&self, index: usize) -> Option<String> {
        let items = self.items.borrow();
        match items.get(index) {
            Some(e) => Some(e.url.clone()),
            None => self.searches.borrow().get(index - items.len()).cloned(),
        }
    }

    fn count(&self) -> usize {
        self.items.borrow().len() + self.searches.borrow().len()
    }

    /// Shows the history `items`, then the `searches`, under `anchor` (a view in `parent`); hides the popup when
    /// there are none.
    pub fn show(
        self: &Rc<Self>,
        mtm: MainThreadMarker,
        parent: &NSWindow,
        anchor: &NSView,
        mut items: Vec<Entry>,
        searches: Vec<String>,
    ) {
        items.truncate(MAX_ROWS);
        let n = items.len() + searches.len();
        *self.items.borrow_mut() = items;
        *self.searches.borrow_mut() = searches;
        if n == 0 {
            self.hide();
            return;
        }
        self.ensure_rows(mtm, n);
        self.select(None, false);
        let mut height = PADDING;
        {
            let items = self.items.borrow();
            let searches = self.searches.borrow();
            for (i, row) in self.rows.borrow().iter().enumerate() {
                let visible = i < n;
                row.view.setHidden(!visible);
                if !visible {
                    continue;
                }
                let row_height = if let Some(e) = items.get(i) {
                    let title = if e.title.is_empty() { &e.url } else { &e.title };
                    row.title.setStringValue(&NSString::from_str(title));
                    row.url.setStringValue(&NSString::from_str(&e.url));
                    let icon = crate::favicon::key(&e.url).and_then(|k| crate::favicon::get(&k));
                    let tint = icon.is_none();
                    row.icon
                        .setImage(icon.or_else(|| ui::symbol("globe", "")).as_deref());
                    row.icon
                        .setContentTintColor(tint.then(NSColor::secondaryLabelColor).as_deref());
                    row.search.set(false);
                    ROW_HEIGHT
                } else {
                    let text = &searches[i - items.len()];
                    row.title.setStringValue(&NSString::from_str(text));
                    row.url.setStringValue(&NSString::from_str(""));
                    row.icon
                        .setImage(ui::symbol("magnifyingglass", "").as_deref());
                    row.icon
                        .setContentTintColor(Some(&NSColor::secondaryLabelColor()));
                    row.search.set(true);
                    SEARCH_ROW_HEIGHT
                };
                row.view
                    .setFrame(ui::rect(PADDING, height, 0.0, row_height));
                height += row_height;
            }
        }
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
            None if delta > 0 => 0,
            None => n - 1,
            Some(i) => (i as isize + delta).rem_euclid(n as isize) as usize,
        };
        self.select(Some(next), false);
        true
    }

    /// What Enter opens: the highlighted history URL or search suggestion.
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
            let selected = self.selected.clone();
            view.on_layer(move |_, l| {
                let fill =
                    (selected.get() == Some(index)).then(NSColor::selectedContentBackgroundColor);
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
