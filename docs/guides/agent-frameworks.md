# Agent frameworks

An agent built in a framework gets the browser through Purowser's MCP server: the same tools, answers and
instructions any MCP client gets, registered the framework's own way. The SDKs do the wiring.

| Framework | Package | What to use |
|---|---|---|
| Pydantic AI | `pip install "purowser[pydantic-ai]"` | `purowser.pydantic_ai.Purowser`, a capability |
| LangChain | `pip install "purowser[langchain]"` | `purowser.langchain.PurowserMiddleware`, a middleware |
| Pi | `pi install npm:purowser` | the package's extension (`purowser/pi`) |
| Any other MCP client | either SDK | `mcp_command()` / `mcpCommand()`: the command to start |

Purowser must be installed, running, with **Purowser → Allow Agent Control** on. Each takes the same options as
`mcp_command`: `agent` (whose tabs these are; they survive between runs), `profile`, `session` (a headless session
of `purowserd`), `tools` (the groups listed from the start: `code` by default, `core` for one tool per action, `all`),
`pace`, `app`.

## Pydantic AI
```python
from pydantic_ai import Agent
from purowser.pydantic_ai import Purowser

agent = Agent("your-provider:your-model", capabilities=[Purowser(agent="research")])
result = await agent.run("What is the newest release on example.com/releases?")
```
The server is Pydantic AI's to start and stop, as with any MCP toolset. `skill=True` offers the skill as a capability the model loads when a task needs it; `skill="always"` puts its text in
the instructions from the start. `instructions=False` leaves the server's own instructions out.

## LangChain
```python
from langchain.agents import create_agent
from purowser.langchain import PurowserMiddleware

with PurowserMiddleware(agent="research") as browser:
    agent = create_agent("your-provider:your-model", middleware=[browser])
    agent.invoke({"messages": [("user", "What is the newest release on example.com/releases?")]})
```
The middleware starts the server once and keeps it until `close()` (or the end of the `with` block): the tool
groups that are on belong to the server, so one server keeps them for the whole conversation. Works with `invoke`
and `ainvoke`. `skill=True` adds the skill's text after the instructions; `tool_prefix="web"`
names the tools `web_<tool>` for an agent that already has a tool of the same name.

## Pi
```sh
pi install npm:purowser      # or, for one run: pi -e npm:purowser
```
Pi then has the browser's tools (`mcp__purowser__<tool>`), the server's instructions in its system prompt, and the
skill (`/skill:purowser`; the model reads it when a task needs it).

With options, use an extension of your own in place of the installed package (both together fail: Pi refuses a
second server of the same name). In `~/.pi/agent/extensions/purowser/`, run `npm install purowser` and write
`index.ts`:
```ts
import { purowser } from "purowser/pi";
export default purowser({ agent: "research", tools: "core", exposure: "direct" });
```
`exposure` is Pi's: `direct` (the default) declares the tools to the model, `codemode` leaves them to Pi's scripts,
`deferred` to its tool search. Needs a Pi whose extensions can register MCP servers (tested with 1.11); with an
older Pi, or where Purowser isn't installed, the extension does nothing.

## The skill
`.agents/skills/purowser/SKILL.md` says how to do web tasks with the tools: which look answers a question in one
call, a page's steps in one script, tabs, lists, counting, steps that send and wait for a yes, what is the person's
to do. A host that reads Agent Skills from the repository's folder has it as it is. Both SDK packages carry a copy:
`purowser.skill()` / `skill()` give its name, description and text, `skills_path()` / `skillsPath()` the folder a
host that loads skills from folders takes.

## What reaches the model
- **Tools:** the server's, by its names. With `tools="code"` (the default) a few tools and `run_script`; the model
  turns on others with `more_tools`, and they are in its next request.
- **Instructions:** the server's own, from the installed app.
- **Held steps:** a tool that would send, buy or delete answers "not done yet" with what would go out; the same call
  with `confirm: true` sends it ([approvals](approvals.md)). The browser holds the step, so the yes may come in a
  later run.
- **Never:** a password, a one-time code, a card number ([credentials](credentials.md)).

## Tested with
Pydantic AI 2.83 (and 2.66), LangChain 1.7, Pi 1.11, each with a scripted model against the real browser (IT-519,
IT-520: `PUROWSER_SDK_PYTHON` names a Python that has the two frameworks, `PUROWSER_PI` Pi's program; without them
those two tests do nothing).
