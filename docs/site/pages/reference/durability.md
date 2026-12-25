---
title: What survives a crash
description: "What is still there after the browser is killed, and what after the power goes."
icon: shield
---
Two things can go wrong:

- **the browser crashes**, or is killed. The Mac goes on;
- **the power goes**, or the Mac stops at once. Only what was written to the disk survives.

| What | After a crash | After a power loss |
|---|---|---|
| The journal: every action whose answer arrived | is there | is there, [unless you chose otherwise](#how-hard-the-journal-is-written) |
| The `request_id`s of finished actions | kept for a day | the same as the journal |
| Workflows | are there | are there |
| Workflow runs, and what they already sent | are there, kept for a week | are there |
| Your windows and tabs | up to the last second | up to the last second |
| Agents' names, notes and grants | are there | are there |
| Passwords | are there | are there |
| Network history, recorded and held requests | are gone | are gone |
| Events not yet read | are gone, but the journal has them | the same |
| What was typed into a page | is gone. The page loads again | is gone |

## Nothing is done twice

- **An action** with a `request_id` you try again gives its first result, without acting. The id is written together with the action.
- **A workflow's step that sends** is written down as done *before* it runs. After a crash it never runs again.

## After a restart

- The numbers of recorded requests start over.
- A place in the events from before (`since`) gets the new events, marked `lagged`.
- Cookies and storage are kept by the engine. To take them elsewhere, [export them](../agents/sessions.md#take-a-sessions-data-elsewhere).

## Where it is kept

In the profile's folder:

| File | What is in it |
|---|---|
| `journal.db` | the journal and the request ids. An SQLite database, written before each answer |
| `agent-workflows.json` | the workflows. A change counts only once the file is on the disk |
| `workflow-runs.json` | the runs |
| `workflow-batches.json` | the [background runs](../agents/background-runs.md) |
| `session.json` | windows and tabs, written every second when they changed |
| `passwords.json`, `credentials.json` | sealed passwords, each with the copy before it as `.bak`. Their key is in the macOS Keychain |

Agents' names and grants are readable by your account only.

## How long the journal is kept

Each piece of an agent's work is kept for 30 days after its last entry, or as long as the user chose in [Settings](../browser/settings.md#agent-journal), or until the user deletes it if they pressed [**Keep on this Mac**](../agents/inspector.md#how-long-it-is-kept). In `settings.json` it is `journal_days`: a number of days, or `"never"`.

The journal takes up to 256 MB, or what `PUROWSER_JOURNAL_MAX_MB` says. Past that the oldest entries go first, but none that the user keeps.

## How hard the journal is written

`PUROWSER_JOURNAL_SYNC` has two answers:

- `full`, the default: each entry goes to the disk at once. What an agent got an answer for survives a power loss too.
- `normal`: fewer writes. A crash loses nothing, and a power loss may lose the last entries.

## What an answer tells you

- **`"journaled": false`** on an action: it happened, but it couldn't be written down, because the disk is full for example. Don't try it again, or it happens twice.
- **`complete: false`** from `journal.query`: entries after your place are missing, through the size limit, age or a full disk, or the journal is paused.
