// One connection to the browser: JSON-RPC 2.0, one message per line, over its local socket. Calls overlap: each
// request goes out at once with its own id and waits only for its own answer; pushed events (after
// `events.subscribe`) queue for whoever reads them.

import { connect, type Socket } from "node:net";

export class ConnectionClosed extends Error {
  constructor() {
    super("the browser closed the connection");
    this.name = "ConnectionClosed";
  }
}

export interface Reply {
  id?: number;
  result?: unknown;
  error?: { code: number; message: string; data?: Record<string, unknown> };
}

export interface Pushed {
  method: string;
  params: unknown;
}

/** What a call may take beyond its own limit: the browser still ends what was under way and looks at the page. */
const PAST_ITS_LIMIT_MS = 60_000;

/**
 * How many milliseconds to wait for the answer to a call: `patienceMs`, or longer where the call itself may take longer
 * (a script runs for ten minutes at most, a person has five to help, and a long text is typed key by key). 0: no limit.
 */
export function answerWithin(method: string, params: unknown, patienceMs: number): number {
  const p = (params ?? {}) as { timeout_ms?: unknown; text?: unknown; fields?: { text?: unknown }[] };
  let limit = typeof p.timeout_ms === "number" ? p.timeout_ms : 0;
  // At the pace of a person about a fifth of a second a key.
  const typed = (of: { text?: unknown }) => (typeof of.text === "string" ? 300 * of.text.length : 0);
  if (method === "act.type") limit = typed(p);
  else if (method === "act.fill_form") limit = (p.fields ?? []).reduce((sum, f) => sum + typed(f), 0);
  else if (!limit && (method === "page.ask_help" || method === "act.fill_secret")) limit = 300_000;
  return patienceMs > 0 && limit > 0 ? Math.max(patienceMs, limit + PAST_ITS_LIMIT_MS) : patienceMs;
}

interface Waiting {
  resolve: (r: Reply) => void;
  reject: (e: Error) => void;
  timer?: ReturnType<typeof setTimeout>;
}

export class Transport {
  private socket: Socket;
  private nextId = 1;
  private pending = new Map<number, Waiting>();
  private buffer = "";
  private pushed: Pushed[] = [];
  private readers: Array<(p: Pushed | null) => void> = [];
  private closed = false;
  readonly timeoutMs: number;

  private constructor(socket: Socket, timeoutMs: number) {
    this.socket = socket;
    this.timeoutMs = timeoutMs;
    socket.setEncoding("utf8");
    socket.on("data", (chunk: string) => this.receive(chunk));
    socket.on("close", () => this.end());
    socket.on("error", () => this.end());
  }

  static open(path: string, timeoutMs: number): Promise<Transport> {
    return new Promise((resolve, reject) => {
      const socket = connect(path);
      socket.once("connect", () => resolve(new Transport(socket, timeoutMs)));
      socket.once("error", reject);
    });
  }

  private receive(chunk: string): void {
    this.buffer += chunk;
    let at: number;
    while ((at = this.buffer.indexOf("\n")) >= 0) {
      const line = this.buffer.slice(0, at);
      this.buffer = this.buffer.slice(at + 1);
      if (!line.trim()) continue;
      let message: Reply & Partial<Pushed>;
      try {
        message = JSON.parse(line);
      } catch {
        continue;
      }
      if (message.id != null && message.method === undefined) {
        const waiting = this.pending.get(message.id);
        if (waiting) {
          this.pending.delete(message.id);
          if (waiting.timer) clearTimeout(waiting.timer);
          waiting.resolve(message);
        }
      } else if (typeof message.method === "string") {
        const p = { method: message.method, params: message.params };
        const reader = this.readers.shift();
        if (reader) reader(p);
        else this.pushed.push(p);
      }
    }
  }

  private end(): void {
    if (this.closed) return;
    this.closed = true;
    for (const waiting of this.pending.values()) {
      if (waiting.timer) clearTimeout(waiting.timer);
      waiting.reject(new ConnectionClosed());
    }
    this.pending.clear();
    for (const reader of this.readers.splice(0)) reader(null);
  }

  /** Sends one request; resolves with its response as sent (`result` or `error`). */
  call(method: string, params: unknown, timeoutMs = answerWithin(method, params, this.timeoutMs)): Promise<Reply> {
    if (this.closed) return Promise.reject(new ConnectionClosed());
    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const waiting: Waiting = { resolve, reject };
      if (timeoutMs > 0) {
        waiting.timer = setTimeout(() => {
          this.pending.delete(id);
          reject(new Error(`${method}: no answer in ${timeoutMs} ms`));
        }, timeoutMs);
      }
      this.pending.set(id, waiting);
      this.socket.write(JSON.stringify({ jsonrpc: "2.0", id, method, params: params ?? {} }) + "\n");
    });
  }

  /** The next pushed message; `null` after `timeoutMs` without one (never, when it is undefined). */
  nextPushed(timeoutMs?: number): Promise<Pushed | null> {
    const queued = this.pushed.shift();
    if (queued) return Promise.resolve(queued);
    if (this.closed) return Promise.reject(new ConnectionClosed());
    return new Promise((resolve, reject) => {
      let timer: ReturnType<typeof setTimeout> | undefined;
      const reader = (p: Pushed | null) => {
        if (timer) clearTimeout(timer);
        if (p === null) reject(new ConnectionClosed());
        else resolve(p);
      };
      this.readers.push(reader);
      if (timeoutMs !== undefined) {
        timer = setTimeout(() => {
          this.readers = this.readers.filter((r) => r !== reader);
          resolve(null);
        }, timeoutMs);
      }
    });
  }

  close(): void {
    this.socket.end();
    this.socket.destroy();
    this.end();
  }
}
