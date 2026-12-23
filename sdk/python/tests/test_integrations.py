"""The framework integrations against a stand-in MCP server (an app bundle made for the test, whose ``purowser-mcp``
is the stand-in): what reaches the model, a call, a list that changes, a refusal, a picture. Each is skipped where
its framework isn't installed; with the real browser they are run by ``integrations_live.py``."""

import asyncio
import importlib.util
import os
import stat
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".."))
os.environ.setdefault("PYDANTIC_AI_NO_BANNER", "1")

HAS = {name: importlib.util.find_spec(name) is not None for name in ("pydantic_ai", "fastmcp", "langchain")}
MAC = sys.platform == "darwin"


def stand_in_app(folder):
    """An app bundle whose MCP server is the stand-in."""
    programs = os.path.join(folder, "Purowser.app", "Contents", "MacOS")
    os.makedirs(programs)
    path = os.path.join(programs, "purowser-mcp")
    with open(path, "w", encoding="utf-8") as f:
        f.write(f'#!/bin/sh\nexec "{sys.executable}" -I "{os.path.join(HERE, "fake_mcp.py")}"\n')
    os.chmod(path, os.stat(path).st_mode | stat.S_IXUSR)
    return os.path.join(folder, "Purowser.app")


class Base(unittest.TestCase):
    def setUp(self):
        self._folder = tempfile.TemporaryDirectory()
        self.app = stand_in_app(self._folder.name)

    def tearDown(self):
        self._folder.cleanup()


@unittest.skipUnless(MAC and HAS["pydantic_ai"] and HAS["fastmcp"], "needs macOS and pydantic-ai with MCP")
class PydanticAiTests(Base):
    def run_agent(self, capability, script):
        from pydantic_ai import Agent
        from pydantic_ai.messages import ModelResponse, TextPart, ToolCallPart
        from pydantic_ai.models.function import FunctionModel
        seen = []

        def model(messages, info):
            text = [getattr(info, "instructions", None) or ""]
            for message in messages:
                text += [str(getattr(p, "content", "")) for p in getattr(message, "parts", [])]
            seen.append({"tools": [t.name for t in info.function_tools], "text": "\n".join(text)})
            calls = script(len(seen) - 1)
            return ModelResponse(parts=[ToolCallPart(n, a) for n, a in calls] if calls else [TextPart("done")])

        self.assertEqual(asyncio.run(Agent(FunctionModel(model), capabilities=[capability]).run("go")).output, "done")
        return seen

    def test_tools_instructions_and_a_list_that_changes(self):
        from purowser.pydantic_ai import PurowserCapability
        capability = PurowserCapability("unit", app=self.app, profile="/tmp/p", tools="core")
        self.assertEqual(capability.command.args, ["--agent", "unit", "--profile", "/tmp/p", "--tools", "core"])
        seen = self.run_agent(capability, lambda step: {0: [("echo", {"text": "hello"})], 1: [("more_tools", {})],
                                                        2: [("extra", {})]}.get(step))
        self.assertEqual(seen[0]["tools"], ["echo", "fail", "picture", "more_tools"])
        self.assertIn("Fake instructions.", seen[0]["text"])
        self.assertIn("hello", seen[1]["text"])
        self.assertIn("extra", seen[2]["tools"])
        self.assertIn("extra ran", seen[3]["text"])

    def test_nothing_is_put_off_unless_asked_for(self):
        from purowser.pydantic_ai import PurowserCapability
        # By default: the tools and the instructions in the first request, nothing to load later.
        seen = self.run_agent(PurowserCapability(app=self.app), lambda step: None)
        self.assertEqual(seen[0]["tools"], ["echo", "fail", "picture", "more_tools"])
        self.assertIn("Fake instructions.", seen[0]["text"])
        self.assertNotIn("# Working in Purowser", seen[0]["text"])
        # The skill asked for: its text is there from the first request too.
        seen = self.run_agent(PurowserCapability(app=self.app, skill=True, instructions=False), lambda step: None)
        self.assertIn("# Working in Purowser", seen[0]["text"])
        self.assertNotIn("Fake instructions.", seen[0]["text"])
        self.assertNotIn("load_capability", seen[0]["tools"])
        # On demand, by name: listed by its description, loaded by the model.
        seen = self.run_agent(PurowserCapability(app=self.app, skill="on_demand"),
                              lambda step: [("load_capability", {"id": "purowser-skill"})] if step == 0 else None)
        self.assertIn("load_capability", seen[0]["tools"])
        self.assertIn("purowser-skill", seen[0]["text"])
        self.assertNotIn("# Working in Purowser", seen[0]["text"])
        self.assertIn("# Working in Purowser", seen[1]["text"])

    def test_no_app_is_said_at_once(self):
        from purowser import PurowserError
        from purowser.pydantic_ai import PurowserCapability
        with self.assertRaises(PurowserError) as missing:
            PurowserCapability(app=os.path.join(self._folder.name, "Nothing.app"))
        self.assertEqual(missing.exception.kind, "unsupported")


@unittest.skipUnless(MAC and HAS["langchain"], "needs macOS and langchain")
class LangChainTests(Base):
    def run_agent(self, middleware, script, how="sync", tools=(), system_prompt="Be careful."):
        from langchain.agents import create_agent
        from langchain_core.language_models.chat_models import BaseChatModel
        from langchain_core.messages import AIMessage
        from langchain_core.outputs import ChatGeneration, ChatResult
        seen = []

        class Scripted(BaseChatModel):
            bound: list = []

            @property
            def _llm_type(self):
                return "scripted"

            def bind_tools(self, tools, **kwargs):
                return Scripted(bound=[getattr(t, "name", None) or t.get("name") or t["function"]["name"]
                                       for t in tools])

            def _generate(self, messages, stop=None, run_manager=None, **kwargs):
                last = messages[-1]
                seen.append({"tools": list(self.bound), "last": last.content, "status": getattr(last, "status", None),
                             "system": "\n".join(str(m.content) for m in messages if m.type == "system")})
                calls = script(len(seen) - 1) or []
                return ChatResult(generations=[ChatGeneration(message=AIMessage(
                    content="" if calls else "done",
                    tool_calls=[{"name": n, "args": a, "id": f"c{len(seen)}{i}"} for i, (n, a) in enumerate(calls)]))])

        agent = create_agent(Scripted(), tools=list(tools), middleware=[middleware], system_prompt=system_prompt)
        question = {"messages": [("user", "go")]}
        out = asyncio.run(agent.ainvoke(question)) if how == "async" else agent.invoke(question)
        self.assertEqual(out["messages"][-1].content, "done")
        return seen

    def test_tools_instructions_and_a_list_that_changes(self):
        from purowser.langchain import PurowserMiddleware
        script = lambda step: {0: [("echo", {"text": "hello"})], 1: [("more_tools", {})], 2: [("extra", {})],
                               3: [("fail", {})], 4: [("picture", {})]}.get(step)
        for how in ("sync", "async"):
            with self.subTest(how), PurowserMiddleware("unit", app=self.app, tools="core") as browser:
                self.assertEqual(browser.command.args, ["--agent", "unit", "--tools", "core"])
                self.assertEqual([t.name for t in browser.tools], ["echo", "fail", "picture", "more_tools"])
                seen = self.run_agent(browser, script, how)
                self.assertEqual(seen[0]["system"], "Be careful.\n\nFake instructions.")
                self.assertEqual(seen[1]["last"], "hello")
                self.assertEqual(seen[2]["tools"], ["echo", "fail", "picture", "extra", "more_tools"])
                self.assertEqual((seen[3]["last"], seen[3]["status"]), ("extra ran", "success"))
                self.assertEqual((seen[4]["last"], seen[4]["status"]), ("refused: do the other thing", "error"))
                self.assertEqual([b["type"] for b in seen[5]["last"]], ["text", "image"])
            self.assertTrue(browser._session.closed)

    def test_the_skill_a_prefix_and_a_clash(self):
        from langchain_core.tools import tool
        from purowser.langchain import PurowserMiddleware
        with PurowserMiddleware(app=self.app, skill=True, tool_prefix="web") as browser:
            self.assertEqual(browser.tools[0].name, "web_echo")
            seen = self.run_agent(browser, lambda step: [("web_echo", {"text": "hi"})] if step == 0 else None,
                                  system_prompt=None)
            self.assertTrue(seen[0]["system"].startswith("Fake instructions.\n\n# Working in Purowser"))
            self.assertEqual(seen[1]["last"], "hi")
        with PurowserMiddleware(app=self.app, instructions=False) as browser:
            self.assertEqual(browser.instructions, "")
            self.assertEqual(self.run_agent(browser, lambda step: None)[0]["system"], "Be careful.")

            @tool
            def echo(text: str) -> str:
                """The agent's own tool of the same name."""
                return text

            with self.assertRaises(ValueError) as clash:
                self.run_agent(browser, lambda step: None, tools=[echo])
            self.assertIn("tool_prefix", str(clash.exception))


if __name__ == "__main__":
    unittest.main()
