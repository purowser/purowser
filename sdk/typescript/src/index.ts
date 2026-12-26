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

import { PurowserError } from "./error.ts";
import { ConnectionClosed, Transport } from "./transport.ts";
import type * as P from "./protocol.ts";
import { PROTOCOL_VERSION } from "./protocol.ts";

export type * as protocol from "./protocol.ts";
export { PROTOCOL_VERSION, ERROR_CODES } from "./protocol.ts";
export { ConnectionClosed } from "./transport.ts";
export { PurowserError } from "./error.ts";
export { mcpCommand, mcpInstructions, type McpCommand, type McpCommandOptions } from "./mcp.ts";
export { skill, skillsPath, type Skill } from "./skill.ts";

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
    flags.push(...((s.aria as string[] | undefined) ?? []));
    if (s.in_viewport === false) flags.push("offscreen");
    const value = this.value !== undefined ? ` value=${JSON.stringify(this.value)}` : "";
    const url = (this.url ? ` → ${this.url}` : "") + (this.within ? ` · in [${this.within}]` : "");
    return `[${this.ref}] ${this.role} ${JSON.stringify(this.name)}${value}${url}${flags.length ? ` (${flags.join(", ")})` : ""}`;
  }
}

/**
 * What `Page.view()` gives: the elements, an array of `Node`, and beside them the rest of the browser's answer under the
 * protocol's names: `state` (a new one once something that can be acted on has changed), `viewport` (`[width, height,
 * scroll_x, scroll_y]`; the elements' boxes are in it), `truncated` (there are more elements than these), `outline`, …
 */
export type View = Node[] & Readonly<Omit<P.TreeViewResult, "nodes">>;

/**
 * What `Page.screenshot()` gives: the image's bytes, and beside them what it is a picture of. With a `state` and a
 * `viewport` equal to a `View`'s, nothing that can be acted on changed between the two; `state` is missing when the page
 * changed or scrolled while the picture was taken.
 */
export type Picture = Buffer & Readonly<Omit<P.ScreenshotResult, "data">>;

/** `value` with the rest of an answer on it. (Not enumerable: listing or comparing the value sees only the value.) */
function beside<T extends object, R extends object>(value: T, rest: R): T & Readonly<R> {
  for (const [name, is] of Object.entries(rest)) Object.defineProperty(value, name, { value: is });
  return value as T & Readonly<R>;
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
  /**
   * How long a call may wait for its answer, in seconds (default 150). One that may take longer by itself (a script given
   * more time, a person asked for help, a long text typed key by key) is waited for that long.
   */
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
    try {
      if (options.session !== undefined) await ask(transport, "session.attach", { session: options.session });
      const agent = options.agent ?? "node";
      const hello = await ask(transport, "hello", clean({
        protocol: PROTOCOL_VERSION,
        token: options.secret === false ? agent : agentToken(agent),
        client: { name: "purowser-node", version: PROTOCOL_VERSION },
        pace: options.pace,
      }));
      return new Browser(transport, hello as P.HelloResult);
    } catch (e) {
      // A connection that failed to say hello is closed here: nobody gets a browser to close, and the process would
      // stay up for it.
      transport.close();
      throw e;
    }
  }

  /** A protocol call, typed by method; resolves with `result` or rejects with `PurowserError`. */
  async call<M extends P.MethodName>(method: M, params: P.Methods[M]["params"]): Promise<P.Methods[M]["result"]> {
    return (await ask(this.transport, method, params)) as P.Methods[M]["result"];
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

  /** Events as they happen (long polls), for ever. */
  async *watch(options: { page?: Page; poll?: number } = {}): AsyncGenerator<P.Event> {
    while (true) for (const e of await this.events({ timeout: options.poll ?? 30, page: options.page })) yield e;
  }

  // ── notes (private to this agent; structured fields only) ──

  async notes(page?: Page): Promise<P.Note[]> {
    return (await this.call("notes.list", page ? { page: page.id } : {})).notes;
  }
  async addNote(note: P.NoteSpec): Promise<P.Note> {
    return this.call("notes.add", { note });
  }
  async deleteNote(id: string): Promise<void> {
    await this.call("notes.delete", { id });
  }
  /** A line of this agent's own in the journal. */
  async note(label: string, text: string): Promise<void> {
    await this.call("journal.note", { label, text });
  }

  async cancelScript(script: string): Promise<void> {
    await this.call("script.cancel", { script });
  }

  // ── network ──

  async requests(options: { page?: Page; url?: string; state?: P.ExchangeState; since?: number; limit?: number } = {}): Promise<P.NetListResult> {
    return this.call("net.list", clean({ page: options.page?.id, url: options.url, state: options.state, since: options.since ?? 0, limit: options.limit ?? 200 }));
  }
  async request(id: number, bodies = true): Promise<P.Exchange> {
    return this.call("net.get", { id, bodies });
  }
  async networkSettings(options: { decrypt?: boolean; bodies?: boolean; contents?: boolean; timeout?: number } = {}): Promise<P.NetConfigResult> {
    return this.call("net.config", clean({ decrypt: options.decrypt, bodies: options.bodies, contents: options.contents, timeout_ms: (options.timeout ?? 120) * 1000 }));
  }
  /** Adds an interception rule; resolves with its id. */
  async intercept(action: P.RuleAction, options: { url?: string; method?: string } = {}): Promise<number> {
    return (await this.call("net.intercept", clean({ action, url: options.url, method: options.method }))).id;
  }
  async rules(): Promise<P.RuleInfo[]> {
    return (await this.call("net.rules", {})).rules;
  }
  async removeRule(id: number): Promise<void> {
    await this.call("net.unintercept", { id });
  }
  async resolve(id: number, decision: P.Decision): Promise<void> {
    await this.call("net.resolve", { id, decision });
  }
  /** Sends a captured request again. A request that isn't a read is held first, as in `send`. */
  async replay(id: number, options: { modify?: P.Modification; timeout?: number; confirm?: string } = {}): Promise<P.Exchange> {
    return this.call("net.replay", clean({ id, modify: options.modify, timeout_ms: (options.timeout ?? 30) * 1000, confirm: options.confirm }));
  }
  /**
   * Sends a new request through the session. A request that isn't a read (not a GET, HEAD or OPTIONS; a POST that
   * isn't a GraphQL query) is held first: it rejects with `needs_confirmation`, the request in `error.data.preview`
   * and a key in `error.data.confirm`. Send it again with `confirm` set to that key.
   */
  async send(url: string, options: { method?: string; headers?: P.Header[]; body?: string; timeout?: number; confirm?: string } = {}): Promise<P.Exchange> {
    return this.call("net.send", clean({ url, method: options.method ?? "GET", headers: options.headers, body: options.body, timeout_ms: (options.timeout ?? 30) * 1000, confirm: options.confirm }));
  }

  // ── workflows ──

  async workflows(url?: string): Promise<P.WorkflowInfo[]> {
    return (await this.call("workflow.list", url ? { url } : {})).workflows;
  }
  async workflow(name: string): Promise<P.Workflow> {
    return this.call("workflow.get", { name });
  }
  async saveWorkflow(spec: P.WorkflowSpec): Promise<P.WorkflowInfo> {
    return this.call("workflow.save", spec);
  }
  async learnWorkflow(name: string, page: Page, options: { inputs?: Record<string, string>; examples?: string[] } = {}): Promise<P.WorkflowLearnResult> {
    return this.call("workflow.learn", { name, page: page.id, inputs: options.inputs ?? {}, examples: options.examples ?? [] });
  }
  async deleteWorkflow(name: string): Promise<void> {
    await this.call("workflow.delete", { name });
  }
  async runWorkflow(name: string, options: { params?: Record<string, unknown>; resume?: unknown; answer?: unknown; allowSideEffects?: boolean; timeout?: number; itHappened?: boolean } = {}): Promise<P.RunOutcome> {
    return this.call("workflow.run", clean({
      name,
      params: options.params,
      resume: options.resume,
      answer: options.answer,
      allow_side_effects: options.allowSideEffects || undefined,
      it_happened: options.itHappened || undefined,
      timeout_ms: (options.timeout ?? 120) * 1000,
    }) as P.WorkflowRunParams);
  }

  // ── challenges, resources, credentials ──

  async handleChallenges(enabled = true): Promise<void> {
    await this.call("challenge.handle", { enabled });
  }
  async challengeDone(page: Page | string, solved: boolean, note?: string): Promise<void> {
    await this.call("challenge.done", clean({ page: typeof page === "string" ? page : page.id, solved, note }));
  }
  async challenges(): Promise<P.Challenge[]> {
    return (await this.call("challenge.list", {})).challenges;
  }
  /** Stops loading these kinds of resources (`image`, `media`, `font`…) in this agent's pages; resolves with the kinds now blocked. */
  async blockResources(kinds: string[]): Promise<string[]> {
    return (await this.call("resources.block", { kinds })).kinds;
  }
  async addCredential(site: string, username: string, password: string): Promise<void> {
    await this.call("credential.add", { site, username, password });
  }
  async credentials(): Promise<P.CredentialInfo[]> {
    return (await this.call("credential.list", {})).credentials;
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

/** One call: its result, or a `PurowserError`. */
async function ask(transport: Transport, method: string, params: unknown): Promise<unknown> {
  let reply;
  try {
    reply = await transport.call(method, params);
  } catch (e) {
    if (e instanceof ConnectionClosed) throw new PurowserError("engine_crashed", "the browser closed the connection");
    throw e;
  }
  return unwrap(reply);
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

  /**
   * The interactive elements, with refs for actions (on-screen ones first within the budget; 0 = all), and the rest of
   * the answer on the array (`truncated`, `state`, `viewport`…). `find`: only those with these words in them or in their
   * heading. `peek`: a look for a program that shows the page; what the agent's own next look is told stays the same.
   */
  async view(options: { budgetBytes?: number; now?: boolean; find?: string; peek?: boolean } = {}): Promise<View> {
    const { nodes, ...rest } = await this.browser.call("tree.view", clean({
      page: this.id,
      budget_bytes: options.budgetBytes,
      now: options.now || undefined,
      find: options.find,
      peek: options.peek || undefined,
    }));
    return beside((nodes ?? []).map((n) => new Node(n)), rest);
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

  /**
   * The visible viewport as an image (JPEG, or PNG), with the `state` and the `viewport` it shows on it. `full`: the whole
   * page, which the browser goes down once for it; `cut` says when it isn't all of the page.
   */
  async screenshot(options: { png?: boolean; maxWidth?: number; full?: boolean } = {}): Promise<Picture> {
    const { data, ...rest } = await this.browser.call("page.screenshot", clean({ page: this.id, format: options.png ? "png" : "jpeg", max_width: options.maxWidth, full: options.full }) as P.ScreenshotParams);
    return beside(Buffer.from(data, "base64"), rest);
  }

  /**
   * Trusted click. A click that sends, posts, buys or deletes is held first: it rejects with `needs_confirmation`,
   * what would go out in `error.data.preview` and a key in `error.data.confirm`. Look at the preview, then click
   * again with `confirm` set to that key.
   */
  click(t: Target, options: { requestId?: string; confirm?: string } = {}): Promise<Action> {
    return this.act("act.click", { target: target(t), request_id: options.requestId, confirm: options.confirm });
  }
  dblclick(t: Target, options: { confirm?: string } = {}): Promise<Action> {
    return this.act("act.dblclick", { target: target(t), confirm: options.confirm });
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
  /** Enter that sends a form (or Enter and Space on a button that sends) is held like a click: see `click`. */
  press(key: string, options: { confirm?: string } = {}): Promise<Action> {
    return this.act("act.press", { key, confirm: options.confirm });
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

  /** Sleeps after `secs` seconds without a call on it (`null`: never). */
  async sleepAfter(secs: number | null): Promise<void> {
    await this.browser.call("page.sleep_after", { page: this.id, secs });
  }
  /** Wakes it if it slept; resolves with whether it did. */
  async awake(): Promise<boolean> {
    return (await this.browser.call("page.awake", { page: this.id })).woke ?? false;
  }
  /** Asks the user to do something in this tab (a sign-in, a check); resolves once they give it back. */
  async askHelp(reason: string, timeout = 300): Promise<void> {
    await this.browser.call("page.ask_help", { page: this.id, reason, timeout_ms: timeout * 1000 });
  }
  /** Lets the user type a secret into a field; the agent never sees it. */
  fillSecret(t: Target, timeout = 300): Promise<Action> {
    return this.act("act.fill_secret", { target: target(t), timeout_ms: timeout * 1000 });
  }
  /** Types a saved sign-in's `username` or `password` field; the agent never sees the password. */
  fillCredential(t: Target, field: P.CredentialField, options: { site?: string; username?: string; timeout?: number } = {}): Promise<Action> {
    return this.act("act.fill_credential", { target: target(t), field, site: options.site, username: options.username, timeout_ms: (options.timeout ?? 120) * 1000 });
  }
  /** Fills several fields at once: text for a text field, `true`/`false` for a check box, `{label}`/`{value}` for a list. */
  fillForm(fields: Array<[Target, string | boolean | { label: string } | { value: string }]>): Promise<Action> {
    return this.act("act.fill_form", {
      fields: fields.map(([t, v]) =>
        typeof v === "boolean" ? { target: target(t), checked: v } : typeof v === "string" ? { target: target(t), text: v } : { target: target(t), ...v },
      ),
    });
  }
  /** Saves a file the page links to, with the page's cookies; resolves with where it went. */
  async save(url: string, options: { name?: string; timeout?: number } = {}): Promise<P.NetSaveResult> {
    return this.browser.call("net.save", clean({ page: this.id, url, name: options.name, timeout_ms: (options.timeout ?? 60) * 1000 }));
  }
  /** Copies an image (an element's, or at `url`) to the agent's clipboard. */
  async copyImage(options: { target?: Target; url?: string } = {}): Promise<P.ActCopyImageResult> {
    return this.browser.call("act.copy_image", clean({ page: this.id, target: options.target === undefined ? undefined : target(options.target), url: options.url }));
  }
  /** Pastes the agent's clipboard (or, `native`, the system's) into `t` or where the focus is. */
  paste(t?: Target, options: { native?: boolean } = {}): Promise<Action> {
    return this.act("act.paste", { target: t === undefined ? undefined : target(t), clipboard: options.native ? "system" : undefined });
  }
  /** Pushes this page's DOM changes as `dom.` events (or stops). */
  async observe(on = true): Promise<void> {
    await this.browser.call("page.observe", { page: this.id, on });
  }
  /** Answers the open dialog (alert, confirm, prompt). */
  async dialog(accept = true, text?: string): Promise<void> {
    await this.browser.call("page.dialog", clean({ page: this.id, accept, text }));
  }

  /** Structured data: tables, lists, forms, JSON-LD, images. */
  async extract(...kinds: string[]): Promise<P.TreeExtractResult> {
    return this.browser.call("tree.extract", { page: this.id, kinds } as P.TreeExtractParams);
  }
}
