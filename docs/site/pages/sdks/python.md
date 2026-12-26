---
title: Python
description: "The Python client. No dependencies, the same calls with and without asyncio, and every method typed."
icon: Py
---
## Before you start

- Purowser on this Mac, open, with **Purowser → Allow Agent Control** on.
- Python 3.10 or newer.

```sh
pip install purowser
```

## Quick start

=== "Python"

    ```python
    from purowser import Browser

    with Browser(agent="my-bot") as browser:
        # A background tab of this agent
        page = browser.open("https://en.wikipedia.org")
        # What can be acted on, each with a ref
        for node in page.view():
            print(node)
        page.type(page.find("searchbox"), "WebKit", submit=True)
        # The page's text
        print(page.read()[:500])
        page.close()
    ```

=== "asyncio"

    ```python
    import asyncio
    from purowser import AsyncBrowser

    async def main():
        async with AsyncBrowser(agent="my-bot") as browser:
            urls = ["https://example.com", "https://example.org"]
            pages = await asyncio.gather(*(browser.open(u) for u in urls))
            print(await asyncio.gather(*(p.title() for p in pages)))

    asyncio.run(main())
    ```

`AsyncBrowser` and `AsyncPage` have the same methods as `Browser` and `Page`. `async with` connects at the start and closes at the end. To close it yourself, use `browser = await AsyncBrowser.connect(...)`.

One connection carries calls side by side. Calls you await together, or make from several threads with `Browser`, run together in the browser.

## See

| Call | What it gives |
|---|---|
| `page.view()` | the elements to act on, each with a ref |
| `page.find(role, name)` | one of them |
| `page.read()` | the page's text |
| `page.screenshot()` | a picture of what is on the screen; `full=True`: of the whole page |

`view()` gives a list, and the rest of the answer is on it: `truncated` when there are more elements than these, `state`, `viewport`, `outline` and more. `screenshot()` gives `bytes` with a `state` and a `viewport` of their own.

**Show the page beside your program.** Take both, and draw the elements' boxes on the picture while the two agree:

```python
seen = page.view(peek=True)
picture = page.screenshot()
if (picture.state, picture.viewport) == (seen.state, seen.viewport):
    scale = picture.width / seen.viewport[0]
    boxes = [[n * scale for n in node.box] for node in seen]
```

`peek=True` keeps your look out of the agent's: its own next look still tells it every change. `picture.state` is `None` when the page changed while the picture was taken.

## Act

`click`, `type`, `press`, `select`, `check`, `scroll`, `hover` and `drag`. A target is one of:

- what `view` or `find` gave;
- a ref, as an `int`;
- a CSS selector, as a `str`;
- a point in the page's view, as `(x, y)`.

An action gives back an `Action`: `trusted`, `navigated_to`, `dialogs` and more.

**A whole form in one action.** A text is typed, `True` or `False` sets a box, and `{"label"}` or `{"value"}` picks an option:

```python
page.fill_form({
    "#name": "Alex Doe",
    "#country": {"label": "Germany"},
    "#terms": True,
})
```

**Safe to try again.** With the same `request_id`, an action never happens twice:

```python
page.click(buy, request_id="buy-1")
```

**A page's dialog** is in `Action.dialogs`. Answer it with `page.dialog(accept, text)`.

## Steps that send are held first

A click, a key or a request that sends, posts, buys or deletes doesn't go the first time. It raises `needs_confirmation`, with what would go out and a key for exactly that. Look at it, then do it again with the key:

```python
from purowser import PurowserError

try:
    page.click(order_button)
except PurowserError as held:
    if held.kind != "needs_confirmation":
        raise
    print(held.data["preview"])          # the button, and what its form holds
    page.click(order_button, confirm=held.data["confirm"])
```

`press("Enter")`, `browser.send(url, method="POST", …)` and `browser.replay(…)` work the same way.

When `type(…, submit=True)` is held, the text is typed already. `press("Enter", confirm=…)` sends it.

After that, the person is asked in the browser, unless they set it otherwise. A headless browser refuses, unless it was started with `--approval sends=allow`. See [Before an agent sends](../agents/sends.md).

## Follow what happens

`browser.events(timeout=…)` gives the events so far, and `browser.watch()` gives them as they come.

## Everything else

`browser.call(method, params)` reaches any method of the [protocol](../reference/protocol.md) by name. `purowser.protocol` has the parameters and the result of each as `TypedDict`s, and `METHODS` lists them.

## Errors

An error is a `PurowserError`, with the `kind` of the protocol (`forbidden`, `ref_stale`, `not_actionable`…) and a `reason`. [Errors](../reference/errors.md) says what each means and what to do.

## Connect an MCP client

`mcp_command()` gives the command that starts Purowser's MCP server, ready for a client's configuration. It raises `PurowserError` when Purowser isn't installed.

```python
import json
from purowser import mcp_command

cmd = mcp_command(agent="my-assistant")         # cmd.command, cmd.args
print(json.dumps({"mcpServers": {"purowser": cmd.to_dict()}}, indent=2))
```

It also takes `profile`, `session`, `tools`, `pace` and `app`, for a copy of Purowser that isn't in Applications. What you leave out keeps the server's default.

For Pydantic AI and LangChain there is a ready piece: see [Agent frameworks](frameworks.md).
