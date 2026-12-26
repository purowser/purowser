"""Generated from the Purowser control protocol's schema by `cargo xtask schema`: do not edit by hand.

Types of the control protocol's params and results (`TypedDict`: every key is optional to the type checker; the docs say which ones a call needs).
"""

# ruff: noqa
from __future__ import annotations

from typing import Any, Dict, List, Literal, Optional, TypedDict, Union

PROTOCOL_VERSION = "0.1"


class AccessRequestParams(TypedDict, total=False):
    minutes: Optional[int]
    timeout_ms: Optional[int]


class ActCheckParams(TypedDict, total=False):
    checked: bool
    expect_state: Optional[StateToken]
    page: str
    request_id: Optional[str]
    target: Target


class ActCopyImageParams(TypedDict, total=False):
    expect_state: Optional[StateToken]
    page: str
    request_id: Optional[str]
    target: Optional[Target]
    url: Optional[str]


class ActCopyImageResult(TypedDict, total=False):
    bytes: int
    mime: str
    path: str
    src: str


class ActDragParams(TypedDict, total=False):
    expect_state: Optional[StateToken]
    page: str
    request_id: Optional[str]
    target: Target
    to: Target


class ActFillCredentialParams(TypedDict, total=False):
    expect_state: Optional[StateToken]
    field: CredentialField
    page: str
    request_id: Optional[str]
    site: Optional[str]
    target: Target
    timeout_ms: Optional[int]
    username: Optional[str]


class ActFillFormParams(TypedDict, total=False):
    expect_state: Optional[StateToken]
    fields: List[FormField]
    page: str
    request_id: Optional[str]


class ActFillParams(TypedDict, total=False):
    expect_state: Optional[StateToken]
    page: str
    request_id: Optional[str]
    target: Target
    value: str


class ActFillSecretParams(TypedDict, total=False):
    expect_state: Optional[StateToken]
    page: str
    request_id: Optional[str]
    target: Target
    timeout_ms: Optional[int]


class ActPasteParams(TypedDict, total=False):
    clipboard: Optional[ClipboardKind]
    expect_state: Optional[StateToken]
    page: str
    request_id: Optional[str]
    target: Optional[Target]


class ActPressParams(TypedDict, total=False):
    confirm: Optional[str]
    expect_state: Optional[StateToken]
    key: str
    page: str
    request_id: Optional[str]
    target: Optional[Target]


class ActScrollParams(TypedDict, total=False):
    dx: float
    dy: float
    expect_state: Optional[StateToken]
    page: str
    request_id: Optional[str]
    target: Optional[Target]


class ActSelectParams(TypedDict, total=False):
    expect_state: Optional[StateToken]
    label: Optional[str]
    page: str
    request_id: Optional[str]
    target: Target
    value: Optional[str]


class ActTargetParams(TypedDict, total=False):
    confirm: Optional[str]
    expect_state: Optional[StateToken]
    page: str
    request_id: Optional[str]
    target: Target


class ActTypeParams(TypedDict, total=False):
    clear: bool
    expect_state: Optional[StateToken]
    page: str
    request_id: Optional[str]
    target: Optional[Target]
    text: str


class ActUploadParams(TypedDict, total=False):
    expect_state: Optional[StateToken]
    files: List[str]
    page: str
    request_id: Optional[str]
    target: Target


class ActionResult(TypedDict, total=False):
    action: ActionId
    already: bool
    applied_notes: List[AppliedNote]
    effects: Effects
    resolved: Optional[NodeRef]
    settled_ms: int
    state: StateToken
    trusted: bool


class AgentInfo(TypedDict, total=False):
    id: str


class AppliedNote(TypedDict, total=False):
    """A note the engine applied during an action."""

    id: str
    waited_ms: int


class AskHelpParams(TypedDict, total=False):
    page: str
    reason: str
    timeout_ms: Optional[int]


class BatchItem(TypedDict, total=False):
    index: int
    page: Optional[str]
    reason: Optional[str]
    result: Any
    state: BatchState


class BatchStatus(TypedDict, total=False):
    """`workflow.status`: a spawned run's state, and its items that changed since `cursor`."""

    cursor: int
    done: int
    items: List[BatchItem]
    run: str
    state: BatchState
    total: int


class BlobRef(TypedDict, total=False):
    """A large value kept on the server and read in bounded chunks (`blob.read`)."""

    blob: str
    bytes: int
    media_type: str
    preview: Optional[str]


class Body(TypedDict, total=False):
    """A request or response body as captured."""

    base64: Optional[str]
    size: int
    text: Optional[str]
    truncated: bool


class Capabilities(TypedDict, total=False):
    engine: str
    engine_version: str
    headless: bool
    methods: List[str]
    platform: str
    trusted_input: bool


class Challenge(TypedDict, total=False):
    """A check standing between an agent and its page: recognised by Purowser, never solved by it."""

    evidence: str
    handler: Optional[str]
    kind: str
    owner: str
    page: str
    provider: Optional[str]


class ChallengeDoneParams(TypedDict, total=False):
    note: Optional[str]
    page: str
    solved: bool


class ChallengeHandleParams(TypedDict, total=False):
    enabled: bool


class ChallengeListResult(TypedDict, total=False):
    challenges: List[Challenge]


class ClientInfo(TypedDict, total=False):
    name: str
    version: str


class CredentialAddParams(TypedDict, total=False):
    password: str
    shared: bool
    site: str
    username: str


class CredentialInfo(TypedDict, total=False):
    granted: bool
    site: str
    username: str
    vault: CredentialVault


class CredentialListResult(TypedDict, total=False):
    credentials: List[CredentialInfo]


class CredentialRemoveParams(TypedDict, total=False):
    shared: bool
    site: str
    username: str


class Cursor(TypedDict, total=False):
    param: str
    path: str


class DialogParams(TypedDict, total=False):
    accept: bool
    page: str
    text: Optional[str]


class DoneItem(TypedDict, total=False):
    """One of the agent's own items, done by hand before it spawned the run: its parameters and the result it got."""

    params: Dict[str, Any]
    result: Any


class Download(TypedDict, total=False):
    """A file an action or a load started to download, as far as it had come when that answered (it waits for the file for
3 s)."""

    bytes: int
    done: bool
    error: Optional[str]
    path: str


class Effects(TypedDict, total=False):
    """What the action observably caused."""

    blocked_ui: List[str]
    dialogs: List[str]
    downloaded: List[Download]
    downloads: List[str]
    errors: List[str]
    file_chooser: bool
    files: List[str]
    images: List[str]
    nav: Optional[str]
    pages: List[str]
    requests: List[str]
    requests_more: int
    said: List[str]
    scrolled: Optional[str]


class ErrorData(TypedDict, total=False):
    kind: ErrorKind


class Event(TypedDict, total=False):
    """One entry of the event stream."""

    action: Optional[ActionId]
    data: Any
    kind: str
    page: Optional[str]
    seq: int
    ts: int


class EventsPollParams(TypedDict, total=False):
    max: Optional[int]
    page: Optional[str]
    since: int
    timeout_ms: Optional[int]


class EventsPollResult(TypedDict, total=False):
    events: List[Event]
    lagged: bool
    next: int


class EventsSubscribeParams(TypedDict, total=False):
    kinds: Optional[List[str]]
    page: Optional[str]
    since: Optional[int]


class EventsSubscribeResult(TypedDict, total=False):
    subscription: int


class Exchange(TypedDict, total=False):
    """One request and its response in full."""

    action: Optional[ActionId]
    decrypted: bool
    duration_ms: Optional[int]
    error: Optional[str]
    id: int
    method: str
    page: Optional[str]
    replay_of: Optional[int]
    request_body: Optional[Body]
    request_headers: List[Header]
    resource: Optional[str]
    response_body: Optional[Body]
    response_headers: List[Header]
    rule: Optional[str]
    size: Optional[int]
    state: ExchangeState
    status: Optional[int]
    ts: int
    url: str
    ws: Optional[WsStats]


class ExchangeSummary(TypedDict, total=False):
    """One request and its response, as listed."""

    action: Optional[ActionId]
    decrypted: bool
    duration_ms: Optional[int]
    id: int
    method: str
    page: Optional[str]
    resource: Optional[str]
    rule: Optional[str]
    size: Optional[int]
    state: ExchangeState
    status: Optional[int]
    ts: int
    url: str


class ExtractedField(TypedDict, total=False):
    checked: Optional[bool]
    disabled: bool
    label: str
    name: str
    options: List[str]
    ref: NodeRef
    required: bool
    type: str
    value: Optional[str]


class ExtractedForm(TypedDict, total=False):
    action: str
    fields: List[ExtractedField]
    method: str
    name: str
    ref: NodeRef
    submit: List[NodeRef]


class ExtractedImage(TypedDict, total=False):
    alt: str
    height: int
    link: Optional[str]
    ref: NodeRef
    src: str
    width: int


class ExtractedList(TypedDict, total=False):
    items: List[str]
    more_items: int
    ordered: bool
    ref: NodeRef


class ExtractedTable(TypedDict, total=False):
    caption: str
    headers: List[str]
    more_rows: int
    ref: NodeRef
    rows: List[List[str]]


class FieldBeyond(TypedDict, total=False):
    name: str
    node: NodeRef
    role: str


class FileSaveParams(TypedDict, total=False):
    name: str
    text: str


class FileSaveResult(TypedDict, total=False):
    bytes: int
    path: str


class ForkRequestParams(TypedDict, total=False):
    timeout_ms: Optional[int]


class FormBeyond(TypedDict, total=False):
    """A form a view left out (past its byte budget): its name and the elements to fill and send it."""

    fields: List[FieldBeyond]
    name: str


class FormField(TypedDict, total=False):
    """One field of `act.fill_form`, with exactly one of `text`, `label` / `value` (a `<select>`) or `checked`."""

    checked: Optional[bool]
    label: Optional[str]
    target: Target
    text: Optional[str]
    value: Optional[str]


class Header(TypedDict, total=False):
    name: str
    value: str


class HeldSend(TypedDict, total=False):
    """A form's send, held until confirmed."""

    button: NodeRef
    fields: str
    name: str
    role: str


class HelloParams(TypedDict, total=False):
    client: Optional[ClientInfo]
    features: List[str]
    pace: Optional[str]
    protocol: str
    token: Optional[str]


class HelloResult(TypedDict, total=False):
    agent: AgentInfo
    capabilities: Capabilities
    protocol: str


class HostHealthResult(TypedDict, total=False):
    longest_stall_ms: int
    memory: int
    stalls_over_100: int
    stalls_over_250: int
    stalls_over_50: int
    uptime_ms: int


class JournalExportParams(TypedDict, total=False):
    format: ExportFormat
    inputs: Dict[str, str]
    name: str
    page: str


class JournalExportResult(TypedDict, total=False):
    code: str
    notes: List[str]


class JournalNoteParams(TypedDict, total=False):
    label: str
    text: str


class JournalQueryParams(TypedDict, total=False):
    kind: Optional[str]
    limit: Optional[int]
    page: Optional[str]
    since: int
    since_ts: Optional[int]


class JournalQueryResult(TypedDict, total=False):
    complete: bool
    entries: List[Event]
    next: int


class Lagged(TypedDict, total=False):
    since_ts: int
    subscription: int


class Mock(TypedDict, total=False):
    """A response made up by the proxy."""

    body: Optional[str]
    body_base64: Optional[str]
    headers: List[Header]
    status: int


class Modification(TypedDict, total=False):
    """Changes to a request before it is sent on."""

    body: Optional[str]
    method: Optional[str]
    remove_headers: List[str]
    set_headers: List[Header]
    url: Optional[str]


class NavResult(TypedDict, total=False):
    readiness: Optional[Readiness]
    state: StateToken
    status: Optional[int]
    url: str


class NetCaptureParams(TypedDict, total=False):
    page: str


class NetCaptureResult(TypedDict, total=False):
    exchanges: int
    tunnelled: bool
    watching: bool


class NetConfigParams(TypedDict, total=False):
    bodies: Optional[bool]
    contents: Optional[bool]
    decrypt: Optional[bool]
    timeout_ms: Optional[int]


class NetConfigResult(TypedDict, total=False):
    bodies: bool
    body_limit: int
    contents: bool
    decrypt: bool
    hold_timeout_ms: int
    undecryptable: List[str]


class NetFetchParams(TypedDict, total=False):
    body: Optional[str]
    confirm: Optional[str]
    headers: List[Header]
    method: str
    page: str
    request_id: Optional[str]
    timeout_ms: Optional[int]
    url: str


class NetFetchResult(TypedDict, total=False):
    body: str
    status: int
    truncated: bool
    url: str


class NetGetParams(TypedDict, total=False):
    bodies: Optional[bool]
    id: int


class NetIdParams(TypedDict, total=False):
    id: int


class NetListParams(TypedDict, total=False):
    limit: Optional[int]
    page: Optional[str]
    since: int
    state: Optional[ExchangeState]
    url: Optional[str]


class NetListResult(TypedDict, total=False):
    exchanges: List[ExchangeSummary]
    next: int
    watching: List[str]


class NetReplayParams(TypedDict, total=False):
    confirm: Optional[str]
    id: int
    modify: Optional[Modification]
    request_id: Optional[str]
    timeout_ms: Optional[int]


class NetResolveParams(TypedDict, total=False):
    confirm: Optional[str]
    decision: Decision
    id: int


class NetRulesResult(TypedDict, total=False):
    rules: List[RuleInfo]


class NetSaveParams(TypedDict, total=False):
    name: Optional[str]
    page: str
    request_id: Optional[str]
    timeout_ms: Optional[int]
    url: str


class NetSaveResult(TypedDict, total=False):
    bytes: int
    mime: str
    path: str


class NetSendParams(TypedDict, total=False):
    body: Optional[str]
    confirm: Optional[str]
    headers: List[Header]
    method: Optional[str]
    request_id: Optional[str]
    timeout_ms: Optional[int]
    url: str


class NetWatchParams(TypedDict, total=False):
    on: Optional[bool]
    page: str


class NetWatchResult(TypedDict, total=False):
    note: Optional[str]
    watching: bool


class Node(TypedDict, total=False):
    box: List[float]
    description: Optional[str]
    form: Optional[str]
    frame: Optional[str]
    heading: Optional[int]
    key: Optional[str]
    kids: List[Node]
    name: str
    notes: List[str]
    ops: List[str]
    option_count: Optional[int]
    options: List[str]
    ref: NodeRef
    region: Optional[str]
    role: str
    state: NodeState
    url: Optional[str]
    value: Optional[str]
    within: Optional[int]


class NodeState(TypedDict, total=False):
    aria: List[str]
    checked: Optional[bool]
    enabled: bool
    focused: bool
    in_viewport: bool
    obscured: Optional[bool]
    visible: bool


class Note(TypedDict, total=False):
    """A note as written by the agent."""

    action: Optional[NoteAction]
    created: int
    id: str
    kind: NoteKind
    reason: NoteReason
    rule: NoteRule
    scope: NoteScope
    target: Optional[NoteTarget]


class NoteIdParams(TypedDict, total=False):
    id: str


class NoteRule(TypedDict, total=False):
    max_repeat: Optional[int]
    min_interval_ms: Optional[int]
    scroll_first: Optional[bool]
    wait_for: Optional[str]


class NoteSpec(TypedDict, total=False):
    """A note as written by the agent."""

    action: Optional[NoteAction]
    kind: NoteKind
    reason: NoteReason
    rule: NoteRule
    scope: NoteScope
    target: Optional[NoteTarget]


class NoteSpecParams(TypedDict, total=False):
    note: NoteSpec
    page: Optional[str]


class NoteTarget(TypedDict, total=False):
    """The element a note is about. Refs reset on navigation, so it is stored as a description: give a `ref` from
`tree.view` (with `page` in `notes.add`) and the browser turns it into a stable selector plus role and name;
or give those directly."""

    name: Optional[str]
    ref: Optional[NodeRef]
    role: Optional[str]
    selector: Optional[str]


class NoteUpdateParams(TypedDict, total=False):
    id: str
    note: NoteSpec
    page: Optional[str]


class NotesListParams(TypedDict, total=False):
    page: Optional[str]


class NotesListResult(TypedDict, total=False):
    notes: List[Note]


class Notification(TypedDict, total=False):
    """Server → client push (no `id`), on a connection with an `events.subscribe` subscription."""

    jsonrpc: JsonRpc


class PageAwakeResult(TypedDict, total=False):
    state_lost: bool
    woke: bool


class PageInfo(TypedDict, total=False):
    asleep: bool
    loading: bool
    owner: Owner
    page: str
    readiness: Optional[Readiness]
    refused: Optional[int]
    retry_after_s: Optional[int]
    reused: bool
    status: Optional[int]
    title: str
    url: str


class PageListParams(TypedDict, total=False):
    session: Optional[str]


class PageListResult(TypedDict, total=False):
    pages: List[PageInfo]


class PageNavigateParams(TypedDict, total=False):
    expect_state: Optional[StateToken]
    page: str
    request_id: Optional[str]
    url: str


class PageObserveParams(TypedDict, total=False):
    on: bool
    page: str


class PageOpenParams(TypedDict, total=False):
    light: bool
    reuse: bool
    session: Optional[str]
    sleep_after: Optional[int]
    url: Optional[str]


class PageRef(TypedDict, total=False):
    page: str


class PageSleepAfterParams(TypedDict, total=False):
    page: str
    secs: Optional[int]


class PushedEvent(TypedDict, total=False):
    """One entry of the event stream."""

    action: Optional[ActionId]
    data: Any
    kind: str
    page: Optional[str]
    seq: int
    subscription: int
    ts: int


class ReadFound(TypedDict, total=False):
    """What `tree.read {find}` found."""

    missing: List[str]
    partial: bool
    parts: int
    whole_text: bool


class Readiness(TypedDict, total=False):
    """Whether a page that just loaded is ready: its content shown, not a skeleton. Ready = the document loaded and
its own scripts ran, no data request of the page in flight, no DOM change for a moment, no busy marker shown
(`aria-busy`, a progress bar, a skeleton; a turning spinner while the page has little text), and the site's
ready hooks (notes of kind `ready`) matched."""

    downloaded: Optional[Download]
    in_flight: Optional[int]
    ms: int
    ready: bool
    waiting_for: Optional[str]


class Request(TypedDict, total=False):
    """A call. `params` stays raw here and is parsed with the method's `Params` type once `method` is known."""

    id: Id
    jsonrpc: JsonRpc
    method: str
    params: Any


class ResourcesBlockParams(TypedDict, total=False):
    kinds: Optional[List[str]]


class ResourcesBlockResult(TypedDict, total=False):
    kinds: List[str]


class Response(TypedDict, total=False):
    id: Optional[Id]
    jsonrpc: JsonRpc


class RpcError(TypedDict, total=False):
    code: int
    data: ErrorData
    message: str


class Rule(TypedDict, total=False):
    """Which requests a rule applies to, and what it does with them."""

    action: RuleAction
    method: Optional[str]
    url: Optional[str]


class RuleInfo(TypedDict, total=False):
    """Which requests a rule applies to, and what it does with them."""

    action: RuleAction
    id: int
    method: Optional[str]
    url: Optional[str]


class RunState(TypedDict, total=False):
    """The state a paused run resumes from (returned by `workflow.run`, passed back unchanged)."""

    origin: Optional[str]
    page: Optional[str]
    run: str
    side_effects: List[int]
    step: int
    vars: Dict[str, Any]
    version: int


class ScreenshotParams(TypedDict, total=False):
    format: ImageFormat
    full: bool
    max_width: Optional[int]
    name: Optional[str]
    page: str
    save: bool


class ScreenshotResult(TypedDict, total=False):
    bytes: Optional[int]
    cut: Optional[Cut]
    data: str
    height: int
    media_type: str
    path: Optional[str]
    state: Optional[StateToken]
    viewport: Optional[List[float]]
    width: int


class ScriptRef(TypedDict, total=False):
    script: str


class ScriptRunParams(TypedDict, total=False):
    args: Any
    max_actions: Optional[int]
    max_navigations: Optional[int]
    memory_mb: Optional[int]
    source: str
    timeout_ms: Optional[int]


class ScriptRunResult(TypedDict, total=False):
    actions: int
    duration_ms: int
    logs: List[str]
    navigations: int
    result: Any
    script: str


class SessionCreateParams(TypedDict, total=False):
    limits: SessionLimits
    name: Optional[str]


class SessionDataCounts(TypedDict, total=False):
    cookies: int
    origins: int
    partial: int
    records: int


class SessionExportParams(TypedDict, total=False):
    key: Optional[str]
    timeout_ms: Optional[int]


class SessionExportResult(TypedDict, total=False):
    blob: str
    cookies: int
    key: str
    origins: int
    partial: int
    records: int


class SessionImportParams(TypedDict, total=False):
    blob: str
    key: str
    timeout_ms: Optional[int]


class SessionInfo(TypedDict, total=False):
    created: int
    failed: Optional[str]
    limits: SessionLimits
    name: str
    running: bool
    session: str


class SessionLimits(TypedDict, total=False):
    """What a session may use. Over a limit, `page.open` fails with `limit_exceeded`; past `max_minutes` the host
stops (its profile stays, and the session can be opened again)."""

    max_minutes: Optional[int]
    max_pages: Optional[int]


class SessionListResult(TypedDict, total=False):
    sessions: List[SessionInfo]


class SessionRef(TypedDict, total=False):
    session: str


class SpawnParams(TypedDict, total=False):
    """`workflow.spawn`: a workflow (a draft, or a saved one by name) for the remaining items of a task."""

    done: List[DoneItem]
    interval_ms: Optional[int]
    items: List[Dict[str, Any]]
    name: Optional[str]
    spec: Optional[WorkflowSpec]
    tabs: Optional[int]


class SubscriptionRef(TypedDict, total=False):
    subscription: int


class TreeDelta(TypedDict, total=False):
    moved: List[NodeRef]
    order: Optional[List[NodeRef]]
    outside_base: List[NodeRef]
    removed: List[NodeRef]
    upserted: List[Node]


class TreeDescribeParams(TypedDict, total=False):
    page: str
    target: Target


class TreeDescribeResult(TypedDict, total=False):
    """Empty role and name: the target names nothing on the page now."""

    name: str
    role: str


class TreeExtractParams(TypedDict, total=False):
    kinds: List[ExtractKind]
    max_items: Optional[int]
    page: str
    target: Optional[Target]


class TreeExtractResult(TypedDict, total=False):
    forms: List[ExtractedForm]
    images: List[ExtractedImage]
    jsonld: List[Any]
    lists: List[ExtractedList]
    meta: Dict[str, str]
    state: StateToken
    tables: List[ExtractedTable]


class TreeReadParams(TypedDict, total=False):
    find: Optional[str]
    format: ReadFormat
    max_bytes: Optional[int]
    now: bool
    page: str
    peek: bool


class TreeReadResult(TypedDict, total=False):
    blob: Optional[BlobRef]
    challenge: Optional[Challenge]
    dialog: Optional[str]
    document: Optional[str]
    found: Optional[ReadFound]
    no_text: bool
    outline: List[str]
    shows: Optional[int]
    state: StateToken
    status: Optional[int]
    still_changing: bool
    still_loading: Optional[str]
    text: str
    whole_text: bool


class TreeSendsResult(TypedDict, total=False):
    held: Optional[HeldSend]


class TreeViewParams(TypedDict, total=False):
    budget_bytes: Optional[int]
    find: Optional[str]
    keys: bool
    now: bool
    page: str
    peek: bool
    since: Optional[StateToken]


class TreeViewResult(TypedDict, total=False):
    challenge: Optional[Challenge]
    delta: Optional[TreeDelta]
    document: Optional[str]
    forms_beyond: List[FormBeyond]
    gaps: List[ViewGap]
    headings: List[str]
    nodes: List[Node]
    notes: List[Note]
    outline: List[str]
    state: StateToken
    status: Optional[int]
    still_changing: bool
    still_loading: Optional[str]
    truncated: bool
    viewport: List[float]


class Until(TypedDict, total=False):
    contains: str
    field: str


class ViewGap(TypedDict, total=False):
    """Elements a view left out (past its byte budget) right before one it kept."""

    before: NodeRef
    left_out: int


class WaitResult(TypedDict, total=False):
    ready_hook: Optional[NoteSpec]
    state: StateToken
    waited_ms: int


class WaitSelectorParams(TypedDict, total=False):
    gone: bool
    page: str
    selector: str
    timeout_ms: Optional[int]


class WaitTextParams(TypedDict, total=False):
    gone: bool
    page: str
    text: str
    timeout_ms: Optional[int]


class Workflow(TypedDict, total=False):
    """A saved workflow."""

    created: int
    description: str
    divergences: int
    expect: Optional[str]
    learn_ms: Optional[int]
    name: str
    params: List[str]
    runs: int
    saved_ms: int
    scope: NoteScope
    steps: List[Step]
    streak: int
    version: int


class WorkflowInfo(TypedDict, total=False):
    """A saved workflow as `workflow.list` shows it."""

    created: int
    description: str
    divergences: int
    learn_ms: Optional[int]
    name: str
    params: List[str]
    runs: int
    saved_ms: int
    scope: NoteScope
    set_aside: bool
    side_effects: bool
    version: int
    version_in_use: Optional[int]
    warnings: List[str]


class WorkflowLearnParams(TypedDict, total=False):
    base: Optional[str]
    examples: List[str]
    inputs: Dict[str, str]
    name: str
    page: str


class WorkflowLearnResult(TypedDict, total=False):
    changes: List[str]
    draft: WorkflowSpec
    notes: List[str]
    steps: List[str]


class WorkflowListParams(TypedDict, total=False):
    url: Optional[str]


class WorkflowListResult(TypedDict, total=False):
    workflows: List[WorkflowInfo]


class WorkflowMarkParams(TypedDict, total=False):
    done: bool
    run: str
    step: int


class WorkflowNameParams(TypedDict, total=False):
    name: str


class WorkflowRunParams(TypedDict, total=False):
    allow_side_effects: bool
    answer: Any
    it_happened: bool
    name: str
    params: Dict[str, Any]
    resume: Optional[RunState]
    timeout_ms: Optional[int]


class WorkflowRunRef(TypedDict, total=False):
    run: str


class WorkflowSpawnResult(TypedDict, total=False):
    items: int
    run: str


class WorkflowSpec(TypedDict, total=False):
    """What an agent saves."""

    description: str
    expect: Optional[str]
    name: str
    params: List[str]
    scope: NoteScope
    steps: List[Step]


class WorkflowStatusParams(TypedDict, total=False):
    cursor: Optional[int]
    run: str
    wait_ms: Optional[int]


class WsStats(TypedDict, total=False):
    """A WebSocket's traffic after the handshake."""

    open: bool
    received_bytes: int
    received_frames: int
    sent_bytes: int
    sent_frames: int


# Aliases (after the classes they name).
ActKind = Literal["click", "dblclick", "hover", "focus", "type", "press", "check", "uncheck", "select"]
ActionId = str
BatchState = Union[Literal["queued", "running", "done", "failed", "cancelled"], Literal["paused"], Literal["needs_input"], Literal["diverged"], Literal["skipped"], Literal["interrupted"]]
ClipboardKind = Literal["agent", "system"]
CredentialField = Literal["username", "password"]
CredentialVault = Union[Literal["own"], Literal["agents"], Literal["user"]]
Cut = Union[Literal["long"], Literal["inside"]]
Decision = Union["Modification", Dict[str, Any], "Mock"]
Empty = Dict[str, Any]
ErrorKind = Union[Literal["ref_not_found", "timeout", "engine_crashed", "limit_exceeded", "session_locked", "invalid_request"], Literal["unsupported"], Literal["forbidden"], Literal["paused_by_user"], Literal["stale_state"], Literal["ref_stale"], Literal["not_actionable"], Literal["nav_failed"], Literal["script_failed"], Literal["challenge_pending"], Literal["needs_confirmation"], Literal["unresponsive"]]
ExchangeState = Union[Literal["done", "failed"], Literal["pending"], Literal["held"]]
ExportFormat = Union[Literal["js"], Literal["pytest"], Literal["python"], Literal["typescript"]]
ExtractKind = Union[Literal["tables", "lists", "forms", "jsonld", "meta"], Literal["images"]]
Id = Union[int, str]
ImageFormat = Union[Literal["png"], Literal["jpeg"]]
JsonRpc = Literal["2.0"]
NodeRef = int
NoteAction = Literal["click", "type", "press", "fill", "select", "check", "upload", "navigate"]
NoteKind = Union[Literal["login", "selector", "form_format", "blocked", "workaround"], Literal["pacing"], Literal["ready"]]
NoteReason = Literal["bot_detection", "rate_limited", "slow_load", "flaky_element", "needs_scroll", "iframe"]
NoteScope = Dict[str, Any]
Owner = Union[Literal["human"], Dict[str, Any]]
ReadFormat = Literal["text", "markdown"]
RuleAction = Union[Dict[str, Any], "Mock", "Modification"]
RunOutcome = Dict[str, Any]
StateToken = str
Step = Dict[str, Any]
Target = Dict[str, Any]

#: Each method's params type, result type and summary.
METHODS: Dict[str, Dict[str, str]] = {
    "act.check": {"params": "ActCheckParams", "result": "ActionResult", "doc": "Sets a checkbox / radio / switch to `checked` with a trusted click (no-op if it already is)."},
    "act.click": {"params": "ActTargetParams", "result": "ActionResult", "doc": ""},
    "act.copy_image": {"params": "ActCopyImageParams", "result": "ActCopyImageResult", "doc": "Copies an image to the caller's own clipboard (never the user's): the image an element shows, or one at a URL. The file is kept in the caller's folder; `act.paste` puts it into a page."},
    "act.dblclick": {"params": "ActTargetParams", "result": "ActionResult", "doc": ""},
    "act.drag": {"params": "ActDragParams", "result": "ActionResult", "doc": "Drags `target` onto `to`: a press on the target, the pointer's way to `to` with the button held, a release (a slider, a sortable list, a canvas). For a draggable element, a link, a picture or selected text, the drag the page starts is run by the browser, not the system (whose drag follows the user's real pointer): the page gets a person's drag events. From script (`trusted:false`) only while the user's own button is down, or where the page started no drag."},
    "act.fill": {"params": "ActFillParams", "result": "ActionResult", "doc": ""},
    "act.fill_credential": {"params": "ActFillCredentialParams", "result": "ActionResult", "doc": "Types a saved sign-in's username or password into a field, on a page of that site or in a frame of it (a sign-in frame another site's page holds). The caller never sees the password; the first use per site asks the user (GUI) or needs `pw credential grant` (headless)."},
    "act.fill_form": {"params": "ActFillFormParams", "result": "ActionResult", "doc": "Fills several fields of a form as one action: text typed with trusted key events (replacing what a field holds), `<select>` options by label or value, checkboxes / radios / switches set. The page settles once, at the end, and one effect report covers it. A field that appears only after an earlier one is filled (a city list after the country) is waited for once. Fails at the first field that can't be filled, saying which (`data.field`) and how many were (`data.filled`)."},
    "act.fill_secret": {"params": "ActFillSecretParams", "result": "ActionResult", "doc": "Asks the user to type the value for `target` (a password, a one-time code…) in the browser; the browser fills it in. The value never reaches the caller, the journal or the logs. `forbidden` if the user declines, `timeout` if they don't answer."},
    "act.focus": {"params": "ActTargetParams", "result": "ActionResult", "doc": ""},
    "act.hover": {"params": "ActTargetParams", "result": "ActionResult", "doc": "Moves the pointer over the target: the page gets its moves, and its `:hover` rules apply. Where the page can't take pointer moves (the user watches the tab while another app is in front), the events come from script (`trusted:false`)."},
    "act.paste": {"params": "ActPasteParams", "result": "ActionResult", "doc": "Pastes what the caller last copied (`act.copy_image`) into an element, or the focused one: a file input takes it, anything else gets a paste event (then a drop)."},
    "act.press": {"params": "ActPressParams", "result": "ActionResult", "doc": "Presses one key or chord (`Enter`, `Shift+Tab`, `Meta+a`)."},
    "act.scroll": {"params": "ActScrollParams", "result": "ActionResult", "doc": "Scrolls the target into view by the wheel (the page, then the box it is in, a frame of another site's document); or, with `dx` / `dy` (CSS pixels), turns the wheel by that distance over the page, or over the target when one is given (a list inside the page scrolls), as far as the page goes and 6,000 px at most (the answer says how far it went). `trusted:false` where the wheel couldn't take it all the way and the rest was scrolled from script."},
    "act.select": {"params": "ActSelectParams", "result": "ActionResult", "doc": "Picks an option of a `<select>` by value or visible label. A pop-up list is pressed with the pointer and its menu answered by the browser without being shown, after a hand's moment over it: the list's own `input` and `change`, no key, nothing on the user's screen. A list shown open (`size` above one, `multiple`): a click on the option's row, after the list turned under the wheel to show it (the option becomes its only choice)."},
    "act.type": {"params": "ActTypeParams", "result": "ActionResult", "doc": "Types text with trusted key events into the target (or the focused element)."},
    "act.upload": {"params": "ActUploadParams", "result": "ActionResult", "doc": "Clicks a file input (or a control that opens a file chooser) and answers the chooser with `files` (absolute paths; empty = cancel)."},
    "challenge.done": {"params": "ChallengeDoneParams", "result": "Empty", "doc": "The check on `page` is over (solved or given up): the handler's access ends, the page's agent goes on."},
    "challenge.handle": {"params": "ChallengeHandleParams", "result": "Empty", "doc": "Become (or stop being) the profile's challenge handler: CAPTCHA and 2FA checks found on agents' pages are handed to it (`challenge.detected` event and access to the page) until it calls `challenge.done`."},
    "challenge.list": {"params": "Empty", "result": "ChallengeListResult", "doc": "Open checks on pages the caller owns or handles."},
    "credential.add": {"params": "CredentialAddParams", "result": "Empty", "doc": "Saves a sign-in for a site: into the caller's own vault (only it sees it, and using it needs no grant), or, with `shared`, into the agents' shared one (using it needs the user's leave per agent and site). The password is sealed with the profile's key, kept in the macOS Keychain. Whether the user is asked is their setting (`own-sign-ins`, `shared-sign-ins`)."},
    "credential.list": {"params": "Empty", "result": "CredentialListResult", "doc": "Saved sign-ins the caller sees (sites and usernames, never passwords): its own, the agents' shared ones, and the user's shared passwords where it may use them; each with its vault and whether the caller may use it."},
    "credential.remove": {"params": "CredentialRemoveParams", "result": "Empty", "doc": "Removes a sign-in from the caller's own vault, or, with `shared`, from the agents' shared one. Whether the user is asked is their setting."},
    "events.poll": {"params": "EventsPollParams", "result": "EventsPollResult", "doc": "Events from the caller's pages after `since`; waits up to `timeout_ms` for the first one (long poll)."},
    "events.subscribe": {"params": "EventsSubscribeParams", "result": "EventsSubscribeResult", "doc": "Pushes the caller's events on this connection as they happen (`event` notifications) until `events.unsubscribe` or the connection closes. A subscriber that falls behind never slows the browser: it gets `events.lagged` and catches up from the journal."},
    "events.unsubscribe": {"params": "SubscriptionRef", "result": "Empty", "doc": ""},
    "file.save": {"params": "FileSaveParams", "result": "FileSaveResult", "doc": "Writes text into a new file in the caller's own folder: what a script has collected needn't go through its answer (`browser.save` in a script)."},
    "hello": {"params": "HelloParams", "result": "HelloResult", "doc": "Version and capability negotiation; must be the first call on a connection."},
    "host.health": {"params": "Empty", "result": "HostHealthResult", "doc": "How the engine host is doing: main-thread stalls, memory, uptime."},
    "journal.export": {"params": "JournalExportParams", "result": "JournalExportResult", "doc": "What the caller did on one of its pages, as a test that does it again: a script for `script.run` or a pytest test. Elements are found by role and name, typed text is a parameter."},
    "journal.note": {"params": "JournalNoteParams", "result": "Empty", "doc": "Adds the caller's own note to its journal (kind `agent.note`): what it was asked, what it answered. Its claim, kept apart from what the browser recorded."},
    "journal.query": {"params": "JournalQueryParams", "result": "JournalQueryResult", "doc": "The caller's journal: what happened in its pages, every action it took and every request of its own that may change something at a site, durable across restarts. An entry says whether the user was asked and what they said (`asked`: `yes`, `no` or `nothing`), and whether something went out that can't be taken back (`sends`)."},
    "net.capture": {"params": "NetCaptureParams", "result": "NetCaptureResult", "doc": "Reloads one of the caller's pages and records its traffic again: the session then knows the page's cookies and tokens again (after a restart). For a host the proxy only tunnels, the requests are read from inside the browser (needs `contents` on), and the page stays watched afterwards (`net.watch`)."},
    "net.config": {"params": "NetConfigParams", "result": "NetConfigResult", "doc": "Reads, or changes, what the proxy records. Turning `decrypt` on in the user's browser asks the user first (`forbidden` if they decline)."},
    "net.fetch": {"params": "NetFetchParams", "result": "NetFetchResult", "doc": "Sends a request from one of the caller's pages, through the engine itself (its TLS, its cookies for the site), with the template's placeholders filled in. Subject to the page's CORS rules."},
    "net.get": {"params": "NetGetParams", "result": "Exchange", "doc": "One request with headers and bodies."},
    "net.intercept": {"params": "Rule", "result": "RuleInfo", "doc": "Adds an interception rule; it applies to requests the caller may see (`net.list`)."},
    "net.list": {"params": "NetListParams", "result": "NetListResult", "doc": "Requests the session's proxy saw, newest last. Agents see those of their own pages; in a headless session, all of the session's."},
    "net.replay": {"params": "NetReplayParams", "result": "Exchange", "doc": "Sends a captured request again (optionally changed) and waits for the response (Repeater)."},
    "net.resolve": {"params": "NetResolveParams", "result": "Empty", "doc": "Lets a held request go on (optionally changed), drops it, or answers it with a mock response."},
    "net.rules": {"params": "Empty", "result": "NetRulesResult", "doc": "The caller's interception rules."},
    "net.save": {"params": "NetSaveParams", "result": "NetSaveResult", "doc": "Downloads a URL with one of the caller's pages' session (its cookies, no CORS) into the caller's own folder, for `act.upload` or to hand on: an image found on a page, a document."},
    "net.send": {"params": "NetSendParams", "result": "Exchange", "doc": "Sends a new request through the session and waits for the response (a workflow's data step)."},
    "net.unintercept": {"params": "NetIdParams", "result": "Empty", "doc": ""},
    "net.watch": {"params": "NetWatchParams", "result": "NetWatchResult", "doc": "Starts or stops reading, from inside the browser, the requests one of the caller's own pages makes from now on (after a press, while typing) on hosts the proxy only tunnels, without decryption: they appear in `net.list` and in an action's `requests`. Needs `contents` on. A watch ends when its page closes, after 5 minutes in which the caller hasn't looked at the page's requests, or when the caller's last connection closes; at most 3 pages are watched at a time."},
    "notes.add": {"params": "NoteSpecParams", "result": "Note", "doc": ""},
    "notes.delete": {"params": "NoteIdParams", "result": "Empty", "doc": ""},
    "notes.list": {"params": "NotesListParams", "result": "NotesListResult", "doc": "The caller's notes matching a page (or all of them without `page`). Agents only ever see their own notes."},
    "notes.update": {"params": "NoteUpdateParams", "result": "Note", "doc": ""},
    "page.access_request": {"params": "AccessRequestParams", "result": "PageInfo", "doc": "Asks the user to let the caller work in the tab they are looking at (their sign-ins, their page) for a while. Allowed: the page (still the user's; it can't be closed), usable until the time runs out or the user revokes it, and paused whenever the user looks at it. `forbidden` if they decline, `timeout` if no answer."},
    "page.ask_help": {"params": "AskHelpParams", "result": "Empty", "doc": "Asks the user to do something in one of the caller's own tabs that only they can (a security check, a sign-in, a choice), with a short `reason` they read. They see it on whatever tab they are on, take the tab over, do it and give it back: then this returns. `forbidden` if they decline (or no one can be asked here), `not_found` if the tab closes, `timeout` if they haven't finished within `timeout_ms`: the request stays two more minutes, and calling again with the same page keeps waiting on it."},
    "page.awake": {"params": "PageRef", "result": "PageAwakeResult", "doc": "Wakes one of the caller's sleeping pages now (no-op if it is awake) and waits until it loaded again."},
    "page.back": {"params": "PageRef", "result": "NavResult", "doc": "Back, forward and reload: `nav_failed` with the reason if the load fails before its page comes (the page keeps what it showed)."},
    "page.close": {"params": "PageRef", "result": "Empty", "doc": ""},
    "page.dialog": {"params": "DialogParams", "result": "Empty", "doc": "Answers the JS dialog (`alert` / `confirm` / `prompt`) the page is waiting on (see `dialog.open` events)."},
    "page.fork_request": {"params": "ForkRequestParams", "result": "PageInfo", "doc": "Asks the user for a copy of the tab they are looking at (same history and sign-ins). Waits for their answer: the new page (owned by the caller), `forbidden` if they decline, `timeout` if they don't answer."},
    "page.forward": {"params": "PageRef", "result": "NavResult", "doc": ""},
    "page.list": {"params": "PageListParams", "result": "PageListResult", "doc": ""},
    "page.navigate": {"params": "PageNavigateParams", "result": "NavResult", "doc": "Sends the page to a URL or search text. A load that fails before its page comes answers `nav_failed` with the reason; a network hiccup is tried once more first."},
    "page.observe": {"params": "PageObserveParams", "result": "Empty", "doc": "Observe mode for one of the caller's pages: hooks in the page's own world report its requests, listeners, history and storage as `page.observed` events, from the next load on (the page is reloaded). Off by default: the hooks can be noticed by the page."},
    "page.open": {"params": "PageOpenParams", "result": "PageInfo", "doc": "Opens a background tab for the caller (a URL or search text, or a blank one). An agent's tab sleeps once the agent hasn't called on it for `sleep_after` seconds (default 600; see `page.sleep_after`). A load that fails before its page comes answers `nav_failed` with the reason (and the tab goes); a network hiccup is tried once more first."},
    "page.reload": {"params": "PageRef", "result": "NavResult", "doc": ""},
    "page.screenshot": {"params": "ScreenshotParams", "result": "ScreenshotResult", "doc": "The visible viewport as an image (for checks a text view can't answer: layout, charts, captchas)."},
    "page.sleep_after": {"params": "PageSleepAfterParams", "result": "Empty", "doc": "How long one of the caller's own tabs may go without a call before it sleeps: its engine view and process are released, its history and URL kept. `secs: null` (or absent): never on a timer. Any call on a sleeping page wakes it first (the page loads again from its history: scroll, form input and media position are lost), and that call's result carries `woke: true, state_lost: true`. Never asleep: a tab the user is looking at, playing media, using the camera / microphone / screen, showing a dialog, or with an open challenge. Under memory pressure agents' tabs sleep first, the user's only after them. `page.slept` and `page.woke` events say when it happens. A page that can't load again when woken (its site is unreachable) answers the call with `nav_failed` and sleeps on as it was (`page.slept`, reason `load_failed`): the next call tries again. A call that takes it elsewhere (`page.navigate`, back, forward, reload) goes through."},
    "resources.block": {"params": "ResourcesBlockParams", "result": "ResourcesBlockResult", "doc": "Resource policy: what agents' tabs don't load (`image`, `font`, `media`, `tracker`), for speed and memory. Applies to every agent tab, open or not yet; never to the user's. No `kinds`: read it."},
    "script.cancel": {"params": "ScriptRef", "result": "Empty", "doc": "Stops a running script of the caller."},
    "script.run": {"params": "ScriptRunParams", "result": "ScriptRunResult", "doc": "Runs a JavaScript program as the caller, in a sandboxed worker (no files, network or processes): it drives the caller's pages through the same methods (`browser.open`, `page.find`, `page.click`, …; see the scripting guide) and returns what it passes to `result()`. Stops at the first uncaught error (`script_failed`)."},
    "session.attach": {"params": "SessionRef", "result": "SessionInfo", "doc": "Turns this connection into one with the session's host (started if needed): every later message goes to it, starting with `hello`."},
    "session.close": {"params": "SessionRef", "result": "Empty", "doc": "Stops the session's host; its data stays."},
    "session.create": {"params": "SessionCreateParams", "result": "SessionInfo", "doc": "Daemon (`purowserd`): a new session (its own profile and headless engine host)."},
    "session.delete": {"params": "SessionRef", "result": "Empty", "doc": ""},
    "session.export": {"params": "SessionExportParams", "result": "SessionExportResult", "doc": "(On a session's host.) The session's site data as an encrypted blob, to carry it to another machine: cookies (HttpOnly included), and localStorage and IndexedDB of every origin opened in it. In the user's browser this asks the user first."},
    "session.import": {"params": "SessionImportParams", "result": "SessionDataCounts", "doc": "(On a session's host.) Brings an exported blob's site data into this session (same-named IndexedDB databases are replaced). In the user's browser this asks the user first."},
    "session.list": {"params": "Empty", "result": "SessionListResult", "doc": ""},
    "session.open": {"params": "SessionRef", "result": "SessionInfo", "doc": "Starts the session's host if it isn't running."},
    "tree.describe": {"params": "TreeDescribeParams", "result": "TreeDescribeResult", "doc": "One element's role and name, without a whole tree: what a client checks about the element it is about to act on."},
    "tree.extract": {"params": "TreeExtractParams", "result": "TreeExtractResult", "doc": "Structured data from the page (or inside `target`): tables, lists, forms with their fields, JSON-LD and page metadata. Password values are never returned."},
    "tree.read": {"params": "TreeReadParams", "result": "TreeReadResult", "doc": "The page as text or Markdown (reading mode)."},
    "tree.sends": {"params": "TreeDescribeParams", "result": "TreeSendsResult", "doc": "What sending the form `target` (a field) belongs to would send, by the rule that holds a send for `confirm`: its button and its fields as they would go (never the key that lets it go: only the held action's own answer carries that). No `held`: the field is in no form, or the form doesn't send anything that can't be taken back."},
    "tree.view": {"params": "TreeViewParams", "result": "TreeViewResult", "doc": "The interactive semantic tree (refs for `act.*`)."},
    "wait.selector": {"params": "WaitSelectorParams", "result": "WaitResult", "doc": "Waits until an element matching `selector` exists (or, with `gone`, none does), in the page or in a frame of another site in it."},
    "wait.text": {"params": "WaitTextParams", "result": "WaitResult", "doc": "Waits until the page's visible text contains `text` (or, with `gone`, no longer does). The text of a frame of another site in the page counts too."},
    "workflow.cancel": {"params": "WorkflowRunRef", "result": "BatchStatus", "doc": "Stops a spawned run: no new items, the running ones stop, their tabs close; finished items stay."},
    "workflow.delete": {"params": "WorkflowNameParams", "result": "Empty", "doc": ""},
    "workflow.get": {"params": "WorkflowNameParams", "result": "Workflow", "doc": ""},
    "workflow.learn": {"params": "WorkflowLearnParams", "result": "WorkflowLearnResult", "doc": "Drafts a workflow from what the caller just did on a page: where its data came from (the page's own JSON request, found in the network history) as a `data` step, or a `read` step. Not saved: the caller finishes the draft (choices, stop conditions, actions) and saves it."},
    "workflow.list": {"params": "WorkflowListParams", "result": "WorkflowListResult", "doc": "The caller's workflows, those for `url` when given."},
    "workflow.mark": {"params": "WorkflowMarkParams", "result": "Empty", "doc": "Used by the workflow runner: step `step` of run `run` (a side effect) is about to be done. Recorded on disk first, so it never runs twice, even after a crash."},
    "workflow.resume": {"params": "WorkflowRunRef", "result": "BatchStatus", "doc": "Goes on with a spawned run that paused, waits for input, was interrupted by a restart, or stopped at an item that diverged or failed (that item is handed back, `skipped`)."},
    "workflow.run": {"params": "WorkflowRunParams", "result": "RunOutcome", "doc": "Runs a workflow (or resumes a paused run): done, needs input, or diverged."},
    "workflow.save": {"params": "WorkflowSpec", "result": "WorkflowInfo", "doc": "Saves a workflow (a new version when the name exists); private to the caller."},
    "workflow.spawn": {"params": "SpawnParams", "result": "WorkflowSpawnResult", "doc": "Hands the remaining items of a task to the browser: a workflow (a draft or a saved one) runs for each in the background, a few tabs at a time, while the caller goes on. Read-only steps only. The items the caller did by hand (`done`) run first and must give the same results."},
    "workflow.status": {"params": "WorkflowStatusParams", "result": "BatchStatus", "doc": "A spawned run's state and its items that changed since `cursor`; with `wait_ms`, waits for the run to stop running (done, diverged, failed, needs input, paused, cancelled)."},
}

#: Error kinds and their JSON-RPC codes.
ERROR_CODES: Dict[str, int] = {
    "challenge_pending": -32013,
    "engine_crashed": -32009,
    "forbidden": -32001,
    "invalid_request": -32600,
    "limit_exceeded": -32010,
    "nav_failed": -32008,
    "needs_confirmation": -32014,
    "not_actionable": -32006,
    "paused_by_user": -32002,
    "ref_not_found": -32004,
    "ref_stale": -32005,
    "script_failed": -32012,
    "session_locked": -32011,
    "stale_state": -32003,
    "timeout": -32007,
    "unresponsive": -32015,
    "unsupported": -32601,
}
