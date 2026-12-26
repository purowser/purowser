//! Methods: each is a type implementing [`Method`], tying the wire name to its params and result.

use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::types::{
    AgentId, BlobRef, CallMeta, NodeRef, Owner, PageId, SessionId, StateToken, Target,
};

pub trait Method {
    const NAME: &'static str;
    /// Its doc comment, for the protocol reference.
    const DOC: &'static str = "";
    type Params: Serialize + DeserializeOwned + JsonSchema;
    type Result: Serialize + DeserializeOwned + JsonSchema;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HostHealthResult {
    /// Main-thread run loop passes that took longer than 50 / 100 / 250 ms since the host started, and the
    /// longest one. Over 250 ms the engine was unresponsive.
    pub stalls_over_50: u64,
    pub stalls_over_100: u64,
    pub stalls_over_250: u64,
    pub longest_stall_ms: u64,
    /// The host and its web content processes, in bytes.
    pub memory: u64,
    pub uptime_ms: u64,
}

/// Result of methods that return nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Empty {}

macro_rules! methods {
    ($($(#[doc = $doc:literal])* $ty:ident = $name:literal ($params:ty) -> $result:ty;)*) => {
        $(
            $(#[doc = $doc])*
            pub enum $ty {}
            impl Method for $ty {
                const NAME: &'static str = $name;
                const DOC: &'static str = concat!($($doc, "\n"),*);
                type Params = $params;
                type Result = $result;
            }
        )*

        /// Every method name in protocol order.
        pub const ALL: &[&str] = &[$($name),*];

        /// Calls `f::<M>()` for every method (used by schema generation).
        pub fn for_each(v: &mut impl Visit) {
            $(v.visit::<$ty>();)*
        }
    };
}

pub trait Visit {
    fn visit<M: Method>(&mut self);
}

methods! {
    /// Version and capability negotiation; must be the first call on a connection.
    Hello = "hello" (HelloParams) -> HelloResult;
    /// How the engine host is doing: main-thread stalls, memory, uptime.
    HostHealth = "host.health" (Empty) -> HostHealthResult;
    /// Daemon (`purowserd`): a new session (its own profile and headless engine host).
    SessionCreate = "session.create" (SessionCreateParams) -> SessionInfo;
    SessionList = "session.list" (Empty) -> SessionListResult;
    /// Starts the session's host if it isn't running.
    SessionOpen = "session.open" (SessionRef) -> SessionInfo;
    /// Stops the session's host; its data stays.
    SessionClose = "session.close" (SessionRef) -> Empty;
    SessionDelete = "session.delete" (SessionRef) -> Empty;
    /// Turns this connection into one with the session's host (started if needed): every later message goes to
    /// it, starting with `hello`.
    SessionAttach = "session.attach" (SessionRef) -> SessionInfo;
    /// (On a session's host.) The session's site data as an encrypted blob, to carry it to another machine:
    /// cookies (HttpOnly included), and localStorage and IndexedDB of every origin opened in it. In the user's
    /// browser this asks the user first.
    SessionExport = "session.export" (SessionExportParams) -> SessionExportResult;
    /// (On a session's host.) Brings an exported blob's site data into this session (same-named IndexedDB
    /// databases are replaced). In the user's browser this asks the user first.
    SessionImport = "session.import" (SessionImportParams) -> SessionDataCounts;
    /// Opens a background tab for the caller (a URL or search text, or a blank one). An agent's tab sleeps once
    /// the agent hasn't called on it for `sleep_after` seconds (default 600; see `page.sleep_after`). A load that
    /// fails before its page comes answers `nav_failed` with the reason (and the tab goes); a network hiccup is
    /// tried once more first.
    PageOpen = "page.open" (PageOpenParams) -> PageInfo;
    PageList = "page.list" (PageListParams) -> PageListResult;
    PageClose = "page.close" (PageRef) -> Empty;
    /// Sends the page to a URL or search text. A load that fails before its page comes answers `nav_failed` with
    /// the reason; a network hiccup is tried once more first.
    PageNavigate = "page.navigate" (PageNavigateParams) -> NavResult;
    /// Asks the user for a copy of the tab they are looking at (same history and sign-ins). Waits for their
    /// answer: the new page (owned by the caller), `forbidden` if they decline, `timeout` if they don't answer.
    PageForkRequest = "page.fork_request" (ForkRequestParams) -> PageInfo;
    /// Asks the user to let the caller work in the tab they are looking at (their sign-ins, their page) for a
    /// while. Allowed: the page (still the user's; it can't be closed), usable until the time runs out or the user
    /// revokes it, and paused whenever the user looks at it. `forbidden` if they decline, `timeout` if no answer.
    PageAccessRequest = "page.access_request" (AccessRequestParams) -> PageInfo;
    /// Asks the user to do something in one of the caller's own tabs that only they can (a security check, a
    /// sign-in, a choice), with a short `reason` they read. They see it on whatever tab they are on, take the tab
    /// over, do it and give it back: then this returns. `forbidden` if they decline (or no one can be asked here),
    /// `not_found` if the tab closes, `timeout` if they haven't finished within `timeout_ms`: the request stays two
    /// more minutes, and calling again with the same page keeps waiting on it.
    PageAskHelp = "page.ask_help" (AskHelpParams) -> Empty;
    /// Back, forward and reload: `nav_failed` with the reason if the load fails before its page comes (the page
    /// keeps what it showed).
    PageBack = "page.back" (PageRef) -> NavResult;
    PageForward = "page.forward" (PageRef) -> NavResult;
    PageReload = "page.reload" (PageRef) -> NavResult;
    /// How long one of the caller's own tabs may go without a call before it sleeps: its engine view and process
    /// are released, its history and URL kept. `secs: null` (or absent): never on a timer. Any call on a sleeping
    /// page wakes it first (the page loads again from its history: scroll, form input and media position are
    /// lost), and that call's result carries `woke: true, state_lost: true`. Never asleep: a tab the user is
    /// looking at, playing media, using the camera / microphone / screen, showing a dialog, or with an open
    /// challenge. Under memory pressure agents' tabs sleep first, the user's only after them. `page.slept` and
    /// `page.woke` events say when it happens. A page that can't load again when woken (its site is unreachable)
    /// answers the call with `nav_failed` and sleeps on as it was (`page.slept`, reason `load_failed`): the next
    /// call tries again. A call that takes it elsewhere (`page.navigate`, back, forward, reload) goes through.
    PageSleepAfter = "page.sleep_after" (PageSleepAfterParams) -> Empty;
    /// Wakes one of the caller's sleeping pages now (no-op if it is awake) and waits until it loaded again.
    PageAwake = "page.awake" (PageRef) -> PageAwakeResult;
    /// Answers the JS dialog (`alert` / `confirm` / `prompt`) the page is waiting on (see `dialog.open` events).
    PageDialog = "page.dialog" (DialogParams) -> Empty;
    /// The visible viewport as an image (for checks a text view can't answer: layout, charts, captchas).
    PageScreenshot = "page.screenshot" (ScreenshotParams) -> ScreenshotResult;
    /// Events from the caller's pages after `since`; waits up to `timeout_ms` for the first one (long poll).
    EventsPoll = "events.poll" (EventsPollParams) -> EventsPollResult;
    /// Pushes the caller's events on this connection as they happen (`event` notifications) until
    /// `events.unsubscribe` or the connection closes. A subscriber that falls behind never slows the browser: it
    /// gets `events.lagged` and catches up from the journal.
    EventsSubscribe = "events.subscribe" (EventsSubscribeParams) -> EventsSubscribeResult;
    EventsUnsubscribe = "events.unsubscribe" (SubscriptionRef) -> Empty;
    /// Waits until the page's visible text contains `text` (or, with `gone`, no longer does). The text of a frame of
    /// another site in the page counts too.
    WaitText = "wait.text" (WaitTextParams) -> WaitResult;
    /// Waits until an element matching `selector` exists (or, with `gone`, none does), in the page or in a frame of
    /// another site in it.
    WaitSelector = "wait.selector" (WaitSelectorParams) -> WaitResult;
    /// The caller's journal: what happened in its pages, every action it took and every request of its own that may
    /// change something at a site, durable across restarts. An entry says whether the user was asked and what they said
    /// (`asked`: `yes`, `no` or `nothing`), and whether something went out that can't be taken back (`sends`).
    JournalQuery = "journal.query" (JournalQueryParams) -> JournalQueryResult;
    /// Adds the caller's own note to its journal (kind `agent.note`): what it was asked, what it answered. Its
    /// claim, kept apart from what the browser recorded.
    JournalNote = "journal.note" (JournalNoteParams) -> Empty;
    /// What the caller did on one of its pages, as a test that does it again: a script for `script.run` or
    /// a pytest test. Elements are found by role and name, typed text is a parameter.
    JournalExport = "journal.export" (JournalExportParams) -> JournalExportResult;
    /// The caller's notes matching a page (or all of them without `page`). Agents only ever see their own notes.
    NotesList = "notes.list" (NotesListParams) -> NotesListResult;
    NotesAdd = "notes.add" (NoteSpecParams) -> crate::notes::Note;
    NotesUpdate = "notes.update" (NoteUpdateParams) -> crate::notes::Note;
    NotesDelete = "notes.delete" (NoteIdParams) -> Empty;
    /// The interactive semantic tree (refs for `act.*`).
    TreeView = "tree.view" (TreeViewParams) -> TreeViewResult;
    /// One element's role and name, without a whole tree: what a client checks about the element it is about to
    /// act on.
    TreeDescribe = "tree.describe" (TreeDescribeParams) -> TreeDescribeResult;
    /// What sending the form `target` (a field) belongs to would send, by the rule that holds a send for `confirm`:
    /// its button and its fields as they would go (never the key that lets it go: only the held action's own answer
    /// carries that). No `held`: the field is in no form, or the form doesn't send anything that can't be taken back.
    TreeSends = "tree.sends" (TreeDescribeParams) -> TreeSendsResult;
    /// The page as text or Markdown (reading mode).
        TreeRead = "tree.read" (TreeReadParams) -> TreeReadResult;
    /// Structured data from the page (or inside `target`): tables, lists, forms with their fields, JSON-LD and
    /// page metadata. Password values are never returned.
    TreeExtract = "tree.extract" (TreeExtractParams) -> TreeExtractResult;
    ActClick = "act.click" (ActTargetParams) -> ActionResult;
    ActDblclick = "act.dblclick" (ActTargetParams) -> ActionResult;
    /// Drags `target` onto `to`: a press on the target, the pointer's way to `to` with the button held, a release
    /// (a slider, a sortable list, a canvas). For a draggable element, a link, a picture or selected text, the drag
    /// the page starts is run by the browser, not the system (whose drag follows the user's real pointer): the page
    /// gets a person's drag events. From script (`trusted:false`) only while the user's own button is down, or where
    /// the page started no drag.
    ActDrag = "act.drag" (ActDragParams) -> ActionResult;
    /// Clicks a file input (or a control that opens a file chooser) and answers the chooser with `files`
    /// (absolute paths; empty = cancel).
    ActUpload = "act.upload" (ActUploadParams) -> ActionResult;
    /// Copies an image to the caller's own clipboard (never the user's): the image an element shows, or one at a
    /// URL. The file is kept in the caller's folder; `act.paste` puts it into a page.
    ActCopyImage = "act.copy_image" (ActCopyImageParams) -> ActCopyImageResult;
    /// Pastes what the caller last copied (`act.copy_image`) into an element, or the focused one: a file input
    /// takes it, anything else gets a paste event (then a drop).
    ActPaste = "act.paste" (ActPasteParams) -> ActionResult;
        ActFill = "act.fill" (ActFillParams) -> ActionResult;
    /// Asks the user to type the value for `target` (a password, a one-time code…) in the browser; the browser
    /// fills it in. The value never reaches the caller, the journal or the logs. `forbidden` if the user
    /// declines, `timeout` if they don't answer.
    ActFillSecret = "act.fill_secret" (ActFillSecretParams) -> ActionResult;
    /// Types text with trusted key events into the target (or the focused element).
    ActType = "act.type" (ActTypeParams) -> ActionResult;
    /// Presses one key or chord (`Enter`, `Shift+Tab`, `Meta+a`).
    ActPress = "act.press" (ActPressParams) -> ActionResult;
    /// Moves the pointer over the target: the page gets its moves, and its `:hover` rules apply. Where the page
    /// can't take pointer moves (the user watches the tab while another app is in front), the events come from
    /// script (`trusted:false`).
    ActHover = "act.hover" (ActTargetParams) -> ActionResult;
    ActFocus = "act.focus" (ActTargetParams) -> ActionResult;
    /// Scrolls the target into view by the wheel (the page, then the box it is in, a frame of another site's
    /// document); or, with `dx` / `dy` (CSS pixels), turns the wheel by that distance over the page, or over the
    /// target when one is given (a list inside the page scrolls), as far as the page goes and 6,000 px at most (the
    /// answer says how far it went). `trusted:false` where the wheel couldn't take it all the way and the rest was
    /// scrolled from script.
    ActScroll = "act.scroll" (ActScrollParams) -> ActionResult;
    /// Sets a checkbox / radio / switch to `checked` with a trusted click (no-op if it already is).
    ActCheck = "act.check" (ActCheckParams) -> ActionResult;
    /// Picks an option of a `<select>` by value or visible label. A pop-up list is pressed with the pointer and its
    /// menu answered by the browser without being shown, after a hand's moment over it: the list's own `input` and
    /// `change`, no key, nothing on the user's screen. A list shown open (`size` above one, `multiple`): a click on
    /// the option's row, after the list turned under the wheel to show it (the option becomes its only choice).
    ActSelect = "act.select" (ActSelectParams) -> ActionResult;
    /// Fills several fields of a form as one action: text typed with trusted key events (replacing what a field
    /// holds), `<select>` options by label or value, checkboxes / radios / switches set. The page settles once, at
    /// the end, and one effect report covers it. A field that appears only after an earlier one is filled (a
    /// city list after the country) is waited for once. Fails at the first field that can't be filled, saying
    /// which (`data.field`) and how many were (`data.filled`).
    ActFillForm = "act.fill_form" (ActFillFormParams) -> ActionResult;
    /// Runs a JavaScript program as the caller, in a sandboxed worker (no files, network or processes): it drives the
    /// caller's pages through the same methods (`browser.open`, `page.find`, `page.click`, …; see the scripting
    /// guide) and returns what it passes to `result()`. Stops at the first uncaught error (`script_failed`).
    ScriptRun = "script.run" (ScriptRunParams) -> ScriptRunResult;
    /// Stops a running script of the caller.
    ScriptCancel = "script.cancel" (ScriptRef) -> Empty;
    /// Requests the session's proxy saw, newest last. Agents see those of their own pages; in a headless
    /// session, all of the session's.
    NetList = "net.list" (NetListParams) -> NetListResult;
    /// One request with headers and bodies.
    NetGet = "net.get" (NetGetParams) -> crate::net::Exchange;
    /// Reads, or changes, what the proxy records. Turning `decrypt` on in the user's browser asks the user first
    /// (`forbidden` if they decline).
    NetConfig = "net.config" (NetConfigParams) -> NetConfigResult;
    /// Adds an interception rule; it applies to requests the caller may see (`net.list`).
    NetIntercept = "net.intercept" (crate::net::Rule) -> crate::net::RuleInfo;
    /// The caller's interception rules.
    NetRules = "net.rules" (Empty) -> NetRulesResult;
    NetUnintercept = "net.unintercept" (NetIdParams) -> Empty;
    /// Lets a held request go on (optionally changed), drops it, or answers it with a mock response.
    NetResolve = "net.resolve" (NetResolveParams) -> Empty;
    /// Sends a captured request again (optionally changed) and waits for the response (Repeater).
    NetReplay = "net.replay" (NetReplayParams) -> crate::net::Exchange;
    /// Sends a new request through the session and waits for the response (a workflow's data step).
    NetSend = "net.send" (NetSendParams) -> crate::net::Exchange;
    /// Sends a request from one of the caller's pages, through the engine itself (its TLS, its cookies for the
    /// site), with the template's placeholders filled in. Subject to the page's CORS rules.
    NetFetch = "net.fetch" (NetFetchParams) -> NetFetchResult;
    /// Downloads a URL with one of the caller's pages' session (its cookies, no CORS) into the caller's own
    /// folder, for `act.upload` or to hand on: an image found on a page, a document.
    NetSave = "net.save" (NetSaveParams) -> NetSaveResult;
    /// Writes text into a new file in the caller's own folder: what a script has collected needn't go through its
    /// answer (`browser.save` in a script).
    FileSave = "file.save" (FileSaveParams) -> FileSaveResult;
    /// Reloads one of the caller's pages and records its traffic again: the session then knows the page's cookies
    /// and tokens again (after a restart). For a host the proxy only tunnels, the requests are read from inside the
    /// browser (needs `contents` on), and the page stays watched afterwards (`net.watch`).
    NetCapture = "net.capture" (NetCaptureParams) -> NetCaptureResult;
    /// Starts or stops reading, from inside the browser, the requests one of the caller's own pages makes from now
    /// on (after a press, while typing) on hosts the proxy only tunnels, without decryption: they appear in
    /// `net.list` and in an action's `requests`. Needs `contents` on. A watch ends when its page closes, after 5
    /// minutes in which the caller hasn't looked at the page's requests, or when the caller's last connection
    /// closes; at most 3 pages are watched at a time.
    NetWatch = "net.watch" (NetWatchParams) -> NetWatchResult;
    /// Saves a workflow (a new version when the name exists); private to the caller.
    WorkflowSave = "workflow.save" (crate::workflow::WorkflowSpec) -> crate::workflow::WorkflowInfo;
    /// The caller's workflows, those for `url` when given.
    WorkflowList = "workflow.list" (WorkflowListParams) -> WorkflowListResult;
    WorkflowGet = "workflow.get" (WorkflowNameParams) -> crate::workflow::Workflow;
    WorkflowDelete = "workflow.delete" (WorkflowNameParams) -> Empty;
    /// Runs a workflow (or resumes a paused run): done, needs input, or diverged.
    WorkflowRun = "workflow.run" (WorkflowRunParams) -> crate::workflow::RunOutcome;
    /// Drafts a workflow from what the caller just did on a page: where its data came from (the page's own JSON
    /// request, found in the network history) as a `data` step, or a `read` step. Not saved: the caller finishes the
    /// draft (choices, stop conditions, actions) and saves it.
    WorkflowLearn = "workflow.learn" (WorkflowLearnParams) -> WorkflowLearnResult;
    /// Hands the remaining items of a task to the browser: a workflow (a draft or a saved one)
    /// runs for each in the background, a few tabs at a time, while the caller goes on. Read-only steps only. The
    /// items the caller did by hand (`done`) run first and must give the same results.
    WorkflowSpawn = "workflow.spawn" (crate::workflow::SpawnParams) -> WorkflowSpawnResult;
    /// A spawned run's state and its items that changed since `cursor`; with `wait_ms`, waits for the run to stop
    /// running (done, diverged, failed, needs input, paused, cancelled).
    WorkflowStatus = "workflow.status" (WorkflowStatusParams) -> crate::workflow::BatchStatus;
    /// Stops a spawned run: no new items, the running ones stop, their tabs close; finished items stay.
    WorkflowCancel = "workflow.cancel" (WorkflowRunRef) -> crate::workflow::BatchStatus;
    /// Goes on with a spawned run that paused, waits for input, was interrupted by a restart, or stopped at an item
    /// that diverged or failed (that item is handed back, `skipped`).
    WorkflowResume = "workflow.resume" (WorkflowRunRef) -> crate::workflow::BatchStatus;
    /// Used by the workflow runner: step `step` of run `run` (a side effect) is about to be done. Recorded on disk
    /// first, so it never runs twice, even after a crash.
    WorkflowMark = "workflow.mark" (WorkflowMarkParams) -> Empty;
    /// Become (or stop being) the profile's challenge handler: CAPTCHA and 2FA checks found on agents' pages are
    /// handed to it (`challenge.detected` event and access to the page) until it calls `challenge.done`.
    ChallengeHandle = "challenge.handle" (ChallengeHandleParams) -> Empty;
    /// The check on `page` is over (solved or given up): the handler's access ends, the page's agent goes on.
    ChallengeDone = "challenge.done" (ChallengeDoneParams) -> Empty;
    /// Observe mode for one of the caller's pages: hooks in the page's own world report its requests,
    /// listeners, history and storage as `page.observed` events, from the next load on (the page is reloaded).
    /// Off by default: the hooks can be noticed by the page.
    PageObserve = "page.observe" (PageObserveParams) -> Empty;
    /// Resource policy: what agents' tabs don't load (`image`, `font`, `media`, `tracker`), for
    /// speed and memory. Applies to every agent tab, open or not yet; never to the user's. No `kinds`: read it.
    ResourcesBlock = "resources.block" (ResourcesBlockParams) -> ResourcesBlockResult;
    /// Open checks on pages the caller owns or handles.
    ChallengeList = "challenge.list" (Empty) -> ChallengeListResult;
    /// Saves a sign-in for a site: into the caller's own vault (only it sees it, and using it needs no grant), or,
    /// with `shared`, into the agents' shared one (using it needs the user's leave per agent and site). The password is
    /// sealed with the profile's key, kept in the macOS Keychain. Whether the user is asked is their setting
    /// (`own-sign-ins`, `shared-sign-ins`).
    CredentialAdd = "credential.add" (CredentialAddParams) -> Empty;
    /// Removes a sign-in from the caller's own vault, or, with `shared`, from the agents' shared one. Whether the user
    /// is asked is their setting.
    CredentialRemove = "credential.remove" (CredentialRemoveParams) -> Empty;
    /// Saved sign-ins the caller sees (sites and usernames, never passwords): its own, the agents' shared ones, and the
    /// user's shared passwords where it may use them; each with its vault and whether the caller may use it.
    CredentialList = "credential.list" (Empty) -> CredentialListResult;
    /// Types a saved sign-in's username or password into a field, on a page of that site or in a frame of it (a
    /// sign-in frame another site's page holds). The caller never sees
    /// the password; the first use per site asks the user (GUI) or needs `pw credential grant` (headless).
    ActFillCredential = "act.fill_credential" (ActFillCredentialParams) -> ActionResult;
}

// ── hello ───────────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HelloParams {
    /// The client's protocol version; the server answers with the version both will speak.
    pub protocol: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<ClientInfo>,
    /// Agent identity token; the server assigns `agent.id` from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// Parts of the protocol that aren't there unless asked for, turned on for this connection:
    /// `speculative_workflows` (`workflow.spawn` and its run's methods). A name the server doesn't know is ignored.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
    /// How long this agent's input takes: `quick` (a practised hand: the pointer travels, presses and keys take a
    /// hand's time), `person` (a person's pace) or `instant` (nothing waits: for sites of one's own and for
    /// measuring). Holds for the agent, on all its connections, until its last one closes; without it, the
    /// browser's own (`quick` unless it was started with another).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pace: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClientInfo {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HelloResult {
    pub protocol: String,
    pub capabilities: Capabilities,
    pub agent: AgentInfo,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AgentInfo {
    pub id: AgentId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Capabilities {
    /// `macos`, `linux`.
    pub platform: String,
    /// `webkit`.
    pub engine: String,
    pub engine_version: String,
    pub headless: bool,
    /// Whether `act.*` input arrives as trusted user input (`isTrusted`).
    pub trusted_input: bool,
    /// Methods this server implements; anything else returns `unsupported`.
    pub methods: Vec<String>,
}

// ── session (daemon) ─────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionCreateParams {
    /// A label for people (≤ 64 chars).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "SessionLimits::is_none")]
    pub limits: SessionLimits,
}

/// What a session may use. Over a limit, `page.open` fails with `limit_exceeded`; past `max_minutes` the host
/// stops (its profile stays, and the session can be opened again).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionLimits {
    /// Agents' pages open at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_pages: Option<u32>,
    /// How long the host runs after it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_minutes: Option<u32>,
}

impl SessionLimits {
    pub fn is_none(&self) -> bool {
        self.max_pages.is_none() && self.max_minutes.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionRef {
    pub session: SessionId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionInfo {
    pub session: SessionId,
    pub name: String,
    /// Unix milliseconds.
    pub created: u64,
    /// Its engine host is up.
    pub running: bool,
    #[serde(default, skip_serializing_if = "SessionLimits::is_none")]
    pub limits: SessionLimits,
    /// The daemon gave up restarting its host (it kept failing): why. `session.open` tries again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionListResult {
    pub sessions: Vec<SessionInfo>,
}

// ── page ────────────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageRef {
    pub page: PageId,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageOpenParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// When one of the caller's tabs already shows this URL (or was opened or sent to it), return that tab
    /// (`reused`) instead of opening another.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reuse: bool,
    /// Seconds without a call from the caller after which the tab sleeps (default 600). See `page.sleep_after`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleep_after: Option<u64>,
    /// A tab only read for its text: it loads no images, fonts or media (whatever `resources.block` says for the
    /// caller's other tabs). It is ready sooner, and asks the site for less. A spawned run's tabs are opened so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub light: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageSleepAfterParams {
    pub page: PageId,
    /// Seconds without a call after which the page sleeps (at least 1); `null`: never on a timer.
    #[serde(default)]
    pub secs: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageAwakeResult {
    /// It was asleep and woke.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub woke: bool,
    /// Woke: its page state (scroll, form input, media position) was lost; it loaded again from its history.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub state_lost: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageInfo {
    pub page: PageId,
    pub owner: Owner,
    pub url: String,
    pub title: String,
    pub loading: bool,
    /// After `page.open` with a URL: whether the page got ready.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readiness: Option<Readiness>,
    /// `page.open` with `reuse`: an existing tab came back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reused: bool,
    /// Asleep (see `page.sleep_after`): the next call wakes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asleep: bool,
    /// The HTTP status its current document came with, when known (not for a page from the cache or history).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// With a 429 or 503: the seconds the site asked to wait (`Retry-After`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_after_s: Option<u32>,
    /// How many of the page's own data requests the site refused (429, 503) since this document loaded: what the
    /// page shows may be missing what they would have brought.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageListParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageListResult {
    pub pages: Vec<PageInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageNavigateParams {
    pub page: PageId,
    pub url: String,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NavResult {
    /// Final URL after redirects.
    pub url: String,
    /// HTTP status of the main document, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    pub state: StateToken,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readiness: Option<Readiness>,
}

/// Whether a page that just loaded is ready: its content shown, not a skeleton. Ready = the document loaded and
/// its own scripts ran, no data request of the page in flight, no DOM change for a moment, no busy marker shown
/// (`aria-busy`, a progress bar, a skeleton; a turning spinner while the page has little text), and the site's
/// ready hooks (notes of kind `ready`) matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Readiness {
    pub ready: bool,
    /// Time from the load to ready (or to giving up).
    pub ms: u64,
    /// Not ready: what it was still waiting for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<String>,
    /// Ready, but this many data requests to the page's own site were still in flight when it was handed over (a
    /// page that came with its text isn't held for them long): more content may arrive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub in_flight: Option<u32>,
    /// The address gave a file to download, not a page: the tab shows what it did before (a new one nothing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downloaded: Option<Download>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AccessRequestParams {
    /// How long the access lasts once allowed (default 10, max 60).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    /// How long to wait for the user (default and max 120 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ForkRequestParams {
    /// How long to wait for the user (default and max 120 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

/// How long `page.ask_help` and `act.fill_secret` wait for the person when the call names no limit, and at most.
pub const PERSON_WAIT_MS: u64 = 300_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AskHelpParams {
    pub page: PageId,
    /// What the user should do, in a few words (the first 140 characters are shown).
    pub reason: String,
    /// How long to wait this time (default and max 300 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DialogParams {
    pub page: PageId,
    /// OK (true) or Cancel (false). An `alert` only has OK.
    pub accept: bool,
    /// Text for a `prompt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    /// Smaller; the default.
    #[default]
    Jpeg,
    Png,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScreenshotParams {
    pub page: PageId,
    #[serde(default)]
    pub format: ImageFormat,
    /// Scale down to at most this many pixels wide (default 1280).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_width: Option<u32>,
    /// The whole page, not only what is on the screen: the browser goes down the page once, so that what loads as it
    /// comes near is there, and back. The page is laid out as on the screen; what is fixed to the window's lower edge is at
    /// the page's end. At most 20,000 CSS pixels of it (`cut`). Not a tab of the user's while they look at it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
    /// Into a file in the agent's own folder, as `net.save`: the result has its `path`, and no `data`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub save: bool,
    /// The file's name (default `picture.jpg`); the format's ending is added where it has another. One that is taken
    /// gets a number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Why a picture of the whole page isn't all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Cut {
    /// The page goes on below what is in the picture: it is longer than one may be, or grew meanwhile.
    Long,
    /// The page itself doesn't scroll, a part of it does: what is on the screen.
    Inside,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ScreenshotResult {
    /// `image/jpeg` or `image/png`.
    pub media_type: String,
    pub width: u32,
    pub height: u32,
    /// Base64 image data; empty for a picture that was saved.
    pub data: String,
    /// The file it was saved to (`save`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The file's size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// `full`, and not all of the page is in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<Cut>,
    /// The page's state in the picture, the same token a `tree.view` answers with: with an equal `state` and an equal
    /// `viewport`, nothing that can be acted on changed between the two and the page didn't scroll. Left out when
    /// the page changed or scrolled while the picture was taken.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<StateToken>,
    /// `[width, height, scroll_x, scroll_y]` in CSS pixels as the picture was taken (`width` / `viewport[0]` is the
    /// picture's scale). The whole page (`full`) begins at its top, wherever it was scrolled to. Left out where the page
    /// can't be asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<[f64; 4]>,
}

// ── events ──────────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventsPollParams {
    /// Return events with `seq > since` (0 = everything still buffered).
    #[serde(default)]
    pub since: u64,
    /// Wait this long for a first event when there is none yet (default 0: return at once; max 60 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// Only this page's events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageId>,
    /// At most this many events (default 256).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventsSubscribeParams {
    /// Kinds to push: exact (`dialog.open`) or a family ending in `.` (`page.`). Default: everything except the
    /// high-volume `dom.` family.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<String>>,
    /// Only this page's events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageId>,
    /// Start after this event `seq` (from `events.poll` or an earlier subscription); default: from now on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EventsSubscribeResult {
    /// Carried by every notification of this subscription.
    pub subscription: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SubscriptionRef {
    pub subscription: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EventsPollResult {
    pub events: Vec<crate::types::Event>,
    /// Pass as `since` next time.
    pub next: u64,
    /// Events after `since` were dropped from the buffer before this poll; resynchronize (e.g. `page.list`).
    pub lagged: bool,
}

// ── wait ────────────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitTextParams {
    pub page: PageId,
    pub text: String,
    #[serde(default)]
    pub gone: bool,
    /// Default 10 000, max 60 000; past it the call fails with `timeout`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitSelectorParams {
    pub page: PageId,
    pub selector: String,
    #[serde(default)]
    pub gone: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WaitResult {
    pub waited_ms: u64,
    pub state: StateToken,
    /// What came only after the page was handed over as ready: save this note (`notes.add`) and later loads of
    /// such pages wait for it themselves (a site ready hook).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready_hook: Option<crate::notes::NoteSpec>,
}

// ── journal ─────────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JournalQueryParams {
    /// Entries with `seq > since`.
    #[serde(default)]
    pub since: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageId>,
    /// Exact kind (`action.done`, `action.failed`, `request.done`…) or a family prefix ending in `.` (`page.`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// At most this many (default 200, max 1000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// Only entries at or after this time (ms since the epoch), e.g. from `events.lagged`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_ts: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct JournalQueryResult {
    /// Oldest first. `seq` is the journal's own sequence (strictly increasing, gapless when written).
    pub entries: Vec<crate::types::Event>,
    /// Pass as `since` for the next page of results.
    pub next: u64,
    /// The journal stopped recording (disk full) or dropped old entries (size / age limit) — see `journal.*`
    /// entries.
    pub complete: bool,
}

// ── notes ───────────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NotesListParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NotesListResult {
    pub notes: Vec<crate::notes::Note>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NoteSpecParams {
    pub note: crate::notes::NoteSpec,
    /// The page whose element `note.target.ref` names (required with a ref).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NoteUpdateParams {
    pub id: String,
    pub note: crate::notes::NoteSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NoteIdParams {
    pub id: String,
}

// ── tree ────────────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TreeViewParams {
    pub page: PageId,
    /// The `state` of the caller's previous view of this page: if it is still the latest one the server sent,
    /// the result carries only the changes (`delta`) instead of all nodes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<StateToken>,
    /// Byte budget for the node list (default 12 000; 0 = no limit). Nodes in the viewport are kept first, then the
    /// nearest ones; `truncated` says whether any were left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_bytes: Option<u64>,
    /// A look that isn't the caller's view: the base for the next `since` stays the previous view (a client
    /// checking the page for its own purposes doesn't take a change away from what the agent sees next).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub peek: bool,
    /// Only the elements with these words (case-insensitive, a plural finds the singular) in their name, value,
    /// description, form, region or nearest heading: a heading's name gives its section's elements. When five items
    /// (rows, posts) or fewer have the words, in an element or in their own text, each comes whole with up to eight
    /// of its elements (a row's buttons beside the title that matched). Within the budget as usual; never a delta,
    /// and not the base of the next one (it's a part of the page).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub find: Option<String>,
    /// As the page is now: no wait for a page that just loaded to finish filling itself in (see `still_changing`),
    /// nor for one whose next document is still on its way (see `still_loading`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    /// Each element's `key` too, where the page gives it one: for finding the same element again once the page has
    /// changed (a script does), not for a model to read.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keys: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TreeViewResult {
    pub state: StateToken,
    /// Section headings the nodes sit under (`Node.heading` indexes into this).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headings: Vec<String>,
    /// `[width, height, scroll_x, scroll_y]` in CSS pixels.
    #[serde(default)]
    pub viewport: [f64; 4],
    /// All nodes, unless `delta` is set (then empty).
    pub nodes: Vec<Node>,
    pub truncated: bool,
    /// When `truncated`: the headings the elements left out sit under, in page order (about 600 bytes at most,
    /// ending with `…` when there are more): where they are, for a `find`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outline: Vec<String>,
    /// When `truncated`: where elements were left out between kept ones (a list laid out in columns keeps the next
    /// column's top items, on screen, over the first column's lower ones): before which node, and how many.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gaps: Vec<ViewGap>,
    /// When `truncated`: forms among the elements left out (a text field and a button, outside the page's header,
    /// footer, navigation or search), at most two, with their fields and button: a form far down can be acted on
    /// without a search.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forms_beyond: Vec<FormBeyond>,
    /// The page had just loaded and was still changing when the look's wait (1.5 s at most) ended: parts may still
    /// be filling in; look again for them (or give the site a `ready` note).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub still_changing: bool,
    /// What the page was still waiting for when the look ended (it waited 10 s at most): its next document (what the
    /// look shows is then the one before, or nothing), its content to show, or, for a `find` without a match, the rest
    /// of its files. Look again in a few seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still_loading: Option<String>,
    /// The HTTP status the site answered the page with, when that is an error (400 and above).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// The type of a document that has nothing in it to act on and isn't a web page (`application/pdf`, `text/xml`, a
    /// picture's): `tree.read` gives what it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    /// The caller's notes that match this page (so it doesn't have to ask).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<crate::notes::Note>,
    /// Changes since the view named by `since`; apply with [`crate::delta::apply`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<crate::delta::TreeDelta>,
    /// A CAPTCHA or 2FA check found on the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub challenge: Option<Challenge>,
}

/// A form a view left out (past its byte budget): its name and the elements to fill and send it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FormBeyond {
    pub name: String,
    pub fields: Vec<FieldBeyond>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FieldBeyond {
    pub node: NodeRef,
    pub role: String,
    pub name: String,
}

/// Elements a view left out (past its byte budget) right before one it kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewGap {
    pub before: NodeRef,
    pub left_out: u32,
}

/// A check standing between an agent and its page: recognised by Purowser, never solved by it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Challenge {
    pub page: PageId,
    /// `captcha` or `two_factor`.
    pub kind: String,
    /// `cloudflare`, `recaptcha`, `hcaptcha`, `arkose`, `datadome`, `perimeterx`, `aws-waf` for CAPTCHAs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// What it was recognised by (a widget's URL, a field's label).
    #[serde(default)]
    pub evidence: String,
    /// The agent whose page it is.
    pub owner: String,
    /// The handler working on it, if there is one; the owner's actions wait until it is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handler: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    /// A script for `script.run`.
    Js,
    /// A pytest test using the Python SDK's `purowser_session` fixture.
    Pytest,
    /// A program with the Python SDK, in the user's browser.
    Python,
    /// A program with the TypeScript SDK, in the user's browser.
    Typescript,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JournalNoteParams {
    /// What the note is (`task`, `answer`, …); letters, digits, `_` and `-`, at most 32.
    pub label: String,
    /// At most 8 KB; longer is cut.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JournalExportParams {
    pub page: PageId,
    pub format: ExportFormat,
    /// The test's or the program's name.
    pub name: String,
    /// The values typed on the page (`user` → `alice`): they become parameters with these defaults. Typed text
    /// that is none of them becomes a parameter to give when the test runs (the journal doesn't keep it).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub inputs: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct JournalExportResult {
    pub code: String,
    /// What to check or fill in.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ResourcesBlockParams {
    /// Empty: block nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kinds: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ResourcesBlockResult {
    pub kinds: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowMarkParams {
    pub run: String,
    pub step: usize,
    /// The step finished (marked again after it ran): without this mark, a crash or an error in it leaves its outcome
    /// unknown (`unknown_outcome`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PageObserveParams {
    pub page: PageId,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CredentialAddParams {
    /// The site (`github.com`): its subdomains share it.
    pub site: String,
    pub username: String,
    pub password: String,
    /// Into the agents' shared vault, which every agent sees (only with the user's yes), instead of your own.
    #[serde(default)]
    pub shared: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CredentialRemoveParams {
    pub site: String,
    pub username: String,
    /// From the agents' shared vault (only with the user's yes) instead of your own.
    #[serde(default)]
    pub shared: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CredentialInfo {
    pub site: String,
    pub username: String,
    /// The caller may use it: always for its own; otherwise the user lets it sign in to this site.
    pub granted: bool,
    pub vault: CredentialVault,
}

/// Where a saved sign-in is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CredentialVault {
    /// The caller's own: only it sees it, and using it needs no grant.
    Own,
    /// The agents' shared vault: every agent sees it; using it needs the user's leave for the site.
    Agents,
    /// The user's saved passwords, which they share with agents (shown only where the caller may use them).
    User,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CredentialListResult {
    pub credentials: Vec<CredentialInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CredentialField {
    Username,
    Password,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActFillCredentialParams {
    pub page: PageId,
    pub target: Target,
    pub field: CredentialField,
    /// Default: the site of the field's document (the page's, or the frame's it is in).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    /// Which saved sign-in, when the site has several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// How long to wait for the user's leave, the first time (default and max 120 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChallengeHandleParams {
    /// `false` stops handling.
    #[serde(default = "yes")]
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChallengeDoneParams {
    pub page: PageId,
    /// Whether the check was passed (the page's agent decides what to do either way).
    pub solved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ChallengeListResult {
    pub challenges: Vec<Challenge>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Node {
    #[serde(rename = "ref")]
    pub node: NodeRef,
    /// ARIA role (explicit or implicit).
    pub role: String,
    /// Accessible name.
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// For links: where it goes — `#fragment` for a place on the same page, a path on the page's own site, else the
    /// full URL (at most 300 characters).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The ref of the item (`article`, list item, a data table's row) this element is in: which post or row a link
    /// or button belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub within: Option<u32>,
    /// The site of the frame this element is in, when that frame is another site's than the page's (a payment or
    /// sign-in form brought in from elsewhere): its document isn't the page's, and what is typed there goes to that
    /// site.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<String>,
    pub state: NodeState,
    /// `[x, y, width, height]` in CSS pixels, viewport coordinates.
    #[serde(rename = "box")]
    pub bounds: [f64; 4],
    /// What `act.*` accepts on this node: `click`, `fill`, `focus`, …
    pub ops: Vec<String>,
    /// Index into `TreeViewResult.headings`: the heading this node stands under, the nearest one before it, or its
    /// card's own title where that comes later (a link around its title, a star button before it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<u32>,
    /// The form this control belongs to (its accessible name, `name` or `id`; `"form"` if it has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub form: Option<String>,
    /// Region outside the main content: `nav`, `header`, `footer`, `aside`, `dialog`, `search`, `menu`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Accessible description (`aria-describedby`, `title`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Ids of the caller's notes about this element.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// A drop-down list's choices as shown (the first 8; `option_count` says how many when there are more): set it
    /// with `act.select` and one of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kids: Vec<Node>,
    /// With `keys` only: the element's own `id` (`id:…`) or, without a usable one, its `name` (`name:…`), as the
    /// page's markup gives it. Left out when it looks made up for the moment (a long run of digits, a generated
    /// prefix): it is meant to survive the page loading again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NodeState {
    pub enabled: bool,
    pub visible: bool,
    pub in_viewport: bool,
    pub focused: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    /// For nodes in the viewport: another element (overlay, banner, modal) covers the node's center, so a click
    /// would land on that element instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obscured: Option<bool>,
    /// What the control says of itself beside that, in ARIA's words, and only what is so: `pressed` (a button that stays
    /// on), `selected` (a tab, an option), `current` (a link to where the page is), `expanded` (what it opens is open),
    /// `invalid` (the page takes no such value).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aria: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReadFormat {
    #[default]
    Text,
    Markdown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TreeReadParams {
    pub page: PageId,
    /// `text`: all the page shows. `markdown`: its main content, with headings, lists, tables, links and pictures, and
    /// formulas as TeX.
    #[serde(default)]
    pub format: ReadFormat,
    /// Inline up to this many bytes; larger content comes back as a blob.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<u64>,
    /// Only the parts of the content that have these words (case-insensitive, a plural finds the singular, link
    /// targets don't count): paragraphs, list items, table rows under their header row, definitions with their
    /// term, each under its nearest heading; a heading that has them brings its section, first. No part with
    /// every word: the parts with the most of them. Nothing in Markdown's main content: the lines of the whole
    /// visible text that have them. `max_bytes` applies to what is found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub find: Option<String>,
    /// As the page is now: no wait for a page that just loaded to finish filling itself in (see `still_changing`),
    /// nor for one whose next document is still on its way (see `still_loading`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub now: bool,
    /// A read for the client's own purposes, not an answer its agent is given: the user, shown what an agent was told
    /// of a page, isn't shown it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub peek: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExtractKind {
    Tables,
    Lists,
    Forms,
    Jsonld,
    Meta,
    /// Images the page shows (not in the default: only when asked for).
    Images,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TreeExtractParams {
    pub page: PageId,
    /// What to extract (default: all kinds but `images`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<ExtractKind>,
    /// Only inside this element.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// At most this many items per kind and rows per table / list (default 50, max 500).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_items: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExtractedTable {
    #[serde(rename = "ref")]
    pub node: NodeRef,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Rows left out past `max_items`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more_rows: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExtractedList {
    #[serde(rename = "ref")]
    pub node: NodeRef,
    pub ordered: bool,
    pub items: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more_items: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExtractedField {
    #[serde(rename = "ref")]
    pub node: NodeRef,
    /// `text`, `email`, `password`, `checkbox`, `select`, `textarea`, …
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Current value; omitted for passwords.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    /// For selects and radio groups.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExtractedForm {
    #[serde(rename = "ref")]
    pub node: NodeRef,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub action: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub method: String,
    pub fields: Vec<ExtractedField>,
    /// Buttons that submit this form.
    pub submit: Vec<NodeRef>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TreeExtractResult {
    #[serde(default)]
    pub state: StateToken,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tables: Vec<ExtractedTable>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lists: Vec<ExtractedList>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forms: Vec<ExtractedForm>,
    /// Parsed `application/ld+json` blocks (unparseable ones left out).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub jsonld: Vec<serde_json::Value>,
    /// Title, description, canonical URL, language, Open Graph / Twitter tags.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub meta: std::collections::BTreeMap<String, String>,
    /// Shown images at least 32 px across with an http(s) address, in page order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ExtractedImage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ExtractedImage {
    #[serde(rename = "ref")]
    pub node: NodeRef,
    /// The address of the image shown (`currentSrc`: the picked one of a `srcset`). A thumbnail's is the
    /// thumbnail's; the full image is often shown after clicking it.
    pub src: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub alt: String,
    /// Natural size in pixels.
    pub width: u32,
    pub height: u32,
    /// The link the image sits in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TreeReadResult {
    pub state: StateToken,
    /// The content (with `find`: what was found), or its first `max_bytes` when `blob` is set.
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<BlobRef>,
    /// With `find`: what was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<ReadFound>,
    /// Where the rest is: the `##` / `###` headings after the cut (Markdown cut by `max_bytes`, no `find`), or the
    /// page's headings when `find` found nothing. About 600 bytes at most, ending with `…` when there are more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outline: Vec<String>,
    /// The page had just loaded and was still changing when the look's wait (1.5 s at most) ended: parts may still
    /// be filling in; look again for them (or give the site a `ready` note).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub still_changing: bool,
    /// What the page was still waiting for when the look ended (it waited 10 s at most): its next document (what the
    /// look shows is then the one before, or nothing), its content to show, or, for a `find` without a match, the rest
    /// of its files. Look again in a few seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still_loading: Option<String>,
    /// The HTTP status the site answered the page with, when that is an error (400 and above).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
    /// Markdown: the page has no main content that could be told from its menus and frames, and `text` is its whole
    /// visible text, plain, under its title.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole_text: bool,
    /// Markdown: the main content is less than a third of the text the page shows outside its menus, which is about
    /// this many characters: the rest stands in a form or a notice, and `format: text` has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shows: Option<u64>,
    /// The page shows no text (`text` has its title at most).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_text: bool,
    /// The type of a document that shows no text because it isn't a web page (`image/png`: a picture's own address).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<String>,
    /// Markdown: the modal dialog open over the page, by its name. It isn't in `text`; `tree.view` has its elements.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialog: Option<String>,
    /// The check (a CAPTCHA, a one-time code) that stands in the page's place. Not one on a page that can be read (a
    /// widget under a form): `tree.view` has those.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub challenge: Option<Challenge>,
}

/// What `tree.read {find}` found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReadFound {
    /// How many parts had the words.
    pub parts: u32,
    /// No part had every word: the parts shown have the most of them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
    /// Words the page has nowhere.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// Found only in the page's whole visible text (a menu, a footer, a sidebar), not in its main content: lines
    /// of it, without headings.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole_text: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TreeDescribeParams {
    pub page: PageId,
    pub target: Target,
}

/// Empty role and name: the target names nothing on the page now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TreeDescribeResult {
    pub role: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TreeSendsResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<HeldSend>,
}

/// A form's send, held until confirmed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HeldSend {
    /// The button that sends the form.
    pub button: NodeRef,
    pub role: String,
    pub name: String,
    /// Its form's other fields as they would go, one per line (`textbox “Email”: alex@example.com`).
    pub fields: String,
}

// ── act ─────────────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActTargetParams {
    pub page: PageId,
    pub target: Target,
    /// For a click on a button that sends, posts, buys or deletes: the key a `needs_confirmation` answer gave,
    /// after checking what would go out. Without it (or with a key for other contents) the click is held.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActFillParams {
    pub page: PageId,
    pub target: Target,
    pub value: String,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActFillSecretParams {
    pub page: PageId,
    pub target: Target,
    /// How long to wait for the user (default and max 300 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActTypeParams {
    pub page: PageId,
    /// Clicked first to focus it; omitted = type into whatever has focus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    pub text: String,
    /// Replace what the field holds: its content is selected and deleted with a real Backspace first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub clear: bool,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActPressParams {
    pub page: PageId,
    /// Key name (`Enter`, `Tab`, `Escape`, `Backspace`, `Delete`, `ArrowUp`…, `Home`, `End`, `PageUp`, `PageDown`,
    /// `F1` to `F12`, `Space`, or one character), optionally with modifiers: `Shift+`, `Control+`, `Alt+`, `Meta+`.
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// For Enter in a field of a form that sends: the key a `needs_confirmation` answer gave (as `act.click`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActDragParams {
    pub page: PageId,
    pub target: Target,
    pub to: Target,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActUploadParams {
    pub page: PageId,
    pub target: Target,
    pub files: Vec<String>,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActCopyImageParams {
    pub page: PageId,
    /// The image (or an element with one inside); or give `url`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// An image's address, downloaded with the page's session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ActCopyImageResult {
    /// Where the copy is kept (the caller's folder).
    pub path: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mime: String,
    /// The image's address.
    pub src: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardKind {
    Agent,
    System,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActPasteParams {
    pub page: PageId,
    /// Where to paste; default the focused element.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    /// `agent` (default): the caller's own clipboard, given to the page as a paste event. `system`: through the
    /// Mac clipboard, a trusted paste every site takes; only when the user allows it (Purowser menu), else
    /// `forbidden`. What the user had on it is put back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clipboard: Option<ClipboardKind>,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActScrollParams {
    pub page: PageId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    #[serde(default)]
    pub dx: f64,
    #[serde(default)]
    pub dy: f64,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActCheckParams {
    pub page: PageId,
    pub target: Target,
    #[serde(default = "yes")]
    pub checked: bool,
    #[serde(flatten)]
    pub meta: CallMeta,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActSelectParams {
    pub page: PageId,
    pub target: Target,
    /// Option `value`; or use `label`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Option text as shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(flatten)]
    pub meta: CallMeta,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActFillFormParams {
    pub page: PageId,
    /// In the order they are filled.
    pub fields: Vec<FormField>,
    #[serde(flatten)]
    pub meta: CallMeta,
}

/// One field of `act.fill_form`, with exactly one of `text`, `label` / `value` (a `<select>`) or `checked`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FormField {
    pub target: Target,
    /// Typed into the field, replacing what it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The option to pick, as shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The option to pick, by its `value`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// A checkbox, radio or switch set on or off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ActionResult {
    pub action: crate::types::ActionId,
    pub state: StateToken,
    /// Time until the page settled after the action (with the wait for the page it led to, see `Effects.nav`).
    pub settled_ms: u64,
    /// Whether the input arrived as trusted user input.
    pub trusted: bool,
    /// The ref a `point` / `selector` target resolved to; for typing, the field that took the target's place as it got
    /// the focus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<NodeRef>,
    /// The page was as asked already (`act.select` of the option its list shows): nothing was sent to it, so it
    /// heard no input and no change, as when a person chooses the item a menu already shows. A page that acts on
    /// the choice only hears one that changes: pick another option first, then this one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub already: bool,
    pub effects: Effects,
    /// Notes the engine applied (pacing waits, `wait_for`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applied_notes: Vec<crate::notes::AppliedNote>,
}

/// A file an action or a load started to download, as far as it had come when that answered (it waits for the file for
/// 3 s).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Download {
    /// Where it is once all of it has come (`done`): in the agent's own folder, or, from the user's tab, in their
    /// downloads folder.
    pub path: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
    /// Its bytes so far.
    pub bytes: u64,
    /// Why it stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// What the action observably caused.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Effects {
    /// The address the action led to, if it led to another one: another document, or another address in the same
    /// one (an app changed its route). The answer then waits for the page there as a navigation does: another
    /// document's load and readiness; after a route change only while the page says more is coming (a request of
    /// its own in flight, a busy marker, a ready hook not met), for a few seconds at most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nav: Option<String>,
    /// Pages the action opened.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<PageId>,
    /// JS dialogs the action raised (message text).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dialogs: Vec<String>,
    /// Downloads the action started (file names).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub downloads: Vec<String>,
    /// The files of those downloads.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub downloaded: Vec<Download>,
    /// Loads that failed and pages that crashed, on this page or pages it opened.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
    /// Requests sent while the action ran, as `METHOD url status` (the first 20; `requests_more` counts the
    /// rest). Tagged by time window, not true causality. Details: `net.list` / `net.get`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requests: Vec<String>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub requests_more: u32,
    /// Images the action made the page show (a pasted photo's preview, a picture sent in a chat), as
    /// `“alt” W×H` and the live region they came up in, if any. Shadow roots included.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// Lines the action added to the page's live regions (a chat's message log, a status line, an alert), as
    /// `role “name”: text`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub said: Vec<String>,
    /// After `act.upload`: the names of the files the target's file input holds (what the page was given, whether
    /// or not it shows a preview).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    /// The action (a plain click) opened a file chooser. It was cancelled: files go in with `act.upload` on the same
    /// element.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub file_chooser: bool,
    /// The browser's own UI the page opened from the action (a drop-down list's menu, a context menu, a date
    /// picker, a list's suggestions, a popover, the color panel): closed as it opened, since it would show on the
    /// user's screen. Set the field's value instead (`act.select`, `act.fill`). Also a copy the page made to the
    /// clipboard: an agent's page never writes the user's clipboard, so what was there is put back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked_ui: Vec<String>,
    /// After `act.scroll` of the page: what came of it, in words (new items below, the page grew, still loading, at
    /// the end, didn't move), so a page that loads as it is scrolled isn't taken as whole too early.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrolled: Option<String>,
}

// ── net ─────────────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetListParams {
    /// Exchanges with `id > since`.
    #[serde(default)]
    pub since: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<PageId>,
    /// Substring of the URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<crate::net::ExchangeState>,
    /// At most this many, the oldest first (default 200, max 1000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetListResult {
    pub exchanges: Vec<crate::net::ExchangeSummary>,
    /// Pass as `since` for the next page.
    pub next: u64,
    /// The caller's pages whose requests are read from inside the browser now (`net.watch`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub watching: Vec<PageId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetGetParams {
    pub id: u64,
    /// Include bodies (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bodies: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetConfigParams {
    /// Decrypt HTTPS in the proxy: needed to hold or change HTTPS requests. Off by default: while on, the
    /// proxy's own TLS client talks to sites, and some refuse it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decrypt: Option<bool>,
    /// Read the network contents of your own tabs, HTTPS included, from the engine (no decryption; the user
    /// approves it in their browser; on in headless sessions). Used by `workflow.learn` and `net.capture`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contents: Option<bool>,
    /// Keep response bodies (request bodies are kept for `net.replay` either way).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bodies: Option<bool>,
    /// While waiting for the user's answer to turning `decrypt` or `contents` on (default 120 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetConfigResult {
    pub decrypt: bool,
    #[serde(default)]
    pub contents: bool,
    pub bodies: bool,
    /// Bytes kept per body.
    pub body_limit: u64,
    /// Held requests go on unchanged after this long.
    pub hold_timeout_ms: u64,
    /// Hosts whose pages refused the session's certificate while decrypting (sites on the engine's HSTS preload
    /// list): their traffic is tunnelled, so it is recorded without contents.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undecryptable: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetRulesResult {
    pub rules: Vec<crate::net::RuleInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetIdParams {
    pub id: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetResolveParams {
    pub id: u64,
    pub decision: crate::net::Decision,
    /// The key a held change answered with (`needs_confirmation`, `data.confirm`): a request that isn't a read is
    /// changed on its way only with it, for exactly the method, address and body it would go with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetReplayParams {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modify: Option<crate::net::Modification>,
    /// Default 30 000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// Idempotency key. A repeat returns the cached result or reports completion after restart.
    /// Results over 64 KiB are never cached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// The key a held request answered with (`needs_confirmation`, `data.confirm`): a request that isn't a read goes
    /// only with it, for exactly the method, address and body it was given for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetFetchParams {
    pub page: PageId,
    #[serde(default = "get")]
    pub method: String,
    pub url: String,
    /// A `Cookie` header is dropped: the engine sends the site's cookies itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<crate::net::Header>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Default 30 000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// Idempotency key. A repeat returns the cached result or reports completion after restart.
    /// Results over 64 KiB are never cached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// The key a held request answered with (`needs_confirmation`, `data.confirm`): a request that isn't a read goes
    /// only with it, for exactly the method, address and body it was given for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
}

fn get() -> String {
    "GET".into()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetFetchResult {
    pub status: u16,
    /// After redirects.
    pub url: String,
    /// The response body as text, cut at 8 MB.
    pub body: String,
    #[serde(default)]
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetCaptureParams {
    pub page: PageId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetCaptureResult {
    /// Requests recorded.
    pub exchanges: usize,
    /// The page's host is one the proxy tunnels: its traffic was read from inside the browser.
    pub tunnelled: bool,
    /// The page stays watched (`net.watch`): what it requests from now on is recorded too.
    #[serde(default)]
    pub watching: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetWatchParams {
    pub page: PageId,
    /// `false` stops the watch. Default `true`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetWatchResult {
    /// Whether the page is watched now.
    pub watching: bool,
    /// Why it isn't, when asked to be (the proxy already records the page's requests itself, say).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetSendParams {
    /// Default `GET`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    pub url: String,
    /// Secrets only as placeholders seen in `net.get` (`⟦pw:cookie:…⟧` in a `Cookie` header, `⟦pw:header:…⟧`): the
    /// browser resolves them for this URL's site, or the call is `forbidden`. Cookies aren't added on their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<crate::net::Header>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    /// Default 30 000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// Idempotency key. A repeat returns the cached result or reports completion after restart.
    /// Results over 64 KiB are never cached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// The key a held request answered with (`needs_confirmation`, `data.confirm`): a request that isn't a read goes
    /// only with it, for exactly the method, address and body it was given for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetSaveParams {
    /// Whose session (cookies) the download uses.
    pub page: PageId,
    /// http(s) only.
    pub url: String,
    /// File name; default the server's. Path separators are replaced; a taken name gets ` (1)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Default 60 000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// Idempotency key: a repeat returns the first file instead of downloading again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NetSaveResult {
    /// Absolute path of the file, in the caller's folder (`~/.purowser/agents/<agent>/assets/`).
    pub path: String,
    pub bytes: u64,
    /// The type the server gave.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mime: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileSaveParams {
    /// The file's name. Path separators are replaced; a taken name gets ` (1)`.
    pub name: String,
    /// What goes into it (UTF-8), at most 16 MB.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileSaveResult {
    /// Absolute path of the file, in the caller's folder (`~/.purowser/agents/<agent>/assets/`).
    pub path: String,
    pub bytes: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowListParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowListResult {
    pub workflows: Vec<crate::workflow::WorkflowInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowLearnParams {
    pub name: String,
    /// The caller's page the task ran on.
    pub page: PageId,
    /// The values that went into this run (`user` → `alice`): they become `{user}` in the draft.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub inputs: std::collections::BTreeMap<String, String>,
    /// Values read on the page and used (the post looked for, a result picked): the data source is the response
    /// and the list that hold them. Busy pages list many things; this settles which.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub examples: Vec<String>,
    /// Repair: the workflow whose last run diverged on this page. The draft keeps its steps before the one that
    /// diverged and puts what you did by hand since in its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowLearnResult {
    pub draft: crate::workflow::WorkflowSpec,
    /// What was found and what the caller should check or add.
    pub notes: Vec<String>,
    /// The draft as one line per step, to review before saving.
    #[serde(default)]
    pub steps: Vec<String>,
    /// Against the saved workflow of that name, if any: `- removed` / `+ added` steps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowNameParams {
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowRunParams {
    pub name: String,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub params: std::collections::BTreeMap<String, serde_json::Value>,
    /// The `state` a paused run returned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume: Option<crate::workflow::RunState>,
    /// The answer to the `input` step it paused on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<serde_json::Value>,
    /// Run steps marked `side_effect` without stopping before them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub allow_side_effects: bool,
    /// After an `unknown_outcome`: the caller checked and that step's effect is there (the order is in the list),
    /// so the run goes on after it. Without it the run stops there again; a step is never run a second time.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub it_happened: bool,
    /// Default 120 000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowSpawnResult {
    /// The spawned run: for `workflow.status`, `workflow.cancel`, `workflow.resume`.
    pub run: String,
    /// Items it will run: the caller's own first, then the rest.
    pub items: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowStatusParams {
    pub run: String,
    /// Only items that changed after this (from an earlier answer).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<u64>,
    /// Wait up to this long for the run to stop running (most 60 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowRunRef {
    pub run: String,
}

// ── session.export / session.import ────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionExportParams {
    /// 32 bytes, base64: the AES-256-GCM key. A new random key when absent (returned in the result).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// While waiting for the user's answer in their browser (default 120 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionDataCounts {
    pub cookies: u32,
    /// Origins with localStorage or IndexedDB data.
    pub origins: u32,
    /// localStorage items and IndexedDB records.
    pub records: u32,
    /// Records that can't travel (Blob, File, CryptoKey values…), left out.
    pub partial: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionExportResult {
    /// Base64 of the encrypted blob.
    pub blob: String,
    /// The key (base64), needed to import it.
    pub key: String,
    #[serde(flatten)]
    pub counts: SessionDataCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionImportParams {
    pub blob: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
}

// ── script ──────────────────────────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ScriptRunParams {
    /// The program; top-level `await` works.
    pub source: String,
    /// Available to the program as `args`.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub args: serde_json::Value,
    /// Total running time (default 60 000, max 600 000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    /// Script heap (default 64, max 512).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<u32>,
    /// `act.*` calls allowed (default 200).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_actions: Option<u32>,
    /// `page.open` / `page.navigate` / back / forward / reload calls allowed (default 50).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_navigations: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ScriptRunResult {
    /// The run's id: its actions in the journal carry it (`data.script`).
    pub script: String,
    /// What the program passed to `result()` (null if it didn't).
    pub result: serde_json::Value,
    /// The script's `log()` lines and what the browser has to say of its calls (a page that shows nothing and why, a
    /// field that a method doesn't have), oldest first.
    pub logs: Vec<String>,
    pub actions: u32,
    pub navigations: u32,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScriptRef {
    pub script: String,
}
