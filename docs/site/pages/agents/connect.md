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

The word after `--agent` is the agent's name. Its tabs, its sign-ins, its workflows and its journal belong to that name, and no other agent can see them.

## Check that it works

Ask for something small:

> Open example.com in Purowser and tell me what the page says.

A tab with a purple bar appears among yours. Open it and [you are watching](watch.md).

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

## When it doesn't connect

| What you see | What to do |
|---|---|
| the client says the server failed, or finds no browser | open Purowser, and check that **Purowser → Allow Agent Control** is on |
| `forbidden`, with the name of the agent | another program claimed that name in this profile. [Choose another name](security.md#who-is-who) |
| the tools are there, and a site answers `forbidden` | you set [a rule for that site](sites.md) |
