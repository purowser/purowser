---
title: Programs and options
description: "The programs inside the app, a second profile, and the variables Purowser reads."
icon: sliders
---
## The programs

They are in `/Applications/Purowser.app/Contents/MacOS`:

| Program | What it is |
|---|---|
| `purowser` | the browser |
| `pw` | the [command line](../sdks/cli.md) |
| `purowser-mcp` | the [MCP server](../agents/connect.md) |
| `purowserd` | runs [headless sessions](../agents/sessions.md) |

## Profile

A profile is a folder with accounts, saved passwords, history, settings and agents of its own. Yours is `~/Library/Application Support/Purowser/default`. To open Purowser with another one, next to it:

```sh
open -n -a Purowser --args --profile ~/purowser-work
```

One copy of the app runs per profile. Other programs find that browser by the same folder:

```sh
pw --profile ~/purowser-work pages
/Applications/Purowser.app/Contents/MacOS/purowser-mcp --profile ~/purowser-work
```

## The browser's options

| Option | What it does |
|---|---|
| `--profile <dir>` | uses that profile |
| `--control` | lets agents connect, this time only. The menu's **Allow Agent Control** is kept |
| `--headless` | runs without a window |
| `--approval <name>=<ask, allow or refuse>` | sets an [approval](../agents/approvals.md) for this run. The Settings page can't change it then |
| `--site-policy <site>=<allow, ask, read-only or block>` | sets a [rule for a site](../agents/sites.md), the same way |
| `--share-passwords-with-agents` | for headless runs: agents may [sign in with your saved passwords](../agents/sign-ins.md#share-your-own-passwords), after your grant |
| `--speculative-workflows` | turns on [background runs](../agents/background-runs.md) |
| an address | opens it |

## Variables

| Variable | What it does |
|---|---|
| `PUROWSER_CONTROL=1` | the same as `--control` |
| `PUROWSER_APPROVAL` | the same as `--approval`, several with commas between them, and only without a window (`--headless`) |
| `PUROWSER_PACE` | how long agents' typing and clicking take, when they don't say: `instant`, `quick` or `person` |
| `PUROWSER_JOURNAL_SYNC` | `full` or `normal`: see [What survives a crash](durability.md#how-hard-the-journal-is-written) |
| `PUROWSER_SESSIONS` | where `purowserd` keeps its sessions |
| `PUROWSER_APP` | where the SDKs find a copy of Purowser that isn't in Applications |
| `PUROWSER_UI_LANG` | the language of Purowser's own words, such as `en`, `es` or `tr` |
| `PUROWSER_LANGUAGES_DIR` | another folder for the languages you add |

## Sockets

The browser writes the path of its socket into the file `control-socket` in the profile. Only your macOS account can open it. `purowserd` listens on `$TMPDIR/pw/daemon.sock`.
