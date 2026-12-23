# Purowser for Python

Purowser is a browser for macOS built for people and their agents together. An agent works in tabs of its own, in
the background, while the person keeps browsing; it opens pages, sees what is on them, acts on them as a person
would (real clicks and keystrokes) and reads them. This package is the Python client for Purowser's control
protocol. Its documentation is at <https://purowser.com/docs/sdks/python/>.

- No dependencies: the standard library only.
- Synchronous (`Browser`, `Page`) and `asyncio` (`AsyncBrowser`, `AsyncPage`) with the same methods.
- Typed: every protocol method's params and result as `TypedDict`s (`purowser.protocol`).

## Requirements

- [Purowser](https://purowser.com) for macOS (14 or later), running, with **Purowser → Allow Agent Control** on.
- Python 3.10 or later.

## Install

```sh
pip install purowser
```

## Quick start

```python
from purowser import Browser

with Browser(agent="my-bot") as browser:
    page = browser.open("https://en.wikipedia.org")      # a background tab owned by this agent
    for node in page.view():                              # the page's interactive elements, each with a ref
        print(node)
    page.type(page.find("searchbox"), "WebKit", submit=True)
    print(page.read()[:500])                              # the page's text
    page.close()
```

The same with `asyncio`:

```python
import asyncio
from purowser import AsyncBrowser

async def main():
    async with AsyncBrowser(agent="my-bot") as browser:
        pages = await asyncio.gather(*(browser.open(u) for u in ["https://example.com", "https://example.org"]))
        print(await asyncio.gather(*(p.title() for p in pages)))

asyncio.run(main())
```

`async with AsyncBrowser(...) as browser` connects on entry and closes on exit; `browser = await
AsyncBrowser.connect(...)` gives a connected browser to close yourself. One connection carries calls side by side,
so several calls awaited together (or made from several threads with `Browser`) run together in the browser.

## Connect an MCP client

`mcp_command()` is the command that starts Purowser's MCP server on this Mac, ready for an MCP client's
configuration; it raises `PurowserError` when Purowser isn't installed.

```python
import json
from purowser import mcp_command

cmd = mcp_command(agent="my-assistant")         # cmd.command, cmd.args
print(json.dumps({"mcpServers": {"purowser": cmd.to_dict()}}, indent=2))
```

Options left out keep the server's defaults; `profile`, `session`, `tools`, `pace` and `app` (a bundle other than
`/Applications/Purowser.app`) are there when needed.

## Agent frameworks

An agent built with Pydantic AI or LangChain gets the browser through that MCP server: its tools, and the
instructions it gives every client. Install the extra for the framework; the plain client needs neither.

```sh
pip install "purowser[pydantic-ai]"     # or "purowser[langchain]"
```

```python
from pydantic_ai import Agent
from purowser.pydantic_ai import PurowserCapability       # a capability

agent = Agent("your-provider:your-model", capabilities=[PurowserCapability(agent="research")])
result = await agent.run("What is the newest release on example.com/releases?")
```

```python
from langchain.agents import create_agent
from purowser.langchain import PurowserMiddleware         # a middleware

with PurowserMiddleware(agent="research") as browser:     # one server until the block ends
    agent = create_agent("your-provider:your-model", middleware=[browser])
    agent.invoke({"messages": [("user", "What is the newest release on example.com/releases?")]})
```

- Both take `mcp_command`'s options (`agent`, `profile`, `session`, `tools`, `pace`, `app`).
- Tools the model turns on later (`more_tools`) are in its next request.
- A step that sends, buys or deletes is held first: the tool answers "not done yet" with what would go out, and the
  same call with `confirm: true` sends it.
- Eager: the tools and the server's instructions are in the model's first request; nothing is loaded later unless
  you name that way.
- `skill=True` adds Purowser's skill (how to do web tasks with its tools) as text after the instructions, from the
  start (`skill="on_demand"` in Pydantic AI: a capability the model loads when a task needs it). `purowser.skill()`
  reads it
  (`name`, `description`, `text`), `purowser.skills_path()` is the folder for a host that loads skills from folders.
- Tested with Pydantic AI 2.84 and LangChain 1.7.

## What a page can do

- **See**: `page.view()` lists interactive elements with refs (the rest of the answer is on the list: `truncated`,
  `state`, `viewport`; `peek=True` for a program that shows the page); `page.find(role, name)` picks one;
  `page.read()` gives the page's text.
- **Act**: `click`, `type`, `press`, `select`, `check`, `scroll`, `hover`, `drag`. A target is a `Node`, a ref
  (`int`), a CSS selector (`str`) or a point in the viewport (`(x, y)`).
- **Forms in one action**: `page.fill_form({"#name": "Alex Doe", "#country": {"label": "Germany"}, "#terms": True})`
  (a `str` is typed, a `bool` sets a checkbox, `{"label"}` / `{"value"}` picks an option).
- **Safe retries**: `page.click(..., request_id="buy-1")` never acts twice for the same id.
- **Results**: actions return an `Action` (`trusted`, `navigated_to`, `dialogs`, …). JavaScript dialogs show up in
  `Action.dialogs` and are answered with `page.dialog(accept, text)`.
- **Events**: `browser.events(timeout=…)` and `browser.watch()` follow what happens in the agent's pages.
- **Everything else**: `browser.call(method, params)` reaches any method of the protocol by name
  (`purowser.protocol.METHODS` lists them).

Errors raise `PurowserError` with the protocol's `kind` (`forbidden`, `ref_stale`, `not_actionable`, …) and a
`reason`.

## What an agent can't do

An agent sees and acts only on its own tabs; the person's tabs stay out of its reach. Saved passwords are typed into
the page by the browser itself: an agent can ask for a sign-in to be filled, never read the password. Steps that are
hard to undo (sending, buying, deleting) can be set to wait for the person's yes.

## Steps that send are held first

A click, a key or a request that sends, posts, buys or deletes doesn't go the first time. It raises
`needs_confirmation`, with what would go out and a key for exactly that. Look at it, then do it again with the key:

```python
from purowser import PurowserError

try:
    page.click(order_button)
except PurowserError as held:
    if held.kind != "needs_confirmation":
        raise
    print(held.data["preview"])          # the button and what its form holds
    page.click(order_button, confirm=held.data["confirm"])
```

`press("Enter")`, `browser.send(url, method="POST", …)` and `browser.replay(…)` work the same way. When
`type(…, submit=True)` is held, the text is typed already: `press("Enter", confirm=…)` sends it. With the person's
`sends` setting on ask (the default), they see the same thing in the browser and say yes before it goes; a headless
browser refuses unless it was started with `--approval sends=allow`.

## License

Apache-2.0.
