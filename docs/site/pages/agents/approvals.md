---
title: Approvals
description: "Some of what an agent asks for is yours to give. For each kind you choose: ask me, allow, or refuse."
icon: hold
---
| Answer | What Purowser does |
|---|---|
| `ask` | puts the question in the browser window |
| `allow` | goes ahead without a question |
| `refuse` | answers the agent `forbidden` at once, and names the setting |

Agents never change these settings: no protocol method writes them.

## What you decide

| Setting | What the agent asks for | Default |
|---|---|---|
| `tab-copy` | a copy of the tab you're looking at | ask |
| `tab-access` | to work in your tab for a while | ask |
| `sends` | to let something go that it has checked: a post, a message, an order, a deletion. See [Before an agent sends](sends.md) | ask |
| `sign-in` | to sign in with a saved sign-in from the agents' shared vault, or with one of your passwords. See [Saved sign-ins](sign-ins.md) | ask |
| `own-sign-ins` | to save or remove sign-ins in its own vault | allow |
| `shared-sign-ins` | to save or remove sign-ins that every agent sees | ask |
| `card-and-code-fields` | to type into a payment card field (number, expiry, security code) or a one-time code field | refuse |
| `network-contents` | to read what its own tabs send and receive. See [Network traffic](network.md) | ask |
| `decrypt` | to decrypt HTTPS traffic, yours included | ask |
| `export-data` | to take your site data, all cookies included, elsewhere | ask |
| `import-data` | to bring site data into this browser | ask |

Two of them have a detail of their own:

- **`card-and-code-fields`**: `ask` refuses too, and tells the agent to have you fill the field in.
- **`sign-in`**: `allow` lets every agent use the shared sign-ins, and your shared passwords, on every site. `refuse` also stops what you granted earlier. An agent's own sign-ins never need it.

## Set them

=== "In the browser"

    Open **Settings** and go to **When an agent asks**. Each kind has a menu: **Ask Me**, **Allow**, **Refuse**.

    Setting one to **Allow** asks you once more, in a sheet on the window.

=== "From a shell"

    ```sh
    # Each kind, its answer, and whether you set it
    pw approvals

    pw approval export-data refuse
    pw approval own-sign-ins ask

    # Back to the default
    pw approval export-data default

    # In another profile, or in a session's
    pw --profile <dir> approval decrypt allow
    ```

    The browser picks a change up at once. It works with the browser closed, too.

=== "For headless sessions"

    ```sh
    purowserd --approval export-data=refuse --approval tab-copy=refuse
    ```

    Every session the daemon starts gets them. They win over the session's own file, and a window shows them as fixed.

    A program that starts its own browser without a window, as the pytest fixture does, can set the variable `PUROWSER_APPROVAL` instead: `PUROWSER_APPROVAL=sends=allow,tab-copy=refuse`.

## When no one can answer

A [headless session](sessions.md), or a browser started without dialogs, has no one to ask. There `ask` means:

| Setting | With no one to ask |
|---|---|
| `own-sign-ins`, `shared-sign-ins`, `export-data`, `import-data` | goes ahead: what is in the session belongs to its agents |
| `decrypt`, `network-contents` | on |
| `sign-in` | needs a grant given before: `pw credential-grant <agent> <site>` |
| `tab-copy`, `tab-access` | refused |
| `sends` | refused, unless you [let that session send](sends.md#let-an-unattended-session-send) |

`allow` and `refuse` mean the same everywhere.

## Where they are kept

`pw approval` writes the file `agent-approvals.json` in the profile, never through the agents' protocol. The file is yours: a program that runs as you can edit it, and an agent that only uses Purowser's protocol can't.

## In the protocol

| Setting | Asked by | MCP tool |
|---|---|---|
| `tab-copy` | `page.fork_request` | `request_tab` |
| `tab-access` | `page.access_request` | `request_access` |
| `decrypt` | `net.config` with `decrypt` | `network_settings` |
| `network-contents` | `net.config` with `contents` | `network_settings` |
| `export-data` | `session.export` | |
| `import-data` | `session.import` | |
| `card-and-code-fields` | any typing into such a field | `ask_user_to_fill` has you type it |
