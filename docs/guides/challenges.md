# CAPTCHA and 2FA checks: the challenge handler

Some pages put a check between an agent and the page: a CAPTCHA, a bot-check interstitial, or a one-time code (2FA). Purowser recognises these checks and never solves them. It hands the page to a **challenge handler**: a client that decides what to do. It can ask the user, wait for a code, or give up.

## What is recognised
On every load of an agent's page, and once more 2 s later for widgets that scripts add:

| Kind | Recognised by | `provider` |
|---|---|---|
| `captcha` | a visible widget frame from challenges.cloudflare.com, Google reCAPTCHA (not the invisible kind), hCaptcha, Arkose or DataDome | `cloudflare`, `recaptcha`, `hcaptcha`, `arkose`, `datadome` |
| `captcha` | Cloudflare's interstitial in any language: its challenge form, or its links to `/cdn-cgi/challenge-platform/help` and with a `challenge` UTM source. Cloudflare's script alone doesn't count, since it is on ordinary pages too | `cloudflare` |
| `captcha` | PerimeterX's `#px-captcha` | `perimeterx` |
| `two_factor` | a visible field with `autocomplete="one-time-code"`, or labelled as a verification, confirmation, 2FA, SMS or one-time code. Password fields and cards' security codes don't count | — |

The check is in `tree.view` (`challenge`) and in `challenge.list`. MCP's `view` shows a line about it.

## The handler
```python
handler = purowser.Browser(agent="checks")
handler.handle_challenges()
for event in handler.watch():                      # or events.poll / events.subscribe
    if event["kind"] == "challenge.detected":
        page = event["page"]                       # the agent's page, now open to the handler
        ...                                        # ask the user, read the page, type a code, click
        handler.challenge_done(page, solved=True)
```

1. `challenge.handle` makes the caller the profile's handler; the latest caller wins. `enabled: false` stops it.
2. When a check is found, the handler gets `challenge.detected` (page, `kind`, `provider`, `evidence`, `owner`). It may then read and act on that page like its own: `tree.*`, `act.*`, `page.*`.
3. Meanwhile the page's agent can read the page, and its actions there fail with `challenge_pending`. It also gets `challenge.detected`, which names the handler.
4. `challenge.done` (`page`, `solved`, an optional `note`) ends it. The handler's access ends, and the agent gets `challenge.done` with `solved` and `by`. Closing the page ends it too (`solved: false`).

## Without a handler
The page's agent gets `challenge.detected` and nothing waits. It decides itself: tell the user, or stop. It ends the check with `challenge.done`. A check that no longer shows on a later load ends by itself (`by: "page"`).

Purowser doesn't solve checks, and agents shouldn't try to.
