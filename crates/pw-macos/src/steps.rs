//! What agents did on each page, step by step, for the user who looks over their shoulder (the Agent Inspector): each
//! call with its answer, and the page as it was before and after it.
//!
//! All of it is in memory and goes with the tab. No agent can read it, nothing of it is written to disk or leaves the
//! Mac. (`crate::journal` is what stays: the calls alone, without pictures, answers or what was typed.)
//!
//! A call is a step when its agent decided on it (`counts`). What an agent's tools ask on their own right after it, to
//! say what came of it, is that step's answer; a script and a workflow have a step of their own before the ones they
//! make.
//!
//! The page is remembered when it has been calm for a moment after a step (`remember`): a picture, painted by the page
//! itself and made into JPEG on another thread, and a look (`look`), which no agent can tell happened. While its agent
//! thinks, it is remembered anew: the page may go on loading (`LATER`). Of an agent that goes on before the first of that,
//! the page is pictured right before its next action (`page_is`), for a small part of its time at most. What an action did
//! is never in the moment before it (`Taking`).

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::Read as _;
use std::time::SystemTime;

use super::look::{self, Element, Kind, Place, SendRule};
use super::*;
use crate::step_words::{self as words, Aim, Fact, How, Sentence, State, fact};

/// How many steps are kept of a page.
const STEPS_KEPT: usize = 300;
/// What its pictures, elements and answers may take, and all pages' together: the oldest go first.
const PAGE_BYTES: usize = 8 << 20;
const ALL_BYTES: usize = 64 << 20;
/// No call for this long: nobody waits for the page.
const CALM: Duration = Duration::from_millis(60);
/// A look that begins this soon after a step ended is the tools' own: it says what came of the step.
const FOLLOWS: Duration = Duration::from_millis(150);
/// Of a tab's pictures this many stay when memory is short.
const PICTURES_EASED: usize = 12;
/// How wide a picture is at most, in pixels, and how good.
const WIDTH: f64 = 1600.0;
const QUALITY: f64 = 0.8;
/// Remembering the page was in an agent's way: not again for this many times as long as it took.
const PART: u32 = 20;
/// How long after a step the page is looked at once more while nothing else is done on it: what was asked for may come
/// late, pictures load, a notice comes up. The first only where there was hardly anything on the picture yet.
const LATER: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_millis(1500),
    Duration::from_secs(5),
];
/// That is a picture with this many pixels for each of its bytes, or more (one of nothing has about 60).
const EMPTY: usize = 50;
/// An answer's elements that came up are told by name when there are this few.
const NAMED: usize = 1;

// ── What is kept ────────────────────────────────────────────────────────────────────────────────────────────────

/// What is kept of a page.
#[derive(Default)]
struct Tab {
    steps: VecDeque<Step>,
    moments: VecDeque<Moment>,
    /// The page's title and address when an agent last called on it.
    title: String,
    url: String,
    /// Agents' calls under way on it.
    going: usize,
    /// A step ended since the page was last remembered.
    owed: bool,
    /// A thread is at it, or waits to be; it is taking a moment; a picture is being painted.
    remembering: bool,
    taking: Option<Taking>,
    painting: bool,
    /// Not remembered before this.
    rest: Option<Instant>,
    /// The moment after the last step is to be looked at once more.
    again: Option<Again>,
    /// The user took it over from its agent: what they do there isn't remembered.
    theirs: bool,
    /// The frames of other sites the last look read, by WebKit's ids.
    frames: Vec<u64>,
    touched: Option<Touched>,
}

/// How far a moment is that a thread takes. The page does what it is asked in turn: once it was asked to paint, what an
/// action does to it comes after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taking {
    Looks,
    /// An action began, or the user got to the page, before it was asked to paint: what is known of it may be of after that.
    Late,
    Paints,
}

/// The moment after a step is taken anew, for the `nth` time of `LATER`.
#[derive(Debug, Clone, Copy)]
struct Again {
    after: u64,
    nth: usize,
    at: Instant,
}

/// What an agent's action last aimed at on a page, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touched {
    pub agent: String,
    pub node: u32,
    pub when: Instant,
}

/// One step.
#[derive(Clone)]
struct Step {
    /// Rising, over all pages.
    id: u64,
    /// `None`: the user's own (they took the tab over, or gave it back).
    agent: Option<String>,
    method: String,
    /// As the journal keeps them (`redact`).
    params: Value,
    /// The script or the workflow run it was made by.
    run: Option<String>,
    /// The last of the steps a script or a workflow made here, for its own step; else the step itself.
    last: u64,
    at: SystemTime,
    start: Instant,
    ended: Option<Instant>,
    state: State,
    aim: Option<Aim>,
    /// Where the element was when it was aimed at: its box in the viewport, and the page's scroll then.
    place: Option<([f64; 4], [f64; 2])>,
    /// Where it led.
    url: Option<String>,
    /// The page it was on, by its title: steps on one page stand together.
    on: String,
    /// The user was asked about it, and what they said so far.
    asked: Option<Option<Said>>,
    failed: Option<Failed>,
    effects: Value,
    /// What the call itself answered, and what the tools looked at to say what came of it.
    answer: Option<Answer>,
    look: Option<Answer>,
    /// The words of the page it led to, when they are few.
    text: Option<String>,
}

/// What the user said to a question about a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Said {
    Yes,
    No,
    /// Nothing, in the time there was.
    Nothing,
}

impl Said {
    /// As the journal has it.
    pub(super) fn word(self) -> &'static str {
        match self {
            Said::Yes => "yes",
            Said::No => "no",
            Said::Nothing => "nothing",
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Failed {
    kind: String,
    reason: Option<String>,
    over: Option<String>,
    /// As the agent was told.
    words: String,
}

/// An answer an agent got.
#[derive(Clone)]
struct Answer {
    method: String,
    params: Value,
    at: SystemTime,
    kept: Kept,
}

/// Packed on the thread that remembers the page: the agent doesn't wait for it.
#[derive(Clone)]
enum Kept {
    Whole(Arc<Value>),
    Packed(Arc<Vec<u8>>),
}

/// A page as it was at one moment.
#[derive(Clone)]
struct Moment {
    /// The last step that had ended (0: none).
    after: u64,
    at: SystemTime,
    title: String,
    url: String,
    stand: Stand,
    /// The page's ground was dark.
    dark: bool,
    /// What showed, as JPEG.
    picture: Option<Arc<Vec<u8>>>,
    /// What a look found.
    seen: Option<Arc<Seen>>,
}

/// Where a page stood: its viewport's size, its scroll, and the part of the viewport that showed (its corner, and how much
/// larger than laid out: a pinch magnified it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stand {
    pub size: [f64; 2],
    pub scroll: [f64; 2],
    pub seen: [f64; 3],
}

struct Seen {
    state: String,
    /// Elements with a lower number had it for the agent already; the others were numbered for this look alone.
    floor: u32,
    sends: SendRule,
    policy: Option<&'static str>,
    /// `Vec<Element>`, packed.
    elements: Vec<u8>,
}

static TABS: std::sync::LazyLock<Mutex<HashMap<PageId, Tab>>> =
    std::sync::LazyLock::new(Default::default);

fn tabs() -> std::sync::MutexGuard<'static, HashMap<PageId, Tab>> {
    TABS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Something changed that a thread at `remember` may wait for.
static WAKES: std::sync::Condvar = std::sync::Condvar::new();

/// A script or a workflow under way.
struct Run {
    agent: String,
    method: String,
    params: Value,
    at: SystemTime,
    start: Instant,
    /// Its step on each page it did something on.
    on: Vec<(PageId, u64)>,
}

/// By the ids their calls carry.
static RUNS: std::sync::LazyLock<Mutex<HashMap<String, Arc<Mutex<Run>>>>> =
    std::sync::LazyLock::new(Default::default);

/// The call of an agent this thread is making, when it counts.
struct Now {
    agent: String,
    method: String,
    params: Value,
    run: Option<String>,
    /// A look its tools took on their own.
    peek: bool,
    at: SystemTime,
    start: Instant,
    /// The user was asked about it, and what they said so far, before it had a step.
    asked: Option<Option<Said>>,
    /// Its page and its step, once it began there; `true` when it is a look that is part of that step's answer.
    kept: Option<(PageId, u64, bool)>,
}

impl Now {
    /// The words of the page an action led to, which its tools read to give along when they are few.
    fn is_text(&self) -> bool {
        self.peek && self.method == m::TreeRead::NAME
    }
}

thread_local! {
    static NOW: RefCell<Option<Now>> = const { RefCell::new(None) };
    static RUN: RefCell<Option<Arc<Mutex<Run>>>> = const { RefCell::new(None) };
    /// The step the user just said yes to: the call that comes goes on with it.
    static SAID_YES: Cell<Option<u64>> = const { Cell::new(None) };
}

fn next_id() -> u64 {
    static IDS: AtomicU64 = AtomicU64::new(1);
    IDS.fetch_add(1, Ordering::Relaxed)
}

/// Whether steps are kept at all: a browser without windows has nobody to show them to.
fn on() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        // (To measure what they cost an agent.)
        let off = cfg!(feature = "test-hooks") && std::env::var_os("PUROWSER_NO_STEPS").is_some();
        !off && !crate::app::headless()
    });
    *ON
}

fn is_look(method: &str) -> bool {
    method == m::TreeView::NAME || method == m::TreeRead::NAME
}

/// A call that may leave another page in the tab than the one it was made on.
fn leads(method: &str) -> bool {
    matches!(
        method,
        "page.open" | "page.navigate" | "page.back" | "page.forward" | "page.reload"
    )
}

/// Whether a call is something its agent decided on. Of a script or a workflow only what it did: what it looked at is its
/// own business, and its answer says what came of it.
fn counts(method: &str, in_run: bool) -> bool {
    let looks = is_look(method)
        || matches!(
            method,
            "tree.extract" | "page.screenshot" | "wait.text" | "wait.selector" | "net.fetch"
        );
    method != m::PageClose::NAME
        && (is_action(method) || method == m::PageAskHelp::NAME || (looks && !in_run))
}

fn millis(at: SystemTime) -> u64 {
    at.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn pack(v: &impl Serialize) -> Vec<u8> {
    let mut to = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    let _ = serde_json::to_writer(&mut to, v);
    to.finish().unwrap_or_default()
}

fn unpack<T: DeserializeOwned>(packed: &[u8]) -> Option<T> {
    let mut text = String::new();
    flate2::read::DeflateDecoder::new(packed)
        .read_to_string(&mut text)
        .ok()?;
    serde_json::from_str(&text).ok()
}

impl Kept {
    fn value(&self) -> Option<Arc<Value>> {
        match self {
            Kept::Whole(v) => Some(v.clone()),
            Kept::Packed(p) => unpack::<Value>(p).map(Arc::new),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Kept::Whole(_) => 0,
            Kept::Packed(p) => p.len(),
        }
    }
}

impl Answer {
    fn of(now: &Now, result: &Value) -> Self {
        let mut result = result.clone();
        // A picture is told, not kept a second time.
        if now.method == m::PageScreenshot::NAME
            && let Some(o) = result.as_object_mut()
        {
            o.remove("data");
        }
        Self {
            method: now.method.clone(),
            params: now.params.clone(),
            at: SystemTime::now(),
            kept: Kept::Whole(Arc::new(result)),
        }
    }

    /// A look its tools took on their own, for what changed.
    fn is_peek(&self) -> bool {
        self.params.get("peek") == Some(&Value::Bool(true))
    }

    /// In the words of the tools, and whether there was more than they say.
    fn words(&self) -> Option<(String, bool)> {
        let v = self.kept.value()?;
        if self.method == m::TreeView::NAME && self.is_peek() {
            return pw_mcp::server::appeared_words(&delta_of(&v)?);
        }
        let words = pw_mcp::server::answer_words(&self.method, &self.params, &v)
            .unwrap_or_else(|| v.to_string());
        let cut = match self.method.as_str() {
            // (The words of what changed never say that there is more.)
            m::TreeView::NAME => v["truncated"] == Value::Bool(true) && v.get("delta").is_none(),
            m::TreeRead::NAME => v.get("blob").is_some_and(|b| !b.is_null()),
            _ => false,
        };
        Some((words, cut))
    }
}

/// The changes in a `tree.view` result.
fn delta_of(result: &Value) -> Option<pw_protocol::delta::TreeDelta> {
    serde_json::from_value(result.get("delta")?.clone()).ok()
}

impl Step {
    fn of(now: &Now, on: String) -> Self {
        let id = next_id();
        Self {
            id,
            agent: Some(now.agent.clone()),
            method: now.method.clone(),
            params: now.params.clone(),
            run: now.run.clone(),
            last: id,
            at: now.at,
            start: now.start,
            ended: None,
            state: State::Going,
            aim: None,
            place: None,
            url: None,
            on,
            asked: now.asked,
            failed: None,
            effects: Value::Null,
            answer: None,
            look: None,
            text: None,
        }
    }

    /// How long ago the last of its answer went back.
    fn answered(&self) -> Option<Duration> {
        let last = self.look.as_ref().or(self.answer.as_ref())?;
        last.at.elapsed().ok()
    }

    /// Whether `now` is this step made again, now that something held is to go ahead.
    fn goes_on_with(&self, now: &Now) -> bool {
        let same = |p: &Value| {
            let mut p = p.clone();
            if let Some(o) = p.as_object_mut() {
                for key in ["confirm", "request_id", "expect_state", "timeout_ms"] {
                    o.remove(key);
                }
            }
            p
        };
        self.state == State::Held
            && self.agent.as_deref() == Some(&now.agent)
            && self.method == now.method
            && same(&self.params) == same(&now.params)
    }

    /// Whether the page may be another after it.
    fn changes(&self) -> bool {
        is_action(&self.method) || self.agent.is_none() || self.method == m::PageAskHelp::NAME
    }

    fn sentence(&self) -> Sentence {
        words::sentence(
            &self.method,
            &self.params,
            self.aim.as_ref(),
            self.url.as_deref(),
            self.state,
        )
    }
}

impl Tab {
    /// What the page is called: its title, or its site while it has none.
    fn name(&self) -> String {
        match self.title.trim() {
            "" => words::host(&self.url),
            title => title.to_string(),
        }
    }

    fn step(&mut self, id: u64) -> Option<&mut Step> {
        self.steps.iter_mut().rev().find(|s| s.id == id)
    }

    fn push(&mut self, step: Step) -> u64 {
        let id = step.id;
        self.steps.push_back(step);
        if self.steps.len() > STEPS_KEPT {
            self.steps.pop_front();
        }
        id
    }

    /// The step of `now`, after the one of the run that makes it if it is the run's first here.
    fn push_of(&mut self, page: &PageId, now: &Now) -> u64 {
        let on = self.name();
        let run = now.run.as_ref().and_then(|id| {
            let runs = RUNS.lock().unwrap_or_else(|e| e.into_inner());
            runs.get(id).cloned()
        });
        let own = run.map(|run| {
            let mut run = run.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, id)) = run.on.iter().find(|(p, _)| p == page) {
                return *id;
            }
            let own = Now {
                agent: run.agent.clone(),
                method: run.method.clone(),
                params: run.params.clone(),
                run: None,
                peek: false,
                at: run.at,
                start: run.start,
                asked: None,
                kept: None,
            };
            let id = self.push(Step::of(&own, on.clone()));
            run.on.push((page.clone(), id));
            id
        });
        let id = self.push(Step::of(now, on));
        if let Some(own) = own.and_then(|own| self.step(own)) {
            own.last = id;
        }
        id
    }

    fn bytes(&self) -> usize {
        let moments = self.moments.iter().map(Moment::bytes).sum::<usize>();
        let answers = self
            .steps
            .iter()
            .flat_map(|s| s.answer.iter().chain(&s.look))
            .map(|a| a.kept.bytes())
            .sum::<usize>();
        moments + answers
    }

    /// Its oldest moment goes, or when there is none its oldest step; `false` when there is nothing left to go.
    fn lose_one(&mut self) -> bool {
        self.moments.pop_front().is_some() || self.steps.pop_front().is_some()
    }

    fn remember(&mut self, mut moment: Moment) {
        if let Some(last) = self.moments.back() {
            // Its elements weren't looked for, but it shows the very same as when they were, and nothing was done since.
            let since = |s: &&Step| s.id > last.after && s.id <= moment.after;
            let done = self.steps.iter().filter(since).any(Step::changes);
            if moment.seen.is_none() && !done && last.shows_the_same(&moment) {
                (moment.picture, moment.seen) = (last.picture.clone(), last.seen.clone());
            }
            // The same moment, taken anew.
            if last.after == moment.after {
                self.moments.pop_back();
            }
        }
        self.title = moment.title.clone();
        self.url = moment.url.clone();
        let (name, after) = (self.name(), moment.after);
        if let Some(step) = self.step(after).filter(|s| leads(&s.method)) {
            step.on = name;
        }
        self.moments.push_back(moment);
    }
}

impl Moment {
    fn bytes(&self) -> usize {
        self.picture.as_ref().map_or(0, |p| p.len())
            + self.seen.as_ref().map_or(0, |s| s.elements.len())
    }

    fn elements(&self) -> Option<Vec<Element>> {
        unpack(&self.seen.as_ref()?.elements)
    }

    /// The document it was, in the page's state token.
    fn document(&self) -> Option<&str> {
        self.seen.as_ref()?.state.split('.').next()
    }

    fn shows_the_same(&self, other: &Moment) -> bool {
        self.picture.is_some()
            && self.picture == other.picture
            && self.stand == other.stand
            && (&self.title, &self.url) == (&other.title, &other.url)
    }

    /// Whether `anew`, the same moment taken later, brings nothing this one hasn't.
    fn says_as_much_as(&self, anew: &Moment) -> bool {
        let elements = |m: &Moment| m.seen.as_ref().map(|s| s.elements.clone());
        let less = self.picture.is_some() && anew.picture.is_none();
        less || self.shows_the_same(anew) && elements(self) == elements(anew)
    }

    /// Whether both are of one document: by its address where one of them is only a picture.
    fn is_of(&self, other: &Moment) -> bool {
        match (self.document(), other.document()) {
            (Some(a), Some(b)) => a == b,
            _ => self.url == other.url,
        }
    }
}

/// What is kept fits again.
fn trim(all: &mut HashMap<PageId, Tab>, page: &PageId) {
    if let Some(tab) = all.get_mut(page) {
        while tab.bytes() > PAGE_BYTES && tab.lose_one() {}
    }
    while all.values().map(Tab::bytes).sum::<usize>() > ALL_BYTES {
        let oldest = all
            .values_mut()
            .filter(|t| !t.moments.is_empty())
            .min_by_key(|t| t.moments.front().map(|m| m.at));
        match oldest {
            Some(tab) => tab.moments.pop_front(),
            None => break,
        };
    }
}

/// Something changed in what is kept of a page: an inspector open on it is told.
fn told(page: &PageId) {
    crate::inspector::stepped(page);
}

// ── An agent's calls ────────────────────────────────────────────────────────────────────────────────────────────

/// A call of an agent, from before it is made until its answer goes back.
pub(super) struct Call {
    /// The call this thread was making around it.
    was: Option<Now>,
    over: bool,
}

impl Call {
    /// `script`: the run that makes it.
    pub(super) fn of(agent: &AgentId, method: &str, params: &Value, script: Option<&str>) -> Self {
        let kept = counts(method, script.is_some()) && on() && !batches::serving();
        let now = kept.then(|| Now {
            agent: agent.0.clone(),
            method: method.to_string(),
            params: redact(method, params),
            run: script.map(str::to_string),
            peek: params.get("peek") == Some(&Value::Bool(true)),
            at: SystemTime::now(),
            start: Instant::now(),
            asked: None,
            kept: None,
        });
        Self {
            was: NOW.with(|n| n.replace(now)),
            over: false,
        }
    }

    /// It is over, with what goes back to the agent.
    pub(super) fn ended(mut self, result: &Rpc<Value>) {
        self.over = true;
        if let Some(now) = NOW.with(|n| n.borrow_mut().take()) {
            ended(now, Some(result));
        }
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        let now = NOW.with(|n| n.replace(self.was.take()));
        if let Some(now) = now.filter(|_| !self.over) {
            ended(now, None);
        }
    }
}

/// Whether this thread makes a call that is kept.
pub(super) fn keeps() -> bool {
    NOW.with(|n| n.borrow().is_some())
}

/// A call of its agent is about to be made on this page. `acts`: the call may change it, and the page as the step before it
/// left it is pictured first if it wasn't yet, by the page itself in turn with what the call will ask of it. Main thread.
pub(super) fn page_is(page: &PageId, found: &crate::pages::PageRef, acts: bool) {
    let Ok(info) = found.info() else { return };
    let mut all = tabs();
    let tab = all.entry(page.clone()).or_default();
    (tab.title, tab.url) = (info.title, info.url);
    if !acts {
        return;
    }
    let late = tab.taking == Some(Taking::Looks);
    if late {
        tab.taking = Some(Taking::Late);
    }
    let Some(after) = tab.steps.back().map(|s| s.id) else {
        return;
    };
    let there = tab.moments.back().is_some_and(|m| m.after == after);
    let rests = tab.rest.is_some_and(|r| Instant::now() < r);
    if there || !(tab.owed || late) || tab.painting || tab.theirs || rests {
        return;
    }
    let Ok(live) = look::open_page(page) else {
        return;
    };
    (tab.owed, tab.painting) = (false, true);
    let (title, url) = (tab.title.clone(), tab.url.clone());
    let covers = covers(&tab.frames);
    drop(all);
    let dark = is_dark(&live);
    let (page, asked, at) = (page.clone(), Instant::now(), SystemTime::now());
    live.0.picture(WIDTH, &covers, STAND, move |taken| {
        let took = asked.elapsed();
        let keep = move || {
            let taken = taken.and_then(|(p, s)| Some((p.jpeg(QUALITY)?, stand_of(&s)?)));
            let mut all = tabs();
            let Some(tab) = all.get_mut(&page) else {
                return;
            };
            tab.painting = false;
            tab.rest = Some(Instant::now() + took * PART);
            if let Some((picture, stand)) = taken {
                tab.remember(Moment {
                    after,
                    at,
                    title,
                    url,
                    stand,
                    dark,
                    picture: Some(Arc::new(picture)),
                    seen: None,
                });
                trim(&mut all, &page);
            }
            drop(all);
            told(&page);
        };
        let _ = std::thread::Builder::new()
            .name("pw-steps".into())
            .spawn(keep);
    });
}

/// The call this thread makes goes to `page`, which is its agent's (`page_is`): its step begins.
pub(super) fn begins(page: &PageId) {
    let said_yes = SAID_YES.with(Cell::take);
    let began = NOW.with(|n| {
        let mut now = n.borrow_mut();
        let now = now.as_mut().filter(|n| n.kept.is_none())?;
        let aim = aim_of(&now.agent, page, &now.params);
        let mut all = tabs();
        let tab = all.get_mut(page)?;
        let last = tab.steps.back();
        if is_look(&now.method) {
            let of_last = last.filter(|s| {
                s.agent.as_deref() == Some(&now.agent)
                    && s.run.is_none()
                    && !is_look(&s.method)
                    && (s.look.is_none() || now.is_text() && s.text.is_none())
                    && s.answered().is_some_and(|at| at < FOLLOWS)
            });
            if let Some(id) = of_last.map(|s| s.id) {
                tab.going += 1;
                now.kept = Some((page.clone(), id, true));
                return None;
            }
            // The tools' own, and nobody will hear what it says.
            if now.peek {
                return None;
            }
        }
        let goes_on = last
            .filter(|s| s.goes_on_with(now) || (said_yes == Some(s.id) && s.method == now.method));
        let id = match goes_on.map(|s| s.id) {
            Some(id) => id,
            None => tab.push_of(page, now),
        };
        tab.going += 1;
        if let Some(step) = tab.step(id) {
            (step.state, step.ended, step.failed) = (State::Going, None, None);
            step.aim = step.aim.take().or(aim);
        }
        now.kept = Some((page.clone(), id, false));
        Some(())
    });
    if began.is_some() {
        told(page);
    }
}

/// A tab was made for this thread's call (`page.open`).
pub(super) fn opened(page: &PageId, url: &str) {
    if !keeps() {
        return;
    }
    tabs().entry(page.clone()).or_default().url = url.to_string();
    begins(page);
}

/// The element a call names, as its agent's last view of the page has it.
pub(super) fn aim_of(agent: &str, page: &PageId, params: &Value) -> Option<Aim> {
    let target = params.get("target").or_else(|| {
        let fields = params.get("fields")?.as_array()?;
        fields.last()?.get("target")
    })?;
    let node = target.get("ref").and_then(Value::as_u64).map(|n| n as u32);
    let known = node.and_then(|node| {
        let last = LAST_VIEW.lock().unwrap_or_else(|e| e.into_inner());
        let (_, nodes) = last.get(&(agent.to_string(), page.clone()))?;
        fn find(nodes: &[m::Node], node: u32) -> Option<(String, String)> {
            nodes.iter().find_map(|n| match n.node.0 == node {
                true => Some((n.role.clone(), n.name.clone())),
                false => find(&n.kids, node),
            })
        }
        find(nodes, node)
    });
    let (role, name) = known.unwrap_or_else(|| {
        let selector = target.get("selector").and_then(Value::as_str);
        (String::new(), selector.unwrap_or_default().to_string())
    });
    Some(Aim {
        node,
        role,
        name: words::cut(&name, 200),
        shown: None,
    })
}

/// The step this thread's call is, changed by `f`.
fn change(f: impl FnOnce(&mut Step)) {
    let page = NOW.with(|n| {
        let now = n.borrow();
        let (page, id, joined) = now.as_ref()?.kept.as_ref()?;
        if !joined {
            f(tabs().get_mut(page)?.step(*id)?);
        }
        Some(page.clone())
    });
    if let Some(page) = page {
        told(&page);
    }
}

/// The element this thread's action was made on, as the page named it right before.
/// `shown`: the part of a long name it shows.
pub(super) fn aimed(
    role: &str,
    name: &str,
    shown: Option<&str>,
    place: Option<([f64; 4], [f64; 2])>,
) {
    change(|step| {
        let aim = step.aim.get_or_insert_default();
        if !name.trim().is_empty() || aim.role.is_empty() {
            (aim.role, aim.name) = (role.to_string(), name.to_string());
            aim.shown = shown.map(str::to_string);
        }
        step.place = place.or(step.place);
    });
}

/// The user is asked about this thread's call.
pub(super) fn asks() {
    let page = NOW.with(|n| {
        let mut now = n.borrow_mut();
        let now = now.as_mut().filter(|n| n.kept.is_none())?;
        now.asked = Some(None);
        // (What comes of a copy of the user's tab is on a tab of its own.)
        let here = now.method != m::PageForkRequest::NAME;
        let page = now.params.get("page").and_then(Value::as_str);
        page.filter(|_| here).map(|p| PageId(p.to_string()))
    });
    // Asked before anything else of the call (a site's own policy): its step begins with the question.
    if let Some(page) = page {
        begins(&page);
    }
    change(|step| (step.asked, step.state) = (Some(None), State::Waits));
}

pub(super) fn answered(said: Said) {
    NOW.with(|n| {
        if let Some(now) = n.borrow_mut().as_mut().filter(|n| n.kept.is_none()) {
            now.asked = Some(Some(said));
        }
    });
    change(|step| {
        step.asked = Some(Some(said));
        step.state = match said {
            Said::Yes => State::Going,
            Said::No | Said::Nothing => State::Refused,
        };
    });
}

/// What the user said to a question about the call this thread is making, if they were asked one.
pub(super) fn said() -> Option<Said> {
    let (asked, kept) = NOW.with(|n| {
        let now = n.borrow();
        now.as_ref().map(|n| (n.asked, n.kept.clone()))
    })?;
    if let Some(said) = asked {
        return said;
    }
    let (page, id, _) = kept?;
    tabs().get_mut(&page)?.step(id)?.asked?
}

/// The user is asked about a call before it is made (`ask`: whether they said yes): the question is its step's, and the
/// call made after a yes goes on with it.
pub(super) fn asked_before(
    agent: &AgentId,
    method: &str,
    params: &Value,
    ask: impl FnOnce() -> bool,
) -> bool {
    let call = Call::of(agent, method, params, None);
    asks();
    let yes = ask();
    answered(if yes { Said::Yes } else { Said::No });
    let now = NOW.with(|n| n.borrow_mut().take());
    drop(call);
    if let Some((page, id, false)) = now.and_then(|n| n.kept) {
        let mut all = tabs();
        if let Some(tab) = all.get_mut(&page) {
            tab.going = tab.going.saturating_sub(1);
            if yes {
                SAID_YES.with(|y| y.set(Some(id)));
            } else if let Some(step) = tab.step(id) {
                step.ended = Some(Instant::now());
            }
        }
        drop(all);
        told(&page);
    }
    yes
}

/// A call is over. `None`: without an answer (it broke off).
fn ended(now: Now, result: Option<&Rpc<Value>>) {
    let Some((page, id, joined)) = now.kept.clone() else {
        return ended_unbegun(&now, result);
    };
    let mut all = tabs();
    let Some(tab) = all.get_mut(&page) else {
        return;
    };
    tab.going = tab.going.saturating_sub(1);
    let ok = result.and_then(|r| r.as_ref().ok());
    if joined && now.is_text() {
        let words = ok.and_then(|v| serde_json::from_value(v.clone()).ok());
        if let Some(step) = tab.step(id) {
            step.text = words.and_then(|r| pw_mcp::server::text_words(&r));
        }
    } else if joined {
        let says = ok.is_some_and(|v| {
            !now.peek
                || now.method == m::TreeView::NAME
                    && delta_of(v).is_some_and(|d| pw_mcp::server::appeared_words(&d).is_some())
        });
        if let (true, Some(v), Some(step)) = (says, ok, tab.step(id)) {
            step.look = Some(Answer::of(&now, v));
        }
    } else {
        if let Some(step) = tab.step(id) {
            step.finish(&now, result);
            let node = step.aim.as_ref().and_then(|a| a.node);
            let agent = now.agent.clone();
            if let (true, Some(node), Some(_)) = (now.method.starts_with("act."), node, ok) {
                tab.touched = Some(Touched {
                    agent,
                    node,
                    when: Instant::now(),
                });
            }
        }
        tab.owed = true;
    }
    start(&page, tab);
    drop(all);
    told(&page);
}

/// A call is over that never came to a step of its own: a tab that was there already, or that the user gave; one refused
/// before anything was done.
fn ended_unbegun(now: &Now, result: Option<&Rpc<Value>>) {
    let page = |v: &Value| {
        v.get("page")
            .and_then(Value::as_str)
            .map(|p| PageId(p.into()))
    };
    let mut all = tabs();
    let page = match result {
        Some(Ok(v))
            if matches!(
                now.method.as_str(),
                "page.open" | "page.access_request" | "page.fork_request"
            ) =>
        {
            let Some(page) = page(v) else { return };
            let tab = all.entry(page.clone()).or_default();
            let text = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default();
            (tab.title, tab.url) = (text("title").to_string(), text("url").to_string());
            tab.owed = true;
            page
        }
        // By a setting of the user's: on the agent's own page (another's says whose it isn't).
        Some(Err(e)) if e.kind() == ErrorKind::Forbidden && !e.data.detail.contains_key("page") => {
            match page(&now.params).filter(|p| all.contains_key(p)) {
                Some(page) => page,
                None => return,
            }
        }
        // A request made a second time, with its first answer.
        _ => return,
    };
    let Some(tab) = all.get_mut(&page) else {
        return;
    };
    let id = tab.push_of(&page, now);
    if let Some(step) = tab.step(id) {
        step.finish(now, result);
    }
    start(&page, tab);
    drop(all);
    told(&page);
}

impl Step {
    /// What the call came to.
    fn finish(&mut self, now: &Now, result: Option<&Rpc<Value>>) {
        self.ended = Some(Instant::now());
        match result {
            Some(Ok(v)) => {
                self.state = State::Done;
                self.effects = v.get("effects").cloned().unwrap_or_default();
                let to = v.get("url").or_else(|| self.effects.get("nav"));
                self.url = to.and_then(Value::as_str).map(str::to_string);
                if let Some(title) = v.get("title").and_then(Value::as_str)
                    && !title.trim().is_empty()
                {
                    self.on = title.to_string();
                } else if leads(&self.method)
                    && let Some(url) = &self.url
                {
                    self.on = words::host(url);
                }
                if let Some(node) = v.get("resolved").and_then(Value::as_u64) {
                    self.aim.get_or_insert_default().node = Some(node as u32);
                }
                self.answer = Some(Answer::of(now, v));
                // A workflow that stopped says so in its answer.
                let said = |key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default();
                if now.method == m::WorkflowRun::NAME
                    && matches!(said("status"), "diverged" | "unknown_outcome")
                {
                    self.state = State::Failed;
                    self.failed = Some(Failed {
                        kind: "workflow".into(),
                        words: format!("{}{}", said("reason"), said("what")),
                        ..Failed::default()
                    });
                }
            }
            Some(Err(e)) => {
                let e = &mask_error(e.clone());
                let detail = |key: &str| {
                    let said = e.data.detail.get(key).and_then(Value::as_str);
                    said.map(str::to_string)
                };
                let kind = serde_json::to_value(e.kind()).unwrap_or_default();
                self.failed = Some(Failed {
                    kind: kind.as_str().unwrap_or_default().to_string(),
                    reason: detail("reason").or_else(|| detail("page").map(|_| "page".into())),
                    over: detail("over"),
                    words: pw_mcp::server::error_words(e),
                });
                self.state = match self.asked {
                    Some(Some(Said::No | Said::Nothing)) => State::Refused,
                    _ if e.kind() == ErrorKind::NeedsConfirmation => State::Held,
                    _ => State::Failed,
                };
            }
            None => self.state = State::Failed,
        }
    }
}

// ── Scripts and workflows ───────────────────────────────────────────────────────────────────────────────────────

/// A script or a workflow an agent runs, until it is over.
pub(super) struct Running(Option<Arc<Mutex<Run>>>);

impl Running {
    pub(super) fn of(agent: &AgentId, method: &str, params: &Value) -> Self {
        let run = (on() && !batches::serving()).then(|| {
            Arc::new(Mutex::new(Run {
                agent: agent.0.clone(),
                method: method.to_string(),
                params: params.clone(),
                at: SystemTime::now(),
                start: Instant::now(),
                on: Vec::new(),
            }))
        });
        RUN.with(|r| r.replace(run.clone()));
        Self(run)
    }

    pub(super) fn ended(self, result: &Rpc<Value>) {
        let Some(run) = &self.0 else { return };
        let (now, on) = {
            let mut run = run.lock().unwrap_or_else(|e| e.into_inner());
            let now = Now {
                agent: run.agent.clone(),
                method: run.method.clone(),
                params: run.params.clone(),
                run: None,
                peek: false,
                at: run.at,
                start: run.start,
                asked: None,
                kept: None,
            };
            (now, std::mem::take(&mut run.on))
        };
        for (page, id) in on {
            let mut all = tabs();
            if let Some(tab) = all.get_mut(&page) {
                if let Some(step) = tab.step(id) {
                    step.finish(&now, Some(result));
                }
                start(&page, tab);
            }
            drop(all);
            told(&page);
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        RUN.with(|r| r.replace(None));
        if let Some(mine) = &self.0 {
            let mut runs = RUNS.lock().unwrap_or_else(|e| e.into_inner());
            runs.retain(|_, run| !Arc::ptr_eq(run, mine));
        }
    }
}

/// The calls of what this thread runs carry this id.
pub(super) fn run_is(id: &str) {
    let run = RUN.with(|r| r.borrow().clone());
    if let Some(run) = run {
        let mut runs = RUNS.lock().unwrap_or_else(|e| e.into_inner());
        runs.insert(id.to_string(), run);
    }
}

// ── The page at a moment ────────────────────────────────────────────────────────────────────────────────────────

/// Where a page stands (`Stand`), read by the page itself right before it paints.
const STAND: &str = "const v = visualViewport; \
     return JSON.stringify([innerWidth, innerHeight, scrollX, scrollY, v.offsetLeft, v.offsetTop, v.scale]);";

fn stand_of(read: &str) -> Option<Stand> {
    let [w, h, x, y, left, top, scale] = serde_json::from_str::<[f64; 7]>(read).ok()?;
    (w > 0.0 && h > 0.0 && scale > 0.0).then_some(Stand {
        size: [w, h],
        scroll: [x, y],
        seen: [left, top, scale],
    })
}

/// What was typed into a card's or a code's field is no more in these pictures than in an agent's (`page_screenshot`):
/// drawn as dots while the page paints, in its document and in the frames of other sites a look read. (Documents without
/// the helpers were never looked at.)
fn covers(frames: &[u64]) -> Vec<(Option<u64>, String, String)> {
    let cover = |on: bool| {
        format!(
            "if ({HELPERS_HERE}) globalThis.__pw.secretsCover({{ on: {on}, quiet: true }}); return '';"
        )
    };
    std::iter::once(None)
        .chain(frames.iter().copied().map(Some))
        .map(|frame| (frame, cover(true), cover(false)))
        .collect()
}

/// The page is remembered as its last step left it, as soon as nobody waits for it.
fn start(page: &PageId, tab: &mut Tab) {
    if tab.remembering {
        WAKES.notify_all();
    }
    let due = tab.owed || tab.once_more().is_some();
    if !due || tab.going > 0 || tab.remembering || tab.theirs || cfg!(test) {
        return;
    }
    let page = page.clone();
    tab.remembering = std::thread::Builder::new()
        .name("pw-steps".into())
        .spawn(move || while remember(&page) {})
        .is_ok();
}

/// One moment of the page, when it is calm. Whether there is more to do: `false` ends the thread (`Tab::remembering`).
fn remember(page: &PageId) -> bool {
    let (after, ended, owner, anew, nameless) = {
        let mut all = tabs();
        let Some(tab) = all.get_mut(page) else {
            return false;
        };
        let last = tab.steps.back().map(|s| {
            let agent = s.agent.clone().or_else(|| tab.agent());
            (s.id, s.ended.unwrap_or(s.start), agent)
        });
        let once_more = tab.once_more().filter(|_| !tab.owed);
        let due = tab.owed || once_more.is_some();
        let (true, Some(last)) = (due && tab.going == 0 && !tab.theirs, last) else {
            tab.remembering = false;
            return false;
        };
        let now = Instant::now();
        let rests = tab.rest.max(once_more.map(|a| a.at));
        let rests = rests.and_then(|r| r.checked_duration_since(now));
        let calm = match call_activity(page) {
            None => Some(CALM),
            Some(ended) => ended.and_then(|at| CALM.checked_sub(at.elapsed())),
        };
        let wait = rests.max(calm).filter(|w| !w.is_zero());
        if tab.painting || wait.is_some() {
            // (Something else may be done on it before that.)
            let _ = WAKES.wait_timeout(all, wait.unwrap_or(CALM));
            return true;
        }
        tab.owed = false;
        tab.taking = Some(Taking::Looks);
        (last.0, last.1, last.2, once_more.is_some(), tab.nameless())
    };
    let (began, at) = (Instant::now(), SystemTime::now());
    let found = look::look(page, owner.as_deref()).ok();
    let named: Vec<_> = nameless
        .into_iter()
        .filter_map(|(id, node, before)| {
            let of = |all: &[Element]| {
                let e = all.iter().find(|e| e.node == node)?;
                Some((e.role.clone(), e.name.clone()))
            };
            let now = found.as_ref().and_then(|l| of(&l.elements));
            let then = || of(&unpack::<Vec<Element>>(&before?.elements)?);
            Some((id, now.or_else(then)?))
        })
        .collect();
    let frames = found.as_ref().map(|l| l.frames.clone());
    let taken = picture(page, frames.as_deref().unwrap_or_default(), anew);
    let took = began.elapsed();
    pack_answers(page);
    let stand = taken
        .as_ref()
        .map(|t| t.stand)
        .or_else(|| found.as_ref().map(look::Look::stand));
    let dark = taken.as_ref().is_some_and(|t| t.dark);
    let seen = found.map(|l| {
        Arc::new(Seen {
            elements: pack(&l.elements),
            state: l.state,
            floor: l.floor,
            sends: l.sends,
            policy: l.policy,
        })
    });
    let empty = taken.as_ref().is_some_and(|t| t.empty);
    let (picture, what) = match taken {
        Some(t) => (Some(Arc::new(t.picture)), Some((t.title, t.url))),
        None => (None, title_of(page)),
    };
    let mut all = tabs();
    let Some(tab) = all.get_mut(page) else {
        return false;
    };
    let late = tab.taking.take() == Some(Taking::Late);
    // An agent called meanwhile: it may have waited for the page.
    let in_the_way = match call_activity(page) {
        None => true,
        Some(ended) => ended.is_some_and(|at| at >= began),
    };
    if in_the_way {
        tab.rest = Some(Instant::now() + took * PART);
    }
    let from = match tab.again {
        Some(a) if a.after == after => a.nth + 1,
        _ => 0,
    };
    tab.again = (from..LATER.len())
        .filter(|nth| *nth > 0 || empty)
        .map(|nth| Again {
            after,
            nth,
            at: ended + LATER[nth],
        })
        .find(|a| a.at > Instant::now());
    if let Some(frames) = frames {
        tab.frames = frames;
    }
    for (id, (role, name)) in named {
        if let Some(aim) = tab.step(id).and_then(|s| s.aim.as_mut()) {
            (aim.role, aim.name) = (role, words::cut(&name, 200));
        }
    }
    if let (false, Some(stand), Some((title, url))) = (late, stand, what) {
        let moment = Moment {
            after,
            at,
            title,
            url,
            stand,
            dark,
            picture,
            seen,
        };
        // Taken anew, and all is as it was.
        let was = tab.moments.back().filter(|m| m.after == after);
        if was.is_some_and(|was| was.says_as_much_as(&moment)) {
            return true;
        }
        tab.remember(moment);
    }
    trim(&mut all, page);
    drop(all);
    told(page);
    true
}

impl Tab {
    /// The moment after the last step is taken anew then.
    fn once_more(&self) -> Option<Again> {
        let last = self.steps.back()?.id;
        self.again.filter(|a| a.after == last)
    }

    /// The steps since the page was last looked at that aimed at an element by a number the agent's own view didn't have (its
    /// tools had told it, or it is long gone): that number, and the look before the step.
    fn nameless(&self) -> Vec<(u64, u32, Option<Arc<Seen>>)> {
        let looks = || self.moments.iter().rev().filter(|m| m.seen.is_some());
        let last = looks().next().map_or(0, |m| m.after);
        let since = self.steps.iter().rev().take_while(|s| s.id > last);
        since
            .filter_map(|s| {
                let aim = s.aim.as_ref();
                let aim = aim.filter(|a| a.role.is_empty() && a.name.is_empty())?;
                let before = looks().find(|m| m.after < s.id);
                Some((s.id, aim.node?, before.and_then(|m| m.seen.clone())))
            })
            .collect()
    }

    fn ease(&mut self, critical: bool) {
        let old = self.moments.len().saturating_sub(PICTURES_EASED);
        for moment in self.moments.iter_mut().take(old) {
            moment.picture = None;
        }
        if critical {
            self.moments.clear();
            for step in &mut self.steps {
                (step.answer, step.look, step.text) = (None, None, None);
            }
        }
    }

    /// The agent that did something here last.
    fn agent(&self) -> Option<String> {
        self.steps.iter().rev().find_map(|s| s.agent.clone())
    }
}

fn title_of(page: &PageId) -> Option<(String, String)> {
    let page = page.clone();
    on_main(move |_| {
        let info = existing(&page)?.info().map_err(|_| busy())?;
        Ok((info.title, info.url))
    })
    .ok()
}

struct Taken {
    /// As JPEG.
    picture: Vec<u8>,
    empty: bool,
    title: String,
    url: String,
    stand: Stand,
    dark: bool,
}

/// Whether the page's ground is dark. Main thread.
fn is_dark(live: &Page2) -> bool {
    let ground = unsafe { live.0.webview().underPageBackgroundColor() };
    crate::inspector::is_dark_ground(&ground)
}

/// The page as it shows now, and where it stands. Nothing of a page an agent may not see, nor of one that an action goes
/// to already (`Taking`). `anew`: a while after its step; the user may have gone to that tab of theirs since, and what
/// they do there came of no step.
fn picture(page: &PageId, frames: &[u64], anew: bool) -> Option<Taken> {
    let (page, covers) = (page.clone(), covers(frames));
    let (taken, dark, title, url) = on_main_async(Duration::from_secs(5), move |_, tx| {
        let open = || {
            let found = existing(&page)?;
            let info = found.info().map_err(|_| busy())?;
            let live = look::open_page(&page)?;
            let own = found.owner().map_err(|_| busy())? == Some(Owner::Human);
            let theirs = anew && own && found.is_shown().map_err(|_| busy())?;
            let mut all = tabs();
            let tab = all.get_mut(&page).ok_or_else(busy)?;
            if theirs || tab.taking != Some(Taking::Looks) {
                tab.taking = Some(Taking::Late);
                return Err(busy());
            }
            tab.taking = Some(Taking::Paints);
            Ok((live, info))
        };
        match open() {
            Ok((live, info)) => {
                let dark = is_dark(&live);
                live.0.picture(WIDTH, &covers, STAND, move |taken| {
                    let _ = tx.send(Ok((taken, dark, info.title, info.url)));
                });
            }
            Err(e) => {
                let _ = tx.send(Err(e));
            }
        }
    })
    .ok()?;
    let (painted, stand) = taken?;
    let picture = painted.jpeg(QUALITY)?;
    Some(Taken {
        empty: picture.len() * EMPTY <= painted.pixels(),
        picture,
        title,
        url,
        stand: stand_of(&stand)?,
        dark,
    })
}

/// The answers that came since the last time, packed.
fn pack_answers(page: &PageId) {
    let whole = |a: &Option<Answer>| match a.as_ref().map(|a| &a.kept) {
        Some(Kept::Whole(v)) => Some(v.clone()),
        _ => None,
    };
    let new: Vec<_> = {
        let all = tabs();
        let Some(tab) = all.get(page) else { return };
        tab.steps
            .iter()
            .filter_map(|s| {
                let (answer, look) = (whole(&s.answer), whole(&s.look));
                (answer.is_some() || look.is_some()).then_some((s.id, answer, look))
            })
            .collect()
    };
    for (id, answer, look) in new {
        let packed = |v: Option<Arc<Value>>| v.map(|v| Kept::Packed(Arc::new(pack(&*v))));
        let (answer, look) = (packed(answer), packed(look));
        let mut all = tabs();
        let Some(step) = all.get_mut(page).and_then(|t| t.step(id)) else {
            continue;
        };
        for (to, kept) in [(&mut step.answer, answer), (&mut step.look, look)] {
            if let (Some(to), Some(kept)) = (to, kept) {
                to.kept = kept;
            }
        }
    }
}

// ── A tab's life ────────────────────────────────────────────────────────────────────────────────────────────────

/// The user took a tab over from its agent, or gave it back: a step of theirs, on a tab an agent did something on.
pub fn taken_over(page: &PageId, taken: bool) {
    let mut all = tabs();
    let Some(tab) = all.get_mut(page).filter(|t| !t.steps.is_empty()) else {
        return;
    };
    tab.theirs = taken;
    // How they left it is what the agent goes on from.
    tab.owed = !taken;
    if taken && tab.taking == Some(Taking::Looks) {
        tab.taking = Some(Taking::Late);
    }
    let now = Now {
        agent: String::new(),
        method: if taken { "tab.takeover" } else { "tab.return" }.into(),
        params: Value::Null,
        run: None,
        peek: false,
        at: SystemTime::now(),
        start: Instant::now(),
        asked: None,
        kept: None,
    };
    let on = tab.name();
    tab.push(Step {
        agent: None,
        state: State::Done,
        ended: Some(Instant::now()),
        ..Step::of(&now, on)
    });
    start(page, tab);
    drop(all);
    told(page);
}

/// The tab is gone.
pub fn forget(page: &PageId) {
    tabs().remove(page);
}

/// The pages there are steps of.
pub fn pages() -> Vec<PageId> {
    tabs().keys().cloned().collect()
}

/// What was done on a page in that time is forgotten, and how it looked: the user deleted it.
pub fn clear(page: &PageId, when: std::ops::RangeInclusive<SystemTime>) {
    if let Some(tab) = tabs().get_mut(page) {
        tab.steps.retain(|s| !when.contains(&s.at));
        tab.moments.retain(|m| !when.contains(&m.at));
    }
    told(page);
}

/// Memory is short: all but the newest pictures go, on `critical` pressure everything but the steps themselves.
pub fn ease(critical: bool) {
    tabs().values_mut().for_each(|tab| tab.ease(critical));
}

pub fn touched(page: &PageId) -> Option<Touched> {
    tabs().get(page)?.touched.clone()
}

// ── For the user ────────────────────────────────────────────────────────────────────────────────────────────────

/// A step in the row of them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Row {
    pub id: u64,
    /// Milliseconds since 1970.
    pub at: u64,
    /// Milliseconds it took.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub took: Option<u64>,
    /// Its sign, by its name in the panel's script, and what it is about.
    pub sign: &'static str,
    pub kind: Kind,
    /// Who did what, and the same without who: for the list, which is one agent's.
    pub title: String,
    pub line: String,
    /// The title with the element's whole name, where that is longer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub whole: Option<String>,
    /// The page it was on.
    pub on: String,
    pub state: State,
    /// The user was asked about it.
    pub asked: bool,
    /// Worth a look: that, or it didn't work.
    pub flag: bool,
    /// Which of the agents' steps it is, among those counted (`Work::steps`).
    #[serde(skip)]
    pub nth: Option<usize>,
}

/// What agents did on a page, in short.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Work {
    pub agent: String,
    pub steps: usize,
    pub asked: usize,
    pub failed: usize,
    /// How many of them did something that can be done again.
    pub again: usize,
    /// Milliseconds from the first step's beginning to the last one's end.
    pub took: u64,
}

fn row(step: &Step) -> Row {
    let (said, agent) = (step.sentence(), step.agent.as_deref().map(agent_name));
    let title = words::line(&said, agent);
    Row {
        id: step.id,
        at: millis(step.at),
        took: step
            .ended
            .map(|e| e.duration_since(step.start).as_millis() as u64)
            .filter(|_| step.agent.is_some()),
        sign: words::sign(&step.method, &step.params, step.aim.as_ref()),
        kind: words::kind(&step.method, step.aim.as_ref()),
        line: words::line(&said, None),
        whole: Some(words::whole(&said, agent)).filter(|whole| *whole != title),
        title,
        on: step.on.clone(),
        state: step.state,
        asked: step.asked.is_some(),
        flag: step.asked.is_some() || !matches!(step.state, State::Done | State::Going),
        nth: None,
    }
}

/// Whether a call does something on the page, or takes it elsewhere.
fn does(method: &str) -> bool {
    let moves = ["page.navigate", "page.back", "page.forward", "page.reload"];
    method.starts_with("act.") || moves.contains(&method)
}

/// The agent whose steps a page shows: the one that did something there last.
pub(super) fn agent_on(page: &PageId) -> Option<String> {
    tabs().get(page)?.agent()
}

/// The address the page had after the last step, once it was looked at.
pub(super) fn ended_at(page: &PageId) -> Option<String> {
    let all = tabs();
    let tab = all.get(page)?;
    let last = tab.steps.back()?.id;
    let moment = tab.moments.back().filter(|m| m.after == last)?;
    Some(moment.url.clone())
}

/// The steps kept of a page, the oldest first, and what they come to.
pub fn rows(page: &PageId) -> (Vec<Row>, Work) {
    let all = tabs();
    let Some(tab) = all.get(page) else {
        return Default::default();
    };
    let runs: Vec<&str> = tab.steps.iter().filter_map(|s| s.run.as_deref()).collect();
    let own = |s: &&Step| {
        // A script's or a workflow's own step isn't one more than the ones it made.
        let run = matches!(s.method.as_str(), "script.run" | "workflow.run") && s.last > s.id;
        s.agent.is_some() && (runs.is_empty() || !run)
    };
    let steps: Vec<&Step> = tab.steps.iter().filter(own).collect();
    let took = steps.first().map_or(Duration::ZERO, |first| {
        let ends = steps.iter().filter_map(|s| s.ended).max();
        ends.unwrap_or_else(Instant::now)
            .saturating_duration_since(first.start)
    });
    let work = Work {
        agent: agent_name(&tab.agent().unwrap_or_default()).to_string(),
        steps: steps.len(),
        asked: steps.iter().filter(|s| s.asked.is_some()).count(),
        failed: steps.iter().filter(|s| s.state == State::Failed).count(),
        again: steps
            .iter()
            .filter(|s| s.state == State::Done && does(&s.method))
            .count(),
        took: took.as_millis() as u64,
    };
    let mut counted = 0;
    let rows = tab.steps.iter().map(|step| {
        let nth = own(&step).then(|| {
            counted += 1;
            counted
        });
        Row { nth, ..row(step) }
    });
    (rows.collect(), work)
}

/// A step the user chose, at the moment before it or after it.
#[derive(Debug, Clone, Serialize)]
pub struct Shown {
    pub id: u64,
    pub after: bool,
    pub agent: String,
    /// Whether it has a moment before it, and one after it.
    pub sides: [bool; 2],
    pub facts: Vec<Fact>,
    /// The call, and after it what its answer begins with.
    pub call: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// When the page was as it is shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    /// It isn't quite that moment, or there is no picture of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub url: String,
    /// The page's elements then, when they are known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elements: Option<Vec<Element>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sends: Option<SendRule>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub policy: Option<&'static str>,
    /// The element it is about, and the ones that are new or changed after it, among them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mine: Option<u32>,
    pub fresh: Vec<u32>,
    pub text: Text,
    #[serde(skip)]
    pub scene: Option<Past>,
}

/// An answer: this step's, or before it the last one its agent had.
#[derive(Debug, Clone, Serialize)]
pub struct Text {
    /// Which it is.
    pub of: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<u64>,
    pub words: String,
    pub cut: bool,
}

/// What the window draws of a moment.
#[derive(Debug, Clone)]
pub struct Past {
    pub picture: Option<Arc<Vec<u8>>>,
    pub stand: Stand,
    pub dark: bool,
    /// Where the element the step is about shows, in the viewport, and its corners' radius.
    pub mine: Option<([f64; 4], f64)>,
    /// It doesn't show: it is further up or down the page.
    pub away: Option<(Place, String)>,
    pub agent: String,
}

/// One of a page's steps as it was: `after` it, or before it, or the other where there is no such moment. Not on the main
/// thread.
pub fn show(page: &PageId, id: u64, after: bool) -> Option<Shown> {
    struct Around {
        step: Step,
        /// Who made it, or on whose tab the user did.
        agent: String,
        before: Option<Moment>,
        later: Option<Moment>,
        /// Something else was done between the step and the moment.
        off: [bool; 2],
        had: Option<Answer>,
        first: bool,
    }
    let Around {
        step,
        agent,
        before,
        later,
        off,
        had,
        first,
    } = {
        let all = tabs();
        let tab = all.get(page)?;
        let at = tab.steps.iter().position(|s| s.id == id)?;
        let step = tab.steps[at].clone();
        let before = tab.moments.iter().rev().find(|m| m.after < id).cloned();
        let over = step.ended.is_some();
        let later = tab.moments.iter().find(|m| over && m.after >= step.last);
        let between = |from: u64, to: u64| {
            tab.steps
                .iter()
                .any(|s| s.id > from && s.id < to && s.changes())
        };
        let off = [
            before.as_ref().is_some_and(|m| between(m.after, id)),
            later.is_some_and(|m| between(step.last, m.after + 1)),
        ];
        let agent = tab.steps.range(..=at).rev().find_map(|s| s.agent.clone());
        let had = tab.steps.range(..at).rev().find_map(|s| {
            let mine = s.agent == agent;
            (s.look.clone().or_else(|| s.answer.clone())).filter(|_| mine)
        });
        Around {
            before,
            later: later.cloned(),
            off,
            had,
            first: at == 0 && step.method == m::PageOpen::NAME,
            agent: agent.unwrap_or_default(),
            step,
        }
    };
    let agent = agent_name(&agent);
    let sides = [!first && before.is_some(), later.is_some()];
    let after = if sides[usize::from(after)] {
        after
    } else {
        sides[1] && !after
    };
    let shown = if after { &later } else { &before }
        .as_ref()
        .filter(|_| sides[usize::from(after)]);
    let lists = [&before, &later].map(|m| m.as_ref().and_then(Moment::elements));
    let stays = match (&before, &later) {
        (Some(before), Some(later)) => later.is_of(before),
        _ => false,
    };
    let aim = step.aim.as_ref();
    // After the step only where the page is the one it was made on.
    let mine = |side: usize| {
        let floor = [&before, &later][side].as_ref()?.seen.as_ref()?.floor;
        let all = lists[side].as_ref().filter(|_| side == 0 || stays)?;
        mine_in(aim?, all, floor)
    };
    let changes = match (&before, &later) {
        (Some(b), Some(l)) if !off[0] && !off[1] => Changes::between(b, l, &lists),
        _ => None,
    };
    let had_words = had.as_ref().and_then(Answer::words);
    let own = step.answer.as_ref().and_then(Answer::words);
    let look = step.look.as_ref().and_then(Answer::words);
    // What the agent read: the call's own words, then what its tools looked at (what changed right under them), and the
    // new page's words when they are few.
    let answer = match (&own, &look, &step.failed) {
        (Some((own, _)), Some((look, cut)), _) => {
            let gap = if step.look.as_ref().is_some_and(Answer::is_peek) {
                "\n"
            } else {
                "\n\n"
            };
            let text = step.text.iter().map(|t| format!("\n\n{t}"));
            let text: String = text.collect();
            Some((format!("{own}{gap}{look}{text}"), *cut))
        }
        (Some(own), None, _) => Some(own.clone()),
        (None, _, Some(failed)) if !failed.words.is_empty() => Some((failed.words.clone(), false)),
        _ => None,
    };
    let mut facts = Vec::new();
    if !after {
        facts_before(&step, agent, mine(0), &had_words, &answer, &mut facts);
    } else {
        let mine = [mine(0), mine(1)];
        facts_after(&step, first, mine, &changes, &later, &mut facts);
    }
    let text = if after {
        Text {
            of: match &answer {
                Some(_) => pw_i18n::STEP_THIS_ANSWER().to_string(),
                None => pw_i18n::fill(pw_i18n::STEP_NO_ANSWER(), &[("agent", agent)]),
            },
            at: step.answer.as_ref().map(|a| millis(a.at)),
            cut: answer.as_ref().is_some_and(|a| a.1),
            words: answer.as_ref().map(|a| a.0.clone()).unwrap_or_default(),
        }
    } else {
        let of = match &had_words {
            Some(_) => pw_i18n::STEP_WAS_TOLD(),
            None => pw_i18n::STEP_WAS_NONE(),
        };
        Text {
            of: pw_i18n::fill(of, &[("agent", agent)]),
            at: had.as_ref().map(|a| millis(a.at)),
            cut: had_words.as_ref().is_some_and(|a| a.1),
            words: had_words.map(|a| a.0).unwrap_or_default(),
        }
    };
    let side = usize::from(after);
    let note = match shown {
        None => Some(pw_i18n::STEP_NO_PICTURE().to_string()),
        // (`{time}` is the panel's to fill in, from `at`: it writes all times.)
        Some(_) if off[side] => Some(pw_i18n::STEP_OTHER_MOMENT().to_string()),
        Some(_) => None,
    };
    let seen = shown.and_then(|m| m.seen.clone());
    let element = mine(side);
    let scene = shown.map(|m| Past {
        picture: m.picture.clone(),
        stand: m.stand,
        dark: m.dark,
        mine: place_in(&step, element, m).filter(|_| !after || stays),
        away: element
            .filter(|e| !after && e.place != Place::On)
            .map(|e| (e.place, e.name.clone())),
        agent: agent.to_string(),
    });
    let head = answer.as_ref().filter(|_| after).and_then(|(words, _)| {
        let line = words.lines().find(|l| !l.trim().is_empty())?;
        Some(words::cut(line, 300))
    });
    let mine = element.map(|e| e.node);
    Some(Shown {
        id,
        after,
        agent: agent.to_string(),
        sides,
        facts,
        call: words::call(&step.method, &step.params),
        head,
        at: shown.map(|m| millis(m.at)),
        note,
        url: shown.map(|m| m.url.clone()).unwrap_or_default(),
        sends: seen.as_ref().map(|s| s.sends),
        policy: seen.as_ref().and_then(|s| s.policy),
        mine,
        fresh: changes
            .filter(|_| after)
            .map(|c| c.fresh)
            .unwrap_or_default(),
        elements: lists[side].clone(),
        text,
        scene,
    })
}

/// The element a step aimed at, among a moment's: by its number where the agent had it already, else the only one of its
/// role and name.
fn mine_in<'a>(aim: &Aim, all: &'a [Element], floor: u32) -> Option<&'a Element> {
    let known = aim.node.filter(|n| *n < floor);
    let same = known.and_then(|n| all.iter().find(|e| e.node == n));
    same.or_else(|| {
        let name = aim.name.trim();
        let mut like = all.iter().filter(|e| {
            (aim.role.is_empty() || e.role == aim.role) && !name.is_empty() && e.name.trim() == name
        });
        like.next().filter(|_| like.next().is_none())
    })
}

/// Where the element shows at a moment: as the look found it, or without a look where it was when it was aimed at, moved
/// by what the page was scrolled since.
fn place_in(step: &Step, mine: Option<&Element>, moment: &Moment) -> Option<([f64; 4], f64)> {
    if let Some(e) = mine {
        return Some((*e.at.first()?, e.radius));
    }
    let ([x, y, w, h], [left, top]) = step.place?;
    let Stand { size, scroll, .. } = moment.stand;
    let (x, y) = (x + left - scroll[0], y + top - scroll[1]);
    let shows = x < size[0] && y < size[1] && x + w > 0.0 && y + h > 0.0;
    shows.then_some(([x, y, w, h], 0.0))
}

/// What is different between two looks at one document.
struct Changes {
    came: Vec<String>,
    gone: Vec<String>,
    /// Nothing lies over them any more.
    freed: Vec<String>,
    /// What each was called, and is now.
    renamed: Vec<(String, String)>,
    fresh: Vec<u32>,
}

impl Changes {
    /// `None` when they aren't of one document, or one of them isn't known.
    fn between(before: &Moment, after: &Moment, lists: &[Option<Vec<Element>>; 2]) -> Option<Self> {
        let was = before.seen.as_ref()?;
        if before.document() != after.document() {
            return None;
        }
        let [Some(old), Some(new)] = lists else {
            return None;
        };
        let what = |e: &Element| (e.role.clone(), e.name.clone(), e.frame.clone());
        let numbers: std::collections::HashSet<u32> = new.iter().map(|e| e.node).collect();
        // An element the agent had a number for keeps it; the others were numbered for each look alone, and are the same
        // when they are called the same.
        let mut numbered = HashMap::new();
        let mut rest: HashMap<_, Vec<&Element>> = HashMap::new();
        for e in old {
            if e.node < was.floor && numbers.contains(&e.node) {
                numbered.insert(e.node, e);
            } else {
                rest.entry(what(e)).or_default().push(e);
            }
        }
        let mut all = Self {
            came: Vec::new(),
            gone: Vec::new(),
            freed: Vec::new(),
            renamed: Vec::new(),
            fresh: Vec::new(),
        };
        for e in new {
            let same = numbered.get(&e.node).copied();
            match same.or_else(|| rest.get_mut(&what(e))?.pop()) {
                None if e.kind == Kind::Group => {}
                None => {
                    all.came.push(e.name.clone());
                    all.fresh.push(e.node);
                }
                Some(old) => {
                    if old.covered && !e.covered {
                        all.freed.push(e.name.clone());
                    }
                    let named = !old.name.trim().is_empty() && !e.name.trim().is_empty();
                    if named && old.name != e.name && e.kind != Kind::Group {
                        all.renamed.push((old.name.clone(), e.name.clone()));
                        all.fresh.push(e.node);
                    }
                }
            }
        }
        let gone = rest.into_values().flatten();
        all.gone = gone
            .filter(|e| e.kind != Kind::Group)
            .map(|e| e.name.clone())
            .collect();
        Some(all)
    }

    fn is_empty(&self) -> bool {
        let named = [&self.came, &self.gone, &self.freed];
        named.iter().all(|n| n.is_empty()) && self.renamed.is_empty()
    }

    fn facts(&self, out: &mut Vec<Fact>) {
        let mut new = |sign, words: &str, with: &[(&str, &str)]| {
            out.push(fact(sign, How::New, pw_i18n::fill(words, with)));
        };
        for name in self
            .freed
            .iter()
            .filter(|n| !n.trim().is_empty())
            .take(NAMED)
        {
            new("check", pw_i18n::STEP_CAME_FREE(), &[("name", name)]);
        }
        for (was, name) in self.renamed.iter().take(NAMED) {
            let with = [("was", was.as_str()), ("name", name.as_str())];
            new("spark", pw_i18n::STEP_CAME_CHANGED(), &with);
        }
        let (came, gone) = (self.came.len().to_string(), self.gone.len().to_string());
        let named = |all: &[String]| all.len() <= NAMED && !all[0].trim().is_empty();
        match (self.came.as_slice(), self.gone.as_slice()) {
            ([], []) => {}
            (all, []) if named(all) => {
                new("spark", pw_i18n::STEP_CAME_ONE(), &[("name", &all[0])]);
            }
            ([_], []) => new("spark", pw_i18n::STEP_CAME_MANY_ONE(), &[]),
            (_, []) => new("spark", pw_i18n::STEP_CAME_MANY(), &[("n", &came)]),
            ([], all) if named(all) => {
                new("close", pw_i18n::STEP_CAME_LEFT_ONE(), &[("name", &all[0])]);
            }
            ([], [_]) => new("close", pw_i18n::STEP_CAME_LEFT_MANY_ONE(), &[]),
            ([], _) => new("close", pw_i18n::STEP_CAME_LEFT(), &[("n", &gone)]),
            (some, _) => {
                let words = match some {
                    [_] => pw_i18n::STEP_CAME_WENT_ONE(),
                    _ => pw_i18n::STEP_CAME_WENT(),
                };
                new("spark", words, &[("n", &came), ("gone", &gone)]);
            }
        }
    }
}

fn why_asked(why: Sends) -> &'static str {
    match why {
        Sends::Name => pw_i18n::INSPECTOR_WHY_NAME(),
        Sends::Address => pw_i18n::INSPECTOR_WHY_ADDRESS(),
        Sends::Form => pw_i18n::INSPECTOR_WHY_FORM(),
        Sends::Yes => pw_i18n::INSPECTOR_WHY_YES(),
        Sends::Choice => pw_i18n::INSPECTOR_WHY_CHOICE(),
    }
}

/// That the user was asked about a step, before it, and what they said, after it. `mine`: the element it was about.
fn facts_asked(step: &Step, after: bool, mine: Option<&Element>, out: &mut Vec<Fact>) {
    let Some(said) = step.asked else { return };
    // Asking them is what these are, and that they said yes too.
    let is_question = matches!(
        step.method.as_str(),
        "page.ask_help" | "act.fill_secret" | "page.fork_request" | "page.access_request"
    );
    if said.is_some() && !after && !is_question {
        let text = match mine.and_then(|e| e.sends) {
            Some(why) => pw_i18n::fill(pw_i18n::STEP_ASKED(), &[("why", why_asked(why))]),
            None => pw_i18n::STEP_ASKED_PLAIN().to_string(),
        };
        out.push(fact("hand", How::Warn, text));
    }
    match said {
        None => out.push(fact("person", How::Warn, pw_i18n::STEP_YOU_NOW())),
        Some(Said::Yes) if !after || is_question => {}
        Some(Said::Yes) => out.push(fact("check", How::Plain, pw_i18n::STEP_YOU_YES())),
        Some(Said::No) => out.push(fact("no", How::Plain, pw_i18n::STEP_YOU_NO())),
        Some(Said::Nothing) => out.push(fact("no", How::Plain, pw_i18n::STEP_YOU_LATE())),
    }
}

/// What is worth knowing of the page a step was decided on. `had`: the last answer its agent had, `got`: this step's.
fn facts_before(
    step: &Step,
    agent: &str,
    mine: Option<&Element>,
    had: &Option<(String, bool)>,
    got: &Option<(String, bool)>,
    out: &mut Vec<Fact>,
) {
    let of_agent = |words: &str| pw_i18n::fill(words, &[("agent", agent)]);
    if let Some(e) = mine {
        let lines = had.as_ref().map(|(words, _)| look::lines_of(words));
        let told = lines.is_some_and(|l| l.get(&e.node).is_some_and(|l| l.contains("obscured")));
        if e.covered && told {
            let text = of_agent(pw_i18n::STEP_WAS_COVERED_TOLD());
            out.push(fact("covered", How::Warn, text));
        } else if e.covered {
            out.push(fact("covered", How::Warn, pw_i18n::STEP_WAS_COVERED()));
        }
    }
    facts_asked(step, false, mine, out);
    match mine.map(|e| e.place) {
        Some(Place::Below) => out.push(fact("where", How::Plain, pw_i18n::STEP_WAS_BELOW())),
        Some(Place::Above) => out.push(fact("where", How::Plain, pw_i18n::STEP_WAS_ABOVE())),
        Some(Place::On) | None => {}
    }
    if let (true, Some((had, _)), Some((got, _))) = (is_look(&step.method), had, got)
        && had == got
    {
        out.push(fact("spark", How::Warn, of_agent(pw_i18n::STEP_WAS_HAD())));
    }
}

/// What came of a step. `first`: it opened the tab. `mine`: the element it was about, before and after.
fn facts_after(
    step: &Step,
    first: bool,
    mine: [Option<&Element>; 2],
    changes: &Option<Changes>,
    later: &Option<Moment>,
    out: &mut Vec<Fact>,
) {
    let nothing = || fact("no", How::Plain, pw_i18n::STEP_CAME_NOTHING());
    facts_asked(step, true, mine[1], out);
    if let Some(failed) = step
        .failed
        .as_ref()
        .filter(|_| step.state != State::Refused)
    {
        let (reason, over) = (failed.reason.as_deref(), failed.over.as_deref());
        out.push(words::why(&step.method, &failed.kind, reason, over));
        if changes.as_ref().is_some_and(Changes::is_empty) {
            out.push(nothing());
        }
    }
    if step.state != State::Done {
        return;
    }
    let before = out.len();
    out.extend(words::came_of(&step.effects));
    let went = leads(&step.method) || step.effects.get("nav").is_some_and(|n| n.is_string());
    let title = later.as_ref().map(|m| m.title.trim()).unwrap_or_default();
    if first {
        out.push(fact("frame", How::New, pw_i18n::STEP_CAME_OPENED()));
        out.push(fact("no", How::Plain, pw_i18n::STEP_NO_BEFORE()));
    } else if went && !title.is_empty() {
        let text = pw_i18n::fill(pw_i18n::STEP_CAME_PAGE(), &[("title", title)]);
        out.push(fact("frame", How::New, text));
    }
    let chosen =
        |words: &str, name: &str| fact("spark", How::New, pw_i18n::fill(words, &[("name", name)]));
    match step.method.as_str() {
        "act.type" | "act.fill" | "act.fill_secret" | "act.fill_credential" => {
            out.push(fact("spark", How::New, pw_i18n::STEP_CAME_FILLED()));
        }
        "act.click" => {
            if let [Some(was), Some(is)] = mine
                && was.checked != is.checked
                && !is.name.trim().is_empty()
            {
                out.push(match is.checked {
                    true => chosen(pw_i18n::STEP_CAME_CHOSEN(), &is.name),
                    false => chosen(pw_i18n::STEP_CAME_UNCHOSEN(), &is.name),
                });
            }
        }
        "act.select" => {
            let label = step
                .params
                .get("label")
                .or_else(|| step.params.get("value"));
            if let Some(name) = label.and_then(Value::as_str) {
                out.push(chosen(pw_i18n::STEP_CAME_CHOSEN(), name));
            }
        }
        "tree.read" => out.push(fact("group", How::New, pw_i18n::STEP_CAME_TEXT())),
        "tree.view" => out.push(fact("group", How::New, pw_i18n::STEP_CAME_ELEMENTS())),
        _ => {}
    }
    // (Another page says it all.)
    if let Some(changes) = changes.as_ref().filter(|_| !went) {
        changes.facts(out);
    }
    // Said only where it is known: both looks are there.
    if out.len() == before && changes.is_some() {
        out.push(nothing());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOP: &str = "https://shop.example/";

    /// A tab nothing was done in yet. The tests run side by side: each has one of its own.
    fn tab(name: &str) -> PageId {
        let page = PageId(format!("steps.{name}"));
        let tab = Tab {
            title: "Beans".into(),
            url: SHOP.into(),
            ..Tab::default()
        };
        tabs().insert(page.clone(), tab);
        page
    }

    fn with<R>(page: &PageId, f: impl FnOnce(&mut Tab) -> R) -> R {
        f(tabs().get_mut(page).unwrap())
    }

    fn claude() -> AgentId {
        AgentId("claude".into())
    }

    /// A call as the server makes it: `script`, the run it is made by.
    fn call_of(
        page: &PageId,
        method: &str,
        params: Value,
        script: Option<&str>,
        answer: Rpc<Value>,
    ) {
        let mut params = params;
        params["page"] = json!(page.0);
        let call = Call::of(&claude(), method, &params, script);
        begins(page);
        call.ended(&answer);
    }

    fn call(page: &PageId, method: &str, params: Value, answer: Rpc<Value>) {
        call_of(page, method, params, None, answer);
    }

    /// What was done on it, in short: method and state.
    fn done(page: &PageId) -> Vec<(String, State)> {
        with(page, |t| {
            t.steps
                .iter()
                .map(|s| (s.method.clone(), s.state))
                .collect()
        })
    }

    fn step(method: &str, state: State) -> (String, State) {
        (method.into(), state)
    }

    /// The step before the next call was answered long ago.
    fn think(page: &PageId) {
        with(page, |t| {
            let last = t.steps.back_mut().unwrap();
            for answer in last.answer.iter_mut().chain(&mut last.look) {
                answer.at -= 2 * FOLLOWS;
            }
        });
    }

    /// A view that says only what is new: `came` elements.
    fn news(came: u32) -> Value {
        let state =
            json!({ "enabled": true, "visible": true, "in_viewport": true, "focused": false });
        let new = |n| {
            json!({ "ref": 60 + n, "role": "link", "name": format!("New {n}"), "state": state,
                "box": [0.0, 0.0, 10.0, 10.0], "ops": ["click"] })
        };
        json!({ "state": "s:doc.2.b", "nodes": [], "truncated": false,
            "delta": { "upserted": (0..came).map(new).collect::<Vec<_>>(), "removed": [] } })
    }

    fn element(node: u32, role: &str, name: &str) -> Element {
        serde_json::from_value(
            json!({ "ref": node, "kind": "button", "role": role, "name": name,
            "told": true, "place": "on", "line": "", "at": [[10.0, 20.0, 80.0, 30.0]] }),
        )
        .unwrap()
    }

    /// The page after the step `after`, with these elements; an agent knew those numbered below 50.
    fn moment(after: u64, elements: &[Element]) -> Moment {
        Moment {
            after,
            at: SystemTime::now(),
            title: "Beans".into(),
            url: SHOP.into(),
            stand: Stand {
                size: [800.0, 600.0],
                scroll: [0.0, 0.0],
                seen: [0.0, 0.0, 1.0],
            },
            dark: false,
            picture: Some(Arc::new(vec![0; 100])),
            seen: Some(Arc::new(Seen {
                state: format!("s:doc.{after}.a"),
                floor: 50,
                sends: SendRule::Asks,
                policy: None,
                elements: pack(&elements),
            })),
        }
    }

    #[test]
    fn what_the_tools_look_at_after_an_action_is_its_answer() {
        let page = tab("answers");
        let click = json!({ "target": { "ref": 4 } });
        let peek = json!({ "since": "s:doc.1.a", "peek": true });
        call(&page, "act.click", click.clone(), Ok(json!({})));
        call(&page, "tree.view", peek.clone(), Ok(news(1)));
        assert_eq!(done(&page), [step("act.click", State::Done)]);
        assert!(with(&page, |t| t.steps[0].look.is_some()));
        // Nothing came of this one: nothing is told of it either.
        call(&page, "act.click", click, Ok(json!({})));
        call(&page, "tree.view", peek.clone(), Ok(news(0)));
        assert_eq!(done(&page).len(), 2);
        assert!(with(&page, |t| t.steps[1].look.is_none()));
        // A look of the tools' own long after is nobody's; the agent's own is a step.
        think(&page);
        call(&page, "tree.view", peek, Ok(news(2)));
        assert_eq!(done(&page).len(), 2);
        assert!(with(&page, |t| t.steps[1].look.is_none()));
        call(&page, "tree.view", json!({}), Ok(news(2)));
        assert_eq!(done(&page)[2], step("tree.view", State::Done));
        // Its next one right after isn't that one's answer.
        call(&page, "tree.view", json!({}), Ok(news(2)));
        assert_eq!(done(&page).len(), 4);
        assert_eq!(with(&page, |t| t.going), 0);
    }

    #[test]
    fn an_answer_with_another_page_has_its_elements_and_its_few_words() {
        let page = tab("words");
        let view = json!({ "state": "s:doc.3.c", "nodes": [], "truncated": false });
        let read = |text: &str, more: &[&str]| json!({ "state": "s:doc.3.c", "text": text, "outline": more });
        let peek = json!({ "peek": true });
        let words = |n: usize| {
            let id = with(&page, |t| t.steps[n].id);
            with(&page, |t| t.remember(moment(id, &[])));
            show(&page, id, true).unwrap().text.words
        };
        call(&page, "act.press", json!({ "key": "Enter" }), Ok(json!({})));
        call(&page, "tree.view", json!({}), Ok(view.clone()));
        let without = words(0);
        call(
            &page,
            "tree.read",
            peek.clone(),
            Ok(read("Thank you\n", &[])),
        );
        assert_eq!(done(&page), [step("act.press", State::Done)]);
        assert_eq!(words(0), format!("{without}\n\nits text:\nThank you"));
        // One text, and none that says less than the page does.
        call(&page, "tree.read", peek.clone(), Ok(read("Another", &[])));
        assert!(words(0).ends_with("Thank you"));
        call(&page, "act.press", json!({ "key": "Enter" }), Ok(json!({})));
        call(&page, "tree.view", json!({}), Ok(view.clone()));
        call(&page, "tree.read", peek, Ok(read("Long", &["## Part"])));
        assert_eq!(words(1), without);
        // What an agent looks at after a step that failed is no answer to that.
        let refused = RpcError::new(ErrorKind::NotActionable, "covered");
        call(
            &page,
            "act.click",
            json!({ "target": { "ref": 4 } }),
            Err(refused),
        );
        call(&page, "tree.view", json!({}), Ok(view));
        assert_eq!(
            done(&page)[2..],
            [
                step("act.click", State::Failed),
                step("tree.view", State::Done)
            ]
        );
    }

    #[test]
    fn a_step_that_was_held_goes_on_when_it_is_confirmed() {
        let page = tab("held");
        let target = json!({ "ref": 9 });
        let held = || RpcError::new(ErrorKind::NeedsConfirmation, "not done yet");
        call(&page, "act.click", json!({ "target": target }), Err(held()));
        assert_eq!(done(&page), [step("act.click", State::Held)]);
        // Another one isn't its yes.
        let other = json!({ "target": { "ref": 10 }, "confirm": true });
        call(&page, "act.click", other, Ok(json!({})));
        assert_eq!(done(&page).len(), 2);
        call(&page, "act.click", json!({ "target": target }), Err(held()));
        let sure = json!({ "target": target, "confirm": true, "request_id": "r1" });
        let id = with(&page, |t| t.steps[2].id);
        let yes =
            json!({ "page": page.0, "target": target, "confirm": true, "timeout_ms": 60_000 });
        let began = Call::of(&claude(), "act.click", &yes, None);
        begins(&page);
        asks();
        assert_eq!(done(&page)[2], step("act.click", State::Waits));
        answered(Said::Yes);
        began.ended(&Ok(json!({})));
        assert_eq!(done(&page)[2..], [step("act.click", State::Done)]);
        assert_eq!(
            with(&page, |t| (t.steps[2].id, t.steps[2].asked)),
            (id, Some(Some(Said::Yes)))
        );
        // Done, it is another one the next time.
        call(&page, "act.click", sure, Ok(json!({})));
        assert_eq!(done(&page).len(), 4);
    }

    #[test]
    fn a_no_is_told_as_one() {
        let page = tab("no");
        let params = json!({ "page": page.0, "target": { "ref": 9 }, "confirm": true });
        let began = Call::of(&claude(), "act.click", &params, None);
        begins(&page);
        asks();
        answered(Said::No);
        began.ended(&Err(RpcError::new(
            ErrorKind::Forbidden,
            "the user said no",
        )));
        assert_eq!(done(&page), [step("act.click", State::Refused)]);
        let (rows, work) = rows(&page);
        assert_eq!((work.steps, work.asked, work.failed), (1, 1, 0));
        assert!(rows[0].flag && rows[0].asked);
    }

    #[test]
    fn a_call_refused_before_anything_was_done_is_a_step() {
        let page = tab("refused");
        let refused = || RpcError::new(ErrorKind::Forbidden, "this site only lets agents read");
        let params = json!({ "page": page.0, "target": { "ref": 9 } });
        Call::of(&claude(), "act.click", &params, None).ended(&Err(refused()));
        assert_eq!(done(&page), [step("act.click", State::Failed)]);
        // Not on a page that isn't the agent's, nor one nothing is kept of.
        let others = refused().with("page", page.0.clone());
        Call::of(&claude(), "act.click", &params, None).ended(&Err(others));
        let elsewhere = json!({ "page": "steps.elsewhere", "target": { "ref": 9 } });
        Call::of(&claude(), "act.click", &elsewhere, None).ended(&Err(refused()));
        assert_eq!(done(&page).len(), 1);
        assert!(!tabs().contains_key(&PageId("steps.elsewhere".into())));
        // A call that broke off isn't left as one under way.
        let gone = Call::of(&claude(), "act.click", &params, None);
        begins(&page);
        drop(gone);
        assert_eq!(done(&page)[1], step("act.click", State::Failed));
        assert_eq!(with(&page, |t| t.going), 0);
    }

    #[test]
    fn a_script_stands_before_what_it_did() {
        let page = tab("script");
        let run = Running::of(&claude(), "script.run", &json!({ "code": "…" }));
        run_is("steps-test-1");
        let by = Some("steps-test-1");
        call_of(&page, "tree.view", json!({}), by, Ok(news(1)));
        assert_eq!(done(&page), [], "what it looked at is its own business");
        call_of(
            &page,
            "act.click",
            json!({ "target": { "ref": 4 } }),
            by,
            Ok(json!({})),
        );
        assert_eq!(
            done(&page),
            [
                step("script.run", State::Going),
                step("act.click", State::Done)
            ]
        );
        call_of(
            &page,
            "act.press",
            json!({ "key": "Enter" }),
            by,
            Ok(json!({})),
        );
        run.ended(&Ok(json!({ "result": 1 })));
        let all = [
            step("script.run", State::Done),
            step("act.click", State::Done),
            step("act.press", State::Done),
        ];
        assert_eq!(done(&page), all);
        assert!(with(&page, |t| t.steps[0].last == t.steps[2].id));
        // It isn't one more than the steps it made.
        assert_eq!(rows(&page).1.steps, 2);
    }

    #[test]
    fn what_is_kept_has_a_limit() {
        let page = PageId("p".into());
        let other = PageId("q".into());
        let mut all = HashMap::from([
            (page.clone(), Tab::default()),
            (other.clone(), Tab::default()),
        ]);
        let full = |after: u64, mb: usize| Moment {
            picture: Some(Arc::new(vec![0; mb << 20])),
            seen: None,
            ..moment(after, &[])
        };
        for after in 1..=10 {
            all.get_mut(&page).unwrap().remember(full(after, 1));
            trim(&mut all, &page);
        }
        let kept: Vec<u64> = all[&page].moments.iter().map(|m| m.after).collect();
        assert_eq!(kept, (3..=10).collect::<Vec<_>>(), "the newest of a page");
        // Of all pages together the oldest go, whosever they are.
        for n in 0..8 {
            let id = PageId(format!("r{n}"));
            let mut tab = Tab::default();
            (1..=8).for_each(|after| tab.remember(full(after, 1)));
            all.insert(id.clone(), tab);
            trim(&mut all, &id);
        }
        assert!(all.values().map(Tab::bytes).sum::<usize>() <= ALL_BYTES);
        assert!(all[&page].moments.is_empty(), "the oldest went first");
        assert_eq!(all[&PageId("r7".into())].moments.len(), 8);
        // And no more than so many steps.
        let tab = all.get_mut(&other).unwrap();
        let call = Call::of(&claude(), "act.press", &json!({ "key": "a" }), None);
        let step = NOW.with(|n| Step::of(n.borrow().as_ref().unwrap(), "Beans".into()));
        drop(call);
        (0..STEPS_KEPT as u64 + 5).for_each(|id| {
            tab.push(Step { id, ..step.clone() });
        });
        assert_eq!((tab.steps.len(), tab.steps[0].id), (STEPS_KEPT, 5));
    }

    #[test]
    fn a_step_is_shown_with_the_page_before_it_and_after_it() {
        let page = tab("around");
        let click = |node: u32| json!({ "target": { "ref": node } });
        let id = |n: usize| with(&page, |t| t.steps[n].id);
        let after = |n: usize, elements: &[Element]| {
            let now = moment(id(n), elements);
            with(&page, |t| t.remember(now));
        };
        let covered = |mut e: Element| {
            e.covered = true;
            e
        };
        let (menu, add) = (element(4, "button", "Menu"), element(7, "button", "Add"));
        call(&page, "tree.view", json!({}), Ok(news(1)));
        after(0, &[menu.clone(), covered(add.clone())]);
        think(&page);
        // Refused: the agent's own view didn't have it, the page did.
        let over = RpcError::new(ErrorKind::NotActionable, "covered");
        let over = over.with("reason", "covered").with("over", "“Cookies”");
        call(&page, "act.click", click(7), Err(over));
        let nameless = with(&page, |t| t.nameless());
        assert_eq!(nameless.len(), 1);
        assert_eq!((nameless[0].0, nameless[0].1), (id(1), 7));
        with(&page, |t| {
            let aim = t.steps[1].aim.as_mut().unwrap();
            (aim.role, aim.name) = ("button".into(), "Add".into());
        });
        after(1, &[menu.clone(), covered(add.clone())]);
        assert!(with(&page, |t| t.nameless()).is_empty());
        call(&page, "act.click", click(4), Ok(json!({})));
        after(2, &[menu.clone(), add.clone(), element(61, "link", "Cart")]);

        let texts = |s: &Shown| s.facts.iter().map(|f| f.text.clone()).collect::<Vec<_>>();
        let shown = |n: usize, after: bool| show(&page, id(n), after).unwrap();
        let before = shown(1, false);
        assert_eq!((before.sides, before.mine), ([true, true], Some(7)));
        assert_eq!(texts(&before), ["It was covered"]);
        assert_eq!(
            before.scene.as_ref().unwrap().mine,
            Some(([10.0, 20.0, 80.0, 30.0], 0.0))
        );
        let later = shown(1, true);
        assert_eq!(
            texts(&later),
            [
                "Something lay over it: “Cookies”. The press never reached the page.",
                "Nothing new on the page"
            ]
        );
        let menu = shown(2, true);
        assert_eq!(menu.fresh, [61]);
        assert_eq!(
            texts(&menu),
            ["Nothing lies over “Add” any more", "New element: Cart"]
        );
        // The first has no page before it that is known: what is after it is shown.
        let first = shown(0, false);
        assert_eq!((first.sides, first.after), ([false, true], true));
        // One more between it and the next moment: which that is, is said.
        call(&page, "act.click", click(4), Ok(json!({})));
        call(
            &page,
            "act.press",
            json!({ "key": "Escape" }),
            Ok(json!({})),
        );
        after(4, &[add]);
        let between = shown(3, true);
        assert!(between.note.as_ref().is_some_and(|n| n.contains("{time}")));
        assert!(between.fresh.is_empty() && !texts(&between).iter().any(|t| t.contains("went")));
        assert_eq!(shown(4, true).note, None);
        // Without any moment it is still told.
        with(&page, |t| t.moments.clear());
        let bare = shown(1, false);
        assert_eq!((bare.sides, bare.scene.is_none()), ([false, false], true));
        assert_eq!(bare.note.as_deref(), Some(pw_i18n::STEP_NO_PICTURE()));
        assert!(show(&page, u64::MAX, false).is_none());
    }

    #[test]
    fn a_page_that_shows_the_same_has_the_same_elements_until_something_is_done() {
        let page = tab("same");
        let id = |n: usize| with(&page, |t| t.steps[n].id);
        let picture = |after: u64| Moment {
            seen: None,
            ..moment(after, &[])
        };
        let known = |now: Moment| {
            with(&page, |t| {
                t.remember(now);
                t.moments.back().unwrap().elements().map(|e| e.len())
            })
        };
        call(&page, "tree.view", json!({}), Ok(news(1)));
        assert_eq!(
            known(moment(id(0), &[element(4, "button", "Menu")])),
            Some(1)
        );
        think(&page);
        call(&page, "tree.read", json!({}), Ok(json!({})));
        assert_eq!(known(picture(id(1))), Some(1));
        // It shows something else, or stands elsewhere.
        let other = Moment {
            picture: Some(Arc::new(vec![1; 100])),
            ..picture(id(1))
        };
        assert_eq!(known(other), None);
        assert_eq!(
            known(moment(id(1), &[element(4, "button", "Menu")])),
            Some(1)
        );
        let mut down = picture(id(1));
        down.stand.scroll = [0.0, 40.0];
        assert_eq!(known(down), None);
        // An action may leave another page that looks no different.
        assert_eq!(
            known(moment(id(1), &[element(4, "button", "Menu")])),
            Some(1)
        );
        call(&page, "act.press", json!({ "key": "a" }), Ok(json!({})));
        assert_eq!(known(picture(id(2))), None);
        assert_eq!(with(&page, |t| t.moments.len()), 3, "one for each step");
    }

    #[test]
    fn a_moment_the_user_got_into_is_not_the_steps() {
        let page = tab("late");
        call(&page, "act.press", json!({ "key": "a" }), Ok(json!({})));
        let taken = |was: Taking| {
            with(&page, |t| (t.theirs, t.taking) = (false, Some(was)));
            taken_over(&page, true);
            with(&page, |t| t.taking)
        };
        assert_eq!(taken(Taking::Looks), Some(Taking::Late));
        // Painted already it is the page as the step left it.
        assert_eq!(taken(Taking::Paints), Some(Taking::Paints));
    }

    #[test]
    fn an_element_is_known_again_by_its_number_or_by_its_name() {
        let aim = |node, role: &str, name: &str| Aim {
            node,
            role: role.into(),
            name: name.into(),
            shown: None,
        };
        let all = [
            element(4, "button", "Add"),
            element(5, "button", "Add"),
            element(60, "link", "Cart"),
        ];
        let found = |a: Aim| mine_in(&a, &all, 50).map(|e| e.node);
        assert_eq!(found(aim(Some(5), "button", "Add")), Some(5));
        // A number the agent didn't have is this look's own.
        assert_eq!(found(aim(Some(60), "button", "Pay")), None);
        assert_eq!(found(aim(Some(60), "link", "Cart")), Some(60));
        assert_eq!(found(aim(None, "", "Cart")), Some(60));
        assert_eq!(found(aim(None, "button", "Add")), None, "which of the two?");
        assert_eq!(found(aim(None, "", "")), None);
    }

    #[test]
    fn little_memory_takes_the_old_pictures_first() {
        let mut tab = Tab::default();
        (1..=15).for_each(|after| tab.remember(moment(after, &[])));
        tab.ease(false);
        let pictures = |t: &Tab| t.moments.iter().filter(|m| m.picture.is_some()).count();
        assert_eq!((tab.moments.len(), pictures(&tab)), (15, PICTURES_EASED));
        assert!(tab.moments.back().unwrap().picture.is_some());
        tab.ease(true);
        assert!(tab.moments.is_empty());
    }
}
