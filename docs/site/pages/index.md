---
title: Overview
description: "Purowser is a browser for macOS that people browse with and agents drive, side by side. These pages say how to use it, how to give an agent work in it, and what every call does."
icon: home
---
## Where to start

| You want to | Read |
|---|---|
| browse, and set the browser up your way | [Install](browser/install.md), [Tabs](browser/tabs.md), [Settings](browser/settings.md) |
| ask Paw about a page, or give it a job | [Meet Paw](paw/meet-paw.md), [What Paw asks first](paw/asks-first.md) |
| connect Claude Code, Codex or another MCP client | [Connect an agent](agents/connect.md) |
| decide what agents may do | [Approvals](agents/approvals.md), [Rules for a site](agents/sites.md), [Security](agents/security.md) |
| write an agent of your own | [Quick start](agents/quick-start.md), [Python](sdks/python.md), [TypeScript](sdks/typescript.md), [Rust](sdks/rust.md) |
| look something up | [Protocol](reference/protocol.md), [MCP tools](reference/mcp-tools.md), [Command line](sdks/cli.md) |

## How it fits together

<figure class="chart" data-chart="parts" markdown="0"></figure>

Every program that drives the browser speaks one protocol over a local socket: the MCP server, the SDKs, the command line. Paw, the assistant in the window, passes the same checks they do.

- **Your tabs** are yours. An agent can't list them, read them or close them.
- **An agent's tabs** open in the background and carry a purple bar. They work in the accounts you are signed in to, and you can watch or take over any of them.
- **A step that sends something** waits. The agent is shown what would go out, and you are asked before it goes.

## Words these pages use

| Word | What it means here |
|---|---|
| Agent | a program that works in the browser: Claude Code, a script of yours, Paw |
| Profile | a folder with the accounts you are signed in to, your saved passwords, your history and your settings |
| Saved sign-in | a user name and a password the browser keeps, and types for an agent that may use it |
| Session | a browser without a window, with a profile of its own |
| Ref | the number a view gives an element, so that a call can name it |
| Held | stopped before it went out, until someone says yes |
| Journal | the browser's record of what each agent did. You read it [here](agents/journal.md) |

## For agents that read this

Every page is also there as Markdown: add `index.md` to its address. [`llms.txt`](https://purowser.com/docs/llms.txt) lists them all, and [`llms-full.txt`](https://purowser.com/docs/llms-full.txt) holds all of them in one file.
