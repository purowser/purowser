# Rust SDK

The [`purowser`](https://crates.io/crates/purowser) crate (`cargo add purowser`; `crates/pw-sdk` in this repository) drives Purowser as an agent from Rust: the user's browser (Purowser → Allow Agent Control) or a headless session of `purowserd`.

```rust
use purowser::Browser;

let browser = Browser::connect("my-agent")?;          // the user's browser, default profile
let page = browser.open("https://en.wikipedia.org")?;  // a background tab of the agent
let search = page.find("searchbox", "")?;              // by role and name, an exact name first ("": any)
page.type_text(&search, "WebKit", false)?;             // true: empty the field first
page.press("Enter")?;
page.wait_text("WebKit")?;
println!("{}", page.read()?);                          // the main content as Markdown
std::fs::write("shot.png", page.screenshot()?)?;
page.close()?;
```

- **Connecting.** `Browser::connect(agent)` (default profile), `connect_profile(dir, agent)`, `connect_session(id, agent)` (a headless session; the daemon starts if needed), or `with(endpoint, agent)`. An agent name is bound to a secret stored in `~/Library/Application Support/Purowser/agents/`, so another program can't use it.
- **Pages.** `open`, `pages`, `page(id)`; on a `Page`: `view` (refs), `find`, `click`, `type_text`, `press`, `navigate`, `wait_text`, `read`, `screenshot` (PNG bytes), `info`, `close`.
- **Everything else.** `call::<M>(&params)` calls any method of `purowser::protocol::methods` with typed parameters and result; `call_raw(name, json)` by name. `script` runs a sandboxed script; `run_workflow` a learned workflow.
- **Steps that send are held first.** A click or a key that posts, buys or deletes answers `needs_confirmation`:
  `Held::of(&error)` gives what would go out (`preview`) and the key (`confirm`); when it matches the task,
  `click_confirmed(&node, &held.confirm)` or `press_confirmed(key, &held.confirm)` makes the step. A request sent
  with `call_raw("net.send", …)` takes the key as its `confirm` field.
- **Errors** are the protocol's (`Error::kind()`: `not_actionable`, `timeout`, `ref_not_found`, …), never panics.
- **Retries are safe.** Actions carry a request id unique to the client (random per client), so the browser never does one twice (D-28).
- **Async.** With the `async` feature, `purowser::asynchronous::{Browser, Page}` has the same calls as `async fn`s for Tokio (each runs on the blocking pool).

Tested by IT-253 (blocking and async, against the app).
