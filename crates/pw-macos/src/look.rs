//! What the Agent Inspector shows of a page: what an agent is given of it now (`look`), and what agents were given
//! (`given`, `touched`).
//!
//! A look is an agent's own, by the same code, at whatever tab the user has the inspector open on, and no agent can
//! tell that it happened: an element without a number is shown with the one an agent's look would give it now, and
//! what an agent's calls keep for a tab (its ref floor, the refs handed out in frames of other sites, those frames'
//! places, the base its next `since` is told against) is kept here instead and dropped with the look (`trial` in
//! control.js is the page's side of it). It asks the page only what reads it (`OPS`).
//!
//! What a look finds stays in the browser: it goes to the inspector's panel, never to an agent or off the Mac.

use std::cell::RefCell;
use std::collections::{HashSet, VecDeque};
use std::time::SystemTime;

use super::*;

/// The look running on this thread, with what an agent's calls would have kept for the tab.
struct Trial {
    look: u64,
    /// The number the next element without one is shown with.
    next: u32,
    /// As `FRAME_REFS` keeps an agent's.
    refs: Vec<RefRange>,
    /// As `FRAME_PLACES` keeps an agent's.
    places: HashMap<u64, FramePlace>,
}

thread_local! {
    static TRIAL: RefCell<Option<Trial>> = const { RefCell::new(None) };
}

/// What a look may ask of a page.
const OPS: &[&str] = &[
    "view",
    "frameElements",
    "frameSelf",
    "frameHost",
    "frameBox",
    "noteRefs",
    "marks",
    "sendsOf",
    "whatAt",
];

/// Whether this thread runs a look (not an agent's call).
pub(super) fn running() -> bool {
    TRIAL.with(|t| t.borrow().is_some())
}

/// For a helper call: the look it belongs to and the number the next new element gets in it; `None` for an agent's.
pub(super) fn asking(op: &str) -> Rpc<Option<(u64, u32)>> {
    TRIAL.with(|t| match &*t.borrow() {
        None => Ok(None),
        Some(t) if OPS.contains(&op) => Ok(Some((t.look, t.next))),
        Some(_) => Err(RpcError::new(
            ErrorKind::Forbidden,
            format!("a look doesn't ask `{op}`"),
        )),
    })
}

/// A helper call of a look handed numbers out, up to `next`, in the page's document or in `frame`'s.
pub(super) fn told(next: u32, frame: Option<u64>) {
    TRIAL.with(|t| {
        if let Some(t) = &mut *t.borrow_mut() {
            if let Some(frame) = frame
                && next > t.next
            {
                t.refs.push((t.next, next, frame));
            }
            t.next = t.next.max(next);
        }
    });
}

/// The frame of another site a number this look told is in.
pub(super) fn frame_of(node: u32) -> Option<u64> {
    TRIAL.with(|t| {
        t.borrow()
            .as_ref()?
            .refs
            .iter()
            .find(|(first, end, _)| (*first..*end).contains(&node))
            .map(|(_, _, frame)| *frame)
    })
}

/// Keeps where a frame of another site is, for this look; `false` for an agent's call, which keeps it itself.
pub(super) fn place(frame: u64, at: &FramePlace) -> bool {
    TRIAL.with(|t| match &mut *t.borrow_mut() {
        Some(t) => {
            t.places.insert(frame, at.clone());
            true
        }
        None => false,
    })
}

pub(super) fn placed(frame: u64) -> Option<FramePlace> {
    TRIAL.with(|t| t.borrow().as_ref()?.places.get(&frame).cloned())
}

/// The page a look is taken of, whoever's tab it is: not a private window's (never found), one of the browser's own,
/// one on a site the user blocks for agents, or one a dialog holds. Main thread.
pub(super) fn open_page(page: &PageId) -> Rpc<Page2> {
    let found = existing(page)?;
    if let Some((kind, message, _)) = found.pending_dialog().map_err(|_| busy())? {
        return Err(
            RpcError::new(ErrorKind::NotActionable, format!("a {kind} dialog is open"))
                .with("reason", "dialog")
                .with("message", message),
        );
    }
    let live = found.page().map_err(|_| busy())?.ok_or_else(|| {
        RpcError::new(ErrorKind::EngineCrashed, "the page has no live engine view")
            .with("reason", "no_page")
    })?;
    if live.shows_own_page() {
        return Err(
            RpcError::new(ErrorKind::NotActionable, INTERNAL_PAGE).with("reason", "internal_page")
        );
    }
    if let Some(url) = live.url()
        && let Some((site, entry, _)) = crate::site_policy::for_url(&url)
        && entry.policy == pw_core::site_policies::Policy::Block
    {
        return Err(RpcError::new(
            ErrorKind::Forbidden,
            "the user's policy for this site is block",
        )
        .with("reason", "site_blocked")
        .with("site", site));
    }
    Ok(Page2(live))
}

/// What an element is for, as the inspector tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Link,
    Button,
    Field,
    Choice,
    /// A row, a post, a list's item, a frame, a message that came up: other elements or words are in it.
    Group,
}

impl Kind {
    fn of(n: &m::Node) -> Self {
        match n.role.as_str() {
            "link" => Kind::Link,
            "textbox" | "searchbox" | "combobox" | "spinbutton" => Kind::Field,
            _ if n.ops.iter().any(|o| o == "fill") => Kind::Field,
            "radio" | "checkbox" | "switch" | "option" | "tab" | "menuitemradio"
            | "menuitemcheckbox" => Kind::Choice,
            "button" | "menuitem" | "summary" => Kind::Button,
            // Told because of what is in it or what it says, not to be pressed.
            _ if n.ops.is_empty() => Kind::Group,
            _ => Kind::Button,
        }
    }
}

/// Where an element is, by the page's scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Above,
    On,
    Below,
}

/// One element of a page as the inspector shows it.
#[derive(Debug, Clone, Serialize)]
pub struct Element {
    #[serde(rename = "ref")]
    pub node: u32,
    pub kind: Kind,
    pub role: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// It is in the answer shown: an agent's first look has it.
    pub told: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub covered: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub checked: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub focused: bool,
    pub place: Place,
    /// A press on it sends, posts, buys or deletes, and what about it says so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sends: Option<Sends>,
    /// The site of the frame it is in, where that is another site's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    /// Its line in the agent's words.
    pub line: String,
    /// Where it shows on the screen now, in the page's viewport (a link over two lines has two boxes): none when it
    /// doesn't.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<[f64; 4]>,
    #[serde(skip_serializing_if = "is_zero")]
    pub radius: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// What happens to an agent's press that sends, on this page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SendRule {
    /// The user is asked first.
    Asks,
    /// The user lets such presses go here.
    Goes,
    /// The user's settings refuse them.
    Refused,
}

/// A page as an agent is given it.
#[derive(Debug, Clone, Serialize)]
pub struct Look {
    pub url: String,
    /// Width and height of the page's viewport.
    pub size: [f64; 2],
    /// The part of the viewport that shows: its corner, and how much larger than laid out (a pinch magnified it).
    #[serde(skip)]
    pub seen: [f64; 3],
    /// Every element of the page that gets a number, in the page's order.
    pub elements: Vec<Element>,
    /// The answer, in the words of the tools.
    pub text: String,
    pub sends: SendRule,
    /// The user's policy for the site, when it lets agents do less than anywhere else.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy: Option<&'static str>,
    /// An answer an agent was given (`show_given`) that said there is more than it holds.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    /// Where what an agent touched last shows, and its corners' radius, whether or not the answer has it.
    #[serde(skip)]
    pub touched_at: Option<([f64; 4], f64)>,
    /// How long the page was busy with it, for the pace of the next one.
    #[serde(skip)]
    pub took: Duration,
}

#[derive(serde::Deserialize)]
struct Mark {
    at: Vec<[f64; 4]>,
    radius: f64,
}

#[derive(serde::Deserialize)]
struct Marks {
    marks: Vec<Option<Mark>>,
    seen: [f64; 3],
}

/// Elements by the document they are in: the page's own (`None`), or a frame of another site.
fn by_frame(page: &PageId, of: Vec<u32>) -> Vec<(Option<u64>, Vec<u32>)> {
    // The page's own first, with no element of it too.
    let mut all: Vec<(Option<u64>, Vec<u32>)> = vec![(None, Vec::new())];
    for node in of {
        let frame = frame_of_ref(page, node);
        match all.iter_mut().find(|(f, _)| *f == frame) {
            Some((_, of)) => of.push(node),
            None => all.push((frame, vec![node])),
        }
    }
    all
}

/// Where elements show on the page now, by their numbers (one that is gone, or doesn't show, has no place), and the
/// part of the page's viewport that shows.
fn marks_of(agent: &AgentId, page: &PageId, of: Vec<u32>) -> (HashMap<u32, Mark>, [f64; 3]) {
    let mut all = HashMap::new();
    let mut seen = [0.0, 0.0, 1.0];
    for (frame, of) in by_frame(page, of) {
        // Where the frame's own viewport begins in the page's.
        let from = match frame {
            None => (0.0, 0.0),
            Some(frame) => {
                let Some(place) = frame_place(page, frame) else {
                    continue;
                };
                let of = json!({ "ref": place.element });
                let Ok(at) = helper::<FrameBox>(agent, page, "frameBox", of) else {
                    continue;
                };
                let (x, y) = place.offset.unwrap_or_default();
                (at.x + x, at.y + y)
            }
        };
        let marks: Rpc<Marks> =
            in_frame(frame, || helper(agent, page, "marks", json!({ "of": of })));
        let Ok(marks) = marks else { continue };
        if frame.is_none() {
            seen = marks.seen;
        }
        all.extend(of.into_iter().zip(marks.marks).filter_map(|(r, m)| {
            let mut m = m?;
            for at in &mut m.at {
                at[0] += from.0;
                at[1] += from.1;
            }
            Some((r, m))
        }));
    }
    (all, seen)
}

fn place_in(marks: &HashMap<u32, Mark>, node: Option<u32>) -> Option<([f64; 4], f64)> {
    let mark = marks.get(&node?)?;
    Some((*mark.at.first()?, mark.radius))
}

/// Which of the elements send, post, buy or delete when pressed, and what about each says so. One gone meanwhile
/// answers with an error: nothing is said about its press.
fn sends_of(agent: &AgentId, page: &PageId, of: Vec<u32>) -> HashMap<u32, Sends> {
    let mut all = HashMap::new();
    for (frame, of) in by_frame(page, of) {
        if of.is_empty() {
            continue;
        }
        let vias: Vec<Value> = in_frame(frame, || {
            helper(agent, page, "sendsOf", json!({ "of": of }))
        })
        .unwrap_or_default();
        all.extend(of.into_iter().zip(vias).filter_map(|(r, v)| {
            let via: Via = serde_json::from_value(v).ok()?;
            // What a press on it lands on may be an element around it, with a line of its own.
            (via.node == r).then_some(())?;
            Some((r, via.why_sends(None)?))
        }));
    }
    all
}

fn element(
    n: &m::Node,
    headings: &[String],
    line: &str,
    told: bool,
    marks: &HashMap<u32, Mark>,
    sends: &HashMap<u32, Sends>,
) -> Element {
    let mark = marks.get(&n.node.0);
    Element {
        node: n.node.0,
        kind: Kind::of(n),
        role: n.role.clone(),
        name: n.name.clone(),
        heading: n.heading.and_then(|h| headings.get(h as usize)).cloned(),
        told,
        covered: n.state.obscured == Some(true),
        off: !n.state.enabled,
        checked: n.state.checked == Some(true),
        focused: n.state.focused,
        place: match n.state.in_viewport {
            true => Place::On,
            false if n.bounds[1] < 0.0 => Place::Above,
            false => Place::Below,
        },
        sends: sends.get(&n.node.0).copied(),
        frame: n.frame.clone(),
        line: line.to_string(),
        radius: mark.map_or(0.0, |m| m.radius),
        at: mark.map(|m| m.at.clone()).unwrap_or_default(),
    }
}

/// Runs `f` as a look at `page`: its helper calls leave nothing behind.
fn trial<T>(page: &PageId, f: impl FnOnce() -> T) -> T {
    static LOOKS: AtomicU64 = AtomicU64::new(1);
    /// Taken away also when `f` panics: the thread's next call is an agent's again.
    struct End;
    impl Drop for End {
        fn drop(&mut self) {
            TRIAL.with(|t| t.borrow_mut().take());
        }
    }
    TRIAL.with(|t| {
        *t.borrow_mut() = Some(Trial {
            look: LOOKS.fetch_add(1, Ordering::Relaxed),
            next: ref_floor(page),
            refs: Vec::new(),
            places: HashMap::new(),
        });
    });
    let _end = End;
    f()
}

/// As what goes back to an agent: the secrets the browser knows masked.
fn masked_view(view: m::TreeViewResult) -> Rpc<m::TreeViewResult> {
    let mut v = serde_json::to_value(view).map_err(|_| busy())?;
    crate::net::mask_json(&mut v);
    serde_json::from_value(v).map_err(|_| busy())
}

fn flat<'a>(nodes: &'a [m::Node], out: &mut Vec<&'a m::Node>) {
    for n in nodes {
        out.push(n);
        flat(&n.kids, out);
    }
}

/// The words' line of each element that has one.
fn lines_of(text: &str) -> HashMap<u32, &str> {
    text.lines()
        .filter_map(|l| {
            let (n, _) = l.trim_start().strip_prefix('[')?.split_once(']')?;
            Some((n.parse().ok()?, l))
        })
        .collect()
}

/// What happens to an agent's press that sends at `url`, by the user's settings (as `send_question` goes by them).
fn send_rule(url: &str) -> SendRule {
    use pw_core::approvals::{Answer, Approval};
    let site_asks = crate::site_policy::policy_for(url) == pw_core::site_policies::Policy::Ask;
    match crate::approvals::answer(Approval::Sends) {
        Answer::Refuse => SendRule::Refused,
        _ if crate::site_policy::sends_go(url) => SendRule::Goes,
        Answer::Allow if !site_asks => SendRule::Goes,
        _ => SendRule::Asks,
    }
}

fn policy_name(url: &str) -> Option<&'static str> {
    match crate::site_policy::policy_for(url) {
        pw_core::site_policies::Policy::Allow => None,
        p => Some(p.name()),
    }
}

/// The page as an agent's first look at it would give it now, with every element past that answer's size, where each
/// shows on the screen, and which presses wait for the user. `owner`: the agent whose tab it is, whose notes for the
/// page come with its looks. Not on the main thread.
pub fn look(page: &PageId, owner: Option<&str>) -> Rpc<Look> {
    let start = Instant::now();
    let agent = AgentId(owner.unwrap_or("inspector").to_string());
    trial(page, || {
        let pg = page.clone();
        let url = on_main(move |_| Ok(open_page(&pg)?.0.url().unwrap_or_default()))?;
        let mut first: m::TreeViewResult =
            helper(&agent, page, "view", json!(DEFAULT_TREE_BUDGET))?;
        view_into_frames(&agent, page, &mut first, DEFAULT_TREE_BUDGET, true, None);
        if let Some(owner) = owner {
            first.notes = crate::notes::list(owner, Some(&url));
        }
        first.challenge = open_challenge(page);
        attach_note_refs(&agent, page, &mut first);
        let first = masked_view(first)?;
        // Every element is in the answer: the whole list is the same one.
        let whole = if first.truncated {
            let mut whole: m::TreeViewResult = helper(&agent, page, "view", json!(0))?;
            view_into_frames(&agent, page, &mut whole, 0, true, None);
            masked_view(whole)?
        } else {
            first.clone()
        };
        let text = pw_mcp::server::view_words(&first, None);
        let whole_text = match first.truncated {
            true => pw_mcp::server::view_words(&whole, None),
            false => String::new(),
        };
        let (lines, whole_lines) = (lines_of(&text), lines_of(&whole_text));
        let mut nodes = Vec::new();
        flat(&whole.nodes, &mut nodes);
        let mut told_nodes = Vec::new();
        flat(&first.nodes, &mut told_nodes);
        let told: HashSet<u32> = told_nodes.iter().map(|n| n.node.0).collect();
        let size = [first.viewport[0], first.viewport[1]];
        let on_screen = |n: &m::Node| {
            let [x, y, w, h] = n.bounds;
            w > 0.0 && h > 0.0 && x < size[0] && y < size[1] && x + w > 0.0 && y + h > 0.0
        };
        let mut seen: Vec<u32> = nodes
            .iter()
            .filter(|n| on_screen(n))
            .map(|n| n.node.0)
            .collect();
        let touched = touched(page).map(|t| t.node);
        seen.extend(touched.filter(|t| !seen.contains(t)));
        let (marks, seen) = marks_of(&agent, page, seen);
        let asked: Vec<u32> = nodes
            .iter()
            .filter(|n| !n.ops.is_empty() && (told.contains(&n.node.0) || on_screen(n)))
            .map(|n| n.node.0)
            .collect();
        let sends = sends_of(&agent, page, asked);
        let elements = nodes
            .into_iter()
            .map(|n| {
                let r = n.node.0;
                let line = lines.get(&r).or_else(|| whole_lines.get(&r));
                element(
                    n,
                    &whole.headings,
                    line.copied().unwrap_or_default(),
                    told.contains(&r),
                    &marks,
                    &sends,
                )
            })
            .collect();
        Ok(Look {
            size,
            seen,
            elements,
            text,
            sends: send_rule(&url),
            policy: policy_name(&url),
            cut: false,
            url,
            touched_at: place_in(&marks, touched),
            took: start.elapsed(),
        })
    })
}

// ── What agents were given ──────────────────────────────────────────────────────────────────────────────────────

/// What kind of answer an agent was given about a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GivenKind {
    /// Its elements, as a first look gives them.
    View,
    /// What changed since the look before.
    Changes,
    /// The elements with some words.
    Found(String),
    /// The page's words.
    Reading,
    /// What came up or changed after its action, as the action's answer says it.
    Appeared,
}

/// An answer an agent was given about a page.
#[derive(Debug, Clone)]
struct Given {
    id: u64,
    agent: String,
    at: SystemTime,
    find: Option<String>,
    /// Taken for an action's answer, which says what changed.
    after: bool,
    /// `tree.view`'s result, or `tree.read`'s, as it went back.
    result: Value,
    bytes: usize,
}

/// The answers kept for a page: the last few, and this many bytes of them at most (the last one whatever its size).
const GIVEN_KEPT: usize = 12;
const GIVEN_BYTES: usize = 512 << 10;

static GIVEN: Mutex<Option<HashMap<PageId, VecDeque<Given>>>> = Mutex::new(None);

/// What an agent's action last aimed at on a page, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touched {
    pub agent: String,
    pub node: u32,
    pub when: Instant,
}

static TOUCHED: Mutex<Option<HashMap<PageId, Touched>>> = Mutex::new(None);

/// A call of an agent ended with `result` (what goes back to it): kept if it told the agent of a page, or acted on an
/// element. `script`: a script's or a workflow's own call, whose answer the agent isn't given.
pub(super) fn note(agent: &AgentId, name: &str, params: &Value, result: &Value, script: bool) {
    let Some(page) = params
        .get("page")
        .and_then(Value::as_str)
        .map(|p| PageId(p.to_string()))
    else {
        return;
    };
    // A client's own look (`peek`) isn't an answer its agent is given, but for the one an action's answer takes its "new
    // or changed" from.
    let own = params.get("peek").and_then(Value::as_bool) == Some(true);
    let after = own && name == m::TreeView::NAME && delta_of(result).is_some_and(|d| appeared(&d));
    let told = (name == m::TreeView::NAME || name == m::TreeRead::NAME) && (!own || after);
    if told && !script {
        static IDS: AtomicU64 = AtomicU64::new(1);
        let given = Given {
            id: IDS.fetch_add(1, Ordering::Relaxed),
            agent: agent.0.clone(),
            at: SystemTime::now(),
            find: params
                .get("find")
                .and_then(Value::as_str)
                .map(str::to_string),
            after,
            bytes: result.to_string().len(),
            result: result.clone(),
        };
        let mut all = GIVEN.lock().unwrap_or_else(|e| e.into_inner());
        let kept = all
            .get_or_insert_with(HashMap::new)
            .entry(page.clone())
            .or_default();
        kept.push_back(given);
        while kept.len() > 1
            && (kept.len() > GIVEN_KEPT
                || kept.iter().map(|g| g.bytes).sum::<usize>() > GIVEN_BYTES)
        {
            kept.pop_front();
        }
    } else if name.starts_with("act.") {
        let number = |v: &Value| v.get("ref").and_then(Value::as_u64);
        let node = params
            .get("target")
            .and_then(number)
            .or_else(|| result.get("resolved").and_then(Value::as_u64))
            .or_else(|| {
                let fields = params.get("fields")?.as_array()?;
                number(fields.last()?.get("target")?)
            });
        let Some(node) = node else { return };
        TOUCHED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_or_insert_with(HashMap::new)
            .insert(
                page.clone(),
                Touched {
                    agent: agent.0.clone(),
                    node: node as u32,
                    when: Instant::now(),
                },
            );
    } else {
        return;
    }
    crate::inspector::agent_was_there(&page);
}

/// The changes in a `tree.view` result.
fn delta_of(result: &Value) -> Option<pw_protocol::delta::TreeDelta> {
    serde_json::from_value(result.get("delta")?.clone()).ok()
}

/// Whether an action's answer names them.
fn appeared(delta: &pw_protocol::delta::TreeDelta) -> bool {
    pw_mcp::server::appeared_words(delta).is_some()
}

/// The page is gone, or no longer the agent's: what is kept about it goes.
pub(super) fn forget(page: &PageId) {
    if let Some(all) = &mut *GIVEN.lock().unwrap_or_else(|e| e.into_inner()) {
        all.remove(page);
    }
    if let Some(all) = &mut *TOUCHED.lock().unwrap_or_else(|e| e.into_inner()) {
        all.remove(page);
    }
}

pub fn touched(page: &PageId) -> Option<Touched> {
    let all = TOUCHED.lock().unwrap_or_else(|e| e.into_inner());
    all.as_ref()?.get(page).cloned()
}

/// An answer in a list of them.
#[derive(Debug, Clone, Serialize)]
pub struct GivenRow {
    pub id: u64,
    pub agent: String,
    /// Milliseconds since 1970.
    pub at: u64,
    pub kind: GivenKind,
}

/// The answers agents were given about a page, the oldest first.
pub fn given(page: &PageId) -> Vec<GivenRow> {
    let all = GIVEN.lock().unwrap_or_else(|e| e.into_inner());
    let Some(kept) = all.as_ref().and_then(|a| a.get(page)) else {
        return Vec::new();
    };
    kept.iter()
        .map(|g| GivenRow {
            id: g.id,
            agent: g.agent.clone(),
            at: g
                .at
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64),
            kind: g.kind(),
        })
        .collect()
}

impl Given {
    fn kind(&self) -> GivenKind {
        match &self.find {
            _ if self.result.get("nodes").is_none() => GivenKind::Reading,
            Some(words) => GivenKind::Found(words.clone()),
            None if self.after => GivenKind::Appeared,
            None if self.result.get("delta").is_some() => GivenKind::Changes,
            None => GivenKind::View,
        }
    }
}

/// One of the answers agents were given about `page`: its words, its elements, and where those are on the page now.
/// Not on the main thread.
pub fn show_given(page: &PageId, id: u64) -> Option<Look> {
    let given = {
        let all = GIVEN.lock().unwrap_or_else(|e| e.into_inner());
        all.as_ref()?
            .get(page)?
            .iter()
            .find(|g| g.id == id)?
            .clone()
    };
    let start = Instant::now();
    let pg = page.clone();
    let url = on_main(move |_| Ok(existing(&pg)?.page().ok().flatten().and_then(|p| p.url())))
        .ok()
        .flatten()
        .unwrap_or_default();
    let mut shown = Look {
        size: [0.0, 0.0],
        seen: [0.0, 0.0, 1.0],
        elements: Vec::new(),
        text: String::new(),
        sends: send_rule(&url),
        policy: policy_name(&url),
        cut: false,
        url,
        touched_at: None,
        took: Duration::ZERO,
    };
    if given.kind() == GivenKind::Reading {
        let r: m::TreeReadResult = serde_json::from_value(given.result).ok()?;
        shown.text = pw_mcp::server::read_words(&r, given.find.as_deref());
        shown.cut = r.blob.is_some();
        if let Some(node) = touched(page).map(|t| t.node) {
            let agent = AgentId(given.agent);
            let (marks, seen) = trial(page, || marks_of(&agent, page, vec![node]));
            shown.seen = seen;
            shown.touched_at = place_in(&marks, Some(node));
        }
        shown.took = start.elapsed();
        return Some(shown);
    }
    let after = given.after;
    let view: m::TreeViewResult = serde_json::from_value(given.result).ok()?;
    if after {
        (shown.text, shown.cut) = pw_mcp::server::appeared_words(view.delta.as_ref()?)?;
    } else {
        shown.text = pw_mcp::server::view_words(&view, given.find.as_deref());
        // (The words of what changed never say it.)
        shown.cut = view.truncated && view.delta.is_none();
    }
    shown.size = [view.viewport[0], view.viewport[1]];
    let lines = lines_of(&shown.text);
    let mut nodes = Vec::new();
    flat(&view.nodes, &mut nodes);
    if let Some(d) = &view.delta {
        // Only the ones the words name: one that merely moved is told by its number.
        flat(&d.upserted, &mut nodes);
        nodes.retain(|n| lines.contains_key(&n.node.0));
    }
    let agent = AgentId(given.agent.clone());
    let of: Vec<u32> = nodes.iter().map(|n| n.node.0).collect();
    let touched = touched(page).map(|t| t.node);
    let mut shown_of = of.clone();
    shown_of.extend(touched.filter(|t| !of.contains(t)));
    // Where they are now: an element that is gone, or in a document that is, has no place.
    let ((marks, seen), sends) = trial(page, || {
        (marks_of(&agent, page, shown_of), sends_of(&agent, page, of))
    });
    shown.elements = nodes
        .into_iter()
        .map(|n| {
            let line = lines.get(&n.node.0).copied().unwrap_or_default();
            element(n, &view.headings, line, true, &marks, &sends)
        })
        .collect();
    shown.seen = seen;
    shown.touched_at = place_in(&marks, touched);
    shown.took = start.elapsed();
    Some(shown)
}

/// What is at a point of the page (its viewport's CSS pixels) that isn't in an agent's list, as `whatAt` in control.js
/// tells it. Not on the main thread.
pub fn what_at(page: &PageId, x: f64, y: f64) -> Rpc<Value> {
    let agent = AgentId("inspector".to_string());
    let mut at: Value = trial(page, || {
        helper(&agent, page, "whatAt", json!({ "x": x, "y": y }))
    })?;
    // The page's own words: masked as in every answer.
    crate::net::mask_json(&mut at);
    Ok(at)
}

/// Whether the page tells the browser when it changes or is scrolled (`tell` in control.js), for the inspector open
/// on it: to its own channel (`PageEvent::Inspected`). Main thread.
pub fn watch(page: &Page, on: bool) {
    let call = format!("JSON.stringify(globalThis.__pw.tell({{ on: {on} }}))");
    let body = match on {
        true => format!("if (!globalThis.__pw) {{\n{HELPERS}\n}}\nreturn {call};"),
        // Without the helpers there is nothing to end.
        false => format!("return globalThis.__pw ? {call} : '';"),
    };
    page.call_isolated(&body, |_| {});
}

/// Scrolls the page so that an element is in view, for the user (their own tab, or one they took over). Main thread.
pub fn bring(page: &Page, node: u32) {
    let body = format!(
        "return globalThis.__pw ? JSON.stringify(globalThis.__pw.bring({{ ref: {node} }})) : '';"
    );
    page.call_isolated(&body, |_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(n: u32) -> PageId {
        PageId(format!("p9.{n}"))
    }

    #[test]
    fn a_line_is_found_by_its_number() {
        let text = "state s:1\n— on screen —\n## Coffee\n[3] link \"[7] of them\" → /a\n… 2 more here\n[12] button \"Add\"";
        let lines = lines_of(text);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[&3], "[3] link \"[7] of them\" → /a");
        assert_eq!(lines[&12], "[12] button \"Add\"");
    }

    #[test]
    fn answers_are_kept_a_few_and_bounded() {
        let (agent, page) = (AgentId("a".into()), page(1));
        let params = json!({ "page": page.0 });
        for n in 0..20 {
            note(
                &agent,
                m::TreeView::NAME,
                &params,
                &json!({ "state": n.to_string(), "nodes": [] }),
                false,
            );
        }
        let rows = given(&page);
        assert_eq!(rows.len(), GIVEN_KEPT);
        assert!(rows.windows(2).all(|w| w[0].id < w[1].id));
        // One bigger than all that may be kept: alone.
        note(
            &agent,
            m::TreeRead::NAME,
            &params,
            &json!({ "state": "", "text": "x".repeat(GIVEN_BYTES) }),
            false,
        );
        let rows = given(&page);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, GivenKind::Reading);
        forget(&page);
        assert!(given(&page).is_empty());
    }

    #[test]
    fn a_clients_own_look_and_a_scripts_are_no_answers() {
        let (agent, page) = (AgentId("a".into()), page(2));
        let view = json!({ "state": "", "nodes": [] });
        let peek = json!({ "page": page.0, "peek": true });
        note(&agent, m::TreeView::NAME, &peek, &view, false);
        note(
            &agent,
            m::TreeView::NAME,
            &json!({ "page": page.0 }),
            &view,
            true,
        );
        note(
            &agent,
            m::TreeRead::NAME,
            &peek,
            &json!({ "state": "", "text": "short" }),
            false,
        );
        // The look an action's answer takes its "new or changed" from is one only when there is something to say.
        let node = |n: u32| {
            json!({ "ref": n, "role": "button", "name": "Late offer", "box": [0, 0, 9, 9], "ops": [],
                "state": { "enabled": true, "visible": true, "in_viewport": true, "focused": false } })
        };
        let after = |moved: Value| {
            json!({ "state": "", "nodes": [],
                "delta": { "upserted": [node(4)], "removed": [], "moved": moved, "order": [4] } })
        };
        note(&agent, m::TreeView::NAME, &peek, &after(json!([4])), false);
        assert!(given(&page).is_empty());
        note(&agent, m::TreeView::NAME, &peek, &after(json!([])), false);
        let rows = given(&page);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, GivenKind::Appeared);
        forget(&page);
        // A script's press counts: it touched the page.
        let press = json!({ "page": page.0, "target": { "ref": 7 } });
        note(&agent, "act.click", &press, &json!({}), true);
        assert_eq!(touched(&page).map(|t| t.node), Some(7));
        forget(&page);
        assert_eq!(touched(&page), None);
    }

    #[test]
    fn a_look_keeps_its_numbers_to_itself_and_asks_only_what_reads() {
        let page = page(3);
        assert!(!running());
        trial(&page, || {
            assert!(running());
            assert!(asking("view").unwrap().is_some());
            assert!(asking("fill").is_err());
            told(5, None);
            told(9, Some(77));
            assert_eq!(frame_of(4), None);
            assert_eq!(frame_of(5), Some(77));
            assert_eq!(frame_of(8), Some(77));
            assert_eq!(frame_of(9), None);
        });
        assert!(!running());
        assert_eq!(ref_floor(&page), 1, "the tab's own numbers are untouched");
        assert!(asking("fill").unwrap().is_none());
    }
}
