# Protocol reference

Generated from the Rust types (`cargo xtask schema`), with `schema/protocol.json`; don't edit by hand. Protocol 0.1. JSON-RPC 2.0, one message per line, over the browser's control socket (or a session of `purowserd`). Documentation: <https://purowser.com/docs/>.

## Errors

| Kind | Code |
|---|---|
| `challenge_pending` | -32013 |
| `engine_crashed` | -32009 |
| `forbidden` | -32001 |
| `invalid_request` | -32600 |
| `limit_exceeded` | -32010 |
| `nav_failed` | -32008 |
| `needs_confirmation` | -32014 |
| `not_actionable` | -32006 |
| `paused_by_user` | -32002 |
| `ref_not_found` | -32004 |
| `ref_stale` | -32005 |
| `script_failed` | -32012 |
| `session_locked` | -32011 |
| `stale_state` | -32003 |
| `timeout` | -32007 |
| `unresponsive` | -32015 |
| `unsupported` | -32601 |

Every error's `data` has its `kind` and, by kind, details (`reason`, `page`, `capability`, …).

## Methods

### act

#### `act.check`

Sets a checkbox / radio / switch to `checked` with a trusted click (no-op if it already is).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `checked` | boolean |  |  |
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` | yes |  |

Result: `ActionResult`

#### `act.click`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `confirm` | string |  | For a click on a button that sends, posts, buys or deletes: the key a `needs_confirmation` answer gave, after checking what would go out. Without it (or with a key for other contents) the click is held. |
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` | yes |  |

Result: `ActionResult`

#### `act.copy_image`

Copies an image to the caller's own clipboard (never the user's): the image an element shows, or one at a URL. The file is kept in the caller's folder; `act.paste` puts it into a page.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` |  | The image (or an element with one inside); or give `url`. |
| `url` | string |  | An image's address, downloaded with the page's session. |

Result: `ActCopyImageResult`

#### `act.dblclick`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `confirm` | string |  | For a click on a button that sends, posts, buys or deletes: the key a `needs_confirmation` answer gave, after checking what would go out. Without it (or with a key for other contents) the click is held. |
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` | yes |  |

Result: `ActionResult`

#### `act.drag`

Drags `target` onto `to`: a press on the target, the pointer's way to `to` with the button held, a release (a slider, a sortable list, a canvas). For a draggable element, a link, a picture or selected text, the drag the page starts is run by the browser, not the system (whose drag follows the user's real pointer): the page gets a person's drag events. From script (`trusted:false`) only while the user's own button is down, or where the page started no drag.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` | yes |  |
| `to` | `Target` | yes |  |

Result: `ActionResult`

#### `act.fill`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` | yes |  |
| `value` | string | yes |  |

Result: `ActionResult`

#### `act.fill_credential`

Types a saved sign-in's username or password into a field, on a page of that site or in a frame of it (a sign-in frame another site's page holds). The caller never sees the password; the first use per site asks the user (GUI) or needs `pw credential grant` (headless).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `field` | `CredentialField` | yes |  |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `site` | string |  | Default: the site of the field's document (the page's, or the frame's it is in). |
| `target` | `Target` | yes |  |
| `timeout_ms` | integer |  | How long to wait for the user's leave, the first time (default and max 120 000). |
| `username` | string |  | Which saved sign-in, when the site has several. |

Result: `ActionResult`

#### `act.fill_form`

Fills several fields of a form as one action: text typed with trusted key events (replacing what a field holds), `<select>` options by label or value, checkboxes / radios / switches set. The page settles once, at the end, and one effect report covers it. A field that appears only after an earlier one is filled (a city list after the country) is waited for once. Fails at the first field that can't be filled, saying which (`data.field`) and how many were (`data.filled`).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `fields` | [`FormField`] | yes | In the order they are filled. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |

Result: `ActionResult`

#### `act.fill_secret`

Asks the user to type the value for `target` (a password, a one-time code…) in the browser; the browser fills it in. The value never reaches the caller, the journal or the logs. `forbidden` if the user declines, `timeout` if they don't answer.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` | yes |  |
| `timeout_ms` | integer |  | How long to wait for the user (default and max 300 000). |

Result: `ActionResult`

#### `act.focus`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `confirm` | string |  | For a click on a button that sends, posts, buys or deletes: the key a `needs_confirmation` answer gave, after checking what would go out. Without it (or with a key for other contents) the click is held. |
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` | yes |  |

Result: `ActionResult`

#### `act.hover`

Moves the pointer over the target: the page gets its moves, and its `:hover` rules apply. Where the page can't take pointer moves (the user watches the tab while another app is in front), the events come from script (`trusted:false`).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `confirm` | string |  | For a click on a button that sends, posts, buys or deletes: the key a `needs_confirmation` answer gave, after checking what would go out. Without it (or with a key for other contents) the click is held. |
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` | yes |  |

Result: `ActionResult`

#### `act.paste`

Pastes what the caller last copied (`act.copy_image`) into an element, or the focused one: a file input takes it, anything else gets a paste event (then a drop).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `clipboard` | `ClipboardKind` |  | `agent` (default): the caller's own clipboard, given to the page as a paste event. `system`: through the Mac clipboard, a trusted paste every site takes; only when the user allows it (Purowser menu), else `forbidden`. What the user had on it is put back. |
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` |  | Where to paste; default the focused element. |

Result: `ActionResult`

#### `act.press`

Presses one key or chord (`Enter`, `Shift+Tab`, `Meta+a`).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `confirm` | string |  | For Enter in a field of a form that sends: the key a `needs_confirmation` answer gave (as `act.click`). |
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `key` | string | yes | Key name (`Enter`, `Tab`, `Escape`, `Backspace`, `Delete`, `ArrowUp`…, `Home`, `End`, `PageUp`, `PageDown`, `F1` to `F12`, `Space`, or one character), optionally with modifiers: `Shift+`, `Control+`, `Alt+`, `Meta+`. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` |  |  |

Result: `ActionResult`

#### `act.scroll`

Scrolls the target into view by the wheel (the page, then the box it is in, a frame of another site's document); or, with `dx` / `dy` (CSS pixels), turns the wheel by that distance over the page, or over the target when one is given (a list inside the page scrolls), as far as the page goes and 6,000 px at most (the answer says how far it went). `trusted:false` where the wheel couldn't take it all the way and the rest was scrolled from script.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `dx` | number |  |  |
| `dy` | number |  |  |
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` |  |  |

Result: `ActionResult`

#### `act.select`

Picks an option of a `<select>` by value or visible label. A pop-up list is pressed with the pointer and its menu answered by the browser without being shown, after a hand's moment over it: the list's own `input` and `change`, no key, nothing on the user's screen. A list shown open (`size` above one, `multiple`): a click on the option's row, after the list turned under the wheel to show it (the option becomes its only choice).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `label` | string |  | Option text as shown. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` | yes |  |
| `value` | string |  | Option `value`; or use `label`. |

Result: `ActionResult`

#### `act.type`

Types text with trusted key events into the target (or the focused element).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `clear` | boolean |  | Replace what the field holds: its content is selected and deleted with a real Backspace first. |
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` |  | Clicked first to focus it; omitted = type into whatever has focus. |
| `text` | string | yes |  |

Result: `ActionResult`

#### `act.upload`

Clicks a file input (or a control that opens a file chooser) and answers the chooser with `files` (absolute paths; empty = cancel).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `files` | [string] | yes |  |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `target` | `Target` | yes |  |

Result: `ActionResult`

### challenge

#### `challenge.done`

The check on `page` is over (solved or given up): the handler's access ends, the page's agent goes on.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `note` | string |  |  |
| `page` | string | yes |  |
| `solved` | boolean | yes | Whether the check was passed (the page's agent decides what to do either way). |

Result: `Empty`

#### `challenge.handle`

Become (or stop being) the profile's challenge handler: CAPTCHA and 2FA checks found on agents' pages are handed to it (`challenge.detected` event and access to the page) until it calls `challenge.done`.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `enabled` | boolean |  | `false` stops handling. |

Result: `Empty`

#### `challenge.list`

Open checks on pages the caller owns or handles.

Parameters: none.

Result: `ChallengeListResult`

### credential

#### `credential.add`

Saves a sign-in for a site: into the caller's own vault (only it sees it, and using it needs no grant), or, with `shared`, into the agents' shared one (using it needs the user's leave per agent and site). The password is sealed with the profile's key, kept in the macOS Keychain. Whether the user is asked is their setting (`own-sign-ins`, `shared-sign-ins`).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `password` | string | yes |  |
| `shared` | boolean |  | Into the agents' shared vault, which every agent sees (only with the user's yes), instead of your own. |
| `site` | string | yes | The site (`github.com`): its subdomains share it. |
| `username` | string | yes |  |

Result: `Empty`

#### `credential.list`

Saved sign-ins the caller sees (sites and usernames, never passwords): its own, the agents' shared ones, and the user's shared passwords where it may use them; each with its vault and whether the caller may use it.

Parameters: none.

Result: `CredentialListResult`

#### `credential.remove`

Removes a sign-in from the caller's own vault, or, with `shared`, from the agents' shared one. Whether the user is asked is their setting.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `shared` | boolean |  | From the agents' shared vault (only with the user's yes) instead of your own. |
| `site` | string | yes |  |
| `username` | string | yes |  |

Result: `Empty`

### events

#### `events.poll`

Events from the caller's pages after `since`; waits up to `timeout_ms` for the first one (long poll).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `max` | integer |  | At most this many events (default 256). |
| `page` | string |  | Only this page's events. |
| `since` | integer |  | Return events with `seq > since` (0 = everything still buffered). |
| `timeout_ms` | integer |  | Wait this long for a first event when there is none yet (default 0: return at once; max 60 000). |

Result: `EventsPollResult`

#### `events.subscribe`

Pushes the caller's events on this connection as they happen (`event` notifications) until `events.unsubscribe` or the connection closes. A subscriber that falls behind never slows the browser: it gets `events.lagged` and catches up from the journal.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `kinds` | array |  | Kinds to push: exact (`dialog.open`) or a family ending in `.` (`page.`). Default: everything except the high-volume `dom.` family. |
| `page` | string |  | Only this page's events. |
| `since` | integer |  | Start after this event `seq` (from `events.poll` or an earlier subscription); default: from now on. |

Result: `EventsSubscribeResult`

#### `events.unsubscribe`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `subscription` | integer | yes |  |

Result: `Empty`

### file

#### `file.save`

Writes text into a new file in the caller's own folder: what a script has collected needn't go through its answer (`browser.save` in a script).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `name` | string | yes | The file's name. Path separators are replaced; a taken name gets ` (1)`. |
| `text` | string | yes | What goes into it (UTF-8), at most 16 MB. |

Result: `FileSaveResult`

### hello

#### `hello`

Version and capability negotiation; must be the first call on a connection.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `client` | `ClientInfo` |  |  |
| `features` | [string] |  | Parts of the protocol that aren't there unless asked for, turned on for this connection: `speculative_workflows` (`workflow.spawn` and its run's methods). A name the server doesn't know is ignored. |
| `pace` | string |  | How long this agent's input takes: `quick` (a practised hand: the pointer travels, presses and keys take a hand's time), `person` (a person's pace) or `instant` (nothing waits: for sites of one's own and for measuring). Holds for the agent, on all its connections, until its last one closes; without it, the browser's own (`quick` unless it was started with another). |
| `protocol` | string | yes | The client's protocol version; the server answers with the version both will speak. |
| `token` | string |  | Agent identity token; the server assigns `agent.id` from it. |

Result: `HelloResult`

### host

#### `host.health`

How the engine host is doing: main-thread stalls, memory, uptime.

Parameters: none.

Result: `HostHealthResult`

### journal

#### `journal.export`

What the caller did on one of its pages, as a test that does it again: a script for `script.run` or a pytest test. Elements are found by role and name, typed text is a parameter.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `format` | `ExportFormat` | yes |  |
| `inputs` | object |  | The values typed on the page (`user` → `alice`): they become parameters with these defaults. Typed text that is none of them becomes a parameter to give when the test runs (the journal doesn't keep it). |
| `name` | string | yes | The test's or the program's name. |
| `page` | string | yes |  |

Result: `JournalExportResult`

#### `journal.note`

Adds the caller's own note to its journal (kind `agent.note`): what it was asked, what it answered. Its claim, kept apart from what the browser recorded.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `label` | string | yes | What the note is (`task`, `answer`, …); letters, digits, `_` and `-`, at most 32. |
| `text` | string | yes | At most 8 KB; longer is cut. |

Result: `Empty`

#### `journal.query`

The caller's journal: what happened in its pages, every action it took and every request of its own that may change something at a site, durable across restarts. An entry says whether the user was asked and what they said (`asked`: `yes`, `no` or `nothing`), and whether something went out that can't be taken back (`sends`).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `kind` | string |  | Exact kind (`action.done`, `action.failed`, `request.done`…) or a family prefix ending in `.` (`page.`). |
| `limit` | integer |  | At most this many (default 200, max 1000). |
| `page` | string |  |  |
| `since` | integer |  | Entries with `seq > since`. |
| `since_ts` | integer |  | Only entries at or after this time (ms since the epoch), e.g. from `events.lagged`. |

Result: `JournalQueryResult`

### net

#### `net.capture`

Reloads one of the caller's pages and records its traffic again: the session then knows the page's cookies and tokens again (after a restart). For a host the proxy only tunnels, the requests are read from inside the browser (needs `contents` on), and the page stays watched afterwards (`net.watch`).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `page` | string | yes |  |

Result: `NetCaptureResult`

#### `net.config`

Reads, or changes, what the proxy records. Turning `decrypt` on in the user's browser asks the user first (`forbidden` if they decline).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `bodies` | boolean |  | Keep response bodies (request bodies are kept for `net.replay` either way). |
| `contents` | boolean |  | Read the network contents of your own tabs, HTTPS included, from the engine (no decryption; the user approves it in their browser; on in headless sessions). Used by `workflow.learn` and `net.capture`. |
| `decrypt` | boolean |  | Decrypt HTTPS in the proxy: needed to hold or change HTTPS requests. Off by default: while on, the proxy's own TLS client talks to sites, and some refuse it. |
| `timeout_ms` | integer |  | While waiting for the user's answer to turning `decrypt` or `contents` on (default 120 000). |

Result: `NetConfigResult`

#### `net.fetch`

Sends a request from one of the caller's pages, through the engine itself (its TLS, its cookies for the site), with the template's placeholders filled in. Subject to the page's CORS rules.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `body` | string |  |  |
| `confirm` | string |  | The key a held request answered with (`needs_confirmation`, `data.confirm`): a request that isn't a read goes only with it, for exactly the method, address and body it was given for. |
| `headers` | [`Header`] |  | A `Cookie` header is dropped: the engine sends the site's cookies itself. |
| `method` | string |  |  |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. Results over 64 KiB are never cached. |
| `timeout_ms` | integer |  | Default 30 000. |
| `url` | string | yes |  |

Result: `NetFetchResult`

#### `net.get`

One request with headers and bodies.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `bodies` | boolean |  | Include bodies (default true). |
| `id` | integer | yes |  |

Result: `Exchange`

#### `net.intercept`

Adds an interception rule; it applies to requests the caller may see (`net.list`).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `action` | `RuleAction` | yes |  |
| `method` | string |  | Exact method (`POST`), case-insensitive. Every method when absent. |
| `url` | string |  | Glob on the full URL: `*` any run of characters, `?` one. Every URL when absent. |

Result: `RuleInfo`

#### `net.list`

Requests the session's proxy saw, newest last. Agents see those of their own pages; in a headless session, all of the session's.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `limit` | integer |  | At most this many, the oldest first (default 200, max 1000). |
| `page` | string |  |  |
| `since` | integer |  | Exchanges with `id > since`. |
| `state` | `ExchangeState` |  |  |
| `url` | string |  | Substring of the URL. |

Result: `NetListResult`

#### `net.replay`

Sends a captured request again (optionally changed) and waits for the response (Repeater).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `confirm` | string |  | The key a held request answered with (`needs_confirmation`, `data.confirm`): a request that isn't a read goes only with it, for exactly the method, address and body it was given for. |
| `id` | integer | yes |  |
| `modify` | `Modification` |  |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. Results over 64 KiB are never cached. |
| `timeout_ms` | integer |  | Default 30 000. |

Result: `Exchange`

#### `net.resolve`

Lets a held request go on (optionally changed), drops it, or answers it with a mock response.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `confirm` | string |  | The key a held change answered with (`needs_confirmation`, `data.confirm`): a request that isn't a read is changed on its way only with it, for exactly the method, address and body it would go with. |
| `decision` | `Decision` | yes |  |
| `id` | integer | yes |  |

Result: `Empty`

#### `net.rules`

The caller's interception rules.

Parameters: none.

Result: `NetRulesResult`

#### `net.save`

Downloads a URL with one of the caller's pages' session (its cookies, no CORS) into the caller's own folder, for `act.upload` or to hand on: an image found on a page, a document.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `name` | string |  | File name; default the server's. Path separators are replaced; a taken name gets ` (1)`. |
| `page` | string | yes | Whose session (cookies) the download uses. |
| `request_id` | string |  | Idempotency key: a repeat returns the first file instead of downloading again. |
| `timeout_ms` | integer |  | Default 60 000. |
| `url` | string | yes | http(s) only. |

Result: `NetSaveResult`

#### `net.send`

Sends a new request through the session and waits for the response (a workflow's data step).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `body` | string |  |  |
| `confirm` | string |  | The key a held request answered with (`needs_confirmation`, `data.confirm`): a request that isn't a read goes only with it, for exactly the method, address and body it was given for. |
| `headers` | [`Header`] |  | Secrets only as placeholders seen in `net.get` (`⟦pw:cookie:…⟧` in a `Cookie` header, `⟦pw:header:…⟧`): the browser resolves them for this URL's site, or the call is `forbidden`. Cookies aren't added on their own. |
| `method` | string |  | Default `GET`. |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. Results over 64 KiB are never cached. |
| `timeout_ms` | integer |  | Default 30 000. |
| `url` | string | yes |  |

Result: `Exchange`

#### `net.unintercept`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `id` | integer | yes |  |

Result: `Empty`

#### `net.watch`

Starts or stops reading, from inside the browser, the requests one of the caller's own pages makes from now on (after a press, while typing) on hosts the proxy only tunnels, without decryption: they appear in `net.list` and in an action's `requests`. Needs `contents` on. A watch ends when its page closes, after 5 minutes in which the caller hasn't looked at the page's requests, or when the caller's last connection closes; at most 3 pages are watched at a time.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `on` | boolean |  | `false` stops the watch. Default `true`. |
| `page` | string | yes |  |

Result: `NetWatchResult`

### notes

#### `notes.add`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `note` | `NoteSpec` | yes |  |
| `page` | string |  | The page whose element `note.target.ref` names (required with a ref). |

Result: `Note`

#### `notes.delete`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `id` | string | yes |  |

Result: `Empty`

#### `notes.list`

The caller's notes matching a page (or all of them without `page`). Agents only ever see their own notes.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `page` | string |  |  |

Result: `NotesListResult`

#### `notes.update`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `id` | string | yes |  |
| `note` | `NoteSpec` | yes |  |
| `page` | string |  |  |

Result: `Note`

### page

#### `page.access_request`

Asks the user to let the caller work in the tab they are looking at (their sign-ins, their page) for a while. Allowed: the page (still the user's; it can't be closed), usable until the time runs out or the user revokes it, and paused whenever the user looks at it. `forbidden` if they decline, `timeout` if no answer.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `minutes` | integer |  | How long the access lasts once allowed (default 10, max 60). |
| `timeout_ms` | integer |  | How long to wait for the user (default and max 120 000). |

Result: `PageInfo`

#### `page.ask_help`

Asks the user to do something in one of the caller's own tabs that only they can (a security check, a sign-in, a choice), with a short `reason` they read. They see it on whatever tab they are on, take the tab over, do it and give it back: then this returns. `forbidden` if they decline (or no one can be asked here), `not_found` if the tab closes, `timeout` if they haven't finished within `timeout_ms`: the request stays two more minutes, and calling again with the same page keeps waiting on it.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `page` | string | yes |  |
| `reason` | string | yes | What the user should do, in a few words (the first 140 characters are shown). |
| `timeout_ms` | integer |  | How long to wait this time (default and max 300 000). |

Result: `Empty`

#### `page.awake`

Wakes one of the caller's sleeping pages now (no-op if it is awake) and waits until it loaded again.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `page` | string | yes |  |

Result: `PageAwakeResult`

#### `page.back`

Back, forward and reload: `nav_failed` with the reason if the load fails before its page comes (the page keeps what it showed).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `page` | string | yes |  |

Result: `NavResult`

#### `page.close`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `page` | string | yes |  |

Result: `Empty`

#### `page.dialog`

Answers the JS dialog (`alert` / `confirm` / `prompt`) the page is waiting on (see `dialog.open` events).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `accept` | boolean | yes | OK (true) or Cancel (false). An `alert` only has OK. |
| `page` | string | yes |  |
| `text` | string |  | Text for a `prompt`. |

Result: `Empty`

#### `page.fork_request`

Asks the user for a copy of the tab they are looking at (same history and sign-ins). Waits for their answer: the new page (owned by the caller), `forbidden` if they decline, `timeout` if they don't answer.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `timeout_ms` | integer |  | How long to wait for the user (default and max 120 000). |

Result: `PageInfo`

#### `page.forward`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `page` | string | yes |  |

Result: `NavResult`

#### `page.list`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `session` | string |  |  |

Result: `PageListResult`

#### `page.navigate`

Sends the page to a URL or search text. A load that fails before its page comes answers `nav_failed` with the reason; a network hiccup is tried once more first.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `expect_state` | `StateToken` |  | Fail with `stale_state` instead of acting if the page changed since this token. |
| `page` | string | yes |  |
| `request_id` | string |  | Idempotency key. A repeat returns the cached result or reports completion after restart. |
| `url` | string | yes |  |

Result: `NavResult`

#### `page.observe`

Observe mode for one of the caller's pages: hooks in the page's own world report its requests, listeners, history and storage as `page.observed` events, from the next load on (the page is reloaded). Off by default: the hooks can be noticed by the page.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `on` | boolean | yes |  |
| `page` | string | yes |  |

Result: `Empty`

#### `page.open`

Opens a background tab for the caller (a URL or search text, or a blank one). An agent's tab sleeps once the agent hasn't called on it for `sleep_after` seconds (default 600; see `page.sleep_after`). A load that fails before its page comes answers `nav_failed` with the reason (and the tab goes); a network hiccup is tried once more first.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `light` | boolean |  | A tab only read for its text: it loads no images, fonts or media (whatever `resources.block` says for the caller's other tabs). It is ready sooner, and asks the site for less. A spawned run's tabs are opened so. |
| `reuse` | boolean |  | When one of the caller's tabs already shows this URL (or was opened or sent to it), return that tab (`reused`) instead of opening another. |
| `session` | string |  |  |
| `sleep_after` | integer |  | Seconds without a call from the caller after which the tab sleeps (default 600). See `page.sleep_after`. |
| `url` | string |  |  |

Result: `PageInfo`

#### `page.reload`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `page` | string | yes |  |

Result: `NavResult`

#### `page.screenshot`

The visible viewport as an image (for checks a text view can't answer: layout, charts, captchas).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `format` | `ImageFormat` |  |  |
| `full` | boolean |  | The whole page, not only what is on the screen: the browser goes down the page once, so that what loads as it comes near is there, and back. The page is laid out as on the screen; what is fixed to the window's lower edge is at the page's end. At most 20,000 CSS pixels of it (`cut`). Not a tab of the user's while they look at it. |
| `max_width` | integer |  | Scale down to at most this many pixels wide (default 1280). |
| `name` | string |  | The file's name (default `picture.jpg`); the format's ending is added where it has another. One that is taken gets a number. |
| `page` | string | yes |  |
| `save` | boolean |  | Into a file in the agent's own folder, as `net.save`: the result has its `path`, and no `data`. |

Result: `ScreenshotResult`

#### `page.sleep_after`

How long one of the caller's own tabs may go without a call before it sleeps: its engine view and process are released, its history and URL kept. `secs: null` (or absent): never on a timer. Any call on a sleeping page wakes it first (the page loads again from its history: scroll, form input and media position are lost), and that call's result carries `woke: true, state_lost: true`. Never asleep: a tab the user is looking at, playing media, using the camera / microphone / screen, showing a dialog, or with an open challenge. Under memory pressure agents' tabs sleep first, the user's only after them. `page.slept` and `page.woke` events say when it happens. A page that can't load again when woken (its site is unreachable) answers the call with `nav_failed` and sleeps on as it was (`page.slept`, reason `load_failed`): the next call tries again. A call that takes it elsewhere (`page.navigate`, back, forward, reload) goes through.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `page` | string | yes |  |
| `secs` | integer |  | Seconds without a call after which the page sleeps (at least 1); `null`: never on a timer. |

Result: `Empty`

### resources

#### `resources.block`

Resource policy: what agents' tabs don't load (`image`, `font`, `media`, `tracker`), for speed and memory. Applies to every agent tab, open or not yet; never to the user's. No `kinds`: read it.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `kinds` | array |  | Empty: block nothing. |

Result: `ResourcesBlockResult`

### script

#### `script.cancel`

Stops a running script of the caller.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `script` | string | yes |  |

Result: `Empty`

#### `script.run`

Runs a JavaScript program as the caller, in a sandboxed worker (no files, network or processes): it drives the caller's pages through the same methods (`browser.open`, `page.find`, `page.click`, …; see the scripting guide) and returns what it passes to `result()`. Stops at the first uncaught error (`script_failed`).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `args` | object |  | Available to the program as `args`. |
| `max_actions` | integer |  | `act.*` calls allowed (default 200). |
| `max_navigations` | integer |  | `page.open` / `page.navigate` / back / forward / reload calls allowed (default 50). |
| `memory_mb` | integer |  | Script heap (default 64, max 512). |
| `source` | string | yes | The program; top-level `await` works. |
| `timeout_ms` | integer |  | Total running time (default 60 000, max 600 000). |

Result: `ScriptRunResult`

### session

#### `session.attach`

Turns this connection into one with the session's host (started if needed): every later message goes to it, starting with `hello`.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `session` | string | yes |  |

Result: `SessionInfo`

#### `session.close`

Stops the session's host; its data stays.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `session` | string | yes |  |

Result: `Empty`

#### `session.create`

Daemon (`purowserd`): a new session (its own profile and headless engine host).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `limits` | `SessionLimits` |  |  |
| `name` | string |  | A label for people (≤ 64 chars). |

Result: `SessionInfo`

#### `session.delete`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `session` | string | yes |  |

Result: `Empty`

#### `session.export`

(On a session's host.) The session's site data as an encrypted blob, to carry it to another machine: cookies (HttpOnly included), and localStorage and IndexedDB of every origin opened in it. In the user's browser this asks the user first.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `key` | string |  | 32 bytes, base64: the AES-256-GCM key. A new random key when absent (returned in the result). |
| `timeout_ms` | integer |  | While waiting for the user's answer in their browser (default 120 000). |

Result: `SessionExportResult`

#### `session.import`

(On a session's host.) Brings an exported blob's site data into this session (same-named IndexedDB databases are replaced). In the user's browser this asks the user first.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `blob` | string | yes |  |
| `key` | string | yes |  |
| `timeout_ms` | integer |  |  |

Result: `SessionDataCounts`

#### `session.list`

Parameters: none.

Result: `SessionListResult`

#### `session.open`

Starts the session's host if it isn't running.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `session` | string | yes |  |

Result: `SessionInfo`

### tree

#### `tree.describe`

One element's role and name, without a whole tree: what a client checks about the element it is about to act on.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `page` | string | yes |  |
| `target` | `Target` | yes |  |

Result: `TreeDescribeResult`

#### `tree.extract`

Structured data from the page (or inside `target`): tables, lists, forms with their fields, JSON-LD and page metadata. Password values are never returned.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `kinds` | [`ExtractKind`] |  | What to extract (default: all kinds but `images`). |
| `max_items` | integer |  | At most this many items per kind and rows per table / list (default 50, max 500). |
| `page` | string | yes |  |
| `target` | `Target` |  | Only inside this element. |

Result: `TreeExtractResult`

#### `tree.read`

The page as text or Markdown (reading mode).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `find` | string |  | Only the parts of the content that have these words (case-insensitive, a plural finds the singular, link targets don't count): paragraphs, list items, table rows under their header row, definitions with their term, each under its nearest heading; a heading that has them brings its section, first. No part with every word: the parts with the most of them. Nothing in Markdown's main content: the lines of the whole visible text that have them. `max_bytes` applies to what is found. |
| `format` | `ReadFormat` |  | `text`: all the page shows. `markdown`: its main content, with headings, lists, tables, links and pictures, and formulas as TeX. |
| `max_bytes` | integer |  | Inline up to this many bytes; larger content comes back as a blob. |
| `now` | boolean |  | As the page is now: no wait for a page that just loaded to finish filling itself in (see `still_changing`), nor for one whose next document is still on its way (see `still_loading`). |
| `page` | string | yes |  |
| `peek` | boolean |  | A read for the client's own purposes, not an answer its agent is given: the user, shown what an agent was told of a page, isn't shown it. |

Result: `TreeReadResult`

#### `tree.sends`

What sending the form `target` (a field) belongs to would send, by the rule that holds a send for `confirm`: its button and its fields as they would go (never the key that lets it go: only the held action's own answer carries that). No `held`: the field is in no form, or the form doesn't send anything that can't be taken back.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `page` | string | yes |  |
| `target` | `Target` | yes |  |

Result: `TreeSendsResult`

#### `tree.view`

The interactive semantic tree (refs for `act.*`).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `budget_bytes` | integer |  | Byte budget for the node list (default 12 000; 0 = no limit). Nodes in the viewport are kept first, then the nearest ones; `truncated` says whether any were left out. |
| `find` | string |  | Only the elements with these words (case-insensitive, a plural finds the singular) in their name, value, description, form, region or nearest heading: a heading's name gives its section's elements. When five items (rows, posts) or fewer have the words, in an element or in their own text, each comes whole with up to eight of its elements (a row's buttons beside the title that matched). Within the budget as usual; never a delta, and not the base of the next one (it's a part of the page). |
| `keys` | boolean |  | Each element's `key` too, where the page gives it one: for finding the same element again once the page has changed (a script does), not for a model to read. |
| `now` | boolean |  | As the page is now: no wait for a page that just loaded to finish filling itself in (see `still_changing`), nor for one whose next document is still on its way (see `still_loading`). |
| `page` | string | yes |  |
| `peek` | boolean |  | A look that isn't the caller's view: the base for the next `since` stays the previous view (a client checking the page for its own purposes doesn't take a change away from what the agent sees next). |
| `since` | `StateToken` |  | The `state` of the caller's previous view of this page: if it is still the latest one the server sent, the result carries only the changes (`delta`) instead of all nodes. |

Result: `TreeViewResult`

### wait

#### `wait.selector`

Waits until an element matching `selector` exists (or, with `gone`, none does), in the page or in a frame of another site in it.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `gone` | boolean |  |  |
| `page` | string | yes |  |
| `selector` | string | yes |  |
| `timeout_ms` | integer |  |  |

Result: `WaitResult`

#### `wait.text`

Waits until the page's visible text contains `text` (or, with `gone`, no longer does). The text of a frame of another site in the page counts too.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `gone` | boolean |  |  |
| `page` | string | yes |  |
| `text` | string | yes |  |
| `timeout_ms` | integer |  | Default 10 000, max 60 000; past it the call fails with `timeout`. |

Result: `WaitResult`

### workflow

#### `workflow.cancel`

Stops a spawned run: no new items, the running ones stop, their tabs close; finished items stay.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `run` | string | yes |  |

Result: `BatchStatus`

#### `workflow.delete`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `name` | string | yes |  |

Result: `Empty`

#### `workflow.get`

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `name` | string | yes |  |

Result: `Workflow`

#### `workflow.learn`

Drafts a workflow from what the caller just did on a page: where its data came from (the page's own JSON request, found in the network history) as a `data` step, or a `read` step. Not saved: the caller finishes the draft (choices, stop conditions, actions) and saves it.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `base` | string |  | Repair: the workflow whose last run diverged on this page. The draft keeps its steps before the one that diverged and puts what you did by hand since in its place. |
| `examples` | [string] |  | Values read on the page and used (the post looked for, a result picked): the data source is the response and the list that hold them. Busy pages list many things; this settles which. |
| `inputs` | object |  | The values that went into this run (`user` → `alice`): they become `{user}` in the draft. |
| `name` | string | yes |  |
| `page` | string | yes | The caller's page the task ran on. |

Result: `WorkflowLearnResult`

#### `workflow.list`

The caller's workflows, those for `url` when given.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `url` | string |  |  |

Result: `WorkflowListResult`

#### `workflow.mark`

Used by the workflow runner: step `step` of run `run` (a side effect) is about to be done. Recorded on disk first, so it never runs twice, even after a crash.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `done` | boolean |  | The step finished (marked again after it ran): without this mark, a crash or an error in it leaves its outcome unknown (`unknown_outcome`). |
| `run` | string | yes |  |
| `step` | integer | yes |  |

Result: `Empty`

#### `workflow.resume`

Goes on with a spawned run that paused, waits for input, was interrupted by a restart, or stopped at an item that diverged or failed (that item is handed back, `skipped`).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `run` | string | yes |  |

Result: `BatchStatus`

#### `workflow.run`

Runs a workflow (or resumes a paused run): done, needs input, or diverged.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `allow_side_effects` | boolean |  | Run steps marked `side_effect` without stopping before them. |
| `answer` | object |  | The answer to the `input` step it paused on. |
| `it_happened` | boolean |  | After an `unknown_outcome`: the caller checked and that step's effect is there (the order is in the list), so the run goes on after it. Without it the run stops there again; a step is never run a second time. |
| `name` | string | yes |  |
| `params` | object |  |  |
| `resume` | `RunState` |  | The `state` a paused run returned. |
| `timeout_ms` | integer |  | Default 120 000. |

Result: `RunOutcome`

#### `workflow.save`

Saves a workflow (a new version when the name exists); private to the caller.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `description` | string |  |  |
| `expect` | string |  | Checks of each item's result in a spawned run, in plain JavaScript: `expect(res.result.price !== undefined, "skip")`. `res` holds the item's `result`, its `params`, and `steps` (each page or data request: `kind`, `url`, `status`, `title`). A failed check takes its action: `skip` hands the item back, `pause` waits for the caller, `cancel` stops the run. Only `res` and `expect` are there: no browser, no requests, a 1 s limit; a check that throws pauses the run. |
| `name` | string | yes | The task, e.g. `quote-profile-post`: letters, digits, `-` and `_`. Saving the same name again makes a new version. |
| `params` | [string] |  | Parameter names the caller passes to `workflow.run`. |
| `scope` | `NoteScope` | yes | Where it applies (as for notes); `workflow.list` with a URL finds it there. |
| `steps` | [`Step`] | yes |  |

Result: `WorkflowInfo`

#### `workflow.spawn`

Hands the remaining items of a task to the browser: a workflow (a draft or a saved one) runs for each in the background, a few tabs at a time, while the caller goes on. Read-only steps only. The items the caller did by hand (`done`) run first and must give the same results.

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `done` | [`DoneItem`] |  | The items the caller already did by hand, with what it got: run again first and compared, before the rest. A draft needs 2. |
| `interval_ms` | integer |  | Least time between requests to one origin, ms (default and least: the user's setting, 300; most 10 000). |
| `items` | [object] | yes | The remaining items: each one's parameters. |
| `name` | string |  | Or one of the caller's saved workflows (its version in use). |
| `spec` | `WorkflowSpec` |  | A draft, as `workflow.save` takes it; not saved. |
| `tabs` | integer |  | Tabs at once (default and most: the user's setting, 3). |

Result: `WorkflowSpawnResult`

#### `workflow.status`

A spawned run's state and its items that changed since `cursor`; with `wait_ms`, waits for the run to stop running (done, diverged, failed, needs input, paused, cancelled).

Parameters:

| Name | Type | Required | Description |
|---|---|---|---|
| `cursor` | integer |  | Only items that changed after this (from an earlier answer). |
| `run` | string | yes |  |
| `wait_ms` | integer |  | Wait up to this long for the run to stop running (most 60 000). |

Result: `BatchStatus`
