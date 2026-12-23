"""Purowser client: drive the Purowser browser from Python.

Pure standard library. Start the browser with ``--control``; agents only see and act on the tabs they open, which run
in the background while the user keeps browsing.

``AsyncBrowser`` and ``AsyncPage`` are the client for ``asyncio``; ``Browser`` and ``Page`` are the same methods,
synchronous (generated from the async code). Either way, calls share one connection and overlap: each waits only for
its own answer (from several tasks, or several threads).
The protocol's types are in ``purowser.protocol`` (generated from its schema).

    from purowser import Browser

    with Browser(agent="my-bot") as browser:
        page = browser.open("https://duckduckgo.com")
        search = page.find("combobox")
        page.type(search, "rust webkit", submit=True)
        print(page.read()[:500])
        page.close()

    # The same with asyncio: the class is the context manager, entering it connects.
    async with AsyncBrowser(agent="my-bot") as browser:
        page = await browser.open("https://duckduckgo.com")

For an MCP client instead: ``mcp_command()`` is the command that starts Purowser's MCP server on this Mac, as
``command`` and ``args``.

For an agent framework: ``purowser.pydantic_ai.PurowserCapability`` (a Pydantic AI capability) and
``purowser.langchain.PurowserMiddleware`` (a LangChain middleware) give an agent the browser through that server;
each needs its framework (``pip install "purowser[pydantic-ai]"``, ``"purowser[langchain]"``) and is imported only
when asked for. ``skill()`` is Purowser's skill (how to do web tasks with its tools), for a host that takes skills.

Protocol reference: ``docs/design/protocol-v0.md`` and ``schema/protocol.json`` in the Purowser repository.
"""

from __future__ import annotations

from typing import Optional

from . import _protocol as protocol
from ._async_api import AsyncBrowser, AsyncPage
from ._common import (PATH_FILE, PROTOCOL_VERSION, Action, McpCommand, Node, Picture, PurowserError, Target, View,
                      agent_token, default_profile, mcp_command)
from ._skill import Skill, skill, skills_path
from ._sync_api import Browser as _Browser
from ._sync_api import Page

__all__ = ["Browser", "Page", "AsyncBrowser", "AsyncPage", "Node", "View", "Picture", "Action", "PurowserError",
           "PROTOCOL_VERSION",
           "protocol", "Target", "agent_token", "default_profile", "PATH_FILE", "mcp_command", "McpCommand", "Skill", "skill",
           "skills_path"]


class Browser(_Browser):
    """A connection to a running Purowser. ``agent`` names this agent's identity: tabs it opens belong to it and
    survive reconnects. ``Browser(...)`` connects at once (so does ``Browser.connect(...)``); ``with Browser(...) as
    browser`` also closes it on leaving."""

    def __init__(self, agent: str = "python", profile: Optional[str] = None, socket_path: Optional[str] = None,
                 timeout: float = 150.0, secret: bool = True, session: Optional[str] = None,
                 pace: Optional[str] = None):
        """Connects to the user's browser (agent tabs next to theirs), or with ``session`` to a headless session of
        the daemon ``purowserd`` (``socket_path`` then names the daemon's socket). ``pace`` is how long this agent's
        input takes: ``"quick"`` (a practised hand; the browser's default), ``"person"``, or ``"instant"`` (nothing
        waits: for sites of your own and for measuring)."""
        super().__init__(agent, profile, socket_path, timeout, secret, session, pace)
        self._connect(*self._options)

    @classmethod
    def connect(cls, agent: str = "python", profile: Optional[str] = None, socket_path: Optional[str] = None,
                timeout: float = 150.0, secret: bool = True, session: Optional[str] = None,
                pace: Optional[str] = None) -> "Browser":
        """The same as ``Browser(...)``."""
        return cls(agent, profile, socket_path, timeout, secret, session, pace)
