// Builds the assistant's pi bundle (`../src/assistant/pi.js`) from the pinned packages, checks it by running a whole
// scripted agent turn in it, and writes the notices of what it contains (`../src/assistant/pi.licenses.txt`).
// Run through `cargo xtask assistant-pi` (which installs the locked packages first, without their install scripts).
import { build } from "esbuild";
import { copyFileSync, existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const here = dirname(fileURLToPath(import.meta.url));
const out = join(here, "../src/assistant/pi.js");
const notices = join(here, "../src/assistant/pi.licenses.txt");

// `ignoreAnnotations`: pi's packages are marked free of side effects, and with that esbuild left one of their
// modules uninitialised for this set of imports (`new ModelsImpl` on undefined). The check below is what
// tells whether a bundle is whole, with or without it.
const result = await build({
  entryPoints: [join(here, "entry.js")],
  bundle: true,
  platform: "browser",
  format: "iife",
  minify: true,
  ignoreAnnotations: true,
  metafile: true,
  legalComments: "none",
  outfile: out,
  logLevel: "warning",
});

// The check: the bundle in a context of its own, a scripted model, one tool, the events a chat draws.
const names = ["console", "fetch", "Headers", "Request", "Response", "URL", "URLSearchParams", "TextEncoder",
  "TextDecoder", "AbortController", "AbortSignal", "setTimeout", "clearTimeout", "setInterval", "clearInterval",
  "queueMicrotask", "crypto", "performance", "structuredClone", "atob", "btoa", "ReadableStream", "WritableStream",
  "TransformStream", "Blob", "FormData", "EventTarget", "Event"];
const sandbox = Object.fromEntries(names.map((n) => [n, globalThis[n]]));
sandbox.globalThis = sandbox.self = sandbox.window = sandbox;
vm.createContext(sandbox);
vm.runInContext(readFileSync(out, "utf8"), sandbox, { filename: "pi.js" });
const pi = sandbox.pwPi;
const { scripted } = pi;
const faux = scripted.provider({ tokensPerSecond: 2000 });
const models = pi.createModels();
models.setProvider(faux.provider);
faux.setResponses([
  scripted.message([scripted.toolCall("read_page", {})], { stopReason: "toolUse" }),
  scripted.message([scripted.text("A kettle, 37 euros.")]),
]);
const agent = new pi.Agent({
  initialState: { systemPrompt: "check", model: faux.getModel() },
  streamFn: (model, context, options) => models.streamSimple(model, context, options),
});
agent.state.tools = [{
  name: "read_page", label: "Read this page", description: "The page",
  parameters: { type: "object", properties: {} },
  execute: async () => ({ content: [{ type: "text", text: "Kettle K-417, 37 euros" }], details: { bytes: 22 } }),
}];
const seen = { tools: [], text: "" };
agent.subscribe((event) => {
  if (event.type === "tool_execution_start") seen.tools.push(event.toolName);
  if (event.type === "message_update" && event.assistantMessageEvent.type === "text_delta") seen.text += event.assistantMessageEvent.delta;
});
await agent.prompt("What is this?");
if (seen.tools.join() !== "read_page" || seen.text !== "A kettle, 37 euros.") {
  console.error("the bundle's scripted turn went wrong:", JSON.stringify(seen));
  process.exit(1);
}
if (pi.codex.api === undefined || Object.keys(pi.codex.models).length === 0 || pi.openrouter.api === undefined || Object.keys(pi.openrouter.models).length === 0) {
  console.error("the bundle lacks a provider piece");
  process.exit(1);
}

// Code mode: the QuickJS wasm next to the bundle (the browser serves it), and a script that calls a tool, run in it.
const wasmFrom = join(here, "node_modules/quickjs-wasi/quickjs.wasm");
const wasmTo = join(here, "../src/assistant/quickjs.wasm");
copyFileSync(wasmFrom, wasmTo);
{
  const codemode = new pi.codemode.InlineCodemodeSandbox({
    // Compiled in the bundle's own context: a module from this one isn't a module there.
    wasm: vm.runInContext("new WebAssembly.Module(__quickjs)", Object.assign(sandbox, { __quickjs: new Uint8Array(readFileSync(wasmTo)) })),
    tools: [{ name: "add", description: "a + b", execute: async ({ a, b }) => a + b }],
  });
  const run = await codemode.execute("const r = await tools.add({ a: 2, b: 3 }); text('sum ' + r); return r * 10;");
  await codemode.close?.();
  const said = (run.output || []).map((o) => o.text).join("");
  if (!run.ok || run.value !== 50 || said !== "sum 5") {
    console.error("code mode went wrong:", JSON.stringify(run));
    process.exit(1);
  }
}

// The notices: every package with code in the bundle, its version and its license text.
const packages = new Map();
for (const input of Object.keys(result.metafile.outputs[Object.keys(result.metafile.outputs)[0]].inputs)) {
  const at = input.lastIndexOf("node_modules/");
  if (at < 0) continue;
  const rest = input.slice(at + "node_modules/".length).split("/");
  const name = rest[0].startsWith("@") ? rest[0] + "/" + rest[1] : rest[0];
  packages.set(name, join(here, "node_modules", name));
}
let text = "The assistant's pi bundle (pi.js) contains code from these packages. Generated by cargo xtask assistant-pi.\n";
for (const [name, dir] of [...packages].sort()) {
  const manifest = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  // A package that ships no license file: the text from its repository, kept in `licenses/` (pi's packages share one).
  const shipped = readdirSync(dir).find((f) => /^licen[sc]e/i.test(f));
  const kept = join(here, "licenses", (name.startsWith("@earendil-works/pi-") ? "pi" : name.replace("/", "__")) + ".txt");
  const file = shipped ? join(dir, shipped) : kept;
  if (!existsSync(file)) {
    console.error(`no license text for ${name}: add it to licenses/`);
    process.exit(1);
  }
  text += `\n${"=".repeat(78)}\n${name} ${manifest.version} (${manifest.license})\n${"=".repeat(78)}\n`;
  text += readFileSync(file, "utf8").trim() + "\n";
}
writeFileSync(notices, text);
const size = readFileSync(out).length;
console.log(`pi.js: ${size} bytes, ${packages.size} packages (${[...packages.keys()].sort().join(", ")}); scripted turn ok`);
