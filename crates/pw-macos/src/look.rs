//! What the Agent Inspector shows of a page: what an agent is given of it now (`look`). What agents were given, and what
//! they did, is in `steps`.
//!
//! A look is an agent's own, by the same code, at whatever tab the user has the inspector open on, and no agent can
//! tell that it happened: an element without a number is shown with the one an agent's look would give it now, and
//! what an agent's calls keep for a tab (its ref floor, the refs handed out in frames of other sites, those frames'
//! places, the base its next `since` is told against) is kept here instead and dropped with the look (`trial` in
//! control.js is the page's side of it). It asks the page only what reads it (`OPS`).
//!
//! What a look finds stays in the browser: it goes to the inspector's panel, never to an agent or off the Mac.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Condvar;

use serde::Deserialize;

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
    "mainHeading",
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

/// The frames of other sites this look read.
fn frames() -> Vec<u64> {
    TRIAL.with(|t| {
        let t = t.borrow();
        t.as_ref()
            .map(|t| t.places.keys().copied().collect())
            .unwrap_or_default()
    })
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
    // As tall as its page for a moment, for an agent's picture of the whole of it: not how it stands.
    if crate::webview::stretched(live.webview()).is_some() {
        return Err(busy());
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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
        match Self::named(&n.role) {
            Some(Kind::Link) => Kind::Link,
            _ if n.ops.iter().any(|o| o == "fill") => Kind::Field,
            Some(kind) => kind,
            // Told because of what is in it or what it says, not to be pressed.
            None if n.ops.is_empty() => Kind::Group,
            None => Kind::Button,
        }
    }

    /// By its role alone, where that says it.
    pub fn named(role: &str) -> Option<Self> {
        Some(match role {
            "link" => Kind::Link,
            "textbox" | "searchbox" | "combobox" | "spinbutton" => Kind::Field,
            "radio" | "checkbox" | "switch" | "option" | "tab" | "menuitemradio"
            | "menuitemcheckbox" => Kind::Choice,
            "button" | "menuitem" | "summary" => Kind::Button,
            _ => return None,
        })
    }
}

/// Where an element is, by the page's scroll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Above,
    On,
    Below,
}

/// One element of a page as the inspector shows it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Element {
    #[serde(rename = "ref")]
    pub node: u32,
    pub kind: Kind,
    pub role: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// It is in the answer shown: an agent's first look has it.
    pub told: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub covered: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checked: bool,
    /// What else it says of itself (`NodeState::aria`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub says: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub focused: bool,
    pub place: Place,
    /// A press on it sends, posts, buys or deletes, and what about it says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sends: Option<Sends>,
    /// The site of the frame it is in, where that is another site's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    /// Its line in the agent's words.
    pub line: String,
    /// Where it shows on the screen now, in the page's viewport (a link over two lines has two boxes): none when it
    /// doesn't.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at: Vec<[f64; 4]>,
    #[serde(default, skip_serializing_if = "is_zero")]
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
    /// The page's state token, its scroll, and the number from which on this look's numbers are its own: an element with a
    /// lower one had it already.
    #[serde(skip)]
    pub state: String,
    #[serde(skip)]
    pub scroll: [f64; 2],
    #[serde(skip)]
    pub floor: u32,
    /// The frames of other sites that were read for it, by WebKit's ids.
    #[serde(skip)]
    pub frames: Vec<u64>,
    /// Where what an agent touched last shows, and its corners' radius, whether or not the answer has it.
    #[serde(skip)]
    pub touched_at: Option<([f64; 4], f64)>,
    /// How long the page was busy with it, for the pace of the next one.
    #[serde(skip)]
    pub took: Duration,
}

impl Look {
    pub(super) fn stand(&self) -> steps::Stand {
        steps::Stand {
            size: self.size,
            scroll: self.scroll,
            seen: self.seen,
        }
    }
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

/// The page's main heading and its address.
pub fn ends_at(page: &PageId) -> Rpc<(String, String)> {
    #[derive(serde::Deserialize)]
    struct Heading {
        text: String,
    }
    let of = page.clone();
    let url = on_main(move |_| Ok(open_page(&of)?.0.url().unwrap_or_default()))?;
    let agent = AgentId("inspector".into());
    let _alone = Alone::on(page);
    let heading: Heading = trial(page, || helper(&agent, page, "mainHeading", Value::Null))?;
    Ok((heading.text, url))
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
        says: n.state.aria.clone(),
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

/// One look at a time on a page: the page keeps the numbers of one (`tried` in control.js), and a second would take them
/// from the first.
struct Alone(PageId);

static LOOKED_AT: Mutex<Vec<PageId>> = Mutex::new(Vec::new());
static LOOK_OVER: Condvar = Condvar::new();

impl Alone {
    /// Waits for the other look to be over.
    fn on(page: &PageId) -> Self {
        let looked_at = LOOKED_AT.lock().unwrap_or_else(|e| e.into_inner());
        let mut free = LOOK_OVER
            .wait_while(looked_at, |of| of.contains(page))
            .unwrap_or_else(|e| e.into_inner());
        free.push(page.clone());
        Self(page.clone())
    }
}

impl Drop for Alone {
    fn drop(&mut self) {
        let mut looked_at = LOOKED_AT.lock().unwrap_or_else(|e| e.into_inner());
        looked_at.retain(|p| *p != self.0);
        LOOK_OVER.notify_all();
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
pub(super) fn lines_of(text: &str) -> HashMap<u32, &str> {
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
    let _alone = Alone::on(page);
    let start = Instant::now();
    let agent = AgentId(owner.unwrap_or("inspector").to_string());
    let floor = ref_floor(page);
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
        let touched = steps::touched(page).map(|t| t.node);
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
            state: first.state.0.clone(),
            scroll: [first.viewport[2], first.viewport[3]],
            floor,
            frames: frames(),
            url,
            touched_at: place_in(&marks, touched),
            took: start.elapsed(),
        })
    })
}

/// What is at a point of the page (its viewport's CSS pixels) that isn't in an agent's list, as `whatAt` in control.js
/// tells it. Not on the main thread.
pub fn what_at(page: &PageId, x: f64, y: f64) -> Rpc<Value> {
    let _alone = Alone::on(page);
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
        true => format!("{HELPERS}\nreturn {call};"),
        // Without the helpers there is nothing to end.
        false => format!("return {HELPERS_HERE} ? {call} : '';"),
    };
    page.call_isolated(&body, |_| {});
}

/// Scrolls the page so that an element is in view, for the user (their own tab, or one they took over). Main thread.
pub fn bring(page: &Page, node: u32) {
    let body = format!(
        "return {HELPERS_HERE} ? JSON.stringify(globalThis.__pw.bring({{ ref: {node} }})) : '';"
    );
    page.call_isolated(&body, |_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_found_by_its_number() {
        let text = "state s:1\n— on screen —\n## Coffee\n[3] link \"[7] of them\" → /a\n… 2 more here\n[12] button \"Add\"";
        let lines = lines_of(text);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[&3], "[3] link \"[7] of them\" → /a");
        assert_eq!(lines[&12], "[12] button \"Add\"");
    }

    #[test]
    fn a_look_keeps_its_numbers_to_itself_and_asks_only_what_reads() {
        let page = PageId("p9.3".into());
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

    #[test]
    fn a_page_is_looked_at_by_one_at_a_time() {
        let page = PageId("p9.4".into());
        let first = Alone::on(&page);
        // Another page's look doesn't wait.
        drop(Alone::on(&PageId("p9.5".into())));
        let (tx, rx) = mpsc::channel();
        let second = std::thread::spawn(move || {
            let _second = Alone::on(&page);
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        drop(first);
        rx.recv_timeout(Duration::from_secs(10)).unwrap();
        second.join().unwrap();
    }
}
