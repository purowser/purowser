//! Find in page. ⌘F opens a small bar at the top right of the page: a field that searches as the
//! user types, the match count ("3 of 143"), previous and next, and close. Return and ⇧Return move through the
//! matches, Escape closes it. Built the first time it opens.
//!
//! The search is WebKit's own: the private `_findString:options:maxCount:` (Safari's: it counts the matches and
//! highlights them all) where the web view has it, else the public `findString:withConfiguration:` (finds and moves,
//! without a count). One find delegate serves every page and says which web view answered.

use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSColor, NSControlTextEditingDelegate, NSEventModifierFlags, NSFont, NSTextField,
    NSTextFieldDelegate, NSTextView,
};
use objc2_foundation::{NSNotification, NSObject, NSString};

use crate::ui::{self, PwView, colors};

pub const WIDTH: f64 = 340.0;
pub const HEIGHT: f64 = 38.0;
/// Matches counted at most (more show as "1000+").
const MAX_COUNT: usize = 1000;

/// What the user did in the bar.
pub enum FindEvent {
    Changed(String),
    Next,
    Previous,
    Close,
}

/// What a search found.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found {
    /// `total` matches (when counted), the current one at `index` (0-based, when known).
    Matches {
        total: Option<usize>,
        index: Option<usize>,
    },
    None,
}

pub struct FieldIvars {
    handler: Rc<dyn Fn(FindEvent)>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWFindFieldDelegate"]
    #[ivars = FieldIvars]
    struct FieldDelegate;

    unsafe impl NSObjectProtocol for FieldDelegate {}

    unsafe impl NSControlTextEditingDelegate for FieldDelegate {
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(
            &self,
            _control: &objc2_app_kit::NSControl,
            _tv: &NSTextView,
            command: Sel,
        ) -> Bool {
            let handler = &self.ivars().handler;
            if command == sel!(insertNewline:) || command == sel!(insertLineBreak:) {
                let shift = objc2_app_kit::NSApplication::sharedApplication(self.mtm())
                    .currentEvent()
                    .is_some_and(|e| e.modifierFlags().contains(NSEventModifierFlags::Shift));
                handler(if shift {
                    FindEvent::Previous
                } else {
                    FindEvent::Next
                });
                return Bool::YES;
            }
            if command == sel!(cancelOperation:) {
                handler(FindEvent::Close);
                return Bool::YES;
            }
            Bool::NO
        }

        #[unsafe(method(controlTextDidChange:))]
        fn did_change(&self, n: &NSNotification) {
            if let Some(field) = n.object().and_then(|o| o.downcast::<NSTextField>().ok()) {
                (self.ivars().handler)(FindEvent::Changed(field.stringValue().to_string()));
            }
        }
    }

    unsafe impl NSTextFieldDelegate for FieldDelegate {}
);

pub struct FindBar {
    pub view: Retained<PwView>,
    field: Retained<NSTextField>,
    count: Retained<NSTextField>,
    _delegate: Retained<FieldDelegate>,
}

impl FindBar {
    pub fn new(mtm: MainThreadMarker, handler: Rc<dyn Fn(FindEvent)>) -> Self {
        let view = PwView::new(mtm);
        view.on_layer(|v, l| {
            ui::style_layer(
                l,
                Some(&colors::panel(ui::is_dark(v))),
                Some((&colors::border(), 0.5)),
                10.0,
            )
        });
        view.setHidden(true);

        let field = NSTextField::new(mtm);
        field.setBordered(false);
        field.setDrawsBackground(false);
        field.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
        field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        field.setPlaceholderString(Some(&NSString::from_str(pw_i18n::FIND_PLACEHOLDER())));
        if let Some(cell) = field.cell() {
            cell.setScrollable(true);
            cell.setWraps(false);
        }
        let delegate = FieldDelegate::alloc(mtm).set_ivars(FieldIvars {
            handler: handler.clone(),
        });
        let delegate: Retained<FieldDelegate> = unsafe { msg_send![super(delegate), init] };
        unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*delegate))) };
        view.addSubview(&field);

        let count = ui::label(mtm, "", 11.5);
        count.setTextColor(Some(&NSColor::secondaryLabelColor()));
        count.setAlignment(objc2_app_kit::NSTextAlignment::Right);
        view.addSubview(&count);

        let buttons = [
            ("chevron.up", pw_i18n::FIND_PREVIOUS(), 0u8),
            ("chevron.down", pw_i18n::FIND_NEXT(), 1),
            ("xmark", pw_i18n::FIND_CLOSE(), 2),
        ];
        let mut x = WIDTH - 8.0 - 3.0 * 26.0;
        for (symbol, label, which) in buttons {
            let h = handler.clone();
            let b = ui::circle_button(mtm, symbol, label, 11.0, move || {
                h(match which {
                    0 => FindEvent::Previous,
                    1 => FindEvent::Next,
                    _ => FindEvent::Close,
                })
            });
            b.setFrame(ui::rect(x, (HEIGHT - 24.0) / 2.0, 24.0, 24.0));
            view.addSubview(&b);
            x += 26.0;
        }
        let buttons_x = WIDTH - 8.0 - 3.0 * 26.0;
        count.setFrame(ui::rect(
            buttons_x - 92.0,
            (HEIGHT - 15.0) / 2.0,
            86.0,
            15.0,
        ));
        field.setFrame(ui::rect(
            12.0,
            (HEIGHT - 18.0) / 2.0,
            buttons_x - 92.0 - 18.0,
            18.0,
        ));
        view.setFrame(ui::rect(0.0, 0.0, WIDTH, HEIGHT));

        Self {
            view,
            field,
            count,
            _delegate: delegate,
        }
    }

    /// Shows the bar with the field focused and its text selected.
    pub fn open(&self) {
        self.view.setHidden(false);
        if let Some(window) = self.view.window() {
            window.makeFirstResponder(Some(&self.field));
        }
        if let Some(editor) = self.field.currentEditor() {
            unsafe { editor.selectAll(None) };
        }
    }

    pub fn is_open(&self) -> bool {
        !self.view.isHidden()
    }

    pub fn close(&self) {
        self.view.setHidden(true);
        self.count.setStringValue(&NSString::from_str(""));
    }

    pub fn text(&self) -> String {
        self.field.stringValue().to_string()
    }

    pub fn set_text(&self, text: &str) {
        self.field.setStringValue(&NSString::from_str(text));
    }

    /// The count after a search ("3 of 143", "No results"); empty when the field is empty.
    pub fn show(&self, found: Option<Found>) {
        let text = match found {
            None => String::new(),
            Some(Found::None) => pw_i18n::FIND_NONE().to_string(),
            Some(Found::Matches {
                total: Some(total),
                index: Some(i),
            }) => {
                let total = if total >= MAX_COUNT {
                    format!("{MAX_COUNT}+")
                } else {
                    total.to_string()
                };
                pw_i18n::fill(
                    pw_i18n::FIND_COUNT(),
                    &[("index", &(i + 1).to_string()), ("total", &total)],
                )
            }
            Some(Found::Matches { .. }) => pw_i18n::FIND_FOUND().to_string(),
        };
        self.count.setStringValue(&NSString::from_str(&text));
    }

    /// What the count says (test hooks).
    #[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
    pub fn count_text(&self) -> String {
        self.count.stringValue().to_string()
    }
}

// ── The search ──────────────────────────────────────────────────────────────────────────────────────────────────

define_class!(
    /// WebKit's private find delegate (`_WKFindDelegate`): the count and index of a search, or that it failed.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PWFindDelegate"]
    struct FindDelegate;

    impl FindDelegate {
        #[unsafe(method(_webView:didFindMatches:forString:withMatchIndex:))]
        fn found(&self, wv: &AnyObject, count: usize, _s: &NSString, index: isize) {
            let found = Found::Matches {
                total: Some(count),
                index: usize::try_from(index).ok(),
            };
            deliver(wv, found);
        }

        #[unsafe(method(_webView:didFailToFindString:))]
        fn failed(&self, wv: &AnyObject, _s: &NSString) {
            deliver(wv, Found::None);
        }
    }
);

thread_local! {
    static DELEGATE: std::cell::OnceCell<Retained<FindDelegate>> = const { std::cell::OnceCell::new() };
}

/// The answering window learns the result on the next turn (never from inside WebKit's callback).
fn deliver(wv: &AnyObject, found: Found) {
    let key = wv as *const AnyObject as usize;
    crate::window::defer(move || crate::app::find_result(key, found));
}

/// Searches the page in `webview` for `text` (the next match, or the previous one), case-insensitively, wrapping.
pub fn search(
    mtm: MainThreadMarker,
    webview: &objc2_web_kit::WKWebView,
    text: &str,
    backwards: bool,
) {
    let private: bool =
        unsafe { msg_send![webview, respondsToSelector: sel!(_findString:options:maxCount:)] };
    if private {
        let delegate = DELEGATE.with(|d| {
            d.get_or_init(|| unsafe { msg_send![FindDelegate::alloc(mtm), init] })
                .clone()
        });
        // Case-insensitive, wrap around, overlay, find indicator, highlights, match index; backwards.
        let mut options: usize = 1 | (1 << 4) | (1 << 5) | (1 << 6) | (1 << 7) | (1 << 9);
        if backwards {
            options |= 1 << 3;
        }
        unsafe {
            let _: () = msg_send![webview, _setFindDelegate: &*delegate];
            let _: () = msg_send![webview, _findString: &*NSString::from_str(text), options: options, maxCount: MAX_COUNT];
        }
        return;
    }
    let config = unsafe { objc2_web_kit::WKFindConfiguration::new(mtm) };
    unsafe {
        config.setBackwards(backwards);
        config.setWraps(true);
        config.setCaseSensitive(false);
    }
    let key = Retained::as_ptr(&webview.retain()) as usize;
    let block = block2::RcBlock::new(move |r: std::ptr::NonNull<objc2_web_kit::WKFindResult>| {
        let found = if unsafe { r.as_ref().matchFound() } {
            Found::Matches {
                total: None,
                index: None,
            }
        } else {
            Found::None
        };
        crate::window::defer(move || crate::app::find_result(key, found));
    });
    unsafe {
        webview.findString_withConfiguration_completionHandler(
            &NSString::from_str(text),
            Some(&config),
            &block,
        )
    };
}

/// Clears the highlights a search left (when WebKit has the call).
pub fn clear(webview: &objc2_web_kit::WKWebView) {
    let can: bool = unsafe { msg_send![webview, respondsToSelector: sel!(_hideFindUI)] };
    if can {
        let _: () = unsafe { msg_send![webview, _hideFindUI] };
    }
}

use objc2::Message;
