# purowser (TypeScript)

Drive the Purowser browser from Node (22.6 or newer; Bun and Deno untested). No dependencies.

Start the browser with agent control on (**Purowser → Allow Agent Control**, or `--control`), then:

```ts
import { Browser } from "purowser";

const browser = await Browser.connect({ agent: "my-bot" });
const page = await browser.open("https://duckduckgo.com");   // a background tab owned by this agent
for (const node of await page.view()) console.log(String(node));  // interactive elements with refs
await page.type(await page.find("combobox"), "rust webkit", { submit: true });
console.log((await page.read()).slice(0, 500));
await page.close();
browser.close();
```

- Targets: a `Node`, a ref (`number`), a CSS selector (`string`) or a viewport point (`[x, y]`).
- Actions resolve to an `Action` (`trusted`, `navigatedTo`, `dialogs`, …); errors reject with `PurowserError`, whose
  `kind` is the protocol's (`forbidden`, `ref_stale`, `not_actionable`, …).
- One connection carries calls side by side: `Promise.all` of several runs them together in the browser.
- `browser.call(method, params)` reaches every method of the protocol, typed: `params` and the result come from the
  types in `purowser/protocol`, generated from the protocol's schema.
- Events: `browser.events()` polls; `browser.subscribe()` then `for await (const e of browser.stream())` pushes.
- `browser.runScript(source)` runs a task's steps in the browser in one call.
- The same methods as the Python client, in camelCase: notes, network (`requests`, `intercept`, `replay`, `send`),
  workflows (`learnWorkflow`, `runWorkflow`), challenges, credentials (`fillCredential`), `fillForm`, `copyImage` /
  `paste`, `dialog`, `sleepAfter`.

Build: `npm install && npm run build` (to `dist/`). Tests without a browser: `npm test`. The protocol's reference is in
`docs/reference/protocol.md` of the Purowser repository.
