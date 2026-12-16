# purowser (Python)

Drive the Purowser browser from Python. Standard library only, Python ≥ 3.9 (tested on 3.10–3.13); synchronous (`Browser`, `Page`)
and `asyncio` (`AsyncBrowser`, `AsyncPage`) with the same methods.

Start the browser with agent control enabled (`--control`), then:

```python
from purowser import Browser

with Browser(agent="my-bot") as browser:
    page = browser.open("https://duckduckgo.com")      # a background tab owned by this agent
    for node in page.view():                             # interactive elements with refs
        print(node)
    page.type(page.find("combobox"), "rust webkit", submit=True)
    print(page.read()[:500])
    page.close()
```

- Targets: a `Node`, a ref (`int`), a CSS selector (`str`) or a viewport point (`(x, y)`).
- Actions return an `Action` (`trusted`, `navigated_to`, `dialogs`, …); errors raise `PurowserError` with the
  protocol's `kind` (`forbidden`, `ref_stale`, `not_actionable`, …) and `reason`.
- `page.fill_form({"#name": "Alex Doe", "#country": {"label": "Germany"}, "#terms": True})` fills a form as one
  action that settles once (a `str` is typed, a `bool` sets a checkbox, `{"label"}` / `{"value"}` picks an option).
- `page.click(..., request_id="buy-1")` is safe to retry: the same id never acts twice.
- `browser.events(timeout=…)` / `browser.watch()` follow what happens in the agent's pages; JS dialogs show up in
  `Action.dialogs` and are answered with `page.dialog(accept, text)`.

Install locally with `pip install -e sdk/python`, or copy the `purowser/` package.

## Several calls at once
One connection carries calls side by side: each request goes out at once and waits only for its own answer. Call
from several threads, or `await` several calls together:

```python
import asyncio
from purowser import AsyncBrowser

async def main():
    async with await AsyncBrowser.connect(agent="my-bot") as browser:
        pages = await asyncio.gather(*(browser.open(u) for u in ["https://example.com", "https://example.org"]))
        print(await asyncio.gather(*(p.title() for p in pages)))

asyncio.run(main())
```

## Types
`purowser.protocol` has every method's params and result as `TypedDict`s, generated from the protocol's schema
(`purowser.protocol.METHODS` lists them); `browser.call(method, params)` reaches any method by name.

The async client (`purowser/_async_api.py`) is the one source of the methods: the sync client is generated from it
(`python3 tools/unasync.py`; a test checks it is current). Tests without a browser:
`python3 -m unittest discover -s tests -p 'test_*.py'`.
