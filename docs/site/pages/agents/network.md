---
title: Network traffic
description: "See what the browser requests, and let an agent read, repeat, hold or change what its own tabs send."
icon: net
---
## The Network Traffic window

**View → Network Traffic** <kbd>⌥ ⌘ N</kbd> lists every request of the browser as it happens: the method, the status, the address, the type, the size, the time and the tab. Filter it by address, method or status, and select a request to see its headers and bodies.

This is your own traffic, so nothing in it is hidden from you.

| Switch | What it does |
|---|---|
| **Decrypt HTTPS** | without it, a request to an HTTPS site shows only that there was a connection |
| **Keep Bodies** | keeps the answers' bodies too |

A [private window](../browser/private.md) isn't in the list. Its traffic is neither recorded nor decrypted.

!!! warning "Leave decryption off unless you need it"
    While it is on, the browser's proxy talks to sites in place of WebKit, and some sites refuse that. Sites that insist on their own certificate stay closed: their requests are listed without contents.

## What an agent sees

An agent sees the requests of its own tabs, and those of a tab you lent it for as long as it has it. In a [headless session](sessions.md) it sees all of the session's.

To read what is inside them, it needs your yes, once: the [setting](approvals.md) `network-contents`. That doesn't need decryption. The browser reads the tab's traffic from inside, and the sites notice nothing.

| Call | MCP tool | What it does |
|---|---|---|
| `net.list`, `net.get` | `network` | the requests, and one in full |
| `net.watch` | `network` | reads what a page requests from now on, after a press or while typing |
| `net.capture` | `network` | loads the page again and records its traffic |
| `net.config` | `network_settings` | `contents`, `bodies` and `decrypt` |

A watch ends when the page closes, when the agent hasn't looked for five minutes, or when it disconnects. At most three pages are watched at a time.

## Send a request

| Call | MCP tool | What it does |
|---|---|---|
| `net.fetch` | | sends from the page itself, with the site's cookies. The page's own cross-site rules apply |
| `net.send` | `send_request` | sends a new request through the browser's proxy |
| `net.replay` | `replay_request` | sends a recorded one again, changed if you like |
| `net.save` | `save_file` | downloads a file as the page would, also one behind a sign-in, into the agent's own folder |

A request that isn't a plain read is [held first](sends.md): the agent is shown the method, the address and the body, and then you are asked.

## Hold, change or answer requests

An agent can add rules for the requests it may see (`net.intercept`, MCP `intercept`). A rule names an address, where `*` stands for anything, and a method if you like.

| Rule | What happens to a request that fits |
|---|---|
| `hold` | it waits until the agent decides. After a minute it goes on unchanged |
| `drop` | it fails, as if the network had dropped it |
| `fulfill` | it gets the answer the agent gives, and never reaches the server |
| `modify` | it is changed, and then goes on |

A held request is decided with `net.resolve` (MCP `resolve_request`): sent on, changed or not, dropped, or answered. For HTTPS sites, rules need decryption.

From a shell:

```sh
pw net --url /api/                       # requests whose address holds this
pw net-get 42                            # one in full
pw net-block "*ads.example/*"            # drop what fits
pw net-mock "*/api/stock" '{"stock":0}'  # answer it yourself
pw net-rules                             # the rules in force
pw net-unrule 3                          # take one away
pw net-decrypt on
```

## Make pages lighter

`resources.block` (MCP `block_resources`) stops an agent's tabs from loading `image`, `font`, `media` or `tracker`. It is for all agents' tabs, open or not yet, and never for yours.

## Secrets come as placeholders

Cookies, credentials and passwords in what an agent reads look like this:

```text
⟦pw:cookie:https://shop.example:session⟧
```

The agent can put a placeholder into a request of its own. The browser puts the real value back only in the same place, for the same site, in a request it sends itself. Anywhere else, the request is refused.

So an agent can send a request signed in as you, and can't tell anyone the cookie that did it.

## Observe mode

`page.observe` reports a page's requests, listeners, history and storage as events. It is off by default, because its hooks sit in the page's own world, where the page can notice them.
