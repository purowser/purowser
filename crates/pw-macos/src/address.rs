//! Address field: a borderless NSTextField inside a rounded, focus-aware container.
//! Selects everything when it gains focus; Enter submits, Escape reverts; page URL updates never overwrite text
//! the user is editing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{Bool, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSControlTextEditingDelegate, NSFocusRingType, NSFont, NSImageView,
    NSLineBreakMode, NSTextField, NSTextFieldDelegate, NSTextView,
};
use objc2_foundation::{NSNotification, NSObject, NSString};

use crate::ui::{self, PwView, colors};

/// The new tab page's search field: as tall as this, and a capsule (half its height for corners).
pub const LARGE_HEIGHT: f64 = 44.0;
pub const LARGE_RADIUS: f64 = LARGE_HEIGHT / 2.0;

pub enum AddressEvent {
    Submit(String),
    /// A suggestion's open tab of this window was picked: it comes to the front.
    SwitchTab(u64),
    /// Editing started or ended (the container redraws its focus ring).
    FocusChanged,
    /// The security icon was clicked: show the site panel.
    SiteInfo,
}

pub struct FieldDelegateIvars {
    handler: Box<dyn Fn(AddressEvent)>,
    editing: Rc<Cell<bool>>,
    /// Text shown when not editing; restored on Escape.
    shown: Rc<RefCell<String>>,
    suggestions: Rc<crate::suggest::SuggestPopup>,
    /// What the user typed, while the field shows the row the arrows chose instead: Escape puts it back.
    typed: RefCell<Option<String>>,
}

impl FieldDelegate {
    /// The arrows moved the selection: the field shows the chosen row's address or words, as Return would open it.
    fn follow_selection(&self, field: &NSTextField) {
        let Some(chosen) = self.ivars().suggestions.chosen_by_keys() else {
            return;
        };
        let mut typed = self.ivars().typed.borrow_mut();
        if typed.is_none() {
            *typed = Some(field.stringValue().to_string());
        }
        set_text(field, &chosen);
    }
}

/// Sets what the field holds while it is being edited (its editor's text, the caret at the end).
fn set_text(field: &NSTextField, text: &str) {
    match field.currentEditor() {
        Some(editor) => editor.setString(&NSString::from_str(text)),
        None => field.setStringValue(&NSString::from_str(text)),
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWAddressFieldDelegate"]
    #[ivars = FieldDelegateIvars]
    struct FieldDelegate;

    unsafe impl NSObjectProtocol for FieldDelegate {}

    unsafe impl NSControlTextEditingDelegate for FieldDelegate {
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(
            &self,
            control: &objc2_app_kit::NSControl,
            _tv: &NSTextView,
            command: Sel,
        ) -> Bool {
            let Some(field) = control.downcast_ref::<NSTextField>() else {
                return Bool::NO;
            };
            let popup = &self.ivars().suggestions;
            if command == sel!(moveDown:) && popup.move_selection(1) {
                self.follow_selection(field);
                return Bool::YES;
            }
            if command == sel!(moveUp:) && popup.move_selection(-1) {
                self.follow_selection(field);
                return Bool::YES;
            }
            if command == sel!(insertNewline:) {
                // A highlighted suggestion wins over the typed text (which is the first row's).
                let event = match popup.selected_pick() {
                    Some(crate::suggest::Pick::Tab(tab)) => AddressEvent::SwitchTab(tab),
                    Some(crate::suggest::Pick::Open(text)) => AddressEvent::Submit(text),
                    None => AddressEvent::Submit(field.stringValue().to_string()),
                };
                popup.hide();
                self.ivars().typed.replace(None);
                (self.ivars().handler)(event);
                return Bool::YES;
            }
            if command == sel!(cancelOperation:) && popup.is_visible() {
                // What was typed comes back, and the list goes.
                if let Some(typed) = self.ivars().typed.take() {
                    set_text(field, &typed);
                }
                popup.hide();
                return Bool::YES;
            }
            if command == sel!(cancelOperation:) {
                field.setStringValue(&NSString::from_str(&self.ivars().shown.borrow()));
                if let Some(window) = field.window() {
                    window.makeFirstResponder(None);
                }
                return Bool::YES;
            }
            Bool::NO
        }

        #[unsafe(method(controlTextDidBeginEditing:))]
        fn did_begin_editing(&self, _n: &NSNotification) {
            self.ivars().editing.set(true);
            (self.ivars().handler)(AddressEvent::FocusChanged);
        }

        #[unsafe(method(controlTextDidChange:))]
        fn did_change(&self, n: &NSNotification) {
            let Some(field) = n.object().and_then(|o| o.downcast::<NSTextField>().ok()) else {
                return;
            };
            // Typing on makes what the field shows the typed text again.
            self.ivars().typed.replace(None);
            update_suggestions(self.mtm(), &field, &self.ivars().suggestions);
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn did_end_editing(&self, n: &NSNotification) {
            self.ivars().suggestions.hide();
            self.ivars().editing.set(false);
            // Leaving the field without submitting puts the page URL back.
            if let Some(field) = n.object().and_then(|o| o.downcast::<NSTextField>().ok()) {
                field.setStringValue(&NSString::from_str(&self.ivars().shown.borrow()));
            }
            (self.ivars().handler)(AddressEvent::FocusChanged);
        }
    }

    unsafe impl NSTextFieldDelegate for FieldDelegate {}
);

define_class!(
    /// Text field that selects all of its text when it becomes first responder.
    #[unsafe(super(NSTextField, objc2_app_kit::NSControl, objc2_app_kit::NSView, objc2_app_kit::NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWAddressTextField"]
    struct AddressTextField;

    impl AddressTextField {
        /// The field editor's menu: "Paste and Go" (or "Paste and Search") after Paste, while the clipboard holds
        /// text.
        #[unsafe(method_id(textView:menu:forEvent:atIndex:))]
        fn field_menu(
            &self,
            _view: &NSTextView,
            menu: &objc2_app_kit::NSMenu,
            _event: &objc2_app_kit::NSEvent,
            _index: usize,
        ) -> Option<Retained<objc2_app_kit::NSMenu>> {
            add_paste_and_go(self, menu);
            Some(menu.retain())
        }

        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            let ok: bool = unsafe { msg_send![super(self), becomeFirstResponder] };
            if ok {
                // The search suggestion connection opens now, before the first keystroke needs it.
                crate::search_suggest::warm();
                let this: Retained<Self> = self.retain();
                let by_click = objc2_app_kit::NSApplication::sharedApplication(self.mtm())
                    .currentEvent()
                    .is_some_and(|e| e.r#type() == objc2_app_kit::NSEventType::LeftMouseDown);
                let finish = move || {
                    if let Some(editor) = this.currentEditor() {
                        let picked = editor.selectedRange();
                        // Plain text while editing (drops the host highlighting).
                        let plain = this.stringValue();
                        this.setStringValue(&plain);
                        // A plain click selects everything, as in other browsers; a drag keeps what it selected.
                        if by_click && picked.length > 0 {
                            editor.setSelectedRange(picked);
                        } else {
                            unsafe { editor.selectAll(None) };
                        }
                    }
                    if let Some(container) = unsafe { this.superview() } {
                        container.setNeedsDisplay(true);
                    }
                };
                if by_click {
                    // After the press is tracked: the default mode doesn't run while the field editor follows the
                    // mouse (a common-modes block ran mid-drag and replaced the drag's selection).
                    let finish = Cell::new(Some(finish));
                    let block = block2::RcBlock::new(move || {
                        if let Some(f) = finish.take() {
                            f();
                        }
                    });
                    unsafe {
                        let modes = objc2_foundation::NSArray::from_slice(&[
                            objc2_foundation::NSDefaultRunLoopMode,
                        ]);
                        objc2_foundation::NSRunLoop::mainRunLoop().performInModes_block(&modes, &block);
                    }
                } else {
                    crate::window::defer(finish);
                }
            }
            ok
        }
    }
);

pub struct AddressBar {
    pub container: Retained<PwView>,
    large: Rc<Cell<bool>>,
    /// Room kept free at the field's end for what the window puts there (the bookmark star).
    trailing: Rc<Cell<f64>>,
    suggestions: Rc<crate::suggest::SuggestPopup>,
    field: Retained<NSTextField>,
    icon: Retained<NSImageView>,
    _info_target: Retained<crate::ui::Target>,
    _delegate: Retained<FieldDelegate>,
    editing: Rc<Cell<bool>>,
    shown: Rc<RefCell<String>>,
    secure: Cell<Option<bool>>,
}

impl AddressBar {
    pub fn new(mtm: MainThreadMarker, handler: impl Fn(AddressEvent) + 'static) -> Self {
        let editing = Rc::new(Cell::new(false));
        let shown = Rc::new(RefCell::new(String::new()));

        let container = PwView::new(mtm);

        let field: Retained<NSTextField> = {
            let f: Retained<AddressTextField> =
                unsafe { msg_send![AddressTextField::alloc(mtm), init] };
            Retained::into_super(f)
        };
        field.setBezeled(false);
        field.setDrawsBackground(false);
        field.setFocusRingType(NSFocusRingType::None);
        field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        field.setPlaceholderString(Some(&NSString::from_str(pw_i18n::ADDRESS_PLACEHOLDER())));
        field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        field.setUsesSingleLineMode(true);
        if let Some(cell) = field.cell() {
            cell.setScrollable(true);
            cell.setWraps(false);
        }
        field.setAccessibilityLabel(Some(&NSString::from_str(pw_i18n::ADDRESS_PLACEHOLDER())));

        let handler: Rc<dyn Fn(AddressEvent)> = Rc::new(handler);
        let pick = handler.clone();
        let suggestions = crate::suggest::SuggestPopup::new(mtm, move |p| {
            pick(match p {
                crate::suggest::Pick::Open(url) => AddressEvent::Submit(url),
                crate::suggest::Pick::Tab(tab) => AddressEvent::SwitchTab(tab),
            })
        });
        let h = handler.clone();
        let delegate = FieldDelegate::alloc(mtm).set_ivars(FieldDelegateIvars {
            handler: Box::new(move |e| h(e)),
            editing: editing.clone(),
            shown: shown.clone(),
            suggestions: suggestions.clone(),
            typed: RefCell::new(None),
        });
        let delegate: Retained<FieldDelegate> = unsafe { msg_send![super(delegate), init] };
        unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };

        let large = Rc::new(Cell::new(false));
        let trailing = Rc::new(Cell::new(0.0));
        let layout_trailing = trailing.clone();
        let paint_large = large.clone();
        // The field's own fill, the new tab page's too; no ring when it has the keys (the caret and the selection show
        // that).
        container.on_paint(move |view, _| {
            // In the toolbar a capsule, whatever its height.
            let radius = if paint_large.get() {
                LARGE_RADIUS
            } else {
                view.bounds().size.height / 2.0
            };
            ui::fill_rounded(view.bounds(), radius, &colors::fill_field());
        });

        let icon = ui::image_view(
            mtm,
            ui::symbol("magnifyingglass", pw_i18n::ADDRESS_PLACEHOLDER()).as_deref(),
        );
        icon.setContentTintColor(Some(&objc2_app_kit::NSColor::secondaryLabelColor()));

        container.addSubview(&icon);
        container.addSubview(&field);
        // The icon opens the site panel (security, certificate, permissions) while a page is shown.
        let info_handler = handler.clone();
        let info_target = crate::ui::Target::new(mtm, move || info_handler(AddressEvent::SiteInfo));
        let info = unsafe {
            objc2_app_kit::NSButton::buttonWithTitle_target_action(
                &NSString::from_str(""),
                Some(&info_target),
                Some(crate::ui::Target::selector()),
                mtm,
            )
        };
        info.setBordered(false);
        info.setTransparent(true);
        info.setFrame(icon.bounds());
        info.setAutoresizingMask(
            objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable
                | objc2_app_kit::NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        icon.addSubview(&info);
        let (icon_l, field_l, info_l) = (icon.clone(), field.clone(), info.clone());
        let layout_large = large.clone();
        container.on_layout(move |view| {
            let b = view.bounds();
            // Single-line field exactly as tall as its font's line, centered vertically.
            let line = field_l
                .font()
                .map(|f| (f.ascender() - f.descender() + f.leading()).ceil())
                .unwrap_or(18.0)
                + 2.0;
            let fy = ((b.size.height - line) / 2.0).round();
            if layout_large.get() {
                // The glass leads, as in the toolbar's field; it is no button here (the page has no site). Glass and
                // words stand where the suggestions' icons and words do in the list under the field.
                info_l.setHidden(true);
                icon_l.setFrame(ui::rect(18.0, (b.size.height - 16.0) / 2.0, 16.0, 16.0));
                field_l.setFrame(ui::rect(42.0, fy, b.size.width - 42.0 - 18.0, line));
            } else {
                icon_l.setFrame(ui::rect(10.0, (b.size.height - 14.0) / 2.0, 14.0, 14.0));
                field_l.setFrame(ui::rect(
                    34.0,
                    fy,
                    b.size.width - 44.0 - layout_trailing.get(),
                    line,
                ));
            }
        });

        Self {
            container,
            suggestions,
            large,
            trailing,
            field,
            icon,
            _info_target: info_target,
            _delegate: delegate,
            editing,
            shown,
            secure: Cell::new(None),
        }
    }

    /// Shows the page's URL (unless the user is editing) and the security icon.
    pub fn show(&self, url: &str, secure: Option<bool>) {
        let changed = *self.shown.borrow() != url;
        *self.shown.borrow_mut() = url.to_string();
        // What the user typed is kept. A field that only has the focus (clicked, or a new tab's) follows the page:
        // it kept the old address while an agent navigated the tab the user watched. Still all selected, so typing
        // replaces it.
        if !self.editing.get() {
            match self.field.currentEditor() {
                None => self.field.setAttributedStringValue(&display_url(url)),
                Some(editor) if changed => {
                    self.field.setStringValue(&NSString::from_str(url));
                    editor.setString(&NSString::from_str(url));
                    unsafe { editor.selectAll(None) };
                }
                Some(_) => {}
            }
        }
        if self.secure.get() != secure {
            self.secure.set(secure);
            let (name, label) = match secure {
                Some(true) => ("lock.fill", pw_i18n::ADDRESS_SECURE()),
                Some(false) => ("exclamationmark.triangle", pw_i18n::ADDRESS_NOT_SECURE()),
                None => ("magnifyingglass", pw_i18n::ADDRESS_PLACEHOLDER()),
            };
            self.icon.setImage(ui::symbol(name, label).as_deref());
            self.icon.setToolTip(Some(&NSString::from_str(label)));
        }
    }

    /// The selected range (start, length) while the field is edited (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn selection(&self) -> Option<(usize, usize)> {
        let editor = self.field.currentEditor()?;
        let r = editor.selectedRange();
        Some((r.location, r.length))
    }

    /// Keeps `width` free at the field's end (laid out by the caller's next `relayout`).
    pub fn set_trailing(&self, width: f64) {
        self.trailing.set(width);
    }

    /// What the field says of the connection: `Some(true)` with the lock, `Some(false)` with the warning (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn secure(&self) -> Option<bool> {
        self.secure.get()
    }

    /// Whether the user is editing the field.
    pub fn is_editing(&self) -> bool {
        self.editing.get() || self.field.currentEditor().is_some()
    }

    /// Ends editing and shows the page's URL again: the user asked for a reload or for back or forward, and what
    /// they had typed (or deleted) goes.
    pub fn revert(&self) {
        if self.is_editing() {
            self.field.abortEditing();
            self.editing.set(false);
            self.suggestions.hide();
        }
        self.field
            .setAttributedStringValue(&display_url(&self.shown.borrow()));
        self.container.setNeedsDisplay(true);
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
    /// The text the field shows.
    pub fn text(&self) -> String {
        self.field.stringValue().to_string()
    }

    /// Where the site panel points.
    pub fn icon_view(&self) -> Retained<objc2_app_kit::NSView> {
        Retained::into_super(Retained::into_super(self.icon.clone()))
    }

    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks (and the engine host)
    pub fn field(&self) -> Retained<NSTextField> {
        self.field.clone()
    }

    /// The new tab page's search field: bigger type, a taller capsule in the same fill, the glass leading.
    pub fn set_large(&self) {
        self.large.set(true);
        self.field.setFont(Some(&NSFont::systemFontOfSize(15.0)));
        self.container.relayout();
        self.container.setNeedsDisplay(true);
    }

    /// Test hooks: the corner radius the field is filled with.
    #[cfg(feature = "test-hooks")]
    pub fn large_radius(&self) -> f64 {
        if self.large.get() {
            LARGE_RADIUS
        } else {
            self.container.bounds().size.height / 2.0
        }
    }

    /// Clears the text (new tab page after a search).
    pub fn clear(&self) {
        *self.shown.borrow_mut() = String::new();
        self.field.setStringValue(&NSString::from_str(""));
    }

    /// ⌘L: focus and select everything.
    pub fn focus(&self) {
        if let Some(window) = self.field.window() {
            window.makeFirstResponder(Some(&self.field));
        }
    }

    pub fn redraw(&self) {
        self.container.setNeedsDisplay(true);
    }
}

thread_local! {
    /// Test hooks: stands in for the clipboard (tests never write the Mac's own).
    static TEST_CLIPBOARD: RefCell<Option<String>> = const { RefCell::new(None) };
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn set_test_clipboard(text: Option<String>) {
    TEST_CLIPBOARD.with(|c| *c.borrow_mut() = text);
}

/// The clipboard's text, trimmed (none when empty).
fn clipboard_text() -> Option<String> {
    if cfg!(feature = "test-hooks")
        && let Some(t) = TEST_CLIPBOARD.with(|c| c.borrow().clone())
    {
        return Some(t);
    }
    let text = objc2_app_kit::NSPasteboard::generalPasteboard()
        .stringForType(unsafe { objc2_app_kit::NSPasteboardTypeString })?
        .to_string();
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

/// Adds "Paste and Go" / "Paste and Search" after the menu's Paste item: what the clipboard holds is submitted as if
/// typed and Return pressed.
fn add_paste_and_go(field: &NSTextField, menu: &objc2_app_kit::NSMenu) {
    let Some(text) = clipboard_text() else { return };
    let is_url = matches!(
        pw_core::input::resolve(&text, pw_core::input::DEFAULT_SEARCH),
        Some(pw_core::input::Resolved::Url(_))
    );
    let title = if is_url {
        pw_i18n::ADDRESS_PASTE_AND_GO()
    } else {
        pw_i18n::ADDRESS_PASTE_AND_SEARCH()
    };
    let field = field.retain();
    let item = ui::menu_item(field.mtm(), title, move || {
        let Some(text) = clipboard_text() else { return };
        if let Some(delegate) = field.delegate()
            && let Ok(d) = delegate.downcast::<FieldDelegate>()
        {
            (d.ivars().handler)(AddressEvent::Submit(text));
        }
    });
    let at = menu
        .itemArray()
        .iter()
        .position(|i| i.action() == Some(sel!(paste:)))
        .map(|i| i + 1)
        .unwrap_or(0);
    menu.insertItem_atIndex(&item, at as isize);
}

/// The address field's menu as a right click would build it (test hooks): its item titles.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn menu_titles_for(field: &NSTextField) -> Vec<String> {
    let mtm = field.mtm();
    let menu = objc2_app_kit::NSMenu::new(mtm);
    let paste = unsafe {
        objc2_app_kit::NSMenuItem::initWithTitle_action_keyEquivalent(
            objc2_app_kit::NSMenuItem::alloc(mtm),
            &NSString::from_str("Paste"),
            Some(sel!(paste:)),
            &NSString::from_str(""),
        )
    };
    menu.addItem(&paste);
    add_paste_and_go(field, &menu);
    menu.itemArray()
        .iter()
        .map(|i| i.title().to_string())
        .collect()
}

/// The menu the field editor itself builds for a right click while the field is edited (test hooks): its titles.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn editor_menu_titles(field: &NSTextField) -> Vec<String> {
    let Some(window) = field.window() else {
        return Vec::new();
    };
    window.makeFirstResponder(Some(field));
    let Some(editor) = field.currentEditor() else {
        return Vec::new();
    };
    let event = objc2_app_kit::NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
        objc2_app_kit::NSEventType::RightMouseDown,
        field.convertPoint_toView(objc2_foundation::NSPoint::new(10.0, 5.0), None),
        objc2_app_kit::NSEventModifierFlags::empty(),
        0.0,
        window.windowNumber(),
        None,
        0,
        1,
        1.0,
    );
    let Some(event) = event else {
        return Vec::new();
    };
    let menu: Option<Retained<objc2_app_kit::NSMenu>> =
        unsafe { msg_send![&*editor, menuForEvent: &*event] };
    menu.map(|m| {
        m.itemArray()
            .iter()
            .map(|i| i.title().to_string())
            .collect()
    })
    .unwrap_or_default()
}

/// Chooses "Paste and Go" / "Paste and Search" (test hooks).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn paste_and_go(field: &NSTextField) -> bool {
    let menu = objc2_app_kit::NSMenu::new(field.mtm());
    add_paste_and_go(field, &menu);
    if menu.numberOfItems() == 0 {
        return false;
    }
    menu.performActionForItemAtIndex(0);
    true
}

/// Types `text` into the address field and presses Enter through the real field editor (test hooks).
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks (and the engine host)
pub fn submit_as_typed(field: &NSTextField, text: &str) {
    let Some(window) = field.window() else { return };
    window.makeFirstResponder(Some(field));
    field.setStringValue(&NSString::from_str(text));
    if let Some(editor) = field.currentEditor()
        && let Ok(view) = editor.downcast::<NSTextView>()
    {
        unsafe {
            objc2_app_kit::NSStandardKeyBindingResponding::doCommandBySelector(
                &*view,
                sel!(insertNewline:),
            )
        };
    }
}

/// Not editing: the host in the primary color, everything else secondary (the full URL is still the value, so
/// focusing the field shows and edits the real URL).
fn display_url(url: &str) -> Retained<objc2_foundation::NSAttributedString> {
    use objc2::AnyThread;
    use objc2_foundation::{NSMutableAttributedString, NSRange};
    let text = NSString::from_str(url);
    let s = NSMutableAttributedString::initWithString(NSMutableAttributedString::alloc(), &text);
    let all = NSRange::new(0, text.length());
    unsafe {
        s.addAttribute_value_range(
            objc2_app_kit::NSFontAttributeName,
            &NSFont::systemFontOfSize(13.0),
            all,
        );
        s.addAttribute_value_range(
            objc2_app_kit::NSForegroundColorAttributeName,
            &objc2_app_kit::NSColor::secondaryLabelColor(),
            all,
        );
    }
    if let Some((start, len)) = host_range(url) {
        // UTF-16 offsets for NSRange.
        let start16 = url[..start].encode_utf16().count();
        let len16 = url[start..start + len].encode_utf16().count();
        unsafe {
            s.addAttribute_value_range(
                objc2_app_kit::NSForegroundColorAttributeName,
                &objc2_app_kit::NSColor::labelColor(),
                NSRange::new(start16, len16),
            );
        }
    }
    Retained::into_super(s)
}

/// Byte range of the host in an http(s) URL.
fn host_range(url: &str) -> Option<(usize, usize)> {
    let start = url.find("://")? + 3;
    if !url.starts_with("http") {
        return None;
    }
    let len = url[start..]
        .find(['/', '?', '#'])
        .unwrap_or(url.len() - start);
    Some((start, len))
}

/// Recomputes the suggestions for the field's current text and shows them under the field: history matches at once,
/// with the search suggestions known so far; the rest of the search suggestions when Google answers.
fn update_suggestions(
    mtm: objc2::MainThreadMarker,
    field: &NSTextField,
    popup: &Rc<crate::suggest::SuggestPopup>,
) {
    let text = field.stringValue().to_string();
    let wanted = crate::search_suggest::wanted(&text);
    let searches = if wanted {
        crate::search_suggest::known(&text)
    } else {
        Vec::new()
    };
    show_suggestions(mtm, field, popup, &text, searches);
    if wanted && !crate::search_suggest::answered(&text) {
        let (field, popup) = (field.retain(), popup.clone());
        crate::search_suggest::fetch(&text, move |asked, list| {
            // Only while the field is still being edited with that text.
            let now = field.stringValue().to_string();
            if field.currentEditor().is_some() && now.trim() == asked {
                show_suggestions(mtm, &field, &popup, &now, list.to_vec());
            }
        });
    }
}

fn show_suggestions(
    mtm: objc2::MainThreadMarker,
    field: &NSTextField,
    popup: &Rc<crate::suggest::SuggestPopup>,
    text: &str,
    searches: Vec<String>,
) {
    use crate::suggest::{Item, Kind};
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // A private window's field completes searches but shows nothing of the history or the bookmarks (the profile's,
    // not its own).
    let private = field
        .window()
        .is_some_and(|w| crate::app::is_private_window(&w));
    let typed = text.trim();
    let mut rows: Vec<Item> = Vec::new();
    // The address Return opens: the history doesn't list it again.
    let mut goes_to = None;
    // First, what Return does with the typed text: no surprise when it is pressed with nothing chosen.
    match pw_core::input::resolve(typed, pw_core::input::DEFAULT_SEARCH) {
        Some(pw_core::input::Resolved::Url(url)) => {
            goes_to = Some(url.clone());
            rows.push(Item {
                kind: Kind::Go,
                title: url.clone(),
                detail: String::new(),
                target: typed.to_string(),
                icon_url: Some(url),
                tab: None,
            });
        }
        Some(pw_core::input::Resolved::Search { query, .. }) => rows.push(Item {
            kind: Kind::Search,
            title: pw_i18n::fill(pw_i18n::SUGGEST_SEARCH_FOR(), &[("words", &query)]),
            detail: String::new(),
            target: typed.to_string(),
            icon_url: None,
            tab: None,
        }),
        None => {}
    }
    let words: Vec<String> = typed
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect();
    let matches = |title: &str, url: &str| {
        let (title, url) = (title.to_lowercase(), url.to_lowercase());
        !words.is_empty() && words.iter().all(|w| title.contains(w) || url.contains(w))
    };
    let mut shown: std::collections::HashSet<String> = std::collections::HashSet::new();
    // The window's open tabs (the user's own, not the one in front).
    for (id, title, url) in open_tabs(field) {
        if rows.iter().filter(|r| r.kind == Kind::Tab).count() >= crate::suggest::TABS_OR_BOOKMARKS
        {
            break;
        }
        if matches(&title, &url) && shown.insert(url.clone()) {
            rows.push(Item {
                kind: Kind::Tab,
                title: if title.is_empty() { url.clone() } else { title },
                detail: pw_i18n::fill(pw_i18n::SUGGEST_TAB(), &[("url", &url)]),
                target: url.clone(),
                icon_url: Some(url),
                tab: Some(id),
            });
        }
    }
    if !private {
        // The matching ones only, looked over where they are (an import brings thousands).
        let found: Vec<(String, String)> = crate::app::with_state(|s| {
            s.bookmarks
                .items()
                .iter()
                .filter(|b| !shown.contains(&b.url) && matches(&b.title, &b.url))
                .take(crate::suggest::TABS_OR_BOOKMARKS)
                .map(|b| (b.title.clone(), b.url.clone()))
                .collect()
        })
        .unwrap_or_default();
        for (title, url) in found {
            shown.insert(url.clone());
            rows.push(Item {
                kind: Kind::Bookmark,
                title: if title.is_empty() { url.clone() } else { title },
                detail: pw_i18n::fill(pw_i18n::SUGGEST_BOOKMARK(), &[("url", &url)]),
                target: url.clone(),
                icon_url: Some(url),
                tab: None,
            });
        }
    }
    // A tab or a bookmark of the address Return opens says something of its own; the history's row wouldn't.
    shown.extend(goes_to);
    let mut items = if private {
        Vec::new()
    } else {
        crate::app::with_state(|s| s.history.suggest(text, crate::suggest::MAX_ROWS, now))
            .unwrap_or_default()
    };
    // The browser's own pages, first, while `purowser:` is being typed.
    let own = crate::internal_pages::suggestions(text);
    let pages = own.len();
    if !own.is_empty() {
        items.retain(|e| !crate::internal_pages::is_internal(&e.url));
        items.splice(0..0, own);
    }
    items.retain(|e| !shown.contains(&e.url));
    let room = if searches.is_empty() {
        crate::suggest::MAX_ROWS
    } else {
        crate::suggest::HISTORY_WITH_SEARCHES
    };
    // The tabs and bookmarks listed count against the room; the first row comes on top of it.
    let taken = rows
        .iter()
        .filter(|r| matches!(r.kind, Kind::Tab | Kind::Bookmark))
        .count();
    let mut left = room.saturating_sub(taken).max(1);
    // Asked for by their scheme, all of them.
    if crate::internal_pages::is_internal(typed) {
        left = left.max(pages);
    }
    items.truncate(left);
    for e in items {
        rows.push(Item {
            kind: Kind::History,
            title: if e.title.is_empty() {
                e.url.clone()
            } else {
                e.title
            },
            detail: e.url.clone(),
            target: e.url.clone(),
            icon_url: Some(e.url),
            tab: None,
        });
    }
    for words in searches {
        rows.push(Item {
            kind: Kind::Suggestion,
            title: words.clone(),
            detail: String::new(),
            target: words,
            icon_url: None,
            tab: None,
        });
    }
    let (Some(window), Some(anchor)) = (field.window(), unsafe { field.superview() }) else {
        return;
    };
    popup.show(mtm, &window, &anchor, rows);
}

/// The open tabs of `field`'s window that the user may switch to: their own (not an agent's), not the one in front;
/// each as its id, title and address.
fn open_tabs(field: &NSTextField) -> Vec<(u64, String, String)> {
    let Some(ns) = field.window() else {
        return Vec::new();
    };
    crate::app::with_state(|s| {
        s.windows
            .iter()
            .find_map(|w| {
                let w = w.try_borrow().ok()?;
                std::ptr::eq(w.ns_window(), &*ns).then(|| {
                    w.tab_snapshots()
                        .into_iter()
                        .filter(|t| t.owner == "human" && !t.active && !t.url.is_empty())
                        .map(|t| (t.id, t.title, t.url))
                        .collect::<Vec<_>>()
                })
            })
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

impl AddressBar {
    /// Types `text` into the field as if by the user and refreshes suggestions (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn type_text(&self, mtm: objc2::MainThreadMarker, text: &str) {
        self.focus();
        if let Some(editor) = self.field.currentEditor() {
            editor.setString(&NSString::from_str(text));
        } else {
            self.field.setStringValue(&NSString::from_str(text));
        }
        update_suggestions(mtm, &self.field, &self.suggestions);
    }

    /// The pointer over a row of the list, or a press on it (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn point_at_suggestion(&self, row: Option<usize>, press: bool) -> bool {
        match (row, press) {
            (Some(r), true) => self.suggestions.press(r),
            _ => {
                self.suggestions.hover(row);
                true
            }
        }
    }

    /// The selected row and whether the pointer chose it (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn suggestion_selection(&self) -> Option<(usize, bool)> {
        self.suggestions.selection()
    }

    /// The row that shows highlighted, selected or not (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn suggestion_highlighted(&self) -> Option<usize> {
        if self.suggestions.is_visible() {
            self.suggestions.highlighted()
        } else {
            None
        }
    }

    /// What each row opens, in order (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn suggestion_urls(&self) -> Vec<String> {
        if self.suggestions.is_visible() {
            self.suggestions
                .items()
                .into_iter()
                .map(|e| e.target)
                .collect()
        } else {
            Vec::new()
        }
    }

    /// What each row is, in order (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn suggestion_kinds(&self) -> Vec<&'static str> {
        if self.suggestions.is_visible() {
            self.suggestions
                .items()
                .into_iter()
                .map(|e| e.kind.name())
                .collect()
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn host_ranges() {
        assert_eq!(super::host_range("https://example.com/a"), Some((8, 11)));
        assert_eq!(super::host_range("http://x.test"), Some((7, 6)));
        assert_eq!(super::host_range("about:blank"), None);
    }
}
