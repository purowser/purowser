"""Purowser for Pydantic AI: a capability that gives an agent the browser.

    from pydantic_ai import Agent
    from purowser.pydantic_ai import Purowser

    agent = Agent("your-provider:your-model", capabilities=[Purowser(agent="research")])
    result = await agent.run("What does example.com say?")

The capability registers Purowser's MCP server (``purowser-mcp`` in the app, started over stdio) through Pydantic AI's
own MCP support, so its tools, and the instructions the server gives every client, reach the model as with any MCP
server; tools the server turns on later (``more_tools``) follow. With ``skill=True`` Purowser's skill is offered too,
the way Pydantic AI offers skills: its description is listed, and the model loads its text when a task needs it.

Needs Pydantic AI with MCP: ``pip install "purowser[pydantic-ai]"``. This module is never imported by ``purowser``
itself."""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any, Iterable, Literal, Optional, Union

from fastmcp.client.transports import StdioTransport
from pydantic_ai.capabilities import MCP, Capability, CombinedCapability
from pydantic_ai.mcp import MCPToolset
from pydantic_ai.tools import AgentDepsT

from ._common import McpCommand, mcp_command
from ._skill import skill as _read_skill

__all__ = ["Purowser"]


@dataclass(init=False)
class Purowser(CombinedCapability[AgentDepsT]):
    """The Purowser browser, for a Pydantic AI agent.

    ``agent``, ``profile``, ``socket``, ``session``, ``tools``, ``pace``, ``speculative_workflows`` and ``app`` are
    ``purowser.mcp_command``'s: which agent the tabs belong to, which browser, which tool groups are listed from the
    start. Raises ``PurowserError`` (``unsupported``) when Purowser isn't installed.

    ``instructions``: the server's own instructions go into the agent's (on by default; they come from the server
    each time it starts, so they are the installed browser's).

    ``skill``: ``True`` offers Purowser's skill as a capability the model loads on demand (``load_capability``);
    ``"always"`` puts its text into the instructions from the start; ``False`` (the default) leaves it out.

    The server is Pydantic AI's to start and stop, as with any MCP toolset (with 2.83 it is started at the first
    run and kept for the runs that follow). ``command`` is the command it is started with."""

    def __init__(self, agent: Optional[str] = None, *, profile: Optional[str] = None, socket: Optional[str] = None,
                 session: Optional[str] = None, tools: Union[str, Iterable[str], None] = None,
                 pace: Optional[str] = None, speculative_workflows: bool = False, app: Optional[str] = None,
                 instructions: bool = True, skill: Union[bool, Literal["always"]] = False,
                 id: str = "purowser") -> None:
        command = mcp_command(agent, profile=profile, socket=socket, session=session, tools=tools, pace=pace,
                              speculative_workflows=speculative_workflows, app=app)
        toolset: MCPToolset[Any] = MCPToolset(StdioTransport(command.command, list(command.args)), id=id,
                                              include_instructions=instructions)
        parts: list = [MCP(local=toolset, id=id)]
        if skill:
            read = _read_skill()
            parts.append(Capability(id=f"{id}-skill", description=read.description, instructions=read.text,
                                    defer_loading=skill != "always"))
        CombinedCapability.__init__(self, capabilities=parts)
        self.command: McpCommand = command

    @classmethod
    def get_serialization_name(cls) -> Optional[str]:
        # Built in code: it finds the app on this Mac.
        return None
