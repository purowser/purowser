// mcpCommand without a browser: where it looks for the app, the arguments it builds, and when it refuses.

import { after, test } from "node:test";
import assert from "node:assert/strict";
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { mcpCommandIn } from "../src/mcp.ts";
import { PurowserError } from "../src/error.ts";

const homes: string[] = [];
after(() => homes.forEach((h) => rmSync(h, { recursive: true, force: true })));

function home() {
  const h = mkdtempSync(join(tmpdir(), "pw-mcp-"));
  homes.push(h);
  return h;
}

function bundle(root: string, name = "Purowser.app", executable = true): string {
  const app = join(root, name);
  mkdirSync(join(app, "Contents", "MacOS"), { recursive: true });
  const path = join(app, "Contents", "MacOS", "purowser-mcp");
  writeFileSync(path, "#!/bin/sh\n");
  chmodSync(path, executable ? 0o700 : 0o600);
  return app;
}

// The system's /Applications stays out of it: a folder under the test's home stands in for it.
const at = (h: string, envApp?: string, platform = "darwin") => ({ platform, envApp, home: h, systemApps: join(h, "System Applications") });

function refused(f: () => unknown, kind: string): PurowserError {
  try {
    f();
  } catch (e) {
    assert.ok(e instanceof PurowserError);
    assert.equal(e.kind, kind);
    return e;
  }
  assert.fail("not refused");
}

test("the user's Applications folder, and only the options given", () => {
  const h = home();
  const app = bundle(join(h, "Applications"));
  assert.deepEqual(mcpCommandIn(at(h)), { command: join(app, "Contents", "MacOS", "purowser-mcp"), args: [] });
  assert.deepEqual(mcpCommandIn(at(h, "")).command, join(app, "Contents", "MacOS", "purowser-mcp"), "an empty PUROWSER_APP is unset");
});

test("every option becomes its argument", () => {
  const h = home();
  const app = bundle(h, "Elsewhere.app");
  const cmd = mcpCommandIn(at(h), {
    app, agent: "my-assistant", profile: join(h, "a profile"), session: "s1", tools: ["core", "network"],
    pace: "instant", speculativeWorkflows: true,
  });
  assert.deepEqual(cmd.args, ["--agent", "my-assistant", "--profile", join(h, "a profile"), "--session", "s1",
    "--tools", "core,network", "--pace", "instant", "--speculative-workflows"]);
  assert.deepEqual(mcpCommandIn(at(h), { app, socket: join(h, "pw.sock"), tools: "all" }).args,
    ["--socket", join(h, "pw.sock"), "--tools", "all"]);
});

test("a given app without the server is an error, not another copy", () => {
  const h = home();
  bundle(join(h, "Applications"));
  const missing = join(h, "Missing.app");
  for (const [app, env] of [[missing, undefined], [undefined, missing]]) {
    const e = refused(() => mcpCommandIn(at(h, env), { app }), "unsupported");
    assert.deepEqual(e.data.looked_in, [join(missing, "Contents", "MacOS", "purowser-mcp")]);
  }
});

test("not installed says where it looked; a server that can't run doesn't count", () => {
  const h = home();
  const e = refused(() => mcpCommandIn(at(h)), "unsupported");
  assert.equal((e.data.looked_in as string[]).length, 2);
  assert.match(e.message, /isn't installed/);
  const app = bundle(h, "Purowser.app", false);
  refused(() => mcpCommandIn(at(h), { app }), "unsupported");
});

test("off macOS, and a profile with a socket, are refused", () => {
  const h = home();
  const app = bundle(h);
  refused(() => mcpCommandIn(at(h, undefined, "linux"), { app }), "unsupported");
  refused(() => mcpCommandIn(at(h), { app, profile: "/p", socket: "/s" }), "invalid_request");
});
