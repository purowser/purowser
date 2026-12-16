// The conformance scenario (crates/pw-stress/conformance/scenario.json) through the TypeScript SDK.
// Usage: node conformance.ts <profile> <base url> <scenario.json>   (run from source: Node strips the types)

import { readFileSync } from "node:fs";
import { Browser, type Page } from "../src/index.ts";

const [profile, base, scenarioPath] = process.argv.slice(2);
const steps = JSON.parse(readFileSync(scenarioPath, "utf8")).steps as Array<Record<string, string | boolean>>;
const browser = await Browser.connect({ agent: "conformance-ts", profile });
let page: Page | undefined;
for (const step of steps) {
  const s = (k: string) => String(step[k] ?? "");
  switch (step.op) {
    case "open":
      page = await browser.open(base + s("path"));
      break;
    case "type": {
      const node = await page!.find(s("role"), s("name"));
      await page!.type(node, s("text"), { clear: step.clear === true });
      break;
    }
    case "press":
      await page!.press(s("key"));
      break;
    case "wait":
      await page!.waitForText(s("text"));
      break;
    case "read_contains":
      if (!(await page!.read()).includes(s("text"))) throw new Error(`read lacks ${s("text")}`);
      break;
    case "close":
      await page!.close();
      page = undefined;
      break;
    default:
      throw new Error(`unknown step ${String(step.op)}`);
  }
}
// What only this client adds over the scenario: typing with submit, and two pages opened at once.
const first = String(steps[0].path);
const [a, b] = await Promise.all([browser.open(base + first), browser.open(base + first)]);
if (a.id === b.id) throw new Error("two opens gave one page");
const field = await a.find("textbox", "Query");
await a.type(field, "submitted-by-ts", { submit: true, clear: true });
await a.waitForText("submitted submitted-by-ts");
// The rest of the API answers with the protocol's shapes (calls that change nothing outside this agent).
await browser.note("conformance", "typescript");
if (!Array.isArray(await browser.notes())) throw new Error("notes");
if (!Array.isArray(await browser.rules())) throw new Error("rules");
if (!Array.isArray(await browser.workflows())) throw new Error("workflows");
if (!Array.isArray(await browser.challenges())) throw new Error("challenges");
if (!Array.isArray((await browser.requests({ page: a })).exchanges)) throw new Error("requests");
await a.sleepAfter(600);
if (typeof (await a.awake()) !== "boolean") throw new Error("awake");
await a.observe(false);
await Promise.all([a.close(), b.close()]);
browser.close();
console.log("conformance ok");
