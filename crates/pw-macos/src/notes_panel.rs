//! The user's notes panel: a popover under the toolbar's notes button with the notes of the shown site —
//! a list (title and tags, newest first) and an editor (title, tags, content). Every edit is saved to `AppState`
//! at once (written off the main thread by `persist`); a note without a title is titled from its content.
//! Agents never see these notes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSButton, NSColor, NSControlTextEditingDelegate, NSFont, NSPopover, NSPopoverBehavior,
    NSPopoverDelegate, NSScrollView, NSTextDelegate, NSTextField, NSTextFieldDelegate, NSTextView,
    NSTextViewDelegate, NSView, NSViewController,
};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol, NSRectEdge, NSSize, NSString};
use pw_core::site_notes::{self, SiteNotes};

use crate::ui::{self, Mouse, PwView, Target, colors};

struct Ivars {
    changed: Box<dyn Fn()>,
    closed: Box<dyn Fn()>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWNotesDelegate"]
    #[ivars = Ivars]
    struct NotesDelegate;

    unsafe impl NSObjectProtocol for NotesDelegate {}

    unsafe impl NSTextDelegate for NotesDelegate {
        #[unsafe(method(textDidChange:))]
        fn text_did_change(&self, _n: &NSNotification) {
            (self.ivars().changed)();
        }
    }

    unsafe impl NSTextViewDelegate for NotesDelegate {}

    unsafe impl NSControlTextEditingDelegate for NotesDelegate {
        #[unsafe(method(controlTextDidChange:))]
        fn control_text_did_change(&self, _n: &NSNotification) {
            (self.ivars().changed)();
        }
    }

    unsafe impl NSTextFieldDelegate for NotesDelegate {}

    unsafe impl NSPopoverDelegate for NotesDelegate {
        #[unsafe(method(popoverDidClose:))]
        fn popover_did_close(&self, n: &NSNotification) {
            // The popover is reused: a close that comes in after it was shown again for this panel isn't this
            // panel's.
            let reshown = n
                .object()
                .and_then(|o| o.downcast::<NSPopover>().ok())
                .is_some_and(|p| p.isShown() && is_delegate(&p, self));
            if !reshown {
                (self.ivars().closed)();
            }
        }
    }
);

thread_local! {
    /// The one popover every notes panel shows in (see `ui::ReusedPopover`).
    static POPOVER: ui::ReusedPopover = const { ui::ReusedPopover::new() };
}

/// Whether `delegate` is the popover's delegate now.
fn is_delegate(popover: &NSPopover, delegate: &NotesDelegate) -> bool {
    popover.delegate().is_some_and(|d| {
        std::ptr::eq(
            Retained::as_ptr(&d).cast::<u8>(),
            (delegate as *const NotesDelegate).cast::<u8>(),
        )
    })
}

/// Panel metrics (docs/design.md, "Panels").
const WIDTH: f64 = 400.0;
const HEIGHT: f64 = 448.0;
const PAD: f64 = 2.0 * ui::metrics::CONTENT_INSET;
const ROW: f64 = 44.0;
const LIST_HEIGHT: f64 = 148.0;
const HEADER: f64 = 58.0;
const CARD_PAD: f64 = 12.0;

/// "Today, 14:32", "Yesterday, 09:10", or the date, in the user's format.
fn when(ms: u64) -> String {
    let date = objc2_foundation::NSDate::dateWithTimeIntervalSince1970(ms as f64 / 1000.0);
    let formatter = objc2_foundation::NSDateFormatter::new();
    formatter.setDateStyle(objc2_foundation::NSDateFormatterStyle::ShortStyle);
    formatter.setTimeStyle(objc2_foundation::NSDateFormatterStyle::ShortStyle);
    formatter.setDoesRelativeDateFormatting(true);
    formatter.stringFromDate(&date).to_string()
}

/// A rounded group on the panel (docs/design.md, "card").
fn card(mtm: MainThreadMarker) -> Retained<PwView> {
    let card = PwView::new(mtm);
    card.on_layer(|v, l| {
        let dark = ui::is_dark(v);
        let border = colors::border();
        ui::style_layer(
            l,
            Some(&colors::card(dark)),
            (!dark).then_some((&*border, 0.5)),
            ui::metrics::CONTENT_RADIUS,
        )
    });
    card
}

/// A hairline between a card's rows.
fn hairline(mtm: MainThreadMarker) -> Retained<PwView> {
    let line = PwView::new(mtm);
    line.on_layer(|_, l| ui::style_layer(l, Some(&colors::border()), None, 0.0));
    line
}

/// An editable field without a box: the card around it is the box.
fn bare_field(mtm: MainThreadMarker, placeholder: &str, font: &NSFont) -> Retained<NSTextField> {
    let f = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
    f.setPlaceholderString(Some(&NSString::from_str(placeholder)));
    f.setBordered(false);
    f.setBezeled(false);
    f.setDrawsBackground(false);
    f.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
    f.setFont(Some(font));
    f
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn with_notes<R>(f: impl FnOnce(&mut SiteNotes) -> R) -> Option<R> {
    crate::app::with_state(|s| f(&mut s.site_notes))
}

struct Parts {
    site: String,
    selected: Cell<Option<u64>>,
    /// Loading a note into the editor fires change notifications; they must not save it back.
    loading: Cell<bool>,
    title: Retained<NSTextField>,
    tags: Retained<NSTextField>,
    content: Retained<NSTextView>,
    list: Retained<PwView>,
    list_scroll: Retained<NSScrollView>,
    empty: Retained<NSTextField>,
    rows: RefCell<Vec<Retained<PwView>>>,
    /// Enabled while a note is selected.
    delete_button: RefCell<Option<Retained<NSButton>>>,
    on_saved: Box<dyn Fn()>,
}

impl Parts {
    /// Saves the editor into the selected note (or a new one), then refreshes the list.
    fn save(self: &Rc<Self>) {
        if self.loading.get() {
            return;
        }
        let title = self.title.stringValue().to_string();
        let tags = site_notes::parse_tags(&self.tags.stringValue().to_string());
        let content = self.content.string().to_string();
        let now = now_ms();
        let changed = with_notes(|n| match self.selected.get() {
            Some(id) => {
                let changed = n.update(&self.site, id, &title, tags, &content, now);
                if n.get(&self.site, id).is_none() {
                    self.selected.set(None); // emptied: deleted
                }
                changed
            }
            None => match n.add(&self.site, &title, tags, &content, now) {
                Some(id) => {
                    self.selected.set(Some(id));
                    true
                }
                None => false,
            },
        })
        .unwrap_or(false);
        if changed {
            crate::app::with_state(|s| s.site_notes_dirty = true);
            self.rebuild_list();
            (self.on_saved)();
        }
    }

    fn load(self: &Rc<Self>, id: Option<u64>) {
        let note = id.and_then(|id| with_notes(|n| n.get(&self.site, id).cloned()).flatten());
        self.loading.set(true);
        self.selected.set(note.as_ref().map(|n| n.id));
        let (title, tags, content) = match &note {
            // An automatic title shows as empty: it keeps following the content until the user types one.
            Some(n) => (
                if n.title_auto {
                    String::new()
                } else {
                    n.title.clone()
                },
                n.tags.join(", "),
                n.content.clone(),
            ),
            None => Default::default(),
        };
        self.title.setStringValue(&NSString::from_str(&title));
        self.tags.setStringValue(&NSString::from_str(&tags));
        self.content.setString(&NSString::from_str(&content));
        self.loading.set(false);
        self.rebuild_list();
    }

    fn new_note(self: &Rc<Self>) {
        self.load(None);
        if let Some(w) = self.content.window() {
            w.makeFirstResponder(Some(&self.content));
        }
    }

    fn delete(self: &Rc<Self>) {
        let Some(id) = self.selected.get() else {
            return;
        };
        if with_notes(|n| n.delete(&self.site, id)).unwrap_or(false) {
            crate::app::with_state(|s| s.site_notes_dirty = true);
            (self.on_saved)();
        }
        let next = with_notes(|n| n.notes(&self.site).first().map(|n| n.id)).flatten();
        self.load(next);
    }

    fn rebuild_list(self: &Rc<Self>) {
        let mtm = MainThreadMarker::new().expect("main thread");
        for row in self.rows.borrow_mut().drain(..) {
            row.removeFromSuperview();
        }
        let notes: Vec<(u64, String, String)> = with_notes(|n| {
            n.notes(&self.site)
                .iter()
                .map(|n| {
                    let mut second: Vec<String> = n.tags.iter().map(|t| format!("#{t}")).collect();
                    second.push(when(n.updated));
                    (n.id, n.title.clone(), second.join("  ·  "))
                })
                .collect()
        })
        .unwrap_or_default();
        self.empty.setHidden(!notes.is_empty());
        let width = self.list_scroll.contentSize().width;
        self.list.setFrame(ui::rect(
            0.0,
            0.0,
            width,
            (notes.len() as f64 * ROW).max(self.list_scroll.contentSize().height),
        ));
        let selected = self.selected.get();
        if let Some(b) = self.delete_button.borrow().as_ref() {
            b.setEnabled(selected.is_some());
        }
        for (i, (id, title, second)) in notes.into_iter().enumerate() {
            let row = PwView::new(mtm);
            let is_selected = selected == Some(id);
            row.on_layer(move |_, l| {
                let fill = is_selected.then(|| colors::tint(&crate::theme::accent()));
                ui::style_layer(l, fill.as_deref(), None, 7.0)
            });
            let t = ui::label(mtm, &title, 13.0);
            t.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
                objc2_app_kit::NSFontWeightMedium
            })));
            let g = ui::label(mtm, &second, 11.0);
            g.setTextColor(Some(&NSColor::secondaryLabelColor()));
            row.addSubview(&t);
            row.addSubview(&g);
            let (tl, gl) = (t.clone(), g.clone());
            row.on_layout(move |v| {
                let w = v.bounds().size.width - 20.0;
                tl.setFrame(ui::rect(10.0, 6.0, w, 17.0));
                gl.setFrame(ui::rect(10.0, 24.0, w, 14.0));
            });
            let weak = Rc::downgrade(self);
            row.on_mouse(move |_, m| {
                if let (Mouse::Down { .. }, Some(p)) = (m, weak.upgrade()) {
                    p.load(Some(id));
                }
            });
            row.setFrame(ui::rect(0.0, i as f64 * ROW, width, ROW - 2.0));
            row.relayout();
            self.list.addSubview(&row);
            self.rows.borrow_mut().push(row);
        }
    }
}

pub struct NotesPanel {
    popover: Retained<NSPopover>,
    parts: Rc<Parts>,
    _delegate: Retained<NotesDelegate>,
    _targets: [Retained<Target>; 2],
}

impl NotesPanel {
    /// Shows the notes of `site` under `anchor`. `on_saved` runs after every saved change (toolbar refresh);
    /// `on_close` when the popover closes (click outside, Esc, or the button again).
    pub fn show(
        mtm: MainThreadMarker,
        anchor: &NSView,
        site: &str,
        on_saved: impl Fn() + 'static,
        on_close: impl Fn() + 'static,
    ) -> Self {
        let root = PwView::new(mtm);
        root.setFrame(ui::rect(0.0, 0.0, WIDTH, HEIGHT));
        root.on_layer(|v, l| ui::style_layer(l, Some(&colors::panel(ui::is_dark(v))), None, 0.0));
        let semibold = unsafe { objc2_app_kit::NSFontWeightSemibold };
        let header = ui::label(mtm, site, 14.0);
        header.setFont(Some(&NSFont::systemFontOfSize_weight(14.0, semibold)));
        let privacy = ui::label(mtm, pw_i18n::NOTES_PRIVATE(), 11.0);
        privacy.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let lock = ui::image_view(
            mtm,
            ui::symbol("lock.fill", pw_i18n::NOTES_PRIVATE()).as_deref(),
        );
        lock.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));

        let list_card = card(mtm);
        let list = PwView::new(mtm);
        let list_scroll = NSScrollView::new(mtm);
        list_scroll.setDocumentView(Some(&list));
        list_scroll.setHasVerticalScroller(true);
        list_scroll.setAutohidesScrollers(true);
        list_scroll.setDrawsBackground(false);
        list_card.addSubview(&list_scroll);
        let empty = ui::label(mtm, pw_i18n::NOTES_EMPTY(), 12.0);
        empty.setTextColor(Some(&NSColor::secondaryLabelColor()));
        empty.setAlignment(objc2_app_kit::NSTextAlignment::Center);
        list_card.addSubview(&empty);

        let editor_card = card(mtm);
        let title = bare_field(
            mtm,
            pw_i18n::NOTES_TITLE_PLACEHOLDER(),
            &NSFont::systemFontOfSize_weight(14.0, semibold),
        );
        let tags = bare_field(
            mtm,
            pw_i18n::NOTES_TAGS_PLACEHOLDER(),
            &NSFont::systemFontOfSize(12.0),
        );
        tags.setTextColor(Some(&NSColor::secondaryLabelColor()));
        let (line1, line2) = (hairline(mtm), hairline(mtm));
        let content_scroll: Retained<NSScrollView> = NSTextView::scrollableTextView(mtm);
        content_scroll.setDrawsBackground(false);
        content_scroll.setAutohidesScrollers(true);
        let content = content_scroll
            .documentView()
            .and_then(|v| v.downcast::<NSTextView>().ok())
            .expect("scrollableTextView holds a text view");
        content.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        content.setRichText(false);
        content.setAllowsUndo(true);
        content.setDrawsBackground(false);
        content.setTextContainerInset(NSSize::new(2.0, 6.0));
        for v in [&*title as &NSView, &tags, &line1, &line2, &content_scroll] {
            editor_card.addSubview(v);
        }

        let parts = Rc::new(Parts {
            site: site.to_owned(),
            selected: Cell::new(None),
            loading: Cell::new(false),
            title: title.clone(),
            tags: tags.clone(),
            content: content.clone(),
            list: list.clone(),
            list_scroll: list_scroll.clone(),
            empty: empty.clone(),
            rows: RefCell::new(Vec::new()),
            delete_button: RefCell::new(None),
            on_saved: Box::new(on_saved),
        });

        let delegate: Retained<NotesDelegate> = {
            let weak = Rc::downgrade(&parts);
            let this = NotesDelegate::alloc(mtm).set_ivars(Ivars {
                changed: Box::new(move || {
                    if let Some(p) = weak.upgrade() {
                        p.save();
                    }
                }),
                closed: Box::new(on_close),
            });
            unsafe { msg_send![super(this), init] }
        };
        content.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        unsafe { title.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        unsafe { tags.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };

        let (new_button, new_target) = {
            let weak = Rc::downgrade(&parts);
            ui::icon_button(mtm, "square.and.pencil", pw_i18n::NOTES_NEW(), move || {
                if let Some(p) = weak.upgrade() {
                    p.new_note();
                }
            })
        };
        let (delete_button, delete_target) = {
            let weak = Rc::downgrade(&parts);
            ui::icon_button(mtm, "trash", pw_i18n::NOTES_DELETE(), move || {
                if let Some(p) = weak.upgrade() {
                    p.delete();
                }
            })
        };
        *parts.delete_button.borrow_mut() = Some(delete_button.clone());

        for v in [
            &*header as &NSView,
            &privacy,
            &lock,
            &new_button,
            &delete_button,
            &list_card,
            &editor_card,
        ] {
            root.addSubview(v);
        }
        let views = (
            header.clone(),
            privacy.clone(),
            lock.clone(),
            new_button.clone(),
            delete_button.clone(),
        );
        let cards = (list_card.clone(), editor_card.clone());
        let list_parts = (list_scroll.clone(), empty.clone());
        let editor = (
            title.clone(),
            tags.clone(),
            line1.clone(),
            line2.clone(),
            content_scroll.clone(),
        );
        root.on_layout(move |v| {
            let (w, h) = (v.bounds().size.width, v.bounds().size.height);
            let (hd, pv, lk, nb, db) = &views;
            let button = ui::metrics::ICON_BUTTON;
            nb.setFrame(ui::rect(w - PAD - button, PAD - 2.0, button, button));
            db.setFrame(ui::rect(
                w - PAD - 2.0 * button - 4.0,
                PAD - 2.0,
                button,
                button,
            ));
            let text_width = w - 2.0 * PAD - 2.0 * button - 12.0;
            hd.setFrame(ui::rect(PAD, PAD - 2.0, text_width, 18.0));
            lk.setFrame(ui::rect(PAD, PAD + 19.0, 11.0, 13.0));
            pv.setFrame(ui::rect(PAD + 15.0, PAD + 18.0, text_width - 15.0, 15.0));
            let (lc, ec) = &cards;
            let cw = w - 2.0 * PAD;
            lc.setFrame(ui::rect(PAD, HEADER, cw, LIST_HEIGHT));
            let (ls, e) = &list_parts;
            ls.setFrame(ui::rect(4.0, 4.0, cw - 8.0, LIST_HEIGHT - 8.0));
            e.setFrame(ui::rect(
                CARD_PAD,
                LIST_HEIGHT / 2.0 - 9.0,
                cw - 2.0 * CARD_PAD,
                17.0,
            ));
            let ey = HEADER + LIST_HEIGHT + 12.0;
            ec.setFrame(ui::rect(PAD, ey, cw, h - ey - PAD));
            let (t, g, l1, l2, cs) = &editor;
            let inner = cw - 2.0 * CARD_PAD;
            t.setFrame(ui::rect(CARD_PAD, 9.0, inner, 20.0));
            l1.setFrame(ui::rect(CARD_PAD, 35.75, cw - CARD_PAD, 0.5));
            g.setFrame(ui::rect(CARD_PAD, 42.0, inner, 18.0));
            l2.setFrame(ui::rect(CARD_PAD, 65.75, cw - CARD_PAD, 0.5));
            cs.setFrame(ui::rect(6.0, 70.0, cw - 12.0, h - ey - PAD - 74.0));
        });
        root.relayout();

        let controller = NSViewController::new(mtm);
        controller.setView(&root);
        let popover = POPOVER.with(|p| p.prepare(mtm));
        popover.setContentViewController(Some(&controller));
        popover.setContentSize(NSSize::new(WIDTH, HEIGHT));
        popover.setBehavior(NSPopoverBehavior::Transient);
        popover.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        popover.showRelativeToRect_ofView_preferredEdge(anchor.bounds(), anchor, NSRectEdge::MaxY);

        // Open on the most recent note, or a fresh one.
        let first = with_notes(|n| n.notes(site).first().map(|n| n.id)).flatten();
        parts.load(first);
        if let Some(window) = content.window() {
            window.makeFirstResponder(Some(&content));
        }
        Self {
            popover,
            parts,
            _delegate: delegate,
            _targets: [new_target, delete_target],
        }
    }

    /// Whether the popover shows this panel (it is shared with the panels before and after it).
    pub fn is_shown(&self) -> bool {
        self.popover.isShown() && is_delegate(&self.popover, &self._delegate)
    }

    pub fn close(&self) {
        if self.is_shown() {
            unsafe { self.popover.performClose(None) };
        }
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// Types into the content as the keyboard would (undoable, saved like any edit).
    pub fn insert(&self, text: &str) {
        unsafe {
            let _: () = msg_send![&*self.parts.content, insertText: &*NSString::from_str(text)];
        }
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// Sets the title or tags field as typing would, then saves.
    pub fn set_field(&self, field: &str, text: &str) {
        let f = if field == "tags" {
            &self.parts.tags
        } else {
            &self.parts.title
        };
        f.setStringValue(&NSString::from_str(text));
        self.parts.save();
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// "new", "delete", or "select:<index in the list>".
    pub fn action(&self, action: &str) -> bool {
        match action {
            "new" => self.parts.new_note(),
            "delete" => self.parts.delete(),
            a => {
                let Some(i) = a
                    .strip_prefix("select:")
                    .and_then(|i| i.parse::<usize>().ok())
                else {
                    return false;
                };
                let id = with_notes(|n| n.notes(&self.parts.site).get(i).map(|n| n.id)).flatten();
                let Some(id) = id else { return false };
                self.parts.load(Some(id));
            }
        }
        true
    }
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
/// The address of the popover the notes panel shows in, once it has shown.
pub fn popover_id() -> Option<usize> {
    POPOVER.with(|p| p.id())
}
