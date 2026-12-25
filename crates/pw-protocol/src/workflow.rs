//! Learned workflows: what an agent worked out once, saved as a typed step list it can run
//! again instead of searching. The agent writes the steps; the browser checks every step against the page or the
//! response as it runs, and stops with `diverged` where the site changed, never with a guess.
//!
//! Text fields are templates: `{name}` is a parameter or a variable set by an earlier step, `{name.field}` a field
//! of it, `{name.0.field}` a field of a list's first item. Secrets never appear in a workflow: requests carry placeholders, resolved by the browser at run time.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::net::Header;
use crate::notes::NoteScope;

/// Most steps in a workflow.
pub const MAX_STEPS: usize = 100;
/// Longest text field (GraphQL request URLs carry their variables: X's are > 2 000 characters).
pub const MAX_TEXT: usize = 8_000;
/// The longest code a `transform` step may hold, in characters.
pub const MAX_CODE: usize = 30_000;
/// The longest `expect` source.
pub const MAX_EXPECT: usize = 4_000;

/// What an agent saves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorkflowSpec {
    /// The task, e.g. `quote-profile-post`: letters, digits, `-` and `_`. Saving the same name again makes a new
    /// version.
    pub name: String,
    /// Where it applies (as for notes); `workflow.list` with a URL finds it there.
    pub scope: NoteScope,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Parameter names the caller passes to `workflow.run`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<String>,
    pub steps: Vec<Step>,
    /// Checks of each item's result in a spawned run, in plain JavaScript:
    /// `expect(res.result.price !== undefined, "skip")`. `res` holds the item's `result`, its `params`, and `steps`
    /// (each page or data request: `kind`, `url`, `status`, `title`). A failed check takes its action: `skip`
    /// hands the item back, `pause` waits for the caller, `cancel` stops the run. Only `res` and `expect` are there:
    /// no browser, no requests, a 1 s limit; a check that throws pauses the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    /// Opens a new tab of the agent at `url`; later steps act on it.
    Open { url: String },
    /// Loads `url` in the workflow's tab.
    Navigate { url: String },
    /// Waits until `text` is on the page (default 10 s).
    Wait {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    /// Finds an element by role and (part of) its name and/or link URL, scrolling up to `scroll` times; stores it in
    /// `into` (`{into.ref}`, `{into.name}`, `{into.url}`). Not found: the run diverges.
    Find {
        into: String,
        role: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// The name must be `name` exactly (ignoring case), not just contain it: `Post`, not `Repost`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        exact: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url_contains: Option<String>,
        /// Only inside the item (an `article` or `listitem` a `find` stored): a post's link, not another's.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        within: Option<String>,
        /// Only under the heading with these words.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        under: Option<String>,
        /// Which of those that fit: 2 is the second (default: the first).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nth: Option<u32>,
        #[serde(default)]
        scroll: u32,
    },
    /// Acts on an element stored by `find`. `side_effect`: changes something outside the page (posts, buys,
    /// sends); a run stops before it unless the caller allowed side effects.
    Act {
        action: ActKind,
        /// The variable `find` stored the element in. Only a `press` can do without: its key goes where the keys go.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        target: String,
        /// `type`: the text; `select`: the option's label.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// `press`: the key.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
        /// `type`: replace the field's content.
        #[serde(default)]
        clear: bool,
        #[serde(default)]
        side_effect: bool,
    },
    /// Reads the page into `into` (text, or Markdown with links). With `url`, reads that page instead, in a tab
    /// of its own that is closed afterwards: the workflow's tab stays where it is (a mailbox while signing up).
    Read {
        into: String,
        #[serde(default)]
        markdown: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        url: Option<String>,
    },
    /// Fetches data with a new request through the session (`net.send`) instead of reading the page.
    Data(Box<DataStep>),
    /// Keeps the first item of the list `from` whose `field` contains `contains` (ignoring case) in `into`. None:
    /// the run diverges.
    Pick {
        into: String,
        from: String,
        field: String,
        contains: String,
    },
    /// Pauses the run and asks the caller: a choice among `choices` (a list variable, shown by `show`), or
    /// free text. The answer goes in `into`.
    Input {
        into: String,
        question: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        choices: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        show: Option<String>,
    },
    /// Stores in `into` what `pattern` (a regular expression; `^` and `$` match at each line) matches in the text
    /// variable `from`: its first group, or the whole match without one (a code in an email). No match: the run
    /// diverges.
    Match {
        into: String,
        from: String,
        pattern: String,
    },
    /// Stores in `into` what the workflow's page holds as data, as the extract tool gives it: `kinds` among
    /// `tables`, `lists`, `forms`, `jsonld`, `meta`, `images` (default: all but images), each its own field
    /// (`{into.jsonld}`, `{into.meta}`).
    Extract {
        into: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        kinds: Vec<crate::methods::ExtractKind>,
        /// At most this many items per kind (default 50, max 500).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_items: Option<u32>,
    },
    /// Computes `into` with JavaScript kept in the step: `code` is the body of a function of `inputs` (an object whose
    /// texts are filled first: `{"data": "{page_data}"}`) that returns a JSON value (merging records, turning
    /// "1:02:03" into seconds, a count text into a number, a missing field into null). It runs alone: no page, no
    /// network, nothing of the browser's, synchronous, at most a second and 32 MB. A throw diverges the run.
    Transform {
        into: String,
        #[serde(default, skip_serializing_if = "Value::is_null")]
        inputs: Value,
        code: String,
    },
    /// Runs another of the agent's workflows (one that neither asks nor has side effects) with `params`, and
    /// stores its result in `into`: a shortcut reused inside another (`x-find-post` gives the link a quote opens).
    Run {
        workflow: String,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        params: BTreeMap<String, String>,
        into: String,
    },
    /// The run's result: a text with `{var}` references (`"{price}"`, `"{stock} {upc}"`; a lone `{var}` gives the
    /// variable as it is), or an object or list whose texts hold them (`{"stock": "{stock}", "upc": "{upc}"}`).
    Result { value: Value },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActKind {
    Click,
    Dblclick,
    Hover,
    Focus,
    Type,
    Press,
    Check,
    Uncheck,
    Select,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DataStep {
    pub into: String,
    /// Default `GET`. Another method is allowed only as `read: true` (a search or a GraphQL query).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    pub url: String,
    /// Credentials only as placeholders from `net.get`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<Header>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// The agent's word that a non-GET request only reads.
    #[serde(default)]
    pub read: bool,
    /// Dotted path of the item list in the JSON response (`data.user.timeline.items`). Empty: the response itself, a
    /// list, or one object as the one item (an oEmbed answer).
    #[serde(default)]
    pub list: String,
    /// Field name → dotted path inside an item. Only these are kept. Items without them are skipped (other kinds of
    /// entries: cursors, ads); none having them is a divergence. None given: each item is kept whole.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, String>,
    /// Fields are relative to an object nested anywhere in a list entry, and every such object counts as an item
    /// (a feed's entry may hold one post, a thread of them, or a quoted one). Identical items are kept once.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deep: bool,
    /// Pagination: the query parameter to send and the response path of the next value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<Cursor>,
    /// Stop paging once an item's `field` contains `contains`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Until>,
    /// Default 10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_pages: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cursor {
    pub param: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Until {
    pub field: String,
    pub contains: String,
}

/// A saved workflow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Workflow {
    #[serde(flatten)]
    pub spec: WorkflowSpec,
    pub version: u32,
    /// Milliseconds since the epoch.
    pub created: u64,
    #[serde(default)]
    pub runs: u32,
    #[serde(default)]
    pub divergences: u32,
    /// Runs in a row that diverged; [`SET_ASIDE`] or more sets the version aside.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub streak: u32,
    /// How long the agent took to do the task by hand before `workflow.learn` (its first action to the call).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learn_ms: Option<u64>,
    /// Time the finished runs saved against `learn_ms`, summed.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub saved_ms: u64,
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

/// Divergences in a row after which a version is set aside: new runs use the newest version before it that isn't.
pub const SET_ASIDE: u32 = 3;

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Workflow {
    pub fn set_aside(&self) -> bool {
        self.streak >= SET_ASIDE
    }

    pub fn side_effects(&self) -> bool {
        self.spec.steps.iter().any(|s| {
            matches!(
                s,
                Step::Act {
                    side_effect: true,
                    ..
                }
            )
        })
    }
}

/// A saved workflow as `workflow.list` shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowInfo {
    pub name: String,
    pub version: u32,
    pub scope: NoteScope,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<String>,
    /// It has steps that change something outside the page: a run asks before them.
    pub side_effects: bool,
    pub runs: u32,
    pub divergences: u32,
    pub created: u64,
    /// This version diverged [`SET_ASIDE`] times in a row: runs use an earlier one (`version_in_use`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub set_aside: bool,
    /// The version new runs use, when it isn't this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_in_use: Option<u32>,
    /// From `workflow.save`: what the workflow doesn't check (see [`advice`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// The learning run by hand, and what the finished runs saved against it (see [`Workflow::saved_ms`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub learn_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub saved_ms: u64,
}

impl From<&Workflow> for WorkflowInfo {
    fn from(w: &Workflow) -> Self {
        WorkflowInfo {
            name: w.spec.name.clone(),
            version: w.version,
            scope: w.spec.scope.clone(),
            description: w.spec.description.clone(),
            params: w.spec.params.clone(),
            side_effects: w.side_effects(),
            runs: w.runs,
            divergences: w.divergences,
            created: w.created,
            set_aside: w.set_aside(),
            version_in_use: None,
            warnings: vec![],
            learn_ms: w.learn_ms,
            saved_ms: w.saved_ms,
        }
    }
}

/// What a valid spec leaves unchecked. A click or a key press that submits leads to another page state, and a run
/// that doesn't look at it goes on after a refused form (a taken name, a wrong code) instead of diverging there.
pub fn advice(spec: &WorkflowSpec) -> Vec<String> {
    let mut out = vec![];
    for (i, pair) in spec.steps.windows(2).enumerate() {
        let submits = matches!(
            pair[0],
            Step::Act {
                action: ActKind::Click | ActKind::Dblclick | ActKind::Press,
                ..
            }
        );
        let checks = matches!(pair[1], Step::Wait { .. } | Step::Find { .. });
        if submits && !checks {
            out.push(format!(
                "step {}: nothing checks the page after this {}: add a `wait` for text the next page shows (or a \
                 `find` of what comes next), so a refused form diverges here",
                i + 1,
                if let Step::Act { action: ActKind::Press, .. } = pair[0] { "key press" } else { "click" }
            ));
        }
    }
    for (i, step) in spec.steps.iter().enumerate().skip(1) {
        if matches!(step, Step::Open { .. }) {
            out.push(format!(
                "step {}: a second `open` moves the workflow to a new tab, and the steps after it act there; to \
                 read another page and stay on this one, use `read` with `url`",
                i + 1
            ));
        }
    }
    if let Some(Step::Act {
        action: ActKind::Click | ActKind::Dblclick | ActKind::Press,
        ..
    }) = spec.steps.last()
    {
        out.push(format!(
            "step {}: the workflow ends with a click: add a `wait` for the confirmation the page shows",
            spec.steps.len()
        ));
    }
    out
}

/// Why a spec can't be saved, or `None`. Secrets are checked by the browser, which knows them.
pub fn validate(spec: &WorkflowSpec) -> Option<String> {
    let ident = |s: &str| {
        !s.is_empty()
            && s.len() <= 64
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    if !ident(&spec.name) {
        return Some("name: 1–64 letters, digits, `-` or `_`".into());
    }
    if spec.steps.is_empty() || spec.steps.len() > MAX_STEPS {
        return Some(format!("1–{MAX_STEPS} steps"));
    }
    if spec.expect.as_ref().is_some_and(|e| e.len() > MAX_EXPECT) {
        return Some(format!("expect: at most {MAX_EXPECT} characters"));
    }
    if let Some(p) = spec.params.iter().find(|p| !ident(p)) {
        return Some(format!("parameter `{p}`: letters, digits, `-` or `_`"));
    }
    let mut texts = serde_json::to_value(spec).ok()?;
    // A transform's code has its own limit (`MAX_CODE`).
    if let Some(steps) = texts.get_mut("steps").and_then(Value::as_array_mut) {
        for s in steps {
            if let Some(o) = s.as_object_mut() {
                o.remove("code");
            }
        }
    }
    if long_text(&texts) {
        return Some(format!("a text field is longer than {MAX_TEXT} characters"));
    }
    // A parameter no step uses: a run would ignore its value and still say `done` (an agent's sign-up workflow kept
    // the default plan whatever plan it was given).
    let used = serde_json::to_string(&spec.steps).unwrap_or_default();
    if let Some(p) = spec
        .params
        .iter()
        .find(|p| !used.contains(&format!("{{{p}}}")) && !used.contains(&format!("{{{p}.")))
    {
        return Some(format!(
            "parameter `{p}` isn't used by any step: a run would ignore it. Add the step that uses it (e.g. a \
             `find` named `{{{p}}}` and its `act`; the draft has only what you did, not a default you left as \
             it was). Remove it only if the task never depends on it"
        ));
    }
    let mut known: Vec<&str> = spec.params.iter().map(String::as_str).collect();
    for (i, step) in spec.steps.iter().enumerate() {
        if let Some(r) = unknown_reference(step, &known) {
            return Some(format!(
                "step {}: `{r}` isn't a parameter or a variable of an earlier step (write a field as                  `{{name.field}}`, a list's first item as `{{name.0}}`)",
                i + 1
            ));
        }
        let bad = match step {
            Step::Find { into, .. }
            | Step::Read { into, .. }
            | Step::Input { into, .. }
            | Step::Pick { into, .. }
            | Step::Match { into, .. }
            | Step::Extract { into, .. }
            | Step::Transform { into, .. }
            | Step::Run { into, .. }
                if !ident(into) =>
            {
                Some("`into`: letters, digits, `-` or `_`")
            }
            Step::Data(d) if !ident(&d.into) => Some("`into`: letters, digits, `-` or `_`"),
            Step::Data(d)
                if d.body
                    .as_deref()
                    .and_then(graphql_operation)
                    .is_some_and(|op| op != "query") =>
            {
                Some(
                    "a GraphQL mutation or subscription changes state: it can't be a data step (do it with an `act` \
                     step marked `side_effect`)",
                )
            }
            Step::Data(d)
                if d.method
                    .as_deref()
                    .is_some_and(|m| !m.eq_ignore_ascii_case("GET"))
                    && !d.read
                    && d.body.as_deref().and_then(graphql_operation) != Some("query") =>
            {
                Some(
                    "a non-GET data request must be marked `read: true` (or be an `act` step with `side_effect`)",
                )
            }
            Step::Data(d) if !(d.url.starts_with("https://") || d.url.starts_with("http://")) => {
                Some("data `url`: http(s) only")
            }
            Step::Transform { code, .. } if code.trim().is_empty() => {
                Some("`transform` needs `code`")
            }
            Step::Transform { code, .. } if code.chars().count() > MAX_CODE => {
                Some("`transform` `code`: at most 30 000 characters")
            }
            Step::Extract {
                max_items: Some(n), ..
            } if *n == 0 || *n > 500 => Some("`extract` `max_items`: 1–500"),
            Step::Find { nth: Some(0), .. } => Some("`find` `nth` counts from 1"),
            Step::Act { action, target, .. } if target.is_empty() && *action != ActKind::Press => {
                Some("an `act` needs a `target`: the variable of a `find` before it")
            }
            Step::Act {
                action: ActKind::Type,
                text: None,
                ..
            } => Some("`type` needs `text`"),
            Step::Act {
                action: ActKind::Press,
                key: None,
                ..
            } => Some("`press` needs `key`"),
            Step::Act {
                action: ActKind::Select,
                text: None,
                ..
            } => Some("`select` needs `text`: the option's label"),
            Step::Match { pattern, .. } if pattern.is_empty() => Some("`match` needs a `pattern`"),
            Step::Run { workflow, .. } if !ident(workflow) => Some("`run` needs a workflow's name"),
            _ => None,
        };
        if let Some(b) = bad {
            return Some(format!("step {}: {b}", i + 1));
        }
        let into = match step {
            Step::Find { into, .. }
            | Step::Read { into, .. }
            | Step::Input { into, .. }
            | Step::Pick { into, .. }
            | Step::Match { into, .. }
            | Step::Extract { into, .. }
            | Step::Transform { into, .. }
            | Step::Run { into, .. } => Some(into),
            Step::Data(d) => Some(&d.into),
            _ => None,
        };
        if let Some(into) = into.filter(|n| spec.params.contains(n)) {
            return Some(format!(
                "step {}: `into` `{into}` would replace the parameter `{into}`: name the variable otherwise",
                i + 1
            ));
        }
        match step {
            Step::Find { into, .. }
            | Step::Read { into, .. }
            | Step::Input { into, .. }
            | Step::Pick { into, .. }
            | Step::Match { into, .. }
            | Step::Extract { into, .. }
            | Step::Transform { into, .. }
            | Step::Run { into, .. } => known.push(into),
            Step::Data(d) => known.push(&d.into),
            _ => {}
        }
    }
    None
}

/// The first template reference (`{…}` that looks like one, not JSON) or variable name of `step` that names none of
/// `known`.
fn unknown_reference(step: &Step, known: &[&str]) -> Option<String> {
    let names: Vec<&str> = match step {
        Step::Act { target, .. } if !target.is_empty() => vec![target],
        Step::Find {
            within: Some(w), ..
        } => vec![w],
        Step::Pick { from, .. } | Step::Match { from, .. } => vec![from],
        Step::Input {
            choices: Some(c), ..
        } => vec![c],
        _ => vec![],
    };
    if let Some(n) = names.into_iter().find(|n| !known.contains(n)) {
        return Some(n.to_string());
    }
    let mut texts = vec![];
    let mut v = serde_json::to_value(step).ok()?;
    if let Value::Object(o) = &mut v {
        // Paths into a response, not templates.
        o.remove("list");
        o.remove("fields");
        o.remove("cursor");
        // A regular expression's `{n}` / `{n,m}` aren't references either, nor a transform's code (it reads
        // `inputs`).
        o.remove("pattern");
        o.remove("code");
    }
    strings(&v, &mut texts);
    let looks_like = |r: &str| {
        !r.is_empty()
            && r.chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-.[]".contains(c))
    };
    for t in texts {
        let mut rest = t.as_str();
        while let Some(open) = rest.find('{') {
            let after = &rest[open + 1..];
            let Some(close) = after.find(['{', '}']) else {
                break;
            };
            let inner = &after[..close];
            if after[close..].starts_with('}') && looks_like(inner) {
                let head = inner.split('.').next().unwrap_or_default();
                if inner.contains(['[', ']']) || !known.contains(&head) {
                    return Some(format!("{{{inner}}}"));
                }
            }
            rest = &after[close..];
        }
    }
    None
}

fn strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(o) => o.values().for_each(|x| strings(x, out)),
        _ => {}
    }
}

fn long_text(v: &Value) -> bool {
    match v {
        Value::String(s) => s.chars().count() > MAX_TEXT,
        Value::Array(a) => a.iter().any(long_text),
        Value::Object(o) => o.values().any(long_text),
        _ => false,
    }
}

/// The state a paused run resumes from (returned by `workflow.run`, passed back unchanged).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RunState {
    pub version: u32,
    /// Identifies the run: it can be resumed from where it stopped, never from a step it already went past, so a
    /// step (a side effect) never runs twice.
    #[serde(default)]
    pub run: String,
    /// The step to run next (0-based).
    pub step: usize,
    /// Variables so far (parameters included).
    pub vars: BTreeMap<String, Value>,
    /// The workflow's tab, once opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<crate::types::PageId>,
    /// Where the workflow opened or navigated its tab (`scheme://host[:port]`, after redirects): a page that moved
    /// elsewhere ends the run as `diverged` before a step acts or reads there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Steps with a side effect this run already did (0-based).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub side_effects: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RunOutcome {
    Done {
        result: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<crate::types::PageId>,
        /// In a spawned run: each page or data request the item made (`kind`, `url`, `status`, `title`), for its
        /// expectations.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        trace: Vec<Value>,
    },
    /// An `input` step, or a step with a side effect the caller hasn't allowed: answer with `workflow.run` and
    /// `resume` (for a side effect, `allow_side_effects: true`).
    NeedsInput {
        step: usize,
        question: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        choices: Option<Vec<Value>>,
        state: RunState,
    },
    /// The site no longer matches what the workflow learned: continue by hand from `step`, then save a new version.
    Diverged {
        step: usize,
        reason: String,
        /// Steps with a side effect that already ran (0-based): what they did (an account, a post) exists, so
        /// running the workflow again would do it twice. Continue by hand from `step` instead.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        side_effects_done: Vec<usize>,
        state: RunState,
    },
    /// A step with a side effect started but wasn't seen to finish (the browser stopped, or the step failed while
    /// acting): what it does may or may not have happened. Check (`how_to_check`); if it happened, resume with
    /// `it_happened: true`; if not, do it by hand. It is never run again on its own.
    UnknownOutcome {
        step: usize,
        /// The step, as the workflow describes it.
        what: String,
        how_to_check: String,
        state: RunState,
    },
}

// ── workflow++: the remaining items of a task, run in the background ─────────────────────────────

/// One of the agent's own items, done by hand before it spawned the run: its parameters and the result it got.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DoneItem {
    pub params: BTreeMap<String, Value>,
    pub result: Value,
}

/// `workflow.spawn`: a workflow (a draft, or a saved one by name) for the remaining items of a task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpawnParams {
    /// A draft, as `workflow.save` takes it; not saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<WorkflowSpec>,
    /// Or one of the caller's saved workflows (its version in use).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The remaining items: each one's parameters.
    pub items: Vec<BTreeMap<String, Value>>,
    /// The items the caller already did by hand, with what it got: run again first and compared, before the rest. A
    /// draft needs 2.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub done: Vec<DoneItem>,
    /// Tabs at once (default and most: the user's setting, 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tabs: Option<u32>,
    /// Least time between requests to one origin, ms (default and least: the user's setting, 300; most 10 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_ms: Option<u64>,
}

/// The state of a spawned run, or of one of its items.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BatchState {
    Queued,
    Running,
    /// Agent control was turned off, or the caller paused it: `workflow.resume` goes on.
    Paused,
    /// It waits for the caller (a site that refuses, a check that asks): `workflow.resume` goes on.
    NeedsInput,
    Done,
    /// An item didn't match what the workflow expects: no new items start; the finished ones stay. `workflow.resume`
    /// hands that item back (`skipped`) and goes on.
    Diverged,
    Failed,
    Cancelled,
    /// An item handed back to the caller after it diverged or failed (`workflow.resume`): the caller does it by hand.
    Skipped,
    /// The browser stopped while it ran: `workflow.resume` goes on (an item that was running runs again).
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BatchItem {
    /// Its place in `items` (0-based).
    pub index: usize,
    pub state: BatchState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// Why it diverged or failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// A diverged item's tab, kept for the caller to look at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<crate::types::PageId>,
}

/// `workflow.status`: a spawned run's state, and its items that changed since `cursor`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BatchStatus {
    pub run: String,
    pub state: BatchState,
    pub total: usize,
    pub done: usize,
    /// Items changed since the cursor asked for (all of them without one).
    pub items: Vec<BatchItem>,
    /// Pass it back to get only what changes after this answer.
    pub cursor: u64,
}

/// One line per step, for a person or an agent to review: `1. find button "Post" → post`.
pub fn describe(spec: &WorkflowSpec) -> Vec<String> {
    spec.steps
        .iter()
        .enumerate()
        .map(|(i, step)| format!("{}. {}", i + 1, describe_step(step)))
        .collect()
}

pub fn describe_step(step: &Step) -> String {
    let q = |s: &str| format!("\"{s}\"");
    match step {
        Step::Open { url } => format!("open {url}"),
        Step::Navigate { url } => format!("go to {url}"),
        Step::Wait { text, .. } => format!("wait for {}", q(text)),
        Step::Find {
            into,
            role,
            name,
            exact,
            url_contains,
            within,
            under,
            nth,
            scroll,
        } => {
            let mut s = format!("find {role}");
            if let Some(n) = name {
                s += &format!(" {}{}", if *exact { "named exactly " } else { "" }, q(n));
            }
            if let Some(u) = url_contains {
                s += &format!(" linking to {}", q(u));
            }
            if let Some(w) = within {
                s += &format!(" inside {w}");
            }
            if let Some(h) = under {
                s += &format!(" under {}", q(h));
            }
            if let Some(n) = nth {
                s += &format!(" (number {n} of them)");
            }
            if *scroll > 0 {
                s += &format!(" (scrolling up to {scroll} times)");
            }
            format!("{s} → {into}")
        }
        Step::Act {
            action,
            target,
            text,
            key,
            side_effect,
            ..
        } => {
            let what = match action {
                ActKind::Click => format!("click {target}"),
                ActKind::Dblclick => format!("double-click {target}"),
                ActKind::Hover => format!("point at {target}"),
                ActKind::Focus => format!("focus {target}"),
                ActKind::Type => format!("type {} into {target}", q(text.as_deref().unwrap_or(""))),
                ActKind::Press if target.is_empty() => {
                    format!("press {}", key.as_deref().unwrap_or(""))
                }
                ActKind::Press => format!("press {} on {target}", key.as_deref().unwrap_or("")),
                ActKind::Check => format!("check {target}"),
                ActKind::Uncheck => format!("uncheck {target}"),
                ActKind::Select => {
                    format!("select {} in {target}", q(text.as_deref().unwrap_or("")))
                }
            };
            if *side_effect {
                format!("{what} [side effect: asks first]")
            } else {
                what
            }
        }
        Step::Read { into, url, .. } => match url {
            Some(u) => format!("read {u} → {into}"),
            None => format!("read the page → {into}"),
        },
        Step::Data(d) => {
            let mut s = format!(
                "fetch {} {} (items at {}: {})",
                d.method.as_deref().unwrap_or("GET"),
                d.url,
                if d.list.is_empty() {
                    "the top"
                } else {
                    &d.list
                },
                d.fields.keys().cloned().collect::<Vec<_>>().join(", ")
            );
            if d.cursor.is_some() {
                s += ", paging";
            }
            format!("{s} → {}", d.into)
        }
        Step::Pick {
            into,
            from,
            field,
            contains,
        } => format!(
            "pick from {from} the one whose {field} contains {} → {into}",
            q(contains)
        ),
        Step::Input {
            into,
            question,
            choices,
            ..
        } => match choices {
            Some(c) => format!("ask {} (one of {c}) → {into}", q(question)),
            None => format!("ask {} → {into}", q(question)),
        },
        Step::Match {
            into,
            from,
            pattern,
        } => format!("match {} in {from} → {into}", q(pattern)),
        Step::Run { workflow, into, .. } => format!("run workflow {workflow} → {into}"),
        Step::Extract { into, kinds, .. } => {
            let kinds = serde_json::to_value(kinds).unwrap_or_default();
            match kinds.as_array().filter(|k| !k.is_empty()) {
                Some(k) => format!(
                    "extract {} → {into}",
                    k.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                None => format!("extract the page's data → {into}"),
            }
        }
        Step::Transform { into, inputs, code } => format!(
            "transform {} with {} characters of code → {into}",
            if inputs.is_null() {
                "nothing".to_string()
            } else {
                inputs.to_string()
            },
            code.chars().count()
        ),
        // A text as it is written, anything else as JSON.
        Step::Result { value } => match value {
            Value::String(text) => format!("result {text}"),
            other => format!("result {other}"),
        },
    }
}

/// The difference between two step lists as `- old` / `+ new` lines (unchanged steps left out).
pub fn diff(old: &[String], new: &[String]) -> Vec<String> {
    // Compared without the step numbers, which shift when a step is added.
    let strip = |l: &String| l.split_once(". ").map_or(l.clone(), |(_, r)| r.to_string());
    let a: Vec<String> = old.iter().map(strip).collect();
    let b: Vec<String> = new.iter().map(strip).collect();
    let mut lcs = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, vec![]);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
        } else if j < b.len() && (i == a.len() || lcs[i][j + 1] >= lcs[i + 1][j]) {
            out.push(format!("+ {}", new[j]));
            j += 1;
        } else {
            out.push(format!("- {}", old[i]));
            i += 1;
        }
    }
    out
}

/// Parameters found by comparing two runs of a task (the saved version and a new draft with the same steps):
/// constants that differ between them become parameters in `draft`. Returns `(parameter, saved value, new
/// value)` for each. Drafts with other steps are left alone.
pub fn infer_params(
    saved: &WorkflowSpec,
    draft: &mut WorkflowSpec,
) -> Vec<(String, String, String)> {
    let same_shape = saved.steps.len() == draft.steps.len()
        && saved
            .steps
            .iter()
            .zip(&draft.steps)
            .all(|(a, b)| std::mem::discriminant(a) == std::mem::discriminant(b));
    if !same_shape {
        return vec![];
    }
    let mut found = vec![];
    let mut taken: Vec<String> = draft.params.clone();
    let fresh = |base: &str, taken: &mut Vec<String>| {
        let base: String = base
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect::<String>()
            .trim_matches('_')
            .to_string();
        let base = if base.is_empty() {
            "value".to_string()
        } else {
            base
        };
        let mut name = base.clone();
        let mut n = 2;
        while taken.contains(&name) {
            name = format!("{base}_{n}");
            n += 1;
        }
        taken.push(name.clone());
        name
    };
    for (old, new) in saved.steps.iter().zip(draft.steps.iter_mut()) {
        let fields: Vec<(&str, &mut String, &str)> = match (old, new) {
            (Step::Open { url: a }, Step::Open { url: b })
            | (Step::Navigate { url: a }, Step::Navigate { url: b }) => {
                vec![(a.as_str(), b, "url")]
            }
            (Step::Wait { text: a, .. }, Step::Wait { text: b, .. }) => {
                vec![(a.as_str(), b, "text")]
            }
            (Step::Find { name: Some(a), .. }, Step::Find { name: Some(b), .. }) => {
                vec![(a.as_str(), b, "name")]
            }
            (Step::Act { text: Some(a), .. }, Step::Act { text: Some(b), .. }) => {
                vec![(a.as_str(), b, "text")]
            }
            (Step::Pick { contains: a, .. }, Step::Pick { contains: b, .. }) => {
                vec![(a.as_str(), b, "match")]
            }
            _ => vec![],
        };
        for (a, b, hint) in fields {
            if a == b.as_str() || a.contains('{') || b.contains('{') {
                continue;
            }
            if hint == "url" {
                // Only the part that differs: a path segment or a query value.
                let split = |u: &str| -> Vec<String> {
                    let mut parts = vec![];
                    let mut cur = String::new();
                    for c in u.chars() {
                        if "/?&=".contains(c) {
                            parts.push(std::mem::take(&mut cur));
                            parts.push(c.to_string());
                        } else {
                            cur.push(c);
                        }
                    }
                    parts.push(cur);
                    parts
                };
                let (pa, mut pb) = (split(a), split(b));
                let diffs: Vec<usize> = (0..pa.len().min(pb.len()))
                    .filter(|&i| pa[i] != pb[i])
                    .collect();
                if pa.len() == pb.len() && diffs.len() == 1 {
                    let i = diffs[0];
                    // Named by what comes before it: a query value by its key, a path segment by the segment before.
                    let key = if i >= 2 {
                        pb[i - 2].clone()
                    } else {
                        "value".into()
                    };
                    let name = fresh(&key, &mut taken);
                    found.push((name.clone(), pa[i].clone(), pb[i].clone()));
                    pb[i] = format!("{{{name}}}");
                    *b = pb.concat();
                }
                continue;
            }
            // A value already found (the search term in a heading): the same parameter, in place.
            if let Some((name, _, new)) = found.iter().find(|(_, old, new)| {
                a.contains(old.as_str()) && b.contains(new.as_str()) && a.replace(old, new) == *b
            }) {
                *b = b.replace(new.as_str(), &format!("{{{name}}}"));
                continue;
            }
            let name = fresh(hint, &mut taken);
            found.push((name.clone(), a.to_string(), b.clone()));
            *b = format!("{{{name}}}");
        }
    }
    for (name, _, _) in &found {
        draft.params.push(name.clone());
    }
    found
}

/// The operation type of a GraphQL request body (`{"query": "…"}`, or a batch of them): `query`, `mutation` or
/// `subscription`; a batch counts as its most dangerous one. `None` when it isn't GraphQL or the type can't be
/// told (a persisted query sent by its hash only).
pub fn graphql_operation(body: &str) -> Option<&'static str> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    let ops: Vec<&serde_json::Value> = match &v {
        serde_json::Value::Array(a) => a.iter().collect(),
        other => vec![other],
    };
    let mut worst: Option<&'static str> = None;
    for op in ops {
        let text = op.get("query")?.as_str()?;
        // Skip comments and whitespace; `{` alone is the query shorthand.
        let first = text
            .lines()
            .map(|l| l.split('#').next().unwrap_or_default())
            .collect::<Vec<_>>()
            .join(" ");
        let kind = match first.trim_start() {
            t if t.starts_with('{') => "query",
            t if t.starts_with("query") => "query",
            t if t.starts_with("mutation") => "mutation",
            t if t.starts_with("subscription") => "subscription",
            _ => return None,
        };
        worst = match (worst, kind) {
            (Some("mutation"), _) | (_, "mutation") => Some("mutation"),
            (Some("subscription"), _) | (_, "subscription") => Some("subscription"),
            _ => Some("query"),
        };
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(steps: Vec<Step>) -> WorkflowSpec {
        WorkflowSpec {
            name: "find-post".into(),
            scope: NoteScope::Origin("feed.test".into()),
            description: String::new(),
            params: vec!["user".into()],
            steps,
            expect: None,
        }
    }

    #[test]
    fn steps_round_trip_as_tagged_json() {
        let s = spec(vec![
            Step::Open {
                url: "https://feed.test/{user}".into(),
            },
            Step::Data(Box::new(DataStep {
                into: "posts".into(),
                method: None,
                url: "https://feed.test/api/{user}".into(),
                headers: vec![],
                body: None,
                read: false,
                list: "data.items".into(),
                fields: BTreeMap::from([("text".into(), "text".into())]),
                cursor: None,
                until: None,
                max_pages: None,
                deep: false,
            })),
            Step::Result {
                value: "{posts}".into(),
            },
        ]);
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["steps"][0]["kind"], "open");
        assert_eq!(v["steps"][1]["kind"], "data");
        assert_eq!(serde_json::from_value::<WorkflowSpec>(v).unwrap(), s);
        assert_eq!(validate(&s), None);
    }

    #[test]
    fn a_result_may_be_an_object_of_values() {
        let s = spec(vec![
            Step::Open {
                url: "https://feed.test/{user}".into(),
            },
            Step::Read {
                into: "t".into(),
                markdown: true,
                url: None,
            },
            Step::Result {
                value: serde_json::json!({"who": "{user}", "page": "{t}", "tags": ["{user}"]}),
            },
        ]);
        assert_eq!(validate(&s), None);
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["steps"][2]["value"]["who"], "{user}");
        assert_eq!(serde_json::from_value::<WorkflowSpec>(v).unwrap(), s);
        assert!(
            describe_step(&s.steps[2]).starts_with("result {"),
            "{}",
            describe_step(&s.steps[2])
        );
        // A reference to nothing is still caught inside an object.
        let mut bad = s.clone();
        bad.steps[2] = Step::Result {
            value: serde_json::json!({"who": "{nobody}"}),
        };
        assert!(validate(&bad).is_some());
    }

    #[test]
    fn invalid_specs_are_refused() {
        assert!(validate(&spec(vec![])).is_some());
        let post = Step::Data(Box::new(DataStep {
            into: "x".into(),
            method: Some("POST".into()),
            url: "https://feed.test/api/{user}".into(),
            headers: vec![],
            body: None,
            read: false,
            list: "items".into(),
            fields: BTreeMap::from([("t".into(), "t".into())]),
            cursor: None,
            until: None,
            max_pages: None,
            deep: false,
        }));
        assert!(
            validate(&spec(vec![post.clone()]))
                .unwrap()
                .contains("read: true")
        );
        // GraphQL: a query reads without being marked; a mutation never is a data step.
        let graphql = |body: &str, read: bool| {
            let Step::Data(mut d) = post.clone() else {
                unreachable!()
            };
            d.body = Some(body.into());
            d.read = read;
            validate(&spec(vec![Step::Data(d)]))
        };
        assert_eq!(
            graphql(r#"{"query": "query Feed { posts { id } }"}"#, false),
            None
        );
        assert_eq!(
            graphql(r##"{"query": "# feed\n{ posts { id } }"}"##, false),
            None
        );
        assert!(
            graphql(r#"{"query": "mutation Like { like(id: 1) }"}"#, true)
                .unwrap()
                .contains("GraphQL")
        );
        assert!(graphql(r#"[{"query": "{ a }"}, {"query": "mutation { b }"}]"#, true).is_some());
        assert_eq!(
            graphql_operation(r#"{"extensions": {"persistedQuery": {}}}"#),
            None
        );
        // Review: one line per step, and a diff that ignores renumbering.
        let lines = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            diff(
                &lines(&["1. open a", "2. click b"]),
                &lines(&["1. open a", "2. wait for \"x\"", "3. click b"])
            ),
            ["+ 2. wait for \"x\""]
        );
        assert_eq!(
            diff(&lines(&["1. open a"]), &lines(&["1. open b"])),
            ["+ 1. open b", "- 1. open a"]
        );
        // Two runs of a search, with different terms: the term becomes a parameter, only that part of the URL.
        let run = |term: &str| {
            spec(vec![
                Step::Open {
                    url: format!("https://crates.io/search?q={term}&page=1"),
                },
                Step::Wait {
                    text: format!("results for {term}"),
                    timeout_ms: None,
                },
                Step::Result { value: "ok".into() },
            ])
        };
        let mut second = run("tokio");
        let found = infer_params(&run("serde"), &mut second);
        assert_eq!(found.len(), 1, "{found:?}");
        let Step::Wait { text, .. } = &second.steps[1] else {
            unreachable!()
        };
        assert_eq!(text, "results for {q}");
        let Step::Open { url } = &second.steps[0] else {
            unreachable!()
        };
        assert_eq!(url, "https://crates.io/search?q={q}&page=1");
        assert!(second.params.contains(&"q".to_string()));
        let long = Step::Wait {
            text: "x".repeat(MAX_TEXT + 1),
            timeout_ms: None,
        };
        assert!(validate(&spec(vec![long])).is_some());
        let mut bad = spec(vec![Step::Result { value: "1".into() }]);
        bad.name = "no spaces".into();
        assert!(validate(&bad).is_some());
        assert!(
            serde_json::from_str::<WorkflowSpec>(
                r#"{"name":"a","scope":{"origin":"a.test"},"steps":[{"kind":"eval","js":"1"}]}"#
            )
            .is_err(),
            "no step runs code"
        );
    }

    #[test]
    fn references_must_name_a_parameter_or_an_earlier_variable() {
        let data = |into: &str, body: Option<&str>| {
            Step::Data(Box::new(DataStep {
                into: into.into(),
                method: None,
                url: "https://feed.test/api/{user}".into(),
                headers: vec![],
                body: body.map(Into::into),
                read: false,
                list: "items".into(),
                fields: BTreeMap::from([("text".into(), "legacy.text".into())]),
                cursor: None,
                until: None,
                max_pages: None,
                deep: false,
            }))
        };
        let pick = Step::Pick {
            into: "post".into(),
            from: "posts".into(),
            field: "text".into(),
            contains: "{user}".into(),
        };
        let ok = spec(vec![
            data("posts", Some(r#"{"query":{"user":"{user}"},"vars":{}}"#)),
            pick.clone(),
            Step::Result {
                value: "https://feed.test/{user}/{post.id} {posts.0.text}".into(),
            },
        ]);
        assert_eq!(validate(&ok), None, "JSON braces aren't references");
        let indexed = spec(vec![
            data("posts", None),
            Step::Result {
                value: "https://feed.test/{posts[0].id}".into(),
            },
        ]);
        assert!(validate(&indexed).unwrap().contains("{posts[0].id}"));
        let later = spec(vec![pick, data("posts", None)]);
        assert!(validate(&later).unwrap().contains("`posts`"));
        let shadow = spec(vec![
            Step::Open {
                url: "https://feed.test/{user}".into(),
            },
            Step::Read {
                into: "user".into(),
                markdown: false,
                url: None,
            },
        ]);
        assert!(
            validate(&shadow)
                .unwrap()
                .contains("would replace the parameter `user`")
        );
        let ignored = spec(vec![Step::Open {
            url: "https://feed.test/".into(),
        }]);
        assert!(
            validate(&ignored)
                .unwrap()
                .contains("parameter `user` isn't used")
        );
        let unknown = spec(vec![Step::Open {
            url: "https://feed.test/{user}/{handle}".into(),
        }]);
        assert!(validate(&unknown).unwrap().contains("{handle}"));
    }

    #[test]
    fn an_element_is_found_under_a_heading_and_by_its_number() {
        let read = |steps: Value| {
            serde_json::from_value::<Vec<Step>>(steps).map(|mut steps| {
                steps.insert(
                    0,
                    Step::Open {
                        url: "https://shop.test/{user}".into(),
                    },
                );
                spec(steps)
            })
        };
        let find = serde_json::json!({"kind": "find", "into": "edit", "role": "button", "name": "Edit",
                                      "under": "Billing", "nth": 2});
        let ok = read(serde_json::json!([
            find,
            {"kind": "act", "action": "hover", "target": "edit"},
            {"kind": "act", "action": "press", "key": "Escape"},
        ]))
        .unwrap();
        assert_eq!(validate(&ok), None);
        assert_eq!(
            describe(&ok)[1..],
            [
                r#"2. find button "Edit" under "Billing" (number 2 of them) → edit"#,
                "3. point at edit",
                "4. press Escape",
            ]
        );
        let mut none = find.clone();
        none["nth"] = 0.into();
        assert!(
            validate(&read(serde_json::json!([none])).unwrap())
                .unwrap()
                .contains("counts from 1")
        );
        // Only a key can go without naming an element.
        let click = read(serde_json::json!([{"kind": "act", "action": "click"}])).unwrap();
        assert!(
            validate(&click).unwrap().contains("needs a `target`"),
            "{:?}",
            validate(&click)
        );
    }
}
