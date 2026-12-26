---
title: CAPTCHA and 2FA checks
description: "Purowser recognises a CAPTCHA, a bot check and a one-time code, and never solves them. It hands them to someone who can."
icon: user
---
## What happens

When such a check shows on an agent's page, the agent is told. There are three ways on:

| Way | How |
|---|---|
| you do it | the agent asks for help. A bar brings you to its tab, you do the check and [give the tab back](watch.md#when-an-agent-asks-for-help) |
| a program of yours does it | it registers as the [handler](#write-a-handler) and gets every check |
| the agent stops | and says why |

Purowser doesn't solve checks, and agents shouldn't try to.

## What is recognised

The browser looks on every load of an agent's page, and once more two seconds later, for boxes that scripts add.

| Kind | Recognised by | `provider` |
|---|---|---|
| `captcha` | a visible box of Cloudflare, Google reCAPTCHA (not the invisible kind), hCaptcha, Arkose or DataDome | `cloudflare`, `recaptcha`, `hcaptcha`, `arkose`, `datadome` |
| `captcha` | Cloudflare's page before the page, in any language | `cloudflare` |
| `captcha` | PerimeterX's box (`#px-captcha`) | `perimeterx` |
| `captcha` | AWS WAF's puzzle, in the place of a page or in a form | `aws-waf` |
| `two_factor` | a visible field for a one-time code: marked `autocomplete="one-time-code"`, or labelled as a verification, confirmation, 2FA, SMS or one-time code | |

Password fields and a card's security code don't count as one-time codes. Cloudflare's script alone doesn't count either, since ordinary pages have it too: its page is told by its challenge form, or by its links to `/cdn-cgi/challenge-platform/help` and with a `challenge` UTM source.

An agent finds the check in `tree.view` (`challenge`) and in `challenge.list`. The MCP tool `view` has a line about it.

## Write a handler

A handler is a client that gets the checks of every agent in the profile. It can ask someone, wait for a code, or give up.

```python
import purowser

handler = purowser.Browser(agent="checks")
handler.handle_challenges()
for event in handler.watch():
    if event["kind"] == "challenge.detected":
        # The agent's page, now open to the handler
        page = event["page"]
        # Ask someone, read the page, type a code, click
        ...
        handler.challenge_done(page, solved=True)
```

1. `challenge.handle` makes the caller the handler. The latest one wins, and `enabled: false` stops it.
2. When a check is found, the handler gets the event `challenge.detected` with the page, `kind`, `provider`, `evidence` and `owner`. From then on it may read and act on that page as on its own (`tree.*`, `act.*`, `page.*`).
3. Meanwhile the page's agent can read the page. Its actions there fail with `challenge_pending`. It gets `challenge.detected` too, with the handler's name.
4. `challenge.done` ends it, with `page`, `solved` and a `note` if you like. The handler loses its access, and the agent gets `challenge.done` with `solved` and `by`.

Closing the page also ends the check, with `solved: false`.

## Without a handler

The agent gets `challenge.detected`, and nothing waits. It decides itself: ask you, or stop. It ends the check with `challenge.done`.

A check that is gone on a later load ends by itself (`by: "page"`).
