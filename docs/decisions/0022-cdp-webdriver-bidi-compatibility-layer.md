# D-22: CDP / WebDriver BiDi compatibility layer

- Status: Deferred

## Context
CDP / WebDriver BiDi compatibility layer. Options considered: yes / no.

## Decision
No (possibly a separate adapter later)

## Source and evidence
2026-11-17, measured: a logging proxy in front of a real headless Chrome, each client doing the same form task
(open a list, open a posting, read it, fill a form with text, a select and a checkbox, send it, take a screenshot).

| Client | Distinct commands | Calls | Event kinds it gets |
|---|---|---|---|
| Playwright 1.65 over CDP (`connectOverCDP`) | 31 | 175 | 24 |
| An agent browser CLI (A) | 21 | 112 | 23 |
| An agent browser CLI (B) | 15 | 154 | 20 |
| All three | 41 | | 28 |

The 41 commands: Page 9, Target 9, Runtime 5, DOM 4, Emulation 3, Input 3, Accessibility 2, Browser 2, and one
each of Inspector, Log, Network, WebMCP. So the core of a CDP adapter is small; the long tail (frames, uploads,
dialogs, downloads, cookies, popups, request interception) is a few dozen more. What takes work on WebKit: remote
object handles (`objectId`, `Runtime.callFunctionOn`; WebKit evaluation returns values only), the accessibility tree
and box model by node id, `Target` sessions limited to the agent's own tabs, and an explicit "unsupported" answer
for anything that would claim an effect that didn't happen. Isolated worlds and scripts on new documents map to
`WKContentWorld` / `WKUserScript`. CLI A calls `WebMCP.enable` (Chrome has a WebMCP domain); CLI B hands the model
raw `cdp(...)` calls, so unknown methods must fail cleanly.

Such an adapter is compatibility, not efficiency: its clients don't get effects, settle or the compact view, but
they do get ownership, the journal and the shared human / agent browser, and the same tasks could compare tools on the
same engine. Proposed shape when it comes: a separate adapter on `pw-protocol` with a token, WebDriver Classic then
BiDi, CDP's measured core, WebMCP through the same shim as `tree.extract`.
