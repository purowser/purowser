// The Pi extension and what it stands on, without Pi and without a browser: a stand-in for Pi's API, and an app
// bundle made for the test whose MCP server is a few lines of Node.

import { after, test } from "node:test";
import assert from "node:assert/strict";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { PurowserError } from "../src/error.ts";
import { mcpInstructions } from "../src/mcp.ts";
import extension, { purowser, type PiApi } from "../src/pi.ts";
import { parseSkill, skill, skillsPath } from "../src/skill.ts";

const mac = process.platform === "darwin";
const folders: string[] = [];
after(() => folders.forEach((f) => rmSync(f, { recursive: true, force: true })));

// An app whose `purowser-mcp` greets with `instructions` (none when `null`) and then waits.
function app(instructions: string | null = "Stand-in instructions."): string {
  const root = mkdtempSync(join(tmpdir(), "pw-pi-"));
  folders.push(root);
  const programs = join(root, "Purowser.app", "Contents", "MacOS");
  mkdirSync(programs, { recursive: true });
  const server = join(root, "server.mjs");
  writeFileSync(
    server,
    `import { createInterface } from "node:readline";
     for await (const line of createInterface({ input: process.stdin })) {
       const m = JSON.parse(line);
       if (m.method === "initialize") console.log(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: {
         protocolVersion: m.params.protocolVersion, capabilities: {}, serverInfo: { name: "stand-in", version: "1" },
         instructions: ${JSON.stringify(instructions)} } }));
     }`,
  );
  const program = join(programs, "purowser-mcp");
  writeFileSync(program, `#!/bin/sh\nexec "${process.execPath}" "${server}" "$@"\n`);
  chmodSync(program, 0o700);
  return join(root, "Purowser.app");
}

// Pi's API as the extension uses it: what was registered, and the handlers by event.
function pi(withMcp = true) {
  const servers: Array<{ name: string; config: Record<string, any> }> = [];
  const handlers: Record<string, Array<(event: any, ctx: any) => unknown>> = {};
  // The tools Pi lists, as the test sets them.
  const tools: string[] = [];
  const api: PiApi = {
    getAllTools: () => tools.map((name) => ({ name })),
    on: (event, handler) => void (handlers[event] ??= []).push(handler),
    ...(withMcp ? { registerMcpServer: (name: string, config: Record<string, any>) => void servers.push({ name, config }) } : {}),
  };
  const fire = async (event: string, payload: any = {}) => {
    let last: any;
    for (const handler of handlers[event] ?? []) last = (await handler(payload, {})) ?? last;
    return last;
  };
  return { api, servers, handlers, fire, tools };
}

test("the skill in the package is the one kept with the browser's code", () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const canonical = readFileSync(join(here, "..", "..", "..", ".agents", "skills", "purowser", "SKILL.md"), "utf8");
  assert.ok(readFileSync(join(skillsPath(), "purowser", "SKILL.md"), "utf8") === canonical, "skills/purowser/SKILL.md is stale: run cargo xtask skill");
  const read = skill();
  assert.equal(read.name, "purowser");
  assert.ok(read.description.startsWith("How to do web tasks with the Purowser browser's tools"));
  assert.ok(read.text.startsWith("# Working in Purowser\n"));
  assert.ok(existsSync(join(read.path, "SKILL.md")));
  assert.equal(parseSkill("---\nname: a\ndescription: b: c\n---\n\nText\n").description, "b: c");
  for (const broken of ["Text", "---\nname: a\n", "---\nname: a\n---\nText"]) assert.throws(() => parseSkill(broken));
});

test("a server's instructions are asked of the server", { skip: !mac }, async () => {
  const command = { command: join(app(), "Contents", "MacOS", "purowser-mcp"), args: [] };
  assert.equal(await mcpInstructions(command), "Stand-in instructions.");
  const quiet = { command: join(app(null), "Contents", "MacOS", "purowser-mcp"), args: [] };
  assert.equal(await mcpInstructions(quiet), undefined);
  await assert.rejects(mcpInstructions({ command: join(tmpdir(), "no-such-program"), args: [] }), (e: unknown) => e instanceof PurowserError && e.kind === "unsupported");
  // A program that never answers is given up on.
  await assert.rejects(mcpInstructions({ command: "/bin/sleep", args: ["30"] }, 200), (e: unknown) => e instanceof PurowserError && /no answer/.test(e.message));
});

test("the extension registers the server and adds the instructions, from the start", { skip: !mac }, async () => {
  const bundle = app();
  const host = pi();
  purowser({ app: bundle, profile: "/tmp/p", tools: "core" })(host.api);
  assert.deepEqual(host.servers, [
    {
      name: "purowser",
      config: {
        command: join(bundle, "Contents", "MacOS", "purowser-mcp"),
        args: ["--agent", "pi", "--profile", "/tmp/p", "--tools", "core"],
        exposure: "direct",
        description: "The Purowser browser: open pages in tabs of your own, read them, act on them",
      },
    },
  ]);
  // Nothing is listed for later by default: no skill folder is given to Pi.
  assert.equal(await host.fire("resources_discover", { reason: "startup" }), undefined);
  await host.fire("session_start");
  const changed = await host.fire("before_agent_start", { systemPrompt: "You are Pi." });
  assert.equal(changed.systemPrompt, "You are Pi.\n\nPurowser (its tools are named mcp__purowser__<tool> here):\nStand-in instructions.");
  // Already there (a later handler's turn, the next prompt of a session that keeps its prompt): not twice.
  assert.equal(await host.fire("before_agent_start", { systemPrompt: changed.systemPrompt }), undefined);
});

test("the extension's options", { skip: !mac }, async () => {
  const bundle = app();
  const host = pi();
  purowser({ app: bundle, agent: "research", name: "web-1", exposure: "codemode", instructions: false, skill: false })(host.api);
  assert.equal(host.servers[0].name, "web-1");
  assert.deepEqual(host.servers[0].config.args, ["--agent", "research"]);
  assert.equal(host.servers[0].config.exposure, "codemode");
  // Neither the skill nor the instructions: only the watch on its own tools' answers is left.
  assert.deepEqual(Object.keys(host.handlers).sort(), ["tool_call", "tool_result"]);
  // The skill asked for: its text follows the instructions in the system prompt, from the first prompt.
  const direct = pi();
  purowser({ app: bundle, skill: true })(direct.api);
  assert.equal(await direct.fire("resources_discover", {}), undefined);
  const prompt: string = (await direct.fire("before_agent_start", { systemPrompt: "You are Pi." })).systemPrompt;
  assert.ok(prompt.startsWith("You are Pi.\n\nPurowser (its tools are named mcp__purowser__<tool> here):\nStand-in instructions.\n\n# Working in Purowser\n"), prompt.slice(0, 200));
  // Without the instructions, the skill alone.
  const alone = pi();
  purowser({ app: bundle, skill: true, instructions: false })(alone.api);
  assert.ok((await alone.fire("before_agent_start", { systemPrompt: "" })).systemPrompt.includes("here):\n# Working in Purowser\n"));
  // Pi's own way, by name: the folder is given to Pi, and the text stays out of the prompt.
  const listed = pi();
  purowser({ app: bundle, skill: "listed" })(listed.api);
  assert.deepEqual(await listed.fire("resources_discover", { reason: "startup" }), { skillPaths: [skillsPath()] });
  assert.ok(!(await listed.fire("before_agent_start", { systemPrompt: "" })).systemPrompt.includes("# Working in Purowser"));
  // A server that gives no instructions changes no prompt; the name in the note is as Pi writes it.
  const quiet = pi();
  purowser({ app: app(null) })(quiet.api);
  assert.equal(await quiet.fire("before_agent_start", { systemPrompt: "You are Pi." }), undefined);
  const named = pi();
  purowser({ app: bundle, name: "web-1", skill: false })(named.api);
  assert.match((await named.fire("before_agent_start", { systemPrompt: "" })).systemPrompt, /mcp__web_1__<tool>/);
});

test("an answer that says tools came on waits for Pi to list them", { skip: !mac }, async () => {
  const host = pi();
  purowser({ app: app(), instructions: false, skill: false })(host.api);
  host.tools.push("read", "mcp__purowser__open_page", "mcp__purowser__more_tools");
  const answer = async (toolName: string, text: string, listsAfterMs?: number) => {
    const toolCallId = `call-${Math.random()}`;
    await host.fire("tool_call", { toolName, toolCallId });
    if (listsAfterMs !== undefined) setTimeout(() => host.tools.push(`mcp__purowser__new${host.tools.length}`), listsAfterMs);
    const started = Date.now();
    await host.fire("tool_result", { toolName, toolCallId, content: [{ type: "text", text }] });
    return Date.now() - started;
  };
  // Asked for, and brought by a page: the answer is held until Pi's list has the new tool.
  const asked = await answer("mcp__purowser__more_tools", "on now: research: site_files, extract", 150);
  assert.ok(asked >= 140 && asked < 1500, `${asked} ms`);
  const brought = await answer("mcp__purowser__open_page", "page p1.2\n(turned on for you: credentials: sign_in_field)", 150);
  assert.ok(brought >= 140 && brought < 1500, `${brought} ms`);
  // Nothing came on, or Pi listed it before the answer was back, or it is another's tool: no wait.
  assert.ok((await answer("mcp__purowser__more_tools", "nothing new turned on. Off: network")) < 100);
  assert.ok((await answer("mcp__purowser__open_page", "page p1.3 — Shop")) < 100);
  assert.ok((await answer("mcp__purowser__more_tools", "on now: files: upload", 0)) < 400);
  assert.ok((await answer("read", "on now: a file that says so")) < 100);
  // A list that never changes is waited for two seconds, no longer.
  const never = await answer("mcp__purowser__more_tools", "on now: notes: notes");
  assert.ok(never >= 1900 && never < 3000, `${never} ms`);
});

test("where it can't work the extension does nothing", () => {
  // No Purowser there.
  const none = pi();
  purowser({ app: join(tmpdir(), "Nothing.app") })(none.api);
  assert.deepEqual([none.servers, Object.keys(none.handlers)], [[], []]);
  // A Pi without MCP support.
  const old = pi(false);
  purowser({ app: mac ? app() : join(tmpdir(), "Nothing.app") })(old.api);
  assert.deepEqual(Object.keys(old.handlers), []);
  // The package's own extension is one made with no options.
  assert.equal(typeof extension, "function");
});
