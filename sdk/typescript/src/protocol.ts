// Generated from the Purowser control protocol's schema by `cargo xtask schema`: do not edit by hand.

export const PROTOCOL_VERSION = "0.1";

export interface AccessRequestParams {
  /**
   * How long the access lasts once allowed (default 10, max 60).
   */
  minutes?: number | null;
  /**
   * How long to wait for the user (default and max 120 000).
   */
  timeout_ms?: number | null;
}

export interface ActCheckParams {
  checked?: boolean;
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  target: Target;
}

export interface ActCopyImageParams {
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  /**
   * The image (or an element with one inside); or give `url`.
   */
  target?: Target | null;
  /**
   * An image's address, downloaded with the page's session.
   */
  url?: string | null;
}

export interface ActCopyImageResult {
  bytes: number;
  mime?: string;
  /**
   * Where the copy is kept (the caller's folder).
   */
  path: string;
  /**
   * The image's address.
   */
  src: string;
}

export interface ActDragParams {
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  target: Target;
  to: Target;
}

export interface ActFillCredentialParams {
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  field: CredentialField;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  /**
   * Default: the site of the field's document (the page's, or the frame's it is in).
   */
  site?: string | null;
  target: Target;
  /**
   * How long to wait for the user's leave, the first time (default and max 120 000).
   */
  timeout_ms?: number | null;
  /**
   * Which saved sign-in, when the site has several.
   */
  username?: string | null;
}

export interface ActFillFormParams {
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  /**
   * In the order they are filled.
   */
  fields: FormField[];
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
}

export interface ActFillParams {
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  target: Target;
  value: string;
}

export interface ActFillSecretParams {
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  target: Target;
  /**
   * How long to wait for the user (default and max 300 000).
   */
  timeout_ms?: number | null;
}

export type ActKind = "click" | "dblclick" | "hover" | "focus" | "type" | "press" | "check" | "uncheck" | "select";

export interface ActPasteParams {
  /**
   * `agent` (default): the caller's own clipboard, given to the page as a paste event. `system`: through the
   * Mac clipboard, a trusted paste every site takes; only when the user allows it (Purowser menu), else
   * `forbidden`. What the user had on it is put back.
   */
  clipboard?: ClipboardKind | null;
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  /**
   * Where to paste; default the focused element.
   */
  target?: Target | null;
}

export interface ActPressParams {
  /**
   * For Enter in a field of a form that sends: the key a `needs_confirmation` answer gave (as `act.click`).
   */
  confirm?: string | null;
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  /**
   * Key name (`Enter`, `Tab`, `Escape`, `Backspace`, `Delete`, `ArrowUp`…, `Home`, `End`, `PageUp`, `PageDown`,
   * `F1` to `F12`, `Space`, or one character), optionally with modifiers: `Shift+`, `Control+`, `Alt+`, `Meta+`.
   */
  key: string;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  target?: Target | null;
}

export interface ActScrollParams {
  dx?: number;
  dy?: number;
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  target?: Target | null;
}

export interface ActSelectParams {
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  /**
   * Option text as shown.
   */
  label?: string | null;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  target: Target;
  /**
   * Option `value`; or use `label`.
   */
  value?: string | null;
}

export interface ActTargetParams {
  /**
   * For a click on a button that sends, posts, buys or deletes: the key a `needs_confirmation` answer gave,
   * after checking what would go out. Without it (or with a key for other contents) the click is held.
   */
  confirm?: string | null;
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  target: Target;
}

export interface ActTypeParams {
  /**
   * Replace what the field holds: its content is selected and deleted with a real Backspace first.
   */
  clear?: boolean;
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  /**
   * Clicked first to focus it; omitted = type into whatever has focus.
   */
  target?: Target | null;
  text: string;
}

export interface ActUploadParams {
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  files: string[];
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  target: Target;
}

/**
 * One action's id; events it caused carry it.
 */
export type ActionId = string;

export interface ActionResult {
  action: ActionId;
  /**
   * The page was as asked already (`act.select` of the option its list shows): nothing was sent to it, so it
   * heard no input and no change, as when a person chooses the item a menu already shows. A page that acts on
   * the choice only hears one that changes: pick another option first, then this one.
   */
  already?: boolean;
  /**
   * Notes the engine applied (pacing waits, `wait_for`).
   */
  applied_notes?: AppliedNote[];
  effects: Effects;
  /**
   * The ref a `point` / `selector` target resolved to; for typing, the field that took the target's place as it got
   * the focus.
   */
  resolved?: NodeRef | null;
  /**
   * Time until the page settled after the action (with the wait for the page it led to, see `Effects.nav`).
   */
  settled_ms: number;
  state: StateToken;
  /**
   * Whether the input arrived as trusted user input.
   */
  trusted: boolean;
}

export interface AgentInfo {
  id: string;
}

/**
 * A note the engine applied during an action.
 */
export interface AppliedNote {
  id: string;
  /**
   * Time waited for `min_interval_ms` / `wait_for`.
   */
  waited_ms: number;
}

export interface AskHelpParams {
  page: string;
  /**
   * What the user should do, in a few words (the first 140 characters are shown).
   */
  reason: string;
  /**
   * How long to wait this time (default and max 300 000).
   */
  timeout_ms?: number | null;
}

export interface BatchItem {
  /**
   * Its place in `items` (0-based).
   */
  index: number;
  /**
   * A diverged item's tab, kept for the caller to look at.
   */
  page?: string | null;
  /**
   * Why it diverged or failed.
   */
  reason?: string | null;
  result?: unknown;
  state: BatchState;
}

/**
 * The state of a spawned run, or of one of its items.
 */
export type BatchState = "queued" | "running" | "done" | "failed" | "cancelled" | "paused" | "needs_input" | "diverged" | "skipped" | "interrupted";

/**
 * `workflow.status`: a spawned run's state, and its items that changed since `cursor`.
 */
export interface BatchStatus {
  /**
   * Pass it back to get only what changes after this answer.
   */
  cursor: number;
  done: number;
  /**
   * Items changed since the cursor asked for (all of them without one).
   */
  items: BatchItem[];
  run: string;
  state: BatchState;
  total: number;
}

/**
 * A large value kept on the server and read in bounded chunks (`blob.read`).
 */
export interface BlobRef {
  blob: string;
  bytes: number;
  media_type: string;
  preview?: string | null;
}

/**
 * A request or response body as captured.
 */
export interface Body {
  /**
   * The kept part in base64, when it isn't text.
   */
  base64?: string | null;
  /**
   * Bytes as sent, also when only the first part was kept.
   */
  size: number;
  /**
   * The kept part as UTF-8 text, when it is text.
   */
  text?: string | null;
  /**
   * Only the first `body_limit` bytes were kept.
   */
  truncated?: boolean;
}

export interface Capabilities {
  /**
   * `webkit`.
   */
  engine: string;
  engine_version: string;
  headless: boolean;
  /**
   * Methods this server implements; anything else returns `unsupported`.
   */
  methods: string[];
  /**
   * `macos`, `linux`.
   */
  platform: string;
  /**
   * Whether `act.*` input arrives as trusted user input (`isTrusted`).
   */
  trusted_input: boolean;
}

/**
 * A check standing between an agent and its page: recognised by Purowser, never solved by it.
 */
export interface Challenge {
  /**
   * What it was recognised by (a widget's URL, a field's label).
   */
  evidence?: string;
  /**
   * The handler working on it, if there is one; the owner's actions wait until it is done.
   */
  handler?: string | null;
  /**
   * `captcha` or `two_factor`.
   */
  kind: string;
  /**
   * The agent whose page it is.
   */
  owner: string;
  page: string;
  /**
   * `cloudflare`, `recaptcha`, `hcaptcha`, `arkose`, `datadome`, `perimeterx`, `aws-waf` for CAPTCHAs.
   */
  provider?: string | null;
}

export interface ChallengeDoneParams {
  note?: string | null;
  page: string;
  /**
   * Whether the check was passed (the page's agent decides what to do either way).
   */
  solved: boolean;
}

export interface ChallengeHandleParams {
  /**
   * `false` stops handling.
   */
  enabled?: boolean;
}

export interface ChallengeListResult {
  challenges: Challenge[];
}

export interface ClientInfo {
  name: string;
  version: string;
}

export type ClipboardKind = "agent" | "system";

export interface CredentialAddParams {
  password: string;
  /**
   * Into the agents' shared vault, which every agent sees (only with the user's yes), instead of your own.
   */
  shared?: boolean;
  /**
   * The site (`github.com`): its subdomains share it.
   */
  site: string;
  username: string;
}

export type CredentialField = "username" | "password";

export interface CredentialInfo {
  /**
   * The caller may use it: always for its own; otherwise the user lets it sign in to this site.
   */
  granted: boolean;
  site: string;
  username: string;
  vault: CredentialVault;
}

export interface CredentialListResult {
  credentials: CredentialInfo[];
}

export interface CredentialRemoveParams {
  /**
   * From the agents' shared vault (only with the user's yes) instead of your own.
   */
  shared?: boolean;
  site: string;
  username: string;
}

/**
 * Where a saved sign-in is.
 */
export type CredentialVault = "own" | "agents" | "user";

export interface Cursor {
  param: string;
  path: string;
}

/**
 * Why a picture of the whole page isn't all of it.
 */
export type Cut = "long" | "inside";

/**
 * What to do with a held request.
 */
export type Decision = Modification | { type: "drop" } | Mock;

export interface DialogParams {
  /**
   * OK (true) or Cancel (false). An `alert` only has OK.
   */
  accept: boolean;
  page: string;
  /**
   * Text for a `prompt`.
   */
  text?: string | null;
}

/**
 * One of the agent's own items, done by hand before it spawned the run: its parameters and the result it got.
 */
export interface DoneItem {
  params: Record<string, unknown>;
  result: unknown;
}

/**
 * A file an action or a load started to download, as far as it had come when that answered (it waits for the file for
 * 3 s).
 */
export interface Download {
  /**
   * Its bytes so far.
   */
  bytes: number;
  done?: boolean;
  /**
   * Why it stopped.
   */
  error?: string | null;
  /**
   * Where it is once all of it has come (`done`): in the agent's own folder, or, from the user's tab, in their
   * downloads folder.
   */
  path: string;
}

/**
 * What the action observably caused.
 */
export interface Effects {
  /**
   * The browser's own UI the page opened from the action (a drop-down list's menu, a context menu, a date
   * picker, a list's suggestions, a popover, the color panel): closed as it opened, since it would show on the
   * user's screen. Set the field's value instead (`act.select`, `act.fill`). Also a copy the page made to the
   * clipboard: an agent's page never writes the user's clipboard, so what was there is put back.
   */
  blocked_ui?: string[];
  /**
   * JS dialogs the action raised (message text).
   */
  dialogs?: string[];
  /**
   * The files of those downloads.
   */
  downloaded?: Download[];
  /**
   * Downloads the action started (file names).
   */
  downloads?: string[];
  /**
   * Loads that failed and pages that crashed, on this page or pages it opened.
   */
  errors?: string[];
  /**
   * The action (a plain click) opened a file chooser. It was cancelled: files go in with `act.upload` on the same
   * element.
   */
  file_chooser?: boolean;
  /**
   * After `act.upload`: the names of the files the target's file input holds (what the page was given, whether
   * or not it shows a preview).
   */
  files?: string[];
  /**
   * Images the action made the page show (a pasted photo's preview, a picture sent in a chat), as
   * `“alt” W×H` and the live region they came up in, if any. Shadow roots included.
   */
  images?: string[];
  /**
   * The address the action led to, if it led to another one: another document, or another address in the same
   * one (an app changed its route). The answer then waits for the page there as a navigation does: another
   * document's load and readiness; after a route change only while the page says more is coming (a request of
   * its own in flight, a busy marker, a ready hook not met), for a few seconds at most.
   */
  nav?: string | null;
  /**
   * Pages the action opened.
   */
  pages?: string[];
  /**
   * Requests sent while the action ran, as `METHOD url status` (the first 20; `requests_more` counts the
   * rest). Tagged by time window, not true causality. Details: `net.list` / `net.get`.
   */
  requests?: string[];
  requests_more?: number;
  /**
   * Lines the action added to the page's live regions (a chat's message log, a status line, an alert), as
   * `role “name”: text`.
   */
  said?: string[];
  /**
   * After `act.scroll` of the page: what came of it, in words (new items below, the page grew, still loading, at
   * the end, didn't move), so a page that loads as it is scrolled isn't taken as whole too early.
   */
  scrolled?: string | null;
}

/**
 * Result of methods that return nothing.
 */
export type Empty = Record<string, unknown>;

export interface ErrorData {
  kind: ErrorKind;
}

export type ErrorKind = "ref_not_found" | "timeout" | "engine_crashed" | "limit_exceeded" | "session_locked" | "invalid_request" | "unsupported" | "forbidden" | "paused_by_user" | "stale_state" | "ref_stale" | "not_actionable" | "nav_failed" | "script_failed" | "challenge_pending" | "needs_confirmation" | "unresponsive";

/**
 * One entry of the event stream.
 */
export interface Event {
  action?: ActionId | null;
  data?: unknown;
  /**
   * `page.nav`, `dialog.open`, `action.done`, …
   */
  kind: string;
  page?: string | null;
  /**
   * Monotonic per session; `events.subscribe {since}` resumes from it.
   */
  seq: number;
  /**
   * Unix milliseconds.
   */
  ts: number;
}

export interface EventsPollParams {
  /**
   * At most this many events (default 256).
   */
  max?: number | null;
  /**
   * Only this page's events.
   */
  page?: string | null;
  /**
   * Return events with `seq > since` (0 = everything still buffered).
   */
  since?: number;
  /**
   * Wait this long for a first event when there is none yet (default 0: return at once; max 60 000).
   */
  timeout_ms?: number | null;
}

export interface EventsPollResult {
  events: Event[];
  /**
   * Events after `since` were dropped from the buffer before this poll; resynchronize (e.g. `page.list`).
   */
  lagged: boolean;
  /**
   * Pass as `since` next time.
   */
  next: number;
}

export interface EventsSubscribeParams {
  /**
   * Kinds to push: exact (`dialog.open`) or a family ending in `.` (`page.`). Default: everything except the
   * high-volume `dom.` family.
   */
  kinds?: string[] | null;
  /**
   * Only this page's events.
   */
  page?: string | null;
  /**
   * Start after this event `seq` (from `events.poll` or an earlier subscription); default: from now on.
   */
  since?: number | null;
}

export interface EventsSubscribeResult {
  /**
   * Carried by every notification of this subscription.
   */
  subscription: number;
}

/**
 * One request and its response in full.
 */
export interface Exchange {
  /**
   * The action of that page running when the request started (time window: not proof of causality).
   */
  action?: ActionId | null;
  /**
   * Content visible to the proxy: plain HTTP, or HTTPS while decryption is on.
   */
  decrypted: boolean;
  duration_ms?: number | null;
  error?: string | null;
  id: number;
  /**
   * `CONNECT` for a tunnel that wasn't decrypted (then `url` is `host:port`).
   */
  method: string;
  /**
   * The page that made the request, when it could be told (best effort: navigation URL, `Referer`, `Origin`).
   */
  page?: string | null;
  /**
   * The exchange this one replayed (`net.replay`).
   */
  replay_of?: number | null;
  request_body?: Body | null;
  /**
   * Agents see secrets as placeholders naming their slot: every cookie (`⟦pw:cookie:<host>:<name>⟧`),
   * `Authorization` and other credential headers (`⟦pw:header:<origin>:<name>⟧`), credential query values
   * (`⟦pw:query:<origin>:<name>⟧`), known values anywhere else (bodies too), `act.fill_secret` values
   * (`⟦pw:secret⟧`) and JWTs (`⟦pw:jwt⟧`). `net.replay` sends the originals; in a `Modification` of
   * `net.replay` / `net.resolve`, a placeholder in its own slot to its own site is replaced by the live value,
   * and any other use is `forbidden`.
   */
  request_headers: Header[];
  /**
   * `Sec-Fetch-Dest`: `document`, `script`, `image`, `empty` (fetch / XHR), `websocket`…
   */
  resource?: string | null;
  /**
   * Kept only while body capture is on (`net.config`).
   */
  response_body?: Body | null;
  response_headers?: Header[];
  /**
   * What an interception rule did: `held`, `modified`, `dropped`, `fulfilled`.
   */
  rule?: string | null;
  /**
   * Response body bytes (bytes received, for a tunnel).
   */
  size?: number | null;
  state: ExchangeState;
  status?: number | null;
  /**
   * Start time, ms since the Unix epoch.
   */
  ts: number;
  url: string;
  ws?: WsStats | null;
}

export type ExchangeState = "done" | "failed" | "pending" | "held";

/**
 * One request and its response, as listed.
 */
export interface ExchangeSummary {
  /**
   * The action of that page running when the request started (time window: not proof of causality).
   */
  action?: ActionId | null;
  /**
   * Content visible to the proxy: plain HTTP, or HTTPS while decryption is on.
   */
  decrypted: boolean;
  duration_ms?: number | null;
  id: number;
  /**
   * `CONNECT` for a tunnel that wasn't decrypted (then `url` is `host:port`).
   */
  method: string;
  /**
   * The page that made the request, when it could be told (best effort: navigation URL, `Referer`, `Origin`).
   */
  page?: string | null;
  /**
   * `Sec-Fetch-Dest`: `document`, `script`, `image`, `empty` (fetch / XHR), `websocket`…
   */
  resource?: string | null;
  /**
   * What an interception rule did: `held`, `modified`, `dropped`, `fulfilled`.
   */
  rule?: string | null;
  /**
   * Response body bytes (bytes received, for a tunnel).
   */
  size?: number | null;
  state: ExchangeState;
  status?: number | null;
  /**
   * Start time, ms since the Unix epoch.
   */
  ts: number;
  url: string;
}

export type ExportFormat = "js" | "pytest" | "python" | "typescript";

export type ExtractKind = "tables" | "lists" | "forms" | "jsonld" | "meta" | "images";

export interface ExtractedField {
  checked?: boolean | null;
  disabled?: boolean;
  label?: string;
  name?: string;
  /**
   * For selects and radio groups.
   */
  options?: string[];
  ref: NodeRef;
  required?: boolean;
  /**
   * `text`, `email`, `password`, `checkbox`, `select`, `textarea`, …
   */
  type: string;
  /**
   * Current value; omitted for passwords.
   */
  value?: string | null;
}

export interface ExtractedForm {
  action?: string;
  fields: ExtractedField[];
  method?: string;
  name?: string;
  ref: NodeRef;
  /**
   * Buttons that submit this form.
   */
  submit: NodeRef[];
}

export interface ExtractedImage {
  alt?: string;
  height: number;
  /**
   * The link the image sits in.
   */
  link?: string | null;
  ref: NodeRef;
  /**
   * The address of the image shown (`currentSrc`: the picked one of a `srcset`). A thumbnail's is the
   * thumbnail's; the full image is often shown after clicking it.
   */
  src: string;
  /**
   * Natural size in pixels.
   */
  width: number;
}

export interface ExtractedList {
  items: string[];
  more_items?: number;
  ordered: boolean;
  ref: NodeRef;
}

export interface ExtractedTable {
  caption?: string;
  headers: string[];
  /**
   * Rows left out past `max_items`.
   */
  more_rows?: number;
  ref: NodeRef;
  rows: string[][];
}

export interface FieldBeyond {
  name: string;
  node: NodeRef;
  role: string;
}

export interface FileSaveParams {
  /**
   * The file's name. Path separators are replaced; a taken name gets ` (1)`.
   */
  name: string;
  /**
   * What goes into it (UTF-8), at most 16 MB.
   */
  text: string;
}

export interface FileSaveResult {
  bytes: number;
  /**
   * Absolute path of the file, in the caller's folder (`~/.purowser/agents/<agent>/assets/`).
   */
  path: string;
}

export interface ForkRequestParams {
  /**
   * How long to wait for the user (default and max 120 000).
   */
  timeout_ms?: number | null;
}

/**
 * A form a view left out (past its byte budget): its name and the elements to fill and send it.
 */
export interface FormBeyond {
  fields: FieldBeyond[];
  name: string;
}

/**
 * One field of `act.fill_form`, with exactly one of `text`, `label` / `value` (a `<select>`) or `checked`.
 */
export interface FormField {
  /**
   * A checkbox, radio or switch set on or off.
   */
  checked?: boolean | null;
  /**
   * The option to pick, as shown.
   */
  label?: string | null;
  target: Target;
  /**
   * Typed into the field, replacing what it holds.
   */
  text?: string | null;
  /**
   * The option to pick, by its `value`.
   */
  value?: string | null;
}

export interface Header {
  name: string;
  value: string;
}

/**
 * A form's send, held until confirmed.
 */
export interface HeldSend {
  /**
   * The button that sends the form.
   */
  button: NodeRef;
  /**
   * Its form's other fields as they would go, one per line (`textbox “Email”: alex@example.com`).
   */
  fields: string;
  name: string;
  role: string;
}

export interface HelloParams {
  client?: ClientInfo | null;
  /**
   * Parts of the protocol that aren't there unless asked for, turned on for this connection:
   * `speculative_workflows` (`workflow.spawn` and its run's methods). A name the server doesn't know is ignored.
   */
  features?: string[];
  /**
   * How long this agent's input takes: `quick` (a practised hand: the pointer travels, presses and keys take a
   * hand's time), `person` (a person's pace) or `instant` (nothing waits: for sites of one's own and for
   * measuring). Holds for the agent, on all its connections, until its last one closes; without it, the
   * browser's own (`quick` unless it was started with another).
   */
  pace?: string | null;
  /**
   * The client's protocol version; the server answers with the version both will speak.
   */
  protocol: string;
  /**
   * Agent identity token; the server assigns `agent.id` from it.
   */
  token?: string | null;
}

export interface HelloResult {
  agent: AgentInfo;
  capabilities: Capabilities;
  protocol: string;
}

export interface HostHealthResult {
  longest_stall_ms: number;
  /**
   * The host and its web content processes, in bytes.
   */
  memory: number;
  stalls_over_100: number;
  stalls_over_250: number;
  /**
   * Main-thread run loop passes that took longer than 50 / 100 / 250 ms since the host started, and the
   * longest one. Over 250 ms the engine was unresponsive.
   */
  stalls_over_50: number;
  uptime_ms: number;
}

export type Id = number | string;

export type ImageFormat = "png" | "jpeg";

export interface JournalExportParams {
  format: ExportFormat;
  /**
   * The values typed on the page (`user` → `alice`): they become parameters with these defaults. Typed text
   * that is none of them becomes a parameter to give when the test runs (the journal doesn't keep it).
   */
  inputs?: Record<string, string>;
  /**
   * The test's or the program's name.
   */
  name: string;
  page: string;
}

export interface JournalExportResult {
  code: string;
  /**
   * What to check or fill in.
   */
  notes: string[];
}

export interface JournalNoteParams {
  /**
   * What the note is (`task`, `answer`, …); letters, digits, `_` and `-`, at most 32.
   */
  label: string;
  /**
   * At most 8 KB; longer is cut.
   */
  text: string;
}

export interface JournalQueryParams {
  /**
   * Exact kind (`action.done`, `action.failed`, `request.done`…) or a family prefix ending in `.` (`page.`).
   */
  kind?: string | null;
  /**
   * At most this many (default 200, max 1000).
   */
  limit?: number | null;
  page?: string | null;
  /**
   * Entries with `seq > since`.
   */
  since?: number;
  /**
   * Only entries at or after this time (ms since the epoch), e.g. from `events.lagged`.
   */
  since_ts?: number | null;
}

export interface JournalQueryResult {
  /**
   * The journal stopped recording (disk full) or dropped old entries (size / age limit) — see `journal.*`
   * entries.
   */
  complete: boolean;
  /**
   * Oldest first. `seq` is the journal's own sequence (strictly increasing, gapless when written).
   */
  entries: Event[];
  /**
   * Pass as `since` for the next page of results.
   */
  next: number;
}

/**
 * The `"jsonrpc": "2.0"` marker; any other value is rejected.
 */
export type JsonRpc = "2.0";

export interface Lagged {
  /**
   * Time of the last event delivered before the gap (ms since the epoch): read the journal from here.
   */
  since_ts: number;
  subscription: number;
}

/**
 * A response made up by the proxy.
 */
export interface Mock {
  body?: string | null;
  /**
   * Instead of `body`, for binary content.
   */
  body_base64?: string | null;
  headers?: Header[];
  status?: number;
}

/**
 * Changes to a request before it is sent on.
 */
export interface Modification {
  body?: string | null;
  method?: string | null;
  remove_headers?: string[];
  /**
   * Replaces headers with these names (added when missing).
   */
  set_headers?: Header[];
  /**
   * Same scheme and host only (the connection is already open to that server).
   */
  url?: string | null;
}

export interface NavResult {
  readiness?: Readiness | null;
  state: StateToken;
  /**
   * HTTP status of the main document, when known.
   */
  status?: number | null;
  /**
   * Final URL after redirects.
   */
  url: string;
}

export interface NetCaptureParams {
  page: string;
}

export interface NetCaptureResult {
  /**
   * Requests recorded.
   */
  exchanges: number;
  /**
   * The page's host is one the proxy tunnels: its traffic was read from inside the browser.
   */
  tunnelled: boolean;
  /**
   * The page stays watched (`net.watch`): what it requests from now on is recorded too.
   */
  watching?: boolean;
}

export interface NetConfigParams {
  /**
   * Keep response bodies (request bodies are kept for `net.replay` either way).
   */
  bodies?: boolean | null;
  /**
   * Read the network contents of your own tabs, HTTPS included, from the engine (no decryption; the user
   * approves it in their browser; on in headless sessions). Used by `workflow.learn` and `net.capture`.
   */
  contents?: boolean | null;
  /**
   * Decrypt HTTPS in the proxy: needed to hold or change HTTPS requests. Off by default: while on, the
   * proxy's own TLS client talks to sites, and some refuse it.
   */
  decrypt?: boolean | null;
  /**
   * While waiting for the user's answer to turning `decrypt` or `contents` on (default 120 000).
   */
  timeout_ms?: number | null;
}

export interface NetConfigResult {
  bodies: boolean;
  /**
   * Bytes kept per body.
   */
  body_limit: number;
  contents?: boolean;
  decrypt: boolean;
  /**
   * Held requests go on unchanged after this long.
   */
  hold_timeout_ms: number;
  /**
   * Hosts whose pages refused the session's certificate while decrypting (sites on the engine's HSTS preload
   * list): their traffic is tunnelled, so it is recorded without contents.
   */
  undecryptable?: string[];
}

export interface NetFetchParams {
  body?: string | null;
  /**
   * The key a held request answered with (`needs_confirmation`, `data.confirm`): a request that isn't a read goes
   * only with it, for exactly the method, address and body it was given for.
   */
  confirm?: string | null;
  /**
   * A `Cookie` header is dropped: the engine sends the site's cookies itself.
   */
  headers?: Header[];
  method?: string;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   * Results over 64 KiB are never cached.
   */
  request_id?: string | null;
  /**
   * Default 30 000.
   */
  timeout_ms?: number | null;
  url: string;
}

export interface NetFetchResult {
  /**
   * The response body as text, cut at 8 MB.
   */
  body: string;
  status: number;
  truncated?: boolean;
  /**
   * After redirects.
   */
  url: string;
}

export interface NetGetParams {
  /**
   * Include bodies (default true).
   */
  bodies?: boolean | null;
  id: number;
}

export interface NetIdParams {
  id: number;
}

export interface NetListParams {
  /**
   * At most this many, the oldest first (default 200, max 1000).
   */
  limit?: number | null;
  page?: string | null;
  /**
   * Exchanges with `id > since`.
   */
  since?: number;
  state?: ExchangeState | null;
  /**
   * Substring of the URL.
   */
  url?: string | null;
}

export interface NetListResult {
  exchanges: ExchangeSummary[];
  /**
   * Pass as `since` for the next page.
   */
  next: number;
  /**
   * The caller's pages whose requests are read from inside the browser now (`net.watch`).
   */
  watching?: string[];
}

export interface NetReplayParams {
  /**
   * The key a held request answered with (`needs_confirmation`, `data.confirm`): a request that isn't a read goes
   * only with it, for exactly the method, address and body it was given for.
   */
  confirm?: string | null;
  id: number;
  modify?: Modification | null;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   * Results over 64 KiB are never cached.
   */
  request_id?: string | null;
  /**
   * Default 30 000.
   */
  timeout_ms?: number | null;
}

export interface NetResolveParams {
  /**
   * The key a held change answered with (`needs_confirmation`, `data.confirm`): a request that isn't a read is
   * changed on its way only with it, for exactly the method, address and body it would go with.
   */
  confirm?: string | null;
  decision: Decision;
  id: number;
}

export interface NetRulesResult {
  rules: RuleInfo[];
}

export interface NetSaveParams {
  /**
   * File name; default the server's. Path separators are replaced; a taken name gets ` (1)`.
   */
  name?: string | null;
  /**
   * Whose session (cookies) the download uses.
   */
  page: string;
  /**
   * Idempotency key: a repeat returns the first file instead of downloading again.
   */
  request_id?: string | null;
  /**
   * Default 60 000.
   */
  timeout_ms?: number | null;
  /**
   * http(s) only.
   */
  url: string;
}

export interface NetSaveResult {
  bytes: number;
  /**
   * The type the server gave.
   */
  mime?: string;
  /**
   * Absolute path of the file, in the caller's folder (`~/.purowser/agents/<agent>/assets/`).
   */
  path: string;
}

export interface NetSendParams {
  body?: string | null;
  /**
   * The key a held request answered with (`needs_confirmation`, `data.confirm`): a request that isn't a read goes
   * only with it, for exactly the method, address and body it was given for.
   */
  confirm?: string | null;
  /**
   * Secrets only as placeholders seen in `net.get` (`⟦pw:cookie:…⟧` in a `Cookie` header, `⟦pw:header:…⟧`): the
   * browser resolves them for this URL's site, or the call is `forbidden`. Cookies aren't added on their own.
   */
  headers?: Header[];
  /**
   * Default `GET`.
   */
  method?: string | null;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   * Results over 64 KiB are never cached.
   */
  request_id?: string | null;
  /**
   * Default 30 000.
   */
  timeout_ms?: number | null;
  url: string;
}

export interface NetWatchParams {
  /**
   * `false` stops the watch. Default `true`.
   */
  on?: boolean | null;
  page: string;
}

export interface NetWatchResult {
  /**
   * Why it isn't, when asked to be (the proxy already records the page's requests itself, say).
   */
  note?: string | null;
  /**
   * Whether the page is watched now.
   */
  watching: boolean;
}

export interface Node {
  /**
   * `[x, y, width, height]` in CSS pixels, viewport coordinates.
   */
  box: number[];
  /**
   * Accessible description (`aria-describedby`, `title`).
   */
  description?: string | null;
  /**
   * The form this control belongs to (its accessible name, `name` or `id`; `"form"` if it has none).
   */
  form?: string | null;
  /**
   * The site of the frame this element is in, when that frame is another site's than the page's (a payment or
   * sign-in form brought in from elsewhere): its document isn't the page's, and what is typed there goes to that
   * site.
   */
  frame?: string | null;
  /**
   * Index into `TreeViewResult.headings`: the heading this node stands under, the nearest one before it, or its
   * card's own title where that comes later (a link around its title, a star button before it).
   */
  heading?: number | null;
  /**
   * With `keys` only: the element's own `id` (`id:…`) or, without a usable one, its `name` (`name:…`), as the
   * page's markup gives it. Left out when it looks made up for the moment (a long run of digits, a generated
   * prefix): it is meant to survive the page loading again.
   */
  key?: string | null;
  kids?: Node[];
  /**
   * Accessible name.
   */
  name: string;
  /**
   * Ids of the caller's notes about this element.
   */
  notes?: string[];
  /**
   * What `act.*` accepts on this node: `click`, `fill`, `focus`, …
   */
  ops: string[];
  option_count?: number | null;
  /**
   * A drop-down list's choices as shown (the first 8; `option_count` says how many when there are more): set it
   * with `act.select` and one of them.
   */
  options?: string[];
  ref: NodeRef;
  /**
   * Region outside the main content: `nav`, `header`, `footer`, `aside`, `dialog`, `search`, `menu`.
   */
  region?: string | null;
  /**
   * ARIA role (explicit or implicit).
   */
  role: string;
  state: NodeState;
  /**
   * For links: where it goes — `#fragment` for a place on the same page, a path on the page's own site, else the
   * full URL (at most 300 characters).
   */
  url?: string | null;
  value?: string | null;
  /**
   * The ref of the item (`article`, list item, a data table's row) this element is in: which post or row a link
   * or button belongs to.
   */
  within?: number | null;
}

/**
 * A node in the latest semantic tree of a page (stable while the node lives).
 */
export type NodeRef = number;

export interface NodeState {
  /**
   * What the control says of itself beside that, in ARIA's words, and only what is so: `pressed` (a button that stays
   * on), `selected` (a tab, an option), `current` (a link to where the page is), `expanded` (what it opens is open),
   * `invalid` (the page takes no such value).
   */
  aria?: string[];
  checked?: boolean | null;
  enabled: boolean;
  focused: boolean;
  in_viewport: boolean;
  /**
   * For nodes in the viewport: another element (overlay, banner, modal) covers the node's center, so a click
   * would land on that element instead.
   */
  obscured?: boolean | null;
  visible: boolean;
}

/**
 * A note as written by the agent.
 */
export interface Note {
  /**
   * The action it applies to; omitted = any.
   */
  action?: NoteAction | null;
  /**
   * Unix milliseconds.
   */
  created: number;
  id: string;
  kind: NoteKind;
  reason: NoteReason;
  rule?: NoteRule;
  scope: NoteScope;
  target?: NoteTarget | null;
}

export type NoteAction = "click" | "type" | "press" | "fill" | "select" | "check" | "upload" | "navigate";

export interface NoteIdParams {
  id: string;
}

export type NoteKind = "login" | "selector" | "form_format" | "blocked" | "workaround" | "pacing" | "ready";

export type NoteReason = "bot_detection" | "rate_limited" | "slow_load" | "flaky_element" | "needs_scroll" | "iframe";

export interface NoteRule {
  /**
   * At most this many matching actions per page load (≤ 100).
   */
  max_repeat?: number | null;
  /**
   * Wait at least this long between matching actions (≤ 600 000).
   */
  min_interval_ms?: number | null;
  scroll_first?: boolean | null;
  /**
   * Before acting, wait (up to 10 s) until an element matching this CSS selector exists (≤ 200 chars).
   */
  wait_for?: string | null;
}

/**
 * Where a note applies.
 */
export type NoteScope = { page: string } | { prefix: string } | { origin: string };

/**
 * A note as written by the agent.
 */
export interface NoteSpec {
  /**
   * The action it applies to; omitted = any.
   */
  action?: NoteAction | null;
  kind: NoteKind;
  reason: NoteReason;
  rule?: NoteRule;
  scope: NoteScope;
  target?: NoteTarget | null;
}

export interface NoteSpecParams {
  note: NoteSpec;
  /**
   * The page whose element `note.target.ref` names (required with a ref).
   */
  page?: string | null;
}

/**
 * The element a note is about. Refs reset on navigation, so it is stored as a description: give a `ref` from
 * `tree.view` (with `page` in `notes.add`) and the browser turns it into a stable selector plus role and name;
 * or give those directly.
 */
export interface NoteTarget {
  name?: string | null;
  /**
   * Input only: an element of the page's latest view. Never stored.
   */
  ref?: NodeRef | null;
  /**
   * Role and accessible name as in `tree.view` (≤ 40 / 120 chars).
   */
  role?: string | null;
  /**
   * CSS selector (≤ 200 chars).
   */
  selector?: string | null;
}

export interface NoteUpdateParams {
  id: string;
  note: NoteSpec;
  page?: string | null;
}

export interface NotesListParams {
  page?: string | null;
}

export interface NotesListResult {
  notes: Note[];
}

/**
 * Server → client push (no `id`), on a connection with an `events.subscribe` subscription.
 */
export interface Notification {
  jsonrpc: JsonRpc;
}

/**
 * Who a page belongs to.
 */
export type Owner = "human" | { agent: string };

export interface PageAwakeResult {
  /**
   * Woke: its page state (scroll, form input, media position) was lost; it loaded again from its history.
   */
  state_lost?: boolean;
  /**
   * It was asleep and woke.
   */
  woke?: boolean;
}

export interface PageInfo {
  /**
   * Asleep (see `page.sleep_after`): the next call wakes it.
   */
  asleep?: boolean;
  loading: boolean;
  owner: Owner;
  page: string;
  /**
   * After `page.open` with a URL: whether the page got ready.
   */
  readiness?: Readiness | null;
  /**
   * How many of the page's own data requests the site refused (429, 503) since this document loaded: what the
   * page shows may be missing what they would have brought.
   */
  refused?: number | null;
  /**
   * With a 429 or 503: the seconds the site asked to wait (`Retry-After`).
   */
  retry_after_s?: number | null;
  /**
   * `page.open` with `reuse`: an existing tab came back.
   */
  reused?: boolean;
  /**
   * The HTTP status its current document came with, when known (not for a page from the cache or history).
   */
  status?: number | null;
  title: string;
  url: string;
}

export interface PageListParams {
  session?: string | null;
}

export interface PageListResult {
  pages: PageInfo[];
}

export interface PageNavigateParams {
  /**
   * Fail with `stale_state` instead of acting if the page changed since this token.
   */
  expect_state?: StateToken | null;
  page: string;
  /**
   * Idempotency key. A repeat returns the cached result or reports completion after restart.
   */
  request_id?: string | null;
  url: string;
}

export interface PageObserveParams {
  on: boolean;
  page: string;
}

export interface PageOpenParams {
  /**
   * A tab only read for its text: it loads no images, fonts or media (whatever `resources.block` says for the
   * caller's other tabs). It is ready sooner, and asks the site for less. A spawned run's tabs are opened so.
   */
  light?: boolean;
  /**
   * When one of the caller's tabs already shows this URL (or was opened or sent to it), return that tab
   * (`reused`) instead of opening another.
   */
  reuse?: boolean;
  session?: string | null;
  /**
   * Seconds without a call from the caller after which the tab sleeps (default 600). See `page.sleep_after`.
   */
  sleep_after?: number | null;
  url?: string | null;
}

export interface PageRef {
  page: string;
}

export interface PageSleepAfterParams {
  page: string;
  /**
   * Seconds without a call after which the page sleeps (at least 1); `null`: never on a timer.
   */
  secs?: number | null;
}

/**
 * One entry of the event stream.
 */
export interface PushedEvent {
  action?: ActionId | null;
  data?: unknown;
  /**
   * `page.nav`, `dialog.open`, `action.done`, …
   */
  kind: string;
  page?: string | null;
  /**
   * Monotonic per session; `events.subscribe {since}` resumes from it.
   */
  seq: number;
  subscription: number;
  /**
   * Unix milliseconds.
   */
  ts: number;
}

export type ReadFormat = "text" | "markdown";

/**
 * What `tree.read {find}` found.
 */
export interface ReadFound {
  /**
   * Words the page has nowhere.
   */
  missing?: string[];
  /**
   * No part had every word: the parts shown have the most of them.
   */
  partial?: boolean;
  /**
   * How many parts had the words.
   */
  parts: number;
  /**
   * Found only in the page's whole visible text (a menu, a footer, a sidebar), not in its main content: lines
   * of it, without headings.
   */
  whole_text?: boolean;
}

/**
 * Whether a page that just loaded is ready: its content shown, not a skeleton. Ready = the document loaded and
 * its own scripts ran, no data request of the page in flight, no DOM change for a moment, no busy marker shown
 * (`aria-busy`, a progress bar, a skeleton; a turning spinner while the page has little text), and the site's
 * ready hooks (notes of kind `ready`) matched.
 */
export interface Readiness {
  /**
   * The address gave a file to download, not a page: the tab shows what it did before (a new one nothing).
   */
  downloaded?: Download | null;
  /**
   * Ready, but this many data requests to the page's own site were still in flight when it was handed over (a
   * page that came with its text isn't held for them long): more content may arrive.
   */
  in_flight?: number | null;
  /**
   * Time from the load to ready (or to giving up).
   */
  ms: number;
  ready: boolean;
  /**
   * Not ready: what it was still waiting for.
   */
  waiting_for?: string | null;
}

/**
 * A call. `params` stays raw here and is parsed with the method's `Params` type once `method` is known.
 */
export interface Request {
  id: Id;
  jsonrpc: JsonRpc;
  method: string;
  params?: unknown;
}

export interface ResourcesBlockParams {
  /**
   * Empty: block nothing.
   */
  kinds?: string[] | null;
}

export interface ResourcesBlockResult {
  kinds: string[];
}

export interface Response {
  /**
   * `null` only when the request couldn't be parsed far enough to read its id.
   */
  id?: Id | null;
  jsonrpc: JsonRpc;
}

export interface RpcError {
  code: number;
  data: ErrorData;
  /**
   * English, for humans and logs; never parsed.
   */
  message: string;
}

/**
 * Which requests a rule applies to, and what it does with them.
 */
export interface Rule {
  action: RuleAction;
  /**
   * Exact method (`POST`), case-insensitive. Every method when absent.
   */
  method?: string | null;
  /**
   * Glob on the full URL: `*` any run of characters, `?` one. Every URL when absent.
   */
  url?: string | null;
}

export type RuleAction = { type: "hold" } | { type: "drop" } | Mock | Modification;

/**
 * Which requests a rule applies to, and what it does with them.
 */
export interface RuleInfo {
  action: RuleAction;
  id: number;
  /**
   * Exact method (`POST`), case-insensitive. Every method when absent.
   */
  method?: string | null;
  /**
   * Glob on the full URL: `*` any run of characters, `?` one. Every URL when absent.
   */
  url?: string | null;
}

export type RunOutcome = { page?: string | null; result: unknown; status: "done"; trace?: unknown[] } | { choices?: unknown[] | null; question: string; state: RunState; status: "needs_input"; step: number } | { reason: string; side_effects_done?: number[]; state: RunState; status: "diverged"; step: number } | { how_to_check: string; state: RunState; status: "unknown_outcome"; step: number; what: string };

/**
 * The state a paused run resumes from (returned by `workflow.run`, passed back unchanged).
 */
export interface RunState {
  /**
   * Where the workflow opened or navigated its tab (`scheme://host[:port]`, after redirects): a page that moved
   * elsewhere ends the run as `diverged` before a step acts or reads there.
   */
  origin?: string | null;
  /**
   * The workflow's tab, once opened.
   */
  page?: string | null;
  /**
   * Identifies the run: it can be resumed from where it stopped, never from a step it already went past, so a
   * step (a side effect) never runs twice.
   */
  run?: string;
  /**
   * Steps with a side effect this run already did (0-based).
   */
  side_effects?: number[];
  /**
   * The step to run next (0-based).
   */
  step: number;
  /**
   * Variables so far (parameters included).
   */
  vars: Record<string, unknown>;
  version: number;
}

export interface ScreenshotParams {
  format?: ImageFormat;
  /**
   * The whole page, not only what is on the screen: the browser goes down the page once, so that what loads as it
   * comes near is there, and back. The page is laid out as on the screen; what is fixed to the window's lower edge is at
   * the page's end. At most 20,000 CSS pixels of it (`cut`). Not a tab of the user's while they look at it.
   */
  full?: boolean;
  /**
   * Scale down to at most this many pixels wide (default 1280).
   */
  max_width?: number | null;
  /**
   * The file's name (default `picture.jpg`); the format's ending is added where it has another. One that is taken
   * gets a number.
   */
  name?: string | null;
  page: string;
  /**
   * Into a file in the agent's own folder, as `net.save`: the result has its `path`, and no `data`.
   */
  save?: boolean;
}

export interface ScreenshotResult {
  /**
   * The file's size.
   */
  bytes?: number | null;
  /**
   * `full`, and not all of the page is in it.
   */
  cut?: Cut | null;
  /**
   * Base64 image data; empty for a picture that was saved.
   */
  data: string;
  height: number;
  /**
   * `image/jpeg` or `image/png`.
   */
  media_type: string;
  /**
   * The file it was saved to (`save`).
   */
  path?: string | null;
  /**
   * The page's state in the picture, the same token a `tree.view` answers with: with an equal `state` and an equal
   * `viewport`, nothing that can be acted on changed between the two and the page didn't scroll. Left out when
   * the page changed or scrolled while the picture was taken.
   */
  state?: StateToken | null;
  /**
   * `[width, height, scroll_x, scroll_y]` in CSS pixels as the picture was taken (`width` / `viewport[0]` is the
   * picture's scale). The whole page (`full`) begins at its top, wherever it was scrolled to. Left out where the page
   * can't be asked.
   */
  viewport?: number[] | null;
  width: number;
}

export interface ScriptRef {
  script: string;
}

export interface ScriptRunParams {
  /**
   * Available to the program as `args`.
   */
  args?: unknown;
  /**
   * `act.*` calls allowed (default 200).
   */
  max_actions?: number | null;
  /**
   * `page.open` / `page.navigate` / back / forward / reload calls allowed (default 50).
   */
  max_navigations?: number | null;
  /**
   * Script heap (default 64, max 512).
   */
  memory_mb?: number | null;
  /**
   * The program; top-level `await` works.
   */
  source: string;
  /**
   * Total running time (default 60 000, max 600 000).
   */
  timeout_ms?: number | null;
}

export interface ScriptRunResult {
  actions: number;
  duration_ms: number;
  /**
   * The script's `log()` lines and what the browser has to say of its calls (a page that shows nothing and why, a
   * field that a method doesn't have), oldest first.
   */
  logs: string[];
  navigations: number;
  /**
   * What the program passed to `result()` (null if it didn't).
   */
  result: unknown;
  /**
   * The run's id: its actions in the journal carry it (`data.script`).
   */
  script: string;
}

export interface SessionCreateParams {
  limits?: SessionLimits;
  /**
   * A label for people (≤ 64 chars).
   */
  name?: string | null;
}

export interface SessionDataCounts {
  cookies: number;
  /**
   * Origins with localStorage or IndexedDB data.
   */
  origins: number;
  /**
   * Records that can't travel (Blob, File, CryptoKey values…), left out.
   */
  partial: number;
  /**
   * localStorage items and IndexedDB records.
   */
  records: number;
}

export interface SessionExportParams {
  /**
   * 32 bytes, base64: the AES-256-GCM key. A new random key when absent (returned in the result).
   */
  key?: string | null;
  /**
   * While waiting for the user's answer in their browser (default 120 000).
   */
  timeout_ms?: number | null;
}

export interface SessionExportResult {
  /**
   * Base64 of the encrypted blob.
   */
  blob: string;
  cookies: number;
  /**
   * The key (base64), needed to import it.
   */
  key: string;
  /**
   * Origins with localStorage or IndexedDB data.
   */
  origins: number;
  /**
   * Records that can't travel (Blob, File, CryptoKey values…), left out.
   */
  partial: number;
  /**
   * localStorage items and IndexedDB records.
   */
  records: number;
}

export interface SessionImportParams {
  blob: string;
  key: string;
  timeout_ms?: number | null;
}

export interface SessionInfo {
  /**
   * Unix milliseconds.
   */
  created: number;
  /**
   * The daemon gave up restarting its host (it kept failing): why. `session.open` tries again.
   */
  failed?: string | null;
  limits?: SessionLimits;
  name: string;
  /**
   * Its engine host is up.
   */
  running: boolean;
  session: string;
}

/**
 * What a session may use. Over a limit, `page.open` fails with `limit_exceeded`; past `max_minutes` the host
 * stops (its profile stays, and the session can be opened again).
 */
export interface SessionLimits {
  /**
   * How long the host runs after it starts.
   */
  max_minutes?: number | null;
  /**
   * Agents' pages open at once.
   */
  max_pages?: number | null;
}

export interface SessionListResult {
  sessions: SessionInfo[];
}

export interface SessionRef {
  session: string;
}

/**
 * `workflow.spawn`: a workflow (a draft, or a saved one by name) for the remaining items of a task.
 */
export interface SpawnParams {
  /**
   * The items the caller already did by hand, with what it got: run again first and compared, before the rest. A
   * draft needs 2.
   */
  done?: DoneItem[];
  /**
   * Least time between requests to one origin, ms (default and least: the user's setting, 300; most 10 000).
   */
  interval_ms?: number | null;
  /**
   * The remaining items: each one's parameters.
   */
  items: (Record<string, unknown>)[];
  /**
   * Or one of the caller's saved workflows (its version in use).
   */
  name?: string | null;
  /**
   * A draft, as `workflow.save` takes it; not saved.
   */
  spec?: WorkflowSpec | null;
  /**
   * Tabs at once (default and most: the user's setting, 3).
   */
  tabs?: number | null;
}

/**
 * Opaque page-state token: changes when the page changes in a way that matters to the next action: an
 * element that can be acted on, a heading or an alert came, went or changed (its text, its attributes, or those
 * of an element around it), a form value or the focus changed, the address changed. Scrolling and changes away
 * from such elements (a ticker in a paragraph) leave it as it was.
 */
export type StateToken = string;

export type Step = { kind: "open"; url: string } | { kind: "navigate"; url: string } | { kind: "wait"; text: string; timeout_ms?: number | null } | { exact?: boolean; into: string; kind: "find"; name?: string | null; nth?: number | null; role: string; scroll?: number; under?: string | null; url_contains?: string | null; within?: string | null } | { action: ActKind; clear?: boolean; key?: string | null; kind: "act"; side_effect?: boolean; target?: string; text?: string | null } | { into: string; kind: "read"; markdown?: boolean; url?: string | null } | { body?: string | null; cursor?: Cursor | null; deep?: boolean; fields?: Record<string, string>; headers?: Header[]; into: string; kind: "data"; list?: string; max_pages?: number | null; method?: string | null; read?: boolean; until?: Until | null; url: string } | { contains: string; field: string; from: string; into: string; kind: "pick" } | { choices?: string | null; into: string; kind: "input"; question: string; show?: string | null } | { from: string; into: string; kind: "match"; pattern: string } | { into: string; kind: "extract"; kinds?: ExtractKind[]; max_items?: number | null } | { code: string; inputs?: unknown; into: string; kind: "transform" } | { into: string; kind: "run"; params?: Record<string, string>; workflow: string } | { kind: "result"; value: unknown };

export interface SubscriptionRef {
  subscription: number;
}

/**
 * What an action aims at.
 */
export type Target = { ref: NodeRef } | { point: number[] } | { selector: string };

export interface TreeDelta {
  /**
   * Refs in `upserted` whose node changed only where it is (its box, whether it's on screen or covered):
   * moved by a change elsewhere, not changed itself.
   */
  moved?: NodeRef[];
  /**
   * The full ref order, sent only when it isn't "old order without the removed refs, then new refs in the
   * order of `upserted`".
   */
  order?: NodeRef[] | null;
  /**
   * Refs in `upserted` that were on the page at the base view but outside its byte budget: not new, and
   * whether they changed isn't known (a base cut short, a whole tree now).
   */
  outside_base?: NodeRef[];
  /**
   * Refs no longer in the view.
   */
  removed?: NodeRef[];
  /**
   * New nodes and nodes whose fields changed (complete nodes, not field diffs).
   */
  upserted?: Node[];
}

export interface TreeDescribeParams {
  page: string;
  target: Target;
}

/**
 * Empty role and name: the target names nothing on the page now.
 */
export interface TreeDescribeResult {
  name: string;
  role: string;
}

export interface TreeExtractParams {
  /**
   * What to extract (default: all kinds but `images`).
   */
  kinds?: ExtractKind[];
  /**
   * At most this many items per kind and rows per table / list (default 50, max 500).
   */
  max_items?: number | null;
  page: string;
  /**
   * Only inside this element.
   */
  target?: Target | null;
}

export interface TreeExtractResult {
  forms?: ExtractedForm[];
  /**
   * Shown images at least 32 px across with an http(s) address, in page order.
   */
  images?: ExtractedImage[];
  /**
   * Parsed `application/ld+json` blocks (unparseable ones left out).
   */
  jsonld?: unknown[];
  lists?: ExtractedList[];
  /**
   * Title, description, canonical URL, language, Open Graph / Twitter tags.
   */
  meta?: Record<string, string>;
  state?: StateToken;
  tables?: ExtractedTable[];
}

export interface TreeReadParams {
  /**
   * Only the parts of the content that have these words (case-insensitive, a plural finds the singular, link
   * targets don't count): paragraphs, list items, table rows under their header row, definitions with their
   * term, each under its nearest heading; a heading that has them brings its section, first. No part with
   * every word: the parts with the most of them. Nothing in Markdown's main content: the lines of the whole
   * visible text that have them. `max_bytes` applies to what is found.
   */
  find?: string | null;
  /**
   * `text`: all the page shows. `markdown`: its main content, with headings, lists, tables, links and pictures, and
   * formulas as TeX.
   */
  format?: ReadFormat;
  /**
   * Inline up to this many bytes; larger content comes back as a blob.
   */
  max_bytes?: number | null;
  /**
   * As the page is now: no wait for a page that just loaded to finish filling itself in (see `still_changing`),
   * nor for one whose next document is still on its way (see `still_loading`).
   */
  now?: boolean;
  page: string;
  /**
   * A read for the client's own purposes, not an answer its agent is given: the user, shown what an agent was told
   * of a page, isn't shown it.
   */
  peek?: boolean;
}

export interface TreeReadResult {
  blob?: BlobRef | null;
  /**
   * The check (a CAPTCHA, a one-time code) that stands in the page's place. Not one on a page that can be read (a
   * widget under a form): `tree.view` has those.
   */
  challenge?: Challenge | null;
  /**
   * Markdown: the modal dialog open over the page, by its name. It isn't in `text`; `tree.view` has its elements.
   */
  dialog?: string | null;
  /**
   * The type of a document that shows no text because it isn't a web page (`image/png`: a picture's own address).
   */
  document?: string | null;
  /**
   * With `find`: what was found.
   */
  found?: ReadFound | null;
  /**
   * The page shows no text (`text` has its title at most).
   */
  no_text?: boolean;
  /**
   * Where the rest is: the `##` / `###` headings after the cut (Markdown cut by `max_bytes`, no `find`), or the
   * page's headings when `find` found nothing. About 600 bytes at most, ending with `…` when there are more.
   */
  outline?: string[];
  /**
   * Markdown: the main content is less than a third of the text the page shows outside its menus, which is about
   * this many characters: the rest stands in a form or a notice, and `format: text` has it.
   */
  shows?: number | null;
  state: StateToken;
  /**
   * The HTTP status the site answered the page with, when that is an error (400 and above).
   */
  status?: number | null;
  /**
   * The page had just loaded and was still changing when the look's wait (1.5 s at most) ended: parts may still
   * be filling in; look again for them (or give the site a `ready` note).
   */
  still_changing?: boolean;
  /**
   * What the page was still waiting for when the look ended (it waited 10 s at most): its next document (what the
   * look shows is then the one before, or nothing), its content to show, or, for a `find` without a match, the rest
   * of its files. Look again in a few seconds.
   */
  still_loading?: string | null;
  /**
   * The content (with `find`: what was found), or its first `max_bytes` when `blob` is set.
   */
  text: string;
  /**
   * Markdown: the page has no main content that could be told from its menus and frames, and `text` is its whole
   * visible text, plain, under its title.
   */
  whole_text?: boolean;
}

export interface TreeSendsResult {
  held?: HeldSend | null;
}

export interface TreeViewParams {
  /**
   * Byte budget for the node list (default 12 000; 0 = no limit). Nodes in the viewport are kept first, then the
   * nearest ones; `truncated` says whether any were left out.
   */
  budget_bytes?: number | null;
  /**
   * Only the elements with these words (case-insensitive, a plural finds the singular) in their name, value,
   * description, form, region or nearest heading: a heading's name gives its section's elements. When five items
   * (rows, posts) or fewer have the words, in an element or in their own text, each comes whole with up to eight
   * of its elements (a row's buttons beside the title that matched). Within the budget as usual; never a delta,
   * and not the base of the next one (it's a part of the page).
   */
  find?: string | null;
  /**
   * Each element's `key` too, where the page gives it one: for finding the same element again once the page has
   * changed (a script does), not for a model to read.
   */
  keys?: boolean;
  /**
   * As the page is now: no wait for a page that just loaded to finish filling itself in (see `still_changing`),
   * nor for one whose next document is still on its way (see `still_loading`).
   */
  now?: boolean;
  page: string;
  /**
   * A look that isn't the caller's view: the base for the next `since` stays the previous view (a client
   * checking the page for its own purposes doesn't take a change away from what the agent sees next).
   */
  peek?: boolean;
  /**
   * The `state` of the caller's previous view of this page: if it is still the latest one the server sent,
   * the result carries only the changes (`delta`) instead of all nodes.
   */
  since?: StateToken | null;
}

export interface TreeViewResult {
  /**
   * A CAPTCHA or 2FA check found on the page.
   */
  challenge?: Challenge | null;
  /**
   * Changes since the view named by `since`; apply with [`crate::delta::apply`].
   */
  delta?: TreeDelta | null;
  /**
   * The type of a document that has nothing in it to act on and isn't a web page (`application/pdf`, `text/xml`, a
   * picture's): `tree.read` gives what it says.
   */
  document?: string | null;
  /**
   * When `truncated`: forms among the elements left out (a text field and a button, outside the page's header,
   * footer, navigation or search), at most two, with their fields and button: a form far down can be acted on
   * without a search.
   */
  forms_beyond?: FormBeyond[];
  /**
   * When `truncated`: where elements were left out between kept ones (a list laid out in columns keeps the next
   * column's top items, on screen, over the first column's lower ones): before which node, and how many.
   */
  gaps?: ViewGap[];
  /**
   * Section headings the nodes sit under (`Node.heading` indexes into this).
   */
  headings?: string[];
  /**
   * All nodes, unless `delta` is set (then empty).
   */
  nodes: Node[];
  /**
   * The caller's notes that match this page (so it doesn't have to ask).
   */
  notes?: Note[];
  /**
   * When `truncated`: the headings the elements left out sit under, in page order (about 600 bytes at most,
   * ending with `…` when there are more): where they are, for a `find`.
   */
  outline?: string[];
  state: StateToken;
  /**
   * The HTTP status the site answered the page with, when that is an error (400 and above).
   */
  status?: number | null;
  /**
   * The page had just loaded and was still changing when the look's wait (1.5 s at most) ended: parts may still
   * be filling in; look again for them (or give the site a `ready` note).
   */
  still_changing?: boolean;
  /**
   * What the page was still waiting for when the look ended (it waited 10 s at most): its next document (what the
   * look shows is then the one before, or nothing), its content to show, or, for a `find` without a match, the rest
   * of its files. Look again in a few seconds.
   */
  still_loading?: string | null;
  truncated: boolean;
  /**
   * `[width, height, scroll_x, scroll_y]` in CSS pixels.
   */
  viewport?: number[];
}

export interface Until {
  contains: string;
  field: string;
}

/**
 * Elements a view left out (past its byte budget) right before one it kept.
 */
export interface ViewGap {
  before: NodeRef;
  left_out: number;
}

export interface WaitResult {
  /**
   * What came only after the page was handed over as ready: save this note (`notes.add`) and later loads of
   * such pages wait for it themselves (a site ready hook).
   */
  ready_hook?: NoteSpec | null;
  state: StateToken;
  waited_ms: number;
}

export interface WaitSelectorParams {
  gone?: boolean;
  page: string;
  selector: string;
  timeout_ms?: number | null;
}

export interface WaitTextParams {
  gone?: boolean;
  page: string;
  text: string;
  /**
   * Default 10 000, max 60 000; past it the call fails with `timeout`.
   */
  timeout_ms?: number | null;
}

/**
 * A saved workflow.
 */
export interface Workflow {
  /**
   * Milliseconds since the epoch.
   */
  created: number;
  description?: string;
  divergences?: number;
  /**
   * Checks of each item's result in a spawned run, in plain JavaScript:
   * `expect(res.result.price !== undefined, "skip")`. `res` holds the item's `result`, its `params`, and `steps`
   * (each page or data request: `kind`, `url`, `status`, `title`). A failed check takes its action: `skip`
   * hands the item back, `pause` waits for the caller, `cancel` stops the run. Only `res` and `expect` are there:
   * no browser, no requests, a 1 s limit; a check that throws pauses the run.
   */
  expect?: string | null;
  /**
   * How long the agent took to do the task by hand before `workflow.learn` (its first action to the call).
   */
  learn_ms?: number | null;
  /**
   * The task, e.g. `quote-profile-post`: letters, digits, `-` and `_`. Saving the same name again makes a new
   * version.
   */
  name: string;
  /**
   * Parameter names the caller passes to `workflow.run`.
   */
  params?: string[];
  runs?: number;
  /**
   * Time the finished runs saved against `learn_ms`, summed.
   */
  saved_ms?: number;
  /**
   * Where it applies (as for notes); `workflow.list` with a URL finds it there.
   */
  scope: NoteScope;
  steps: Step[];
  /**
   * Runs in a row that diverged; [`SET_ASIDE`] or more sets the version aside.
   */
  streak?: number;
  version: number;
}

/**
 * A saved workflow as `workflow.list` shows it.
 */
export interface WorkflowInfo {
  created: number;
  description?: string;
  divergences: number;
  /**
   * The learning run by hand, and what the finished runs saved against it (see [`Workflow::saved_ms`]).
   */
  learn_ms?: number | null;
  name: string;
  params?: string[];
  runs: number;
  saved_ms?: number;
  scope: NoteScope;
  /**
   * This version diverged [`SET_ASIDE`] times in a row: runs use an earlier one (`version_in_use`).
   */
  set_aside?: boolean;
  /**
   * It has steps that change something outside the page: a run asks before them.
   */
  side_effects: boolean;
  version: number;
  /**
   * The version new runs use, when it isn't this one.
   */
  version_in_use?: number | null;
  /**
   * From `workflow.save`: what the workflow doesn't check (see [`advice`]).
   */
  warnings?: string[];
}

export interface WorkflowLearnParams {
  /**
   * Repair: the workflow whose last run diverged on this page. The draft keeps its steps before the one that
   * diverged and puts what you did by hand since in its place.
   */
  base?: string | null;
  /**
   * Values read on the page and used (the post looked for, a result picked): the data source is the response
   * and the list that hold them. Busy pages list many things; this settles which.
   */
  examples?: string[];
  /**
   * The values that went into this run (`user` → `alice`): they become `{user}` in the draft.
   */
  inputs?: Record<string, string>;
  name: string;
  /**
   * The caller's page the task ran on.
   */
  page: string;
}

export interface WorkflowLearnResult {
  /**
   * Against the saved workflow of that name, if any: `- removed` / `+ added` steps.
   */
  changes?: string[];
  draft: WorkflowSpec;
  /**
   * What was found and what the caller should check or add.
   */
  notes: string[];
  /**
   * The draft as one line per step, to review before saving.
   */
  steps?: string[];
}

export interface WorkflowListParams {
  url?: string | null;
}

export interface WorkflowListResult {
  workflows: WorkflowInfo[];
}

export interface WorkflowMarkParams {
  /**
   * The step finished (marked again after it ran): without this mark, a crash or an error in it leaves its outcome
   * unknown (`unknown_outcome`).
   */
  done?: boolean;
  run: string;
  step: number;
}

export interface WorkflowNameParams {
  name: string;
}

export interface WorkflowRunParams {
  /**
   * Run steps marked `side_effect` without stopping before them.
   */
  allow_side_effects?: boolean;
  /**
   * The answer to the `input` step it paused on.
   */
  answer?: unknown;
  /**
   * After an `unknown_outcome`: the caller checked and that step's effect is there (the order is in the list),
   * so the run goes on after it. Without it the run stops there again; a step is never run a second time.
   */
  it_happened?: boolean;
  name: string;
  params?: Record<string, unknown>;
  /**
   * The `state` a paused run returned.
   */
  resume?: RunState | null;
  /**
   * Default 120 000.
   */
  timeout_ms?: number | null;
}

export interface WorkflowRunRef {
  run: string;
}

export interface WorkflowSpawnResult {
  /**
   * Items it will run: the caller's own first, then the rest.
   */
  items: number;
  /**
   * The spawned run: for `workflow.status`, `workflow.cancel`, `workflow.resume`.
   */
  run: string;
}

/**
 * What an agent saves.
 */
export interface WorkflowSpec {
  description?: string;
  /**
   * Checks of each item's result in a spawned run, in plain JavaScript:
   * `expect(res.result.price !== undefined, "skip")`. `res` holds the item's `result`, its `params`, and `steps`
   * (each page or data request: `kind`, `url`, `status`, `title`). A failed check takes its action: `skip`
   * hands the item back, `pause` waits for the caller, `cancel` stops the run. Only `res` and `expect` are there:
   * no browser, no requests, a 1 s limit; a check that throws pauses the run.
   */
  expect?: string | null;
  /**
   * The task, e.g. `quote-profile-post`: letters, digits, `-` and `_`. Saving the same name again makes a new
   * version.
   */
  name: string;
  /**
   * Parameter names the caller passes to `workflow.run`.
   */
  params?: string[];
  /**
   * Where it applies (as for notes); `workflow.list` with a URL finds it there.
   */
  scope: NoteScope;
  steps: Step[];
}

export interface WorkflowStatusParams {
  /**
   * Only items that changed after this (from an earlier answer).
   */
  cursor?: number | null;
  run: string;
  /**
   * Wait up to this long for the run to stop running (most 60 000).
   */
  wait_ms?: number | null;
}

/**
 * A WebSocket's traffic after the handshake.
 */
export interface WsStats {
  open: boolean;
  received_bytes: number;
  received_frames: number;
  sent_bytes: number;
  sent_frames: number;
}

/** Each method's params and result. */
export interface Methods {
  /**
   * Sets a checkbox / radio / switch to `checked` with a trusted click (no-op if it already is).
   */
  "act.check": { params: ActCheckParams; result: ActionResult };
  "act.click": { params: ActTargetParams; result: ActionResult };
  /**
   * Copies an image to the caller's own clipboard (never the user's): the image an element shows, or one at a URL. The file is kept in the caller's folder; `act.paste` puts it into a page.
   */
  "act.copy_image": { params: ActCopyImageParams; result: ActCopyImageResult };
  "act.dblclick": { params: ActTargetParams; result: ActionResult };
  /**
   * Drags `target` onto `to`: a press on the target, the pointer's way to `to` with the button held, a release (a slider, a sortable list, a canvas). For a draggable element, a link, a picture or selected text, the drag the page starts is run by the browser, not the system (whose drag follows the user's real pointer): the page gets a person's drag events. From script (`trusted:false`) only while the user's own button is down, or where the page started no drag.
   */
  "act.drag": { params: ActDragParams; result: ActionResult };
  "act.fill": { params: ActFillParams; result: ActionResult };
  /**
   * Types a saved sign-in's username or password into a field, on a page of that site or in a frame of it (a sign-in frame another site's page holds). The caller never sees the password; the first use per site asks the user (GUI) or needs `pw credential grant` (headless).
   */
  "act.fill_credential": { params: ActFillCredentialParams; result: ActionResult };
  /**
   * Fills several fields of a form as one action: text typed with trusted key events (replacing what a field holds), `<select>` options by label or value, checkboxes / radios / switches set. The page settles once, at the end, and one effect report covers it. A field that appears only after an earlier one is filled (a city list after the country) is waited for once. Fails at the first field that can't be filled, saying which (`data.field`) and how many were (`data.filled`).
   */
  "act.fill_form": { params: ActFillFormParams; result: ActionResult };
  /**
   * Asks the user to type the value for `target` (a password, a one-time code…) in the browser; the browser fills it in. The value never reaches the caller, the journal or the logs. `forbidden` if the user declines, `timeout` if they don't answer.
   */
  "act.fill_secret": { params: ActFillSecretParams; result: ActionResult };
  "act.focus": { params: ActTargetParams; result: ActionResult };
  /**
   * Moves the pointer over the target: the page gets its moves, and its `:hover` rules apply. Where the page can't take pointer moves (the user watches the tab while another app is in front), the events come from script (`trusted:false`).
   */
  "act.hover": { params: ActTargetParams; result: ActionResult };
  /**
   * Pastes what the caller last copied (`act.copy_image`) into an element, or the focused one: a file input takes it, anything else gets a paste event (then a drop).
   */
  "act.paste": { params: ActPasteParams; result: ActionResult };
  /**
   * Presses one key or chord (`Enter`, `Shift+Tab`, `Meta+a`).
   */
  "act.press": { params: ActPressParams; result: ActionResult };
  /**
   * Scrolls the target into view by the wheel (the page, then the box it is in, a frame of another site's document); or, with `dx` / `dy` (CSS pixels), turns the wheel by that distance over the page, or over the target when one is given (a list inside the page scrolls), as far as the page goes and 6,000 px at most (the answer says how far it went). `trusted:false` where the wheel couldn't take it all the way and the rest was scrolled from script.
   */
  "act.scroll": { params: ActScrollParams; result: ActionResult };
  /**
   * Picks an option of a `<select>` by value or visible label. A pop-up list is pressed with the pointer and its menu answered by the browser without being shown, after a hand's moment over it: the list's own `input` and `change`, no key, nothing on the user's screen. A list shown open (`size` above one, `multiple`): a click on the option's row, after the list turned under the wheel to show it (the option becomes its only choice).
   */
  "act.select": { params: ActSelectParams; result: ActionResult };
  /**
   * Types text with trusted key events into the target (or the focused element).
   */
  "act.type": { params: ActTypeParams; result: ActionResult };
  /**
   * Clicks a file input (or a control that opens a file chooser) and answers the chooser with `files` (absolute paths; empty = cancel).
   */
  "act.upload": { params: ActUploadParams; result: ActionResult };
  /**
   * The check on `page` is over (solved or given up): the handler's access ends, the page's agent goes on.
   */
  "challenge.done": { params: ChallengeDoneParams; result: Empty };
  /**
   * Become (or stop being) the profile's challenge handler: CAPTCHA and 2FA checks found on agents' pages are handed to it (`challenge.detected` event and access to the page) until it calls `challenge.done`.
   */
  "challenge.handle": { params: ChallengeHandleParams; result: Empty };
  /**
   * Open checks on pages the caller owns or handles.
   */
  "challenge.list": { params: Empty; result: ChallengeListResult };
  /**
   * Saves a sign-in for a site: into the caller's own vault (only it sees it, and using it needs no grant), or, with `shared`, into the agents' shared one (using it needs the user's leave per agent and site). The password is sealed with the profile's key, kept in the macOS Keychain. Whether the user is asked is their setting (`own-sign-ins`, `shared-sign-ins`).
   */
  "credential.add": { params: CredentialAddParams; result: Empty };
  /**
   * Saved sign-ins the caller sees (sites and usernames, never passwords): its own, the agents' shared ones, and the user's shared passwords where it may use them; each with its vault and whether the caller may use it.
   */
  "credential.list": { params: Empty; result: CredentialListResult };
  /**
   * Removes a sign-in from the caller's own vault, or, with `shared`, from the agents' shared one. Whether the user is asked is their setting.
   */
  "credential.remove": { params: CredentialRemoveParams; result: Empty };
  /**
   * Events from the caller's pages after `since`; waits up to `timeout_ms` for the first one (long poll).
   */
  "events.poll": { params: EventsPollParams; result: EventsPollResult };
  /**
   * Pushes the caller's events on this connection as they happen (`event` notifications) until `events.unsubscribe` or the connection closes. A subscriber that falls behind never slows the browser: it gets `events.lagged` and catches up from the journal.
   */
  "events.subscribe": { params: EventsSubscribeParams; result: EventsSubscribeResult };
  "events.unsubscribe": { params: SubscriptionRef; result: Empty };
  /**
   * Writes text into a new file in the caller's own folder: what a script has collected needn't go through its answer (`browser.save` in a script).
   */
  "file.save": { params: FileSaveParams; result: FileSaveResult };
  /**
   * Version and capability negotiation; must be the first call on a connection.
   */
  "hello": { params: HelloParams; result: HelloResult };
  /**
   * How the engine host is doing: main-thread stalls, memory, uptime.
   */
  "host.health": { params: Empty; result: HostHealthResult };
  /**
   * What the caller did on one of its pages, as a test that does it again: a script for `script.run` or a pytest test. Elements are found by role and name, typed text is a parameter.
   */
  "journal.export": { params: JournalExportParams; result: JournalExportResult };
  /**
   * Adds the caller's own note to its journal (kind `agent.note`): what it was asked, what it answered. Its claim, kept apart from what the browser recorded.
   */
  "journal.note": { params: JournalNoteParams; result: Empty };
  /**
   * The caller's journal: what happened in its pages, every action it took and every request of its own that may change something at a site, durable across restarts. An entry says whether the user was asked and what they said (`asked`: `yes`, `no` or `nothing`), and whether something went out that can't be taken back (`sends`).
   */
  "journal.query": { params: JournalQueryParams; result: JournalQueryResult };
  /**
   * Reloads one of the caller's pages and records its traffic again: the session then knows the page's cookies and tokens again (after a restart). For a host the proxy only tunnels, the requests are read from inside the browser (needs `contents` on), and the page stays watched afterwards (`net.watch`).
   */
  "net.capture": { params: NetCaptureParams; result: NetCaptureResult };
  /**
   * Reads, or changes, what the proxy records. Turning `decrypt` on in the user's browser asks the user first (`forbidden` if they decline).
   */
  "net.config": { params: NetConfigParams; result: NetConfigResult };
  /**
   * Sends a request from one of the caller's pages, through the engine itself (its TLS, its cookies for the site), with the template's placeholders filled in. Subject to the page's CORS rules.
   */
  "net.fetch": { params: NetFetchParams; result: NetFetchResult };
  /**
   * One request with headers and bodies.
   */
  "net.get": { params: NetGetParams; result: Exchange };
  /**
   * Adds an interception rule; it applies to requests the caller may see (`net.list`).
   */
  "net.intercept": { params: Rule; result: RuleInfo };
  /**
   * Requests the session's proxy saw, newest last. Agents see those of their own pages; in a headless session, all of the session's.
   */
  "net.list": { params: NetListParams; result: NetListResult };
  /**
   * Sends a captured request again (optionally changed) and waits for the response (Repeater).
   */
  "net.replay": { params: NetReplayParams; result: Exchange };
  /**
   * Lets a held request go on (optionally changed), drops it, or answers it with a mock response.
   */
  "net.resolve": { params: NetResolveParams; result: Empty };
  /**
   * The caller's interception rules.
   */
  "net.rules": { params: Empty; result: NetRulesResult };
  /**
   * Downloads a URL with one of the caller's pages' session (its cookies, no CORS) into the caller's own folder, for `act.upload` or to hand on: an image found on a page, a document.
   */
  "net.save": { params: NetSaveParams; result: NetSaveResult };
  /**
   * Sends a new request through the session and waits for the response (a workflow's data step).
   */
  "net.send": { params: NetSendParams; result: Exchange };
  "net.unintercept": { params: NetIdParams; result: Empty };
  /**
   * Starts or stops reading, from inside the browser, the requests one of the caller's own pages makes from now on (after a press, while typing) on hosts the proxy only tunnels, without decryption: they appear in `net.list` and in an action's `requests`. Needs `contents` on. A watch ends when its page closes, after 5 minutes in which the caller hasn't looked at the page's requests, or when the caller's last connection closes; at most 3 pages are watched at a time.
   */
  "net.watch": { params: NetWatchParams; result: NetWatchResult };
  "notes.add": { params: NoteSpecParams; result: Note };
  "notes.delete": { params: NoteIdParams; result: Empty };
  /**
   * The caller's notes matching a page (or all of them without `page`). Agents only ever see their own notes.
   */
  "notes.list": { params: NotesListParams; result: NotesListResult };
  "notes.update": { params: NoteUpdateParams; result: Note };
  /**
   * Asks the user to let the caller work in the tab they are looking at (their sign-ins, their page) for a while. Allowed: the page (still the user's; it can't be closed), usable until the time runs out or the user revokes it, and paused whenever the user looks at it. `forbidden` if they decline, `timeout` if no answer.
   */
  "page.access_request": { params: AccessRequestParams; result: PageInfo };
  /**
   * Asks the user to do something in one of the caller's own tabs that only they can (a security check, a sign-in, a choice), with a short `reason` they read. They see it on whatever tab they are on, take the tab over, do it and give it back: then this returns. `forbidden` if they decline (or no one can be asked here), `not_found` if the tab closes, `timeout` if they haven't finished within `timeout_ms`: the request stays two more minutes, and calling again with the same page keeps waiting on it.
   */
  "page.ask_help": { params: AskHelpParams; result: Empty };
  /**
   * Wakes one of the caller's sleeping pages now (no-op if it is awake) and waits until it loaded again.
   */
  "page.awake": { params: PageRef; result: PageAwakeResult };
  /**
   * Back, forward and reload: `nav_failed` with the reason if the load fails before its page comes (the page keeps what it showed).
   */
  "page.back": { params: PageRef; result: NavResult };
  "page.close": { params: PageRef; result: Empty };
  /**
   * Answers the JS dialog (`alert` / `confirm` / `prompt`) the page is waiting on (see `dialog.open` events).
   */
  "page.dialog": { params: DialogParams; result: Empty };
  /**
   * Asks the user for a copy of the tab they are looking at (same history and sign-ins). Waits for their answer: the new page (owned by the caller), `forbidden` if they decline, `timeout` if they don't answer.
   */
  "page.fork_request": { params: ForkRequestParams; result: PageInfo };
  "page.forward": { params: PageRef; result: NavResult };
  "page.list": { params: PageListParams; result: PageListResult };
  /**
   * Sends the page to a URL or search text. A load that fails before its page comes answers `nav_failed` with the reason; a network hiccup is tried once more first.
   */
  "page.navigate": { params: PageNavigateParams; result: NavResult };
  /**
   * Observe mode for one of the caller's pages: hooks in the page's own world report its requests, listeners, history and storage as `page.observed` events, from the next load on (the page is reloaded). Off by default: the hooks can be noticed by the page.
   */
  "page.observe": { params: PageObserveParams; result: Empty };
  /**
   * Opens a background tab for the caller (a URL or search text, or a blank one). An agent's tab sleeps once the agent hasn't called on it for `sleep_after` seconds (default 600; see `page.sleep_after`). A load that fails before its page comes answers `nav_failed` with the reason (and the tab goes); a network hiccup is tried once more first.
   */
  "page.open": { params: PageOpenParams; result: PageInfo };
  "page.reload": { params: PageRef; result: NavResult };
  /**
   * The visible viewport as an image (for checks a text view can't answer: layout, charts, captchas).
   */
  "page.screenshot": { params: ScreenshotParams; result: ScreenshotResult };
  /**
   * How long one of the caller's own tabs may go without a call before it sleeps: its engine view and process are released, its history and URL kept. `secs: null` (or absent): never on a timer. Any call on a sleeping page wakes it first (the page loads again from its history: scroll, form input and media position are lost), and that call's result carries `woke: true, state_lost: true`. Never asleep: a tab the user is looking at, playing media, using the camera / microphone / screen, showing a dialog, or with an open challenge. Under memory pressure agents' tabs sleep first, the user's only after them. `page.slept` and `page.woke` events say when it happens. A page that can't load again when woken (its site is unreachable) answers the call with `nav_failed` and sleeps on as it was (`page.slept`, reason `load_failed`): the next call tries again. A call that takes it elsewhere (`page.navigate`, back, forward, reload) goes through.
   */
  "page.sleep_after": { params: PageSleepAfterParams; result: Empty };
  /**
   * Resource policy: what agents' tabs don't load (`image`, `font`, `media`, `tracker`), for speed and memory. Applies to every agent tab, open or not yet; never to the user's. No `kinds`: read it.
   */
  "resources.block": { params: ResourcesBlockParams; result: ResourcesBlockResult };
  /**
   * Stops a running script of the caller.
   */
  "script.cancel": { params: ScriptRef; result: Empty };
  /**
   * Runs a JavaScript program as the caller, in a sandboxed worker (no files, network or processes): it drives the caller's pages through the same methods (`browser.open`, `page.find`, `page.click`, …; see the scripting guide) and returns what it passes to `result()`. Stops at the first uncaught error (`script_failed`).
   */
  "script.run": { params: ScriptRunParams; result: ScriptRunResult };
  /**
   * Turns this connection into one with the session's host (started if needed): every later message goes to it, starting with `hello`.
   */
  "session.attach": { params: SessionRef; result: SessionInfo };
  /**
   * Stops the session's host; its data stays.
   */
  "session.close": { params: SessionRef; result: Empty };
  /**
   * Daemon (`purowserd`): a new session (its own profile and headless engine host).
   */
  "session.create": { params: SessionCreateParams; result: SessionInfo };
  "session.delete": { params: SessionRef; result: Empty };
  /**
   * (On a session's host.) The session's site data as an encrypted blob, to carry it to another machine: cookies (HttpOnly included), and localStorage and IndexedDB of every origin opened in it. In the user's browser this asks the user first.
   */
  "session.export": { params: SessionExportParams; result: SessionExportResult };
  /**
   * (On a session's host.) Brings an exported blob's site data into this session (same-named IndexedDB databases are replaced). In the user's browser this asks the user first.
   */
  "session.import": { params: SessionImportParams; result: SessionDataCounts };
  "session.list": { params: Empty; result: SessionListResult };
  /**
   * Starts the session's host if it isn't running.
   */
  "session.open": { params: SessionRef; result: SessionInfo };
  /**
   * One element's role and name, without a whole tree: what a client checks about the element it is about to act on.
   */
  "tree.describe": { params: TreeDescribeParams; result: TreeDescribeResult };
  /**
   * Structured data from the page (or inside `target`): tables, lists, forms with their fields, JSON-LD and page metadata. Password values are never returned.
   */
  "tree.extract": { params: TreeExtractParams; result: TreeExtractResult };
  /**
   * The page as text or Markdown (reading mode).
   */
  "tree.read": { params: TreeReadParams; result: TreeReadResult };
  /**
   * What sending the form `target` (a field) belongs to would send, by the rule that holds a send for `confirm`: its button and its fields as they would go (never the key that lets it go: only the held action's own answer carries that). No `held`: the field is in no form, or the form doesn't send anything that can't be taken back.
   */
  "tree.sends": { params: TreeDescribeParams; result: TreeSendsResult };
  /**
   * The interactive semantic tree (refs for `act.*`).
   */
  "tree.view": { params: TreeViewParams; result: TreeViewResult };
  /**
   * Waits until an element matching `selector` exists (or, with `gone`, none does), in the page or in a frame of another site in it.
   */
  "wait.selector": { params: WaitSelectorParams; result: WaitResult };
  /**
   * Waits until the page's visible text contains `text` (or, with `gone`, no longer does). The text of a frame of another site in the page counts too.
   */
  "wait.text": { params: WaitTextParams; result: WaitResult };
  /**
   * Stops a spawned run: no new items, the running ones stop, their tabs close; finished items stay.
   */
  "workflow.cancel": { params: WorkflowRunRef; result: BatchStatus };
  "workflow.delete": { params: WorkflowNameParams; result: Empty };
  "workflow.get": { params: WorkflowNameParams; result: Workflow };
  /**
   * Drafts a workflow from what the caller just did on a page: where its data came from (the page's own JSON request, found in the network history) as a `data` step, or a `read` step. Not saved: the caller finishes the draft (choices, stop conditions, actions) and saves it.
   */
  "workflow.learn": { params: WorkflowLearnParams; result: WorkflowLearnResult };
  /**
   * The caller's workflows, those for `url` when given.
   */
  "workflow.list": { params: WorkflowListParams; result: WorkflowListResult };
  /**
   * Used by the workflow runner: step `step` of run `run` (a side effect) is about to be done. Recorded on disk first, so it never runs twice, even after a crash.
   */
  "workflow.mark": { params: WorkflowMarkParams; result: Empty };
  /**
   * Goes on with a spawned run that paused, waits for input, was interrupted by a restart, or stopped at an item that diverged or failed (that item is handed back, `skipped`).
   */
  "workflow.resume": { params: WorkflowRunRef; result: BatchStatus };
  /**
   * Runs a workflow (or resumes a paused run): done, needs input, or diverged.
   */
  "workflow.run": { params: WorkflowRunParams; result: RunOutcome };
  /**
   * Saves a workflow (a new version when the name exists); private to the caller.
   */
  "workflow.save": { params: WorkflowSpec; result: WorkflowInfo };
  /**
   * Hands the remaining items of a task to the browser: a workflow (a draft or a saved one) runs for each in the background, a few tabs at a time, while the caller goes on. Read-only steps only. The items the caller did by hand (`done`) run first and must give the same results.
   */
  "workflow.spawn": { params: SpawnParams; result: WorkflowSpawnResult };
  /**
   * A spawned run's state and its items that changed since `cursor`; with `wait_ms`, waits for the run to stop running (done, diverged, failed, needs input, paused, cancelled).
   */
  "workflow.status": { params: WorkflowStatusParams; result: BatchStatus };
}

export type MethodName = keyof Methods;

/** Error kinds and their JSON-RPC codes. */
export const ERROR_CODES = {
  challenge_pending: -32013,
  engine_crashed: -32009,
  forbidden: -32001,
  invalid_request: -32600,
  limit_exceeded: -32010,
  nav_failed: -32008,
  needs_confirmation: -32014,
  not_actionable: -32006,
  paused_by_user: -32002,
  ref_not_found: -32004,
  ref_stale: -32005,
  script_failed: -32012,
  session_locked: -32011,
  stale_state: -32003,
  timeout: -32007,
  unresponsive: -32015,
  unsupported: -32601,
} as const;

export type ErrorKindName = keyof typeof ERROR_CODES;
