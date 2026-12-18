//! `purowser://workflows`: the workflows agents saved, for the user to run themselves (D-59). The page lists and
//! shows; the browser keeps each run (`RUNS`), so a reload or a second look finds it again, and the page asks for its
//! state until it settles. A run goes as the workflow's agent, in that agent's tabs; the tab it ends on is closed
//! once its result is here. A step that changes something outside the page goes on only after the user's yes in the
//! browser's own confirmation, never on the page's word alone.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use objc2::{MainThreadMarker, Message};
use pw_protocol::workflow::{Step, Workflow};
use serde_json::{Value, json};

thread_local! {
    /// The address of the tab the user came from (the page lists that site's workflows first): set as the browser
    /// opens the page.
    static CAME_FROM: RefCell<String> = const { RefCell::new(String::new()) };
    static RUNS: RefCell<HashMap<u64, Run>> = RefCell::new(HashMap::new());
    static NEXT: Cell<u64> = const { Cell::new(1) };
}

/// A run the user started from the page.
struct Run {
    agent: String,
    name: String,
    /// What the page shows of it (`{"status": "running" | "done" | "asking" | "stopped", …}`).
    view: Value,
    /// Where a paused run goes on from.
    state: Value,
}

/// The address of the tab the user was on when the browser opened the page.
pub fn came_from(url: &str) {
    CAME_FROM.with(|c| *c.borrow_mut() = url.to_string());
}

fn site_of(w: &Workflow) -> String {
    match &w.spec.scope {
        pw_protocol::notes::NoteScope::Origin(o) => o.clone(),
        pw_protocol::notes::NoteScope::Prefix(p) => p.clone(),
        pw_protocol::notes::NoteScope::Page(p) => p.clone(),
    }
}

pub fn strings() -> Value {
    use pw_i18n as l;
    json!({
        "lang": l::language(),
        "title": l::WORKFLOWS_WINDOW_TITLE(),
        "search": l::WORKFLOWS_WINDOW_SEARCH(),
        "empty": l::WORKFLOWS_WINDOW_EMPTY(),
        "none": l::WORKFLOWS_WINDOW_NONE(),
        "no_match": l::WORKFLOWS_PAGE_NO_MATCH(),
        "by": l::WORKFLOWS_PAGE_BY(),
        "here": l::WORKFLOWS_PAGE_HERE(),
        "others": l::WORKFLOWS_PAGE_OTHERS(),
        "steps": l::WORKFLOWS_PAGE_STEPS(),
        "inputs": l::WORKFLOWS_PAGE_INPUTS(),
        "no_params": l::WORKFLOWS_WINDOW_NO_PARAMS(),
        "run": l::WORKFLOWS_WINDOW_RUN(),
        "running": l::WORKFLOWS_WINDOW_RUNNING(),
        "result": l::WORKFLOWS_WINDOW_RESULT(),
        "copy": l::WORKFLOWS_WINDOW_COPY(),
        "copied": l::ABOUT_COPIED(),
        "continue": l::WORKFLOWS_WINDOW_CONTINUE(),
        "allow": l::WORKFLOWS_WINDOW_ALLOW(),
        "cancel": l::HISTORY_CANCEL(),
        "outside": l::WORKFLOWS_PAGE_OUTSIDE(),
        "confirming": l::WORKFLOWS_PAGE_CONFIRMING(),
        "step_open": l::WORKFLOWS_STEP_OPEN(),
        "step_navigate": l::WORKFLOWS_STEP_NAVIGATE(),
        "step_wait": l::WORKFLOWS_STEP_WAIT(),
        "step_find": l::WORKFLOWS_STEP_FIND(),
        "step_act": l::WORKFLOWS_STEP_ACT(),
        "step_read": l::WORKFLOWS_STEP_READ(),
        "step_data": l::WORKFLOWS_STEP_DATA(),
        "step_pick": l::WORKFLOWS_STEP_PICK(),
        "step_input": l::WORKFLOWS_STEP_INPUT(),
        "step_transform": l::WORKFLOWS_STEP_TRANSFORM(),
        "step_result": l::WORKFLOWS_STEP_RESULT(),
        "step_other": l::WORKFLOWS_STEP_OTHER(),
    })
}

pub fn post(route: &str, body: &Value) -> Option<Value> {
    match route {
        "list" => Some(list(body)),
        "run" => Some(run(body)),
        "state" => Some(state(body)),
        "answer" => Some(answer(body)),
        "allow" => Some(allow(body)),
        "cancel" => Some(cancel(body)),
        _ => None,
    }
}

/// `{"query"}` → `{"rows": [{agent, name, description, site, params, steps, here}], "here": site}`: those for the
/// site of the tab the user came from first, then by name.
fn list(body: &Value) -> Value {
    let query = body["query"].as_str().unwrap_or_default().to_lowercase();
    let here = CAME_FROM.with(|c| c.borrow().clone());
    let mut rows = crate::workflows::all();
    rows.retain(|(agent, w)| {
        query.is_empty()
            || w.spec.name.to_lowercase().contains(&query)
            || w.spec.description.to_lowercase().contains(&query)
            || agent.to_lowercase().contains(&query)
            || site_of(w).to_lowercase().contains(&query)
    });
    let at_here =
        |w: &Workflow| !here.is_empty() && pw_protocol::notes::scope_matches(&w.spec.scope, &here);
    rows.sort_by_key(|(agent, w)| (!at_here(w), w.spec.name.to_lowercase(), agent.clone()));
    let rows: Vec<Value> = rows
        .iter()
        .map(|(agent, w)| {
            json!({
                "agent": agent,
                "name": w.spec.name,
                "description": w.spec.description,
                "site": site_of(w),
                "params": w.spec.params,
                "steps": serde_json::to_value(&w.spec.steps).unwrap_or_default(),
                "here": at_here(w),
            })
        })
        .collect();
    let here_site = crate::favicon::key(&here).unwrap_or_default();
    json!({ "rows": rows, "here": here_site, "runs": open_runs() })
}

/// Runs still going or waiting for the user (a reload finds them again).
fn open_runs() -> Vec<Value> {
    RUNS.with(|r| {
        r.borrow()
            .iter()
            .filter(|(_, run)| {
                matches!(
                    run.view["status"].as_str(),
                    Some("running" | "asking" | "confirming")
                )
            })
            .map(|(id, run)| json!({ "id": id, "agent": run.agent, "name": run.name }))
            .collect()
    })
}

fn find(agent: &str, name: &str) -> Option<Workflow> {
    crate::workflows::all()
        .into_iter()
        .find(|(a, w)| a == agent && w.spec.name == name)
        .map(|(_, w)| w)
}

/// `{"agent", "name", "params": {…}}` → `{"id"}`: starts the run.
fn run(body: &Value) -> Value {
    let agent = body["agent"].as_str().unwrap_or_default().to_string();
    let name = body["name"].as_str().unwrap_or_default().to_string();
    let Some(w) = find(&agent, &name) else {
        return json!({ "error": "no such workflow" });
    };
    // One run at a time for a workflow.
    let busy = RUNS.with(|r| {
        r.borrow().iter().find_map(|(id, run)| {
            (run.agent == agent && run.name == name && run.view["status"] == "running")
                .then_some(*id)
        })
    });
    if let Some(id) = busy {
        return json!({ "id": id });
    }
    let params: serde_json::Map<String, Value> = w
        .spec
        .params
        .iter()
        .map(|p| {
            (
                p.clone(),
                json!(body["params"][p].as_str().unwrap_or_default()),
            )
        })
        .collect();
    let id = NEXT.with(|n| {
        let id = n.get();
        n.set(id + 1);
        id
    });
    RUNS.with(|r| {
        r.borrow_mut().insert(
            id,
            Run {
                agent: agent.clone(),
                name: name.clone(),
                view: json!({ "status": "running" }),
                state: Value::Null,
            },
        )
    });
    call(id, json!({ "name": name, "params": params }));
    json!({ "id": id })
}

fn call(id: u64, params: Value) {
    let Some(agent) = RUNS.with(|r| r.borrow().get(&id).map(|run| run.agent.clone())) else {
        return;
    };
    RUNS.with(|r| {
        if let Some(run) = r.borrow_mut().get_mut(&id) {
            run.view = json!({ "status": "running" });
        }
    });
    let who = agent.clone();
    crate::control::run_workflow_for_user(agent, params, move |outcome| {
        let (view, state) = outcome_view(id, &who, outcome);
        RUNS.with(|r| {
            if let Some(run) = r.borrow_mut().get_mut(&id) {
                run.view = view;
                run.state = state;
            }
        });
    });
}

/// What the page shows of a run's outcome, and where it goes on from. A finished run's tab is closed: its result
/// is here.
fn outcome_view(
    id: u64,
    agent: &str,
    outcome: Result<Value, pw_protocol::RpcError>,
) -> (Value, Value) {
    let out = match outcome {
        Ok(v) => v,
        Err(e) => {
            return (
                json!({ "status": "stopped", "why": pw_i18n::fill(pw_i18n::WORKFLOWS_WINDOW_FAILED(), &[("reason", &e.message)]) }),
                Value::Null,
            );
        }
    };
    let step = (out["step"].as_u64().unwrap_or(0) + 1).to_string();
    match out["status"].as_str() {
        Some("done") => {
            if let Some(page) = out["page"].as_str() {
                crate::control::close_page_for_user(agent.to_string(), page.to_string());
            }
            (
                json!({ "status": "done", "result": readable(&out["result"]) }),
                Value::Null,
            )
        }
        Some("needs_input") => {
            let n = out["step"].as_u64().unwrap_or(0) as usize;
            let name = RUNS
                .with(|r| r.borrow().get(&id).map(|run| run.name.clone()))
                .unwrap_or_default();
            let side = find(agent, &name)
                .and_then(|w| w.spec.steps.get(n).cloned())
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
            let view = match side {
                Some(what) => json!({
                    "status": "asking",
                    "side_effect": true,
                    "question": pw_i18n::fill(pw_i18n::WORKFLOWS_WINDOW_SIDE_EFFECT(), &[("step", &step), ("what", &what)]),
                }),
                None => json!({
                    "status": "asking",
                    "side_effect": false,
                    "question": out["question"].as_str().unwrap_or_default(),
                    "choices": out["choices"].as_array().map(|c| c
                        .iter()
                        .map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_string))
                        .collect::<Vec<_>>()),
                }),
            };
            (view, out["state"].clone())
        }
        Some("diverged") => (
            json!({ "status": "stopped", "why": pw_i18n::fill(pw_i18n::WORKFLOWS_WINDOW_DIVERGED(), &[
                ("step", &step),
                ("reason", out["reason"].as_str().unwrap_or_default()),
            ]) }),
            Value::Null,
        ),
        _ => (
            json!({ "status": "stopped", "why": pw_i18n::fill(pw_i18n::WORKFLOWS_WINDOW_UNKNOWN(), &[("step", &step)]) }),
            Value::Null,
        ),
    }
}

fn readable(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    }
}

fn id_of(body: &Value) -> u64 {
    body["id"].as_u64().unwrap_or(0)
}

/// `{"id"}` → the run as the page shows it (`{"status": "gone"}` for one the browser doesn't have).
fn state(body: &Value) -> Value {
    RUNS.with(|r| {
        r.borrow()
            .get(&id_of(body))
            .map_or(json!({ "status": "gone" }), |run| {
                let mut v = run.view.clone();
                v["agent"] = json!(run.agent);
                v["name"] = json!(run.name);
                v
            })
    })
}

/// `{"id", "answer"}`: a paused run (not a step with a side effect) goes on with the user's answer (a choice's
/// index or text).
fn answer(body: &Value) -> Value {
    let id = id_of(body);
    let Some((name, state)) = RUNS.with(|r| {
        r.borrow()
            .get(&id)
            .filter(|run| run.view["status"] == "asking" && run.view["side_effect"] == false)
            .map(|run| (run.name.clone(), run.state.clone()))
    }) else {
        return json!({ "going": false });
    };
    call(
        id,
        json!({ "name": name, "resume": state, "answer": body["answer"].clone() }),
    );
    json!({ "going": true })
}

/// `{"id"}`: the user pressed Allow on a step that changes something outside the page. The browser asks itself (a
/// sheet on the window): the run goes on only with that yes.
fn allow(body: &Value) -> Value {
    let id = id_of(body);
    let Some((name, question, state)) = RUNS.with(|r| {
        r.borrow()
            .get(&id)
            .filter(|run| run.view["status"] == "asking" && run.view["side_effect"] == true)
            .map(|run| {
                (
                    run.name.clone(),
                    run.view["question"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    run.state.clone(),
                )
            })
    }) else {
        return json!({ "asked": false });
    };
    // Waiting for the browser's own yes: the page shows that, and keeps asking.
    let asked = RUNS.with(|r| {
        r.borrow_mut().get_mut(&id).map(|run| {
            let before = run.view.clone();
            run.view["status"] = json!("confirming");
            before
        })
    });
    crate::window::defer(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let label = name.clone();
        let back = asked.clone();
        let no = move || {
            RUNS.with(|r| {
                if let (Some(run), Some(before)) = (r.borrow_mut().get_mut(&id), back.clone()) {
                    run.view = before;
                }
            })
        };
        confirm(mtm, &label, &question, no, move || {
            call(
                id,
                json!({ "name": name.clone(), "resume": state.clone(), "allow_side_effects": true }),
            );
        });
    });
    json!({ "asked": true })
}

/// The browser's own yes for a step with a side effect: an alert on the front window.
fn confirm(
    mtm: MainThreadMarker,
    workflow: &str,
    question: &str,
    no: impl Fn() + 'static,
    yes: impl Fn() + 'static,
) {
    let (yes, no) = (std::rc::Rc::new(yes), std::rc::Rc::new(no));
    let (on_sheet, no_sheet) = (yes.clone(), no.clone());
    let alert = objc2_app_kit::NSAlert::new(mtm);
    alert.setMessageText(&objc2_foundation::NSString::from_str(&pw_i18n::fill(
        pw_i18n::WORKFLOWS_PAGE_CONFIRM(),
        &[("workflow", workflow)],
    )));
    alert.setInformativeText(&objc2_foundation::NSString::from_str(question));
    alert.addButtonWithTitle(&objc2_foundation::NSString::from_str(
        pw_i18n::WORKFLOWS_WINDOW_ALLOW(),
    ));
    alert.addButtonWithTitle(&objc2_foundation::NSString::from_str(
        pw_i18n::HISTORY_CANCEL(),
    ));
    let block = block2::RcBlock::new(move |response: objc2_app_kit::NSModalResponse| {
        if response == objc2_app_kit::NSAlertFirstButtonReturn {
            on_sheet();
        } else {
            no_sheet();
        }
    });
    let mut window = None;
    crate::app::in_front_window(|w| window = Some(w.ns_window().retain()));
    match window {
        Some(w) => alert.beginSheetModalForWindow_completionHandler(&w, Some(&block)),
        None => {
            if alert.runModal() == objc2_app_kit::NSAlertFirstButtonReturn {
                yes();
            } else {
                no();
            }
        }
    }
}

/// `{"id"}`: the user stops a paused run: nothing after it runs.
fn cancel(body: &Value) -> Value {
    let id = id_of(body);
    let stopped = RUNS.with(|r| {
        r.borrow_mut()
            .get_mut(&id)
            .filter(|run| run.view["status"] == "asking")
            .map(|run| {
                run.view =
                    json!({ "status": "stopped", "why": pw_i18n::WORKFLOWS_WINDOW_CANCELLED() });
            })
            .is_some()
    });
    json!({ "stopped": stopped })
}
