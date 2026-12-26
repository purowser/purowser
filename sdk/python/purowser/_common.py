"""What the async and sync clients share: errors, elements, action results, targets, the agent's token."""

from __future__ import annotations

import base64
import json
import os
import sys
from dataclasses import dataclass, field
from typing import Iterable, List, Optional, Union

from ._protocol import PROTOCOL_VERSION as _VERSION
from ._protocol import Challenge, ScreenshotResult, TreeViewResult

PROTOCOL_VERSION = _VERSION
PATH_FILE = "control-socket"


def default_profile() -> str:
    return os.path.expanduser("~/Library/Application Support/Purowser/default")


def agent_token(name: str) -> str:
    """``name:secret`` for ``hello``. The secret lives in ``~/Library/Application Support/Purowser/agents/<name>.secret``
    (0600, created on first use, shared with ``purowser-mcp``); the browser binds the name to it on first use, so no
    other program can act as this agent."""
    directory = os.path.expanduser("~/Library/Application Support/Purowser/agents")
    os.makedirs(directory, mode=0o700, exist_ok=True)
    path = os.path.join(directory, name + ".secret")
    try:
        with open(path, encoding="utf-8") as f:
            return name + ":" + f.read().strip()
    except FileNotFoundError:
        secret = os.urandom(32).hex()
        fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
        with os.fdopen(fd, "w") as f:
            f.write(secret)
        return name + ":" + secret


class PurowserError(Exception):
    """A failed call. ``kind`` is the protocol's error kind (``forbidden``, ``ref_stale``, ``not_actionable``…)."""

    def __init__(self, kind: str, message: str, data: Optional[dict] = None):
        super().__init__(f"{kind}: {message}")
        self.kind = kind
        self.message = message
        self.data = data or {}

    @property
    def reason(self) -> Optional[str]:
        return self.data.get("reason")


def app_bundles(app: Optional[str], env_app: Optional[str], home: str, system_apps: str = "/Applications") -> list:
    """Where to look for the app: ``app`` if given, else ``PUROWSER_APP`` if set (either one alone: a wrong path is
    an error, never another copy), else ``/Applications`` and ``~/Applications``."""
    if app:
        return [os.path.abspath(os.path.expanduser(app))]
    if env_app:
        return [os.path.abspath(os.path.expanduser(env_app))]
    return [os.path.join(system_apps, "Purowser.app"), os.path.join(home, "Applications", "Purowser.app")]


def app_program(name: str, app: Optional[str] = None) -> Optional[str]:
    """A program in the app bundle (``Contents/MacOS/<name>``) that can be run, or None."""
    for bundle in app_bundles(app, os.environ.get("PUROWSER_APP"), os.path.expanduser("~")):
        path = os.path.join(bundle, "Contents", "MacOS", name)
        if os.path.isfile(path) and os.access(path, os.X_OK):
            return path
    return None


@dataclass
class McpCommand:
    """How an MCP client starts Purowser's MCP server: run ``command`` with ``args``. ``to_dict()`` is the
    ``{"command", "args"}`` entry MCP client configurations take."""

    command: str
    args: list = field(default_factory=list)

    def to_dict(self) -> dict:
        return {"command": self.command, "args": list(self.args)}


def mcp_command(agent: Optional[str] = None, *, profile: Optional[str] = None, socket: Optional[str] = None,
                session: Optional[str] = None, tools: Union[str, Iterable[str], None] = None,
                pace: Optional[str] = None, speculative_workflows: bool = False,
                app: Optional[str] = None) -> McpCommand:
    """The command that starts Purowser's MCP server on this Mac (``purowser-mcp`` in the app), with the options
    given as its arguments; the server's own defaults stand for the rest (the agent ``mcp``, the default profile).

    The app is looked for in ``app``, else ``PUROWSER_APP``, else ``/Applications`` and ``~/Applications``. Raises
    ``PurowserError`` (``unsupported``) when it isn't there, or off macOS; ``invalid_request`` for both ``profile``
    and ``socket``."""
    return _mcp_command(sys.platform, os.environ.get("PUROWSER_APP"), os.path.expanduser("~"), agent=agent,
                        profile=profile, socket=socket, session=session, tools=tools, pace=pace,
                        speculative_workflows=speculative_workflows, app=app)


def _mcp_command(platform: str, env_app: Optional[str], home: str, *, system_apps: str = "/Applications", agent=None,
                 profile=None, socket=None, session=None, tools=None, pace=None, speculative_workflows=False,
                 app=None) -> McpCommand:
    if platform != "darwin":
        raise PurowserError("unsupported", "Purowser's MCP server runs on macOS", {"capability": "mcp"})
    if profile and socket:
        raise PurowserError("invalid_request", "give a profile or a socket, not both")
    looked = []
    command = None
    for bundle in app_bundles(app, env_app, home, system_apps):
        path = os.path.join(bundle, "Contents", "MacOS", "purowser-mcp")
        looked.append(path)
        if os.path.isfile(path) and os.access(path, os.X_OK):
            command = path
            break
    if command is None:
        raise PurowserError("unsupported", "Purowser's MCP server isn't installed: no " + " or ".join(looked),
                            {"capability": "mcp", "looked_in": looked})
    args = []
    if agent:
        args += ["--agent", agent]
    if profile:
        args += ["--profile", os.path.abspath(os.path.expanduser(profile))]
    if socket:
        args += ["--socket", os.path.abspath(os.path.expanduser(socket))]
    if session:
        args += ["--session", session]
    if tools:
        args += ["--tools", tools if isinstance(tools, str) else ",".join(tools)]
    if pace:
        args += ["--pace", pace]
    if speculative_workflows:
        args.append("--speculative-workflows")
    return McpCommand(command, args)


@dataclass
class Node:
    """An interactive element from ``Page.view()``. Pass it (or its ``ref``) to actions."""

    ref: int
    role: str
    name: str
    value: Optional[str] = None
    url: Optional[str] = None
    """For links: where it goes (`#fragment` on the same page, a path on the page's own site, else the full URL)."""
    within: Optional[int] = None
    """The ref of the item (article, list item) it is in."""
    state: dict = field(default_factory=dict)
    box: list = field(default_factory=list)
    ops: list = field(default_factory=list)

    @property
    def editable(self) -> bool:
        return "fill" in self.ops

    def __str__(self) -> str:
        flags = [k for k in ("focused", "obscured") if self.state.get(k)]
        if not self.state.get("enabled", True):
            flags.append("disabled")
        if self.state.get("checked"):
            flags.append("checked")
        flags += self.state.get("aria", [])
        if not self.state.get("in_viewport", True):
            flags.append("offscreen")
        value = f" value={json.dumps(self.value)}" if self.value is not None else ""
        url = (f" → {self.url}" if self.url else "") + (f" · in [{self.within}]" if self.within else "")
        extra = f" ({', '.join(flags)})" if flags else ""
        return f"[{self.ref}] {self.role} {json.dumps(self.name, ensure_ascii=False)}{value}{url}{extra}"


class View(List[Node]):
    """What ``Page.view()`` gives: the elements, a list of ``Node``, and beside them the rest of the answer."""

    def __init__(self, tree: TreeViewResult):
        super().__init__(
            Node(ref=n["ref"], role=n["role"], name=n["name"], value=n.get("value"), url=n.get("url"),
                 within=n.get("within"), state=n["state"], box=n["box"], ops=n["ops"]) for n in tree["nodes"])
        self.answer: TreeViewResult = tree
        """The whole answer as the protocol gives it (headings, gaps, forms further down, notes)."""
        self.state: str = tree["state"]
        """The page's state: a new one once something on it that can be acted on has changed."""
        self.viewport: List[float] = tree.get("viewport") or []
        """``[width, height, scroll_x, scroll_y]`` in CSS pixels. The elements' boxes are in it."""
        self.truncated: bool = bool(tree.get("truncated"))
        """There are more elements than these (the byte budget left some out)."""
        self.outline: List[str] = tree.get("outline") or []
        """When ``truncated``: the headings those left out stand under."""
        self.still_changing: bool = bool(tree.get("still_changing"))
        """The page had just loaded and was still filling itself in when the look's wait ended."""
        self.still_loading: Optional[str] = tree.get("still_loading")
        """What the page's next document, not there yet, waits for."""
        self.challenge: Optional[Challenge] = tree.get("challenge")
        """A security check the browser found on the page."""


class Picture(bytes):
    """What ``Page.screenshot()`` gives: the image's bytes, and beside them what it is a picture of."""

    media_type: str
    width: int
    height: int
    state: Optional[str]
    """The page's state in the picture. Equal to a ``View``'s, with the same ``viewport``: nothing that can be acted on
    changed between the two. ``None`` when the page changed or scrolled while the picture was taken."""
    viewport: Optional[List[float]]
    """``[width, height, scroll_x, scroll_y]`` in CSS pixels."""
    cut: Optional[str]
    """Why a picture of the whole page (``full``) isn't all of it: ``long`` (the page goes on below) or ``inside`` (a part
    of the page scrolls, not the page). ``None`` when it is."""

    @classmethod
    def of(cls, shot: ScreenshotResult) -> "Picture":
        self = cls(base64.b64decode(shot["data"]))
        self.media_type, self.width, self.height = shot["media_type"], shot["width"], shot["height"]
        self.state, self.viewport = shot.get("state"), shot.get("viewport")
        self.cut = shot.get("cut")
        return self


@dataclass
class Action:
    """What an action did: the node it hit, whether input was trusted, and its effects (navigation, new pages,
    dialogs)."""

    action: str
    state: str
    trusted: bool
    settled_ms: int
    resolved: Optional[int]
    effects: dict
    # The page was as asked already (the option a list shows, picked again): nothing was sent to it.
    already: bool = False

    @property
    def navigated_to(self) -> Optional[str]:
        return self.effects.get("nav")

    @property
    def dialogs(self) -> list:
        return self.effects.get("dialogs", [])


Target = Union[Node, int, str, tuple]


def _target(t: Target) -> dict:
    """Node / ref → ``{"ref": n}``; ``str`` → CSS selector; ``(x, y)`` → viewport point."""
    if isinstance(t, Node):
        return {"ref": t.ref}
    if isinstance(t, bool):
        raise TypeError("target must be a Node, ref, selector or (x, y)")
    if isinstance(t, int):
        return {"ref": t}
    if isinstance(t, str):
        return {"selector": t}
    if isinstance(t, tuple) and len(t) == 2:
        return {"point": [float(t[0]), float(t[1])]}
    raise TypeError("target must be a Node, ref, selector or (x, y)")


def _action(result: dict) -> Action:
    return Action(
        action=result["action"],
        state=result["state"],
        trusted=result["trusted"],
        settled_ms=result["settled_ms"],
        resolved=result.get("resolved"),
        effects=result.get("effects", {}),
        already=result.get("already", False),
    )
