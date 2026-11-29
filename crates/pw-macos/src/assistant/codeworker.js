// Paw's code mode off the panel's thread: the QuickJS sandbox runs in this worker, so a script that
// computes leaves the panel free, and stopping it is ending the worker. The script's tool calls come back to the
// panel, which runs them as it runs the model's own (with the browser's checks) and answers here.
importScripts('pi.js');

const pending = new Map();
let next = 0;

onmessage = async (event) => {
  const m = event.data;
  if (m.type === 'result') {
    const p = pending.get(m.id);
    pending.delete(m.id);
    if (p) m.error !== undefined ? p.fail(new Error(m.error)) : p.ok(m.value);
    return;
  }
  if (m.type !== 'run') return;
  const sandbox = new globalThis.pwPi.codemode.InlineCodemodeSandbox({
    wasm: WebAssembly.compile(m.wasm),
    tools: m.tools.map((t) => ({
      name: t.name,
      description: t.description,
      execute: (args) =>
        new Promise((ok, fail) => {
          const id = ++next;
          pending.set(id, { ok, fail });
          postMessage({ type: 'call', id, name: t.name, args: args || {} });
        }),
    })),
  });
  let run;
  try {
    run = await sandbox.execute(m.code);
  } catch (e) {
    run = { ok: false, error: { kind: 'sandbox', message: String((e && e.message) || e) }, output: [] };
  }
  try {
    await (sandbox.close && sandbox.close());
  } catch (_) {}
  postMessage({
    type: 'done',
    run: { ok: run.ok, value: run.value, error: run.error, output: (run.output || []).filter((o) => o.type === 'text') },
  });
};
