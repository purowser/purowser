---
title: Agent frameworks
description: "An agent you built in Pydantic AI, LangChain or Pi gets the browser in one line."
icon: plug
---
| Framework | Install | Use |
|---|---|---|
| Pydantic AI | `pip install "purowser[pydantic-ai]"` | `purowser.pydantic_ai.PurowserCapability`, a capability |
| LangChain | `pip install "purowser[langchain]"` | `purowser.langchain.PurowserMiddleware`, a middleware |
| Pi | `pi install npm:purowser` | the package's extension, `purowser/pi` |
| Any other MCP client | either SDK | `mcp_command()` or `mcpCommand()`: [the command to start](python.md#connect-an-mcp-client) |

Purowser must be open, with **Purowser → Allow Agent Control** on.

The agent gets the same tools, answers and instructions as any MCP client. They are in the model's first request, never left to be found later.

## Options

All of them take these:

| Option | What it sets |
|---|---|
| `agent` | whose tabs these are. They survive between runs |
| `tools` | the tools listed from the start: `code` (the default), `core` for one tool per action, or `all`. See [Connect an agent](../agents/connect.md#what-the-model-starts-with) |
| `profile`, `session` | another profile, or a [headless session](../agents/sessions.md) |
| `pace` | how long typing and clicking take |
| `app` | a copy of Purowser that isn't in Applications |

## Pydantic AI

```python
from pydantic_ai import Agent
from purowser.pydantic_ai import PurowserCapability

browser = PurowserCapability(agent="research")
agent = Agent("your-provider:your-model", capabilities=[browser])
result = await agent.run("What is the newest release on example.com/releases?")
```

Pydantic AI starts and stops the server, as with any MCP toolset. `instructions=False` leaves the server's own instructions out.

## LangChain

```python
from langchain.agents import create_agent
from purowser.langchain import PurowserMiddleware

with PurowserMiddleware(agent="research") as browser:
    agent = create_agent("your-provider:your-model", middleware=[browser])
    question = "What is the newest release on example.com/releases?"
    agent.invoke({"messages": [("user", question)]})
```

It works with `invoke` and `ainvoke`. The middleware starts one server and keeps it until the `with` block ends, or until `close()`. The tool groups a model turned on belong to the server, so they stay on for the whole conversation.

`tool_prefix="web"` names the tools `web_<tool>`, for an agent that already has a tool of the same name.

## Pi

```sh
pi install npm:purowser      # or, for one run: pi -e npm:purowser
```

Pi then has the browser's tools, as `mcp__purowser__<tool>`, and the server's instructions in its system prompt. Both are there from the first prompt.

To set options, use an extension of your own in place of the installed package. Not both: Pi refuses a second server of the same name.

1. In `~/.pi/agent/extensions/purowser/`, run `npm install purowser`.
2. Write `index.ts` there:

    ```ts
    import { purowser } from "purowser/pi";
    export default purowser({
      agent: "research",
      tools: "core",
      exposure: "direct",
    });
    ```

Besides the options above, it takes:

| Option | Default | What it sets |
|---|---|---|
| `name` | `purowser` | the server's name in Pi |
| `exposure` | `direct` | `direct` declares the tools to the model. `codemode` leaves them to Pi's scripts, and `deferred` to its tool search: both come later than the first request |
| `instructions` | on | the server's instructions, in the system prompt |
| `skill` | off | [the skill](#the-skill) |

`agent` is `pi` unless you name one. The extension needs a Pi whose extensions can register MCP servers. With an older one, or where Purowser isn't installed, it does nothing.

## The skill

A text that says how to do web tasks well with these tools: which look answers a question in one call, how to put a page's steps into one script, what to do with tabs, lists and counting, how steps that send work, and what is the person's to do.

It isn't added unless you ask:

| Framework | As text, from the first request | On demand |
|---|---|---|
| Pydantic AI | `skill=True` | `skill="on_demand"`: a capability the model loads when a task needs it |
| LangChain | `skill=True` | |
| Pi | `skill: true` | `skill: "listed"`: Pi's own way, `/skill:purowser` |

As text, it comes after the instructions.

A host that reads Agent Skills from a repository finds it in `.agents/skills/purowser/SKILL.md`. Both SDK packages carry a copy too: `skill()` gives its name, description and text, and `skills_path()` or `skillsPath()` the folder, for a host that loads skills from folders.

## What reaches the model

- **Tools.** From the first request, by the server's names. With `code`, that is a few tools and `run_script`. The model turns on other groups with `more_tools`, and has them in its next request.
- **Instructions.** The server's own, from the installed app.
- **Held steps.** A tool that would send, buy or delete answers "not done yet", with what would go out. The same call with `confirm: true` sends it. The browser holds the step, so the yes may come in a later run. See [Before an agent sends](../agents/sends.md).
- **Never** a password, a one-time code or a card number. See [Saved sign-ins](../agents/sign-ins.md).

## Tested with

Pydantic AI 2.84 and 2.66, LangChain 1.7, and Pi 1.11, each against the real browser.
