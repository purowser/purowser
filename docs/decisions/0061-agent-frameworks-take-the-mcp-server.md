# D-61: Agent frameworks take the MCP server

- Status: Decided (built)

## Context
People build agents in frameworks, and each framework has its own way to take tools, instructions and skills. The
SDKs spoke the control protocol and gave the command that starts the MCP server (`mcp_command`); wiring that command
into a framework was left to the reader. Three were asked for: Pydantic AI and LangChain (Python), Pi (TypeScript).

Two ways were open: build each framework's tools on the SDK's own calls (`Page.click`, …), or hand it the MCP
server. The MCP server's tools, their answers and its instructions are what the task rounds are measured on, and
what every other MCP client gets; tools built a second time on the SDK would be a second surface to keep and to
measure.

What was found when each was run against the real server with a scripted model:

- **The server has to live as long as the conversation.** Which tool groups are on, and what it knows of a page
  between two calls (what was pasted or attached, for a send's preview; the last look), live in the server. A client
  that starts a server per call forgets them and pays a start each time. A held step is not among them: the browser
  holds it, and `confirm: true` sends it from any server.
- **The tool list changes** (`more_tools`, a group a page brings). A framework that fixes its tools when the agent is
  built needs its own way to follow.
- **The instructions are the app's.** The server says them when it starts; a copy in an SDK would belong to another
  version.

## Decision
Each integration registers the MCP server the framework's own way, gives the server's instructions, and adds the
skill where asked.

**The integrations are eager.** The server's tools and its instructions go in directly: they are in the model's
first request. Nothing an integration brings is left to be found or loaded later unless the caller names that way
(a framework's deferred loading, its tool search, a listed skill). A model that has to discover the browser before
it can use it spends turns on that, and may not.

- **Pydantic AI** (`purowser.pydantic_ai.PurowserCapability`): a capability made of the framework's MCP capability
  over stdio, not deferred, instructions included. The skill, when asked for, is text in the instructions from the
  start (`skill="on_demand"`: a capability the model loads).
- **LangChain** (`purowser.langchain.PurowserMiddleware`): a middleware over one server process kept for its life by
  a small stdio client in the SDK. The server's tools are the agent's tools, its instructions follow the system
  prompt on every model call, and tools that come on later reach the next call and run (the framework's hooks for
  tools added while an agent runs). The framework's MCP adapter is not used: it starts a server for each call, and
  its lasting form is tied to one task. The skill, when asked for, follows the instructions as text: the framework
  has no skills of its own.
- **Pi** (`purowser/pi`): an extension that registers the server with Pi's own MCP support, its tools declared
  directly (Pi's default for a server leaves them to its scripts), and adds the server's instructions to the system
  prompt, read from the server by a short greeting as the session starts (Pi gives a server's instructions to the
  model only through its scripts' lookups). The skill, when asked for, is text after the instructions
  (`skill: "listed"`: Pi's own listing). An answer that says tools came on waits for Pi's list to change, so the next request
  has them. The npm package names the extension, so Pi can install it as a package.
- **One skill.** `.agents/skills/purowser/SKILL.md` is the skill; both packages carry a copy (`cargo xtask skill`),
  their tests fail on a stale copy, and a test of the MCP server fails when the skill names a tool or an argument
  that isn't there.
- **No dependency for the plain SDKs.** Python: extras (`purowser[pydantic-ai]`, `purowser[langchain]`) and modules
  the package never imports by itself. npm: nothing is added; the extension imports nothing of Pi's.
- **Defaults.** The server's instructions are on, the skill is off, everywhere.

## Consequences
- A new tool, a changed answer or new instructions reach all three with the app, with no SDK release.
- Tools are named as the server names them (Pi puts `mcp__purowser__` in front; LangChain takes a prefix when a name
  is taken).
- The Rust SDK has none of this: nothing asked for it yet.
- Which tools are listed from the start stays the server's `tools` option (`code` by default; other groups come on
  with `more_tools`, `all` lists everything): that is the server's own measured default, not an integration's to
  change.
- Not measured: what the skill does to how well tasks go. It is on by default nowhere.
