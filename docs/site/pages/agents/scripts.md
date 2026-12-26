---
title: Scripts
description: "A JavaScript program that runs inside the browser as the calling agent: a whole task in one call."
icon: code
---
One call replaces a round trip for every step: loops, forms, reading many pages. The script drives the agent's own pages, with the agent's permissions.

| From | How |
|---|---|
| MCP | `run_script` |
| Command line | `pw script file.js [--args JSON]` |
| Python | `browser.run_script(source, args=…)` |
| TypeScript | `browser.runScript(source)` |
| The protocol | `script.run` |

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

Top-level `await` works. Besides JavaScript's own names, a script sees only the ones below.

## The browser

| Call | What it does |
|---|---|
| `browser.open(url?, {reuse?})` | opens a page in a background tab. With `reuse: true`, a tab the agent already has on that address |
| `browser.pages()` | the agent's pages |
| `browser.page(id)` | the page with that id |
| `browser.save(name, value)` | writes a file of the agent's: [What a script collects](#what-a-script-collects-in-a-file) |
| `browser.call(method, params)` | any protocol method. The ones bound to a connection or a session (`hello`, `session.*`, `events.subscribe`, `script.*`) fail with `forbidden` |

## Finding

| Call | What it does |
|---|---|
| `page.find(role, name?)` | the first element with that role whose name equals `name`, else the first whose name holds it, whatever the case. Just after an action it waits up to 1.5 seconds for one to come. Throws `ref_not_found` if there is none |
| `page.findAll(role, name?)` | all of them |
| `page.exists(role, name?)` | whether there is one |

## Acting

A target is what `find` gave, a ref number, a CSS selector, or a point of the window (`{x, y}`).

| Call | What it does |
|---|---|
| `page.click(t)`, `page.dblclick(t)` | presses it |
| `page.hover(t)`, `page.focus(t)` | points at it, or focuses it |
| `page.type(t, text)` | types into it. With `{submit: true}` it then presses Enter |
| `page.fill(t, value)` | sets its value |
| `page.press(key)`, `page.press(t, key)` | presses a key, in that element |
| `page.select(t, label)` | picks an option |
| `page.check(t, checked?)` | ticks or unticks it |
| `page.scroll(t?)` | scrolls |

## Reading and waiting

| Call | What it does |
|---|---|
| `page.read('markdown')` | the main content with its links and tables, as the `read` tool gives it |
| `page.read()` | all of the page's text, plain |
| `page.read({find})` | only the parts with those words |
| `page.view()`, `page.view({find})` | the elements, or those with those words |
| `page.extract(...kinds)` | tables, lists, forms and the page's own data |
| `page.waitFor(text, {timeout_ms, gone})` | waits until the text is there, or gone. It takes as long as the page takes, no longer |
| `page.waitForSelector(css, …)` | the same, for an element |

`page.read('markdown')` gives a PDF page by page, and an XML file, such as a sitemap or a feed, entry by entry. A PDF has no elements to act on.

## The page itself

| Call | What it does |
|---|---|
| `page.navigate(url)`, `back()`, `forward()`, `reload()` | goes there |
| `page.url()`, `page.title()` | says where it is |
| `page.screenshot({full, name})` | a picture as a file in the agent's folder: `{path, width, height, …}`. With `full` it is the whole page. A name ends in `.png` or `.jpg` |
| `page.close()` | closes the tab |
| `page.sleepAfter(secs)` | when the tab sleeps without calls. `null`: never |
| `page.awake()` | wakes it now |

## Everything else

| Name | What it does |
|---|---|
| `args` | what the caller gave the script |
| `result(value)` | what the call returns, as JSON. Called more than once: a list of all the values |
| `log(...values)` | lines that come back in `logs` |
| `assert(condition, message?)` | throws if the condition is false |
| `sleep(ms)` | a plain wait, at most 10 seconds: a site's `Retry-After`. For the page, use `waitFor` |
| `setTimeout(fn, ms, ...args)`, `clearTimeout(id)` | runs `fn` later, while the script goes on |

There is no `setInterval`. A loop that waits says what it waits for, with `waitFor`.

## What a script collects, in a file

A long list or a whole text doesn't have to go through the answer, and so through a model. `browser.save(name, value)` writes it into a new file in the agent's own folder and gives back `{path, bytes}`:

```js
const text = await page.read('markdown');
result(await browser.save('report.md', text));
```

Text is written as it is, anything else as JSON. A name that is taken gets a number: `report (1).md`. One file takes at most 16 MB: more goes into several. A script can write nowhere else.

## Steps that send are held first

A click or a key that sends, posts, buys or deletes throws `needs_confirmation`. `e.data.preview` says what would go out, and the same call with `e.data.confirm` makes the step.

A script checks the preview against its task, or hands it back to its caller:

```js
try {
  await page.click(pay);
} catch (e) {
  if (e.kind !== 'needs_confirmation') throw e;
  assert(e.data.preview.includes('Main Street 12'), 'another address');
  await page.click(pay, { confirm: e.data.confirm });
}
```

`page.dblclick` and `page.press` take `{ confirm }` the same way. A request sent with `browser.call('net.send', {...})` takes it as its `confirm` field. Then [you are asked](sends.md).

## When the page changed under it

A click can load another page. What the script found before is then an element of the old one (`ref_stale`). Within a script, such an element is looked for again, once, and a `log` line says so.

- **What `find` gave** is found the way `find` found it: by role and name.
- **A ref number** is found by what it was when the script first acted on that page by ref: its role, its name, and its key.

The key is the `id` in the markup, or else the field's `name`. One that looks generated, such as a long run of digits, doesn't count.

For a ref number, only the same site counts, and only when exactly one element there matches:

1. the same role and name, and the same key when it had one;
2. or, when the page renamed it (a list whose label counts its rows), the same role and key, if it shows.

A click never goes by the key alone. A press may send or buy, so it acts only on what surely is the same element. If none or several match, the action fails with `ref_stale`.

A CSS selector is used as you gave it. Outside scripts nothing is looked for again.

## Choosing what a list already shows

`page.select` with the option a list already shows does nothing. The result has `already: true`, a `log` line says so, and the page hears no `input` or `change`. The same happens when a person picks the option that is already there.

## Limits

| Parameter | Default | Most | Past it |
|---|---|---|---|
| `timeout_ms` | 60,000 | 600,000 | `script_failed`: "ran out of time" |
| `memory_mb` | 64 | 512 | `script_failed`: "out of memory" |
| `max_actions` | 200 | | the call fails with `limit_exceeded` |
| `max_navigations`: open, navigate, back, forward, reload | 50 | 500 | the call fails with `limit_exceeded`, which names the parameter |

One call takes at most 16 MB and gives at most 16 MB. Past that it fails with `limit_exceeded`, and the script goes on.

No timeout set with `setTimeout` outlasts the script's time.

## Calls side by side

Calls run side by side, and calls on one page keep their order. This loads the pages together:

```js
await Promise.all(urls.map((u) => browser.open(u)));
```

Navigations take turns, so that a script can't ask a site for more than a [background run](background-runs.md#it-goes-easy-on-the-site) may: 3 at a time for the agent, and 6 to one origin at once, then one every 300 ms. A script that opens its pages one after another never waits for a turn.

If a site refuses a page (429 or 503), or a request the page makes itself, the page is asked for again at most twice, after the wait the site named and at half the pace. If it is still refused, you get it as it is. `status` and `refused` say so.

## Errors

An error the browser gives is a `PurowserError`, with `kind` (`ref_not_found`, `not_actionable`, `timeout`…) and `data`.

An error nobody catches fails the call with `script_failed`. Its `data` has:

- `line` and `column` in the script, `stack` and `logs`;
- `page` and `tree`: the page the script used last, as it was then.

## Where it runs

A script runs in a process of its own, in a sandbox: it has no files, no network and no other programs. It reaches the browser only through the agent's own calls, so every rule holds for it too.

Every action of a run is in the agent's journal, with the run's id in `data.script`. The run ends with `script.done` or `script.failed`. `script.cancel` stops one from another connection, long waits included.
