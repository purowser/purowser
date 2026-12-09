"""Purowser client: drive the Purowser browser from Python.

Pure standard library, synchronous. Start the browser with ``--control``; agents only see and act on the tabs they
open, which run in the background while the user keeps browsing.

    from purowser import Browser

    with Browser(agent="my-bot") as browser:
        page = browser.open("https://duckduckgo.com")
        search = page.find("combobox")
        page.type(search, "rust webkit", submit=True)
        print(page.read()[:500])
        page.close()

Protocol reference: ``docs/design/protocol-v0.md`` and ``schema/protocol.json`` in the Purowser repository.
"""

from __future__ import annotations

import base64
import collections
import itertools
import json
import os
import socket
import tempfile
from dataclasses import dataclass, field
from typing import Any, Iterator, Optional, Union

__all__ = ["Browser", "Page", "Node", "Action", "PurowserError", "PROTOCOL_VERSION"]

PROTOCOL_VERSION = "0.1"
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


class Browser:
    """A connection to a running Purowser. ``agent`` names this agent's identity: tabs it opens belong to it and
    survive reconnects."""

    def __init__(self, agent: str = "python", profile: Optional[str] = None, socket_path: Optional[str] = None,
                 timeout: float = 150.0, secret: bool = True, session: Optional[str] = None,
                 pace: Optional[str] = None):
        """Connects to the user's browser (agent tabs next to theirs), or with ``session`` to a headless session of
        the daemon ``purowserd`` (``socket_path`` then names the daemon's socket). ``pace`` is how long this agent's
        input takes: ``"quick"`` (a practised hand; the browser's default), ``"person"``, or ``"instant"`` (nothing
        waits: for sites of your own and for measuring)."""
        if session is not None and socket_path is None:
            socket_path = os.path.join(tempfile.gettempdir(), "pw", "daemon.sock")
        if socket_path is None:
            path_file = os.path.join(profile or default_profile(), PATH_FILE)
            try:
                with open(path_file, encoding="utf-8") as f:
                    socket_path = f.read().strip()
            except FileNotFoundError:
                raise PurowserError("engine_crashed", "browser not found; turn on Purowser → Allow Agent Control") from None
        self._sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self._sock.settimeout(timeout)
        try:
            self._sock.connect(socket_path)
        except OSError as e:
            raise PurowserError("engine_crashed", f"browser not reachable ({e}); turn on Purowser → Allow Agent Control")
        self._file = self._sock.makefile("rwb")
        self._ids = itertools.count(1)
        self._timeout = timeout
        # Notifications of `subscribe` that arrived while waiting for a response.
        self._pushed: collections.deque = collections.deque()
        if session is not None:
            self.session = self.call("session.attach", {"session": session})
        token = agent_token(agent) if secret else agent
        hello = self.call("hello", {"protocol": PROTOCOL_VERSION, "token": token,
                                    "client": {"name": "purowser-python", "version": PROTOCOL_VERSION},
                                    **({"pace": pace} if pace else {})})
        self.agent: str = hello["agent"]["id"]
        self.capabilities: dict = hello["capabilities"]
        # One cursor per filter: a page-filtered poll must not skip other pages' events.
        self._cursors: dict = {}

    # ── plumbing ─────────────────────────────────────────────────────────────────────────────────────────────

    def call(self, method: str, params: Optional[dict] = None) -> Any:
        """Raw protocol call; returns ``result`` or raises ``PurowserError``."""
        request_id = next(self._ids)
        message = {"jsonrpc": "2.0", "id": request_id, "method": method, "params": params or {}}
        self._file.write(json.dumps(message).encode() + b"\n")
        self._file.flush()
        while True:
            line = self._file.readline()
            if not line:
                raise PurowserError("engine_crashed", "the browser closed the connection")
            reply = json.loads(line)
            if "id" in reply or "method" not in reply:
                break
            self._pushed.append(reply)
        if "error" in reply:
            err = reply["error"]
            data = dict(err.get("data") or {})
            raise PurowserError(data.pop("kind", "invalid_request"), err.get("message", ""), data)
        return reply["result"]

    def close(self) -> None:
        try:
            self._file.close()
        finally:
            self._sock.close()

    def __enter__(self) -> "Browser":
        return self

    def __exit__(self, *exc) -> None:
        self.close()

    # ── pages ────────────────────────────────────────────────────────────────────────────────────────────────

    def open(self, url: Optional[str] = None, sleep_after: Optional[int] = None) -> "Page":
        """Opens a background tab (URL or search text) and waits until it loaded. The tab sleeps after
        ``sleep_after`` seconds without a call on it (default 600; see :meth:`Page.sleep_after`)."""
        params: dict = {"url": url} if url else {}
        if sleep_after is not None:
            params["sleep_after"] = sleep_after
        info = self.call("page.open", params)
        return Page(self, info["page"])

    def request_copy(self, timeout: float = 120) -> "Page":
        """Asks the user for a copy of the tab they are looking at (with its sign-ins). Raises ``PurowserError``
        with kind ``forbidden`` if they decline, ``timeout`` if they don't answer."""
        info = self.call("page.fork_request", {"timeout_ms": int(timeout * 1000)})
        return Page(self, info["page"])

    def request_access(self, minutes: int = 10, timeout: float = 120) -> "Page":
        """Asks the user to let this agent work in the tab they are looking at for ``minutes``. Usable only while
        they look elsewhere; can't be closed by the agent. Raises ``forbidden`` / ``timeout``."""
        info = self.call("page.access_request", {"minutes": minutes, "timeout_ms": int(timeout * 1000)})
        return Page(self, info["page"])

    def pages(self) -> list["Page"]:
        return [Page(self, p["page"]) for p in self.call("page.list")["pages"]]

    def events(self, since: Optional[int] = None, timeout: float = 0, page: Optional["Page"] = None) -> list[dict]:
        """Events from this agent's pages after ``since`` (default: where the last call stopped). With
        ``timeout`` > 0, waits that many seconds for the first one."""
        key = page.id if page is not None else None
        params: dict = {"since": self._cursors.get(key, 0) if since is None else since,
                        "timeout_ms": int(timeout * 1000)}
        if page is not None:
            params["page"] = page.id
        got = self.call("events.poll", params)
        self._cursors[key] = got["next"]
        return got["events"]

    # ── notes (private to this agent; structured fields only) ──────────────────────────────────────────────

    def notes(self, page: Optional["Page"] = None) -> list[dict]:
        """This agent's notes, or only those matching ``page``."""
        return self.call("notes.list", {"page": page.id} if page else {})["notes"]

    def add_note(self, scope: dict, kind: str, reason: str, target: Optional[dict] = None,
                 action: Optional[str] = None, rule: Optional[dict] = None) -> dict:
        """E.g. ``add_note({"origin": "example.com"}, "pacing", "rate_limited", rule={"min_interval_ms": 2000})``."""
        note = {"scope": scope, "kind": kind, "reason": reason}
        if target:
            note["target"] = target
        if action:
            note["action"] = action
        if rule:
            note["rule"] = rule
        return self.call("notes.add", {"note": note})

    def delete_note(self, note_id: str) -> None:
        self.call("notes.delete", {"id": note_id})

    def journal(self, since: int = 0, page: Optional["Page"] = None, kind: Optional[str] = None,
                limit: int = 200, since_ts: Optional[int] = None) -> dict:
        """This agent's durable history: events and every action taken (typed text redacted). ``kind`` is exact
        (``action.done``) or a family prefix (``page.``). Returns ``{"entries", "next", "complete"}``."""
        params: dict = {"since": since, "limit": limit}
        if page is not None:
            params["page"] = page.id
        if kind:
            params["kind"] = kind
        if since_ts is not None:
            params["since_ts"] = since_ts
        return self.call("journal.query", params)

    def note(self, label: str, text: str) -> None:
        """Adds this agent's own note to its journal (kind ``agent.note``): what it was asked, what it answered."""
        self.call("journal.note", {"label": label, "text": text})

    # ── Scripts ──────────────────────────────────────────────────────────────────────────────────────────────

    def run_script(self, source: str, args: Any = None, timeout: float = 60, max_actions: Optional[int] = None,
                   max_navigations: Optional[int] = None, memory_mb: Optional[int] = None) -> dict:
        """Runs a JavaScript program in the browser's sandboxed script worker, as this agent; returns
        ``{"script", "result", "logs", "actions", "navigations", "duration_ms"}``. An uncaught error raises
        ``PurowserError`` with kind ``script_failed`` (``data`` has ``line``, ``logs`` and the page's ``tree``)."""
        params: dict = {"source": source, "timeout_ms": int(timeout * 1000)}
        if args is not None:
            params["args"] = args
        for k, v in (("max_actions", max_actions), ("max_navigations", max_navigations), ("memory_mb", memory_mb)):
            if v is not None:
                params[k] = v
        return self.call("script.run", params)

    def cancel_script(self, script: str) -> None:
        self.call("script.cancel", {"script": script})

    # ── Network (capture and interception) ────────────────────────────────────────────────────────────────

    def requests(self, page: Optional["Page"] = None, url: Optional[str] = None, state: Optional[str] = None,
                 since: int = 0, limit: int = 200) -> dict:
        """Requests the session's proxy saw (of this agent's pages), oldest first: ``{"exchanges", "next"}``.
        ``state``: ``pending`` / ``held`` / ``done`` / ``failed``; ``url``: substring."""
        params: dict = {"since": since, "limit": limit}
        if page is not None:
            params["page"] = page.id
        if url:
            params["url"] = url
        if state:
            params["state"] = state
        return self.call("net.list", params)

    def request(self, exchange_id: int, bodies: bool = True) -> dict:
        """One request in full: headers, bodies, timing, WebSocket counts. Cookies, tokens and other credentials
        show as placeholders (``⟦pw:cookie:example.com:sid⟧``); put one in the same header, cookie or query
        parameter of a :meth:`replay` to the same site and the browser sends the value."""
        return self.call("net.get", {"id": exchange_id, "bodies": bodies})

    def network_settings(self, decrypt: Optional[bool] = None, bodies: Optional[bool] = None,
                         contents: Optional[bool] = None, timeout: float = 120) -> dict:
        """Reads or changes what is recorded. ``contents=True`` reads your tabs' HTTPS contents from the engine;
        ``decrypt=True`` (only to hold or change HTTPS requests) makes some sites refuse the browser. Both ask the
        user first in their browser."""
        params: dict = {"timeout_ms": int(timeout * 1000)}
        if decrypt is not None:
            params["decrypt"] = decrypt
        if contents is not None:
            params["contents"] = contents
        if bodies is not None:
            params["bodies"] = bodies
        return self.call("net.config", params)

    def intercept(self, action: dict, url: Optional[str] = None, method: Optional[str] = None) -> int:
        """Adds a rule for this agent's pages' requests; returns its id. ``action``: ``{"type": "hold"}``,
        ``{"type": "drop"}``, ``{"type": "fulfill", "status": 200, "body": "…"}`` or
        ``{"type": "modify", "set_headers": [{"name": …, "value": …}], "remove_headers": […], "body": …}``.
        ``url`` is a glob (``*``, ``?``)."""
        rule: dict = {"action": action}
        if url:
            rule["url"] = url
        if method:
            rule["method"] = method
        return self.call("net.intercept", rule)["id"]

    def rules(self) -> list[dict]:
        return self.call("net.rules")["rules"]

    def remove_rule(self, rule_id: int) -> None:
        self.call("net.unintercept", {"id": rule_id})

    def resolve(self, exchange_id: int, decision: dict) -> None:
        """Decides a held request: ``{"type": "continue", …changes}``, ``{"type": "drop"}`` or
        ``{"type": "fulfill", "status": …, "body": …}``."""
        self.call("net.resolve", {"id": exchange_id, "decision": decision})

    def replay(self, exchange_id: int, modify: Optional[dict] = None, timeout: float = 30) -> dict:
        """Sends a captured request again (optionally changed) and returns the new exchange with its response."""
        params: dict = {"id": exchange_id, "timeout_ms": int(timeout * 1000)}
        if modify:
            params["modify"] = modify
        return self.call("net.replay", params)

    def send(self, url: str, method: str = "GET", headers: Optional[list[dict]] = None,
             body: Optional[str] = None, timeout: float = 30) -> dict:
        """Sends a new request through the session and returns the exchange with its response. Cookies aren't
        added on their own: credentials go as the placeholders :meth:`request` showed (``Cookie: sid=⟦pw:cookie:…⟧``,
        ``Authorization: ⟦pw:header:…⟧``), resolved by the browser for the same site only."""
        params: dict = {"url": url, "method": method, "timeout_ms": int(timeout * 1000)}
        if headers:
            params["headers"] = headers
        if body is not None:
            params["body"] = body
        return self.call("net.send", params)

    # ── Learned workflows ─────────────────────────────────────────────────────────────────────────

    def workflows(self, url: Optional[str] = None) -> list[dict]:
        """This agent's saved workflows (newest version of each), those for ``url`` when given."""
        return self.call("workflow.list", {"url": url} if url else {})["workflows"]

    def workflow(self, name: str) -> dict:
        return self.call("workflow.get", {"name": name})

    def save_workflow(self, spec: dict) -> dict:
        """Saves a step list (``{"name", "scope", "params", "steps"}``); the same name again makes a new version.
        Credentials only as placeholders; a known secret value anywhere is refused."""
        return self.call("workflow.save", spec)

    def learn_workflow(self, name: str, page: "Page", inputs: Optional[dict] = None,
                       examples: Optional[list[str]] = None) -> dict:
        """A draft workflow from what ``page`` shows and its network history: ``{"draft", "notes"}``. Not saved.
        ``examples``: values read on the page and used (the post looked for), which pick the page's right list."""
        return self.call("workflow.learn", {"name": name, "page": page.id, "inputs": inputs or {},
                                            "examples": examples or []})

    def delete_workflow(self, name: str) -> None:
        self.call("workflow.delete", {"name": name})

    def run_workflow(self, name: str, params: Optional[dict] = None, resume: Optional[dict] = None,
                     answer: Any = None, allow_side_effects: bool = False, timeout: float = 120,
                     it_happened: bool = False) -> dict:
        """Runs (or, with ``resume``, continues) a workflow: ``{"status": "done", "result"}``,
        ``{"status": "needs_input", "question", "choices", "state"}``, ``{"status": "diverged", "step", "reason",
        "state"}`` or ``{"status": "unknown_outcome", "step", "what", "how_to_check", "state"}`` (a step that posts or
        buys started but wasn't seen to finish: check, then resume with ``it_happened=True`` if it did)."""
        p: dict = {"name": name, "timeout_ms": int(timeout * 1000)}
        if params:
            p["params"] = params
        if resume is not None:
            p["resume"] = resume
        if answer is not None:
            p["answer"] = answer
        if allow_side_effects:
            p["allow_side_effects"] = True
        if it_happened:
            p["it_happened"] = True
        return self.call("workflow.run", p)

    def handle_challenges(self, enabled: bool = True) -> None:
        """Become the challenge handler: CAPTCHA / 2FA checks found on agents' pages come to you as
        ``challenge.detected`` events (subscribe to them), with access to the page until ``challenge_done``."""
        self.call("challenge.handle", {"enabled": enabled})

    def challenge_done(self, page: "Page | str", solved: bool, note: Optional[str] = None) -> None:
        """Ends the check on ``page``; its agent hears ``challenge.done``."""
        p: dict = {"page": page.id if isinstance(page, Page) else page, "solved": solved}
        if note is not None:
            p["note"] = note
        self.call("challenge.done", p)

    def block_resources(self, kinds: list[str]) -> list[str]:
        """Stops agents' tabs loading ``image``, ``font``, ``media`` and/or ``tracker``; ``[]`` loads everything."""
        return self.call("resources.block", {"kinds": kinds})["kinds"]

    def add_credential(self, site: str, username: str, password: str) -> None:
        """Saves a sign-in in the vault (the macOS Keychain). Agents use it only where the user allows."""
        self.call("credential.add", {"site": site, "username": username, "password": password})

    def credentials(self) -> list[dict]:
        """Saved sign-ins (``site``, ``username``, ``granted``); never passwords."""
        return self.call("credential.list", {})["credentials"]

    def challenges(self) -> list[dict]:
        """Open checks on pages you own or handle."""
        return self.call("challenge.list", {})["challenges"]

    def subscribe(self, kinds: Optional[list[str]] = None, page: Optional["Page"] = None,
                  since: Optional[int] = None) -> int:
        """Starts pushing this agent's events to this connection (read them with ``stream``). ``kinds``: exact
        (``dialog.open``) or families ending in ``.`` (``page.``); default: all but ``dom.``. Returns its id."""
        params: dict = {}
        if kinds is not None:
            params["kinds"] = kinds
        if page is not None:
            params["page"] = page.id
        if since is not None:
            params["since"] = since
        return self.call("events.subscribe", params)["subscription"]

    def unsubscribe(self, subscription: int) -> None:
        self.call("events.unsubscribe", {"subscription": subscription})

    def stream(self, timeout: Optional[float] = None) -> Iterator[dict]:
        """Yields pushed events as they arrive (after ``subscribe``); each carries ``subscription``. A
        ``{"kind": "events.lagged", "since_ts": …}`` item means events were dropped while this reader fell behind:
        ``journal(since_ts=…)`` has them. Stops after ``timeout`` seconds without one (default: never)."""
        while True:
            if self._pushed:
                message = self._pushed.popleft()
            else:
                self._sock.settimeout(timeout)
                try:
                    line = self._file.readline()
                except (TimeoutError, socket.timeout):
                    return
                finally:
                    self._sock.settimeout(self._timeout)
                if not line:
                    raise PurowserError("engine_crashed", "the browser closed the connection")
                message = json.loads(line)
            if message.get("method") == "event":
                yield message["params"]
            elif message.get("method") == "events.lagged":
                yield {"kind": "events.lagged", **message["params"]}

    def watch(self, page: Optional["Page"] = None, poll: float = 30) -> Iterator[dict]:
        """Yields events as they happen (blocking)."""
        while True:
            yield from self.events(timeout=poll, page=page)


class Page:
    """One of the agent's tabs."""

    def __init__(self, browser: Browser, page_id: str):
        self.browser = browser
        self.id = page_id

    def __repr__(self) -> str:
        return f"Page({self.id!r})"

    def _call(self, method: str, **params: Any) -> Any:
        params = {k: v for k, v in params.items() if v is not None}
        return self.browser.call(method, {"page": self.id, **params})

    def info(self) -> dict:
        for p in self.browser.call("page.list")["pages"]:
            if p["page"] == self.id:
                return p
        raise PurowserError("invalid_request", f"no page {self.id}")

    @property
    def url(self) -> str:
        return self.info()["url"]

    @property
    def title(self) -> str:
        return self.info()["title"]

    def navigate(self, url: str) -> str:
        """Loads a URL (or search text); returns the final URL."""
        return self._call("page.navigate", url=url)["url"]

    def back(self) -> str:
        return self._call("page.back")["url"]

    def forward(self) -> str:
        return self._call("page.forward")["url"]

    def reload(self) -> str:
        return self._call("page.reload")["url"]

    def close(self) -> None:
        self._call("page.close")

    def sleep_after(self, secs: Optional[int]) -> None:
        """How long the tab may go without a call before it sleeps (its engine view released, its history kept);
        ``None``: never on a timer. A call on a sleeping tab wakes it first, and its result carries
        ``woke: True, state_lost: True`` (the page loaded again: scroll, typed input, media position are gone)."""
        self.browser.call("page.sleep_after", {"page": self.id, "secs": secs})

    def awake(self) -> bool:
        """Wakes the tab now if it sleeps; whether it was asleep (its page state is then lost)."""
        return bool(self._call("page.awake").get("woke", False))

    # ── reading ──────────────────────────────────────────────────────────────────────────────────────────────

    def view(self, budget_bytes: Optional[int] = None, now: bool = False) -> list[Node]:
        """Interactive elements (on-screen ones first within the budget; 0 = all). On a page that just loaded, waits
        (1.5 s at most) until it stops filling itself in; ``now=True`` looks at once. ``still_changing`` says when
        the wait ended with the page still changing."""
        tree = self._call("tree.view", budget_bytes=budget_bytes, now=now or None)
        self.still_changing = bool(tree.get("still_changing"))
        self.state = tree["state"]
        self.viewport = tree.get("viewport")
        return [Node(ref=n["ref"], role=n["role"], name=n["name"], value=n.get("value"), url=n.get("url"), within=n.get("within"),
                     state=n["state"], box=n["box"], ops=n["ops"]) for n in tree["nodes"]]

    def find(self, role: Optional[str] = None, name: Optional[str] = None, exact: bool = False) -> Node:
        """The first element matching ``role`` and (substring of, or exactly) ``name``; raises if none."""
        for n in self.view(budget_bytes=0):
            if role is not None and n.role != role:
                continue
            if name is not None and (n.name != name if exact else name.lower() not in n.name.lower()):
                continue
            return n
        raise PurowserError("ref_not_found", f"no element with role={role!r} name={name!r}")

    def read(self, max_bytes: Optional[int] = None, markdown: bool = False, now: bool = False) -> str:
        """The page's visible text, or with ``markdown=True`` its main content as Markdown (headings, lists,
        tables, links; navigation, sidebars, footers and banners left out). On a page that just loaded, waits (1.5 s
        at most) until its own scripts stop filling it in (a table fetched after the load); ``now=True`` reads at
        once. ``still_changing`` says when the wait ended with the page still changing."""
        fmt = "markdown" if markdown else "text"
        r = self._call("tree.read", max_bytes=max_bytes, format=fmt, now=now or None)
        self.still_changing = bool(r.get("still_changing"))
        return r["text"]

    def wait_for_text(self, text: str, gone: bool = False, timeout: float = 10) -> int:
        """Waits until ``text`` is on the page (or gone); returns the ms waited. Raises ``timeout``."""
        return self._call("wait.text", text=text, gone=gone, timeout_ms=int(timeout * 1000))["waited_ms"]

    def wait_for_selector(self, selector: str, gone: bool = False, timeout: float = 10) -> int:
        return self._call("wait.selector", selector=selector, gone=gone, timeout_ms=int(timeout * 1000))["waited_ms"]

    def screenshot(self, png: bool = False, max_width: Optional[int] = None) -> bytes:
        """The viewport as JPEG (or PNG) bytes."""
        shot = self._call("page.screenshot", format="png" if png else "jpeg", max_width=max_width)
        return base64.b64decode(shot["data"])

    # ── acting ───────────────────────────────────────────────────────────────────────────────────────────────

    def click(self, target: Target, request_id: Optional[str] = None) -> Action:
        """Trusted click. ``request_id`` makes a retry safe: the same id never acts twice."""
        return _action(self._call("act.click", target=_target(target), request_id=request_id))

    def dblclick(self, target: Target) -> Action:
        return _action(self._call("act.dblclick", target=_target(target)))

    def ask_help(self, reason: str, timeout: float = 300) -> None:
        """Asks the user to do something only they can in this tab (a security check, a sign-in), with ``reason``
        shown to them; returns once they give the tab back. Raises ``forbidden`` if they decline, ``timeout`` if they
        haven't finished (the request stays two more minutes: call again to keep waiting)."""
        self._call("page.ask_help", reason=reason, timeout_ms=int(timeout * 1000))

    def fill_secret(self, target: Target, timeout: float = 300) -> Action:
        """Asks the user to type the value of ``target`` (password, one-time code) in the browser, which fills it in.
        The value never reaches this program. Raises ``forbidden`` (declined) / ``timeout``."""
        return _action(self._call("act.fill_secret", target=_target(target), timeout_ms=int(timeout * 1000)))

    def extract(self, *kinds: str, within: Optional[Target] = None, max_items: int = 50) -> dict:
        """Structured data: ``tables``, ``lists``, ``forms``, ``jsonld``, ``meta`` (default all), and ``images`` when
        asked for (address, alt, size, link of each shown image). Password values are never returned."""
        params: dict = {"kinds": list(kinds), "max_items": max_items}
        if within is not None:
            params["target"] = _target(within)
        return self._call("tree.extract", **params)

    def drag(self, target: Target, to: Target) -> Action:
        """Drags ``target`` onto ``to`` (drag and drop, sortable lists, sliders); script input."""
        return _action(self._call("act.drag", target=_target(target), to=_target(to)))

    def save(self, url: str, name: Optional[str] = None, timeout: float = 60) -> dict:
        """Downloads ``url`` with this page's session (its cookies) into the agent's own folder
        (``~/.purowser/agents/<agent>/assets``): ``{"path", "bytes", "mime"}``. The path can go to :meth:`upload`."""
        return self._call("net.save", url=url, name=name, timeout_ms=int(timeout * 1000))

    def copy_image(self, target: Optional[Target] = None, url: Optional[str] = None) -> dict:
        """Copies an image (``target`` on the page, or ``url``) to this agent's own clipboard, never the user's:
        ``{"path", "bytes", "mime", "src"}``. :meth:`paste` puts it into a page."""
        return self._call("act.copy_image", target=_target(target) if target is not None else None, url=url)

    def paste(self, target: Optional[Target] = None, native: bool = False) -> Action:
        """Pastes what :meth:`copy_image` copied into ``target`` (default the focused element). ``native`` goes
        through the Mac clipboard (a trusted paste), only if the user allowed agents to use it."""
        return _action(self._call("act.paste", target=_target(target) if target is not None else None,
                                  clipboard="system" if native else None))

    def upload(self, target: Target, *files: str) -> Action:
        """Answers the file chooser ``target`` opens with ``files`` (absolute paths; none = cancel)."""
        paths = [os.path.abspath(f) for f in files]
        return _action(self._call("act.upload", target=_target(target), files=paths))

    def type(self, target: Optional[Target], text: str, submit: bool = False, clear: bool = False) -> Action:
        """Clicks into ``target`` (or keeps the current focus when ``None``) and types with trusted keys.
        ``clear`` replaces what the field holds instead of adding to it."""
        params = {"target": _target(target) if target is not None else None, "text": text}
        if clear:
            params["clear"] = True
        result = _action(self._call("act.type", **params))
        if submit:
            result = self.press("Enter")
        return result

    def press(self, key: str) -> Action:
        """``Enter``, ``Tab``, ``Escape``, ``ArrowDown``, ``Shift+Tab``…"""
        return _action(self._call("act.press", key=key))

    def observe(self, on: bool = True) -> None:
        """Observe mode: the page's requests, listeners, history and storage come as ``page.observed`` events, from
        a reload (done here) on. Opt-in: the hooks live in the page's own world."""
        self._call("page.observe", on=on)

    def fill_credential(self, target: Target, field: str, site: Optional[str] = None,
                        username: Optional[str] = None, timeout: float = 120) -> Action:
        """Types the user's saved sign-in (``field``: "username" or "password") for this page's site; you never
        see the password. The first use per site asks the user."""
        p: dict = {"target": _target(target), "field": field, "timeout_ms": int(timeout * 1000)}
        if site is not None:
            p["site"] = site
        if username is not None:
            p["username"] = username
        return _action(self._call("act.fill_credential", **p))

    def fill(self, target: Target, value: str) -> Action:
        """Sets a field's value from script (fast; not trusted input — prefer ``type`` for picky sites)."""
        return _action(self._call("act.fill", target=_target(target), value=value))

    def fill_form(self, fields) -> Action:
        """Fills several fields as one action that settles once, in order: a ``dict`` of target → value or a list of
        ``(target, value)`` pairs. A ``str`` is typed into the field (replacing what it holds), a ``bool`` sets a
        checkbox, radio or switch, ``{"label": ...}`` or ``{"value": ...}`` picks an option of a select. A field
        that shows up only after an earlier one is filled is waited for. A field that can't be filled raises with
        ``data["field"]`` (its index) and ``data["filled"]`` (how many came before it)."""
        pairs = fields.items() if hasattr(fields, "items") else fields
        out = []
        for target, value in pairs:
            f: dict = {"target": _target(target)}
            if isinstance(value, bool):
                f["checked"] = value
            elif isinstance(value, str):
                f["text"] = value
            elif isinstance(value, dict) and len(value) == 1 and next(iter(value)) in ("label", "value"):
                f.update(value)
            else:
                raise TypeError('a field value is a str, a bool, or {"label": ...} / {"value": ...}')
            out.append(f)
        return _action(self._call("act.fill_form", fields=out))

    def select(self, target: Target, label: Optional[str] = None, value: Optional[str] = None) -> Action:
        return _action(self._call("act.select", target=_target(target), label=label, value=value))

    def check(self, target: Target, checked: bool = True) -> Action:
        return _action(self._call("act.check", target=_target(target), checked=checked))

    def hover(self, target: Target) -> Action:
        return _action(self._call("act.hover", target=_target(target)))

    def focus(self, target: Target) -> Action:
        return _action(self._call("act.focus", target=_target(target)))

    def scroll(self, target: Optional[Target] = None, dy: float = 0, dx: float = 0) -> Action:
        return _action(self._call("act.scroll", target=_target(target) if target is not None else None,
                                  dx=dx, dy=dy))

    def dialog(self, accept: bool = True, text: Optional[str] = None) -> None:
        """Answers the alert / confirm / prompt the page is waiting on."""
        self._call("page.dialog", accept=accept, text=text)
