"""The framework integrations against a running Purowser, with scripted models (no model provider, no network):

    python integrations_live.py <sdk dir> <app bundle> <profile> <fixtures url> [pydantic-ai|langchain ...]

What each must show: the server's tools and instructions reach the model; a page opens; tools the server turns on
later reach the next request and can be called (they are the server's: one server for a conversation keeps them); a
held step goes with ``confirm: true``; the skill is offered the framework's own way. Run by the integration test that starts the
browser with a profile of its own; a framework that isn't installed is reported as skipped."""

import asyncio
import importlib.util
import json
import os
import sys

SDK, APP, PROFILE, SITE = sys.argv[1:5]
ONLY = sys.argv[5:]
sys.path.insert(0, SDK)
os.environ.setdefault("PYDANTIC_AI_NO_BANNER", "1")

# What was measured and isn't asserted (it is the framework's to decide), printed with the result.
notes = {}
OPENING = "Drive the Purowser browser"
SKILL_HEADING = "# Working in Purowser"
CODE_TOOLS = {"open_page", "read", "view", "list_pages", "close_page", "run_script", "more_tools"}


def check(condition, what):
    if not condition:
        raise AssertionError(what)


def page_id(text):
    """`page p1.2 — Title — url`: the id."""
    words = text.replace("already open: ", "").split()
    check(len(words) > 1 and words[0] == "page", f"no page id in {text[:80]!r}")
    return words[1]


# ── Pydantic AI ─────────────────────────────────────────────────────────────────────────────────────────────────

def pydantic_ai():
    from pydantic_ai import Agent
    from pydantic_ai.messages import ModelResponse, TextPart, ToolCallPart
    from pydantic_ai.models.function import FunctionModel

    from purowser.pydantic_ai import PurowserCapability

    def returned(messages):
        return [(p.tool_name, str(p.content)) for p in getattr(messages[-1], "parts", [])
                if p.part_kind == "tool-return"]

    def everything(messages, info):
        """All the text the model is given: its instructions and every part of the conversation."""
        parts = [getattr(info, "instructions", None) or ""]
        for message in messages:
            parts.append(str(getattr(message, "instructions", "") or ""))
            parts += [str(getattr(p, "content", "")) for p in getattr(message, "parts", [])]
        return "\n".join(parts)

    def run(capability, script):
        seen = []

        def model(messages, info):
            step = len(seen)
            seen.append({"tools": {t.name for t in info.function_tools}, "text": everything(messages, info),
                         "returned": returned(messages), "schemas": {t.name: t.parameters_json_schema
                                                                     for t in info.function_tools}})
            calls = script(step, seen)
            if calls:
                return ModelResponse(parts=[ToolCallPart(name, arguments) for name, arguments in calls])
            return ModelResponse(parts=[TextPart("done")])

        result = asyncio.run(Agent(FunctionModel(model), capabilities=[capability]).run("go"))
        check(result.output == "done", result.output)
        return seen

    # Tools, instructions, a page, tools that come on later.
    def first(step, seen):
        if step == 0:
            return [("open_page", {"url": SITE + "/page?title=Shop", "then": "read"})]
        if step == 1:
            return [("more_tools", {"enable": ["research"]})]
        if step == 2:
            return [("extract", {"page": page_id(seen[1]["returned"][0][1]), "kinds": ["lists"]})]
        return None

    seen = run(PurowserCapability("it-pydantic", app=APP, profile=PROFILE), first)
    # Eager: the tools and the instructions are in the first request, and nothing is there to be loaded later.
    check(seen[0]["tools"] == CODE_TOOLS, f"tools at the start: {sorted(seen[0]['tools'])}")
    check(OPENING in seen[0]["text"], "the server's instructions are not in the model's")
    check(SKILL_HEADING not in seen[0]["text"], "the skill without being asked for")
    check("Shop" in seen[1]["returned"][0][1], seen[1]["returned"])
    check({"extract", "site_files"} <= seen[2]["tools"], f"after more_tools: {sorted(seen[2]['tools'])}")
    check(seen[3]["returned"][0][0] == "extract" and "forbidden" not in seen[3]["returned"][0][1],
          seen[3]["returned"])

    # A held step goes with confirm: true, in the same run.
    def held(step, seen):
        if step == 0:
            return [("open_page", {"url": SITE + "/sends"})]
        if step == 1:
            page = page_id(seen[1]["returned"][0][1])
            return [("click", {"page": page, "selector": "#w-order"})]
        if step == 2:
            page = page_id(seen[1]["returned"][0][1])
            return [("click", {"page": page, "selector": "#w-order", "confirm": True})]
        return None

    seen = run(PurowserCapability("it-pydantic", app=APP, profile=PROFILE, tools="core"), held)
    check("click" in seen[0]["tools"], sorted(seen[0]["tools"]))
    check("not done yet" in seen[2]["returned"][0][1], f"not held: {seen[2]['returned']}")
    check("not done yet" not in seen[3]["returned"][0][1] and "forbidden" not in seen[3]["returned"][0][1],
          f"the confirmed click: {seen[3]['returned']}")

    # Across runs. The server runs while a run does, or for the whole of an `async with agent:` block. A held step is
    # the browser's to hold, so it can be confirmed from another run, and another server, all the same; tools turned
    # on in one run are listed in the next of the same block.
    def across(keep):
        import subprocess
        from pydantic_ai import Agent
        from pydantic_ai.messages import ModelResponse, TextPart, ToolCallPart
        from pydantic_ai.models.function import FunctionModel
        log = []

        def model(messages, info):
            log.append({"tools": {t.name for t in info.function_tools}, "returned": returned(messages)})
            turn = len(log)
            if turn == 1:
                return ModelResponse(parts=[ToolCallPart("open_page", {"url": SITE + "/sends"})])
            if turn == 2:
                return ModelResponse(parts=[
                    ToolCallPart("click", {"page": page_id(log[1]["returned"][0][1]), "selector": "#w-order"}),
                    ToolCallPart("more_tools", {"enable": ["research"]})])
            if turn == 4:  # the second run's first request
                return ModelResponse(parts=[ToolCallPart(
                    "click", {"page": page_id(log[1]["returned"][0][1]), "selector": "#w-order", "confirm": True})])
            return ModelResponse(parts=[TextPart("done")])

        browser = PurowserCapability("it-pydantic-runs", app=APP, profile=PROFILE, tools="core")
        agent = Agent(FunctionModel(model), capabilities=[browser])

        def servers():
            found = subprocess.run(["pgrep", "-f", "purowser-mcp --agent it-pydantic-runs"], capture_output=True,
                                   text=True)
            return len(found.stdout.split())

        between = []

        async def two_runs():
            if keep:
                async with agent:
                    await agent.run("hold")
                    between.append(servers())
                    await agent.run("confirm")
            else:
                await agent.run("hold")
                between.append(servers())
                await agent.run("confirm")

        asyncio.run(two_runs())
        check(len(log) == 5, f"{len(log)} requests")
        measured.append({"entered": keep, "servers between runs": between[0], "after": servers(),
                         "second run lists what the first turned on": "extract" in log[3]["tools"]})
        held = dict(log[2]["returned"])
        check("not done yet" in held["click"], f"not held: {held}")
        check("extract" in log[2]["tools"], "more_tools in the first run")
        if keep:
            check("extract" in log[3]["tools"], f"the second run's tools {sorted(log[3]['tools'])}")
        confirmed = log[4]["returned"][0][1]
        check("not done yet" not in confirmed and "forbidden" not in confirmed, f"keep={keep}: {confirmed[:160]}")

    measured = []
    across(keep=True)
    across(keep=False)
    notes["pydantic-ai across runs"] = measured

    # The skill asked for: in the instructions from the first request, with nothing to load later; and no
    # instructions when turned off.
    seen = run(PurowserCapability("it-pydantic", app=APP, profile=PROFILE, skill=True), lambda step, seen: None)
    check(OPENING in seen[0]["text"] and SKILL_HEADING in seen[0]["text"], "instructions and skill from the start")
    check("load_capability" not in seen[0]["tools"], sorted(seen[0]["tools"]))
    seen = run(PurowserCapability("it-pydantic", app=APP, profile=PROFILE, skill=True, instructions=False),
               lambda step, seen: None)
    check(SKILL_HEADING in seen[0]["text"] and OPENING not in seen[0]["text"], "skill on, instructions off")

    # The skill on demand, by name: listed by its description, loaded by the model.
    def loads(step, seen):
        if step == 0:
            return [("load_capability", {"id": "purowser-skill"})]
        return None

    seen = run(PurowserCapability("it-pydantic", app=APP, profile=PROFILE, skill="on_demand"), loads)
    check("load_capability" in seen[0]["tools"], sorted(seen[0]["tools"]))
    check("purowser-skill" in seen[0]["text"] and SKILL_HEADING not in seen[0]["text"], "the skill's listing")
    check(SKILL_HEADING in seen[1]["text"], "the skill's text after it was loaded")
    import pydantic_ai as module
    return module.__version__


# ── LangChain ───────────────────────────────────────────────────────────────────────────────────────────────────

def langchain():
    from langchain.agents import create_agent
    from langchain_core.language_models.chat_models import BaseChatModel
    from langchain_core.messages import AIMessage
    from langchain_core.outputs import ChatGeneration, ChatResult
    from langchain_core.tools import tool

    from purowser.langchain import PurowserMiddleware

    def name_of(t):
        return getattr(t, "name", None) or t.get("name") or t.get("function", {}).get("name")

    # What the model is given at each request, and the script that answers it: kept outside the model, which the
    # agent copies each time it binds tools.
    state = {"seen": [], "script": None}

    class Scripted(BaseChatModel):
        bound: list = []

        @property
        def _llm_type(self):
            return "scripted"

        def bind_tools(self, tools, **kwargs):
            return Scripted(bound=[name_of(t) for t in tools])

        def _generate(self, messages, stop=None, run_manager=None, **kwargs):
            seen = state["seen"]
            step = len(seen)
            system = "\n".join(str(m.content) for m in messages if m.type == "system")
            last = messages[-1]
            seen.append({"tools": set(self.bound), "system": system,
                         "last": str(last.content), "status": getattr(last, "status", None)})
            calls = state["script"](step, seen) or []
            message = AIMessage(content="" if calls else "done", tool_calls=[
                {"name": name, "args": arguments, "id": f"call{step}_{i}"}
                for i, (name, arguments) in enumerate(calls)])
            return ChatResult(generations=[ChatGeneration(message=message)])

    def run(middleware, script, *, how="sync", tools=(), system_prompt="You are careful."):
        seen = state["seen"] = []
        state["script"] = script
        agent = create_agent(Scripted(), tools=list(tools), middleware=[middleware], system_prompt=system_prompt)
        question = {"messages": [("user", "go")]}
        out = asyncio.run(agent.ainvoke(question)) if how == "async" else agent.invoke(question)
        check(out["messages"][-1].content == "done", out["messages"][-1].content)
        return seen

    def first(step, seen):
        if step == 0:
            return [("open_page", {"url": SITE + "/page?title=Shop", "then": "read"})]
        if step == 1:
            return [("more_tools", {"enable": ["research"]})]
        if step == 2:
            return [("extract", {"page": page_id(seen[1]["last"]), "kinds": ["lists"]})]
        return None

    for how in ("sync", "async"):
        with PurowserMiddleware("it-langchain", app=APP, profile=PROFILE) as browser:
            check({t.name for t in browser.tools} == CODE_TOOLS, sorted(t.name for t in browser.tools))
            seen = run(browser, first, how=how)
        check(seen[0]["tools"] == CODE_TOOLS, f"{how}: tools at the start: {sorted(seen[0]['tools'])}")
        check(seen[0]["system"].startswith("You are careful.") and OPENING in seen[0]["system"],
              f"{how}: the system prompt: {seen[0]['system'][:80]!r}")
        check(SKILL_HEADING not in seen[0]["system"], "the skill without being asked for")
        check("Shop" in seen[1]["last"], seen[1]["last"][:120])
        check({"extract", "site_files"} <= seen[2]["tools"], f"{how}: after more_tools: {sorted(seen[2]['tools'])}")
        # A tool that wasn't there when the agent was built ran.
        check("forbidden" not in seen[3]["last"] and seen[3]["status"] != "error", f"{how}: {seen[3]['last'][:160]}")

    # A held step goes with confirm: true. A refusal is the tool's answer.
    def held(step, seen):
        if step == 0:
            return [("open_page", {"url": SITE + "/sends"})]
        if step == 1:
            return [("click", {"page": page_id(seen[1]["last"]), "selector": "#w-order"})]
        if step == 2:
            return [("click", {"page": page_id(seen[1]["last"]), "selector": "#w-order", "confirm": True})]
        if step == 3:
            return [("click", {"page": "p9.9", "selector": "#nothing"})]
        return None

    with PurowserMiddleware("it-langchain", app=APP, profile=PROFILE, tools="core") as browser:
        seen = run(browser, held)
    check("not done yet" in seen[2]["last"], f"not held: {seen[2]['last'][:160]}")
    check("not done yet" not in seen[3]["last"] and seen[3]["status"] != "error",
          f"the confirmed click: {seen[3]['last'][:160]}")
    check(seen[4]["status"] == "error" and seen[4]["last"], f"a refusal: {seen[4]}")

    # A step held through one middleware can be confirmed through another: the browser holds it, not the server.
    def holds(step, seen):
        if step == 0:
            return [("open_page", {"url": SITE + "/sends"})]
        if step == 1:
            pages.append(page_id(seen[1]["last"]))
            return [("click", {"page": pages[0], "selector": "#w-pay"})]
        return None

    pages = []
    with PurowserMiddleware("it-langchain-two", app=APP, profile=PROFILE, tools="core") as browser:
        seen = run(browser, holds)
    check("not done yet" in seen[2]["last"], f"not held: {seen[2]['last'][:160]}")
    with PurowserMiddleware("it-langchain-two", app=APP, profile=PROFILE, tools="core") as browser:
        seen = run(browser, lambda step, seen: [("click", {"page": pages[0], "selector": "#w-pay", "confirm": True})]
                   if step == 0 else None)
    check("not done yet" not in seen[1]["last"] and seen[1]["status"] != "error",
          f"confirmed through another server: {seen[1]['last'][:160]}")

    # The skill follows the instructions; a prefix; a clash of names says what to do.
    with PurowserMiddleware("it-langchain", app=APP, profile=PROFILE, skill=True, tool_prefix="web") as browser:
        check({t.name for t in browser.tools} == {"web_" + n for n in CODE_TOOLS}, "prefixed names")
        seen = run(browser, lambda step, seen: [("web_list_pages", {})] if step == 0 else None, system_prompt=None)
        check(OPENING in seen[0]["system"] and SKILL_HEADING in seen[0]["system"], "instructions and skill")
        check(seen[0]["system"].index(OPENING) < seen[0]["system"].index(SKILL_HEADING), "the order")
        check(seen[1]["status"] != "error", seen[1]["last"][:120])

    @tool
    def read(page: str) -> str:
        """The agent's own tool of the same name."""
        return page

    with PurowserMiddleware("it-langchain", app=APP, profile=PROFILE) as browser:
        try:
            run(browser, lambda step, seen: None, tools=[read])
        except ValueError as e:
            check("tool_prefix" in str(e), str(e))
        else:
            raise AssertionError("two tools named read went to the model")
    check(browser._session.closed, "the server is still there after the with block")
    import langchain as module
    return module.__version__


# ── The skill's script lines ────────────────────────────────────────────────────────────────────────────────────

def skill_scripts():
    """What the skill says of scripts, done as it says: a list that grows as it is scrolled is scrolled to its end
    by the scroll's own answer, and `page.read()` in a script is the whole page."""
    from purowser import mcp_command
    from purowser._mcp_client import McpSession, text_of

    command = mcp_command("it-skill", app=APP, profile=PROFILE)
    source = """
        const page = await browser.open(args.url);
        let ends = 0, scrolls = 0;
        while (ends < 2 && scrolls < 200) {
          const said = (await page.scroll()).effects.scrolled || "";
          ends = said.includes("at the end of the page") ? ends + 1 : 0;
          scrolls += 1;
        }
        const text = await page.read();
        result({ posts: (text.match(/Post \\d+/g) || []).length, last: text.includes("Post 40"), scrolls });
    """
    with McpSession(command.command, command.args) as session:
        answer = session.call("run_script", {"source": source, "args": {"url": SITE + "/feed"}})
        said = text_of(answer)
        check(not answer.get("isError"), said[:400])
        check('"posts":40' in said.replace(" ", "") and '"last":true' in said.replace(" ", ""), said[:400])
    return "ok"


RUNS = {"skill-scripts": ("purowser", skill_scripts), "pydantic-ai": ("pydantic_ai", pydantic_ai),
        "langchain": ("langchain", langchain)}
done = {}
for name, (module, run) in RUNS.items():
    if ONLY and name not in ONLY:
        continue
    if importlib.util.find_spec(module) is None:
        done[name] = "skipped (not installed)"
        continue
    done[name] = run()
print("integrations ok: " + json.dumps(done))
if notes:
    print("measured: " + json.dumps(notes))
