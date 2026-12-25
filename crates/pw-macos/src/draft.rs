//! What was done on a page, as steps that do it again: from the journal, for a workflow's draft (`workflow.learn`), a
//! test or a program (`journal.export`), and from the user's own recording.
//!
//! An element is found again by what the page said of it right before the action (`descOf` in control.js): its role and
//! its name, and, where others have the same, the item it is in, the heading over it and which one it is. What was typed
//! isn't kept: it becomes one of the caller's inputs, or is given when it is done again. What no step can do is named
//! at its place (`Line::Left`), never left out silently.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use pw_protocol::types::Event;
use pw_protocol::workflow::{ActKind, Step};

use super::*;
use crate::export::{self, Line};

type Inputs = BTreeMap<String, String>;

/// How far one `scroll` of a `find` goes, and how many of them it makes at most.
const SCREEN: f64 = 600.0;
const MOST_SCROLLS: u32 = 10;
/// How far an item (a post in a feed) is looked for down the page.
const ITEM_SCROLLS: u32 = 5;

/// Who does it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum For {
    /// A test or a program, the same way.
    Code,
    /// The agent, as a workflow: each run asks for what the agent decided (D-36).
    Agent,
    /// The user, as a workflow: what the agent decided is filled in before a run.
    User,
}

pub(super) struct Draft {
    /// The address it was opened at, or had when the agent began on it.
    pub opened: Option<String>,
    /// The steps open the page themselves (its address came from another workflow's result).
    pub own_open: bool,
    /// The first entry of it, and when that began (ms).
    first: Option<u64>,
    pub since: Option<u64>,
    pub lines: Vec<Line>,
    /// Parameters for typed text that is none of the inputs, with the text where it is known (a recording).
    pub params: Vec<(String, Option<String>)>,
    pub notes: Vec<String>,
    /// Entries were lost: steps may be missing.
    pub gap: bool,
    /// How many other tabs were used meanwhile.
    pub tabs: usize,
}

impl Draft {
    /// The steps alone, for a workflow; what isn't one goes into the notes.
    pub fn into_steps(mut self) -> (Vec<Step>, Vec<String>) {
        let mut steps = vec![];
        for line in self.lines {
            match line {
                Line::Step(step) => steps.push(step),
                Line::Secret { target, into, .. } => {
                    // Nothing is done with it: it isn't looked for.
                    steps.pop_if(|s| matches!(s, Step::Find { into, .. } if *into == target));
                    self.notes.push(format!(
                        "left out: what was filled into \"{into}\" is a secret. A run does that part by hand, or \
                         signs in before it"
                    ));
                }
                Line::Left(what) => self
                    .notes
                    .push(format!("left out, since no step does it yet: {what}")),
            }
        }
        (steps, self.notes)
    }
}

/// What typed text was.
enum Typed {
    /// One of the caller's inputs, by its name.
    Input(String),
    /// A recording's.
    Text(String),
    /// None: the field was emptied.
    Nothing,
    /// Not kept.
    Unknown,
}

/// One thing that was done.
struct Did {
    method: String,
    params: Value,
    /// The element, as the page named it.
    el: Value,
    /// Where the page was afterwards, for a step that took it elsewhere.
    url: Option<String>,
    typed: Typed,
}

impl Did {
    fn types(&self) -> bool {
        matches!(self.method.as_str(), "act.type" | "act.fill")
    }

    /// Its text takes the place of what the field held.
    fn replaces(&self) -> bool {
        self.method == "act.fill" || self.params["clear"] == true
    }

    /// The element, by which two steps are on the same one.
    fn at(&self) -> String {
        json!([self.el["ref"], self.el["role"], self.el["name"]]).to_string()
    }
}

/// `since_ts`: only what was done from then on (a repair: by hand, after a run diverged).
pub(super) fn from_journal(
    agent: &AgentId,
    page: &PageId,
    inputs: &Inputs,
    since_ts: Option<u64>,
    goal: For,
) -> Draft {
    let mut entries = vec![];
    let mut since = crate::journal::before_launch();
    // Entries were lost (size or age limits, a full disk): steps may be missing.
    let mut gap = false;
    loop {
        match crate::journal::query(&agent.0, since, Some(page), None, since_ts, 1000) {
            Ok(q) => {
                gap |= !q.complete;
                // A short answer is the last one (`complete` says nothing was lost, not that nothing is left).
                let done = q.entries.len() < 1000;
                since = q.next;
                entries.extend(q.entries);
                if done {
                    break;
                }
            }
            Err(e) => {
                let mut draft = Drafting::new(inputs, goal, None).out;
                draft.notes.push(format!(
                    "the journal couldn't be read ({e}): nothing you did on the page is in this draft"
                ));
                return draft;
            }
        }
    }
    let mut out = from_entries(agent, &entries[begins(&entries)..], inputs, goal);
    out.gap = gap;
    if gap {
        out.notes.insert(
            0,
            "the journal lost entries of this page (its size or age limit, or a full disk): steps may be missing; \
             check them against what you did"
                .into(),
        );
    }
    // Other tabs used meanwhile (a mailbox): what was done there isn't in it.
    if let Some(first) = out.first {
        let meanwhile =
            crate::journal::query(&agent.0, first, None, Some("action.done"), None, 1000)
                .map(|o| o.entries)
                .unwrap_or_default();
        let others = opened_beside(&meanwhile, page);
        out.tabs = others.len();
        out.notes.extend(others.into_iter().map(|u| {
            let advice = if goal == For::Agent {
                ". To take something from it (a code in an email), add a `read` with `url` (it reads that page in a tab \
                 of its own; a second `open` would move the workflow there) and a `match`"
            } else {
                ""
            };
            format!("you also used another tab ({u}): its steps aren't in the draft{advice}")
        }));
    }
    out
}

/// The addresses of the other tabs the agent opened, of these entries.
fn opened_beside(entries: &[Event], page: &PageId) -> BTreeSet<String> {
    entries
        .iter()
        .filter(|e| e.kind == "action.done" && e.data["method"] == "page.open")
        .filter(|e| e.page.as_ref() != Some(page))
        .filter_map(|e| e.data["url"].as_str().map(str::to_owned))
        .collect()
}

/// `work`: the entries of one page, in order.
fn from_entries(agent: &AgentId, work: &[Event], inputs: &Inputs, goal: For) -> Draft {
    let mut drafting = Drafting::new(inputs, goal, Some(agent));
    drafting.out.first = work.first().map(|e| e.seq);
    drafting.out.since = work.first().map(began);
    // Typed text is matched to the inputs through the keyed digests; the journal keeps only how long it was.
    let typed = |action: String, kept: &Value| {
        if kept.as_str() == Some(&redacted("")) {
            return Typed::Nothing;
        }
        inputs
            .iter()
            .find(|(_, v)| typed_was(agent, &ActionId(action.clone()), v))
            .map_or(Typed::Unknown, |(k, _)| Typed::Input(k.clone()))
    };
    let mut dids: Vec<Did> = work.iter().flat_map(|e| dids_of(e, &typed)).collect();
    let opened = work
        .first()
        .filter(|e| e.data["method"] == "page.open" && words(&e.data["params"], "url").is_some());
    if let Some(e) = opened {
        drafting.opened(words(&e.data, "url"), words(&e.data["params"], "url"));
    } else if dids.first().is_some_and(|d| d.method == "page.navigate") {
        // What the page was before is none of it.
        let did = dids.remove(0);
        drafting.opened(did.url.as_deref(), words(&did.params, "url"));
    } else {
        drafting.opened(work.iter().find_map(|e| words(&e.data, "on")), None);
    }
    drafting.all(&dids);
    drafting.finish()
}

/// When what an entry tells of began: it is written when it has ended.
fn began(e: &Event) -> u64 {
    e.data["started"].as_u64().unwrap_or(e.ts)
}

/// The entry a page's work begins with: the last one that gave the agent the page (it opened the page, a page opened it,
/// the user gave it or a copy of it). A tab that came back with a session has none in this launch: the first there is.
fn begins(entries: &[Event]) -> usize {
    let given = entries.iter().rposition(|e| match e.kind.as_str() {
        "action.done" => matches!(
            e.data["method"].as_str(),
            Some("page.open" | "page.fork_request" | "page.access_request")
        ),
        kind => matches!(kind, "page.open" | "page.shared" | "tab.access_granted"),
    });
    given.unwrap_or(0)
}

/// The steps in one entry: a form is one for each field that was filled, also when a later one couldn't be.
fn dids_of(e: &Event, typed: &dyn Fn(String, &Value) -> Typed) -> Vec<Did> {
    let method = e.data["method"].as_str().unwrap_or_default();
    let params = &e.data["params"];
    let action = e.action.as_ref().map(|a| a.0.as_str()).unwrap_or_default();
    if e.kind == "tab.takeover" {
        return vec![Did {
            method: e.kind.clone(),
            params: Value::Null,
            el: Value::Null,
            url: None,
            typed: Typed::Unknown,
        }];
    }
    if method == "act.fill_form" {
        let fields = params["fields"].as_array().into_iter().flatten();
        let filled = e.data["fields_desc"].as_array().into_iter().flatten();
        return fields
            .zip(filled)
            .enumerate()
            .map(|(i, (field, el))| {
                let (method, params, typed) = if field["text"].is_string() {
                    let typed = typed(field_of(action, i), &field["text"]);
                    ("act.type", json!({ "clear": true }), typed)
                } else if field["checked"].is_boolean() {
                    let params = json!({ "checked": field["checked"] });
                    ("act.check", params, Typed::Unknown)
                } else {
                    let params = json!({ "label": field["label"] });
                    ("act.select", params, Typed::Unknown)
                };
                Did {
                    method: method.into(),
                    params,
                    el: el.clone(),
                    url: None,
                    typed,
                }
            })
            .collect();
    }
    if e.kind == "request.done" {
        return vec![Did {
            method: method.into(),
            params: params.clone(),
            el: Value::Null,
            url: None,
            typed: Typed::Unknown,
        }];
    }
    // Opening a tab, asking for one and closing it aren't done on the page.
    let on_page = !matches!(
        method,
        "page.open" | "page.fork_request" | "page.access_request" | "page.close"
    );
    if e.kind != "action.done" || !on_page {
        return vec![];
    }
    vec![Did {
        method: method.into(),
        params: params.clone(),
        el: e.data["target_desc"].clone(),
        url: e.data["url"].as_str().map(str::to_owned),
        typed: typed(
            action.into(),
            &params[if method == "act.fill" {
                "value"
            } else {
                "text"
            }],
        ),
    }]
}

/// One field of a form an action filled, for the digest of what was typed there.
pub(super) fn field_of(action: &str, i: usize) -> String {
    format!("{action}#{i}")
}

/// The words of `v`'s `key`, unless there are none.
fn words<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v[key].as_str().filter(|s| !s.is_empty())
}

/// Which one of several alike it is, from the second on.
fn number(v: &Value) -> Option<u32> {
    v["nth"].as_u64().map(|n| n as u32)
}

/// Words to look for: the longest part of them without the braces a step would read as `{name}`.
fn plain(words: &str) -> String {
    let part = words.split(['{', '}']).max_by_key(|p| p.chars().count());
    part.unwrap_or(words).trim().to_string()
}

/// `words` with the inputs in them as their parameters: the product that was searched for, in its link's name.
/// Whole words only, and none of a few letters, unless it is all there is.
fn with_inputs(inputs: &Inputs, words: &str) -> String {
    let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
    if let Some((k, _)) = inputs.iter().find(|(_, v)| !v.is_empty() && same(v, words)) {
        return format!("{{{k}}}");
    }
    let mut inputs: Vec<(&String, usize, &String)> = inputs
        .iter()
        .map(|(k, v)| (k, v.chars().count(), v))
        .filter(|(_, long, _)| *long >= 3)
        .collect();
    inputs.sort_by_key(|(_, long, _)| std::cmp::Reverse(*long));
    let ends = |c: Option<char>| !c.is_some_and(char::is_alphanumeric);
    let mut out = String::new();
    let mut rest = words;
    while let Some(c) = rest.chars().next() {
        let held = inputs.iter().find_map(|(k, long, v)| {
            let end = rest
                .char_indices()
                .nth(*long)
                .map_or(rest.len(), |(i, _)| i);
            let (part, after) = rest.split_at(end);
            let whole = ends(out.chars().next_back()) && ends(after.chars().next());
            (whole && same(part, v)).then_some((*k, after))
        });
        match held {
            Some((k, after)) => {
                out.push_str(&format!("{{{k}}}"));
                rest = after;
            }
            None => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out
}

/// The drafting, with what goes along from one step to the next.
struct Drafting<'a> {
    inputs: &'a Inputs,
    goal: For,
    /// Whose journal it is (none: a recording).
    agent: Option<&'a AgentId>,
    out: Draft,
    /// Variables and parameters so far.
    names: Vec<String>,
    /// How far down the page was scrolled since something was last looked for, in scrolls of a `find`.
    scrolled: u32,
    /// The element acted on last, and its variable.
    last: Option<(String, String)>,
    /// The fields that were typed into.
    typed_into: HashSet<String>,
    /// The items a run asks for, by role and words, and the variable with the answer.
    chosen: HashMap<(String, String), String>,
}

impl<'a> Drafting<'a> {
    fn new(inputs: &'a Inputs, goal: For, agent: Option<&'a AgentId>) -> Self {
        Self {
            inputs,
            goal,
            agent,
            out: Draft {
                opened: None,
                own_open: false,
                first: None,
                since: None,
                lines: vec![],
                params: vec![],
                notes: vec![],
                gap: false,
                tabs: 0,
            },
            names: inputs.keys().cloned().collect(),
            scrolled: 0,
            last: None,
            typed_into: HashSet::new(),
            chosen: HashMap::new(),
        }
    }

    fn step(&mut self, step: Step) {
        self.out.lines.push(Line::Step(step));
    }

    /// A variable's name from an element's (`email_textbox`; without `what`, `email`), never one that is taken.
    fn var(&mut self, label: &str, what: &str) -> String {
        let label = crate::words::plain_letters(label).to_ascii_lowercase();
        let mut words: Vec<&str> = label
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .take(4)
            .collect();
        match what {
            "" if words.is_empty() => words.push("text"),
            "" => {}
            what => words.push(what),
        }
        let base = words.join("_");
        let mut name = base.clone();
        let mut n = 2;
        while self.names.contains(&name) {
            name = format!("{base}_{n}");
            n += 1;
        }
        self.names.push(name.clone());
        name
    }

    /// The page was opened, or given, at `url`; `asked` is what the agent asked for.
    fn opened(&mut self, url: Option<&str>, asked: Option<&str>) {
        self.out.opened = url.or(asked).map(str::to_owned);
        // At an address another workflow gave (the post `find-post` found): that workflow runs first.
        let held = asked
            .or(url)
            .filter(|_| self.goal == For::Agent)
            .zip(self.agent)
            .and_then(|(asked, agent)| result_holding(agent, asked));
        if let Some((name, params, at)) = held {
            let params = params
                .into_iter()
                .map(|(k, v)| {
                    let v = v.as_str().map_or_else(|| v.to_string(), str::to_owned);
                    let input = self.inputs.iter().find(|(_, x)| **x == v);
                    (k, input.map_or(v, |(n, _)| format!("{{{n}}}")))
                })
                .collect();
            let into = self.var(&name, "result");
            self.step(Step::Run {
                workflow: name.clone(),
                params,
                into: into.clone(),
            });
            self.step(Step::Open {
                url: format!("{{{into}{at}}}"),
            });
            self.out.own_open = true;
            self.out.notes.push(format!(
                "the page was opened at what your workflow `{name}` gave: the draft runs it first"
            ));
        }
    }

    fn all(&mut self, dids: &[Did]) {
        for (i, did) in dids.iter().enumerate() {
            // Typed anew into the same field right away (a retry): only the last counts.
            let next = dids[i + 1..].iter().find(|n| n.method.starts_with("act."));
            if did.types() && next.is_some_and(|n| n.types() && n.replaces() && n.at() == did.at())
            {
                continue;
            }
            self.one(did);
        }
    }

    fn one(&mut self, did: &Did) {
        let params = &did.params;
        // A press that was held as one that sends, until it was confirmed.
        let held = params["confirm"].is_string();
        match did.method.as_str() {
            "page.navigate" | "page.back" | "page.forward" | "page.reload" => {
                if let Some(u) = did.url.as_deref().or(params["url"].as_str()) {
                    let url = templated(u, self.inputs);
                    self.step(Step::Navigate { url });
                }
                self.scrolled = 0;
            }
            "act.scroll" => {
                let (dx, dy) = (params["dx"].as_f64(), params["dy"].as_f64());
                if params["target"].is_null() {
                    let turns = (dy.unwrap_or(0.0).max(0.0) / SCREEN).ceil() as u32;
                    self.scrolled = (self.scrolled + turns).min(MOST_SCROLLS);
                } else if dx.unwrap_or(0.0) != 0.0 || dy.unwrap_or(0.0) != 0.0 {
                    self.left("scroll in", did);
                }
            }
            "act.type" | "act.fill" => {
                if words(&did.el, "role").is_none() {
                    return self.left("type into", did);
                }
                let first = self.typed_into.insert(did.at());
                let text = self.text(did);
                self.act(
                    ActKind::Type,
                    did,
                    Some(text),
                    first || did.replaces(),
                    held,
                );
            }
            "act.select" => {
                let label = words(params, "label").or_else(|| words(&did.el, "option"));
                let Some(label) = label else {
                    return self.left("choose in", did);
                };
                let input = self.inputs.iter().find(|(_, v)| *v == label);
                let text = input.map_or(label.to_string(), |(k, _)| format!("{{{k}}}"));
                self.act(ActKind::Select, did, Some(text), false, held);
            }
            "act.check" if params["checked"] == false => {
                self.act(ActKind::Uncheck, did, None, false, held)
            }
            "act.check" => self.act(ActKind::Check, did, None, false, held),
            "act.click" => self.act(ActKind::Click, did, None, false, held),
            "act.dblclick" => self.act(ActKind::Dblclick, did, None, false, held),
            "act.hover" => self.act(ActKind::Hover, did, None, false, held),
            "act.focus" => self.act(ActKind::Focus, did, None, false, held),
            "act.press" => {
                let Some(key) = words(params, "key").map(str::to_owned) else {
                    return;
                };
                let here = |s: &Self| s.last.clone().filter(|(at, _)| *at == did.at());
                // The key was for an element of its own: it gets the keys first.
                if !params["target"].is_null() && here(self).is_none() {
                    self.act(ActKind::Focus, did, None, false, false);
                }
                let target = here(self).map(|(_, var)| var).unwrap_or_default();
                self.step(Step::Act {
                    action: ActKind::Press,
                    target,
                    text: None,
                    key: Some(key),
                    clear: false,
                    side_effect: held,
                });
            }
            "act.fill_secret" | "act.fill_credential" => {
                let name = words(&did.el, "name").unwrap_or("secret").to_string();
                let Some(target) = self.find(&did.el) else {
                    return self.left("fill in", did);
                };
                let param = self.var(&name, "secret");
                self.out.lines.push(Line::Secret {
                    target,
                    into: name,
                    param,
                    saved: words(params, "field").map(|field| export::Saved {
                        field: field.into(),
                        site: words(params, "site").map(Into::into),
                        username: words(params, "username").map(Into::into),
                    }),
                });
            }
            "act.drag" => self.left("drag", did),
            "act.upload" => self.left("choose files for", did),
            "act.paste" => self.left("paste into", did),
            "act.copy_image" => self.left("copy the image", did),
            "page.dialog" => self.left("answer the page's dialog", did),
            "net.save" => self.left("save the file", did),
            // (An agent makes a step of it itself: a workflow has one for requests.)
            "net.fetch" | "net.send" | "net.replay" | "net.resolve" if self.goal != For::Agent => {
                self.left("send the request to", did)
            }
            // The journal says when the user had the tab, not what they did in it.
            "tab.takeover" => self.left("what the user did by hand while they had the tab", did),
            _ => {}
        }
    }

    /// Something no step does, by name at its place.
    fn left(&mut self, what: &str, did: &Did) {
        let name = words(&did.el, "name").or_else(|| words(&did.params, "url"));
        let what = match name {
            Some(name) => format!("{what} “{name}”"),
            None => what.to_string(),
        };
        self.out.lines.push(Line::Left(what));
    }

    /// `text` of a step that types.
    fn text(&mut self, did: &Did) -> String {
        let name = words(&did.el, "by").or_else(|| words(&did.el, "name"));
        let name = plain(name.unwrap_or_default());
        let param = match &did.typed {
            Typed::Nothing => return String::new(),
            Typed::Input(k) => k.clone(),
            Typed::Text(text) => {
                let k = self.var(&name, "text");
                self.out.params.push((k.clone(), Some(text.clone())));
                k
            }
            Typed::Unknown if self.goal != For::Agent => {
                // (The user reads it over the field to fill in.)
                let what = if self.goal == For::User { "" } else { "text" };
                let k = self.var(&name, what);
                self.out.params.push((k.clone(), None));
                k
            }
            // Text the agent wrote or found elsewhere: each run asks for it, never replays this one (D-36).
            Typed::Unknown => {
                let k = self.var(&name, "text");
                self.step(Step::Input {
                    into: k.clone(),
                    question: format!("What to type into \"{name}\"?"),
                    choices: None,
                    show: None,
                });
                self.out.notes.push(format!(
                    "the text typed into \"{name}\" is none of your inputs: the run asks for it (the `input` step \
                     `{k}`). If it came from another page (a code in an email), replace that step with steps that \
                     `read` it there and `match` it"
                ));
                k
            }
        };
        format!("{{{param}}}")
    }

    fn act(&mut self, action: ActKind, did: &Did, text: Option<String>, clear: bool, held: bool) {
        let Some(target) = self.find(&did.el) else {
            return self.left(did.method.trim_start_matches("act."), did);
        };
        self.last = Some((did.at(), target.clone()));
        self.step(Step::Act {
            action,
            target,
            text,
            key: None,
            clear,
            side_effect: held,
        });
    }

    /// Steps that find `el` again; the variable it is in (none: the page didn't say what it was).
    fn find(&mut self, el: &Value) -> Option<String> {
        let role = words(el, "role")?.to_string();
        let named = words(el, "by").or_else(|| words(el, "name")).map(plain);
        let label = named.clone().unwrap_or_default();
        let mut how = el;
        let mut name = named;
        let mut within = None;
        let mut scroll = std::mem::take(&mut self.scrolled);
        let (item, among) = (&el["within"], &el["among"]);
        if let Some((item_role, held)) = words(item, "role").zip(words(item, "name")) {
            // The item is found by the input its text holds. Without one a workflow asks which it is, where it is one
            // of many; a test takes the same one again, where the element alone wouldn't do.
            let several = among.is_object() || el["of"].is_null();
            let by = self.input_in(held).or_else(|| {
                (self.goal != For::Code && several)
                    .then(|| self.asked_for(item_role, words(item, "by").unwrap_or(held)))
            });
            // What such an element is called in another item, or in this one on another day ("12 comments").
            let other = by.is_some() || label.contains(|c: char| c.is_ascii_digit());
            let mut nth = None;
            let by = by.or_else(|| {
                let alike = el["of"].as_u64().unwrap_or(1) > 1 || other && among.is_object();
                nth = number(item);
                words(item, "by")
                    .filter(|_| alike)
                    .map(plain)
                    .map(|by| with_inputs(self.inputs, &by))
            });
            if let Some(by) = by {
                let into = self.var(item_role, "item");
                self.step(Step::Find {
                    into: into.clone(),
                    role: item_role.to_string(),
                    name: Some(by),
                    exact: false,
                    url_contains: None,
                    within: None,
                    under: None,
                    nth,
                    scroll: scroll.max(ITEM_SCROLLS),
                });
                scroll = 0;
                within = Some(into);
                if other && among.is_object() {
                    how = among;
                    name = words(among, "by").map(plain);
                }
            }
        }
        let name = name
            .filter(|n| !n.is_empty())
            .map(|n| with_inputs(self.inputs, &n));
        let mut under = words(how, "under")
            .map(plain)
            .map(|u| with_inputs(self.inputs, &u));
        let mut nth = number(how);
        let mut url_contains = None;
        // A link without a name (a picture), and one that is called otherwise in each item, by where it goes.
        if name.is_none() && role == "link" {
            url_contains = words(how, "url").map(|u| templated(u, self.inputs));
            if url_contains.is_some() && within.is_none() {
                under = None;
                nth = None;
            }
        }
        let into = self.var(&label, &role);
        self.step(Step::Find {
            into: into.clone(),
            role,
            name,
            exact: false,
            url_contains,
            within,
            under,
            nth,
            scroll,
        });
        Some(into)
    }

    /// The input an item's text holds, as a step names it: the longest, and none that the page's address holds already
    /// (a profile's handle is in every post on it).
    fn input_in(&self, text: &str) -> Option<String> {
        let low = text.to_lowercase();
        let opened = templated(self.out.opened.as_deref().unwrap_or_default(), self.inputs);
        self.inputs
            .iter()
            .filter(|(k, _)| !opened.contains(&format!("{{{k}}}")))
            .filter(|(_, v)| v.chars().count() >= 4 && low.contains(&v.to_lowercase()))
            .max_by_key(|(_, v)| v.len())
            .map(|(k, _)| format!("{{{k}}}"))
    }

    /// The agent chose this item (`known`, by its words) itself: each run asks which one, never the first (D-36), and
    /// once for all that is done in it.
    fn asked_for(&mut self, item_role: &str, known: &str) -> String {
        let known = (item_role.to_string(), known.to_string());
        if let Some(choice) = self.chosen.get(&known) {
            return format!("{{{choice}}}");
        }
        if self.goal == For::User {
            let what = if item_role == "row" { "row" } else { "item" };
            let choice = self.var("which", what);
            self.chosen.insert(known, choice.clone());
            self.out.params.push((choice.clone(), None));
            return format!("{{{choice}}}");
        }
        let choice = self.var(item_role, "choice");
        self.chosen.insert(known, choice.clone());
        self.step(Step::Input {
            into: choice.clone(),
            question: format!("Which {item_role}? (some of its text)"),
            choices: None,
            show: None,
        });
        self.out.notes.push(format!(
            "you chose a {item_role} that none of your inputs names: the run asks which (the `input` step \
             `{choice}`); if a `data` step lists them, give it `choices` and `show`"
        ));
        format!("{{{choice}}}")
    }

    fn finish(mut self) -> Draft {
        if self.goal == For::Code {
            return self.out;
        }
        let mut steps = self.out.lines.iter_mut().filter_map(|l| match l {
            Line::Step(s) => Some(s),
            _ => None,
        });
        let mut last_click = None;
        let mut sends = 0;
        for step in &mut steps {
            if let Step::Act {
                action,
                side_effect,
                ..
            } = step
            {
                sends += u32::from(*side_effect);
                if matches!(action, ActKind::Click) {
                    last_click = Some(side_effect);
                }
            }
        }
        // None was held as one that sends: the last click is taken for the one that does what the task is for.
        if sends == 0
            && let Some(side_effect) = last_click
        {
            *side_effect = true;
            sends = 1;
        }
        if sends > 0 {
            self.out.notes.push(
                "a run asks before each step marked `side_effect` (what was held as sending something, else the last \
                 click): mark any other that posts, buys, sends or creates something, and unmark one that doesn't"
                    .into(),
            );
        }
        // The tab goes when the run is over: all it says at the end is the result. (As Markdown it would be the main
        // content alone, which may be without the line that says it went through.)
        if self.goal == For::User && !self.out.lines.is_empty() {
            let into = self.var("", "page");
            let value = json!(format!("{{{into}}}"));
            self.step(Step::Read {
                into,
                markdown: false,
                url: None,
            });
            self.step(Step::Result { value });
        }
        if !self.out.lines.is_empty() {
            self.out.notes.push(
                "after each click or key press that submits, add a `wait` for text the next page shows, so a refused \
                 form stops the run there"
                    .into(),
            );
        }
        self.out
    }
}

// ── A test or a program of it ───────────────────────────────────────────────────────────────────────────────────

/// `journal.export`: what was done on the page, as code that does it again and ends with the page's main heading.
pub(super) fn journal_export(
    agent: &AgentId,
    p: m::JournalExportParams,
) -> Rpc<m::JournalExportResult> {
    let info = page_info(agent, &p.page)?;
    let mut draft = from_journal(agent, &p.page, &p.inputs, None, For::Code);
    let mut notes = std::mem::take(&mut draft.notes);
    // Where it ended: the page's main heading as it shows now, with the inputs as parameters.
    #[derive(serde::Deserialize)]
    struct Heading {
        text: String,
    }
    let heading: Rpc<Heading> = helper(agent, &p.page, "mainHeading", Value::Null);
    let heading = heading
        .ok()
        .map(|h| with_inputs(&p.inputs, &plain(&h.text)))
        .filter(|h| !h.is_empty());
    let mut params: BTreeMap<String, Option<String>> = draft.params.iter().cloned().collect();
    let secrets = export::secret_params(&draft.lines, p.format);
    let blank = params.iter().filter(|(_, v)| v.is_none()).map(|(k, _)| k);
    for k in blank.chain(&secrets) {
        notes.push(format!("`{k}` has no value: give it when it runs"));
    }
    notes.extend(draft.lines.iter().filter_map(|l| match l {
        Line::Left(what) => Some(format!("left out: {what}")),
        _ => None,
    }));
    if heading.is_none() {
        notes.push(
            "the page has no main heading: add a check of what it should show at the end".into(),
        );
    }
    params.extend(p.inputs.iter().map(|(k, v)| (k.clone(), Some(v.clone()))));
    let url = templated(draft.opened.as_deref().unwrap_or(&info.url), &p.inputs);
    draft.lines.insert(0, Line::Step(Step::Open { url }));
    let program = export::Program {
        name: &p.name,
        source: &format!("what {} did on {}", agent.0, site_of(&info.url)),
        lines: &draft.lines,
        params: &params,
        expect: heading.as_deref(),
    };
    let code = export::program(&program, p.format);
    Ok(m::JournalExportResult { code, notes })
}

// ── For the user, from the Agent Inspector ──────────────────────────────────────────────────────────────────────

/// What an agent did on a page, for the user to have it done again.
pub struct Made {
    agent: AgentId,
    /// A name for it, from what it ends with (`place-order`).
    pub name: String,
    draft: Draft,
    /// The page's main heading, as it ended.
    heading: Option<String>,
}

/// What was done on `page` by the agent that did something there last; `None` when there is nothing to do again.
/// Not the agent's own call: it leaves no trace, and needs no page the agent may still act on.
pub fn made(page: &PageId, goal: For) -> Option<Made> {
    let agent = AgentId(steps::agent_on(page)?);
    let draft = from_journal(&agent, page, &Inputs::new(), None, goal);
    if draft.lines.is_empty() {
        return None;
    }
    let heading = heading_at_end(page);
    let url = draft.opened.clone().or_else(|| steps::ended_at(page))?;
    Some(Made::of(agent, draft, url, heading))
}

/// The heading of a page as the steps on it left it. (It may have gone on since: then there is none.)
fn heading_at_end(page: &PageId) -> Option<String> {
    look::ends_at(page)
        .ok()
        .filter(|(_, url)| steps::ended_at(page).is_none_or(|ended| ended == *url))
        .map(|(heading, _)| plain(&heading))
        .filter(|h| !h.is_empty())
}

/// What a piece of work did in one of its tabs, also when that tab is long gone.
pub fn made_of(work: &crate::journal::Work, page: &PageId, goal: For) -> Option<Made> {
    let agent = AgentId(work.agent.clone());
    let all = crate::journal::entries_of(work, None);
    let here: Vec<Event> = all
        .iter()
        .filter(|e| e.page.as_ref() == Some(page))
        .cloned()
        .collect();
    let mut draft = from_entries(&agent, &here[begins(&here)..], &Inputs::new(), goal);
    if draft.lines.is_empty() {
        return None;
    }
    draft.gap = work.cut;
    let first = draft.first.unwrap_or_default();
    let since = all.iter().position(|e| e.seq > first).unwrap_or(all.len());
    draft.tabs = opened_beside(&all[since..], page).len();
    let url = draft.opened.clone()?;
    // Where it ended only the page itself can say, while nothing else was done on it.
    let still_there = crate::journal::on_page(page)
        .last()
        .is_some_and(|w| w.id == work.id && work.last_seq > crate::journal::before_launch());
    let heading = still_there.then(|| heading_at_end(page)).flatten();
    Some(Made::of(agent, draft, url, heading))
}

/// How many of these entries of one page can be done again.
pub fn again(agent: &str, entries: &[Event]) -> usize {
    let agent = AgentId(agent.into());
    let draft = from_entries(
        &agent,
        &entries[begins(entries)..],
        &Inputs::new(),
        For::Code,
    );
    match draft.opened {
        Some(_) => {
            let left = |l: &&Line| matches!(l, Line::Left(_));
            draft.lines.len() - draft.lines.iter().filter(left).count()
        }
        None => 0,
    }
}

impl Made {
    fn of(agent: AgentId, mut draft: Draft, url: String, heading: Option<String>) -> Self {
        let name = named(&draft.lines).unwrap_or_else(|| slug(site_of(&url)));
        draft.lines.insert(0, Line::Step(Step::Open { url }));
        Self {
            agent,
            name,
            draft,
            heading,
        }
    }

    /// The code, as `name`.
    pub fn code(&self, format: m::ExportFormat, name: &str) -> String {
        let Some(Line::Step(Step::Open { url })) = self.draft.lines.first() else {
            return String::new();
        };
        export::program(
            &export::Program {
                name,
                source: &format!("what {} did on {}", self.agent.0, site_of(url)),
                lines: &self.draft.lines,
                params: &self.draft.params.iter().cloned().collect(),
                expect: self.heading.as_deref(),
            },
            format,
        )
    }

    /// What the user should know of it. (`format`: of the code; none: of the workflow.)
    pub fn told(&self, format: Option<m::ExportFormat>) -> Value {
        let lines = &self.draft.lines;
        let left = lines.iter().filter(|l| match l {
            Line::Left(_) => true,
            Line::Secret { .. } => format.is_none(),
            Line::Step(_) => false,
        });
        let blank = self.draft.params.len();
        let secrets = format.map_or(0, |f| export::secret_params(lines, f).len());
        json!({
            "blank": blank + secrets,
            "left": left.count(),
            "tabs": self.draft.tabs > 0,
            "gap": self.draft.gap,
        })
    }

    /// As a workflow that ends by giving what the page says, with a name none of the agent's others has.
    pub fn workflow(self) -> (AgentId, pw_protocol::workflow::WorkflowSpec) {
        let Self {
            agent, name, draft, ..
        } = self;
        let site = match draft.lines.first() {
            Some(Line::Step(Step::Open { url })) => site_of(url).to_string(),
            _ => String::new(),
        };
        let mut free = name.clone();
        let mut n = 2;
        while crate::workflows::get(&agent.0, &free).is_some() {
            free = format!("{name}-{n}");
            n += 1;
        }
        let spec = pw_protocol::workflow::WorkflowSpec {
            name: free,
            scope: pw_protocol::notes::NoteScope::Origin(host_of(&site).into()),
            description: format!("What {} did on {site}.", agent.0),
            params: draft.params.iter().map(|(k, _)| k.clone()).collect(),
            steps: draft.into_steps().0,
            expect: None,
        };
        (agent, spec)
    }
}

/// Keeps a workflow the user made, under the name they gave it (`slug`). `Err`: why not, by the panel's words.
pub fn keep(
    agent: &AgentId,
    mut spec: pw_protocol::workflow::WorkflowSpec,
    name: &str,
) -> Result<String, &'static str> {
    spec.name = slug(name);
    if spec.name.is_empty() {
        return Err("failed");
    }
    // Another version of a workflow the agent has would take its place.
    if crate::workflows::get(&agent.0, &spec.name).is_some() {
        return Err("taken");
    }
    match workflow_save(agent, spec) {
        Ok(kept) => Ok(kept.name),
        Err(e) if e.kind() == ErrorKind::LimitExceeded => Err("full"),
        Err(e) => {
            eprintln!("purowser: a workflow wasn't kept: {}", e.message);
            Err("failed")
        }
    }
}

/// A name from the last thing pressed: the one that sends something, if there is one.
fn named(lines: &[Line]) -> Option<String> {
    let name_of = |var: &str| {
        lines.iter().find_map(|l| match l {
            Line::Step(Step::Find {
                into,
                name: Some(name),
                ..
            }) if into == var => Some(name),
            _ => None,
        })
    };
    let pressed = |sends: bool| {
        lines.iter().rev().find_map(|l| match l {
            Line::Step(Step::Act {
                action,
                target,
                side_effect,
                ..
            }) if *side_effect || !sends && *action == ActKind::Click => {
                let name = slug(name_of(target)?);
                let few: Vec<&str> = name.split('-').take(4).collect();
                Some(few.join("-")).filter(|n| !n.is_empty())
            }
            _ => None,
        })
    };
    pressed(true).or_else(|| pressed(false))
}

/// A name's most letters (with a number after it, it is still one a workflow can have).
const LONGEST_NAME: usize = 48;

/// Words as the name of a workflow or a file: `Siparişi ver` → `siparisi-ver`.
fn slug(words: &str) -> String {
    let words = crate::words::plain_letters(words).to_ascii_lowercase();
    let mut out = String::new();
    for word in words
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| !w.is_empty())
    {
        if out.is_empty() {
            out.push_str(&word[..word.len().min(LONGEST_NAME)]);
        } else if out.len() + 1 + word.len() <= LONGEST_NAME {
            out.push('-');
            out.push_str(word);
        } else {
            break;
        }
    }
    out
}

/// `host:port` without the port.
fn host_of(site: &str) -> &str {
    site.split(':').next().unwrap_or_default()
}

/// A recording (the user's own actions, `window::Recording`) as a test: what the recorder told, drafted as agents'
/// actions are. Typed text is a parameter whose default is what was typed; a password is never recorded, so it is given
/// when the test runs.
pub fn recording_to_test(
    entries: &[Value],
    heading: Option<&str>,
    format: m::ExportFormat,
    name: &str,
) -> String {
    let inputs = Inputs::new();
    let mut drafting = Drafting::new(&inputs, For::Code, None);
    let start = entries.iter().rfind(|r| r["kind"] == "start");
    let start = start.and_then(|r| r["url"].as_str()).unwrap_or_default();
    let dids: Vec<Did> = entries.iter().filter_map(recorded).collect();
    drafting.all(&dids);
    let mut draft = drafting.finish();
    draft
        .lines
        .insert(0, Line::Step(Step::Open { url: start.into() }));
    let program = export::Program {
        name,
        source: &format!("what was recorded on {}", site_of(start)),
        lines: &draft.lines,
        params: &draft.params.iter().cloned().collect(),
        expect: heading,
    };
    export::program(&program, format)
}

/// One thing the recorder told.
fn recorded(r: &Value) -> Option<Did> {
    let (method, params) = match r["kind"].as_str()? {
        "click" => ("act.click", json!({})),
        // A field's whole text, told as it is left.
        "type" => ("act.type", json!({ "clear": true })),
        "select" => ("act.select", json!({ "label": r["label"] })),
        "check" => ("act.check", json!({ "checked": r["checked"] })),
        "press" => ("act.press", json!({ "key": r["key"] })),
        _ => return None,
    };
    let text = r["text"].as_str().filter(|_| r["secret"] != true);
    Some(Did {
        method: method.into(),
        params,
        el: r["target"].clone(),
        url: None,
        typed: text.map_or(Typed::Unknown, |t| Typed::Text(t.into())),
    })
}

/// The host of an address, for a comment.
fn site_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pw_protocol::workflow::describe_step;

    /// The journal's entries of a page an agent opened: an action's method, parameters and element.
    fn entries(done: &[(&str, Value, Value)]) -> Vec<Event> {
        let opened = json!({ "method": "page.open", "params": { "url": "https://shop.test/" }, "url": "https://shop.test/" });
        let opened = json!({ "seq": 1, "ts": 1, "kind": "action.done", "data": opened });
        let done = done.iter().zip(2u64..).map(|((method, params, el), seq)| {
            let mut data = json!({ "method": method, "params": params, "url": params["url"] });
            data[if el.is_array() { "fields_desc" } else { "target_desc" }] = el.clone();
            json!({ "seq": seq, "ts": seq, "kind": "action.done", "action": format!("a{seq}"), "data": data })
        });
        std::iter::once(opened)
            .chain(done)
            .map(|e| serde_json::from_value(e).unwrap())
            .collect()
    }

    fn inputs(list: &[(&str, &str)]) -> Inputs {
        list.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    /// What is drafted, in words.
    fn drafted(entries: &[Event], given: &[(&str, &str)], goal: For) -> Vec<String> {
        from_entries(&AgentId("drafter".into()), entries, &inputs(given), goal)
            .lines
            .iter()
            .map(|l| match l {
                Line::Step(step) => describe_step(step),
                Line::Secret { into, .. } => format!("secret into {into}"),
                Line::Left(what) => format!("left out: {what}"),
            })
            .collect()
    }

    fn el(role: &str, name: &str) -> Value {
        json!({ "ref": 7, "role": role, "name": name, "of": 1 })
    }

    /// A request of its own isn't a step on the page: who has it made into code or a workflow hears that it is missing.
    /// The agent makes a step for it itself.
    #[test]
    fn a_request_of_its_own_is_left_out_by_name() {
        let mut all = entries(&[("act.click", json!({}), el("button", "Add"))]);
        let sent = json!({ "method": "net.fetch", "params": { "method": "POST", "url": "https://api.test/orders" } });
        let sent = json!({ "seq": 3, "ts": 3, "kind": "request.done", "data": sent });
        all.push(serde_json::from_value(sent).unwrap());
        let left = "left out: send the request to “https://api.test/orders”";
        for goal in [For::Code, For::User] {
            assert!(drafted(&all, &[], goal).iter().any(|l| l == left));
        }
        assert!(!drafted(&all, &[], For::Agent).iter().any(|l| l == left));
        // What can be done again is counted without it, and is nothing without an address to begin at.
        assert_eq!(
            again("drafter", &all),
            drafted(&all[..2], &[], For::Code).len()
        );
        assert_eq!(again("drafter", &all[2..]), 0);
    }

    #[test]
    fn each_action_is_a_step() {
        let field =
            |r: u32, name: &str| json!({ "ref": r, "role": "textbox", "name": name, "of": 1 });
        let none = Value::Null;
        let done = [
            ("act.hover", json!({}), el("button", "Menu")),
            ("act.type", json!({}), field(1, "Name")),
            ("act.type", json!({}), field(1, "Name")),
            ("act.fill", json!({}), field(2, "City")),
            ("act.fill", json!({}), field(2, "City")),
            ("act.press", json!({ "key": "Tab" }), field(2, "City")),
            (
                "act.check",
                json!({ "checked": false }),
                el("checkbox", "News"),
            ),
            (
                "act.press",
                json!({ "key": "Enter", "target": { "ref": 1 } }),
                field(1, "Name"),
            ),
            ("act.press", json!({ "key": "Escape" }), none.clone()),
            (
                "act.fill",
                json!({ "value": "[redacted 0 chars]" }),
                field(4, "Coupon"),
            ),
            (
                "page.back",
                json!({ "url": "https://shop.test/list" }),
                none.clone(),
            ),
            ("act.scroll", json!({ "dy": 900.0 }), none.clone()),
            ("act.dblclick", json!({}), el("row", "Total")),
            ("act.drag", json!({}), el("listitem", "Card 1")),
            (
                "act.fill_credential",
                json!({ "field": "password" }),
                field(3, "Password"),
            ),
        ];
        let done = entries(&done);
        assert_eq!(
            drafted(&done, &[], For::Code),
            [
                r#"find button "Menu" → menu_button"#,
                "point at menu_button",
                r#"find textbox "Name" → name_textbox"#,
                r#"type "{name_text}" into name_textbox"#,
                // Typed on: both texts.
                r#"find textbox "Name" → name_textbox_2"#,
                r#"type "{name_text_2}" into name_textbox_2"#,
                // Filled anew: the last.
                r#"find textbox "City" → city_textbox"#,
                r#"type "{city_text}" into city_textbox"#,
                "press Tab on city_textbox",
                r#"find checkbox "News" → news_checkbox"#,
                "uncheck news_checkbox",
                r#"find textbox "Name" → name_textbox_3"#,
                "focus name_textbox_3",
                "press Enter on name_textbox_3",
                "press Escape",
                // Emptied: there is no text to give.
                r#"find textbox "Coupon" → coupon_textbox"#,
                r#"type "" into coupon_textbox"#,
                "go to https://shop.test/list",
                r#"find row "Total" (scrolling up to 2 times) → total_row"#,
                "double-click total_row",
                "left out: drag “Card 1”",
                r#"find textbox "Password" → password_textbox"#,
                "secret into Password",
            ]
        );
        // A field the page said nothing of: nobody is asked for the text.
        let unknown = entries(&[("act.type", json!({}), none.clone())]);
        let draft = from_entries(
            &AgentId("drafter".into()),
            &unknown,
            &inputs(&[]),
            For::Code,
        );
        assert!(matches!(&draft.lines[..], [Line::Left(what)] if what == "type into"));
        assert!(draft.params.is_empty(), "{:?}", draft.params);
        // The first typing takes the place of what the field held, the second goes on from there.
        let draft = from_entries(&AgentId("drafter".into()), &done, &inputs(&[]), For::Code);
        let clears: Vec<bool> = draft
            .lines
            .iter()
            .filter_map(|l| match l {
                Line::Step(Step::Act {
                    action: ActKind::Type,
                    clear,
                    ..
                }) => Some(*clear),
                _ => None,
            })
            .collect();
        assert_eq!(clears, [true, false, true, true]);
        // A workflow asks for each text, and names what it can't do.
        let draft = from_entries(&AgentId("drafter".into()), &done, &inputs(&[]), For::Agent);
        let (steps, notes) = draft.into_steps();
        let steps: Vec<String> = steps.iter().map(describe_step).collect();
        assert_eq!(
            steps[2..5],
            [
                r#"ask "What to type into "Name"?" → name_text"#,
                r#"find textbox "Name" → name_textbox"#,
                r#"type "{name_text}" into name_textbox"#,
            ]
        );
        assert_eq!(steps.last().unwrap(), "double-click total_row");
        assert!(
            notes.iter().any(|n| n.contains("drag “Card 1”")),
            "{notes:?}"
        );
        assert!(
            notes.iter().any(|n| n.contains("\"Password\" is a secret")),
            "{notes:?}"
        );
    }

    #[test]
    fn a_form_is_one_step_for_each_field() {
        let agent = AgentId("former".into());
        remember_typed(&agent, &ActionId(field_of("a2", 0)), "anna");
        let form = json!({ "fields": [{ "text": "[redacted 4 chars]" }, { "label": "Pro" }, { "checked": true }, { "text": "[redacted 0 chars]" }, { "text": "[redacted 9 chars]" }] });
        let named = json!([
            { "ref": 1, "role": "textbox", "name": "Name", "of": 1 },
            { "ref": 2, "role": "combobox", "name": "Plan", "of": 1 },
            { "ref": 3, "role": "checkbox", "name": "I agree", "of": 1 },
            { "ref": 4, "role": "textbox", "name": "Note", "of": 1 },
        ]);
        let mut done = entries(&[("act.fill_form", form, named)]);
        let expected = [
            r#"find textbox "Name" → name_textbox"#,
            r#"type "{user}" into name_textbox"#,
            r#"find combobox "Plan" → plan_combobox"#,
            r#"select "{plan}" in plan_combobox"#,
            r#"find checkbox "I agree" → i_agree_checkbox"#,
            "check i_agree_checkbox",
            r#"find textbox "Note" → note_textbox"#,
            r#"type "" into note_textbox"#,
        ];
        let given = inputs(&[("user", "anna"), ("plan", "Pro")]);
        let steps = |entries: &[Event]| -> Vec<String> {
            let (steps, _) = from_entries(&agent, entries, &given, For::Agent).into_steps();
            steps.iter().map(describe_step).collect()
        };
        assert_eq!(steps(&done), expected);
        // The fifth couldn't be filled: the four before it were.
        done[1].kind = "action.failed".into();
        assert_eq!(steps(&done), expected);
    }

    #[test]
    fn an_element_in_an_item() {
        let link = json!({
            "ref": 9, "role": "link", "name": "Oct 2", "of": 1, "url": "/anna/status/2", "among": { "url": "/status/" },
            "within": { "role": "article", "name": "Anna Oct 2 The harbour at night", "by": "Anna" }
        });
        let cart = json!({
            "ref": 9, "role": "button", "name": "Add to cart", "of": 3, "among": { "by": "Add to cart", "nth": 2 },
            "within": { "role": "listitem", "name": "Blue mug 12 €", "by": "Blue mug" }
        });
        let done = entries(&[
            ("act.click", json!({}), link),
            ("act.click", json!({}), cart.clone()),
            ("act.click", json!({}), cart),
        ]);
        // The item is the one an input is in, else a run asks which, once; the element in it is found as in any other.
        assert_eq!(
            drafted(&done, &[("match", "harbour")], For::Agent),
            [
                r#"find article "{match}" (scrolling up to 5 times) → article_item"#,
                r#"find link linking to "/status/" inside article_item → oct_2_link"#,
                "click oct_2_link",
                r#"ask "Which listitem? (some of its text)" → listitem_choice"#,
                r#"find listitem "{listitem_choice}" (scrolling up to 5 times) → listitem_item"#,
                r#"find button "Add to cart" inside listitem_item (number 2 of them) → add_to_cart_button"#,
                "click add_to_cart_button",
                r#"find listitem "{listitem_choice}" (scrolling up to 5 times) → listitem_item_2"#,
                r#"find button "Add to cart" inside listitem_item_2 (number 2 of them) → add_to_cart_button_2"#,
                "click add_to_cart_button_2 [side effect: asks first]",
            ]
        );
        // The user reads what is asked over the field to fill in, and what the page says at the end.
        assert_eq!(
            drafted(&done[..3], &[], For::User),
            [
                r#"find article "{which_item}" (scrolling up to 5 times) → article_item"#,
                r#"find link linking to "/status/" inside article_item → oct_2_link"#,
                "click oct_2_link",
                r#"find listitem "{which_item_2}" (scrolling up to 5 times) → listitem_item"#,
                r#"find button "Add to cart" inside listitem_item (number 2 of them) → add_to_cart_button"#,
                "click add_to_cart_button [side effect: asks first]",
                "read the page → page",
                "result {page}",
            ]
        );
        // A test takes the same one again; a date there may be another by then.
        assert_eq!(
            drafted(&done[..3], &[], For::Code),
            [
                r#"find article "Anna" (scrolling up to 5 times) → article_item"#,
                r#"find link linking to "/status/" inside article_item → oct_2_link"#,
                "click oct_2_link",
                r#"find listitem "Blue mug" (scrolling up to 5 times) → listitem_item"#,
                r#"find button "Add to cart" inside listitem_item → add_to_cart_button"#,
                "click add_to_cart_button",
            ]
        );
        // One of its kind on the page, whatever list it is in: it is found alone.
        let alone = json!({
            "ref": 9, "role": "textbox", "name": "Email", "of": 1, "within": { "role": "listitem", "name": "Email *", "by": "Email" }
        });
        assert_eq!(
            drafted(
                &entries(&[("act.focus", json!({}), alone)]),
                &[],
                For::Agent
            ),
            [
                r#"find textbox "Email" → email_textbox"#,
                "focus email_textbox"
            ]
        );
    }

    #[test]
    fn inputs_in_names() {
        let given = inputs(&[
            ("color", "blue"),
            ("what", "Blue Mug"),
            ("size", "xl"),
            ("place", "port"),
        ]);
        for (words, with) in [
            ("blue mug", "{what}"),
            ("Blue mug, 330 ml", "{what}, 330 ml"),
            ("See the blue mug", "See the {what}"),
            ("Bluest mug", "Bluest mug"),
            ("XL", "{size}"),
            // Too short to be told from other words.
            ("Size XL", "Size XL"),
            ("Export", "Export"),
            ("İstanbul port", "İstanbul {place}"),
        ] {
            assert_eq!(with_inputs(&given, words), with);
        }
    }

    #[test]
    fn where_the_work_begins() {
        let entry = |ts: u64, kind: &str, data: Value| -> Event {
            serde_json::from_value(json!({ "seq": ts, "ts": ts, "kind": kind, "data": data }))
                .unwrap()
        };
        let click = |ts: u64, on: &str| {
            let el = el("button", "Go");
            entry(
                ts,
                "action.done",
                json!({ "method": "act.click", "target_desc": el, "on": format!("https://{on}.test/"), "started": ts - 1 }),
            )
        };
        let call = |ts: u64, method: &str, asked: Option<&str>, url: &str| {
            let mut data = json!({ "method": method, "params": { "url": asked }, "url": url, "started": ts - 5 });
            if method == "page.navigate" {
                data["on"] = json!("https://before.test/");
            }
            entry(ts, "action.done", data)
        };
        let work = |entries: &[Event]| {
            let work = &entries[begins(entries)..];
            let draft = from_entries(&AgentId("drafter".into()), work, &inputs(&[]), For::Code);
            let site = site_of(draft.opened.as_deref().unwrap_or_default()).to_string();
            (site, draft.since, draft.lines.len())
        };
        let found = |site: &str, since, lines| (site.to_string(), Some(since), lines);
        // Opened by the agent: what it asked for, wherever the page went by itself.
        let open = call(100, "page.open", Some("shop.test"), "https://shop.test/");
        assert_eq!(
            work(&[
                click(20, "old"),
                open,
                click(110, "shop"),
                click(120, "next")
            ]),
            found("shop.test", 95, 4)
        );
        // Given: where the agent began on it.
        for given in [
            entry(100, "page.open", json!({ "opener": "p1.1" })),
            entry(100, "page.shared", json!({ "url": "https://user.test/" })),
            entry(100, "tab.access_granted", Value::Null),
            call(100, "page.access_request", None, "https://user.test/"),
            call(100, "page.fork_request", None, "https://user.test/"),
        ] {
            let since = began(&given);
            assert_eq!(
                work(&[
                    entry(10, "tab.access_granted", Value::Null),
                    click(20, "old"),
                    given,
                    click(110, "here"),
                    click(120, "next")
                ]),
                found("here.test", since, 4)
            );
        }
        // It went elsewhere first: that is where. The page the user had there is none of it.
        let went = call(
            110,
            "page.navigate",
            Some("mugs.test"),
            "https://mugs.test/",
        );
        for given in [
            entry(95, "tab.access_granted", Value::Null),
            call(100, "page.access_request", None, "https://user.test/"),
            call(100, "page.open", None, "about:blank"),
        ] {
            assert_eq!(
                work(&[given, went.clone(), click(120, "mugs")]),
                found("mugs.test", 95, 2)
            );
        }
        // Nothing was done: there is no address to begin with.
        assert_eq!(work(&[]), (String::new(), None, 0));
    }

    #[test]
    fn what_the_user_did_meanwhile() {
        let mut done = entries(&[
            ("act.click", json!({}), el("button", "Next")),
            ("act.click", json!({}), el("button", "Pay")),
        ]);
        for (at, kind) in [(2, "tab.takeover"), (3, "tab.return")] {
            let entry = json!({ "seq": 9, "ts": 9, "kind": kind, "data": null });
            done.insert(at, serde_json::from_value(entry).unwrap());
        }
        assert_eq!(
            drafted(&done, &[], For::Code)[1..3],
            [
                "click next_button",
                "left out: what the user did by hand while they had the tab"
            ]
        );
    }

    #[test]
    fn a_page_scrolled_first() {
        let none = Value::Null;
        let down = |dy: f64| ("act.scroll", json!({ "dy": dy }), none.clone());
        let go = || ("act.click", json!({}), el("button", "Go"));
        let looked_for = |done: &[(&str, Value, Value)]| drafted(&entries(done), &[], For::Code);
        assert_eq!(
            looked_for(&[down(1200.0), down(100.0), go(), go()]),
            [
                r#"find button "Go" (scrolling up to 3 times) → go_button"#,
                "click go_button",
                r#"find button "Go" → go_button_2"#,
                "click go_button_2"
            ]
        );
        // It has an end, however far that was.
        assert_eq!(
            looked_for(&[down(90_000.0), go()])[0],
            r#"find button "Go" (scrolling up to 10 times) → go_button"#
        );
        // A page that loaded begins at its top.
        let back = json!({ "url": "https://shop.test/" });
        assert_eq!(
            looked_for(&[down(1200.0), ("page.back", back, none.clone()), go()])[1],
            r#"find button "Go" → go_button"#
        );
        // For the item an element is in, not once more in there.
        let cart = json!({
            "ref": 9, "role": "button", "name": "Add", "of": 3, "among": { "by": "Add" },
            "within": { "role": "listitem", "name": "Blue mug 12 €", "by": "Blue mug" }
        });
        assert_eq!(
            looked_for(&[down(4000.0), ("act.click", json!({}), cart)])[..2],
            [
                r#"find listitem "Blue mug" (scrolling up to 7 times) → listitem_item"#,
                r#"find button "Add" inside listitem_item → add_button"#
            ]
        );
    }

    #[test]
    fn what_is_looked_for() {
        // Under its heading, and which one there.
        let more = json!({ "ref": 9, "role": "button", "name": "More", "of": 3, "under": "Extras", "nth": 2 });
        // A step would read braces as a parameter's.
        let braces = el("button", "Add {count} to the cart");
        let done = entries(&[
            ("act.click", json!({}), more),
            ("act.click", json!({}), braces),
        ]);
        let steps = drafted(&done, &[], For::Code);
        assert_eq!(
            [&steps[0], &steps[2]],
            [
                r#"find button "More" under "Extras" (number 2 of them) → more_button"#,
                r#"find button "to the cart" → to_the_cart_button"#
            ]
        );
        // What couldn't be done isn't done again.
        let mut failed = done.clone();
        failed[1].kind = "action.failed".into();
        assert_eq!(drafted(&failed, &[], For::Code).len(), 2);
        // A name that is in the page's address is in every item there: it says nothing of which.
        let post = json!({
            "ref": 9, "role": "button", "name": "Like", "of": 2, "among": { "by": "Like" },
            "within": { "role": "article", "name": "anna: the harbour at night", "by": "anna: the harbour" }
        });
        let mut done = entries(&[("act.click", json!({}), post)]);
        let given = [("user", "anna")];
        assert_eq!(
            drafted(&done, &given, For::Agent)[0],
            r#"find article "{user}" (scrolling up to 5 times) → article_item"#
        );
        for at in ["url", "params"] {
            let url = json!("https://shop.test/anna");
            done[0].data[at] = if at == "url" {
                url
            } else {
                json!({ "url": url })
            };
        }
        assert_eq!(
            drafted(&done, &given, For::Agent)[0],
            r#"ask "Which article? (some of its text)" → article_choice"#
        );
    }

    #[test]
    fn what_sends_is_asked_for() {
        let held = json!({ "confirm": "key" });
        let done = entries(&[
            (
                "act.press",
                json!({ "key": "Enter", "confirm": "key" }),
                el("textbox", "Message"),
            ),
            ("act.click", held, el("button", "Post")),
            ("act.click", json!({}), el("button", "Close")),
        ]);
        let asks = |steps: Vec<String>| -> Vec<String> {
            steps
                .into_iter()
                .filter(|s| s.contains("[side effect"))
                .collect()
        };
        assert_eq!(
            asks(drafted(&done, &[], For::Agent)),
            [
                "press Enter [side effect: asks first]",
                "click post_button [side effect: asks first]"
            ]
        );
        // None was: the last click is taken for it, in a workflow.
        assert!(asks(drafted(&done[..1], &[], For::Agent)).is_empty());
        let done = [done[0].clone(), done[3].clone()];
        assert_eq!(
            asks(drafted(&done, &[], For::Agent)),
            ["click close_button [side effect: asks first]"]
        );
        assert!(asks(drafted(&done, &[], For::Code)).is_empty());
    }

    #[test]
    fn a_name_from_the_last_press() {
        assert_eq!(slug("Siparişi Ver  (3)"), "siparisi-ver-3");
        assert_eq!(slug("  …"), "");
        assert_eq!(slug(&"word ".repeat(20)), ["word"; 9].join("-"));
        assert_eq!(slug(&"w".repeat(60)).len(), LONGEST_NAME);
        let named_by = |done: &[(&str, Value, Value)]| {
            let draft = from_entries(
                &AgentId("drafter".into()),
                &entries(done),
                &inputs(&[]),
                For::User,
            );
            named(&draft.lines)
        };
        let press = |name: &str, held: bool| {
            let params = if held {
                json!({ "confirm": "key" })
            } else {
                json!({})
            };
            ("act.click", params, el("button", name))
        };
        // The one that sent something, else the last.
        let order = press("Place order", true);
        assert_eq!(
            named_by(&[press("Cart", false), order, press("Close", false)]),
            Some("place-order".into())
        );
        let long = press("Blue mug, large, for two cups of tea", false);
        assert_eq!(
            named_by(&[press("Cart", false), long]),
            Some("blue-mug-large-for".into())
        );
        let read = [("act.hover", json!({}), el("button", "Menu"))];
        assert_eq!(named_by(&read), None);
    }

    #[test]
    fn what_was_typed_is_filled_in_by_the_user() {
        let done = entries(&[
            ("act.type", json!({}), el("textbox", "Şehir")),
            ("act.type", json!({}), el("textbox", "")),
        ]);
        let params = |goal: For| -> Vec<String> {
            let draft = from_entries(&AgentId("drafter".into()), &done, &inputs(&[]), goal);
            draft.params.into_iter().map(|(k, _)| k).collect()
        };
        assert_eq!(params(For::User), ["sehir", "text"]);
        assert_eq!(params(For::Code), ["sehir_text", "text"]);
        assert!(params(For::Agent).is_empty());
    }
}
