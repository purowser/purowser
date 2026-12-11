//! The downloads panel, from the toolbar's downloads button: this session's downloads from the user's tabs,
//! newest first. A running one shows its progress, speed and time left, and Cancel; a finished one, Show in Finder (a
//! click on its row opens the file; dragged, the file goes where it is dropped). Its own surface and cards (docs/design.md, "Panels"), in a reused popover.
//!
//! While it shows and something downloads, one timer refreshes the rows four times a second. The timer stops when the
//! panel closes or nothing runs; nothing updates while the panel is closed.
//!
//! A downloaded image shows a thumbnail instead of its kind's symbol: made only while the panel shows, on a background
//! thread, by ImageIO at 72 px (the image is decoded at that size, never whole), about 20 KB each, kept for the
//! session.

use std::cell::RefCell;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSColor, NSFont, NSImageView, NSTextField, NSView, NSViewController, NSWorkspace,
};
use objc2_foundation::{NSRectEdge, NSSize, NSString, NSTimer, NSURL};

use crate::downloads::{self, Row, State};
use crate::ui::{self, Mouse, PwView, Target, colors};

const WIDTH: f64 = 360.0;
const PAD: f64 = 2.0 * ui::metrics::CONTENT_INSET;
const CARD_PAD: f64 = 12.0;
const ROW: f64 = 58.0;
const CARD_WIDTH: f64 = WIDTH - 2.0 * PAD;
/// Rows shown at most (the newest).
const MAX_ROWS: usize = 8;
/// The refresh while something runs.
const TICK: f64 = 0.25;

struct RowViews {
    id: u64,
    icon: Retained<NSImageView>,
    status: Retained<NSTextField>,
    track: Retained<PwView>,
    fill: Retained<PwView>,
}

struct Open {
    popover: Retained<objc2_app_kit::NSPopover>,
    rows: Vec<RowViews>,
    /// The ids and states the content was built for: a change rebuilds it.
    built: Vec<(u64, State)>,
    _targets: Vec<Retained<Target>>,
    timer: Option<Retained<NSTimer>>,
}

thread_local! {
    /// The one popover the panel shows in (see `ui::ReusedPopover`).
    static POPOVER: ui::ReusedPopover = const { ui::ReusedPopover::new() };
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

fn is_open() -> bool {
    OPEN.with(|o| o.borrow().as_ref().is_some_and(|o| o.popover.isShown()))
}

/// The toolbar button: opens the panel, or closes it.
pub fn toggle(mtm: MainThreadMarker, anchor: &NSView) {
    if is_open() {
        close();
    } else {
        show(mtm, anchor);
        downloads::mark_seen();
    }
}

pub fn close() {
    if let Some(open) = OPEN.with(|o| o.borrow_mut().take()) {
        if let Some(t) = open.timer {
            t.invalidate();
        }
        unsafe { open.popover.performClose(None) };
    }
}

fn show(mtm: MainThreadMarker, anchor: &NSView) {
    let popover = POPOVER.with(|p| p.prepare(mtm));
    let rows = downloads::rows();
    let (content, height, views, targets) = build(mtm, &rows);
    let controller = NSViewController::new(mtm);
    controller.setView(&content);
    popover.setContentViewController(Some(&controller));
    popover.setContentSize(NSSize::new(WIDTH, height));
    popover.setBehavior(objc2_app_kit::NSPopoverBehavior::Transient);
    popover.showRelativeToRect_ofView_preferredEdge(anchor.bounds(), anchor, NSRectEdge::MaxY);
    OPEN.with(|o| {
        *o.borrow_mut() = Some(Open {
            popover,
            rows: views,
            built: rows.iter().map(|r| (r.id, r.state.clone())).collect(),
            _targets: targets,
            timer: None,
        })
    });
    arm(mtm);
}

/// The list changed (a download began, ended, was cancelled): rebuild if the panel shows.
pub fn changed() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if !is_open() {
        OPEN.with(|o| {
            if let Some(open) = o.borrow_mut().take()
                && let Some(t) = open.timer
            {
                t.invalidate();
            }
        });
        return;
    }
    let rows = downloads::rows();
    let built: Vec<(u64, State)> = rows.iter().map(|r| (r.id, r.state.clone())).collect();
    let same = OPEN.with(|o| o.borrow().as_ref().is_some_and(|o| o.built == built));
    if same {
        refresh(&rows);
    } else {
        let (content, height, views, targets) = build(mtm, &rows);
        OPEN.with(|o| {
            if let Some(open) = o.borrow_mut().as_mut() {
                let controller = NSViewController::new(mtm);
                controller.setView(&content);
                open.popover.setContentViewController(Some(&controller));
                open.popover.setContentSize(NSSize::new(WIDTH, height));
                open.rows = views;
                open.built = built;
                open._targets = targets;
            }
        });
    }
    arm(mtm);
}

/// One timer while the panel shows and something runs; none otherwise.
fn arm(_mtm: MainThreadMarker) {
    let running = downloads::active() > 0;
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(open) = o.as_mut() else { return };
        match (&open.timer, running) {
            (None, true) => {
                let block = RcBlock::new(|_t: std::ptr::NonNull<NSTimer>| tick());
                open.timer = Some(unsafe {
                    NSTimer::scheduledTimerWithTimeInterval_repeats_block(TICK, true, &block)
                });
            }
            (Some(t), false) => {
                t.invalidate();
                open.timer = None;
            }
            _ => {}
        }
    });
}

fn tick() {
    if !is_open() || downloads::active() == 0 {
        changed();
        return;
    }
    refresh(&downloads::rows());
}

/// Status lines and progress bars in place.
fn refresh(rows: &[Row]) {
    OPEN.with(|o| {
        if let Some(open) = o.borrow().as_ref() {
            update_rows(&open.rows, rows);
        }
    });
}

fn update_rows(views: &[RowViews], rows: &[Row]) {
    for v in views {
        if let Some(r) = rows.iter().find(|r| r.id == v.id) {
            v.status.setStringValue(&NSString::from_str(&status(r)));
            let track = v.track.frame();
            let fraction = if r.total > 0 {
                (r.received as f64 / r.total as f64).clamp(0.0, 1.0)
            } else {
                0.0
            };
            v.fill.setFrame(ui::rect(
                0.0,
                0.0,
                track.size.width * fraction,
                track.size.height,
            ));
        }
    }
}

fn size(bytes: i64) -> String {
    objc2_foundation::NSByteCountFormatter::stringFromByteCount_countStyle(
        bytes.max(0),
        objc2_foundation::NSByteCountFormatterCountStyle::File,
    )
    .to_string()
}

fn duration(seconds: f64) -> String {
    let f = objc2_foundation::NSDateComponentsFormatter::new();
    f.setUnitsStyle(objc2_foundation::NSDateComponentsFormatterUnitsStyle::Abbreviated);
    f.setMaximumUnitCount(1);
    f.stringFromTimeInterval(seconds.max(1.0))
        .map(|s| s.to_string())
        .unwrap_or_default()
}

/// "12 MB of 98 MB · 4.1 MB/s · 20s left", "98 MB", "Cancelled", "Failed: …".
fn status(r: &Row) -> String {
    match &r.state {
        State::Running => {
            let mut parts = vec![if r.total > 0 {
                pw_i18n::fill(
                    pw_i18n::DOWNLOADS_PANEL_PROGRESS(),
                    &[("received", &size(r.received)), ("total", &size(r.total))],
                )
            } else {
                size(r.received)
            }];
            if r.speed > 0.0 {
                parts.push(pw_i18n::fill(
                    pw_i18n::DOWNLOADS_PANEL_SPEED(),
                    &[("speed", &size(r.speed as i64))],
                ));
                if r.total > r.received {
                    let left = (r.total - r.received) as f64 / r.speed;
                    parts.push(pw_i18n::fill(
                        pw_i18n::DOWNLOADS_PANEL_LEFT(),
                        &[("time", &duration(left))],
                    ));
                }
            }
            parts.join(" · ")
        }
        State::Done => size(if r.total > 0 { r.total } else { r.received }),
        State::Failed(why) => pw_i18n::fill(pw_i18n::DOWNLOADS_PANEL_FAILED(), &[("reason", why)]),
        State::Cancelled => pw_i18n::DOWNLOADS_PANEL_CANCELLED().to_string(),
    }
}

/// A symbol for the file's kind. macOS's own file icons would cost about 9 MB more once the panel had shown them.
fn kind_symbol(path: &std::path::Path) -> &'static str {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "zip" | "gz" | "tgz" | "tar" | "7z" | "rar" | "xz" | "bz2" => "doc.zipper",
        "dmg" | "pkg" | "app" | "iso" => "shippingbox",
        "pdf" => "doc.richtext",
        "png" | "jpg" | "jpeg" | "gif" | "heic" | "webp" | "svg" | "tiff" | "bmp" => "photo",
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" => "film",
        "mp3" | "wav" | "m4a" | "flac" | "aac" | "ogg" => "music.note",
        "txt" | "md" | "csv" | "json" | "log" | "xml" | "html" | "rtf" => "doc.text",
        _ => "doc.fill",
    }
}

/// Files ImageIO can make a thumbnail of.
fn is_image(path: &std::path::Path) -> bool {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "heic" | "heif" | "webp" | "tiff" | "tif" | "bmp"
    )
}

thread_local! {
    /// Thumbnails made this session, by download; `None` while one is being made or when it couldn't be.
    static THUMBS: RefCell<std::collections::HashMap<u64, Option<Retained<objc2_app_kit::NSImage>>>> =
        RefCell::new(std::collections::HashMap::new());
}

/// The longest side of a thumbnail, in pixels (shown at 32 pt on a 2× screen, with room).
const THUMB_PIXELS: i32 = 72;

/// A download's thumbnail if it was made; otherwise starts making it (once) and gives `None`.
fn thumbnail(id: u64, path: &std::path::Path) -> Option<Retained<objc2_app_kit::NSImage>> {
    if let Some(known) = THUMBS.with(|t| t.borrow().get(&id).cloned()) {
        return known;
    }
    THUMBS.with(|t| t.borrow_mut().insert(id, None));
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let image = crate::thumbnail::make(&path, THUMB_PIXELS);
        dispatch2::DispatchQueue::main().exec_async(move || {
            let Some(image) = image.and_then(|i| i.into_image()) else {
                return;
            };
            THUMBS.with(|t| t.borrow_mut().insert(id, Some(image.clone())));
            // The panel shows its row: the thumbnail takes the symbol's place.
            OPEN.with(|o| {
                if let Some(open) = o.borrow().as_ref()
                    && let Some(row) = open.rows.iter().find(|r| r.id == id)
                {
                    show_thumbnail(&row.icon, &image);
                }
            });
        });
    });
    None
}

fn show_thumbnail(icon: &NSImageView, image: &objc2_app_kit::NSImage) {
    icon.setImage(Some(image));
    icon.setContentTintColor(None);
    icon.setImageScaling(objc2_app_kit::NSImageScaling::ScaleProportionallyUpOrDown);
    ui::clip_corners(icon, 5.0);
}

fn file_url(path: &std::path::Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}

fn reveal(id: u64) {
    if let Some(path) = downloads::path_of(id) {
        let urls = objc2_foundation::NSArray::from_retained_slice(&[file_url(&path)]);
        NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&urls);
    }
}

/// A row's button: its symbol, its label, what it does.
type RowAction = (&'static str, &'static str, Box<dyn Fn()>);

type Built = (Retained<PwView>, f64, Vec<RowViews>, Vec<Retained<Target>>);

fn build(mtm: MainThreadMarker, rows: &[Row]) -> Built {
    let root = PwView::new(mtm);
    root.on_layer(|v, l| ui::style_layer(l, Some(&colors::panel(ui::is_dark(v))), None, 0.0));
    let mut targets = vec![];
    let mut views = vec![];

    // Header: the title, and the downloads folder.
    let title = ui::label(mtm, pw_i18n::DOWNLOADS_PANEL_TITLE(), 14.0);
    title.setFont(Some(&NSFont::systemFontOfSize_weight(14.0, unsafe {
        objc2_app_kit::NSFontWeightSemibold
    })));
    title.setFrame(ui::rect(PAD, PAD, CARD_WIDTH - 120.0, 18.0));
    root.addSubview(&title);
    let folder = Target::new(mtm, || {
        NSWorkspace::sharedWorkspace().openURL(&file_url(&crate::requests::downloads_dir()));
    });
    let open_folder = link_button(mtm, pw_i18n::DOWNLOADS_PANEL_FOLDER(), &folder);
    let w = open_folder.fittingSize().width.ceil();
    open_folder.setFrame(ui::rect(WIDTH - PAD - w, PAD - 1.0, w, 20.0));
    root.addSubview(&open_folder);
    targets.push(folder);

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
    let shown: Vec<&Row> = rows.iter().take(MAX_ROWS).collect();
    let card_h = if shown.is_empty() {
        44.0
    } else {
        shown.len() as f64 * ROW
    };
    let card_y = PAD + 18.0 + 12.0;
    card.setFrame(ui::rect(PAD, card_y, CARD_WIDTH, card_h));
    root.addSubview(&card);

    if shown.is_empty() {
        let icon = ui::image_view(mtm, ui::symbol("arrow.down.circle", "").as_deref());
        icon.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
        icon.setFrame(ui::rect(CARD_PAD, 13.0, 18.0, 18.0));
        let empty = ui::label(mtm, pw_i18n::DOWNLOADS_PANEL_EMPTY(), 12.5);
        empty.setTextColor(Some(&NSColor::secondaryLabelColor()));
        empty.setFrame(ui::rect(
            CARD_PAD + 26.0,
            14.0,
            CARD_WIDTH - 2.0 * CARD_PAD - 26.0,
            16.0,
        ));
        card.addSubview(&icon);
        card.addSubview(&empty);
    }
    for (i, r) in shown.iter().enumerate() {
        let y = i as f64 * ROW;
        if i > 0 {
            let line = PwView::new(mtm);
            line.on_layer(|_, l| ui::style_layer(l, Some(&colors::border()), None, 0.0));
            line.setFrame(ui::rect(CARD_PAD, y - 0.25, CARD_WIDTH - CARD_PAD, 0.5));
            card.addSubview(&line);
        }
        let row = PwView::new(mtm);
        row.setFrame(ui::rect(0.0, y, CARD_WIDTH, ROW));
        card.addSubview(&row);

        let icon: Retained<NSImageView> =
            ui::image_view(mtm, ui::symbol(kind_symbol(&r.path), "").as_deref());
        icon.setContentTintColor(Some(&NSColor::tertiaryLabelColor()));
        icon.setFrame(ui::rect(CARD_PAD - 2.0, (ROW - 32.0) / 2.0, 32.0, 32.0));
        if r.state == State::Done && is_image(&r.path) {
            match thumbnail(r.id, &r.path) {
                Some(thumb) => show_thumbnail(&icon, &thumb),
                None => ui::clip_corners(&icon, 5.0),
            }
        }
        row.addSubview(&icon);
        let text_x = CARD_PAD + 38.0;
        let text_w = CARD_WIDTH - text_x - CARD_PAD - 30.0;
        let name = ui::label(mtm, &r.name(), 13.0);
        name.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
            objc2_app_kit::NSFontWeightMedium
        })));
        name.setFrame(ui::rect(text_x, 9.0, text_w, 17.0));
        let status_label = ui::label(mtm, &status(r), 11.5);
        status_label.setTextColor(Some(&NSColor::secondaryLabelColor()));
        status_label.setFrame(ui::rect(text_x, 27.0, text_w, 15.0));
        row.addSubview(&name);
        row.addSubview(&status_label);

        // A thin bar under a running download's status.
        let track = PwView::new(mtm);
        track.on_layer(|_, l| ui::style_layer(l, Some(&colors::fill_field()), None, 1.5));
        track.setFrame(ui::rect(text_x, 46.0, text_w, 3.0));
        let fill = PwView::new(mtm);
        fill.on_layer(|_, l| ui::style_layer(l, Some(&crate::theme::accent()), None, 1.5));
        track.addSubview(&fill);
        track.setHidden(r.state != State::Running);
        row.addSubview(&track);

        let id = r.id;
        let action: Option<RowAction> = match r.state {
            State::Running => Some((
                "xmark.circle.fill",
                pw_i18n::DOWNLOADS_PANEL_CANCEL(),
                Box::new(move || downloads::cancel(id)),
            )),
            State::Done => Some((
                "magnifyingglass",
                pw_i18n::DOWNLOADS_PANEL_REVEAL(),
                Box::new(move || reveal(id)),
            )),
            // Failed with what it needs to go on: Resume.
            State::Failed(_) if r.resumable => Some((
                "arrow.clockwise.circle.fill",
                pw_i18n::DOWNLOADS_PANEL_RESUME(),
                Box::new(move || {
                    downloads::resume(id);
                }),
            )),
            _ => None,
        };
        if let Some((symbol, label, f)) = action {
            let (button, target) = ui::icon_button(mtm, symbol, label, f);
            button.setFrame(ui::rect(
                CARD_WIDTH - CARD_PAD - 24.0,
                (ROW - 24.0) / 2.0,
                24.0,
                24.0,
            ));
            row.addSubview(&button);
            targets.push(target);
        }
        // A finished one: a click opens the file; dragged, the file goes where it is dropped (a page that takes
        // files, the assistant's chat, Finder), as from Finder. Opened on the click's release, which a drag doesn't
        // get.
        if r.state == State::Done {
            row.on_mouse(move |_, m| {
                if let Mouse::Up = m
                    && let Some(path) = downloads::path_of(id)
                {
                    NSWorkspace::sharedWorkspace().openURL(&file_url(&path));
                }
            });
            row.on_drag_file(move || downloads::path_of(id).filter(|p| p.exists()));
        }
        views.push(RowViews {
            id,
            icon: icon.clone(),
            status: status_label,
            track,
            fill,
        });
    }
    let height = card_y + card_h + PAD;
    root.setFrame(ui::rect(0.0, 0.0, WIDTH, height));
    update_rows(&views, rows);
    (root, height, views, targets)
}

fn link_button(
    mtm: MainThreadMarker,
    title: &str,
    target: &Target,
) -> Retained<objc2_app_kit::NSButton> {
    let b = unsafe {
        objc2_app_kit::NSButton::buttonWithTitle_target_action(
            &NSString::from_str(title),
            Some(target),
            Some(Target::selector()),
            mtm,
        )
    };
    b.setBordered(false);
    b.setFont(Some(&NSFont::systemFontOfSize_weight(12.5, unsafe {
        objc2_app_kit::NSFontWeightMedium
    })));
    b.setContentTintColor(Some(&crate::theme::accent()));
    b
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
/// For test hooks: whether it shows, whether its timer runs, and each row's name, state and status.
pub fn hook_state() -> serde_json::Value {
    let (open, timer) = OPEN.with(|o| {
        let o = o.borrow();
        (
            o.as_ref().is_some_and(|o| o.popover.isShown()),
            o.as_ref().is_some_and(|o| o.timer.is_some()),
        )
    });
    let rows: Vec<serde_json::Value> = downloads::rows()
        .iter()
        .map(|r| {
            serde_json::json!({
                "name": r.name(),
                "state": match &r.state {
                    State::Running => "running",
                    State::Done => "done",
                    State::Failed(_) => "failed",
                    State::Cancelled => "cancelled",
                },
                "status": status(r),
                "path": r.path.to_string_lossy(),
                "resumable": r.resumable,
                // The thumbnail's size in points, once made.
                "thumbnail": THUMBS.with(|t| t.borrow().get(&r.id).cloned().flatten().map(|i| {
                    let s = i.size();
                    [s.width, s.height]
                })),
            })
        })
        .collect();
    serde_json::json!({ "open": open, "timer": timer, "rows": rows })
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
/// For test hooks: "cancel:<row>" or "resume:<row>" (the newest is row 0).
pub fn hook_action(action: &str) -> bool {
    let (verb, i) = match action.split_once(':') {
        Some((v, i)) => (v, i.parse::<usize>().ok()),
        None => return false,
    };
    let Some(r) = i.and_then(|i| downloads::rows().get(i).cloned()) else {
        return false;
    };
    match verb {
        "cancel" => {
            downloads::cancel(r.id);
            true
        }
        "resume" => downloads::resume(r.id),
        _ => false,
    }
}
