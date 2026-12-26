---
title: TypeScript
description: "The TypeScript client. No dependencies, every method typed, and events polled or pushed."
icon: TS
---
## Before you start

- Purowser on this Mac, open, with **Purowser → Allow Agent Control** on.
- Node 22.6 or newer.

```sh
npm install purowser
```

## Quick start

```ts
import { Browser } from "purowser";

const browser = await Browser.connect({ agent: "my-bot" });
// A background tab of this agent
const page = await browser.open("https://en.wikipedia.org");
// What can be acted on, each with a ref
for (const node of await page.view()) console.log(String(node));
await page.type(await page.find("searchbox"), "WebKit", { submit: true });
// The page's text
console.log((await page.read()).slice(0, 500));
await page.close();
browser.close();
```

One connection carries calls side by side. `Promise.all` of several calls runs them together in the browser.

## See

| Call | What it gives |
|---|---|
| `page.view()` | the elements to act on, each with a ref |
| `page.find(role, name)` | one of them |
| `page.read()` | the page's text |
| `page.screenshot()` | a picture of what is on the screen; `{ full: true }`: of the whole page |

`view()` gives an array, and the rest of the answer is on it: `truncated` when there are more elements than these, `state`, `viewport`, `outline` and more. `screenshot()` gives a `Buffer` with a `state` and a `viewport` of its own.

**Show the page beside your program.** Take both, and draw the elements' boxes on the picture while the two agree:

```ts
const seen = await page.view({ peek: true });
const picture = await page.screenshot();
const same = picture.state === seen.state
  && String(picture.viewport) === String(seen.viewport);
if (same) {
  const scale = picture.width / seen.viewport![0];
  const boxes = seen.map((node) => node.box.map((n) => n * scale));
}
```

`peek: true` keeps your look out of the agent's: its own next look still tells it every change. `picture.state` is missing when the page changed while the picture was taken.

## Act

`click`, `type`, `press`, `select`, `check`, `scroll`, `hover` and `drag`. A target is one of:

- what `view` or `find` gave;
- a ref, as a `number`;
- a CSS selector, as a `string`;
- a point in the page's view, as `[x, y]`.

An action resolves to an `Action`: `trusted`, `navigatedTo`, `dialogs` and more.

**A whole form in one action.** A text is typed, `true` or `false` sets a box, and `{ label }` or `{ value }` picks an option:

```ts
await page.fillForm([
  ["#name", "Alex Doe"],
  ["#country", { label: "Germany" }],
  ["#terms", true],
]);
```

**A page's dialog** is in `dialogs`. Answer it with `page.dialog(accept, text)`.

**A whole task in one call.** `browser.runScript(source)` runs a [script](../agents/scripts.md) inside the browser.

## Steps that send are held first

A click, a key or a request that sends, posts, buys or deletes doesn't go the first time. It rejects with `needs_confirmation`, with what would go out and a key for exactly that. Look at it, then do it again with the key:

```ts
try {
  await page.click(orderButton);
} catch (held) {
  if (!(held instanceof PurowserError)) throw held;
  if (held.kind !== "needs_confirmation") throw held;
  console.log(held.data.preview); // the button, and what its form holds
  await page.click(orderButton, { confirm: held.data.confirm as string });
}
```

`press("Enter")`, `browser.send(url, { method: "POST", … })` and `browser.replay(…)` work the same way.

When `type(…, { submit: true })` is held, the text is typed already. `press("Enter", { confirm })` sends it.

After that, the person is asked in the browser, unless they set it otherwise. A headless browser refuses, unless it was started with `--approval sends=allow`. See [Before an agent sends](../agents/sends.md).

## Follow what happens

`browser.events()` polls. To have events pushed:

```ts
await browser.subscribe();
for await (const e of browser.stream()) console.log(e.kind);
```

## Everything else

`browser.call(method, params)` reaches any method of the [protocol](../reference/protocol.md), typed.

## Errors

A call rejects with a `PurowserError`. Its `kind` is the protocol's: `forbidden`, `ref_stale`, `not_actionable` and so on. [Errors](../reference/errors.md) says what each means and what to do.

## Connect an MCP client

`mcpCommand()` gives the command that starts Purowser's MCP server, ready for a client's configuration. It throws `PurowserError` when Purowser isn't installed.

```ts
import { mcpCommand } from "purowser";

const { command, args } = mcpCommand({ agent: "my-assistant" });
const config = { mcpServers: { purowser: { command, args } } };
console.log(JSON.stringify(config, null, 2));
```

It also takes `profile`, `session`, `tools`, `pace` and `app`, for a copy of Purowser that isn't in Applications. What you leave out keeps the server's default. `mcpInstructions(command)` asks the server for its instructions.

The package is also a [Pi extension](frameworks.md#pi).
