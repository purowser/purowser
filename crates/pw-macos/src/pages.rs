//! Pages as the control layer sees them: by `PageId`, with no windows or tabs in sight. This is the seam between
//! the protocol (`control.rs`) and how a platform keeps pages. On macOS, agents' pages are tabs of the browser
//! windows (shown in an agent stage while hidden); the Linux host keeps them its own way behind the same functions.
//!
//! Everything here runs on the main thread.

use std::rc::Rc;
use std::sync::mpsc;

use pw_core::tabs::{Owner, TabId};
use pw_protocol::methods as m;
use pw_protocol::types::{AgentId, PageId};

use crate::page::Page;
use crate::window::{BrowserWindow, Shared};
pub use crate::window::{RequestKind, SendHow};

/// A page that exists right now.
#[derive(Clone)]
pub struct PageRef {
    window: Shared,
    tab: TabId,
    id: PageId,
}

/// The window is being changed by the code that called into us: try again later.
#[derive(Debug)]
pub struct Busy;

pub fn page_id(window: usize, tab: TabId) -> PageId {
    PageId(format!("p{window}.{}", tab.0))
}

fn parse(id: &PageId) -> Option<(usize, TabId)> {
    let (w, t) = id.0.strip_prefix('p')?.split_once('.')?;
    Some((w.parse().ok()?, TabId(t.parse().ok()?)))
}

/// Agents never reach a private window (D-43): its tabs aren't found, listed, copied or lent, and no page or
/// question of theirs goes into it. A window being borrowed counts as not private (it is checked again on use).
fn agents_may_use(w: &Shared) -> bool {
    w.try_borrow().map_or(true, |w| !w.is_private())
}

fn window_by_id(id: usize) -> Option<Shared> {
    crate::app::with_state(|s| {
        s.windows
            .iter()
            .find(|w| {
                w.try_borrow()
                    .is_ok_and(|w| w.id() == id && !w.is_private())
            })
            .cloned()
    })
    .flatten()
}

/// The window an agent's new page or a question to the user goes to: the key window, else the first; never a
/// private one.
fn front_window(mtm: objc2::MainThreadMarker) -> Option<Shared> {
    crate::app::key_window(mtm)
        .filter(agents_may_use)
        .or_else(|| windows().into_iter().next())
}

fn windows() -> Vec<Shared> {
    crate::app::with_state(|s| s.windows.clone())
        .unwrap_or_default()
        .into_iter()
        .filter(agents_may_use)
        .collect()
}

/// Ends a stuck page's web process for a caller that loads it again itself (`page.reload`): the window
/// expects it, so it shows no crash overlay and doesn't reload on its own.
pub fn restart_for_caller(id: &PageId) -> bool {
    let Some((wid, tab)) = parse(id) else {
        return false;
    };
    window_by_id(wid)
        .and_then(|w| {
            w.try_borrow_mut()
                .ok()
                .map(|mut w| w.restart_page(tab, false))
        })
        .unwrap_or(false)
}

/// The page, if it exists. `Err(Busy)` while its window is borrowed.
pub fn find(id: &PageId) -> Result<Option<PageRef>, Busy> {
    let Some((wid, tab)) = parse(id) else {
        return Ok(None);
    };
    let Some(window) = window_by_id(wid) else {
        return Ok(None);
    };
    let exists = window
        .try_borrow()
        .map_err(|_| Busy)?
        .tab_owner(tab)
        .is_some();
    Ok(exists.then(|| PageRef {
        window,
        tab,
        id: id.clone(),
    }))
}

/// Shows the user a page, with the steps agents took there under it.
pub fn show_steps(id: &PageId) {
    if let Ok(Some(page)) = find(id)
        && let Ok(mut w) = page.window.try_borrow_mut()
    {
        w.select_tab(page.tab);
        w.show_strip();
        w.ns_window().makeKeyAndOrderFront(None);
    }
}

/// Opens a page for `owner` in the background (an agent never takes the user's focus). `light`: a tab read for its
/// text only (no images, fonts or media).
pub fn open_as(
    mtm: objc2::MainThreadMarker,
    owner: Owner,
    url: Option<&str>,
    light: bool,
) -> Result<Option<PageRef>, Busy> {
    let Some(window) = front_window(mtm) else {
        return Ok(None);
    };
    let tab = window
        .try_borrow_mut()
        .map_err(|_| Busy)?
        .open_tab_as(owner, url, false, light);
    let id = page_id(window.try_borrow().map_err(|_| Busy)?.id(), tab);
    Ok(Some(PageRef { window, tab, id }))
}

/// Every page of `agent`: its own, then users' pages it was lent.
pub fn of_agent(agent: &str) -> Result<Vec<PageRef>, Busy> {
    let owner = Owner::Agent(agent.to_owned());
    let mut out = vec![];
    for window in windows() {
        let w = window.try_borrow().map_err(|_| Busy)?;
        let id = w.id();
        for tab in w.tabs_of(&owner).into_iter().chain(w.granted_tabs(agent)) {
            out.push(PageRef {
                window: window.clone(),
                tab,
                id: page_id(id, tab),
            });
        }
    }
    Ok(out)
}

/// How many agents' pages are open, all agents together (the session's `max_pages`).
pub fn agent_page_count() -> Result<usize, Busy> {
    let mut n = 0;
    for window in windows() {
        let w = window.try_borrow().map_err(|_| Busy)?;
        n += w
            .tab_snapshots()
            .iter()
            .filter(|t| t.owner != "human")
            .count();
    }
    Ok(n)
}

/// The pages `agent` owns (not lent ones), by id.
pub fn ids_of(agent: &str) -> Result<Vec<PageId>, Busy> {
    let owner = Owner::Agent(agent.to_owned());
    let mut out = vec![];
    for window in windows() {
        let w = window.try_borrow().map_err(|_| Busy)?;
        out.extend(w.tabs_of(&owner).into_iter().map(|t| page_id(w.id(), t)));
    }
    Ok(out)
}

/// Applies content-blocker rules to agents' pages (resource policies, 2.14).
pub fn apply_content_rules(rules: Option<&objc2_web_kit::WKContentRuleList>) {
    for w in windows() {
        if let Ok(w) = w.try_borrow() {
            w.apply_content_rules(rules);
        }
    }
}

impl PageRef {
    fn read<R>(&self, f: impl FnOnce(&BrowserWindow, TabId) -> R) -> Result<R, Busy> {
        let w = self.window.try_borrow().map_err(|_| Busy)?;
        Ok(f(&w, self.tab))
    }

    fn write<R>(&self, f: impl FnOnce(&mut BrowserWindow, TabId) -> R) -> Result<R, Busy> {
        let mut w = self.window.try_borrow_mut().map_err(|_| Busy)?;
        Ok(f(&mut w, self.tab))
    }

    pub fn owner(&self) -> Result<Option<Owner>, Busy> {
        self.read(|w, t| w.tab_owner(t))
    }

    /// The agent a user's page is lent to (`page.access_request`).
    pub fn lent_to(&self) -> Result<Option<String>, Busy> {
        self.read(|w, t| w.access_holder(t))
    }

    /// Whether it is in a private window.
    pub fn private(&self) -> Result<bool, Busy> {
        self.read(|w, _| w.is_private())
    }

    /// The engine view, unless the page is suspended or gone.
    pub fn page(&self) -> Result<Option<Rc<Page>>, Busy> {
        self.read(|w, t| w.page_of(t))
    }

    /// The URL it shows (or showed before it fell asleep).
    pub fn url(&self) -> Result<String, Busy> {
        self.read(|w, t| w.tab_url(t))
    }

    /// Wakes it if it sleeps (`by`: "call", "awake"); whether it was asleep.
    pub fn wake(&self, by: &'static str) -> Result<bool, Busy> {
        self.write(|w, t| w.wake_tab(t, by))
    }

    /// It woke and its page didn't come back: asleep again as it was (`Window::sleep_again`).
    pub fn sleep_again(&self) -> Result<bool, Busy> {
        self.write(|w, t| w.sleep_again(t))
    }

    /// Its agent called on it: the sleep timer starts again.
    pub fn touch(&self) -> Result<(), Busy> {
        self.write(|w, t| w.touch_tab(t))
    }

    /// How long it may go without a call before it sleeps; `None` never on a timer.
    pub fn set_sleep_after(&self, after: Option<std::time::Duration>) -> Result<(), Busy> {
        self.write(|w, t| w.set_sleep_after(t, after))
    }

    pub fn info(&self) -> Result<m::PageInfo, Busy> {
        self.read(|w, t| {
            let page = w.page_of(t);
            let response = page.as_ref().and_then(|p| p.came_with());
            m::PageInfo {
                page: self.id.clone(),
                owner: match w.tab_owner(t) {
                    Some(Owner::Agent(a)) => pw_protocol::types::Owner::Agent(AgentId(a)),
                    _ => pw_protocol::types::Owner::Human,
                },
                url: w.tab_url(t),
                title: w.tab_title(t),
                loading: page.as_ref().is_some_and(|p| p.is_loading()),
                readiness: None,
                reused: false,
                asleep: w.is_asleep(t),
                status: response.map(|(s, _)| s),
                retry_after_s: response.and_then(|(_, r)| r),
                refused: page
                    .as_ref()
                    .and_then(|p| p.data_loads(std::time::Duration::ZERO))
                    .map(|l| l.refused)
                    .filter(|n| *n > 0),
            }
        })
    }

    /// Its agent goes on in the page that lies under the screen of one that didn't open.
    pub fn uncover(&self) -> Result<bool, Busy> {
        self.write(|w, t| w.uncover(t))
    }

    pub fn close(&self) -> Result<(), Busy> {
        self.write(|w, t| w.close_tab(t))
    }

    /// The user is looking at it right now.
    pub fn is_shown(&self) -> Result<bool, Busy> {
        self.read(|w, t| w.is_shown(t))
    }

    /// The user took it over from its agent.
    pub fn is_taken_over(&self) -> Result<bool, Busy> {
        self.read(|w, t| w.is_taken_over(t))
    }

    /// The JS dialog the page waits on: kind, message, default text.
    pub fn pending_dialog(&self) -> Result<Option<(&'static str, String, String)>, Busy> {
        self.read(|w, t| w.pending_dialog(t))
    }

    /// The dialog waiting for an answer on the tab: its kind and what it says.
    pub fn open_dialog(&self) -> Result<Option<(crate::requests::DialogKind, String)>, Busy> {
        self.read(|w, t| w.open_tab_dialog(t))
    }

    pub fn answer_dialog(&self, accept: bool, text: Option<&str>) -> Result<bool, Busy> {
        self.write(|w, t| w.answer_tab_dialog(t, accept, text))
    }

    /// A file chooser the page opened: whether it takes several files.
    pub fn pending_files(&self) -> Result<Option<bool>, Busy> {
        self.read(|w, t| w.pending_files(t))
    }

    pub fn answer_files(&self, paths: &[std::path::PathBuf]) -> Result<bool, Busy> {
        self.write(|w, t| w.answer_tab_files(t, paths))
    }

    /// What the agent last did here, shown to the user.
    pub fn set_last_action(&self, text: String) -> Result<(), Busy> {
        self.write(|w, t| w.set_last_action(t, text))
    }
}

/// A question an agent put to the user, in the window it was asked in.
pub struct Question {
    window: usize,
    id: u64,
}

/// Asks the user to give `agent` a page (a fork of theirs, or a new one).
pub fn ask_fork(
    mtm: objc2::MainThreadMarker,
    allowed: bool,
    id: u64,
    agent: String,
    kind: RequestKind,
    reply: mpsc::Sender<Option<TabId>>,
) -> Result<Option<Question>, Busy> {
    let Some(window) = front_window(mtm) else {
        return Ok(None);
    };
    let mut w = window.try_borrow_mut().map_err(|_| Busy)?;
    w.request_fork(allowed, id, agent, kind, reply);
    Ok(Some(Question { window: w.id(), id }))
}

/// Whether the tab in front of the window agents' requests go to shows one of the browser's own pages (which no
/// copy or access hands out).
pub fn front_shows_own_page(mtm: objc2::MainThreadMarker) -> bool {
    front_window(mtm).is_some_and(|w| {
        w.try_borrow()
            .is_ok_and(|w| w.active_page().is_some_and(|p| p.shows_own_page()))
    })
}

/// The page id for a tab a fork answer gave, in the question's window.
pub fn forked_page(q: &Question, tab: TabId) -> PageId {
    page_id(q.window, tab)
}

/// Asks the user to type a value into a field of `page` for its agent (`act.fill_secret`).
pub fn ask_secret(
    page: &PageRef,
    id: u64,
    agent: String,
    field: String,
    site: String,
    reply: mpsc::Sender<Option<String>>,
) -> Result<Question, Busy> {
    page.write(|w, _| w.request_secret(id, agent, field, site, reply))?;
    let window = page.read(|w, _| w.id())?;
    Ok(Question { window, id })
}

/// Asks the user to do something in `page`, its agent's tab (`page.ask_help`).
pub fn ask_help(
    page: &PageRef,
    id: u64,
    agent: String,
    reason: String,
    reply: mpsc::Sender<crate::window::HelpAnswer>,
) -> Result<Question, Busy> {
    page.write(|w, tab| w.request_help(id, agent, tab, reason, reply))?;
    let window = page.read(|w, _| w.id())?;
    Ok(Question { window, id })
}

/// The call waiting on a help request stopped for good (agent control turned off): the request goes.
pub fn withdraw_help(q: &Question) {
    if let Some(w) = window_by_id(q.window)
        && let Ok(mut w) = w.try_borrow_mut()
    {
        w.withdraw_help(q.id);
    }
}

/// The call waiting on a help request timed out: the request stays a while for the agent's next call.
pub fn orphan_help(q: &Question) {
    if let Some(w) = window_by_id(q.window)
        && let Ok(mut w) = w.try_borrow_mut()
    {
        w.orphan_help(q.id);
    }
}

/// Withdraws a question its agent stopped waiting for.
pub fn withdraw(q: &Question) {
    if let Some(w) = window_by_id(q.window)
        && let Ok(mut w) = w.try_borrow_mut()
    {
        w.cancel_fork(q.id);
        w.cancel_secret(q.id);
    }
}

impl Question {
    /// Sendable to another thread and back: the main thread resolves it again.
    pub fn parts(&self) -> (usize, u64) {
        (self.window, self.id)
    }

    pub fn from_parts((window, id): (usize, u64)) -> Self {
        Self { window, id }
    }
}
