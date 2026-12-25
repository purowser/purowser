# Control protocol v0 — design draft

The control protocol's wire shape: the schema crate (`pw-protocol`) is written directly from it. `docs/reference/protocol.md` is the current method reference.

## Transport and envelope
- JSON-RPC 2.0 over a Unix socket (`purowserd`), newline-delimited JSON; WebSocket + bearer token for remote/container use.
- Socket paths ≤ 104 bytes: `$TMPDIR/pw/<name>.sock`.
- Every request may carry `request_id` (idempotency key, D-28) and `expect_state` (state token, D-27).
- Notifications (server → client) carry `seq` and use method `event`.

```json
{"jsonrpc":"2.0","id":7,"method":"act.click","params":{"page":"p1","target":{"ref":14},"request_id":"c-91","expect_state":"s:42"}}
{"jsonrpc":"2.0","id":7,"result":{"action":"a7","ok":true,"state":"s:43","settled_ms":340,"trusted":true,"effects":{}}}
```

## Identity and ownership
- `hello` returns `{protocol: "0.1", capabilities: {...}, agent: {id}}`. The client presents an agent identity (token); the daemon assigns `agent_id`.
- Every page has `owner: "human" | {"agent": id}` (D-29). Any method targeting a page the caller doesn't own and has no consent for returns `forbidden`.

## Error model
`{"code": <int>, "message": <english>, "data": {"kind": "<snake_case>", ...}}`, `kind` ∈
`unsupported, forbidden, paused_by_user, stale_state, ref_not_found, ref_stale, not_actionable, timeout, nav_failed, engine_crashed, limit_exceeded, session_locked, invalid_request`.
`stale_state` includes a tree delta; `unsupported` names the missing capability.

## Method families (v0)
| Family | Methods |
|---|---|
| `hello` | version + capability negotiation |
| `session.*` | `create`, `open`, `close`, `list`, `delete`, `export`, `import`, `checkpoint` |
| `page.*` | `open`, `close`, `list`, `navigate`, `back`, `forward`, `reload`, `screenshot`, `pdf`, `fork_request` |
| `tree.*` | `view` (`full` / `delta`, `budget_bytes`), `find`, `read` (`format`: `text` / `markdown`), `extract` (`table` / `form` / `list` / `jsonld` / `webmcp`) |
| `act.*` | `click`, `dblclick`, `hover`, `focus`, `fill`, `type`, `press`, `select`, `check`, `scroll`, `drag`, `upload`, `fill_form` (several fields as one action, one settle) |
| `wait.*` | `settled`, `nav`, `ref`, `gone`, `text`, `event` |
| `events.*` | `subscribe` (`kinds`, `page`, `since`) → `event` / `events.lagged` notifications, `unsubscribe`, `poll` |
| `net.*` | `list`, `get`, `config` (decrypt, bodies), `intercept` / `unintercept` / `rules`, `resolve` (continue / drop / fulfill a held request), `replay`, `send` (a new request through the session). Agents see secrets as slot placeholders (`⟦pw:cookie:<host>:<name>⟧`, `⟦pw:header:<origin>:<name>⟧`, `⟦pw:query:<origin>:<name>⟧`); in a `resolve` / `replay` modification a placeholder in its own slot to its own site is replaced by the live value, anything else is `forbidden` (D-39); interception rules can't carry them; `fetch` (a request from an agent's page through the engine, placeholders filled) |
| `workflow.*` | `save`, `list` (by URL), `get`, `delete`, `run` (done / needs_input + `resume` / diverged), `learn` (a draft from the page's network history; `examples` pick the response): an agent's learned step lists ([guide](https://purowser.com/docs/agents/workflows/)) |
| `resources.block` | what agents' tabs don't load: `image`, `font`, `media`, `tracker` (D-25) |
| `page.observe` | observe mode for an agent's own tab: page-world hooks report `page.observed` events (requests, listeners, history, storage); opt-in |
| `journal.export` | an agent's actions on a page as a program with the Python or TypeScript SDK, a pytest test or a `script.run` script ([guide](https://purowser.com/docs/agents/tests/)) |
| `challenge.*` | `handle` (become the handler of CAPTCHA / 2FA checks), `done`, `list`; events `challenge.detected` / `challenge.done`; error `challenge_pending` ([guide](https://purowser.com/docs/agents/checks/)) |
| `credential.*` | `add` (a sign-in into the Keychain), `remove`, `list` (no passwords); `act.fill_credential` types one on its own site for an allowed agent ([guide](https://purowser.com/docs/agents/sign-ins/), D-41) |
| `notes.*` | `list`, `add`, `update`, `delete` — own notes only |
| `script.*` | `run`, `cancel` |
| `journal.*` | `query`, `export` |
| `secrets.*` | human-in-the-loop entry |

## Targets
```json
{"ref": 14}                       // from the latest tree
{"point": [312, 480]}             // CSS pixels in the viewport
{"selector": "#submit"}           // fallback; resolved to a ref and reported
```

## Large values
Large payloads (full trees, Markdown, network bodies, screenshots) are returned as **refs with bounded reads** instead of inline (design rule, see research note 6):
```json
{"blob": "b:9f2c", "bytes": 482113, "preview": "…", "media_type": "text/markdown"}
```
`blob.read {blob, offset, max_bytes, path (RFC 6901), pattern}` → chunk + `continuation`.

## Versioning
- `protocol` is `major.minor`; minor additions only add optional fields / methods. Clients ignore unknown fields.
- The JSON Schema is generated from the Rust types (`schemars`, D-07) and committed under `schema/`; `xtask check` fails if it is stale.
- No CDP / Inspector vocabulary anywhere on the wire.

## Open questions (resolved by spikes)
- Host ↔ daemon socket ownership and reattach handshake.
- Default event filter volume and coalescing window.
- Exact `trusted` semantics per platform.
