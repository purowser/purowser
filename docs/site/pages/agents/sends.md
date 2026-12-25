---
title: Before an agent sends
description: "A step that sends, posts, buys or deletes is held. The agent checks what would go, and then you are asked."
icon: send
---
<figure class="chart" data-chart="hold" markdown="0"></figure>

## Two checks

1. **The agent's.** Its press doesn't go through. It gets back what would go out, and a key for exactly that. To go on, it makes the same call again with the key.
2. **Yours.** With the `sends` setting on `ask`, the confirmed step then waits for your answer in the bar.

The bar says which agent, which site and which button, and what the form holds, field by field.

| Button | What it does |
|---|---|
| **Send** | lets it go |
| **Deny** | refuses it. The agent is told that nothing was sent |
| **Show all** | shows every field in full, when the bar had to cut them |
| **Always for this site** | lets this one go, and agents' later sends on this site without a question |

**Always for this site** is for that site only, not its subdomains. The panel behind the lock says so under **Agents on this site**, and **Ask again** there takes it back. In a shell it is `pw site-policy <site> sends-go`, and `sends-ask` takes it back.

## What is held

| What the agent does | What you see |
|---|---|
| presses a button or a key that sends, whatever it is called: a menu entry in a row, a link that acts, space on a button, a choice that submits its form | the button and what the form holds |
| sends a request of its own that isn't a plain read | the method, the address and the body |
| loads a page again that a form led to | that this sends the form again |
| says yes to a page's own "are you sure?" | the page's question |
| uploads or pastes a file from outside its own folder | the site and the file |
| runs a learned workflow whose step sends | the request, each time the workflow runs |

For a page loaded again and a page's question, the buttons are **Allow** and **Deny**.

Some sends can't be shown: a message box with a button of its own isn't a form. The bar says so.

A site's question about the camera, the microphone or notifications is never an agent's to say yes to.

## What you see is what goes

- **The form can't change on the way.** If the page changes its text, a hidden field or its address as the button is pressed, nothing goes. The agent gets `not_actionable` with the reason `changed_at_press` and the name of the field, never its value.
- **Text can't pretend.** Line breaks and direction marks show as ⏎, ⟨RTL⟩ and ⟨LTR⟩, so a value can't pass itself off as another line.
- **The limit.** A page that changes the form and sends it from a script, after the press went by, isn't caught this way.

## Where other rules come in

- **A frame of another site**, a payment form for example: the question names the frame's site, and the rules of both sites count.
- **A site set to ask first**: a send there asks once, here, whatever `sends` says.
- **Paw** asks in its own panel instead, or not at all in YOLO. See [What Paw asks first](../paw/asks-first.md).
- **A learned workflow** asks when it runs with `allow_side_effects`. **Deny** stops the run there.

## Let an unattended session send

With no one to answer, `ask` refuses. The agent gets this, and shouldn't try again:

```text
forbidden: held sends go only with the user's yes, and no one can answer here
(the browser is headless or has no dialogs). Don't retry: the user lets
unattended sessions send with `purowserd --approval sends=allow`,
`pw approval sends allow`, or Settings → When an agent asks; tell them
```

To let it send, say so where agents can't:

| For | Do this |
|---|---|
| every session a daemon starts | `purowserd --approval sends=allow` |
| your own browser's profile | `pw approval sends allow` |
| another profile | `pw --profile <dir> approval sends allow` |
| a [test](tests.md#when-it-sends-something) that starts its own browser | the variable `PUROWSER_APPROVAL=sends=allow` |
| your own browser, by hand | **Settings → When an agent asks → Sending, posting, buying or deleting → Allow** |

The `pw` commands write the profile's file, so they work before a browser is started.

`allow` takes away only your question. The agent still has to confirm with the key. `refuse` stops every send.

## In code

The call fails with `needs_confirmation`. The answer's `preview` says what would go, and `confirm` is the key. The pattern for each client is on [Python](../sdks/python.md#steps-that-send-are-held-first), [TypeScript](../sdks/typescript.md#steps-that-send-are-held-first), [Rust](../sdks/rust.md#steps-that-send-are-held-first), [Command line](../sdks/cli.md#actions) and [Scripts](scripts.md#steps-that-send-are-held-first).
