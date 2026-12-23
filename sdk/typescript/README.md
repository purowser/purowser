# Purowser for TypeScript

Purowser is a browser for macOS built for people and their agents together. An agent works in tabs of its own, in
the background, while the person keeps browsing; it opens pages, sees what is on them, acts on them as a person
would (real clicks and keystrokes) and reads them. This package is the TypeScript client for Purowser's control
protocol. Its documentation is at <https://purowser.com/docs/sdks/typescript/>.

- No dependencies.
- Every protocol method typed: params and results come from the protocol's schema.
- Events polled or pushed.

## Requirements

- [Purowser](https://purowser.com) for macOS (14 or later), running, with **Purowser → Allow Agent Control** on.
- Node 22.6 or later.

## Install

```sh
npm install purowser
```

## Quick start

```ts
import { Browser } from "purowser";

const browser = await Browser.connect({ agent: "my-bot" });
const page = await browser.open("https://en.wikipedia.org");     // a background tab owned by this agent
for (const node of await page.view()) console.log(String(node));  // the page's interactive elements, with refs
await page.type(await page.find("searchbox"), "WebKit", { submit: true });
console.log((await page.read()).slice(0, 500));                    // the page's text
await page.close();
browser.close();
```

One connection carries calls side by side: `Promise.all` of several calls runs them together in the browser.

## Connect an MCP client

`mcpCommand()` is the command that starts Purowser's MCP server on this Mac, ready for an MCP client's
configuration; it throws `PurowserError` when Purowser isn't installed.

```ts
import { mcpCommand } from "purowser";

const { command, args } = mcpCommand({ agent: "my-assistant" });
console.log(JSON.stringify({ mcpServers: { purowser: { command, args } } }, null, 2));
```

Options left out keep the server's defaults; `profile`, `session`, `tools`, `pace` and `app` (a bundle other than
`/Applications/Purowser.app`) are there when needed.


## Pi

The package is a Pi package: its extension gives Pi the browser.

```sh
pi install npm:purowser      # or, for one run: pi -e npm:purowser
```

Pi then has the browser's tools (`mcp__purowser__<tool>`, through Pi's own MCP support, declared to the model like
Pi's own) and the instructions the server gives every client in its system prompt, both from the first prompt:
nothing is left to be found later.

With options, use an extension of your own in place of the installed package (both together fail: Pi refuses a
second server of the same name). In `~/.pi/agent/extensions/purowser/`, run `npm install purowser` and write
`index.ts`:

```ts
import { purowser } from "purowser/pi";

export default purowser({ agent: "research", tools: "core", exposure: "direct" });
```

- `mcpCommand`'s options (`agent`, default `pi`; `profile`, `session`, `tools`, `pace`, `app`), and `name` (the
  server's name in Pi), `exposure` (`direct` by default; `codemode` and `deferred` put the tools off until asked
  for), `instructions` (on by default) and `skill` (off by default; `true` adds Purowser's skill as text after the
  instructions, `"listed"` offers it Pi's own way: `/skill:purowser`, read when a task needs it).
- Needs a Pi whose extensions can register MCP servers, and Purowser for macOS; where either is missing the
  extension does nothing. Nothing of Pi's is a dependency of this package.
- `skill()` reads the skill (`name`, `description`, `text`), `skillsPath()` is the folder for a host that loads
  skills from folders, and `mcpInstructions(command)` asks the server for its instructions.
- Tested with Pi 1.11.

## What a page can do

- **See**: `page.view()` lists interactive elements with refs (the rest of the answer is on the array: `truncated`,
  `state`, `viewport`; `peek: true` for a program that shows the page); `page.find(role, name)` picks one;
  `page.read()` gives the page's text.
- **Act**: `click`, `type`, `press`, `select`, `check`, `scroll`, `hover`, `drag`. A target is a `Node`, a ref
  (`number`), a CSS selector (`string`) or a point in the viewport (`[x, y]`).
- **Forms in one action**: `page.fillForm([["#name", "Alex Doe"], ["#country", { label: "Germany" }], ["#terms", true]])`.
- **Results**: actions resolve to an `Action` (`trusted`, `navigatedTo`, `dialogs`, …). JavaScript dialogs are
  answered with `page.dialog(accept, text)`.
- **Events**: `browser.events()` polls; `await browser.subscribe()` then `for await (const e of browser.stream())`
  pushes.
- **A task's steps in one call**: `browser.runScript(source)` runs them inside the browser.
- **Everything else**: `browser.call(method, params)` reaches any method of the protocol, typed.

Errors reject with `PurowserError`, whose `kind` is the protocol's (`forbidden`, `ref_stale`, `not_actionable`, …).

## What an agent can't do

An agent sees and acts only on its own tabs; the person's tabs stay out of its reach. Saved passwords are typed into
the page by the browser itself: an agent can ask for a sign-in to be filled, never read the password. Steps that are
hard to undo (sending, buying, deleting) can be set to wait for the person's yes.

## Steps that send are held first

A click, a key or a request that sends, posts, buys or deletes doesn't go the first time. It rejects with
`needs_confirmation`, with what would go out and a key for exactly that. Look at it, then do it again with the key:

```ts
try {
  await page.click(orderButton);
} catch (held) {
  if (!(held instanceof PurowserError) || held.kind !== "needs_confirmation") throw held;
  console.log(held.data.preview); // the button and what its form holds
  await page.click(orderButton, { confirm: held.data.confirm as string });
}
```

`press("Enter")`, `browser.send(url, { method: "POST", … })` and `browser.replay(…)` work the same way. When
`type(…, { submit: true })` is held, the text is typed already: `press("Enter", { confirm })` sends it. With the
person's `sends` setting on ask (the default), they see the same thing in the browser and say yes before it goes; a
headless browser refuses unless it was started with `--approval sends=allow`.

## License

Apache-2.0.
