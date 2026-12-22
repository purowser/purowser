---
title: Rust
description: "The Rust client. Blocking or async, and every method typed."
icon: Rs
---
```sh
cargo add purowser
```

It drives [your own browser](../agents/connect.md#before-you-start), with **Purowser → Allow Agent Control** on, or a [headless session](../agents/sessions.md).

## Quick start

```rust
use purowser::Browser;

// Your browser, with the default profile
let browser = Browser::connect("my-agent")?;
// A background tab of the agent
let page = browser.open("https://en.wikipedia.org")?;
// By role and name; "" is any name
let search = page.find("searchbox", "")?;
// `true` would empty the field first
page.type_text(&search, "WebKit", false)?;
page.press("Enter")?;
page.wait_text("WebKit")?;
// The main content, as Markdown
println!("{}", page.read()?);
std::fs::write("shot.png", page.screenshot()?)?;
page.close()?;
```

## Connect

| Call | Where it connects |
|---|---|
| `Browser::connect(agent)` | your browser, the default profile |
| `Browser::connect_profile(dir, agent)` | another profile |
| `Browser::connect_session(id, agent)` | a headless session. The daemon starts if it isn't running |
| `Browser::with(endpoint, agent)` | an endpoint you name |

The agent's name is bound to a secret in `~/Library/Application Support/Purowser/agents/`, so that another program can't use it.

## Pages

A `Browser` has `open`, `pages` and `page(id)`. A `Page` has:

- to see: `view` (the refs), `find`, `read`, `screenshot` (the bytes of a PNG), `info`;
- to act: `click`, `type_text`, `press`, `navigate`, `wait_text`, `close`.

`find` takes an exact name before one that only contains it.

## Steps that send are held first

A click or a key that posts, buys or deletes answers `needs_confirmation`.

1. `Held::of(&error)` gives what would go out (`preview`) and the key (`confirm`).
2. When it matches the task, `click_confirmed(&node, &held.confirm)` or `press_confirmed(key, &held.confirm)` makes the step.

A request sent with `call_raw("net.send", …)` takes the key as its `confirm` field. Then the person is asked: see [Before an agent sends](../agents/sends.md).

## Everything else

- `call::<M>(&params)` calls any method of `purowser::protocol::methods`, with typed parameters and a typed result.
- `call_raw(name, json)` calls one by its name.
- `script` runs a [script](../agents/scripts.md), and `run_workflow` a [learned workflow](../agents/workflows.md).

## Errors and retries

Errors are the protocol's: `Error::kind()` is `not_actionable`, `timeout`, `ref_not_found` and so on. It never panics. See [Errors](../reference/errors.md).

Trying again is safe. Every action carries an id that is random for each client, so the browser never does one twice.

## Async

With the `async` feature, `purowser::asynchronous::{Browser, Page}` has the same calls as `async fn`s for Tokio. Each runs on the blocking pool.
