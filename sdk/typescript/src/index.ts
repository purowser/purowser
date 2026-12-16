// Purowser client for Node (22.6+): drive the Purowser browser over its control protocol.
//
//   import { Browser } from "purowser";
//
//   const browser = await Browser.connect({ agent: "my-bot" });
//   const page = await browser.open("https://duckduckgo.com");
//   await page.type(await page.find("combobox"), "rust webkit", { submit: true });
//   console.log((await page.read()).slice(0, 500));
//   await page.close();
//   browser.close();
//
// Start the browser with agent control on; an agent sees and acts on the tabs it opens, which run in the background
// while the user keeps browsing. Calls overlap on the one connection: `Promise.all` of several runs them side by side.

import { randomBytes } from "node:crypto";
import { mkdirSync, openSync, readFileSync, writeSync, closeSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";

import { ConnectionClosed, Transport } from "./transport.ts";
import type * as P from "./protocol.ts";
import { PROTOCOL_VERSION } from "./protocol.ts";

export type * as protocol from "./protocol.ts";
export { PROTOCOL_VERSION, ERROR_CODES } from "./protocol.ts";
export { ConnectionClosed } from "./transport.ts";

const PATH_FILE = "control-socket";

export function defaultProfile(): string {
  return join(homedir(), "Library", "Application Support", "Purowser", "default");
}

/**
 * `name:secret` for `hello`. The secret lives in `~/Library/Application Support/Purowser/agents/<name>.secret` (0600,
 * created on first use, shared with the other clients); the browser binds the name to it on first use.
 */
export function agentToken(name: string): string {
  const dir = join(homedir(), "Library", "Application Support", "Purowser", "agents");
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const path = join(dir, `${name}.secret`);
  try {
    return `${name}:${readFileSync(path, "utf8").trim()}`;
  } catch {
    const secret = randomBytes(32).toString("hex");
    const fd = openSync(path, "wx", 0o600);
    writeSync(fd, secret);
    closeSync(fd);
    return `${name}:${secret}`;
  }
}

/** A failed call. `kind` is the protocol's error kind (`forbidden`, `ref_stale`, `not_actionable`…). */
export class PurowserError extends Error {
  readonly kind: string;
  readonly data: Record<string, unknown>;
  constructor(kind: string, message: string, data: Record<string, unknown> = {}) {
    super(`${kind}: ${message}`);
    this.name = "PurowserError";
    this.kind = kind;
    this.data = data;
  }
  get reason(): string | undefined {
    return this.data.reason as string | undefined;
  }
}

/** An interactive element from `Page.view()`. Pass it (or its `ref`) to actions. */
export class Node {
  readonly ref: number;
  readonly role: string;
  readonly name: string;
  readonly value?: string;
  readonly url?: string;
  readonly within?: number;
  readonly state: P.NodeState;
  readonly box: number[];
  readonly ops: string[];
  constructor(n: P.Node) {
    this.ref = n.ref;
    this.role = n.role;
    this.name = n.name ?? "";
    this.value = n.value ?? undefined;
    this.url = n.url ?? undefined;
    this.within = n.within ?? undefined;
    this.state = n.state;
    this.box = n.box ?? [];
    this.ops = n.ops ?? [];
  }
  get editable(): boolean {
    return this.ops.includes("fill");
  }
  toString(): string {
    const flags: string[] = [];
    const s = this.state as unknown as Record<string, unknown>;
    if (s.focused) flags.push("focused");
    if (s.obscured) flags.push("obscured");
    if (s.enabled === false) flags.push("disabled");
    if (s.checked) flags.push("checked");
    if (s.in_viewport === false) flags.push("offscreen");
    const value = this.value !== undefined ? ` value=${JSON.stringify(this.value)}` : "";
    const url = (this.url ? ` → ${this.url}` : "") + (this.within ? ` · in [${this.within}]` : "");
    return `[${this.ref}] ${this.role} ${JSON.stringify(this.name)}${value}${url}${flags.length ? ` (${flags.join(", ")})` : ""}`;
  }
}

/** What an action did: the element it hit, whether input was trusted, its effects (navigation, new pages, dialogs). */
export class Action {
  readonly action: string;
  readonly state: string;
  readonly trusted: boolean;
  readonly settledMs: number;
  readonly resolved?: number;
  readonly effects: P.Effects;
  /** The page was as asked already: nothing was sent to it. */
  readonly already: boolean;
  constructor(r: P.ActionResult) {
    this.action = r.action;
    this.state = r.state;
    this.trusted = r.trusted;
    this.settledMs = r.settled_ms;
    this.resolved = r.resolved ?? undefined;
    this.effects = r.effects ?? {};
    this.already = r.already ?? false;
  }
  get navigatedTo(): string | undefined {
    return (this.effects as Record<string, unknown>).nav as string | undefined;
  }
  get dialogs(): unknown[] {
    return ((this.effects as Record<string, unknown>).dialogs as unknown[]) ?? [];
  }
}

/** Methods whose result is an action's. */
type ActMethod = {
  [M in P.MethodName]: P.Methods[M]["result"] extends P.ActionResult ? (P.Methods[M]["params"] extends { page: string } ? M : never) : never;
}[P.MethodName];

/** A `Node`, a ref, a CSS selector, or a viewport point `[x, y]`. */
export type Target = Node | number | string | [number, number];

function target(t: Target): P.Target {
  if (t instanceof Node) return { ref: t.ref };
  if (typeof t === "number") return { ref: t };
  if (typeof t === "string") return { selector: t };
  if (Array.isArray(t) && t.length === 2) return { point: [t[0], t[1]] };
  throw new TypeError("target must be a Node, ref, selector or [x, y]");
}

/** Drops keys whose value is `undefined` (the protocol takes a missing key as its default). */
function clean<T extends object>(o: T): T {
  return Object.fromEntries(Object.entries(o).filter(([, v]) => v !== undefined)) as T;
}

export interface ConnectOptions {
  /** This agent's name: tabs it opens belong to it and survive reconnects. Default `node`. */
  agent?: string;
  /** The browser profile's directory (default: the user's). */
  profile?: string;
  /** The control socket's path, instead of the one the profile names. */
  socketPath?: string;
  /** How long a call may wait for its answer, in seconds (default 150). */
  timeout?: number;
  /** A headless session of the daemon `purowserd` instead of the user's browser. */
  session?: string;
  /** How long this agent's input takes: `quick` (the default), `person`, or `instant`. */
  pace?: "quick" | "person" | "instant";
  /** Claim the agent name with a secret (default true). */
  secret?: boolean;
}

export class Browser {
  readonly agent: string;
  readonly capabilities: P.Capabilities;
  private transport: Transport;
  private cursors = new Map<string | null, number>();

  private constructor(transport: Transport, hello: P.HelloResult) {
    this.transport = transport;
    this.agent = hello.agent.id;
    this.capabilities = hello.capabilities;
  }

  /** Connects to the user's browser (or, with `session`, to a headless session of the daemon). */
  static async connect(options: ConnectOptions = {}): Promise<Browser> {
    let path = options.socketPath;
    if (path === undefined && options.session !== undefined) path = join(tmpdir(), "pw", "daemon.sock");
    if (path === undefined) {
      try {
        path = readFileSync(join(options.profile ?? defaultProfile(), PATH_FILE), "utf8").trim();
      } catch {
        throw new PurowserError("engine_crashed", "browser not found; turn on Purowser → Allow Agent Control");
      }
    }
    let transport: Transport;
    try {
      transport = await Transport.open(path, (options.timeout ?? 150) * 1000);
    } catch (e) {
      throw new PurowserError("engine_crashed", `browser not reachable (${e}); turn on Purowser → Allow Agent Control`);
    }
    const raw = async (method: string, params: unknown) => unwrap(await transport.call(method, params));
    if (options.session !== undefined) await raw("session.attach", { session: options.session });
    const agent = options.agent ?? "node";
    const hello = (await raw("hello", clean({
      protocol: PROTOCOL_VERSION,
      token: options.secret === false ? agent : agentToken(agent),
      client: { name: "purowser-node", version: PROTOCOL_VERSION },
      pace: options.pace,
    }))) as P.HelloResult;
    return new Browser(transport, hello);
  }

  /** A protocol call, typed by method; resolves with `result` or rejects with `PurowserError`. */
  async call<M extends P.MethodName>(method: M, params: P.Methods[M]["params"]): Promise<P.Methods[M]["result"]> {
    let reply;
    try {
      reply = await this.transport.call(method, params);
    } catch (e) {
      if (e instanceof ConnectionClosed) throw new PurowserError("engine_crashed", "the browser closed the connection");
      throw e;
    }
    return unwrap(reply) as P.Methods[M]["result"];
  }

  close(): void {
    this.transport.close();
  }

  /** Opens a background tab (URL or search text) and waits until it loaded. */
  async open(url?: string, options: { sleepAfter?: number } = {}): Promise<Page> {
    const info = await this.call("page.open", clean({ url, sleep_after: options.sleepAfter }));
    return new Page(this, info.page);
  }

  /** Asks the user for a copy of the tab they are looking at (with its sign-ins). */
  async requestCopy(timeout = 120): Promise<Page> {
    return new Page(this, (await this.call("page.fork_request", { timeout_ms: timeout * 1000 })).page);
  }

  /** Asks the user to let this agent work in the tab they are looking at for `minutes`. */
  async requestAccess(minutes = 10, timeout = 120): Promise<Page> {
    return new Page(this, (await this.call("page.access_request", { minutes, timeout_ms: timeout * 1000 })).page);
  }

  async pages(): Promise<Page[]> {
    return (await this.call("page.list", {})).pages.map((p) => new Page(this, p.page));
  }

  /** Events from this agent's pages after `since` (default: where the last call stopped). */
  async events(options: { since?: number; timeout?: number; page?: Page } = {}): Promise<P.Event[]> {
    const key = options.page?.id ?? null;
    const got = await this.call("events.poll", clean({
      since: options.since ?? this.cursors.get(key) ?? 0,
      timeout_ms: Math.round((options.timeout ?? 0) * 1000),
      page: options.page?.id,
    }));
    this.cursors.set(key, got.next);
    return got.events;
  }

  /** Starts pushing this agent's events to this connection (read them with `stream`). Returns its id. */
  async subscribe(options: { kinds?: string[]; page?: Page; since?: number } = {}): Promise<number> {
    return (await this.call("events.subscribe", clean({ kinds: options.kinds, page: options.page?.id, since: options.since })))
      .subscription;
  }

  async unsubscribe(subscription: number): Promise<void> {
    await this.call("events.unsubscribe", { subscription });
  }

  /** Pushed events as they arrive (after `subscribe`); ends after `timeout` seconds without one (default: never). */
  async *stream(timeout?: number): AsyncGenerator<Record<string, unknown>> {
    while (true) {
      let message;
      try {
        message = await this.transport.nextPushed(timeout === undefined ? undefined : timeout * 1000);
      } catch {
        throw new PurowserError("engine_crashed", "the browser closed the connection");
      }
      if (message === null) return;
      if (message.method === "event") yield message.params as Record<string, unknown>;
      else if (message.method === "events.lagged") yield { kind: "events.lagged", ...(message.params as object) };
    }
  }

  /** What this agent did, from the browser's journal. */
  async journal(options: { since?: number; page?: Page; kind?: string; limit?: number } = {}): Promise<P.JournalQueryResult> {
    return this.call("journal.query", clean({ since: options.since ?? 0, page: options.page?.id, kind: options.kind, limit: options.limit }) as P.JournalQueryParams);
  }

  /** Runs a script in the browser as this agent (one call for many steps). */
  async runScript(source: string, options: { args?: unknown; timeout?: number; maxActions?: number } = {}): Promise<P.ScriptRunResult> {
    return this.call("script.run", clean({
      source,
      args: options.args,
      timeout_ms: Math.round((options.timeout ?? 60) * 1000),
      max_actions: options.maxActions,
    }) as P.ScriptRunParams);
  }
}

function unwrap(reply: { result?: unknown; error?: { message: string; data?: Record<string, unknown> } }): unknown {
  if (reply.error) {
    const data = { ...(reply.error.data ?? {}) };
    const kind = (data.kind as string) ?? "invalid_request";
    delete data.kind;
    throw new PurowserError(kind, reply.error.message ?? "", data);
  }
  return reply.result;
}

/** One of the agent's tabs. */
export class Page {
  readonly browser: Browser;
  readonly id: string;
  constructor(browser: Browser, id: string) {
    this.browser = browser;
    this.id = id;
  }

  /** An action method; its params (but the page) are checked against the protocol's types. */
  private async act<M extends ActMethod>(method: M, params: Omit<P.Methods[M]["params"], "page">): Promise<Action> {
    const r = await this.browser.call(method, { page: this.id, ...clean(params) } as P.Methods[M]["params"]);
    return new Action(r as P.ActionResult);
  }

  async info(): Promise<P.PageInfo> {
    const pages = (await this.browser.call("page.list", {})).pages;
    const me = pages.find((p) => p.page === this.id);
    if (!me) throw new PurowserError("ref_not_found", `no page ${this.id}`);
    return me;
  }
  async url(): Promise<string> {
    return (await this.info()).url;
  }
  async title(): Promise<string> {
    return (await this.info()).title;
  }

  async navigate(url: string): Promise<string> {
    return (await this.browser.call("page.navigate", { page: this.id, url })).url;
  }
  async back(): Promise<string> {
    return (await this.browser.call("page.back", { page: this.id })).url;
  }
  async forward(): Promise<string> {
    return (await this.browser.call("page.forward", { page: this.id })).url;
  }
  async reload(): Promise<string> {
    return (await this.browser.call("page.reload", { page: this.id })).url;
  }
  async close(): Promise<void> {
    await this.browser.call("page.close", { page: this.id });
  }

  /** The interactive elements, with refs for actions. */
  async view(options: { budgetBytes?: number; now?: boolean } = {}): Promise<Node[]> {
    const tree = await this.browser.call("tree.view", clean({ page: this.id, budget_bytes: options.budgetBytes, now: options.now || undefined }));
    return (tree.nodes ?? []).map((n) => new Node(n));
  }

  /** The first element with `role` whose name equals, then contains, `name` (case-insensitive). */
  async find(role?: string, name?: string, options: { exact?: boolean } = {}): Promise<Node> {
    const nodes = await this.view({ budgetBytes: 0 });  // every element, as the other clients search
    const want = name?.toLowerCase();
    const of = nodes.filter((n) => role === undefined || n.role === role);
    const hit =
      want === undefined
        ? of[0]
        : of.find((n) => n.name.toLowerCase() === want) ?? (options.exact ? undefined : of.find((n) => n.name.toLowerCase().includes(want)));
    if (!hit) throw new PurowserError("ref_not_found", `no ${role ?? "element"}${name ? ` named ${JSON.stringify(name)}` : ""}`);
    return hit;
  }

  /** The page's text (or Markdown). */
  async read(options: { maxBytes?: number; markdown?: boolean; now?: boolean } = {}): Promise<string> {
    const r = await this.browser.call("tree.read", clean({
      page: this.id,
      max_bytes: options.maxBytes,
      format: options.markdown ? "markdown" : undefined,
      now: options.now || undefined,
    }) as P.TreeReadParams);
    return r.text;
  }

  /** Waits until `text` is on the page (or gone); resolves with the ms waited. */
  async waitForText(text: string, options: { gone?: boolean; timeout?: number } = {}): Promise<number> {
    return (await this.browser.call("wait.text", { page: this.id, text, gone: options.gone ?? false, timeout_ms: (options.timeout ?? 10) * 1000 })).waited_ms;
  }
  async waitForSelector(selector: string, options: { gone?: boolean; timeout?: number } = {}): Promise<number> {
    return (await this.browser.call("wait.selector", { page: this.id, selector, gone: options.gone ?? false, timeout_ms: (options.timeout ?? 10) * 1000 })).waited_ms;
  }

  /** The visible viewport as an image (JPEG, or PNG). */
  async screenshot(options: { png?: boolean; maxWidth?: number } = {}): Promise<Buffer> {
    const shot = await this.browser.call("page.screenshot", clean({ page: this.id, format: options.png ? "png" : "jpeg", max_width: options.maxWidth }) as P.ScreenshotParams);
    return Buffer.from(shot.data, "base64");
  }

  click(t: Target, options: { requestId?: string } = {}): Promise<Action> {
    return this.act("act.click", { target: target(t), request_id: options.requestId });
  }
  dblclick(t: Target): Promise<Action> {
    return this.act("act.dblclick", { target: target(t) });
  }
  hover(t: Target): Promise<Action> {
    return this.act("act.hover", { target: target(t) });
  }
  focus(t: Target): Promise<Action> {
    return this.act("act.focus", { target: target(t) });
  }
  /** Types `text` (into `t`, or where the focus is); `submit` presses Enter after it, `clear` empties the field first. */
  async type(t: Target | null, text: string, options: { submit?: boolean; clear?: boolean } = {}): Promise<Action> {
    const typed = await this.act("act.type", { target: t === null ? undefined : target(t), text, clear: options.clear || undefined });
    return options.submit ? this.press("Enter") : typed;
  }
  press(key: string): Promise<Action> {
    return this.act("act.press", { key });
  }
  /** Sets a field's value at once (no keystrokes). */
  fill(t: Target, value: string): Promise<Action> {
    return this.act("act.fill", { target: target(t), value });
  }
  /** Picks an option of a list by its label. */
  select(t: Target, label: string): Promise<Action> {
    return this.act("act.select", { target: target(t), label });
  }
  check(t: Target, checked = true): Promise<Action> {
    return this.act("act.check", { target: target(t), checked });
  }
  scroll(t?: Target, options: { dx?: number; dy?: number } = {}): Promise<Action> {
    return this.act("act.scroll", { target: t === undefined ? undefined : target(t), dx: options.dx, dy: options.dy });
  }
  drag(t: Target, to: Target): Promise<Action> {
    return this.act("act.drag", { target: target(t), to: target(to) });
  }
  upload(t: Target, ...files: string[]): Promise<Action> {
    return this.act("act.upload", { target: target(t), files });
  }

  /** Structured data: tables, lists, forms, JSON-LD, images. */
  async extract(...kinds: string[]): Promise<P.TreeExtractResult> {
    return this.browser.call("tree.extract", { page: this.id, kinds } as P.TreeExtractParams);
  }
}
