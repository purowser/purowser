---
title: Errors
description: "What each error means, and what an agent should do about it."
icon: alert
---
Every error has a number, a message for people, and `data`. Go by `data.kind`. The message may change.

```json
{
  "code": -32006,
  "message": "…",
  "data": {"kind": "not_actionable", "reason": "…"}
}
```

In Python, TypeScript, Rust and [scripts](../agents/scripts.md#errors), it is the error's `kind`. The [command line](../sdks/cli.md) prints it before the message.

## Not allowed

| Kind | Code | What it means | What to do |
|---|---|---|---|
| `forbidden` | -32001 | the page is someone else's, a [rule for the site](../agents/sites.md) or an [approval](../agents/approvals.md) says no, or the person did | read the message, and tell the person. Don't look for another way |
| `needs_confirmation` | -32014 | the step would send, post, buy or delete, and is held | check `data.preview` against the task, then make the same call with `confirm` set to `data.confirm`. See [Before an agent sends](../agents/sends.md) |
| `paused_by_user` | -32002 | the person took the tab over | wait. It goes on when they give it back |
| `challenge_pending` | -32013 | a CAPTCHA or a one-time code is with its handler | wait for `challenge.done`. See [CAPTCHA and 2FA checks](../agents/checks.md) |

## The element

| Kind | Code | What it means | What to do |
|---|---|---|---|
| `ref_not_found` | -32004 | no element has that ref, or nothing matched | look at the page again (`tree.view`) |
| `ref_stale` | -32005 | the element was there and is gone, or is another one now | look again, and use the new ref |
| `not_actionable` | -32006 | it is invisible, disabled, covered, cut off by a box around it (`cut_off`), or moves away from the pointer. `data.reason` says which, `data.over` what covers it | close what covers it, scroll, or wait. After `moved_at_press`, look first whether the page took the press |
| `stale_state` | -32003 | the page isn't in the state you gave as `expect_state` | `data` has the state it is in now, and what changed |

## The page

| Kind | Code | What it means | What to do |
|---|---|---|---|
| `nav_failed` | -32008 | the page didn't load: no such host, refused, the connection lost. Also a download that failed | read the message. `data.url` is the address |
| `timeout` | -32007 | what you waited for didn't happen in time | look at the page, then decide |
| `unresponsive` | -32015 | the page's scripts are stuck | `page.reload` starts it again |
| `engine_crashed` | -32009 | the page's process ended, or a session didn't start | reload the page, or open the session again |

A site's own answer isn't an error of the call. `page.open` and `page.list` give it as `status`, such as 404, with `retry_after_s` when a site that answers 429 or 503 named a wait.

## The call

| Kind | Code | What it means | What to do |
|---|---|---|---|
| `invalid_request` | -32600 | a parameter is missing or wrong | correct the call |
| `unsupported` | -32601 | the method or an option isn't there on this Mac or in this mode. `data.capability` names it | do without it |
| `limit_exceeded` | -32010 | a limit of the session or the script is reached | close pages, or ask for a higher limit |
| `script_failed` | -32012 | a script threw, or broke a rule. `data` has `line`, `column`, `stack` and `logs` | correct the script |
| `session_locked` | -32011 | another program has the session or the profile open | close it there first |

## Try again without doing it twice

Give an action a `request_id`. If the answer gets lost, make the same call with the same id: the browser gives the first result and doesn't act again. Ids are kept for a day, also when the browser restarts.

When an action's result says `"journaled": false`, it happened, but the browser couldn't write it down. Don't try that one again.
