//! The user's network panel: every request of this browser as its proxy saw it — a filterable table and the
//! selected request's headers and bodies. The user sees everything (nothing redacted: it is their own traffic) and
//! switches decryption and body capture here too. Redrawn only when the proxy records something new.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSControlTextEditingDelegate, NSFont,
    NSScrollView, NSSearchField, NSSearchFieldDelegate, NSSplitView, NSTableColumn, NSTableView,
    NSTableViewDataSource, NSTableViewDelegate, NSTextFieldDelegate, NSTextView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::{NSInteger, NSNotification, NSObject, NSObjectProtocol, NSString, NSTimer};
use pw_i18n as l;
use pw_protocol::net::{Body, Exchange, ExchangeState, ExchangeSummary};

use crate::ui::{self, Target};

const WIDTH: f64 = 980.0;
const HEIGHT: f64 = 600.0;
const BAR: f64 = 40.0;
/// Rows kept in the table (the proxy keeps more in memory).
const MAX_ROWS: usize = 5_000;
/// Characters of a body shown in the detail view.
const BODY_SHOWN: usize = 200_000;

/// The table's columns: id, title (in the interface's language), width.
fn columns() -> [(&'static str, &'static str, f64); 8] {
    [
        ("id", "#", 52.0),
        ("method", l::NETWORK_COL_METHOD(), 70.0),
        ("status", l::NETWORK_COL_STATUS(), 60.0),
        ("url", l::NETWORK_COL_URL(), 480.0),
        ("type", l::NETWORK_COL_TYPE(), 80.0),
        ("size", l::NETWORK_COL_SIZE(), 80.0),
        ("time", l::NETWORK_COL_TIME(), 70.0),
        ("page", l::NETWORK_COL_PAGE(), 60.0),
    ]
}

struct Ivars {
    rows: Rc<RefCell<Vec<ExchangeSummary>>>,
    selected: Box<dyn Fn(Option<u64>)>,
    filter_changed: Box<dyn Fn()>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWNetworkSource"]
    #[ivars = Ivars]
    struct Source;

    unsafe impl NSObjectProtocol for Source {}

    unsafe impl NSTableViewDataSource for Source {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn rows(&self, _t: &NSTableView) -> NSInteger {
            self.ivars().rows.borrow().len() as NSInteger
        }

        #[unsafe(method_id(tableView:objectValueForTableColumn:row:))]
        fn value(
            &self,
            _t: &NSTableView,
            column: Option<&NSTableColumn>,
            row: NSInteger,
        ) -> Option<Retained<AnyObject>> {
            self.cell_value(column, row)
        }
    }

    unsafe impl NSTableViewDelegate for Source {
        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_changed(&self, n: &NSNotification) {
            let Some(table) = n.object().and_then(|o| o.downcast::<NSTableView>().ok()) else {
                return;
            };
            let row = table.selectedRow();
            let id = usize::try_from(row)
                .ok()
                .and_then(|r| self.ivars().rows.borrow().get(r).map(|e| e.id));
            (self.ivars().selected)(id);
        }
    }

    unsafe impl NSControlTextEditingDelegate for Source {
        #[unsafe(method(controlTextDidChange:))]
        fn filter_changed(&self, _n: &NSNotification) {
            (self.ivars().filter_changed)();
        }
    }

    unsafe impl NSTextFieldDelegate for Source {}
    unsafe impl NSSearchFieldDelegate for Source {}
);

impl Source {
    fn cell_value(
        &self,
        column: Option<&NSTableColumn>,
        row: NSInteger,
    ) -> Option<Retained<AnyObject>> {
        let rows = self.ivars().rows.borrow();
        let e = rows.get(usize::try_from(row).ok()?)?;
        let id = column?.identifier().to_string();
        Some(Retained::into_super(Retained::into_super(
            NSString::from_str(&cell(e, &id)),
        )))
    }
}

fn cell(e: &ExchangeSummary, column: &str) -> String {
    match column {
        "id" => e.id.to_string(),
        "method" => e.method.clone(),
        "status" => match (e.state, e.status) {
            (ExchangeState::Held, _) => l::NETWORK_STATE_HELD().to_string(),
            (ExchangeState::Failed, _) => l::NETWORK_STATE_FAILED().to_string(),
            (_, Some(s)) => s.to_string(),
            (ExchangeState::Pending, None) => l::NETWORK_STATE_PENDING().to_string(),
            (ExchangeState::Done, None) => String::new(),
        },
        "url" => e.url.clone(),
        "type" => e.resource.clone().unwrap_or_default(),
        "size" => e.size.map(size).unwrap_or_default(),
        "time" => e.duration_ms.map(|d| format!("{d} ms")).unwrap_or_default(),
        "page" => e.page.as_ref().map(|p| p.0.clone()).unwrap_or_default(),
        _ => String::new(),
    }
}

fn size(b: u64) -> String {
    match b {
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

fn matches(e: &ExchangeSummary, filter: &str) -> bool {
    filter.is_empty()
        || e.url.to_ascii_lowercase().contains(filter)
        || e.method.eq_ignore_ascii_case(filter)
        || e.status.is_some_and(|s| s.to_string() == filter)
}

fn body_text(b: &Body) -> String {
    match (&b.text, &b.base64) {
        (Some(t), _) => {
            let shown: String = t.chars().take(BODY_SHOWN).collect();
            if shown.len() < t.len() || b.truncated {
                format!(
                    "{shown}\n{}",
                    l::fill(l::NETWORK_DETAIL_TRUNCATED(), &[("size", &size(b.size))])
                )
            } else {
                shown
            }
        }
        _ => l::fill(l::NETWORK_DETAIL_BINARY(), &[("size", &b.size.to_string())]),
    }
}

/// The detail view's text for one exchange.
fn detail(e: &Exchange) -> String {
    let s = &e.summary;
    let mut out = format!(
        "{} {}\n{}",
        s.method,
        s.url,
        [
            s.status.map(|x| x.to_string()),
            s.size.map(size),
            s.duration_ms.map(|d| format!("{d} ms"))
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    );
    if !s.decrypted {
        out.push_str(&format!("\n\n{}", l::NETWORK_DETAIL_ENCRYPTED()));
    }
    if let Some(r) = &s.rule {
        out.push_str(&format!(
            "\n{}",
            l::fill(l::NETWORK_DETAIL_RULE(), &[("rule", r)])
        ));
    }
    if let Some(err) = &e.error {
        out.push_str(&format!(
            "\n{}",
            l::fill(l::NETWORK_DETAIL_ERROR(), &[("error", err)])
        ));
    }
    let section = |out: &mut String, title: &str, headers: &[pw_protocol::net::Header]| {
        if headers.is_empty() {
            return;
        }
        out.push_str(&format!("\n\n{title}\n"));
        for h in headers {
            out.push_str(&format!("  {}: {}\n", h.name, h.value));
        }
    };
    section(
        &mut out,
        l::NETWORK_DETAIL_REQUEST_HEADERS(),
        &e.request_headers,
    );
    if let Some(b) = &e.request_body {
        out.push_str(&format!(
            "\n{}\n{}\n",
            l::NETWORK_DETAIL_REQUEST_BODY(),
            body_text(b)
        ));
    }
    section(
        &mut out,
        l::NETWORK_DETAIL_RESPONSE_HEADERS(),
        &e.response_headers,
    );
    if let Some(b) = &e.response_body {
        out.push_str(&format!(
            "\n{}\n{}\n",
            l::NETWORK_DETAIL_RESPONSE_BODY(),
            body_text(b)
        ));
    }
    if let Some(ws) = &e.ws {
        out.push_str(&format!(
            "\n{}\n",
            l::fill(
                l::NETWORK_DETAIL_WEBSOCKET(),
                &[
                    ("sent", &ws.sent_frames.to_string()),
                    ("received", &ws.received_frames.to_string())
                ]
            )
        ));
    }
    out
}

struct Panel {
    window: Retained<NSWindow>,
    table: Retained<NSTableView>,
    detail: Retained<NSTextView>,
    filter: Retained<NSSearchField>,
    decrypt: Retained<NSButton>,
    bodies: Retained<NSButton>,
    count: Retained<objc2_app_kit::NSTextField>,
    rows: Rc<RefCell<Vec<ExchangeSummary>>>,
    selected: Cell<Option<u64>>,
    /// Proxy revision last drawn.
    drawn: Cell<u64>,
    /// What the detail view shows: (id, revision), so it is rebuilt only when that exchange changed.
    shown: Cell<Option<(u64, u64)>>,
    _keep: Vec<Retained<AnyObject>>,
}

thread_local! {
    static PANEL: RefCell<Option<Rc<Panel>>> = const { RefCell::new(None) };
}

/// Opens the panel (or brings it to the front).
pub fn show(mtm: MainThreadMarker) {
    if let Some(p) = PANEL.with(|p| p.borrow().clone()) {
        p.window.makeKeyAndOrderFront(None);
        p.refresh(true);
        return;
    }
    let p = build(mtm);
    p.window.center();
    p.window.makeKeyAndOrderFront(None);
    p.refresh(true);
    PANEL.with(|slot| *slot.borrow_mut() = Some(p));
}

/// Test hooks: opens the panel, sets the filter, selects an exchange, writes a PNG of the panel. Returns the rows
/// shown and the detail text.
#[cfg(feature = "test-hooks")]
pub fn test_drive(
    mtm: MainThreadMarker,
    filter: Option<&str>,
    select: Option<u64>,
    png: Option<&str>,
) -> Result<serde_json::Value, String> {
    show(mtm);
    let p = PANEL.with(|p| p.borrow().clone()).ok_or("no panel")?;
    if let Some(f) = filter {
        p.filter.setStringValue(&NSString::from_str(f));
    }
    if let Some(id) = select {
        p.selected.set(Some(id));
    }
    p.refresh(true);
    if let Some(path) = png {
        // The frame view: it draws the window background the controls sit on.
        let content = p.window.contentView().ok_or("no content view")?;
        let view = unsafe { content.superview() }.unwrap_or(content);
        let bounds = view.bounds();
        let rep = view
            .bitmapImageRepForCachingDisplayInRect(bounds)
            .ok_or("no bitmap")?;
        view.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
        let data = unsafe {
            rep.representationUsingType_properties(
                objc2_app_kit::NSBitmapImageFileType::PNG,
                &objc2_foundation::NSDictionary::new(),
            )
        }
        .ok_or("no PNG")?;
        std::fs::write(path, data.to_vec()).map_err(|e| e.to_string())?; // io-ok: test hooks only
        // The same through the views' own drawing (PDF), which also catches what layer caching misses.
        let pdf = view.dataWithPDFInsideRect(bounds);
        std::fs::write(format!("{path}.pdf"), pdf.to_vec()).map_err(|e| e.to_string())?; // io-ok: test hooks only
    }
    let rows: Vec<String> = p
        .rows
        .borrow()
        .iter()
        .map(|e| format!("{} {}", e.method, e.url))
        .collect();
    let frame = |v: &objc2_app_kit::NSView| {
        let f = v.frame();
        [f.origin.x, f.origin.y, f.size.width, f.size.height]
    };
    let scroll = p.detail.enclosingScrollView();
    Ok(serde_json::json!({
        "rows": rows,
        "detail": p.detail.string().to_string(),
        "detail_frame": frame(&p.detail),
        "detail_scroll_frame": scroll.as_ref().map(|s| frame(s)),
    }))
}

/// Whether the panel is open, and how many rows it shows (test hooks).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn state() -> Option<(bool, usize)> {
    PANEL.with(|p| {
        p.borrow()
            .as_ref()
            .map(|p| (p.window.isVisible(), p.rows.borrow().len()))
    })
}

impl Panel {
    /// Reloads the table when the proxy recorded something since the last draw (or when `force`d).
    fn refresh(&self, force: bool) {
        if !self.window.isVisible() && !force {
            // Closed: what it listed is let go (up to MAX_ROWS exchanges and a body's text); it is rebuilt on open.
            if !self.rows.borrow().is_empty() {
                self.rows.borrow_mut().clear();
                self.table.reloadData();
                self.detail.setString(&NSString::from_str(""));
                self.shown.set(None);
                self.drawn.set(0);
            }
            return;
        }
        self.decrypt.setState(crate::net::decrypt() as NSInteger);
        let Some(proxy) = crate::net::proxy() else {
            return;
        };
        self.bodies.setState(proxy.bodies() as NSInteger);
        let revision = proxy.revision();
        if !force && revision == self.drawn.get() {
            return;
        }
        self.drawn.set(revision);
        let filter = self
            .filter
            .stringValue()
            .to_string()
            .trim()
            .to_ascii_lowercase();
        let mut all = proxy.list(0, usize::MAX, pw_net::View::Full, |_| true, None, None);
        all.retain(|e| matches(e, &filter));
        let skip = all.len().saturating_sub(MAX_ROWS);
        *self.rows.borrow_mut() = all.split_off(skip);
        self.table.reloadData();
        let n = self.rows.borrow().len();
        self.count.setStringValue(&NSString::from_str(&l::fill(
            l::NETWORK_COUNT(),
            &[("count", &n.to_string())],
        )));
        // Keep the selection on the same exchange.
        let row = self
            .selected
            .get()
            .and_then(|id| self.rows.borrow().iter().position(|e| e.id == id));
        match row {
            Some(r) => {
                let set = objc2_foundation::NSIndexSet::indexSetWithIndex(r);
                self.table
                    .selectRowIndexes_byExtendingSelection(&set, false);
            }
            None => unsafe { self.table.deselectAll(None) },
        }
        self.show_detail(revision);
    }

    fn show_detail(&self, revision: u64) {
        let id = self.selected.get();
        if let (Some(id), Some((shown, at))) = (id, self.shown.get())
            && shown == id
            && at == revision
        {
            return;
        }
        let text = match id.and_then(|id| crate::net::proxy()?.get(id, true, pw_net::View::Full)) {
            Some(e) => detail(&e),
            None => l::NETWORK_DETAIL_NONE().to_string(),
        };
        self.shown.set(id.map(|i| (i, revision)));
        self.detail.setString(&NSString::from_str(&text));
    }
}

fn build(mtm: MainThreadMarker) -> Rc<Panel> {
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            ui::rect(0.0, 0.0, WIDTH, HEIGHT),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Resizable
                | NSWindowStyleMask::Miniaturizable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str(l::NETWORK_TITLE()));
    window.setMinSize(objc2_foundation::NSSize::new(520.0, 300.0));
    let content = window.contentView().expect("content view");
    let flex_w = NSAutoresizingMaskOptions::ViewWidthSizable;
    let pin_top = NSAutoresizingMaskOptions::ViewMinYMargin;

    let filter = NSSearchField::new(mtm);

    filter.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
    filter.setFrame(ui::rect(10.0, HEIGHT - BAR + 8.0, 320.0, 24.0));
    filter.setPlaceholderString(Some(&NSString::from_str(l::NETWORK_FILTER())));
    filter.setAutoresizingMask(pin_top);
    content.addSubview(&filter);

    let rows: Rc<RefCell<Vec<ExchangeSummary>>> = Default::default();
    let weak: Rc<RefCell<std::rc::Weak<Panel>>> = Default::default();
    let on_select = {
        let weak = weak.clone();
        move |id: Option<u64>| {
            if let Some(p) = weak.borrow().upgrade() {
                p.selected.set(id);
                let revision = crate::net::proxy().map_or(0, |x| x.revision());
                p.show_detail(revision);
            }
        }
    };
    let on_filter = {
        let weak = weak.clone();
        move || {
            if let Some(p) = weak.borrow().upgrade() {
                p.refresh(true);
            }
        }
    };
    let source = Source::alloc(mtm).set_ivars(Ivars {
        rows: rows.clone(),
        selected: Box::new(on_select),
        filter_changed: Box::new(on_filter),
    });
    let source: Retained<Source> = unsafe { msg_send![super(source), init] };
    unsafe { filter.setDelegate(Some(ProtocolObject::from_ref(&*source))) };

    let decrypt_target = Target::new(mtm, || crate::net::set_decrypt(!crate::net::decrypt()));
    let decrypt = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &NSString::from_str(l::NETWORK_DECRYPT()),
            Some(&decrypt_target),
            Some(Target::selector()),
            mtm,
        )
    };
    decrypt.setFrame(ui::rect(346.0, HEIGHT - BAR + 9.0, 150.0, 22.0));
    decrypt.setAutoresizingMask(pin_top);
    content.addSubview(&decrypt);
    let bodies_target = Target::new(mtm, || {
        if let Some(p) = crate::net::proxy() {
            p.set_bodies(!p.bodies());
        }
    });
    let bodies = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &NSString::from_str(l::NETWORK_BODIES()),
            Some(&bodies_target),
            Some(Target::selector()),
            mtm,
        )
    };
    bodies.setFrame(ui::rect(500.0, HEIGHT - BAR + 9.0, 140.0, 22.0));
    bodies.setAutoresizingMask(pin_top);
    content.addSubview(&bodies);
    let count = ui::label(mtm, "", 12.0);
    count.setFrame(ui::rect(WIDTH - 170.0, HEIGHT - BAR + 11.0, 160.0, 18.0));
    count.setAlignment(objc2_app_kit::NSTextAlignment::Right);
    count.setAutoresizingMask(pin_top | NSAutoresizingMaskOptions::ViewMinXMargin);
    content.addSubview(&count);

    let split = NSSplitView::new(mtm);
    split.setFrame(ui::rect(0.0, 0.0, WIDTH, HEIGHT - BAR));
    split.setVertical(false);
    split.setAutoresizingMask(flex_w | NSAutoresizingMaskOptions::ViewHeightSizable);

    let table = NSTableView::new(mtm);

    table.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
    for (id, title, width) in columns() {
        let column =
            NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), &NSString::from_str(id));
        column.setTitle(&NSString::from_str(title));
        column.setWidth(width);
        table.addTableColumn(&column);
    }
    table.setUsesAlternatingRowBackgroundColors(true);
    table.setColumnAutoresizingStyle(
        objc2_app_kit::NSTableViewColumnAutoresizingStyle::LastColumnOnlyAutoresizingStyle,
    );
    unsafe {
        table.setDataSource(Some(ProtocolObject::from_ref(&*source)));
        table.setDelegate(Some(ProtocolObject::from_ref(&*source)));
    }
    let table_scroll = NSScrollView::new(mtm);
    table_scroll.setFrame(ui::rect(0.0, 0.0, WIDTH, (HEIGHT - BAR) * 0.6));
    table_scroll.setDocumentView(Some(&table));
    table_scroll.setHasVerticalScroller(true);
    table_scroll.setHasHorizontalScroller(true);

    let detail_scroll: Retained<NSScrollView> = NSTextView::scrollableTextView(mtm);
    detail_scroll.setFrame(ui::rect(0.0, 0.0, WIDTH, (HEIGHT - BAR) * 0.4));
    let detail = detail_scroll
        .documentView()
        .and_then(|v| v.downcast::<NSTextView>().ok())
        .expect("text view");
    // TextKit 1: plain, possibly large text, drawn in the view itself (TextKit 2 draws in separate layers).
    let _ = unsafe { detail.layoutManager() };
    detail.setEditable(false);
    detail.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(11.0, 0.0)));
    detail.setString(&NSString::from_str(l::NETWORK_DETAIL_NONE()));
    split.addSubview(&table_scroll);
    split.addSubview(&detail_scroll);
    content.addSubview(&split);
    split.adjustSubviews();
    split.setPosition_ofDividerAtIndex((HEIGHT - BAR) * 0.55, 0);

    let panel = Rc::new(Panel {
        window,
        table,
        detail,
        filter,
        decrypt,
        bodies,
        count,
        rows,
        selected: Cell::new(None),
        drawn: Cell::new(u64::MAX),
        shown: Cell::new(None),
        _keep: vec![
            Retained::into_super(Retained::into_super(source)),
            Retained::into_super(Retained::into_super(decrypt_target)),
            Retained::into_super(Retained::into_super(bodies_target)),
        ],
    });
    *weak.borrow_mut() = Rc::downgrade(&panel);
    // Redraws twice a second while open, only when the proxy recorded something new.
    let w = Rc::downgrade(&panel);
    let tick = block2::RcBlock::new(move |_t: std::ptr::NonNull<NSTimer>| {
        if let Some(p) = w.upgrade() {
            p.refresh(false);
        }
    });
    unsafe { NSTimer::scheduledTimerWithTimeInterval_repeats_block(0.5, true, &tick) };
    panel
}
