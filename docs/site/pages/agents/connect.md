---
title: Connect an agent
description: "Purowser has an MCP server, so Claude Code, Codex and other clients use it with one line."
icon: plug
---
## Before you start

Install [Purowser](../browser/install.md), open it, and turn on **Purowser → Allow Agent Control**. It stays on until you turn it off, and turning it off drops every agent that is connected.

## Add the server

=== "Claude Code"

    ```sh
    claude mcp add purowser -- \
      /Applications/Purowser.app/Contents/MacOS/purowser-mcp \
      --agent claude
    ```

=== "Codex"

    ```sh
    codex mcp add purowser -- \
      /Applications/Purowser.app/Contents/MacOS/purowser-mcp \
      --agent codex
    ```

=== "Another client"

    ```json
    {
      "mcpServers": {
        "purowser": {
          "command": "/Applications/Purowser.app/Contents/MacOS/purowser-mcp",
          "args": ["--agent", "my-agent"]
        }
      }
    }
    ```

The word after `--agent` is the agent's name.

- **Its own:** its tabs, its workflows, its journal and the [sign-ins it saves](sign-ins.md). No other agent can see them.
- **Shared:** the accounts you are signed in to. A site sees the same account in an agent's tab as in yours. To keep an agent out of them, give it a [headless session](sessions.md) or [another profile](../reference/options.md#profile).

## Give it a first task

There is a shop to practice in. Nothing in it is sold or sent.

> Open the Purowser practice shop at https://purowser.com/shop/, find a washed, light-roast coffee under €40 per kilogram, and add it to the cart. Don't place the order.

A tab with a purple bar appears among yours. Open it and [you are watching](watch.md). One coffee fits: in the end, **Ethiopia Guji**, 1 kg for €38, is in the cart.

![An agent's tab, opened: the bar above the page says that claude is working in it.](../img/agent-watched-light.webp){ data-look="33 0.9 25.2 4.5" }

## Options

`--agent <name>`
:   Whose tabs these are. They survive between runs. Two clients that use the same name share the same tabs, so give each its own.

`--tools <groups>`
:   What the model starts with: `code` (the default), `core`, `all`, or names with commas. See below.

`--pace quick | person | instant`
:   How long its typing and clicking take.

    - `quick` (the default): a practised hand.
    - `person`: a person's own pace.
    - `instant`: nothing waits. For sites of your own, and for measuring the browser.

`--profile <dir>` or `--socket <path>`
:   Drives another browser than the one of your own profile: by its profile's folder, or by its [socket](../reference/options.md#sockets).

`--session <id>`
:   Drives a [headless session](sessions.md) of `purowserd`.

`--speculative-workflows`
:   Adds the tools that hand the rest of a list to a [background run](background-runs.md).

## What the model starts with

| `--tools` | In the model's first request |
|---|---|
| `code` | six tools, one of them `run_script`: a task's steps go in one script |
| `core` | one tool for each action: pages, elements, forms, drag and drop, waiting, screenshots |
| `core,workflows` | the same, and the group you name |
| `all` | every group |

`code` makes the fewest requests and has the shortest tool list.

The other groups come on when a task needs them. The model asks with `more_tools`, and a few come on by themselves: `credentials` on a page with a password field, `workflows` on a site with saved ones. Every tool is on [MCP tools](../reference/mcp-tools.md).

Some clients read the list of tools once and never again. There, the model runs the tools that came on through `more_tools` itself. So a rule of your client that allows or blocks single tools doesn't see those: allow `more_tools`, and you allow all of them; block it, and only the ones listed from the start can be used.

## When it doesn't connect

| What you see | What to do |
|---|---|
| the client says the server failed, or finds no browser | open Purowser, and check that **Purowser → Allow Agent Control** is on |
| `forbidden`, with the name of the agent | another program claimed that name in this profile. [Choose another name](security.md#who-is-who) |
| the tools are there, and a site answers `forbidden` | you set [a rule for that site](sites.md) |
