"""Purowser for LangChain: a middleware that gives an agent the browser.

    from langchain.agents import create_agent
    from purowser.langchain import PurowserMiddleware

    with PurowserMiddleware(agent="research") as browser:
        agent = create_agent("your-provider:your-model", middleware=[browser])
        agent.invoke({"messages": [("user", "What does example.com say?")]})

The middleware registers Purowser's MCP server (``purowser-mcp`` in the app): it starts it once, over stdio, and keeps
it for its own life; the server's tools are the agent's tools, the instructions the server gives every client are added
to the system prompt of every model call, and tools the server turns on later (``more_tools``, a group a page brings)
reach the next model call. One server for the middleware's life matters: which tool groups are on, and what the
server knows of a page between two calls, live in the server; one started for each call would forget both.

Works with ``invoke`` and ``ainvoke``. Needs LangChain 1.0 or later: ``pip install "purowser[langchain]"``. This
module is never imported by ``purowser`` itself."""

from __future__ import annotations

import asyncio
import threading
from typing import Any, Iterable, Optional, Union

from langchain.agents.middleware import AgentMiddleware
from langchain_core.messages import SystemMessage
from langchain_core.tools import BaseTool, StructuredTool, ToolException

from ._common import McpCommand, mcp_command
from ._mcp_client import McpSession, text_of
from ._skill import skill as _read_skill

__all__ = ["PurowserMiddleware"]


class PurowserMiddleware(AgentMiddleware):
    """The Purowser browser, for a LangChain agent (``create_agent(..., middleware=[PurowserMiddleware()])``).

    ``agent``, ``profile``, ``socket``, ``session``, ``tools``, ``pace``, ``speculative_workflows`` and ``app`` are
    ``purowser.mcp_command``'s: which agent the tabs belong to, which browser, which tool groups are listed from the
    start. Raises ``PurowserError`` (``unsupported``) when Purowser isn't installed.

    ``instructions``: the server's own instructions follow the agent's system prompt (on by default).
    ``skill``: Purowser's skill follows them too (off by default; LangChain has no skills of its own, so its text is
    there from the start).
    ``tool_prefix``: the tools are named ``<prefix>_<tool>``, for an agent that has a tool of the same name.

    The server is started here and lives until ``close()`` (or the end of a ``with`` block, or of the program)."""

    def __init__(self, agent: Optional[str] = None, *, profile: Optional[str] = None, socket: Optional[str] = None,
                 session: Optional[str] = None, tools: Union[str, Iterable[str], None] = None,
                 pace: Optional[str] = None, speculative_workflows: bool = False, app: Optional[str] = None,
                 instructions: bool = True, skill: bool = False, tool_prefix: Optional[str] = None) -> None:
        super().__init__()
        self.command: McpCommand = mcp_command(agent, profile=profile, socket=socket, session=session, tools=tools,
                                               pace=pace, speculative_workflows=speculative_workflows, app=app)
        self._prefix = f"{tool_prefix}_" if tool_prefix else ""
        self._session = McpSession(self.command.command, list(self.command.args), client="purowser-langchain")
        guidance = []
        if instructions and self._session.instructions:
            guidance.append(self._session.instructions.strip())
        if skill:
            guidance.append(_read_skill().text.strip())
        self._guidance = "\n\n".join(guidance)
        self._lock = threading.Lock()
        # Every tool the server has listed so far, by the name the model calls it; and those listed now, in order.
        self._known: dict = {}
        self._listed: list = []
        self.tools = self._sync()

    # ── tools ───────────────────────────────────────────────────────────────────────────────────────────────────

    def _tool(self, definition: dict) -> BaseTool:
        server_name = definition["name"]
        session = self._session

        def answer(result: dict) -> Any:
            text = text_of(result)
            if result.get("isError"):
                # The server's words say what to do next: the model reads them as the tool's answer.
                raise ToolException(text or "the tool failed")
            images = [part for part in result.get("content") or [] if part.get("type") == "image"]
            if not images:
                return text
            blocks: list = [{"type": "text", "text": text}] if text else []
            blocks += [{"type": "image", "base64": part.get("data", ""), "mime_type": part.get("mimeType", "image/png")}
                       for part in images]
            return blocks

        def run(**arguments: Any) -> Any:
            return answer(session.call(server_name, arguments))

        async def arun(**arguments: Any) -> Any:
            return answer(await asyncio.to_thread(session.call, server_name, arguments))

        return StructuredTool.from_function(func=run, coroutine=arun, name=self._prefix + server_name,
                                            description=definition.get("description") or server_name,
                                            args_schema=definition.get("inputSchema") or {"type": "object"},
                                            handle_tool_error=True)

    def _sync(self) -> list:
        """The server's tools as they are now; a tool seen before keeps its object."""
        with self._lock:
            listed = self._session.tools()
            for definition in listed:
                name = self._prefix + definition["name"]
                if name not in self._known:
                    self._known[name] = self._tool(definition)
            self._listed = [self._prefix + definition["name"] for definition in listed]
            return [self._known[name] for name in self._listed]

    def _current(self) -> list:
        if self._session.tools_changed:
            return self._sync()
        with self._lock:
            return [self._known[name] for name in self._listed]

    # ── the model's request ─────────────────────────────────────────────────────────────────────────────────────

    def _request(self, request: Any) -> Any:
        ours = self._current()
        mine = {id(tool) for tool in self._known.values()}
        others = [tool for tool in request.tools if id(tool) not in mine]
        taken = {getattr(tool, "name", None) for tool in others}
        clash = sorted(tool.name for tool in ours if tool.name in taken)
        if clash:
            raise ValueError(f"the agent already has a tool named {', '.join(clash)}: give PurowserMiddleware a "
                             "tool_prefix")
        changes: dict = {"tools": others + ours}
        if self._guidance:
            system = request.system_message
            if system is None:
                changes["system_message"] = SystemMessage(content=self._guidance)
            elif isinstance(system.content, str):
                changes["system_message"] = SystemMessage(content=f"{system.content}\n\n{self._guidance}")
            else:
                changes["system_message"] = SystemMessage(
                    content=[*system.content, {"type": "text", "text": self._guidance}])
        return request.override(**changes)

    def wrap_model_call(self, request: Any, handler: Any) -> Any:
        return handler(self._request(request))

    async def awrap_model_call(self, request: Any, handler: Any) -> Any:
        return await handler(self._request(request))

    # A tool that came on after the agent was built isn't among the tools it runs by itself: it is handed over here.
    def _with_tool(self, request: Any) -> Any:
        if request.tool is None:
            with self._lock:
                tool = self._known.get(request.tool_call["name"])
            if tool is not None:
                return request.override(tool=tool)
        return request

    def wrap_tool_call(self, request: Any, handler: Any) -> Any:
        return handler(self._with_tool(request))

    async def awrap_tool_call(self, request: Any, handler: Any) -> Any:
        return await handler(self._with_tool(request))

    # ── the end ─────────────────────────────────────────────────────────────────────────────────────────────────

    @property
    def instructions(self) -> str:
        """What is added to the system prompt (the server's instructions, and the skill when asked for)."""
        return self._guidance

    def close(self) -> None:
        """Ends the MCP server. The agent's tabs stay the agent's: another middleware with the same ``agent`` name
        finds them."""
        self._session.close()

    def __enter__(self) -> "PurowserMiddleware":
        return self

    def __exit__(self, *exc: Any) -> None:
        self.close()

    def __del__(self) -> None:
        session = getattr(self, "_session", None)
        if session is not None and not session.closed:
            try:
                session.close()
            except Exception:
                pass
