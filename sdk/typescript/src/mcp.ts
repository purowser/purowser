// The command that starts Purowser's MCP server on this Mac, for an MCP client's configuration.

import { spawn } from "node:child_process";
import { accessSync, constants, statSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

import { PurowserError } from "./error.ts";

/** How an MCP client starts Purowser's MCP server: run `command` with `args`. */
export interface McpCommand {
  command: string;
  args: string[];
}

export interface McpCommandOptions {
  /** The agent's name (the server's default: `mcp`). */
  agent?: string;
  /** A profile other than the default one. */
  profile?: string;
  /** A control socket, in place of a profile. */
  socket?: string;
  /** A headless session of `purowserd`. */
  session?: string;
  /** Tool groups (`all`, or `core` and groups). */
  tools?: string | string[];
  pace?: "instant" | "quick" | "person";
  speculativeWorkflows?: boolean;
  /** The app bundle; else `PUROWSER_APP`, else /Applications and ~/Applications. */
  app?: string;
}

/** Where the lookup happens; tests give their own. */
export interface McpLookup {
  platform: string;
  envApp?: string;
  home: string;
  systemApps: string;
}

/**
 * The command that starts Purowser's MCP server on this Mac (`purowser-mcp` in the app), with the options given as
 * its arguments; the server's own defaults stand for the rest. Throws `PurowserError` (`unsupported`) when the app
 * isn't there, or off macOS; `invalid_request` for both `profile` and `socket`.
 */
export function mcpCommand(options: McpCommandOptions = {}): McpCommand {
  return mcpCommandIn({ platform: process.platform, envApp: process.env.PUROWSER_APP, home: homedir(), systemApps: "/Applications" }, options);
}

export function mcpCommandIn(where: McpLookup, options: McpCommandOptions = {}): McpCommand {
  if (where.platform !== "darwin") {
    throw new PurowserError("unsupported", "Purowser's MCP server runs on macOS", { capability: "mcp" });
  }
  if (options.profile && options.socket) {
    throw new PurowserError("invalid_request", "give a profile or a socket, not both");
  }
  // A given app (or PUROWSER_APP) alone: a wrong path is an error, never another copy.
  const given = options.app || where.envApp;
  const bundles = given
    ? [resolve(expandHome(given, where.home))]
    : [join(where.systemApps, "Purowser.app"), join(where.home, "Applications", "Purowser.app")];
  const looked = bundles.map((b) => join(b, "Contents", "MacOS", "purowser-mcp"));
  const command = looked.find(runnable);
  if (command === undefined) {
    throw new PurowserError("unsupported", `Purowser's MCP server isn't installed: no ${looked.join(" or ")}`, {
      capability: "mcp",
      looked_in: looked,
    });
  }
  const args: string[] = [];
  if (options.agent) args.push("--agent", options.agent);
  if (options.profile) args.push("--profile", resolve(expandHome(options.profile, where.home)));
  if (options.socket) args.push("--socket", resolve(expandHome(options.socket, where.home)));
  if (options.session) args.push("--session", options.session);
  if (options.tools && options.tools.length > 0) {
    args.push("--tools", typeof options.tools === "string" ? options.tools : options.tools.join(","));
  }
  if (options.pace) args.push("--pace", options.pace);
  if (options.speculativeWorkflows) args.push("--speculative-workflows");
  return { command, args };
}

/**
 * The instructions an MCP server gives every client up front, asked of the server itself (so they are the installed
 * browser's): starts `command`, greets it, and ends it again. `undefined` when the server gives none. Rejects with
 * `PurowserError` (`unsupported`) when it can't be started or doesn't answer in `timeoutMs` (default 10 s). The
 * server isn't told to do anything: no browser is needed for this.
 */
export function mcpInstructions(command: McpCommand, timeoutMs = 10_000): Promise<string | undefined> {
  return new Promise((resolve, reject) => {
    const child = spawn(command.command, command.args, { stdio: ["pipe", "pipe", "ignore"] });
    let buffer = "";
    let settled = false;
    const finish = (run: () => void) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      child.stdin.end();
      child.kill();
      run();
    };
    const refuse = (why: string) =>
      finish(() => reject(new PurowserError("unsupported", `Purowser's MCP server gave no instructions: ${why}`, { capability: "mcp" })));
    const timer = setTimeout(() => refuse(`no answer in ${timeoutMs} ms`), timeoutMs);
    child.on("error", (e) => refuse(e.message));
    child.on("exit", () => refuse("it ended"));
    child.stdin.on("error", () => {});
    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk: string) => {
      buffer += chunk;
      for (let at = buffer.indexOf("\n"); at >= 0; at = buffer.indexOf("\n")) {
        const line = buffer.slice(0, at);
        buffer = buffer.slice(at + 1);
        let message: { id?: unknown; result?: { instructions?: unknown }; error?: { message?: string } };
        try {
          message = JSON.parse(line);
        } catch {
          continue;
        }
        if (message.id !== 1) continue;
        if (message.error) return refuse(message.error.message ?? "refused");
        const text = message.result?.instructions;
        return finish(() => resolve(typeof text === "string" && text.trim() ? text : undefined));
      }
    });
    child.stdin.write(
      JSON.stringify({
        jsonrpc: "2.0",
        id: 1,
        method: "initialize",
        params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "purowser-typescript", version: "0" } },
      }) + "\n",
    );
  });
}

function expandHome(path: string, home: string): string {
  return path === "~" ? home : path.startsWith("~/") ? join(home, path.slice(2)) : path;
}

function runnable(path: string): boolean {
  try {
    if (!statSync(path).isFile()) return false;
    accessSync(path, constants.X_OK);
    return true;
  } catch {
    return false;
  }
}
