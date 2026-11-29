# What survives a crash

Purowser keeps different kinds of state in different places. This page says, for each, what survives:
- **a crash of the browser**: it is killed (`kill -9`) or fails; the machine keeps running;
- **a power loss**: the machine (or its VM) stops at once. Only data synced to disk survives.

| State | Browser crash | Power loss | How |
|---|---|---|---|
| Journal: actions and events | Every action whose response arrived | Same, by default | SQLite (WAL) in `journal.db`, committed before each response (G2-01). Synced on every commit by default; see below |
| Completed `request_id`s | Kept a day | Same as the journal | Stored with the action's commit. A retry returns the first result without acting (D-28) |
| Workflow definitions | Yes | Yes | `agent-workflows.json`: changed in memory only after the file is synced |
| Workflow runs and their side effects | Yes | Yes | `workflow-runs.json`, kept a week. A side-effect step is synced as done *before* it runs: after a crash it never runs again (G2-28) |
| The user's session (windows, tabs) | Up to the last second | Up to the last second | `session.json`, saved every second when it changed, synced |
| Agent identities, notes, credential grants | Yes | Yes | Synced files; identities and grants readable by their owner only |
| Passwords | Yes | Yes | Sealed in `passwords.json` and `credentials.json`, synced, the previous copy kept as `.bak`; their key in the macOS Keychain |
| Network history, captures, held requests | No | No | In memory. Exchange ids start over with each launch |
| The live event queue (`events.poll`) | No | No | In memory. The events themselves are in the journal. A cursor from an earlier launch gets the new events, flagged `lagged` |
| A page's own state (its DOM, a half-filled form) | No | No | A restarted page loads again. Checkpoints keep cookies and storage, on request |

## Journal syncing
`PUROWSER_JOURNAL_SYNC` sets how hard each journal commit is made durable:
- `full` (default): every commit is synced. What an agent got a response for survives a power loss too.
- `normal`: fewer disk syncs. A browser crash loses nothing committed; a power loss may lose the last commits.

## What a response tells you
- `"journaled": false` on an action's result: the action happened, but the journal couldn't keep it (a write failed, or the disk is full). Don't retry it: it would happen twice.
- `complete: false` from `journal.query`: entries after your cursor were lost (size or age limits, a full disk), or journaling is paused.

## Tested by
- IT-220: every action whose response arrived is in the journal after `kill -9`.
- IT-239: a paused workflow run resumes after a restart.
- IT-247: a side effect is done once although the browser is killed right after it; a `request_id` retried after the restart returns its first result without acting.
- Power loss isn't tested: the syncing above is what it relies on.
