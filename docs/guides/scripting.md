# Scripts

`script.run` runs a JavaScript program as the calling agent, inside the browser.
- One call replaces a round trip per step: loops, forms, scraping many pages.
- It runs in a separate worker process, QuickJS-ng, under an OS sandbox. It has no files, network or processes of its own.
- It reaches the browser only through the agent's own protocol methods, with the agent's permissions.

Clients:
- MCP `run_script`;
- `pw script file.js [--args JSON]`;
- Python `browser.run_script(source, args=…)`.

## Example
```js
const page = await browser.open(args.base + '/search');
const box = await page.find('searchbox', 'Search');
await page.type(box, args.query);
await page.press('Enter');
await page.waitFor('results');
const rows = (await page.extract('table')).tables[0].rows;
log(`found ${rows.length}`);
result(rows.slice(0, 5));
```

## API
Top-level `await` works. The script sees only these names besides the JavaScript built-ins.

| | |
|---|---|
| `args` | Whatever `script.run` was given as `args` |
| `browser.open(url?, {reuse?})` | A new page of the agent (background tab) → `Page`; with `reuse: true`, the agent's tab already on that URL instead |
| `browser.pages()` | The agent's pages |
| `browser.page(id)` | A `Page` for a known page id |
| `browser.call(method, params)` | Any protocol method, except connection- and session-bound ones (`hello`, `session.*`, `events.subscribe`, `script.*`), which fail with `forbidden` |
| `page.find(role, name?)` | The first element with that role whose name equals, then contains, `name` (case-insensitive). Throws `ref_not_found` if there is none. |
| `page.findAll(role, name?)`, `page.exists(role, name?)` | |
| `page.click(t)`, `dblclick`, `hover`, `focus` | `t`: a node from `find`, a ref number, or a CSS selector |
| `page.type(t, text)`, `page.fill(t, value)`, `page.press(key)`, `page.select(t, label)`, `page.check(t, checked?)`, `page.scroll(t?)` | |
| `page.waitFor(text, {timeout_ms, gone})`, `page.waitForSelector(css, …)` | How to wait for the page: as long as the page takes, no longer |
| `page.read(format?)`, `page.view(options?)`, `page.extract(...kinds)` | Text / Markdown, the semantic tree, structured data |
| `page.navigate(url)`, `back()`, `forward()`, `reload()`, `close()`, `url()`, `title()` | |
| `page.sleepAfter(secs)`, `page.awake()` | When the tab sleeps without calls (`null`: never), and waking it now (`page.sleep_after`, `page.awake`) |
| `log(...values)` | Lines returned in `logs` |
| `assert(condition, message?)` | Throws if the condition is false |
| `sleep(ms)` | A plain wait, at most 10 s (a site's `Retry-After`); for the page, wait with `waitFor` |
| `setTimeout(fn, ms, ...args)`, `clearTimeout(id)` | A timeout: `fn` runs after `ms` while the script goes on; no wait outlasts the script's time (it then ends as out of time). There is no `setInterval`: a loop that waits says what it waits for (`waitFor`) |
| `result(value)` | What `script.run` returns (JSON) |

Errors from the browser are `PurowserError` with `kind` (`ref_not_found`, `not_actionable`, `timeout`, …) and `data`.

### Steps that send are held first
A click or a key that sends, posts, buys or deletes throws `needs_confirmation`: `e.data.preview` says what would go
out, and the same call with `e.data.confirm` makes the step. A script checks the preview against its task, or hands
it back to its caller:
```js
try {
  await page.click(pay);
} catch (e) {
  if (e.kind !== 'needs_confirmation') throw e;
  assert(e.data.preview.includes('Rua do Exemplo 12'), 'another address than asked for');
  await page.click(pay, { confirm: e.data.confirm });
}
```
`page.dblclick` and `page.press` take `{ confirm }` the same way; a request sent with
`browser.call('net.send', {...})` takes it as its `confirm` field.

### Elements from before the page changed
A pick or a click can load another page, and what the script found before it is then of the old one (`ref_stale`).
Within a script such an element is looked for again on the page as it is now, once, and a `log` line says so:
- a node from `find()` as `find()` finds it (its role and name);
- a ref number by what it was when the script first acted on that page by ref: its role, its name and its key (the
  `id` the markup gives it, else its form `name`; one that looks generated, such as a long run of digits, doesn't
  count). Only on the same site, and only when exactly one element there now matches: the same role and name (and
  the same key when it had one), or, when the page renamed it (a list whose label counts its rows), the same role
  and key, shown. A click or double click is never matched by its key alone: a press may send or buy, so it acts
  only on what surely is the same element. None or several: the action fails with `ref_stale` as before.

A selector is used as given. Outside scripts nothing is looked for again: each call answers with the page as it is.

### The option a list already shows
`page.select` of the option its list shows picks nothing: the result has `already: true`, the page hears no
`input` or `change` (a person's choice of the item a menu shows changes nothing either), and a `log` line says so.

## Limits
| Parameter | Default | Exceeded |
|---|---|---|
| `timeout_ms` | 60 000 (max 600 000) | `script_failed`: "ran out of time" |
| `memory_mb` | 64 (max 512) | `script_failed`: "out of memory" |
| `max_actions` (`act.*`) | 200 | The call fails with `limit_exceeded` |
| `max_navigations` (open / navigate / back / forward / reload) | 50 (max 500) | The call fails with `limit_exceeded`, naming the parameter |

## Calls side by side
A script's calls run side by side, as a client's do: `await Promise.all(urls.map((u) => browser.open(u)))` loads the
pages together. Calls on one page keep their order.

Navigations take turns, so a script can't ask a site for more than a background run may
([workflows](workflows.md), "Load on the site"): 3 at a time for the agent, 6 to an origin at once and then one every
300 ms. A script that opens its pages one after another never waits for a turn.

A page the site refused (429 or 503), or whose own data request it refused, is asked for again at most twice, after
the wait the site named and at half the pace. Still refused, it is handed over as it is: `status` and `refused` in
its answer say so. (A workflow's runner makes its calls one at a time.)

`script.cancel {script}` stops a run from another connection; long waits stop too.

## Errors and the journal
- An uncaught error fails the call with `script_failed`. `data` carries:
  - `line` / `column` in the script, `stack` and `logs`;
  - `page` and `tree`: the page the script last used, as it was then.
- Every action of a run is in the agent's journal with `data.script` = the run's id. The run ends with `script.done` or `script.failed`.
