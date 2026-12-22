// Purowser for Pi: an extension that gives Pi the browser.
//
//   pi install npm:purowser        # the package names this extension: Pi loads it from then on
//   pi -e npm:purowser             # or for one run
//
// With options, an extension of your own in place of the installed package (Pi refuses a second server of the same
// name, so not both): in `~/.pi/agent/extensions/purowser/`, `npm install purowser` and an `index.ts`:
//
//   import { purowser } from "purowser/pi";
//   export default purowser({ agent: "research", tools: "core" });
//
// The extension registers Purowser's MCP server with Pi (`pi.registerMcpServer`), so Pi starts it, keeps it for the
// session and follows the tools it turns on later; it adds the instructions the server gives every client to the
// system prompt; and it offers Purowser's skill (`/skill:purowser`), which the model loads when a task needs it.
// Needs a Pi whose extensions can register MCP servers (tested with 1.11) and Purowser for macOS; where either is
// missing it does nothing.
// Nothing of Pi's is imported here.

import { mcpCommand, mcpInstructions, type McpCommand, type McpCommandOptions } from "./mcp.ts";
import { skillsPath } from "./skill.ts";

/** What this extension takes of Pi's extension API. */
export interface PiApi {
  registerMcpServer?: (name: string, config: Record<string, unknown>) => void;
  getAllTools?: () => Array<{ name: string }>;
  on(event: string, handler: (event: any, ctx: any) => unknown): void;
}

export interface PurowserPiOptions extends McpCommandOptions {
  /** The server's name in Pi; its tools are `mcp__<name>__<tool>`. Default `purowser`. */
  name?: string;
  /**
   * How Pi gives the tools to the model: `direct` (the default: declared like Pi's own tools), `codemode` (called
   * from Pi's scripts) or `deferred` (found by Pi's tool search).
   */
  exposure?: "direct" | "codemode" | "deferred";
  /** The server's own instructions are added to the system prompt. Default true. */
  instructions?: boolean;
  /** Purowser's skill is offered: its description is listed, the model reads it when a task needs it. Default true. */
  skill?: boolean;
}

const DESCRIPTION = "The Purowser browser: open pages in tabs of your own, read them, act on them";
// The server's words when tools came on: asked for (`more_tools`), and brought by a page.
const CAME_ON = "on now: ";
const CAME_ON_BY_ITSELF = "turned on for you: ";

/**
 * The extension, with options. The agent's name is `pi` unless given (its tabs and notes are its own and survive
 * between sessions).
 */
export function purowser(options: PurowserPiOptions = {}): (pi: PiApi) => void {
  const { name = "purowser", exposure = "direct", instructions = true, skill = true, ...server } = options;
  return (pi) => {
    // A Pi from before its MCP support: nothing to register with.
    if (typeof pi.registerMcpServer !== "function") return;
    let command: McpCommand;
    try {
      command = mcpCommand({ agent: "pi", ...server });
    } catch {
      // Not on macOS, or Purowser isn't installed: the extension stays out of the way.
      return;
    }
    pi.registerMcpServer(name, { command: command.command, args: command.args, exposure, description: DESCRIPTION });
    if (skill) {
      pi.on("resources_discover", () => ({ skillPaths: [skillsPath()] }));
    }
    // The server says when tools came on (`more_tools`, or a group a page brought), and Pi lists them a moment
    // later: without a wait the very next request to the model would go without them. An answer that says so waits
    // for Pi's list of this server's tools to change, two seconds at most.
    const prefix = `mcp__${name.replace(/[^A-Za-z0-9_]/g, "_")}__`;
    const listed = () => (pi.getAllTools?.() ?? []).filter((tool) => tool.name.startsWith(prefix)).length;
    const before = new Map<string, number>();
    pi.on("tool_call", (event) => {
      if (typeof event?.toolName === "string" && event.toolName.startsWith(prefix)) before.set(event.toolCallId, listed());
      return undefined;
    });
    pi.on("tool_result", async (event) => {
      const had = before.get(event?.toolCallId);
      before.delete(event?.toolCallId);
      if (had === undefined || typeof pi.getAllTools !== "function") return undefined;
      const said = Array.isArray(event.content) ? event.content.map((part: any) => part?.text ?? "").join("") : "";
      if (!said.startsWith(CAME_ON) && !said.includes(CAME_ON_BY_ITSELF)) return undefined;
      for (const until = Date.now() + 2000; Date.now() < until && listed() === had; ) {
        await new Promise((resolve) => setTimeout(resolve, 20));
      }
      return undefined;
    });
    if (instructions) {
      // Asked of the server once per session, when the first prompt needs them.
      let asked: Promise<string | undefined> | undefined;
      pi.on("session_start", () => {
        asked = undefined;
      });
      pi.on("before_agent_start", async (event) => {
        asked ??= mcpInstructions(command).catch(() => undefined);
        const text = await asked;
        const prompt: string = event?.systemPrompt ?? "";
        if (!text || prompt.includes(text)) return undefined;
        const head = `Purowser (its tools are named ${prefix}<tool> here):`;
        return { systemPrompt: `${prompt}\n\n${head}\n${text}` };
      });
    }
  };
}

export default purowser();
