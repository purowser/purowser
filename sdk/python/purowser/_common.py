"""What the async and sync clients share: errors, elements, action results, targets, the agent's token."""

from __future__ import annotations

import json
import os
from dataclasses import dataclass, field
from typing import Optional, Union

from ._protocol import PROTOCOL_VERSION as _VERSION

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
        if not self.state.get("in_viewport", True):
            flags.append("offscreen")
        value = f" value={json.dumps(self.value)}" if self.value is not None else ""
        url = (f" → {self.url}" if self.url else "") + (f" · in [{self.within}]" if self.within else "")
        extra = f" ({', '.join(flags)})" if flags else ""
        return f"[{self.ref}] {self.role} {json.dumps(self.name, ensure_ascii=False)}{value}{url}{extra}"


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
