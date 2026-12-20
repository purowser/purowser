// The command that starts Purowser's MCP server on this Mac, for an MCP client's configuration.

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
