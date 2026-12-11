//! Window → Workflows: the workflows agents saved, for the user to run themselves. A search field and the list on the
//! left (every agent's, the newest version of each; those for the front tab's site first); on the right the chosen
//! one: what it does, whose it is and where it runs, a field for each parameter, Run. A run goes as the workflow's
//! agent, in its own tabs, so the user's tabs are left alone; the tab it ends on is closed once its result shows.
//! When the run asks (an `input` step) the question is asked here; a step that changes something outside the page
//! waits for Allow; a run that no longer matches the site says where it stopped. Built when first opened and kept.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSColor, NSFont, NSPopUpButton,
    NSScrollView, NSSearchField, NSTextField, NSTextView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::NSString;
use pw_protocol::workflow::{Step, Workflow};
use serde_json::{Value, json};

use crate::ui::{self, Mouse, PwView, Target, colors};

const WIDTH: f64 = 860.0;
const HEIGHT: f64 = 580.0;
const LIST_W: f64 = 280.0;
const TOP: f64 = 56.0;
const ROW: f64 = 46.0;
const PAD: f64 = 20.0;

/// Where a run is.
#[derive(Clone)]
enum RunView {
    Idle,
    Running,
    Done(String),
    /// Asked by the run: its question, the choices if it gave some, and the state to go on from; `side_effect`: the
    /// step changes something outside the page (Allow / Cancel).
    Ask {
        question: String,
        choices: Option<Vec<String>>,
        state: Value,
        side_effect: bool,
    },
    Stopped(String),
}

struct Open {
    window: Retained<NSWindow>,
    search: Retained<NSSearchField>,
    list: Retained<PwView>,
    scroll: Retained<NSScrollView>,
    detail: Retained<PwView>,
    /// The workflows listed, and which is chosen.
    rows: RefCell<Vec<(String, Workflow)>>,
    selected: Cell<Option<usize>>,
    /// The values typed in the parameter fields, kept across redraws.
    values: RefCell<BTreeMap<String, String>>,
    fields: RefCell<Vec<(String, Retained<NSTextField>)>>,
    answer: RefCell<Option<Retained<NSTextField>>>,
    choice: RefCell<Option<Retained<NSPopUpButton>>>,
    run: RefCell<RunView>,
    /// Targets of the views drawn now (dropped with them).
    targets: RefCell<Vec<Retained<Target>>>,
    _fixed: Vec<Retained<Target>>,
}

thread_local! {
    static OPEN: RefCell<Option<Rc<Open>>> = const { RefCell::new(None) };
}

fn open_window() -> Option<Rc<Open>> {
    OPEN.with(|o| o.borrow().clone())
}

/// Opens the window (builds it on first use) with the workflows as they are now, or brings it front.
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
    refresh(mtm, &open);
    open.window.makeKeyAndOrderFront(None);
    open.window.makeFirstResponder(Some(&open.search));
}

#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))] // used by test hooks
pub fn close() {
    if let Some(o) = open_window() {
        o.window.close();
    }
}

/// The front tab's address, to list the workflows for its site first.
fn front_url() -> String {
    let mut url = String::new();
    crate::app::in_front_window(|w| {
        if let Some((u, _)) = w.active_url_title() {
            url = u;
        }
    });
    url
}

/// Where a workflow runs, in words: its scope.
fn site_of(w: &Workflow) -> String {
    match &w.spec.scope {
        pw_protocol::notes::NoteScope::Origin(o) => o.clone(),
        pw_protocol::notes::NoteScope::Prefix(p) => p.clone(),
        pw_protocol::notes::NoteScope::Page(p) => p.clone(),
    }
}

/// Lists the workflows matching the search again (the chosen one stays chosen if it is still listed).
fn refresh(mtm: MainThreadMarker, open: &Open) {
    let query = open.search.stringValue().to_string().to_lowercase();
    let here = front_url();
    let chosen = open.selected.get().and_then(|i| {
        open.rows
            .borrow()
            .get(i)
            .map(|(a, w)| (a.clone(), w.spec.name.clone()))
    });
    let mut rows = crate::workflows::all();
    rows.retain(|(agent, w)| {
        query.is_empty()
            || w.spec.name.to_lowercase().contains(&query)
            || w.spec.description.to_lowercase().contains(&query)
            || agent.to_lowercase().contains(&query)
            || site_of(w).to_lowercase().contains(&query)
    });
    // The front tab's site first, then by name.
    rows.sort_by_key(|(agent, w)| {
        (
            !pw_protocol::notes::scope_matches(&w.spec.scope, &here),
            w.spec.name.to_lowercase(),
            agent.clone(),
        )
    });
    let selected =
        chosen.and_then(|(a, n)| rows.iter().position(|(ra, w)| *ra == a && w.spec.name == n));
    *open.rows.borrow_mut() = rows;
    open.selected.set(selected);
    draw_list(mtm, open);
    draw_detail(mtm, open);
}

fn draw_list(mtm: MainThreadMarker, open: &Open) {
    for v in open.list.subviews().iter() {
        v.removeFromSuperview();
    }
    let width = open.scroll.contentSize().width;
    let rows = open.rows.borrow();
    let mut y = 6.0;
    if rows.is_empty() {
        let empty = ui::label(mtm, pw_i18n::WORKFLOWS_WINDOW_EMPTY(), 12.5);
        empty.setTextColor(Some(&NSColor::secondaryLabelColor()));
        empty.setFrame(ui::rect(PAD, 24.0, width - 2.0 * PAD, 70.0));
        open.list.addSubview(&empty);
        y = 110.0;
    }
    for (i, (agent, w)) in rows.iter().enumerate() {
        let row = PwView::new(mtm);
        row.setFrame(ui::rect(8.0, y, width - 16.0, ROW));
        row.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        let chosen = open.selected.get() == Some(i);
        let hover = Rc::new(Cell::new(false));
        let h = hover.clone();
        row.on_layer(move |_, l| {
            let fill = if chosen {
                Some(colors::fill_active())
            } else {
                h.get().then(colors::fill_hover)
            };
            ui::style_layer(l, fill.as_deref(), None, 7.0);
        });
        row.on_mouse(move |v, m| match m {
            Mouse::Entered | Mouse::Exited => {
                hover.set(m == Mouse::Entered);
                v.setNeedsDisplay(true);
            }
            Mouse::Up => choose(mtm, i),
            _ => {}
        });
        row.on_press(move || choose(mtm, i));
        row.set_accessibility(
            unsafe { objc2_app_kit::NSAccessibilityButtonRole },
            &w.spec.name,
        );
        let name = ui::passive_label(mtm, &w.spec.name, 13.0);
        name.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
            objc2_app_kit::NSFontWeightMedium
        })));
        name.setFrame(ui::rect(12.0, 6.0, width - 40.0, 17.0));
        row.addSubview(&name);
        let sub = ui::passive_label(
            mtm,
            &pw_i18n::fill(
                pw_i18n::WORKFLOWS_WINDOW_BY(),
                &[("agent", agent), ("site", &site_of(w))],
            ),
            11.0,
        );
        sub.setTextColor(Some(&NSColor::secondaryLabelColor()));
        sub.setFrame(ui::rect(12.0, 24.0, width - 40.0, 14.0));
        row.addSubview(&sub);
        open.list.addSubview(&row);
        y += ROW;
    }
    let height = (y + 10.0).max(open.scroll.contentSize().height);
    open.list.setFrame(ui::rect(0.0, 0.0, width, height));
}

fn choose(mtm: MainThreadMarker, i: usize) {
    let Some(open) = open_window() else { return };
    if matches!(*open.run.borrow(), RunView::Running) || open.selected.get() == Some(i) {
        return;
    }
    keep_values(&open);
    open.selected.set(Some(i));
    *open.run.borrow_mut() = RunView::Idle;
    draw_list(mtm, &open);
    draw_detail(mtm, &open);
}

/// What the parameter fields hold now, kept for the next redraw.
fn keep_values(open: &Open) {
    let mut values = open.values.borrow_mut();
    for (name, field) in open.fields.borrow().iter() {
        values.insert(name.clone(), field.stringValue().to_string());
    }
}

fn chosen(open: &Open) -> Option<(String, Workflow)> {
    open.selected
        .get()
        .and_then(|i| open.rows.borrow().get(i).cloned())
}

/// A result as the user reads it: a text as it is, JSON (also JSON written as a text) laid out.
fn readable(v: &Value) -> String {
    let parsed = match v {
        Value::String(t) => match serde_json::from_str::<Value>(t) {
            Ok(j @ (Value::Object(_) | Value::Array(_))) => j,
            _ => return t.clone(),
        },
        other => other.clone(),
    };
    serde_json::to_string_pretty(&parsed).unwrap_or_default()
}

fn button(
    mtm: MainThreadMarker,
    open: &Open,
    title: &str,
    f: impl Fn() + 'static,
) -> Retained<NSButton> {
    let target = Target::new(mtm, f);
    let b = unsafe {
        NSButton::buttonWithTitle_target_action(
            &NSString::from_str(title),
            Some(&target),
            Some(Target::selector()),
            mtm,
        )
    };
    open.targets.borrow_mut().push(target);
    b
}

fn draw_detail(mtm: MainThreadMarker, open: &Open) {
    for v in open.detail.subviews().iter() {
        v.removeFromSuperview();
    }
    open.targets.borrow_mut().clear();
    open.fields.borrow_mut().clear();
    *open.answer.borrow_mut() = None;
    *open.choice.borrow_mut() = None;
    let width = open.detail.frame().size.width;
    let inner = width - 2.0 * PAD;
    let Some((agent, w)) = chosen(open) else {
        let none = ui::label(mtm, pw_i18n::WORKFLOWS_WINDOW_NONE(), 13.0);
        none.setTextColor(Some(&NSColor::secondaryLabelColor()));
        none.setFrame(ui::rect(PAD, PAD + 4.0, inner, 18.0));
        open.detail.addSubview(&none);
        return;
    };
    let mut y = PAD;
    let title = ui::label(mtm, &w.spec.name, 17.0);
    title.setFont(Some(&NSFont::systemFontOfSize_weight(17.0, unsafe {
        objc2_app_kit::NSFontWeightSemibold
    })));
    title.setFrame(ui::rect(PAD, y, inner, 22.0));
    open.detail.addSubview(&title);
    y += 24.0;
    let by = ui::label(
        mtm,
        &pw_i18n::fill(
            pw_i18n::WORKFLOWS_WINDOW_BY(),
            &[("agent", &agent), ("site", &site_of(&w))],
        ),
        11.5,
    );
    by.setTextColor(Some(&NSColor::secondaryLabelColor()));
    by.setFrame(ui::rect(PAD, y, inner, 15.0));
    open.detail.addSubview(&by);
    y += 22.0;
    if !w.spec.description.is_empty() {
        let about =
            NSTextField::wrappingLabelWithString(&NSString::from_str(&w.spec.description), mtm);
        about.setFont(Some(&NSFont::systemFontOfSize(12.5)));
        about.setSelectable(false);
        let h = about
            .sizeThatFits(objc2_foundation::NSSize::new(inner, 200.0))
            .height
            .min(90.0);
        about.setFrame(ui::rect(PAD, y, inner, h));
        open.detail.addSubview(&about);
        y += h + 14.0;
    }

    let running = matches!(*open.run.borrow(), RunView::Running);
    // A field for each parameter.
    let values = open.values.borrow().clone();
    for p in &w.spec.params {
        let label = ui::label(mtm, p, 12.5);
        label.setFrame(ui::rect(PAD, y + 4.0, 130.0, 17.0));
        open.detail.addSubview(&label);
        let field = NSTextField::textFieldWithString(
            &NSString::from_str(values.get(p).map_or("", String::as_str)),
            mtm,
        );
        field.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
        field.setFrame(ui::rect(PAD + 136.0, y, inner - 136.0, 24.0));
        field.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable);
        field.setEnabled(!running);
        open.detail.addSubview(&field);
        open.fields.borrow_mut().push((p.clone(), field));
        y += 32.0;
    }
    if w.spec.params.is_empty() {
        let none = ui::label(mtm, pw_i18n::WORKFLOWS_WINDOW_NO_PARAMS(), 12.0);
        none.setTextColor(Some(&NSColor::secondaryLabelColor()));
        none.setFrame(ui::rect(PAD, y, inner, 16.0));
        open.detail.addSubview(&none);
        y += 24.0;
    }
    y += 4.0;
    let run_button = button(mtm, open, pw_i18n::WORKFLOWS_WINDOW_RUN(), move || {
        start(mtm)
    });
    run_button.setKeyEquivalent(&NSString::from_str("\r"));
    run_button.setEnabled(!running);
    let bw = run_button.fittingSize().width.max(90.0);
    run_button.setFrame(ui::rect(PAD, y, bw, 28.0));
    open.detail.addSubview(&run_button);
    if running {
        let busy = ui::label(mtm, pw_i18n::WORKFLOWS_WINDOW_RUNNING(), 12.0);
        busy.setTextColor(Some(&NSColor::secondaryLabelColor()));
        busy.setFrame(ui::rect(PAD + bw + 12.0, y + 6.0, inner - bw - 12.0, 16.0));
        open.detail.addSubview(&busy);
    }
    y += 44.0;

    let view = open.run.borrow().clone();
    match view {
        RunView::Idle | RunView::Running => {}
        RunView::Stopped(why) => {
            let line = NSTextField::wrappingLabelWithString(&NSString::from_str(&why), mtm);
            line.setTextColor(Some(&NSColor::systemRedColor()));
            line.setSelectable(true);
            let h = line
                .sizeThatFits(objc2_foundation::NSSize::new(inner, 200.0))
                .height
                .min(120.0);
            line.setFrame(ui::rect(PAD, y, inner, h));
            open.detail.addSubview(&line);
        }
        RunView::Ask {
            question,
            choices,
            state,
            side_effect,
        } => {
            let q = NSTextField::wrappingLabelWithString(&NSString::from_str(&question), mtm);
            q.setFont(Some(&NSFont::systemFontOfSize_weight(13.0, unsafe {
                objc2_app_kit::NSFontWeightMedium
            })));
            let h = q
                .sizeThatFits(objc2_foundation::NSSize::new(inner, 200.0))
                .height
                .min(100.0);
            q.setFrame(ui::rect(PAD, y, inner, h));
            open.detail.addSubview(&q);
            y += h + 10.0;
            if !side_effect {
                match &choices {
                    Some(list) => {
                        let popup = NSPopUpButton::new(mtm);
                        for c in list {
                            popup.addItemWithTitle(&NSString::from_str(c));
                        }
                        popup.setFrame(ui::rect(PAD, y, inner.min(420.0), 26.0));
                        open.detail.addSubview(&popup);
                        *open.choice.borrow_mut() = Some(popup);
                    }
                    None => {
                        let field = NSTextField::textFieldWithString(&NSString::from_str(""), mtm);
                        field.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
                        field.setFrame(ui::rect(PAD, y, inner.min(420.0), 24.0));
                        open.detail.addSubview(&field);
                        *open.answer.borrow_mut() = Some(field);
                    }
                }
                y += 36.0;
            }
            let go_title = if side_effect {
                pw_i18n::WORKFLOWS_WINDOW_ALLOW()
            } else {
                pw_i18n::WORKFLOWS_WINDOW_CONTINUE()
            };
            let st = state.clone();
            let go = button(mtm, open, go_title, move || {
                go_on(mtm, st.clone(), side_effect)
            });
            let gw = go.fittingSize().width.max(90.0);
            go.setFrame(ui::rect(PAD, y, gw, 28.0));
            open.detail.addSubview(&go);
            let cancel = button(mtm, open, pw_i18n::DIALOG_CANCEL(), move || {
                stop_asking(mtm)
            });
            let cw = cancel.fittingSize().width.max(80.0);
            cancel.setFrame(ui::rect(PAD + gw + 10.0, y, cw, 28.0));
            open.detail.addSubview(&cancel);
        }
        RunView::Done(text) => {
            let heading = ui::label(mtm, pw_i18n::WORKFLOWS_WINDOW_RESULT(), 12.0);
            heading.setFont(Some(&NSFont::systemFontOfSize_weight(12.0, unsafe {
                objc2_app_kit::NSFontWeightSemibold
            })));
            heading.setTextColor(Some(&NSColor::secondaryLabelColor()));
            heading.setFrame(ui::rect(PAD, y, 200.0, 16.0));
            open.detail.addSubview(&heading);
            let copied = text.clone();
            let copy = button(mtm, open, pw_i18n::WORKFLOWS_WINDOW_COPY(), move || {
                let board = objc2_app_kit::NSPasteboard::generalPasteboard();
                board.clearContents();
                board.setString_forType(&NSString::from_str(&copied), unsafe {
                    objc2_app_kit::NSPasteboardTypeString
                });
            });
            let cw = copy.fittingSize().width.max(70.0);
            copy.setFrame(ui::rect(width - PAD - cw, y - 6.0, cw, 26.0));
            copy.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
            open.detail.addSubview(&copy);
            y += 22.0;
            let box_h = (open.detail.frame().size.height - y - PAD).max(80.0);
            let scroll: Retained<NSScrollView> = NSTextView::scrollableTextView(mtm);
            scroll.setFrame(ui::rect(PAD, y, inner, box_h));
            scroll.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            if let Some(tv) = scroll
                .documentView()
                .and_then(|v| v.downcast::<NSTextView>().ok())
            {
                let _ = unsafe { tv.layoutManager() };
                tv.setEditable(false);
                tv.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(12.0, 0.0)));
                tv.setString(&NSString::from_str(&text));
            }
            open.detail.addSubview(&scroll);
        }
    }
}

/// Run: as the workflow's agent, with the fields' values.
fn start(mtm: MainThreadMarker) {
    let Some(open) = open_window() else { return };
    let Some((agent, w)) = chosen(&open) else {
        return;
    };
    if matches!(*open.run.borrow(), RunView::Running) {
        return;
    }
    keep_values(&open);
    let values = open.values.borrow().clone();
    let params: serde_json::Map<String, Value> = w
        .spec
        .params
        .iter()
        .map(|p| (p.clone(), json!(values.get(p).cloned().unwrap_or_default())))
        .collect();
    call(mtm, agent, json!({ "name": w.spec.name, "params": params }));
}

/// Goes on from a pause: with the answer, or past a step with a side effect the user allowed.
fn go_on(mtm: MainThreadMarker, state: Value, side_effect: bool) {
    let Some(open) = open_window() else { return };
    let Some((agent, w)) = chosen(&open) else {
        return;
    };
    let mut params = json!({ "name": w.spec.name, "resume": state });
    if side_effect {
        params["allow_side_effects"] = json!(true);
    } else if let Some(popup) = open.choice.borrow().as_ref() {
        params["answer"] = json!(popup.indexOfSelectedItem().max(0));
    } else if let Some(field) = open.answer.borrow().as_ref() {
        params["answer"] = json!(field.stringValue().to_string());
    }
    call(mtm, agent, params);
}

/// Cancel at a pause: the run stops there (nothing after it runs).
fn stop_asking(mtm: MainThreadMarker) {
    let Some(open) = open_window() else { return };
    *open.run.borrow_mut() = RunView::Stopped(pw_i18n::WORKFLOWS_WINDOW_CANCELLED().to_string());
    draw_detail(mtm, &open);
}

fn call(mtm: MainThreadMarker, agent: String, params: Value) {
    let Some(open) = open_window() else { return };
    *open.run.borrow_mut() = RunView::Running;
    draw_detail(mtm, &open);
    let who = agent.clone();
    crate::control::run_workflow_for_user(agent, params, move |outcome| {
        let view = outcome_view(&who, outcome);
        if let Some(open) = open_window() {
            *open.run.borrow_mut() = view;
            draw_detail(mtm, &open);
        }
    });
}

/// What the window shows for a run's outcome. A finished run's tab is closed: its result is here.
fn outcome_view(agent: &str, outcome: Result<Value, pw_protocol::RpcError>) -> RunView {
    let out = match outcome {
        Ok(v) => v,
        Err(e) => {
            return RunView::Stopped(pw_i18n::fill(
                pw_i18n::WORKFLOWS_WINDOW_FAILED(),
                &[("reason", &e.message)],
            ));
        }
    };
    let step = |v: &Value| (v["step"].as_u64().unwrap_or(0) + 1).to_string();
    match out["status"].as_str() {
        Some("done") => {
            if let Some(page) = out["page"].as_str() {
                crate::control::close_page_for_user(agent.to_string(), page.to_string());
            }
            RunView::Done(readable(&out["result"]))
        }
        Some("needs_input") => {
            // A step that changes something outside the page: asked in the user's words.
            let n = out["step"].as_u64().unwrap_or(0) as usize;
            let side = open_window()
                .and_then(|o| chosen(&o))
                .and_then(|(_, w)| w.spec.steps.get(n).cloned())
                .and_then(|s| match s {
                    Step::Act {
                        side_effect: true,
                        action,
                        target,
                        ..
                    } => Some(format!(
                        "{} {target}",
                        serde_json::to_value(action).ok()?.as_str()?
                    )),
                    _ => None,
                });
            match side {
                Some(what) => RunView::Ask {
                    question: pw_i18n::fill(
                        pw_i18n::WORKFLOWS_WINDOW_SIDE_EFFECT(),
                        &[("step", &step(&out)), ("what", &what)],
                    ),
                    choices: None,
                    state: out["state"].clone(),
                    side_effect: true,
                },
                None => RunView::Ask {
                    question: out["question"].as_str().unwrap_or_default().to_string(),
                    choices: out["choices"].as_array().map(|c| {
                        c.iter()
                            .map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_string))
                            .collect()
                    }),
                    state: out["state"].clone(),
                    side_effect: false,
                },
            }
        }
        Some("diverged") => RunView::Stopped(pw_i18n::fill(
            pw_i18n::WORKFLOWS_WINDOW_DIVERGED(),
            &[
                ("step", &step(&out)),
                ("reason", out["reason"].as_str().unwrap_or_default()),
            ],
        )),
        _ => RunView::Stopped(pw_i18n::fill(
            pw_i18n::WORKFLOWS_WINDOW_UNKNOWN(),
            &[("step", &step(&out))],
        )),
    }
}

fn build(mtm: MainThreadMarker) -> Open {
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
    window.setTitle(&NSString::from_str(pw_i18n::WORKFLOWS_WINDOW_TITLE()));
    window.setContentMinSize(objc2_foundation::NSSize::new(640.0, 400.0));

    let root = PwView::new(mtm);
    root.setFrame(ui::rect(0.0, 0.0, WIDTH, HEIGHT));
    let mut fixed = Vec::new();

    let search = NSSearchField::new(mtm);

    search.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
    search.setPlaceholderString(Some(
        &NSString::from_str(pw_i18n::WORKFLOWS_WINDOW_SEARCH()),
    ));
    search.setSendsSearchStringImmediately(true);
    search.setFrame(ui::rect(PAD, 16.0, LIST_W - 2.0 * PAD, 26.0));
    let search_target = Target::new(mtm, move || {
        if let Some(open) = open_window() {
            refresh(mtm, &open);
        }
    });
    unsafe {
        search.setTarget(Some(&search_target));
        search.setAction(Some(Target::selector()));
    }
    fixed.push(search_target);
    root.addSubview(&search);

    let line = PwView::new(mtm);
    line.on_layer(|_, l| ui::style_layer(l, Some(&colors::border()), None, 0.0));
    line.setFrame(ui::rect(0.0, TOP - 0.5, LIST_W, 0.5));
    root.addSubview(&line);
    let divider = PwView::new(mtm);
    divider.on_layer(|_, l| ui::style_layer(l, Some(&colors::border()), None, 0.0));
    divider.setFrame(ui::rect(LIST_W, 0.0, 0.5, HEIGHT));
    divider.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
    root.addSubview(&divider);

    let scroll = NSScrollView::new(mtm);
    scroll.setFrame(ui::rect(0.0, TOP, LIST_W, HEIGHT - TOP));
    scroll.setAutoresizingMask(NSAutoresizingMaskOptions::ViewHeightSizable);
    scroll.setHasVerticalScroller(true);
    scroll.setAutohidesScrollers(true);
    scroll.setDrawsBackground(false);
    let list = PwView::new(mtm);
    list.setFrame(ui::rect(0.0, 0.0, LIST_W, HEIGHT - TOP));
    scroll.setDocumentView(Some(&list));
    root.addSubview(&scroll);

    let detail = PwView::new(mtm);
    detail.setFrame(ui::rect(LIST_W + 1.0, 0.0, WIDTH - LIST_W - 1.0, HEIGHT));
    detail.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    root.addSubview(&detail);

    window.setContentView(Some(&root));
    Open {
        window,
        search,
        list,
        scroll,
        detail,
        rows: RefCell::new(Vec::new()),
        selected: Cell::new(None),
        values: RefCell::new(BTreeMap::new()),
        fields: RefCell::new(Vec::new()),
        answer: RefCell::new(None),
        choice: RefCell::new(None),
        run: RefCell::new(RunView::Idle),
        targets: RefCell::new(Vec::new()),
        _fixed: fixed,
    }
}

/// Test hooks: whether it shows, its list, the chosen one, its fields, and where a run is.
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_state() -> Value {
    let Some(o) = open_window() else {
        return json!({ "open": false, "rows": [] });
    };
    let rows: Vec<Value> = o
        .rows
        .borrow()
        .iter()
        .map(|(a, w)| json!({ "name": w.spec.name, "agent": a, "site": site_of(w) }))
        .collect();
    let fields: Vec<Value> = o.fields.borrow().iter().map(|(n, _)| json!(n)).collect();
    let run = match &*o.run.borrow() {
        RunView::Idle => json!({ "status": "idle" }),
        RunView::Running => json!({ "status": "running" }),
        RunView::Done(t) => json!({ "status": "done", "result": t }),
        RunView::Ask {
            question,
            choices,
            side_effect,
            ..
        } => {
            json!({ "status": "asking", "question": question, "choices": choices, "side_effect": side_effect })
        }
        RunView::Stopped(why) => json!({ "status": "stopped", "reason": why }),
    };
    json!({ "open": o.window.isVisible(), "rows": rows, "selected": o.selected.get(), "fields": fields, "run": run })
}

/// Test hooks: "search:<text>", "choose:<n>", "set:<param>=<value>", "run", "answer:<text or n>", "allow", "cancel".
#[cfg_attr(not(feature = "test-hooks"), allow(dead_code))]
pub fn hook_action(mtm: MainThreadMarker, action: &str) -> bool {
    let Some(open) = open_window() else {
        return false;
    };
    if let Some(q) = action.strip_prefix("search:") {
        open.search.setStringValue(&NSString::from_str(q));
        refresh(mtm, &open);
        return true;
    }
    if let Some(n) = action
        .strip_prefix("choose:")
        .and_then(|n| n.parse::<usize>().ok())
    {
        if n >= open.rows.borrow().len() {
            return false;
        }
        choose(mtm, n);
        return true;
    }
    if let Some((name, value)) = action
        .strip_prefix("set:")
        .and_then(|kv| kv.split_once('='))
    {
        let fields = open.fields.borrow();
        let Some((_, field)) = fields.iter().find(|(n, _)| n == name) else {
            return false;
        };
        field.setStringValue(&NSString::from_str(value));
        return true;
    }
    if action == "run" {
        start(mtm);
        return true;
    }
    let state = match &*open.run.borrow() {
        RunView::Ask {
            state, side_effect, ..
        } => Some((state.clone(), *side_effect)),
        _ => None,
    };
    if let Some(a) = action.strip_prefix("answer:") {
        let Some((state, false)) = state else {
            return false;
        };
        if let Some(popup) = open.choice.borrow().as_ref() {
            popup.selectItemAtIndex(a.parse::<isize>().unwrap_or(0));
        } else if let Some(field) = open.answer.borrow().as_ref() {
            field.setStringValue(&NSString::from_str(a));
        }
        go_on(mtm, state, false);
        return true;
    }
    if action == "allow" {
        let Some((state, true)) = state else {
            return false;
        };
        go_on(mtm, state, true);
        return true;
    }
    if action == "cancel" && state.is_some() {
        stop_asking(mtm);
        return true;
    }
    false
}
