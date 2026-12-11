//! Settings → Agent Approvals… (D-42): what Purowser does when an agent asks for one of these: Ask Me, Allow or
//! Refuse. Each popup writes the profile's `agent-approvals.json` (as `pw approval` does). One a daemon fixed for this
//! session (`--approval`) shows its value and can't be changed here. Built when first opened and kept.

use std::cell::RefCell;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSBackingStoreType, NSPopUpButton, NSWindow, NSWindowStyleMask};
use objc2_foundation::NSString;
use pw_core::approvals::{Answer, Approval};

use crate::ui::{self, PwView, Target};

const WIDTH: f64 = 560.0;
const PAD: f64 = 24.0;
const ROW: f64 = 34.0;
const POPUP_W: f64 = 130.0;

struct Open {
    window: Retained<NSWindow>,
    popups: Vec<(Approval, Retained<NSPopUpButton>)>,
    _targets: Vec<Retained<Target>>,
}

thread_local! {
    static OPEN: RefCell<Option<Rc<Open>>> = const { RefCell::new(None) };
}

/// What the user reads for each.
fn title(a: Approval) -> &'static str {
    match a {
        Approval::TabCopy => pw_i18n::APPROVALS_TAB_COPY(),
        Approval::TabAccess => pw_i18n::APPROVALS_TAB_ACCESS(),
        Approval::Decrypt => pw_i18n::APPROVALS_DECRYPT(),
        Approval::NetworkContents => pw_i18n::APPROVALS_NETWORK_CONTENTS(),
        Approval::SignIn => pw_i18n::APPROVALS_SIGN_IN(),
        Approval::OwnSignIns => pw_i18n::APPROVALS_OWN_SIGN_INS(),
        Approval::SharedSignIns => pw_i18n::APPROVALS_SHARED_SIGN_INS(),
        Approval::ExportData => pw_i18n::APPROVALS_EXPORT_DATA(),
        Approval::ImportData => pw_i18n::APPROVALS_IMPORT_DATA(),
        Approval::CardAndCodeFields => pw_i18n::APPROVALS_CARD_AND_CODE_FIELDS(),
        Approval::Sends => pw_i18n::APPROVALS_SENDS(),
    }
}

fn answer_title(a: Answer) -> &'static str {
    match a {
        Answer::Ask => pw_i18n::APPROVALS_ASK(),
        Answer::Allow => pw_i18n::APPROVALS_ALLOW(),
        Answer::Refuse => pw_i18n::APPROVALS_REFUSE(),
    }
}

fn open_window() -> Option<Rc<Open>> {
    OPEN.with(|o| o.borrow().clone())
}

pub fn show(mtm: MainThreadMarker) {
    if crate::app::headless() {
        return;
    }
    let open = match open_window() {
        Some(o) => o,
        None => {
            let o = Rc::new(build(mtm));
            o.window.center();
            OPEN.with(|slot| *slot.borrow_mut() = Some(o.clone()));
            o
        }
    };
    refresh(&open);
    open.window.makeKeyAndOrderFront(None);
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
pub fn close() {
    if let Some(o) = open_window() {
        o.window.close();
    }
}

/// The popups follow the settings (`pw approval` may have changed the file).
fn refresh(open: &Open) {
    for (a, popup) in &open.popups {
        let answer = crate::approvals::answer(*a);
        let index = Answer::ALL.iter().position(|x| *x == answer).unwrap_or(0);
        popup.selectItemAtIndex(index as isize);
        popup.setEnabled(!crate::approvals::fixed(*a));
    }
}

fn build(mtm: MainThreadMarker) -> Open {
    let rows = Approval::ALL.len() as f64;
    let height = PAD + 40.0 + rows * ROW + 34.0 + PAD;
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            ui::rect(0.0, 0.0, WIDTH, height),
            NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    unsafe { window.setReleasedWhenClosed(false) };
    window.setTitle(&NSString::from_str(pw_i18n::APPROVALS_TITLE()));
    let root = PwView::new(mtm);
    root.setFrame(ui::rect(0.0, 0.0, WIDTH, height));

    let intro = ui::label(mtm, pw_i18n::APPROVALS_INTRO(), 12.0);
    intro.setTextColor(Some(&objc2_app_kit::NSColor::secondaryLabelColor()));
    intro.setLineBreakMode(objc2_app_kit::NSLineBreakMode::ByWordWrapping);
    intro.setFrame(ui::rect(PAD, PAD, WIDTH - 2.0 * PAD, 34.0));
    root.addSubview(&intro);

    let mut popups = Vec::new();
    let mut targets = Vec::new();
    let mut y = PAD + 44.0;
    for a in Approval::ALL {
        let label = ui::label(mtm, title(a), 13.0);
        label.setFrame(ui::rect(
            PAD,
            y + 4.0,
            WIDTH - 2.0 * PAD - POPUP_W - 12.0,
            18.0,
        ));
        root.addSubview(&label);
        let popup = NSPopUpButton::new(mtm);
        for answer in Answer::ALL {
            popup.addItemWithTitle(&NSString::from_str(answer_title(answer)));
        }
        popup.setFrame(ui::rect(WIDTH - PAD - POPUP_W, y, POPUP_W, 26.0));
        let read = popup.clone();
        let target = Target::new(mtm, move || {
            let index = read.indexOfSelectedItem();
            if let Some(answer) = usize::try_from(index).ok().and_then(|i| Answer::ALL.get(i)) {
                pick(a, *answer);
            }
        });
        unsafe {
            popup.setTarget(Some(&target));
            popup.setAction(Some(Target::selector()));
        }
        root.addSubview(&popup);
        targets.push(target);
        popups.push((a, popup));
        y += ROW;
    }
    let fixed_note = ui::label(mtm, pw_i18n::APPROVALS_FIXED(), 11.0);
    fixed_note.setTextColor(Some(&objc2_app_kit::NSColor::secondaryLabelColor()));
    fixed_note.setFrame(ui::rect(PAD, y + 8.0, WIDTH - 2.0 * PAD, 16.0));
    fixed_note.setHidden(!Approval::ALL.iter().any(|a| crate::approvals::fixed(*a)));
    root.addSubview(&fixed_note);
    window.setContentView(Some(&root));
    Open {
        window,
        popups,
        _targets: targets,
    }
}

/// The user picked `answer` for `a`.
fn pick(a: Approval, answer: Answer) {
    // The default is written as such: the file then says what the user chose.
    if let Err(e) = crate::approvals::set(a, Some(answer)) {
        eprintln!("purowser: saving an agent approval failed: {e}");
    }
    if let Some(o) = open_window() {
        refresh(&o);
    }
}

/// Test hooks: whether it is open, and each approval's answer and whether it can be changed.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_state() -> serde_json::Value {
    let Some(o) = open_window() else {
        return serde_json::json!({ "open": false });
    };
    let rows: serde_json::Map<String, serde_json::Value> = o
        .popups
        .iter()
        .map(|(a, p)| {
            let answer = usize::try_from(p.indexOfSelectedItem())
                .ok()
                .and_then(|i| Answer::ALL.get(i))
                .map(|x| x.name());
            (
                a.name().to_string(),
                serde_json::json!({ "answer": answer, "enabled": p.isEnabled() }),
            )
        })
        .collect();
    serde_json::json!({ "open": o.window.isVisible(), "approvals": rows })
}

/// Test hooks: picks `answer` for `name` as the popup would ("export-data=refuse").
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_pick(what: &str) -> Result<(), String> {
    let (a, answer) = pw_core::approvals::parse_flag(what)?;
    let o = open_window().ok_or("the Agent Approvals window isn't open")?;
    let (_, popup) = o
        .popups
        .iter()
        .find(|(x, _)| *x == a)
        .ok_or("no such approval")?;
    if !popup.isEnabled() {
        return Err(format!("{} is fixed for this session", a.name()));
    }
    let index = Answer::ALL.iter().position(|x| *x == answer).unwrap_or(0);
    popup.selectItemAtIndex(index as isize);
    pick(a, answer);
    Ok(())
}
