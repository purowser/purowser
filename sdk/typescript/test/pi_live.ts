// The Pi extension in Pi itself, against a running Purowser, with a scripted model (an endpoint on this Mac that
// speaks the chat-completions protocol: no provider, no account, no network):
//
//   node --experimental-strip-types pi_live.ts <sdk dir> <app bundle> <profile> <fixtures url> <pi program>
//
// What it must show: Pi declares the server's tools to the model, the server's instructions and the skill's listing
// are in the system prompt, a page opens through Pi's own MCP support, and tools the server turns on later are in the
// next request. Pi's settings are a folder made here, never the user's.

import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";

// A sixth word, `dist`, loads the built extension (`dist/pi.js`, what the package ships) in place of the source.
const [sdk, app, profile, site, piProgram, form = "src"] = process.argv.slice(2);
if (!piProgram) throw new Error("usage: pi_live.ts <sdk dir> <app bundle> <profile> <fixtures url> <pi program>");

type Call = { name: string; arguments: Record<string, unknown> };
interface Seen {
  tools: string[];
  system: string;
  last: string;
}
const seen: Seen[] = [];

function text(content: unknown): string {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) return content.map((part) => (typeof part?.text === "string" ? part.text : "")).join("");
  return "";
}

// What the model "says" at each request.
function script(step: number): Call[] | undefined {
  if (step === 0) return [{ name: "mcp__purowser__open_page", arguments: { url: `${site}/page?title=Shop`, then: "read" } }];
  if (step === 1) return [{ name: "mcp__purowser__more_tools", arguments: { enable: ["research"] } }];
  return undefined;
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
try {
  mkdirSync(join(work, "agent"));
  mkdirSync(join(work, "cwd"));
  const extension = join(work, "extension.ts");
  writeFileSync(
    extension,
    `import { purowser } from ${JSON.stringify(form === "dist" ? join(sdk, "dist", "pi.js") : join(sdk, "src", "pi.ts"))};
const browser = purowser({ app: ${JSON.stringify(app)}, profile: ${JSON.stringify(profile)}, agent: "it-pi" });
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
    cwd: join(work, "cwd"),
    env: { ...process.env, PI_CODING_AGENT_DIR: join(work, "agent"), PI_OFFLINE: "1", PI_SKIP_VERSION_CHECK: "1" },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let out = "";
  let err = "";
  pi.stdout.on("data", (d) => (out += d));
  pi.stderr.on("data", (d) => (err += d));
  const timer = setTimeout(() => pi.kill(), 120_000);
  const code: number | null = await new Promise((resolve) => pi.on("exit", resolve));
  clearTimeout(timer);
  const said = `pi said: ${out.trim().slice(-300)} | ${err.trim().slice(-600)}`;
  check(code === 0, `pi ended with ${code}; ${said}`);
  check(seen.length === 3, `${seen.length} model requests, not 3; ${said}`);
  check(out.trim().endsWith("done"), said);

  const ours = (s: Seen) => s.tools.filter((t) => t.startsWith("mcp__purowser__")).map((t) => t.slice("mcp__purowser__".length)).sort();
  check(JSON.stringify(ours(seen[0])) === JSON.stringify(["close_page", "list_pages", "more_tools", "open_page", "read", "run_script", "view"]), `tools at the start: ${seen[0].tools}`);
  check(seen[0].tools.includes("read") && seen[0].tools.includes("bash"), `Pi's own tools are gone: ${seen[0].tools}`);
  check(seen[0].system.includes("Drive the Purowser browser"), "the server's instructions are not in the system prompt");
  check(seen[0].system.includes("mcp__purowser__<tool>"), "the note on the tools' names");
  // Pi lists skills as XML: the description's apostrophes are written as entities there.
  check(seen[0].system.includes("<name>purowser</name>") && seen[0].system.includes("How to do web tasks with the Purowser browser"), "the skill isn't listed in the system prompt");
  check(!seen[0].system.includes("# Working in Purowser"), "the skill's text is there before it was loaded");
  check(seen[1].last.includes("Shop"), `the page that opened: ${seen[1].last.slice(0, 200)}`);
  check(ours(seen[2]).includes("extract") && ours(seen[2]).includes("site_files"), `after more_tools: ${ours(seen[2])}`);
  console.log(`pi ok: 3 requests, ${seen[0].tools.length} tools at the start, ${seen[2].tools.length} after more_tools`);
} finally {
  endpoint.close();
  rmSync(work, { recursive: true, force: true });
}
