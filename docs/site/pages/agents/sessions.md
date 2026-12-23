---
title: Headless sessions
description: "A browser without a window, with a profile of its own. For agents that work while nobody watches."
icon: server
---
A new session is signed in nowhere. It has accounts, agents and settings of its own, and nothing in it comes from your browser.

## Start one

```sh
pw session-new work                            # prints the session's id
pw --session <id> open https://example.com     # any command works in it
pw sessions                                    # which there are, and which run
pw session-close <id>                          # stops it. Its data stays
pw session-delete <id>                         # stops it and removes its data
```

An MCP client takes the same id: `purowser-mcp --session <id>`. So do the SDKs, with `session`.

Sessions are run by a small program in the app, `purowserd`. It starts by itself when something asks for a session. A session whose browser fails is started again, up to three times in ten minutes.

## Start the daemon yourself

Do this when you want to set rules that no session can change:

```sh
/Applications/Purowser.app/Contents/MacOS/purowserd \
  --approval sends=allow \
  --site-policy bank.example=block
```

| Option | What it does |
|---|---|
| `--approval <name>=<ask, allow or refuse>` | sets an [approval](approvals.md) for every session. May be given more than once |
| `--site-policy <site>=<allow, ask, read-only or block>` | sets a [rule for a site](sites.md). May be given more than once |
| `--share-passwords-with-agents` | lets agents [sign in with your saved passwords](sign-ins.md#share-your-own-passwords), after your grant |
| `--speculative-workflows` | turns on [background runs](background-runs.md) |
| `--root <dir>` | where the sessions are kept. Otherwise `~/Library/Application Support/Purowser/sessions` |
| `--socket <path>` | where it listens |
| `--host <program>` | the browser it starts. Otherwise the app it is part of |

One daemon serves one folder of sessions.

## Limits

`session.create` takes `limits`:

- `max_pages`: how many pages agents may have open at once. Past it, `page.open` fails with `limit_exceeded`.
- `max_minutes`: how long the session runs after it starts. Then it stops. Its profile stays, and it can be opened again.

## With no one to ask

What would be a question in your browser has a fixed answer here. The [list](approvals.md#when-no-one-can-answer) says which. In short:

- **Sends are refused**, unless you started the daemon with `--approval sends=allow`.
- **A saved sign-in from the shared vault** needs a grant you gave before.
- **The session's own data** is its agents' to use.

## Take a session's data elsewhere

`session.export` gives the session's site data as an encrypted file: cookies, `localStorage` and IndexedDB. `session.import` brings it into another session, on this Mac or another one.

- It is sealed with AES-256-GCM. The key is yours, or a new one that comes with the answer. Keep it apart from the file.
- A few kinds of records can't travel, such as files a site stored. The answer counts them as `partial`.
- In your own browser, both ask you first.
