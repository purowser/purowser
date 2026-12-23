# Purowser for Rust

Purowser is a browser for macOS built for people and their agents together. An agent works in tabs of its own, in
the background, while the person keeps browsing; it opens pages, sees what is on them, acts on them as a person
would (real clicks and keystrokes) and reads them. This crate is the Rust client for Purowser's control protocol:
blocking, and async (Tokio) with the `async` feature. Its guide is at <https://purowser.com/docs/sdks/rust/>.

## Requirements

- [Purowser](https://purowser.com) for macOS (14 or later), running, with **Purowser → Allow Agent Control** on.
- Rust 1.95 or later.

## Install

```sh
cargo add purowser
# or, for async with Tokio:
cargo add purowser --features async
```

## Quick start

```rust,no_run
use purowser::Browser;

fn main() -> Result<(), purowser::Error> {
    let browser = Browser::connect("my-agent")?;
    let page = browser.open("https://en.wikipedia.org")?; // a background tab owned by this agent
    let search = page.find("searchbox", "")?;            // an interactive element by role and name
    page.type_text(&search, "WebKit", false)?;
    page.press("Enter")?;
    page.wait_text("WebKit")?;
    println!("{}", page.read()?);                        // the page's text
    page.close()?;
    Ok(())
}
```

With the `async` feature, `purowser::asynchronous` has the same API with `async fn`s.

## Connect an MCP client

`mcp_command` is the command that starts Purowser's MCP server on this Mac, ready for an MCP client's
configuration (it serializes to `{"command", "args"}`); it fails when Purowser isn't installed. The example prints
the configuration with `serde_json`.

```rust,no_run
fn main() -> Result<(), purowser::Error> {
    let cmd = purowser::mcp_command(&purowser::McpOptions {
        agent: Some("my-assistant".into()),
        ..Default::default()
    })?; // cmd.command, cmd.args
    println!("{}", serde_json::json!({ "mcpServers": { "purowser": cmd } }));
    Ok(())
}
```

## What a page can do

- **See**: `page.view()` lists interactive elements with refs; `page.find(role, name)` picks one;
  `page.read()` gives the page's text; `page.screenshot()` a PNG.
- **Act**: `click`, `type_text`, `press`, `navigate`, `wait_text`.
- **A task's steps in one call**: `browser.script(source, args)` runs them inside the browser.
- **Everything else**: `browser.call_raw(method, params)` reaches any method of the protocol by name, events
  included (`events.poll`); every method's params and result are typed in `purowser::protocol`.

## What an agent can't do

An agent sees and acts only on its own tabs; the person's tabs stay out of its reach. Saved passwords are typed into
the page by the browser itself: an agent can ask for a sign-in to be filled, never read the password. Steps that are
hard to undo (sending, buying, deleting) can be set to wait for the person's yes.

## License

Apache-2.0.
