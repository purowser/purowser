// The Pi extension in Pi itself, against a running Purowser, with a scripted model (an endpoint on this Mac that
// speaks the chat-completions protocol: no provider, no account, no network):
//
//   node --experimental-strip-types pi_live.ts <sdk dir> <app bundle> <profile> <fixtures url> <pi program> [dist]
//
// What it must show: the integration is eager. Pi declares the server's tools to the model in the first request, the
// server's instructions are in that request's system prompt, a page opens through Pi's own MCP support, and tools
// the server turns on later are in the next request. The skill is in nothing unless asked for: as text from the
// first request (`skill: true`), or listed Pi's own way (`skill: "listed"`). Pi's settings are a folder made here,
// never the user's. The last word, `dist`, loads the built extension (`dist/pi.js`, what the package ships) in
// place of the source.

import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";

const [sdk, app, profile, site, piProgram, form = "src"] = process.argv.slice(2);
if (!piProgram) throw new Error("usage: pi_live.ts <sdk dir> <app bundle> <profile> <fixtures url> <pi program> [dist]");

type Call = { name: string; arguments: Record<string, unknown> };
type Script = (step: number) => Call[] | undefined;
interface Seen {
  tools: string[];
  system: string;
  last: string;
}
// The run in progress: what the model "says" at each request, and what it was given.
let script: Script = () => undefined;
let seen: Seen[] = [];

function text(content: unknown): string {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) return content.map((part) => (typeof part?.text === "string" ? part.text : "")).join("");
  return "";
}

const endpoint = createServer((request, response) => {
  let body = "";
  request.on("data", (chunk) => (body += chunk));
  request.on("end", () => {
    if (!request.url?.endsWith("/chat/completions")) {
      response.writeHead(404).end();
      return;
    }
    const asked = JSON.parse(body);
    const step = seen.length;
    seen.push({
      tools: (asked.tools ?? []).map((t: any) => t.function?.name ?? t.name),
      system: asked.messages.filter((m: any) => m.role === "system" || m.role === "developer").map((m: any) => text(m.content)).join("\n"),
      last: text(asked.messages.at(-1)?.content),
    });
    const calls = script(step);
    const delta = calls
      ? { role: "assistant", tool_calls: calls.map((c, index) => ({ index, id: `call_${step}_${index}`, type: "function", function: { name: c.name, arguments: JSON.stringify(c.arguments) } })) }
      : { role: "assistant", content: "done" };
    const chunk = (d: object, finish: string | null) => ({ id: `scripted-${step}`, object: "chat.completion.chunk", created: 0, model: "scripted", choices: [{ index: 0, delta: d, finish_reason: finish }] });
    if (asked.stream) {
      response.writeHead(200, { "content-type": "text/event-stream" });
      response.write(`data: ${JSON.stringify(chunk(delta, null))}\n\n`);
      response.write(`data: ${JSON.stringify({ ...chunk({}, calls ? "tool_calls" : "stop"), usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } })}\n\n`);
      response.end("data: [DONE]\n\n");
    } else {
      response.writeHead(200, { "content-type": "application/json" });
      response.end(JSON.stringify({ id: `scripted-${step}`, object: "chat.completion", created: 0, model: "scripted", choices: [{ index: 0, message: delta, finish_reason: calls ? "tool_calls" : "stop" }], usage: { prompt_tokens: 1, completion_tokens: 1, total_tokens: 2 } }));
    }
  });
});

function check(condition: unknown, what: string): asserts condition {
  if (!condition) throw new Error(what);
}

await new Promise<void>((resolve) => endpoint.listen(0, "127.0.0.1", resolve));
const port = (endpoint.address() as AddressInfo).port;
const work = mkdtempSync(join(tmpdir(), "pw-pi-live-"));

/** One run of Pi with the extension made with `options`, the model saying what `says` gives: what the model was given. */
async function run(name: string, options: Record<string, unknown>, says: Script, requests: number): Promise<Seen[]> {
  script = says;
  seen = [];
  const folder = join(work, name);
  mkdirSync(join(folder, "agent"), { recursive: true });
  mkdirSync(join(folder, "cwd"));
  const extension = join(folder, "extension.ts");
  writeFileSync(
    extension,
    `import { purowser } from ${JSON.stringify(form === "dist" ? join(sdk, "dist", "pi.js") : join(sdk, "src", "pi.ts"))};
const browser = purowser(${JSON.stringify({ app, profile, agent: "it-pi", ...options })});
export default function (pi: any) {
  pi.registerProvider("scripted", {
    name: "Scripted", baseUrl: "http://127.0.0.1:${port}/v1", apiKey: "none", api: "openai-completions",
    models: [{ type: "chat", id: "scripted", name: "Scripted", reasoning: false, input: ["text"],
      cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 }, contextWindow: 128000, maxTokens: 4096 }],
  });
  browser(pi);
}
`,
  );
  const pi = spawn(piProgram, ["-p", "go", "--provider", "scripted", "--model", "scripted", "--no-session", "-e", extension], {
    cwd: join(folder, "cwd"),
    env: { ...process.env, PI_CODING_AGENT_DIR: join(folder, "agent"), PI_OFFLINE: "1", PI_SKIP_VERSION_CHECK: "1" },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let out = "";
  let err = "";
  pi.stdout.on("data", (d) => (out += d));
  pi.stderr.on("data", (d) => (err += d));
  const timer = setTimeout(() => pi.kill(), 120_000);
  const code: number | null = await new Promise((resolve) => pi.on("exit", resolve));
  clearTimeout(timer);
  const said = `${name}: pi said: ${out.trim().slice(-300)} | ${err.trim().slice(-600)}`;
  check(code === 0, `pi ended with ${code}; ${said}`);
  check(seen.length === requests, `${seen.length} model requests, not ${requests}; ${said}`);
  check(out.trim().endsWith("done"), said);
  return seen;
}

const ours = (s: Seen) => s.tools.filter((t) => t.startsWith("mcp__purowser__")).map((t) => t.slice("mcp__purowser__".length)).sort();
// Pi lists skills as XML: the description's apostrophes are written as entities there.
const listed = (s: Seen) => s.system.includes("<name>purowser</name>") && s.system.includes("How to do web tasks with the Purowser browser");
const SKILL_TEXT = "# Working in Purowser";
const quiet: Script = () => undefined;

try {
  // By default: tools and instructions in the first request, a page, tools that came on in the next request.
  const first = await run(
    "default",
    {},
    (step) => {
      if (step === 0) return [{ name: "mcp__purowser__open_page", arguments: { url: `${site}/page?title=Shop`, then: "read" } }];
      if (step === 1) return [{ name: "mcp__purowser__more_tools", arguments: { enable: ["research"] } }];
      return undefined;
    },
    3,
  );
  check(JSON.stringify(ours(first[0])) === JSON.stringify(["close_page", "list_pages", "more_tools", "open_page", "read", "run_script", "view"]), `tools in the first request: ${first[0].tools}`);
  check(first[0].tools.includes("read") && first[0].tools.includes("bash"), `Pi's own tools are gone: ${first[0].tools}`);
  check(first[0].system.includes("Drive the Purowser browser"), "the server's instructions are not in the first request's system prompt");
  check(first[0].system.includes("mcp__purowser__<tool>"), "the note on the tools' names");
  check(!listed(first[0]) && !first[0].system.includes(SKILL_TEXT), "the skill is there without being asked for");
  check(first[1].last.includes("Shop"), `the page that opened: ${first[1].last.slice(0, 200)}`);
  check(ours(first[2]).includes("extract") && ours(first[2]).includes("site_files"), `after more_tools: ${ours(first[2])}`);

  // The skill asked for: its text is in the first request's system prompt, after the instructions.
  const direct = await run("skill", { skill: true }, quiet, 1);
  const at = (needle: string) => direct[0].system.indexOf(needle);
  check(at("Drive the Purowser browser") >= 0 && at(SKILL_TEXT) > at("Drive the Purowser browser"), "the skill's text after the instructions");
  check(!listed(direct[0]), "the skill is listed for later as well");

  // Pi's own way, by name: listed, its text not in the prompt.
  const later = await run("listed", { skill: "listed" }, quiet, 1);
  check(listed(later[0]) && !later[0].system.includes(SKILL_TEXT), "the skill listed Pi's way");
  check(later[0].system.includes("Drive the Purowser browser"), "the instructions with a listed skill");

  console.log(`pi ok: 3 runs, ${first[0].tools.length} tools in the first request, ${first[2].tools.length} after more_tools`);
} finally {
  endpoint.close();
  rmSync(work, { recursive: true, force: true });
}
