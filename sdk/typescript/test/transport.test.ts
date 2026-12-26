// The connection without a browser: a local socket that answers out of order, pushes events, and goes away.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer, type Socket } from "node:net";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { Browser, PurowserError } from "../src/index.ts";
import { Transport, ConnectionClosed, answerWithin } from "../src/transport.ts";

function server(handle: (msg: { id: number; method: string; params: Record<string, unknown> }, sock: Socket) => void) {
  const path = join(mkdtempSync(join(tmpdir(), "pw-ts-")), "s.sock");
  const sockets: Socket[] = [];
  const srv = createServer((sock) => {
    sockets.push(sock);
    let buf = "";
    sock.setEncoding("utf8");
    sock.on("data", (d: string) => {
      buf += d;
      let at;
      while ((at = buf.indexOf("\n")) >= 0) {
        const line = buf.slice(0, at);
        buf = buf.slice(at + 1);
        handle(JSON.parse(line), sock);
      }
    });
  });
  return new Promise<{ path: string; close: () => void }>((resolve) =>
    srv.listen(path, () => resolve({ path, close: () => { for (const s of sockets) s.destroy(); srv.close(); } })),
  );
}

test("calls overlap and each gets its own answer", async () => {
  const s = await server((m, sock) => {
    // The first call is answered last.
    const delay = m.params.n === 1 ? 60 : 5;
    setTimeout(() => sock.write(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: { n: m.params.n } }) + "\n"), delay);
  });
  const t = await Transport.open(s.path, 2000);
  const started = Date.now();
  const replies = await Promise.all([1, 2, 3].map((n) => t.call("echo", { n })));
  assert.deepEqual(replies.map((r) => (r.result as { n: number }).n), [1, 2, 3]);
  assert.ok(Date.now() - started < 200, "side by side, not one after another");
  t.close();
  s.close();
});

test("pushed events queue for the reader; errors come back as sent", async () => {
  const s = await server((m, sock) => {
    sock.write(JSON.stringify({ jsonrpc: "2.0", method: "event", params: { kind: "page.load", seq: 1 } }) + "\n");
    sock.write(JSON.stringify({ jsonrpc: "2.0", id: m.id, error: { code: -32001, message: "no", data: { kind: "forbidden" } } }) + "\n");
  });
  const t = await Transport.open(s.path, 2000);
  const reply = await t.call("page.close", { page: "p1.1" });
  assert.equal(reply.error?.data?.kind, "forbidden");
  const pushed = await t.nextPushed(500);
  assert.equal(pushed?.method, "event");
  assert.equal(await t.nextPushed(50), null);
  t.close();
  s.close();
});

test("a call is waited for as long as it may take", async () => {
  assert.equal(answerWithin("tree.view", { page: "p1.1" }, 150_000), 150_000);
  assert.equal(answerWithin("wait.text", { timeout_ms: 10_000 }, 150_000), 150_000);
  assert.equal(answerWithin("script.run", { timeout_ms: 600_000 }, 150_000), 660_000);
  assert.equal(answerWithin("page.ask_help", { reason: "r" }, 150_000), 360_000);
  assert.equal(answerWithin("page.ask_help", { timeout_ms: 20_000 }, 150_000), 150_000);
  assert.equal(answerWithin("act.type", { text: "x".repeat(2_000) }, 150_000), 660_000);
  assert.equal(answerWithin("act.type", { text: "" }, 150_000), 150_000);
  const fields = [{ text: "x".repeat(1_500) }, { checked: true }, { text: "x".repeat(500) }];
  assert.equal(answerWithin("act.fill_form", { fields }, 150_000), 660_000);
  assert.equal(answerWithin("script.run", { timeout_ms: 600_000 }, 0), 0);

  const s = await server((m, sock) => {
    setTimeout(() => sock.write(JSON.stringify({ jsonrpc: "2.0", id: m.id, result: "late" }) + "\n"), 300);
  });
  const t = await Transport.open(s.path, 100);
  assert.equal((await t.call("script.run", { timeout_ms: 1000 })).result, "late");
  await assert.rejects(t.call("tree.view", {}), /no answer in 100 ms/);
  t.close();
  s.close();
});

test("a closed connection fails what waits", async () => {
  const s = await server(() => {});
  const t = await Transport.open(s.path, 5000);
  const waiting = t.call("hello", {});
  s.close();
  await assert.rejects(waiting, ConnectionClosed);
});

test("a refused connection is closed: nobody got a browser to close", async () => {
  let gone = () => {};
  const left = new Promise<boolean>((resolve) => (gone = () => resolve(true)));
  const s = await server((m, sock) => {
    sock.on("close", gone);
    const error = { code: -32001, message: "claimed with another secret", data: { kind: "forbidden" } };
    sock.write(JSON.stringify({ jsonrpc: "2.0", id: m.id, error }) + "\n");
  });
  const refused = (e: unknown) => e instanceof PurowserError && e.kind === "forbidden";
  await assert.rejects(Browser.connect({ agent: "a", socketPath: s.path, secret: false }), refused);
  assert.ok(await Promise.race([left, new Promise((no) => setTimeout(() => no(false), 1000))]), "it stayed open");
  s.close();
});

test("a browser that goes away while an agent connects is an error like any other", async () => {
  const s = await server((_, sock) => sock.destroy());
  const crashed = (e: unknown) => e instanceof PurowserError && e.kind === "engine_crashed";
  await assert.rejects(Browser.connect({ agent: "a", socketPath: s.path, secret: false }), crashed);
  s.close();
});
