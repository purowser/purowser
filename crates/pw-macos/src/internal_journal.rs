//! `purowser://journal`: what agents did, one piece of work after the other (D-69). The page lists and shows; the
//! journal is read here, away from the main thread, and an answer is given when it is ready. Nothing of a page's words
//! or pictures is in it: the journal has none.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use pw_protocol::methods::ExportFormat;
use pw_protocol::types::{Event, PageId};
use serde::Serialize;
use serde_json::{Value, json};

use crate::control::look::Kind;
use crate::control::{For, Made};
use crate::internal_pages::Answer;
use crate::journal::Work;
use crate::step_words::{self as words, Aim, State};

/// Pieces of work and steps an answer has at most.
const MOST: usize = 5000;

pub fn strings() -> Value {
    use pw_i18n as l;
    let words = [
        ("lang", l::LANGUAGE_CODE()),
        ("title", l::JOURNAL_TITLE()),
        ("search", l::JOURNAL_SEARCH()),
        ("every", l::JOURNAL_EVERY()),
        ("whose", l::JOURNAL_WHOSE()),
        ("which", l::JOURNAL_WHICH()),
        ("today", l::HISTORY_TODAY()),
        ("yesterday", l::HISTORY_YESTERDAY()),
        ("by_today", l::JOURNAL_BY_TODAY()),
        ("by_yesterday", l::JOURNAL_BY_YESTERDAY()),
        ("by", l::JOURNAL_BY()),
        ("lasted", l::JOURNAL_LASTED()),
        ("steps", l::JOURNAL_STEPS()),
        ("steps_one", l::JOURNAL_STEPS_ONE()),
        ("sites", l::JOURNAL_SITES()),
        ("sites_one", l::JOURNAL_SITES_ONE()),
        ("all_sites", l::JOURNAL_ALL_SITES()),
        ("sent", l::JOURNAL_SENDS()),
        ("sent_one", l::JOURNAL_SENDS_ONE()),
        ("asked", l::INSPECTOR_DID_ASKED()),
        ("asked_one", l::INSPECTOR_DID_ASKED_ONE()),
        ("failed", l::INSPECTOR_DID_FAILED()),
        ("failed_one", l::INSPECTOR_DID_FAILED_ONE()),
        ("took", l::JOURNAL_TOOK()),
        ("milliseconds", l::INSPECTOR_MILLISECONDS()),
        ("seconds", l::INSPECTOR_SECONDS()),
        ("minutes", l::INSPECTOR_MINUTES()),
        ("days", l::TIME_DAYS()),
        ("days_one", l::TIME_DAYS_ONE()),
        ("hours", l::TIME_HOURS()),
        ("hours_one", l::TIME_HOURS_ONE()),
        ("mins", l::TIME_MINUTES()),
        ("mins_one", l::TIME_MINUTES_ONE()),
        ("age_ends", l::INSPECTOR_AGE_ENDS()),
        ("age_soon", l::INSPECTOR_AGE_SOON()),
        ("age_kept", l::INSPECTOR_AGE_KEPT()),
        ("age_never", l::JOURNAL_AGE_NEVER()),
        ("age_keep", l::INSPECTOR_AGE_KEEP()),
        ("age_let", l::INSPECTOR_AGE_LET()),
        ("delete", l::JOURNAL_DELETE()),
        ("show_tab", l::JOURNAL_SHOW_TAB()),
        ("which_tab", l::JOURNAL_WHICH_TAB()),
        ("tab", l::JOURNAL_TAB()),
        ("make", l::INSPECTOR_MAKE()),
        ("make_workflow", l::INSPECTOR_MAKE_WORKFLOW()),
        ("make_test", l::INSPECTOR_MAKE_TEST()),
        ("make_python", l::INSPECTOR_MAKE_PYTHON()),
        ("make_typescript", l::INSPECTOR_MAKE_TYPESCRIPT()),
        ("made_copied", l::INSPECTOR_MADE_COPIED()),
        ("made_file", l::INSPECTOR_MADE_FILE()),
        ("made_unsaved", l::INSPECTOR_MADE_UNSAVED()),
        ("made_nothing", l::JOURNAL_MADE_NOTHING()),
        ("made_blank", l::INSPECTOR_MADE_BLANK()),
        ("made_blank_one", l::INSPECTOR_MADE_BLANK_ONE()),
        ("made_left", l::INSPECTOR_MADE_LEFT()),
        ("made_left_one", l::INSPECTOR_MADE_LEFT_ONE()),
        ("made_out", l::INSPECTOR_MADE_OUT()),
        ("made_out_one", l::INSPECTOR_MADE_OUT_ONE()),
        ("made_tabs", l::INSPECTOR_MADE_TABS()),
        ("made_gap", l::INSPECTOR_MADE_GAP()),
        ("name", l::INSPECTOR_NAME()),
        ("name_save", l::PASSWORDS_SAVE()),
        ("name_what", l::INSPECTOR_NAME_WHAT()),
        ("name_asks", l::INSPECTOR_NAME_ASKS()),
        ("name_taken", l::INSPECTOR_NAME_TAKEN()),
        ("name_full", l::INSPECTOR_NAME_FULL()),
        ("name_failed", l::INSPECTOR_NAME_FAILED()),
        ("name_kept", l::INSPECTOR_NAME_KEPT()),
        ("name_show", l::INSPECTOR_NAME_SHOW()),
        ("more", l::HISTORY_MORE()),
        ("empty", l::JOURNAL_EMPTY()),
        ("no_match", l::JOURNAL_NO_MATCH()),
        ("keep_note", l::JOURNAL_KEEP_NOTE()),
        ("clear", l::JOURNAL_CLEAR()),
        ("clear_kept", l::JOURNAL_CLEAR_KEPT()),
        ("clear_note", l::JOURNAL_CLEAR_NOTE()),
        ("clear_go", l::HISTORY_CLEAR_GO()),
        ("cancel", l::HISTORY_CANCEL()),
        ("range_hour", l::HISTORY_RANGE_HOUR()),
        ("range_today", l::HISTORY_TODAY()),
        ("range_all", l::JOURNAL_RANGE_ALL()),
    ];
    let mut all: serde_json::Map<String, Value> = words
        .into_iter()
        .map(|(key, says)| (key.to_string(), says.into()))
        .collect();
    let filters = json!({
        "all": l::JOURNAL_ALL(),
        "asked": l::JOURNAL_ASKED(),
        "sent": l::JOURNAL_SENT(),
        "failed": l::JOURNAL_FAILED(),
        "kept": l::JOURNAL_KEPT(),
    });
    all.insert("filters".into(), filters);
    all.into()
}

/// What is answered at once.
pub fn post(route: &str, body: &Value) -> Option<Value> {
    match route {
        "version" => Some(json!({ "version": crate::journal::version() })),
        "icons" => Some(crate::internal_pages::icons_answer(body)),
        "delete" => Some(delete(body["id"].as_i64()?)),
        "show" => Some(show(PageId(body["page"].as_str()?.into()))),
        "workflows" => {
            crate::window::defer(|| {
                if let Some(mtm) = objc2::MainThreadMarker::new() {
                    crate::app::show_internal_page(mtm, "purowser://workflows");
                }
            });
            Some(json!({}))
        }
        _ => None,
    }
}

/// What takes the journal: on a thread of its own.
pub fn later(route: &str, body: &Value, answer: Answer) {
    let work: fn(&Value, Answer) = match route {
        "list" => |body, answer| answer.give(list(body)),
        "open" => |body, answer| answer.give(open(body)),
        "keep" => |body, answer| {
            let id = body["id"].as_i64().unwrap_or_default();
            let on = body["on"] == true;
            answer.give(json!({ "kept": crate::journal::keep(vec![id], on) }));
        },
        "clear" => |body, answer| answer.give(clear(body)),
        "make" => make,
        "flow" => |body, answer| answer.give(flow(body)),
        // (Dropped: the request fails.)
        _ => return,
    };
    let body = body.clone();
    std::thread::spawn(move || work(&body, answer));
}

// ── The steps, as the journal has them ──────────────────────────────────────────────────────────────────────────

/// A step, as a row.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Row {
    seq: u64,
    at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    took: Option<u64>,
    sign: &'static str,
    kind: Kind,
    title: String,
    /// The address it was on.
    on: String,
    /// What to know of it at a glance, with its sign.
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<(&'static str, String)>,
    warn: bool,
    /// What it says once it is open.
    facts: Vec<(&'static str, String)>,
    #[serde(skip_serializing_if = "String::is_empty")]
    call: String,
    #[serde(skip)]
    state: State,
    #[serde(skip)]
    asked: bool,
    #[serde(skip)]
    sent: bool,
    /// The user's own.
    #[serde(skip)]
    theirs: bool,
    /// A request of its own: not on the page the steps around it were on.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    request: bool,
}

/// What an entry tells of, if it is a step.
struct Step<'a> {
    e: &'a Event,
    method: &'a str,
    params: Value,
    state: State,
}

impl<'a> Step<'a> {
    fn of(e: &'a Event) -> Option<Self> {
        let said = |key: &str| e.data[key].as_str().unwrap_or_default();
        let of = |method: &'a str, params: Value, state: State| {
            Some(Self {
                e,
                method,
                params,
                state,
            })
        };
        let flow = || json!({ "name": said("workflow") });
        match e.kind.as_str() {
            "action.done" | "request.done" => {
                let method = e.data["method"].as_str()?;
                of(method, e.data["params"].clone(), State::Done)
            }
            "action.failed" | "request.failed" => {
                let method = e.data["method"].as_str()?;
                let state = match (said("asked"), said("error")) {
                    ("no" | "nothing", _) => State::Refused,
                    (_, "needs_confirmation") => State::Held,
                    _ => State::Failed,
                };
                of(method, e.data["params"].clone(), state)
            }
            "page.ask_help" => of(&e.kind, json!({}), State::Done),
            // (What it did stands there itself.)
            "script.done" if e.data["actions"] == 0 => of("script.run", json!({}), State::Done),
            "script.failed" => of("script.run", json!({}), State::Failed),
            "workflow.done" => of("workflow.run", flow(), State::Done),
            "workflow.diverged" | "workflow.unknown_outcome" => {
                of("workflow.run", flow(), State::Failed)
            }
            "tab.takeover" | "tab.return" => of(&e.kind, json!({}), State::Done),
            _ => None,
        }
    }

    fn aim(&self) -> Option<Aim> {
        let desc = match self.method {
            "act.fill_form" => self.e.data["fields_desc"].as_array()?.last()?,
            _ => self.e.data.get("target_desc")?,
        };
        let said = |key: &str| desc[key].as_str().unwrap_or_default().to_string();
        Some(Aim {
            node: None,
            role: said("role"),
            name: said("name"),
            shown: None,
        })
    }

    fn said(&self, key: &str) -> Option<&'a str> {
        self.e.data[key].as_str().filter(|s| !s.is_empty())
    }

    /// The address it was done on: where a page was opened, that one.
    fn on(&self) -> &str {
        let to = self
            .said("url")
            .or_else(|| self.params["url"].as_str().filter(|u| !u.is_empty()));
        match self.method {
            "page.open" => to.or(self.said("on")),
            _ if self.requests() => to,
            _ => self
                .said("on")
                .or(to.filter(|_| self.method == "page.navigate")),
        }
        .unwrap_or_default()
    }

    /// A request of the agent's own.
    fn requests(&self) -> bool {
        self.e.kind.starts_with("request.")
    }

    fn row(&self) -> Row {
        let aim = self.aim();
        let sentence = words::sentence(
            self.method,
            &self.params,
            aim.as_ref(),
            self.said("url"),
            self.state,
        );
        let began = self.e.data["started"].as_u64();
        let took = began
            .map(|s| self.e.ts.saturating_sub(s))
            .or_else(|| self.e.data["ms"].as_u64())
            .or_else(|| self.e.data["duration_ms"].as_u64());
        let (note, warn) = self.note().map_or((None, false), |(sign, text, warn)| {
            (Some((sign, text)), warn)
        });
        let theirs = self.method.starts_with("tab.");
        Row {
            seq: self.e.seq,
            at: began.unwrap_or(self.e.ts.saturating_sub(took.unwrap_or(0))),
            took,
            sign: words::sign(self.method, &self.params, aim.as_ref()),
            kind: words::kind(self.method, aim.as_ref()),
            title: words::line(&sentence, None),
            on: self.on().to_string(),
            note,
            warn,
            facts: self.facts(aim.as_ref()),
            call: match theirs {
                true => String::new(),
                false => words::call(self.method, &self.params),
            },
            state: self.state,
            asked: self.said("asked").is_some(),
            sent: self.sent(),
            theirs,
            request: self.requests(),
        }
    }

    /// It did something that can't be taken back. (A request that a site refused was sent all the same.)
    fn sent(&self) -> bool {
        self.e.data["sends"] == true && self.state == State::Done
    }

    /// At a glance: what the user said, why it didn't work, how much was typed.
    fn note(&self) -> Option<(&'static str, String, bool)> {
        use pw_i18n as l;
        let warn = |sign, text: &str| Some((sign, text.to_string(), true));
        let help = self.method == "page.ask_help";
        match self.said("asked") {
            Some("yes") if help => return Some(("person", l::JOURNAL_NOTE_DID().into(), false)),
            // (It may not have worked for all that.)
            Some("yes") if self.state == State::Failed => {}
            Some("yes") => return warn("hand", l::JOURNAL_NOTE_YES()),
            Some("no") => return warn("hand", l::JOURNAL_NOTE_NO()),
            Some(_) => return warn("hand", l::JOURNAL_NOTE_LATE()),
            None => {}
        }
        match (self.state, self.said("error"), self.said("reason")) {
            (_, Some("paused_by_user"), _) => {
                return Some(("person", l::JOURNAL_NOTE_YOURS().into(), false));
            }
            (_, _, Some("covered")) => return warn("covered", l::JOURNAL_NOTE_COVERED()),
            (State::Held, ..) => return warn("hand", l::JOURNAL_NOTE_HELD()),
            (State::Failed, ..) => {
                let step = self.e.data["step"].as_u64();
                let text = step.map_or(l::JOURNAL_NOTE_FAILED().to_string(), |n| {
                    pw_i18n::fill(l::JOURNAL_NOTE_STEP(), &[("n", &(n + 1).to_string())])
                });
                return warn("no", &text);
            }
            _ => {}
        }
        if self.sent() {
            return Some(("send", l::JOURNAL_NOTE_SENT().into(), false));
        }
        let typed = ["text", "value"]
            .iter()
            .find_map(|k| typed(&self.params[k]))?;
        let text = match typed {
            1 => l::JOURNAL_NOTE_TYPED_ONE().to_string(),
            n => pw_i18n::fill(l::JOURNAL_NOTE_TYPED(), &[("n", &n.to_string())]),
        };
        Some(("", text, false))
    }

    /// Once it is open.
    fn facts(&self, aim: Option<&Aim>) -> Vec<(&'static str, String)> {
        use pw_i18n as l;
        let mut out = Vec::new();
        if let Some(aim) = aim.filter(|a| !a.name.trim().is_empty()) {
            let kind = match words::kind(self.method, Some(aim)) {
                Kind::Link => l::INSPECTOR_KIND_LINK(),
                Kind::Button => l::INSPECTOR_KIND_BUTTON(),
                Kind::Field => l::INSPECTOR_KIND_FIELD(),
                Kind::Choice => l::INSPECTOR_KIND_CHOICE(),
                Kind::Group => l::INSPECTOR_KIND_GROUP(),
            };
            out.push((
                l::JOURNAL_WHAT(),
                format!("“{}”, {kind}", words::cut(aim.name.trim(), 120)),
            ));
        }
        if let Some(reason) = self
            .said("reason")
            .filter(|_| self.method == "page.ask_help")
        {
            out.push((l::JOURNAL_ASKED_FOR(), reason.to_string()));
        }
        if !self.on().is_empty() {
            out.push((l::JOURNAL_ADDRESS(), self.on().to_string()));
        }
        match self.said("asked") {
            Some("yes") if self.method == "page.ask_help" => {}
            Some("yes") => out.push((l::JOURNAL_YOU(), l::STEP_YOU_YES().into())),
            Some("no") => out.push((l::JOURNAL_YOU(), l::STEP_YOU_NO().into())),
            Some(_) => out.push((l::JOURNAL_YOU(), l::STEP_YOU_LATE().into())),
            None => {}
        }
        match self.state {
            State::Failed | State::Held => {
                let why = match self
                    .said("reason")
                    .filter(|_| self.method == "workflow.run")
                {
                    Some(reason) => reason.to_string(),
                    None => {
                        let kind = self.said("error").unwrap_or_default();
                        words::why(self.method, kind, self.said("reason"), self.said("over")).text
                    }
                };
                out.push((l::JOURNAL_WHY(), why));
            }
            _ => {}
        }
        let effects = &self.e.data["effects"];
        let mut came: Vec<String> = Vec::new();
        let to = effects["nav"].as_str().or(self.said("url"));
        if let Some(to) = to.filter(|to| *to != self.on()) {
            came.push(pw_i18n::fill(l::JOURNAL_WENT(), &[("url", to)]));
        }
        // (Of the words that came the journal has only how many lines they were.)
        let mut effects = effects.clone();
        if let Some(e) = effects.as_object_mut() {
            e.remove("said");
        }
        if let Some(status) = self.e.data["status"].as_u64() {
            came.push(pw_i18n::fill(
                l::JOURNAL_STATUS(),
                &[("n", &status.to_string())],
            ));
        }
        came.extend(words::came_of(&effects).into_iter().map(|f| f.text));
        out.extend(came.into_iter().map(|text| (l::JOURNAL_CAME(), text)));
        out
    }
}

/// How many characters were typed, of what the journal keeps in their place.
fn typed(kept: &Value) -> Option<u64> {
    let n = kept.as_str()?.strip_prefix("[redacted ")?;
    n.strip_suffix(" chars]")?.parse().ok()
}

/// The steps among a piece of work's entries.
fn rows(entries: &[Event]) -> Vec<Row> {
    let steps: Vec<Step> = entries.iter().filter_map(Step::of).collect();
    let mut out = Vec::with_capacity(steps.len());
    for (i, step) in steps.iter().enumerate() {
        // Held back until the agent said yes to it, which it did: one step.
        let same = |next: &Step| {
            next.method == step.method
                && next.e.page == step.e.page
                && match step.requests() {
                    true => next.params == step.params,
                    false => next.params["target"] == step.params["target"],
                }
        };
        if step.state == State::Held && steps.get(i + 1).is_some_and(same) {
            continue;
        }
        out.push(step.row());
    }
    out
}

// ── A piece of work ─────────────────────────────────────────────────────────────────────────────────────────────

/// What a piece of work comes to.
#[derive(Debug, Default, Clone, PartialEq)]
struct Sum {
    steps: usize,
    asked: usize,
    failed: usize,
    sent: usize,
    /// The sites it was on, the one with the most steps first.
    sites: Vec<String>,
    /// An address on the first of them, for its icon.
    at: String,
}

fn sum(rows: &[Row]) -> Sum {
    let mut sites: Vec<(String, usize, &str)> = Vec::new();
    for row in rows.iter().filter(|r| !r.on.is_empty()) {
        let host = words::host(&row.on);
        match sites.iter_mut().find(|(h, ..)| *h == host) {
            Some((_, n, _)) => *n += 1,
            None => sites.push((host, 1, &row.on)),
        }
    }
    // (Of as many steps, the one it was on first.)
    sites.sort_by_key(|(_, n, _)| std::cmp::Reverse(*n));
    let of = |is: fn(&Row) -> bool| rows.iter().filter(|r| is(r)).count();
    Sum {
        steps: of(|r| !r.theirs),
        asked: of(|r| r.asked),
        failed: of(|r| r.state == State::Failed),
        sent: of(|r| r.sent),
        at: sites
            .first()
            .map_or(String::new(), |(_, _, at)| at.to_string()),
        sites: sites.into_iter().map(|(host, ..)| host).collect(),
    }
}

/// What each piece of work came to, by its first and its last entry: read once.
type Known = HashMap<i64, ((u64, u64), Arc<Sum>)>;
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

fn sum_of(work: &Work) -> Arc<Sum> {
    let ends = (work.first_seq, work.last_seq);
    let known = |k: &Option<Known>| {
        let (at, sum) = k.as_ref()?.get(&work.id)?;
        (*at == ends).then(|| sum.clone())
    };
    let mut all = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(sum) = known(&all) {
        return sum;
    }
    drop(all);
    let new = Arc::new(sum(&rows(&crate::journal::entries_of(work, None))));
    all = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    all.get_or_insert_default()
        .insert(work.id, (ends, new.clone()));
    new
}

/// Nothing is known any more of what was deleted.
fn forget_deleted(there: &[Work]) {
    let mut all = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(all) = all.as_mut() {
        let there: std::collections::HashSet<i64> = there.iter().map(|w| w.id).collect();
        all.retain(|id, _| there.contains(id));
    }
}

fn told(work: &Work, sum: &Sum) -> Value {
    json!({
        "id": work.id,
        "agent": crate::control::agent_name(&work.agent),
        "title": sum.sites.first().map_or(pw_i18n::JOURNAL_NOWHERE(), String::as_str),
        "site": crate::favicon::key(&sum.at),
        "sites": sum.sites.len(),
        "at": work.first_ts,
        "until": work.last_ts,
        "steps": sum.steps,
        "asked": sum.asked,
        "failed": sum.failed,
        "sent": sum.sent,
        "kept": work.kept,
        "ends": work.ends,
        "live": work.last_seq > crate::journal::before_launch(),
    })
}

/// Words as they are looked for: `Sipariş` is found by `siparis`.
fn folded(words: &str) -> String {
    crate::words::plain_letters(words).to_lowercase()
}

/// What each page that shows the journal asked for last (`view`, `turn`).
static LATEST: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

/// `{query, filter, agent, limit, to, view, turn}` → `{works, more, agents, version}`, the latest first; at least as far
/// back as `to`, the piece of work asked for. Cut short when that page asks anew: a long journal takes a while to look
/// through, and each letter typed asks.
fn list(body: &Value) -> Value {
    let view = body["view"].as_str().unwrap_or_default();
    let turn = body["turn"].as_u64().unwrap_or_default();
    let latest = |turn: u64| {
        let mut all = LATEST.lock().unwrap_or_else(|e| e.into_inner());
        let last = all.get_or_insert_default().entry(view.into()).or_default();
        *last = turn.max(*last);
        *last == turn
    };
    latest(turn);
    let version = crate::journal::version();
    let limit = body["limit"]
        .as_u64()
        .map_or(60, |n| n as usize)
        .clamp(1, MOST);
    let query = folded(body["query"].as_str().unwrap_or_default());
    let agent = body["agent"].as_str().unwrap_or_default();
    let filter = body["filter"].as_str().unwrap_or("all");
    let all = crate::journal::works();
    forget_deleted(&all);
    let mut agents: Vec<&str> = all.iter().map(|w| w.agent.as_str()).collect();
    agents.sort_unstable();
    agents.dedup();
    let found = |w: &Work| {
        if query.is_empty() || folded(crate::control::agent_name(&w.agent)).contains(&query) {
            return true;
        }
        rows(&crate::journal::entries_of(w, None)).iter().any(|r| {
            let says = r.facts.iter().map(|(_, says)| says.as_str());
            says.chain([r.title.as_str(), r.on.as_str()])
                .any(|text| folded(text).contains(&query))
        })
    };
    let mut hits = all
        .iter()
        .take_while(|_| latest(turn))
        .filter(|w| (agent.is_empty() || w.agent == agent) && (filter != "kept" || w.kept))
        .map(|w| (w, sum_of(w)))
        .filter(|(w, sum)| {
            // (One without a step says nothing.)
            let right = match filter {
                "asked" => sum.asked > 0,
                "sent" => sum.sent > 0,
                "failed" => sum.failed > 0,
                _ => sum.steps > 0,
            };
            right && found(w)
        });
    // (The numbers of entries an earlier version wrote don't go by the time.)
    let mut to = body["to"].as_i64().and_then(|id| {
        let asked = all.iter().find(|w| w.id == id)?;
        Some(asked.first_ts)
    });
    let mut works = Vec::new();
    while works.len() < limit || to.is_some() {
        let Some((w, sum)) = hits.next() else { break };
        to = to.filter(|ts| w.id != body["to"] && w.first_ts >= *ts);
        works.push(told(w, &sum));
    }
    let more = hits.next().is_some();
    let agents: Vec<Value> = agents
        .into_iter()
        .map(|a| json!({ "id": a, "name": crate::control::agent_name(a) }))
        .collect();
    json!({ "works": works, "more": more, "agents": agents, "version": version })
}

/// `{id, limit}` → `{work, rows, all, tabs}`: its steps, and the tabs with some that can be done again, the one with the
/// most first. `{}`: it is gone.
fn open(body: &Value) -> Value {
    let Some(work) = found(body) else {
        return json!({});
    };
    let limit = body["limit"]
        .as_u64()
        .map_or(300, |n| n as usize)
        .clamp(1, MOST);
    let entries = crate::journal::entries_of(&work, None);
    let mut rows = rows(&entries);
    let sum = sum(&rows);
    let here = work.last_seq > crate::journal::before_launch();
    let open = if here {
        crate::control::steps::pages()
    } else {
        Vec::new()
    };
    let mut tabs: Vec<(PageId, Vec<Event>)> = Vec::new();
    for e in entries {
        let Some(page) = e.page.clone() else { continue };
        match tabs.iter_mut().find(|(p, _)| *p == page) {
            Some((_, of)) => of.push(e),
            None => tabs.push((page, vec![e])),
        }
    }
    let mut tabs: Vec<(usize, Value)> = tabs
        .into_iter()
        .filter_map(|(page, entries)| {
            let steps = crate::control::again(&work.agent, &entries);
            let of = self::sum(&self::rows(&entries));
            (steps > 0).then(|| {
                let title = of.sites.first().cloned().unwrap_or_default();
                let live = open.contains(&page);
                (
                    steps,
                    json!({ "page": page.0, "title": title, "steps": steps, "live": live }),
                )
            })
        })
        .collect();
    tabs.sort_by_key(|(steps, _)| std::cmp::Reverse(*steps));
    let all = rows.len();
    rows.truncate(limit);
    json!({
        "work": told(&work, &sum),
        "rows": rows,
        "all": all,
        "tabs": tabs.into_iter().map(|(_, tab)| tab).collect::<Vec<_>>(),
    })
}

fn found(body: &Value) -> Option<Work> {
    crate::journal::work(body["id"].as_i64()?)
}

// ── What can be done with it ────────────────────────────────────────────────────────────────────────────────────

/// Asks whether it is to be deleted, and does it.
fn delete(id: i64) -> Value {
    use pw_i18n as l;
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return json!({});
    };
    crate::internal_pages::confirm(
        mtm,
        l::JOURNAL_DELETE_ASK(),
        l::JOURNAL_DELETE_DETAIL(),
        l::JOURNAL_DELETE(),
        || {},
        move || {
            std::thread::spawn(move || {
                let Some(work) = crate::journal::work(id) else {
                    return;
                };
                let mut pages: Vec<PageId> = Vec::new();
                if work.last_seq > crate::journal::before_launch() {
                    let entries = crate::journal::entries_of(&work, None);
                    pages.extend(entries.into_iter().filter_map(|e| e.page));
                    pages.sort_unstable_by(|a, b| a.0.cmp(&b.0));
                    pages.dedup();
                }
                if crate::journal::delete(id) {
                    // (A step begins before its entry is written.)
                    let at = |ts| std::time::UNIX_EPOCH + std::time::Duration::from_millis(ts);
                    let when = at(work.first_ts.saturating_sub(600_000))..=at(work.last_ts);
                    pages
                        .iter()
                        .for_each(|p| crate::control::steps::clear(p, when.clone()));
                }
                crate::internal_pages::changed("journal");
            });
        },
    );
    json!({})
}

/// `{range: "hour" | "today" | "all", kept}` → `{cleared}`.
fn clear(body: &Value) -> Value {
    let since = crate::clear_data::Range::parse(body["range"].as_str().unwrap_or_default());
    let cleared = since.is_some_and(|r| crate::clear_data::clear_journal(r, body["kept"] == true));
    json!({ "cleared": cleared })
}

/// `{id, page, what}`: the steps of one of its tabs as code on the clipboard, a test in a file, or a workflow that has
/// no name yet. → What the user should know of it, or `{why}`; `{no}`: they chose no place for the file.
fn make(body: &Value, answer: Answer) {
    let what = body["what"].as_str().unwrap_or_default();
    let goal = match what {
        "workflow" => For::User,
        _ => For::Code,
    };
    let Some(made) = made(body, goal) else {
        return answer.give(json!({ "why": "nothing" }));
    };
    let copy = |made: Made, format: ExportFormat, answer: Answer| {
        let told = made.told(Some(format));
        let code = made.code(format, &made.name);
        dispatch2::DispatchQueue::main().exec_async(move || {
            crate::clipboard::put_text(&code);
            answer.give(told);
        });
    };
    match what {
        "python" => copy(made, ExportFormat::Python, answer),
        "typescript" => copy(made, ExportFormat::Typescript, answer),
        "test" => dispatch2::DispatchQueue::main().exec_async(move || {
            let answer = std::cell::Cell::new(Some(answer));
            crate::app::in_front_window(|w| {
                w.save_as_test(made, move |told| {
                    if let Some(answer) = answer.take() {
                        answer.give(told.unwrap_or(json!({ "no": true })));
                    }
                });
            });
        }),
        "workflow" => {
            let mut told = made.told(None);
            let (_, spec) = made.workflow();
            told["name"] = spec.name.into();
            told["asks"] = spec.params.into();
            answer.give(told);
        }
        _ => answer.give(json!({ "why": "nothing" })),
    }
}

/// `{id, page, name}`: keeps the workflow made of those steps. → `{kept: its name}` or `{why}`.
fn flow(body: &Value) -> Value {
    let Some(made) = made(body, For::User) else {
        return json!({ "why": "failed" });
    };
    let (agent, spec) = made.workflow();
    match crate::control::keep(&agent, spec, body["name"].as_str().unwrap_or_default()) {
        Ok(name) => json!({ "kept": name }),
        Err(why) => json!({ "why": why }),
    }
}

fn made(body: &Value, goal: For) -> Option<Made> {
    let work = found(body)?;
    let page = PageId(body["page"].as_str()?.into());
    crate::control::made_of(&work, &page, goal)
}

/// Shows the tab a piece of work was done in, with its steps under it.
fn show(page: PageId) -> Value {
    crate::window::defer(move || crate::pages::show_steps(&page));
    json!({})
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOP: &str = "https://shop.test/cart";

    fn el(role: &str, name: &str) -> Value {
        json!({ "role": role, "name": name })
    }

    /// The journal's entries of one tab, a second apart: each is its kind and its data.
    fn entries(all: &[(&str, Value)]) -> Vec<Event> {
        let event = |(i, (kind, data)): (u64, &(&str, Value))| {
            let ts = 1_000_000 + i * 1000;
            let mut data = data.clone();
            if kind.starts_with("action.") || kind.starts_with("request.") {
                data["started"] = json!(ts - 400);
            }
            let e = json!({ "seq": i + 1, "ts": ts, "page": "p1.2", "kind": kind, "data": data });
            serde_json::from_value(e).unwrap()
        };
        (0..).zip(all).map(event).collect()
    }

    fn click(name: &str, more: Value) -> Value {
        let mut data = json!({
            "method": "act.click", "params": { "target": { "ref": 7 } }, "on": SHOP,
            "target_desc": el("button", name),
        });
        let more = more.as_object().unwrap().clone();
        data.as_object_mut().unwrap().extend(more);
        data
    }

    /// Each step in words, with what is said of it.
    fn said(rows: &[Row]) -> Vec<String> {
        let line = |r: &Row| match &r.note {
            Some((_, note)) => format!("{} ({note})", r.title),
            None => r.title.clone(),
        };
        rows.iter().map(line).collect()
    }

    #[test]
    fn a_piece_of_work_as_steps() {
        let typed = json!({
            "method": "act.type", "on": SHOP, "target_desc": el("textbox", "Coupon"),
            "params": { "target": { "ref": 3 }, "text": "[redacted 5 chars]" },
        });
        let refused =
            json!({ "error": "not_actionable", "reason": "covered", "over": "dialog “Cookies”" });
        let held = json!({ "error": "needs_confirmation" });
        let no = json!({ "error": "forbidden", "asked": "no" });
        let late = json!({ "error": "timeout", "asked": "nothing" });
        let yes = json!({ "asked": "yes", "sends": true, "effects": { "nav": "https://shop.test/thanks" } });
        let failed_after =
            json!({ "error": "not_actionable", "reason": "covered", "asked": "yes" });
        let request = json!({
            "method": "net.fetch", "sends": true, "status": 201, "on": SHOP,
            "params": { "method": "POST", "url": "https://api.test/orders", "body": "[redacted 8 chars]" },
        });
        let flow = |more: Value| {
            let mut data = json!({ "workflow": "buy", "ms": 900 });
            data.as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            data
        };
        let all = entries(&[
            ("page.nav", json!({ "url": SHOP })),
            ("action.done", typed),
            ("action.failed", click("Add", refused)),
            // Held, then the same press again with the agent's yes, and the user's no.
            ("action.failed", click("Order", held.clone())),
            ("action.failed", click("Order", no)),
            ("action.failed", click("Order", late)),
            ("action.done", click("Order", yes)),
            ("action.failed", click("Order", failed_after)),
            ("request.done", request),
            (
                "page.ask_help",
                json!({ "reason": "Pick one", "asked": "yes", "ms": 3000 }),
            ),
            ("script.done", json!({ "actions": 0, "duration_ms": 40 })),
            ("script.done", json!({ "actions": 3, "duration_ms": 40 })),
            ("workflow.done", flow(json!({}))),
            (
                "workflow.diverged",
                flow(json!({ "step": 2, "reason": "no such button" })),
            ),
            ("tab.takeover", json!({})),
            // The last one: nothing came after it.
            ("action.failed", click("Order", held)),
        ]);
        let rows = rows(&all);
        assert_eq!(
            said(&rows),
            [
                "Typed into “Coupon” (5 characters)",
                "Couldn’t click “Add” (covered)",
                "Wanted to click “Order” (you said no)",
                "Wanted to click “Order” (you didn’t answer)",
                "Clicked “Order” (you allowed it)",
                "Couldn’t click “Order” (covered)",
                "Sent a request to api.test (sent)",
                "Asked for your help (you helped)",
                "Ran a script",
                "Ran the workflow “buy”",
                "Ran the workflow “buy”, which stopped (at step 3)",
                "You took the tab over",
                "Wanted to click “Order” (held back)",
            ]
        );
        let sum = sum(&rows);
        // (The user's own isn't a step of the agent's.)
        assert_eq!((sum.steps, sum.asked, sum.failed, sum.sent), (12, 5, 3, 2));
        assert_eq!(sum.sites, ["shop.test", "api.test"]);
        assert_eq!(crate::favicon::key(&sum.at).as_deref(), Some("shop.test"));
        // It began when the call did, and took until the entry was written.
        assert_eq!((rows[0].at, rows[0].took), (1_000_600, Some(400)));
        assert_eq!((rows[9].at, rows[9].took), (1_011_100, Some(900)));
        assert!(rows[6].request && !rows[4].request);
    }

    /// A request held and then confirmed is one step. One that was let be, with another after it, stays.
    #[test]
    fn a_held_request_joins_only_its_own() {
        let ask = |url: &str, more: Value| {
            let mut data = json!({
                "method": "net.fetch", "params": { "method": "POST", "url": url, "body": "" },
            });
            let more = more.as_object().unwrap().clone();
            data.as_object_mut().unwrap().extend(more);
            data
        };
        let held = json!({ "error": "needs_confirmation" });
        let all = entries(&[
            ("request.failed", ask("https://api.test/a", held.clone())),
            ("request.failed", ask("https://api.test/b", held)),
            (
                "request.done",
                ask("https://api.test/b", json!({ "sends": true })),
            ),
        ]);
        let of = |r: &Row| (r.state, r.on.clone());
        assert_eq!(
            rows(&all).iter().map(of).collect::<Vec<_>>(),
            [
                (State::Held, "https://api.test/a".to_string()),
                (State::Done, "https://api.test/b".to_string()),
            ]
        );
    }

    #[test]
    fn nothing_is_known_of_what_was_deleted() {
        let work = |id| Work {
            id,
            agent: "a".into(),
            first_seq: 1,
            last_seq: 2,
            first_ts: 1,
            last_ts: 2,
            ends: None,
            kept: false,
            cut: false,
        };
        for id in [1, 2] {
            let mut all = KNOWN.lock().unwrap();
            all.get_or_insert_default()
                .insert(id, ((1, 2), Arc::default()));
        }
        forget_deleted(&[work(2)]);
        let all = KNOWN.lock().unwrap();
        assert_eq!(all.as_ref().unwrap().keys().collect::<Vec<_>>(), [&2]);
    }

    #[test]
    fn an_opened_step_says_what_came_of_it() {
        let facts = |kind: &str, data: Value| -> Vec<String> {
            let rows = rows(&entries(&[(kind, data)]));
            let says = |(what, says): &(&str, String)| format!("{what}: {says}");
            rows[0].facts.iter().map(says).collect()
        };
        let went =
            json!({ "asked": "yes", "effects": { "nav": "https://shop.test/thanks", "said": 4 } });
        assert_eq!(
            facts("action.done", click("Order", went)),
            [
                "Element: “Order”, button",
                "Address: https://shop.test/cart",
                "You: You said yes",
                "Result: Led to https://shop.test/thanks",
            ]
        );
        let covered =
            json!({ "error": "not_actionable", "reason": "covered", "over": "dialog “Cookies”" });
        let why = facts("action.failed", click("Order", covered));
        assert!(
            why[2].starts_with("Why: ") && why[2].contains("Cookies"),
            "{why:?}"
        );
        // Refused by the user: their no is the reason.
        let no = json!({ "error": "forbidden", "asked": "no" });
        assert_eq!(facts("action.failed", click("Order", no)).len(), 3);
        let stopped = json!({ "workflow": "buy", "step": 2, "reason": "no such button" });
        assert_eq!(facts("workflow.diverged", stopped), ["Why: no such button"]);
    }
}
