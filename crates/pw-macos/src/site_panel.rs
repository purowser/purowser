//! The site panel, from the address bar's security icon: whether the connection is secure, the site's certificate
//! (who it was issued to and by, until when; macOS's own viewer one click away), the permissions the user decided for
//! the site, a way to clear the site's cookies and stored data, and the workflows agents learned there. It draws its own surface and groups rows in cards
//! (docs/design.md, "Panels"); it is built when it opens and released when it closes.

use std::cell::RefCell;

use objc2::rc::Retained;
use std::ffi::c_void;

use objc2::runtime::{AnyClass, AnyObject, Sel};
use objc2::{MainThreadMarker, Message, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSColor, NSFont, NSPopover, NSPopoverBehavior, NSTextField, NSView,
    NSViewController, NSWindow,
};
use objc2_foundation::{NSRectEdge, NSSize, NSString};

use crate::ui::{self, PwView, Target, colors};

// `SFCertificatePanel` lives in SecurityInterface.
#[link(name = "SecurityInterface", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRetain(cf: *const c_void) -> *const c_void;
    fn CFRelease(cf: *const c_void);
}

/// A page's `SecTrustRef`, retained.
pub struct Trust(*const c_void);

impl Drop for Trust {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

/// The trust of the page's main resource (HTTPS only).
pub fn trust_of(webview: &objc2_web_kit::WKWebView) -> Option<Trust> {
    // Untyped send: `SecTrustRef` isn't an Objective-C object, and typed sends check the encoding.
    let f: unsafe extern "C" fn(*const c_void, Sel) -> *const c_void =
        unsafe { std::mem::transmute(objc2::ffi::objc_msgSend as *const ()) };
    let t = unsafe { f(webview as *const _ as *const c_void, sel!(serverTrust)) };
    (!t.is_null()).then(|| Trust(unsafe { CFRetain(t) }))
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecTrustCopyCertificateChain(trust: *const c_void) -> *const c_void;
    fn SecCertificateCopySubjectSummary(cert: *const c_void) -> *const c_void;
    fn SecCertificateCopyValues(
        cert: *const c_void,
        keys: *const c_void,
        error: *mut *const c_void,
    ) -> *const c_void;
    static kSecOIDX509V1ValidityNotAfter: *const c_void;
    static kSecPropertyKeyValue: *const c_void;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeArrayCallBacks: c_void;
    fn CFArrayCreate(
        allocator: *const c_void,
        values: *const *const c_void,
        count: isize,
        callbacks: *const c_void,
    ) -> *const c_void;
    fn CFArrayGetCount(array: *const c_void) -> isize;
    fn CFArrayGetValueAtIndex(array: *const c_void, index: isize) -> *const c_void;
    fn CFDictionaryGetValue(dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, kind: isize, out: *mut c_void) -> bool;
}

/// What the panel says about the site's certificate.
#[derive(Default)]
struct Certificate {
    subject: Option<String>,
    issuer: Option<String>,
    expires: Option<String>,
}

/// A retained `CFStringRef` as a string; releases it.
unsafe fn take_string(s: *const c_void) -> Option<String> {
    if s.is_null() {
        return None;
    }
    // CFString is toll-free bridged to NSString.
    let text = unsafe { &*(s as *const NSString) }.to_string();
    unsafe { CFRelease(s) };
    Some(text)
}

/// The leaf certificate's subject and expiry, and who issued it (the next certificate's subject).
fn certificate(trust: &Trust) -> Certificate {
    let mut out = Certificate::default();
    unsafe {
        let chain = SecTrustCopyCertificateChain(trust.0);
        if chain.is_null() {
            return out;
        }
        let count = CFArrayGetCount(chain);
        if count > 0 {
            let leaf = CFArrayGetValueAtIndex(chain, 0);
            out.subject = take_string(SecCertificateCopySubjectSummary(leaf));
            out.expires = expiry(leaf);
        }
        if count > 1 {
            out.issuer = take_string(SecCertificateCopySubjectSummary(CFArrayGetValueAtIndex(
                chain, 1,
            )));
        }
        CFRelease(chain);
    }
    out
}

/// The certificate's "not valid after" date, formatted for the user.
unsafe fn expiry(cert: *const c_void) -> Option<String> {
    unsafe {
        let key = kSecOIDX509V1ValidityNotAfter;
        let keys = CFArrayCreate(
            std::ptr::null(),
            &key,
            1,
            &kCFTypeArrayCallBacks as *const c_void,
        );
        let values = SecCertificateCopyValues(cert, keys, std::ptr::null_mut());
        CFRelease(keys);
        if values.is_null() {
            return None;
        }
        let entry = CFDictionaryGetValue(values, key);
        let number = if entry.is_null() {
            std::ptr::null()
        } else {
            CFDictionaryGetValue(entry, kSecPropertyKeyValue)
        };
        let mut seconds = 0f64;
        // kCFNumberDoubleType = 13; the value counts seconds from 2001-01-01.
        let ok = !number.is_null()
            && CFNumberGetValue(number, 13, &mut seconds as *mut f64 as *mut c_void);
        CFRelease(values);
        if !ok {
            return None;
        }
        let date = objc2_foundation::NSDate::dateWithTimeIntervalSinceReferenceDate(seconds);
        let formatter = objc2_foundation::NSDateFormatter::new();
        formatter.setDateStyle(objc2_foundation::NSDateFormatterStyle::MediumStyle);
        formatter.setTimeStyle(objc2_foundation::NSDateFormatterStyle::NoStyle);
        Some(formatter.stringFromDate(&date).to_string())
    }
}

/// Panel metrics (docs/design.md, "Panels").
const WIDTH: f64 = 340.0;
const PAD: f64 = 2.0 * ui::metrics::CONTENT_INSET;
const CARD_PAD: f64 = 12.0;
const ROW: f64 = 30.0;
const CARD_WIDTH: f64 = WIDTH - 2.0 * PAD;

/// The panel and the targets of its buttons.
type Open = (Retained<NSPopover>, Vec<Retained<Target>>);

thread_local! {
    /// The open panel and its button targets (kept alive while it shows).
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    /// The one popover the panel shows in (see `ui::ReusedPopover`).
    static POPOVER: ui::ReusedPopover = const { ui::ReusedPopover::new() };
}

/// What the panel shows about the page.
pub struct SiteInfo {
    pub url: String,
    pub secure: Option<bool>,
    /// For the certificate viewer (HTTPS only).
    pub trust: Option<Trust>,
    /// The page's view: its data store is the one cleared, and it loads again after.
    pub webview: Retained<objc2_web_kit::WKWebView>,
}

pub fn show(mtm: MainThreadMarker, anchor: &NSView, window: &NSWindow, info: SiteInfo) {
    close();
    let Some(origin) = crate::permissions::origin_of(&info.url) else {
        return;
    };
    let host = origin
        .split_once("://")
        .map_or(origin.as_str(), |(_, h)| h)
        .to_string();
    let decisions = crate::permissions::of(&origin);
    let mut targets = vec![];
    let mut stack = Stack::new(mtm);

    // Header: the connection state as a badge, the host, the state in words.
    let secure = info.secure == Some(true);
    let (state, color) = if secure {
        (pw_i18n::SITE_PANEL_SECURE(), NSColor::systemGreenColor())
    } else {
        (
            pw_i18n::SITE_PANEL_NOT_SECURE(),
            NSColor::systemOrangeColor(),
        )
    };
    stack.add(&header(mtm, &host, secure, state, &color), 36.0);
    stack.gap(14.0);

    // The certificate (macOS's viewer one click away), or what an insecure connection means.
    if let Some(trust) = info.trust {
        let cert = certificate(&trust);
        let mut rows = vec![];
        for (key, value) in [
            (pw_i18n::SITE_PANEL_ISSUED_TO(), cert.subject),
            (pw_i18n::SITE_PANEL_ISSUED_BY(), cert.issuer),
            (pw_i18n::SITE_PANEL_EXPIRES(), cert.expires),
        ] {
            if let Some(value) = value {
                rows.push(value_row(mtm, key, &value));
            }
        }
        let window = window.retain();
        let target = Target::new(mtm, move || {
            close();
            show_certificate(&window, &trust);
        });
        rows.push(button_row(
            mtm,
            pw_i18n::SITE_PANEL_CERTIFICATE(),
            &target,
            &crate::theme::accent(),
        ));
        targets.push(target);
        stack.card(rows);
    } else if !secure {
        stack.card(vec![hint_row(
            mtm,
            pw_i18n::SITE_PANEL_NOT_SECURE_HINT(),
            &color,
        )]);
    }

    stack.gap(16.0);
    stack.heading(pw_i18n::SITE_PANEL_PERMISSIONS());
    let mut rows = vec![];
    if decisions.is_empty() {
        rows.push(icon_row(
            mtm,
            "hand.raised",
            pw_i18n::SITE_PANEL_NO_PERMISSIONS(),
            true,
            None,
        ));
    } else {
        for (device, allowed) in &decisions {
            let (text, tint) = if *allowed {
                (pw_i18n::SITE_PANEL_ALLOWED(), NSColor::systemGreenColor())
            } else {
                (pw_i18n::SITE_PANEL_BLOCKED(), NSColor::systemRedColor())
            };
            rows.push(icon_row(
                mtm,
                device.symbol(),
                device.title(),
                false,
                Some(chip(mtm, text, &tint)),
            ));
        }
        let target = Target::new(mtm, move || {
            crate::permissions::reset(&origin);
            close();
        });
        rows.push(button_row(
            mtm,
            pw_i18n::SITE_PANEL_RESET(),
            &target,
            &crate::theme::accent(),
        ));
        targets.push(target);
    }
    stack.card(rows);

    // The site's cookies and stored data: one button, and what pressing it costs.
    stack.gap(16.0);
    stack.heading(pw_i18n::SITE_PANEL_DATA());
    let webview = info.webview;
    let data_host = host.clone();
    let target = Target::new(mtm, move || {
        clear_site_data(&webview, &data_host);
        close();
    });
    stack.card(vec![
        hint_row(
            mtm,
            pw_i18n::SITE_PANEL_DATA_HINT(),
            &NSColor::secondaryLabelColor(),
        ),
        button_row(
            mtm,
            pw_i18n::SITE_PANEL_DATA_CLEAR(),
            &target,
            &crate::theme::accent(),
        ),
    ]);
    targets.push(target);

    // What agents may do on this site (D-49): the user's, never a page's or an agent's.
    stack.gap(16.0);
    stack.heading(pw_i18n::SITE_PANEL_AGENTS());
    let (row, height) = agents_row(mtm, &host, &mut targets);
    stack.card(vec![(row, height)]);

    // Workflows agents learned here: what they do, how they fared, and a way to remove them.
    let learned = crate::workflows::for_site(&info.url);
    if !learned.is_empty() {
        stack.gap(16.0);
        stack.heading(pw_i18n::SITE_PANEL_WORKFLOWS());
        let mut rows = vec![];
        for (agent, w) in learned {
            let side = w.spec.steps.iter().any(|s| {
                matches!(
                    s,
                    pw_protocol::workflow::Step::Act {
                        side_effect: true,
                        ..
                    }
                )
            });
            let title = pw_i18n::fill(
                pw_i18n::SITE_PANEL_WORKFLOW(),
                &[("name", &w.spec.name), ("agent", &agent)],
            );
            let stats = pw_i18n::fill(
                if side {
                    pw_i18n::SITE_PANEL_WORKFLOW_STATS_SIDE_EFFECTS()
                } else {
                    pw_i18n::SITE_PANEL_WORKFLOW_STATS()
                },
                &[
                    ("runs", &w.runs.to_string()),
                    ("diverged", &w.divergences.to_string()),
                ],
            );
            let (steps_anchor, steps) = (anchor.retain(), pw_protocol::workflow::describe(&w.spec));
            let name = w.spec.name.clone();
            let show = Target::new(mtm, move || {
                // After this click returns: opening the steps releases the panel this button belongs to.
                let (anchor, name, steps) = (steps_anchor.clone(), name.clone(), steps.clone());
                crate::window::defer(move || show_steps(&anchor, &name, &steps));
            });
            let (owner, name) = (agent.clone(), w.spec.name.clone());
            let delete = Target::new(mtm, move || {
                let _ = crate::workflows::delete(&owner, &name);
                close();
            });
            rows.push(workflow_row(
                mtm,
                &title,
                &stats,
                (pw_i18n::SITE_PANEL_WORKFLOW_STEPS(), &show),
                (pw_i18n::SITE_PANEL_WORKFLOW_DELETE(), &delete),
            ));
            targets.push(show);
            targets.push(delete);
        }
        stack.card(rows);
    }

    let (content, height) = stack.finish();
    let controller = NSViewController::new(mtm);
    controller.setView(&content);
    let popover = POPOVER.with(|p| p.prepare(mtm));
    popover.setContentViewController(Some(&controller));
    popover.setContentSize(NSSize::new(WIDTH, height));
    popover.setBehavior(NSPopoverBehavior::Transient);
    popover.showRelativeToRect_ofView_preferredEdge(anchor.bounds(), anchor, NSRectEdge::MaxY);
    OPEN.with(|o| *o.borrow_mut() = Some((popover, targets)));
}

/// The panel's views from the top: each added at the full card width, with gaps between sections.
struct Stack {
    mtm: MainThreadMarker,
    root: Retained<PwView>,
    y: f64,
}

impl Stack {
    fn new(mtm: MainThreadMarker) -> Self {
        let root = PwView::new(mtm);
        root.on_layer(|v, l| ui::style_layer(l, Some(&colors::panel(ui::is_dark(v))), None, 0.0));
        Self { mtm, root, y: PAD }
    }

    fn add(&mut self, view: &NSView, height: f64) {
        view.setFrame(ui::rect(PAD, self.y, CARD_WIDTH, height));
        self.root.addSubview(view);
        self.y += height;
    }

    fn gap(&mut self, height: f64) {
        self.y += height;
    }

    fn heading(&mut self, text: &str) {
        let label = ui::label(self.mtm, text, 12.0);
        label.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, semibold())));
        label.setTextColor(Some(&NSColor::secondaryLabelColor()));
        label.setFrame(ui::rect(PAD + 4.0, self.y, CARD_WIDTH - 8.0, 16.0));
        self.root.addSubview(&label);
        self.y += 22.0;
    }

    /// Rows in a rounded group, hairlines between them.
    fn card(&mut self, rows: Vec<(Retained<PwView>, f64)>) {
        let card = PwView::new(self.mtm);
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
        let mut y = 0.0;
        for (i, (row, height)) in rows.iter().enumerate() {
            if i > 0 {
                let line = PwView::new(self.mtm);
                line.on_layer(|_, l| ui::style_layer(l, Some(&colors::border()), None, 0.0));
                line.setFrame(ui::rect(CARD_PAD, y - 0.25, CARD_WIDTH - CARD_PAD, 0.5));
                card.addSubview(&line);
            }
            row.setFrame(ui::rect(0.0, y, CARD_WIDTH, *height));
            card.addSubview(row);
            y += height;
        }
        self.add(&card, y);
    }

    fn finish(self) -> (Retained<PwView>, f64) {
        let height = self.y + PAD;
        self.root.setFrame(ui::rect(0.0, 0.0, WIDTH, height));
        (self.root, height)
    }
}

fn semibold() -> f64 {
    unsafe { objc2_app_kit::NSFontWeightSemibold }
}

fn medium() -> f64 {
    unsafe { objc2_app_kit::NSFontWeightMedium }
}

fn symbol_view(
    mtm: MainThreadMarker,
    name: &str,
    size: f64,
    tint: &NSColor,
) -> Retained<objc2_app_kit::NSImageView> {
    let config = objc2_app_kit::NSImageSymbolConfiguration::configurationWithPointSize_weight(
        size,
        semibold(),
    );
    let image = ui::symbol(name, "").and_then(|i| i.imageWithSymbolConfiguration(&config));
    let view = ui::image_view(mtm, image.as_deref());
    view.setContentTintColor(Some(tint));
    view
}

/// The host and the connection state, beside a tinted badge.
fn header(
    mtm: MainThreadMarker,
    host: &str,
    secure: bool,
    state: &str,
    color: &NSColor,
) -> Retained<NSView> {
    let view = PwView::new(mtm);
    let badge = PwView::new(mtm);
    let tint = color.retain();
    badge.on_layer(move |_, l| ui::style_layer(l, Some(&colors::tint(&tint)), None, 8.0));
    badge.setFrame(ui::rect(0.0, 2.0, 32.0, 32.0));
    let symbol = if secure {
        "lock.fill"
    } else {
        "exclamationmark.triangle.fill"
    };
    let icon = symbol_view(mtm, symbol, 14.0, color);
    icon.setFrame(ui::rect(0.0, 0.0, 32.0, 32.0));
    badge.addSubview(&icon);
    let title = ui::label(mtm, host, 14.0);
    title.setFont(Some(&NSFont::systemFontOfSize_weight(14.0, semibold())));
    title.setFrame(ui::rect(44.0, 1.0, CARD_WIDTH - 44.0, 18.0));
    let subtitle = ui::label(mtm, state, 11.5);
    subtitle.setTextColor(Some(color));
    subtitle.setFrame(ui::rect(44.0, 20.0, CARD_WIDTH - 44.0, 15.0));
    view.addSubview(&badge);
    view.addSubview(&title);
    view.addSubview(&subtitle);
    Retained::into_super(view)
}

/// "Issued by   Example CA": the key on the left, the value on the right; a value too long for that goes on a line of
/// its own under the key.
fn value_row(mtm: MainThreadMarker, key: &str, value: &str) -> (Retained<PwView>, f64) {
    let row = PwView::new(mtm);
    let k = ui::label(mtm, key, 12.0);
    k.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let v = ui::label(mtm, value, 12.0);
    v.setToolTip(Some(&NSString::from_str(value)));
    row.addSubview(&k);
    row.addSubview(&v);
    let key_width = 92.0;
    let inner = CARD_WIDTH - 2.0 * CARD_PAD;
    if v.fittingSize().width <= inner - key_width {
        v.setAlignment(objc2_app_kit::NSTextAlignment::Right);
        k.setFrame(ui::rect(CARD_PAD, (ROW - 16.0) / 2.0, key_width, 16.0));
        v.setFrame(ui::rect(
            CARD_PAD + key_width,
            (ROW - 16.0) / 2.0,
            inner - key_width,
            16.0,
        ));
        (row, ROW)
    } else {
        k.setFrame(ui::rect(CARD_PAD, 8.0, inner, 15.0));
        v.setFrame(ui::rect(CARD_PAD, 25.0, inner, 16.0));
        (row, 48.0)
    }
}

/// A symbol, a text and, at the trailing edge, an optional view (with its size).
fn icon_row(
    mtm: MainThreadMarker,
    symbol: &str,
    text: &str,
    secondary: bool,
    trailing: Option<(Retained<NSView>, NSSize)>,
) -> (Retained<PwView>, f64) {
    let row = PwView::new(mtm);
    let icon = symbol_view(mtm, symbol, 12.0, &NSColor::secondaryLabelColor());
    icon.setFrame(ui::rect(CARD_PAD, (ROW - 18.0) / 2.0, 18.0, 18.0));
    row.addSubview(&icon);
    let trailing_width = trailing.as_ref().map_or(0.0, |(_, size)| size.width + 8.0);
    let label = ui::label(mtm, text, 12.5);
    if secondary {
        label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    }
    label.setFrame(ui::rect(
        CARD_PAD + 26.0,
        (ROW - 16.0) / 2.0,
        CARD_WIDTH - 2.0 * CARD_PAD - 26.0 - trailing_width,
        16.0,
    ));
    row.addSubview(&label);
    if let Some((view, size)) = trailing {
        view.setFrame(ui::rect(
            CARD_WIDTH - CARD_PAD - size.width,
            (ROW - size.height) / 2.0,
            size.width,
            size.height,
        ));
        row.addSubview(&view);
    }
    (row, ROW)
}

/// A short state word on a tinted capsule.
fn chip(mtm: MainThreadMarker, text: &str, color: &NSColor) -> (Retained<NSView>, NSSize) {
    let view = PwView::new(mtm);
    let label = ui::label(mtm, text, 11.0);
    label.setFont(Some(&NSFont::systemFontOfSize_weight(11.0, medium())));
    label.setTextColor(Some(color));
    let fit = label.fittingSize();
    let size = NSSize::new(fit.width.ceil() + 16.0, 18.0);
    label.setFrame(ui::rect(
        8.0,
        (size.height - fit.height) / 2.0,
        fit.width.ceil(),
        fit.height,
    ));
    view.addSubview(&label);
    let tint = color.retain();
    view.on_layer(move |_, l| ui::style_layer(l, Some(&colors::tint(&tint)), None, 9.0));
    (Retained::into_super(view), size)
}

/// Whether a data record's name (a site: `example.com`, or a host as it is for an address or `localhost`) covers
/// `host` (which may carry a port).
fn record_covers(record: &str, host: &str) -> bool {
    let host = host.rsplit_once(':').map_or(host, |(h, port)| {
        if port.chars().all(|c| c.is_ascii_digit()) {
            h
        } else {
            host
        }
    });
    let (record, host) = (record.to_ascii_lowercase(), host.to_ascii_lowercase());
    host == record || host.ends_with(&format!(".{record}"))
}

/// Removes everything the page's data store keeps for the site of `host` (cookies, storage, caches), then loads the
/// page again: it starts as on a first visit, signed out.
fn clear_site_data(webview: &objc2_web_kit::WKWebView, host: &str) {
    use objc2_foundation::NSArray;
    use objc2_web_kit::{WKWebsiteDataRecord, WKWebsiteDataStore};
    let store = unsafe { webview.configuration().websiteDataStore() };
    let types =
        unsafe { WKWebsiteDataStore::allWebsiteDataTypes(objc2::MainThreadOnly::mtm(webview)) };
    let (store2, types2) = (store.clone(), types.clone());
    let webview = webview.retain();
    let host = host.to_string();
    let found = block2::RcBlock::new(
        move |records: std::ptr::NonNull<NSArray<WKWebsiteDataRecord>>| {
            let records = unsafe { records.as_ref() };
            let ours: Vec<Retained<WKWebsiteDataRecord>> = records
                .iter()
                .filter(|r| record_covers(&unsafe { r.displayName() }.to_string(), &host))
                .collect();
            let webview = webview.clone();
            let done = block2::RcBlock::new(move || {
                unsafe { webview.reload() };
            });
            unsafe {
                store2.removeDataOfTypes_forDataRecords_completionHandler(
                    &types2,
                    &NSArray::from_retained_slice(&ours),
                    &done,
                )
            };
        },
    );
    unsafe { store.fetchDataRecordsOfTypes_completionHandler(&types, &found) };
}

/// A wrapped warning with its symbol.
fn hint_row(mtm: MainThreadMarker, text: &str, color: &NSColor) -> (Retained<PwView>, f64) {
    let row = PwView::new(mtm);
    let icon = symbol_view(mtm, "exclamationmark.triangle.fill", 12.0, color);
    icon.setFrame(ui::rect(CARD_PAD, 9.0, 18.0, 18.0));
    let width = CARD_WIDTH - 2.0 * CARD_PAD - 26.0;
    let label = NSTextField::wrappingLabelWithString(&NSString::from_str(text), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let height = ui::wrapped_height(&label, width);
    label.setFrame(ui::rect(CARD_PAD + 26.0, 9.0, width, height));
    row.addSubview(&icon);
    row.addSubview(&label);
    (row, height + 18.0)
}

/// D-49: what agents may do on the site, as a menu (Allowed, Ask me first, Read only, Blocked), with a line on what
/// it means. A session's daemon may fix it: then it is shown, not changed.
fn agents_row(
    mtm: MainThreadMarker,
    host: &str,
    targets: &mut Vec<Retained<Target>>,
) -> (Retained<PwView>, f64) {
    use pw_core::site_policies::Policy;
    let row = PwView::new(mtm);
    let url = format!("https://{host}/");
    let (policy, fixed) = crate::site_policy::for_url(&url)
        .map_or((Policy::Allow, false), |(_, e, fixed)| (e.policy, fixed));
    // The site's own "Always for this site" (a parent site's doesn't reach it).
    let sends = crate::site_policy::sends_go(&url);
    let title = |p: Policy| match p {
        Policy::Allow => pw_i18n::SITE_PANEL_AGENTS_ALLOW(),
        Policy::Ask => pw_i18n::SITE_PANEL_AGENTS_ASK(),
        Policy::ReadOnly => pw_i18n::SITE_PANEL_AGENTS_READ_ONLY(),
        Policy::Block => pw_i18n::SITE_PANEL_AGENTS_BLOCK(),
    };
    let popup = objc2_app_kit::NSPopUpButton::new(mtm);
    popup.setControlSize(objc2_app_kit::NSControlSize::Small);
    popup.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    for p in Policy::ALL {
        popup.addItemWithTitle(&NSString::from_str(title(p)));
    }
    let at = Policy::ALL.iter().position(|p| *p == policy).unwrap_or(0);
    popup.selectItemAtIndex(at as isize);
    popup.setEnabled(!fixed);
    popup.setAccessibilityLabel(Some(&NSString::from_str(pw_i18n::SITE_PANEL_AGENTS())));
    let picked = popup.clone();
    let site = host.to_string();
    let target = Target::new(mtm, move || {
        let Some(chosen) = usize::try_from(picked.indexOfSelectedItem())
            .ok()
            .and_then(|i| Policy::ALL.get(i).copied())
        else {
            return;
        };
        // `Allowed` drops the site's own answer, unless a broader site's would then apply: kept as an answer.
        let _ = crate::site_policy::set(&site, None);
        if crate::site_policy::policy_for(&format!("https://{site}/")) != chosen {
            let _ = crate::site_policy::set(&site, Some(chosen));
        }
    });
    unsafe {
        popup.setTarget(Some(&target));
        popup.setAction(Some(Target::selector()));
    }
    targets.push(target);
    let width = CARD_WIDTH - 2.0 * CARD_PAD;
    // The menu's bezel, not its frame (a control's frame reaches past what it draws), starts on the card's text
    // column, where the line under it and the other cards' texts start, 10 points below the card's top.
    let size = popup.fittingSize();
    let inset = popup.alignmentRectInsets();
    let bezel_height = size.height.ceil() - inset.top - inset.bottom;
    popup.setFrame(ui::rect(
        CARD_PAD + ui::LABEL_TEXT_INSET - inset.left,
        10.0 - inset.top,
        size.width.ceil().max(130.0),
        size.height.ceil(),
    ));
    let below = 10.0 + bezel_height + 6.0;
    let hint = if fixed {
        pw_i18n::SITE_PANEL_AGENTS_FIXED()
    } else {
        pw_i18n::SITE_PANEL_AGENTS_HINT()
    };
    let label = NSTextField::wrappingLabelWithString(&NSString::from_str(hint), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize(11.5)));
    label.setTextColor(Some(&NSColor::secondaryLabelColor()));
    let height = ui::wrapped_height(&label, width);
    label.setFrame(ui::rect(CARD_PAD, below, width, height));
    row.addSubview(&popup);
    row.addSubview(&label);
    let mut bottom = below + height + 10.0;
    // D-50's "Always for this site", said in the bar: shown here, and taken back.
    if sends && !fixed {
        let again = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(pw_i18n::SITE_PANEL_AGENTS_SENDS_OFF()),
                None,
                None,
                mtm,
            )
        };
        again.setControlSize(objc2_app_kit::NSControlSize::Small);
        let again_width = again.fittingSize().width.ceil().max(70.0);
        let note = NSTextField::wrappingLabelWithString(
            &NSString::from_str(pw_i18n::SITE_PANEL_AGENTS_SENDS()),
            mtm,
        );
        note.setFont(Some(&NSFont::systemFontOfSize(11.5)));
        note.setTextColor(Some(&NSColor::labelColor()));
        let note_width = width - again_width - 8.0;
        let note_height = ui::wrapped_height(&note, note_width).max(20.0);
        note.setFrame(ui::rect(CARD_PAD, bottom, note_width, note_height));
        again.setFrame(ui::rect(
            CARD_PAD + note_width + 8.0,
            bottom - 1.0,
            again_width,
            22.0,
        ));
        let (site, shown_note, shown_button) = (host.to_string(), note.clone(), again.clone());
        let target = Target::new(mtm, move || {
            let _ = crate::site_policy::set_sends(&site, false);
            shown_note.setHidden(true);
            shown_button.setHidden(true);
        });
        unsafe {
            again.setTarget(Some(&target));
            again.setAction(Some(Target::selector()));
        }
        again.setAccessibilityIdentifier(Some(&NSString::from_str("site_panel_sends_off")));
        targets.push(target);
        row.addSubview(&note);
        row.addSubview(&again);
        bottom += note_height + 10.0;
    }
    (row, bottom)
}

/// A borderless button whose title takes `color`.
fn link_button(
    mtm: MainThreadMarker,
    title: &str,
    target: &Target,
    color: &NSColor,
) -> Retained<NSButton> {
    let b = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(title),
            Some(target),
            Some(Target::selector()),
            mtm,
        )
    };
    b.setBordered(false);
    b.setFont(Some(&NSFont::systemFontOfSize_weight(12.5, medium())));
    b.setContentTintColor(Some(color));
    b
}

fn button_row(
    mtm: MainThreadMarker,
    title: &str,
    target: &Target,
    color: &NSColor,
) -> (Retained<PwView>, f64) {
    let row = PwView::new(mtm);
    let b = link_button(mtm, title, target, color);
    let width = b.fittingSize().width.ceil();
    b.setFrame(ui::rect(CARD_PAD, (ROW - 20.0) / 2.0, width, 20.0));
    row.addSubview(&b);
    (row, ROW)
}

/// A workflow: name and agent, how it fared, and its two buttons.
fn workflow_row(
    mtm: MainThreadMarker,
    title: &str,
    stats: &str,
    a: (&str, &Target),
    b: (&str, &Target),
) -> (Retained<PwView>, f64) {
    const HEIGHT: f64 = 48.0;
    let row = PwView::new(mtm);
    let mut x = CARD_WIDTH - CARD_PAD;
    for (text, target, color) in [
        (b.0, b.1, NSColor::systemRedColor()),
        (a.0, a.1, crate::theme::accent()),
    ] {
        let button = link_button(mtm, text, target, &color);
        let width = button.fittingSize().width.ceil();
        x -= width;
        button.setFrame(ui::rect(x, (HEIGHT - 20.0) / 2.0, width, 20.0));
        row.addSubview(&button);
        x -= 10.0;
    }
    let width = x - CARD_PAD - 4.0;
    let t = ui::label(mtm, title, 12.5);
    t.setFont(Some(&NSFont::systemFontOfSize_weight(12.5, medium())));
    t.setFrame(ui::rect(CARD_PAD, 8.0, width, 16.0));
    let s = ui::label(mtm, stats, 11.0);
    s.setTextColor(Some(&NSColor::secondaryLabelColor()));
    s.setFrame(ui::rect(CARD_PAD, 26.0, width, 14.0));
    row.addSubview(&t);
    row.addSubview(&s);
    (row, HEIGHT)
}

pub fn close() {
    if let Some((popover, _)) = OPEN.with(|o| o.borrow_mut().take()) {
        unsafe { popover.performClose(None) };
    }
}

/// The open panel's views, depth first.
fn views() -> Vec<Retained<NSView>> {
    fn walk(v: &NSView, out: &mut Vec<Retained<NSView>>) {
        for sub in v.subviews().iter() {
            out.push(sub.clone());
            // A button's own parts (its title cell's views) aren't the panel's texts.
            if sub.downcast_ref::<NSButton>().is_none() {
                walk(&sub, out);
            }
        }
    }
    OPEN.with(|o| {
        let o = o.borrow();
        let mut out = vec![];
        if let Some(view) = o
            .as_ref()
            .and_then(|(p, _)| p.contentViewController())
            .map(|c| c.view())
        {
            walk(&view, &mut out);
        }
        out
    })
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
/// The open panel's texts, top to bottom (`None` when it isn't open).
pub fn texts() -> Option<Vec<String>> {
    OPEN.with(|o| o.borrow().is_some()).then(|| {
        views()
            .iter()
            .filter_map(|v| {
                if let Some(b) = v.downcast_ref::<NSButton>() {
                    Some(b.title().to_string())
                } else {
                    v.downcast_ref::<objc2_app_kit::NSTextField>()
                        .map(|f| f.stringValue().to_string())
                }
            })
            .collect()
    })
}

#[cfg(feature = "test-hooks")]
/// Test hooks: the open panel's texts that don't show whole: a label whose text needs more height at its width than
/// its frame has (measured as it draws), one whose single line is wider than its frame, or one reaching past the view
/// it sits in.
pub fn cut_texts() -> Option<Vec<serde_json::Value>> {
    use objc2_foundation::{NSPoint, NSRect};
    OPEN.with(|o| o.borrow().is_some()).then(|| {
        views()
            .iter()
            .filter_map(|v| {
                let f = v.downcast_ref::<NSTextField>()?;
                if f.isHidden() || f.stringValue().length() == 0 {
                    return None;
                }
                let cell = f.cell()?;
                let frame = f.frame();
                let w = frame.size.width;
                let need = cell
                    .cellSizeForBounds(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, 1e6)));
                let one_line = cell.cellSize();
                let wraps = cell.wraps();
                let taller = need.height > frame.size.height + 0.5;
                let wider = !wraps && one_line.width > w + 0.5;
                let past = unsafe { f.superview() }.is_some_and(|s| {
                    let b = s.bounds();
                    frame.origin.x < b.origin.x - 0.5
                        || frame.origin.y < b.origin.y - 0.5
                        || frame.origin.x + w > b.origin.x + b.size.width + 0.5
                        || frame.origin.y + frame.size.height > b.origin.y + b.size.height + 0.5
                });
                (taller || wider || past).then(|| {
                    serde_json::json!({
                        "text": f.stringValue().to_string(),
                        "frame": [frame.origin.x, frame.origin.y, w, frame.size.height],
                        "needs": [if wraps { w } else { one_line.width }, need.height],
                        "past_its_view": past,
                    })
                })
            })
            .collect()
    })
}

#[cfg(feature = "test-hooks")]
/// Test hooks: a picture of the open panel, from its own views (PNG).
pub fn picture() -> Option<Vec<u8>> {
    let view = OPEN.with(|o| {
        o.borrow()
            .as_ref()
            .and_then(|(p, _)| p.contentViewController())
            .map(|c| c.view())
    })?;
    let bounds = view.bounds();
    let rep = view.bitmapImageRepForCachingDisplayInRect(bounds)?;
    view.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
    crate::window::encode_png(&rep)
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
/// Presses the open panel's first button titled `title`.
pub fn press(title: &str) -> bool {
    let button = views().into_iter().find_map(|v| {
        v.downcast_ref::<NSButton>()
            .filter(|b| b.title().to_string() == title)
            .map(|b| b.retain())
    });
    match button {
        Some(b) => {
            unsafe { b.performClick(None) };
            true
        }
        None => false,
    }
}

/// A step as the panel shows it: an address loses its query (a learned request's can run to thousands of
/// characters) and any other unbroken run is cut in the middle. The whole step stays in the row's tooltip.
fn tidy_step(step: &str) -> String {
    const LONGEST: usize = 56;
    step.split(' ')
        .map(|word| {
            let word = match word.split_once('?') {
                Some((address, _)) if word.starts_with("http") => format!("{address}?…"),
                _ => word.to_string(),
            };
            let chars: Vec<char> = word.chars().collect();
            if chars.len() <= LONGEST {
                return word;
            }
            let (head, tail) = (&chars[..LONGEST - 17], &chars[chars.len() - 16..]);
            format!(
                "{}…{}",
                head.iter().collect::<String>(),
                tail.iter().collect::<String>()
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A workflow's steps in the panel's place: numbered rows that scroll past a fixed height, and a button to close.
/// A click anywhere else closes it too, as it does the panel.
fn show_steps(anchor: &NSView, name: &str, steps: &[String]) {
    const TALLEST: f64 = 320.0;
    const NUMBER: f64 = 22.0;
    let mtm = MainThreadMarker::from(anchor);
    close();
    let mut stack = Stack::new(mtm);
    let title = ui::label(mtm, name, 13.0);
    title.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, semibold())));
    stack.add(&title, 18.0);
    stack.gap(10.0);

    let list = PwView::new(mtm);
    let width = CARD_WIDTH - 2.0 * CARD_PAD - NUMBER;
    let mut y = 6.0;
    for (i, step) in steps.iter().enumerate() {
        // `describe` numbers its lines; here the number has its own column.
        let text = step.split_once(". ").map_or(step.as_str(), |(_, t)| t);
        let number = ui::label(mtm, &format!("{}", i + 1), 12.0);
        number.setTextColor(Some(&NSColor::secondaryLabelColor()));
        number.setFrame(ui::rect(CARD_PAD, y, NUMBER, 16.0));
        let label =
            NSTextField::wrappingLabelWithString(&NSString::from_str(&tidy_step(text)), mtm);
        label.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        label.setSelectable(false);
        label.setToolTip(Some(&NSString::from_str(text)));
        let height = ui::wrapped_height(&label, width).max(16.0);
        label.setFrame(ui::rect(CARD_PAD + NUMBER, y, width, height));
        list.addSubview(&number);
        list.addSubview(&label);
        y += height + 8.0;
    }
    let total = y - 2.0;
    let shown = total.min(TALLEST);
    list.setFrame(ui::rect(0.0, 0.0, CARD_WIDTH, total));
    let scroll = objc2_app_kit::NSScrollView::new(mtm);
    scroll.setFrame(ui::rect(0.0, 0.0, CARD_WIDTH, shown));
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setDrawsBackground(false);
    scroll.setDocumentView(Some(&list));
    let row = PwView::new(mtm);
    row.addSubview(&scroll);
    stack.card(vec![(row, shown)]);

    stack.gap(8.0);
    let done = Target::new(mtm, close);
    let button = link_button(
        mtm,
        pw_i18n::SITE_PANEL_WORKFLOW_DONE(),
        &done,
        &crate::theme::accent(),
    );
    let button_width = button.fittingSize().width.ceil();
    let holder = PwView::new(mtm);
    button.setFrame(ui::rect(
        CARD_WIDTH - button_width - 4.0,
        0.0,
        button_width,
        20.0,
    ));
    holder.addSubview(&button);
    stack.add(&holder, 20.0);

    let (content, height) = stack.finish();
    let controller = NSViewController::new(mtm);
    controller.setView(&content);
    let popover = POPOVER.with(|p| p.prepare(mtm));
    popover.setContentViewController(Some(&controller));
    popover.setContentSize(NSSize::new(WIDTH, height));
    popover.setBehavior(NSPopoverBehavior::Transient);
    popover.showRelativeToRect_ofView_preferredEdge(anchor.bounds(), anchor, NSRectEdge::MaxY);
    OPEN.with(|o| *o.borrow_mut() = Some((popover, vec![done])));
}

/// macOS's certificate viewer for the page's trust, as a sheet on its window.
fn show_certificate(window: &NSWindow, trust: &Trust) {
    let Some(class) = AnyClass::get(c"SFCertificatePanel") else {
        return;
    };
    unsafe {
        let panel: *mut AnyObject = msg_send![class, sharedCertificatePanel];
        if panel.is_null() {
            return;
        }
        // -beginSheetForWindow:modalDelegate:didEndSelector:contextInfo:trust:showGroup:
        type Begin = unsafe extern "C" fn(
            *const c_void,
            Sel,
            *const c_void,
            *const c_void,
            *const c_void,
            *mut c_void,
            *const c_void,
            bool,
        );
        let f: Begin = std::mem::transmute(objc2::ffi::objc_msgSend as *const ());
        f(
            panel as *const c_void,
            sel!(beginSheetForWindow:modalDelegate:didEndSelector:contextInfo:trust:showGroup:),
            window as *const _ as *const c_void,
            std::ptr::null(),
            std::ptr::null(),
            std::ptr::null_mut(),
            trust.0,
            true,
        );
    }
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
/// The address of the popover the site panel shows in, once it has shown.
pub fn popover_id() -> Option<usize> {
    POPOVER.with(|p| p.id())
}
