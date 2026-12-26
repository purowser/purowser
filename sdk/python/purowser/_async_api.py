"""The asynchronous client: ``AsyncBrowser`` and ``AsyncPage``. The one source of the client's methods: the
synchronous ``Browser`` and ``Page`` (``_sync_api.py``) are generated from this file by ``tools/unasync.py``.

    import asyncio
    from purowser import AsyncBrowser

    async def main():
        async with AsyncBrowser(agent="my-bot") as browser:
            a, b = await asyncio.gather(browser.open("https://example.com"), browser.open("https://example.org"))
            print(await a.title(), await b.title())

    asyncio.run(main())

Entering ``async with AsyncBrowser(...)`` connects and leaving it closes; ``browser = await AsyncBrowser.connect(...)``
connects at once, for code that closes it itself (``await browser.close()``). Calls share one connection and
overlap: each waits only for its own answer.
"""

from __future__ import annotations

import os
import tempfile
from typing import Any, AsyncIterator, Optional

from ._common import (PATH_FILE, PROTOCOL_VERSION, Action, Node, Picture, PurowserError, Target, View, _action,
                      _target, agent_token, default_profile)
from ._transport import AsyncTransport, ConnectionClosed

_sync_property = lambda f: f  # a property in the sync client


class AsyncBrowser:
    """A connection to a running Purowser. ``agent`` names this agent's identity: tabs it opens belong to it and
    survive reconnects. ``async with AsyncBrowser(...) as browser`` connects on entry and closes on exit;
    ``await AsyncBrowser.connect(...)`` connects at once."""

    def __init__(self, agent: str = "python", profile: Optional[str] = None, socket_path: Optional[str] = None,
                 timeout: float = 150.0, secret: bool = True, session: Optional[str] = None,
                 pace: Optional[str] = None) -> None:
        """Where and as whom to connect (see ``_connect``); nothing connects yet."""
        self.agent = ""
        self.capabilities: dict = {}
        self.session: Any = None
        # One cursor per filter: a page-filtered poll must not skip other pages' events.
        self._cursors: dict = {}
        self._options = (agent, profile, socket_path, timeout, secret, session, pace)
        self._transport: Any = None

    @classmethod
    async def connect(cls, agent: str = "python", profile: Optional[str] = None, socket_path: Optional[str] = None,
                      timeout: float = 150.0, secret: bool = True, session: Optional[str] = None,
                      pace: Optional[str] = None) -> "AsyncBrowser":
        """Connects to the user's browser at once; see ``_connect``."""
        browser = cls(agent, profile, socket_path, timeout, secret, session, pace)
        await browser._connect(*browser._options)
        return browser

    async def _connect(self, agent: str = "python", profile: Optional[str] = None, socket_path: Optional[str] = None,
                       timeout: float = 150.0, secret: bool = True, session: Optional[str] = None,
                       pace: Optional[str] = None) -> None:
        """Connects to the user's browser (agent tabs next to theirs), or with ``session`` to a headless session of
        the daemon ``purowserd`` (``socket_path`` then names the daemon's socket). ``pace`` is how long this agent's
        input takes: ``"quick"`` (a practised hand; the browser's default), ``"person"``, or ``"instant"`` (nothing
        waits: for sites of your own and for measuring). ``timeout`` is how many seconds a call may wait for its
        answer; one that may take longer by itself (a script given more time, a person asked for help, a long text
        typed key by key) is waited for that long."""
        if session is not None and socket_path is None:
            socket_path = os.path.join(tempfile.gettempdir(), "pw", "daemon.sock")
        if socket_path is None:
            path_file = os.path.join(profile or default_profile(), PATH_FILE)
            try:
                with open(path_file, encoding="utf-8") as f:
                    socket_path = f.read().strip()
            except FileNotFoundError:
                raise PurowserError("engine_crashed", "browser not found; turn on Purowser → Allow Agent Control") from None
        try:
            self._transport = await AsyncTransport.open(socket_path, timeout)
        except OSError as e:
            raise PurowserError("engine_crashed", f"browser not reachable ({e}); turn on Purowser → Allow Agent Control")
        try:
            if session is not None:
                self.session = await self.call("session.attach", {"session": session})
            token = agent_token(agent) if secret else agent
            hello = await self.call("hello", {"protocol": PROTOCOL_VERSION, "token": token,
                                              "client": {"name": "purowser-python", "version": PROTOCOL_VERSION},
                                              **({"pace": pace} if pace else {})})
            self.agent = hello["agent"]["id"]
            self.capabilities = hello["capabilities"]
        except BaseException:
            # A connection that failed to say hello is closed here: nothing else would (a failed entry runs no
            # exit, and a failed `connect` hands back no browser to close).
            transport, self._transport = self._transport, None
            await transport.close()
            raise

    # ── plumbing ─────────────────────────────────────────────────────────────────────────────────────────────

    async def call(self, method: str, params: Optional[dict] = None) -> Any:
        """Raw protocol call; returns ``result`` or raises ``PurowserError``. Calls made at once overlap.
        ``purowser.protocol.METHODS`` lists the methods with their params and result types."""
        if self._transport is None:
            raise PurowserError("invalid_request", "not connected: use `async with AsyncBrowser(...) as browser` "
                                                   "or `browser = await AsyncBrowser.connect(...)`")
        try:
            reply = await self._transport.call(method, params)
        except ConnectionClosed:
            raise PurowserError("engine_crashed", "the browser closed the connection") from None
        if "error" in reply:
            err = reply["error"]
            data = dict(err.get("data") or {})
            raise PurowserError(data.pop("kind", "invalid_request"), err.get("message", ""), data)
        return reply["result"]

    async def close(self) -> None:
        """Closes the connection (nothing to close before one is made)."""
        if self._transport is not None:
            await self._transport.close()

    async def __aenter__(self) -> "AsyncBrowser":
        # Connects unless ``connect`` did already.
        if self._transport is None:
            await self._connect(*self._options)
        return self

    async def __aexit__(self, *exc) -> None:
        await self.close()

    # ── pages ────────────────────────────────────────────────────────────────────────────────────────────────

    async def open(self, url: Optional[str] = None, sleep_after: Optional[int] = None) -> "AsyncPage":
        """Opens a background tab (URL or search text) and waits until it loaded. The tab sleeps after
        ``sleep_after`` seconds without a call on it (default 600; see :meth:`AsyncPage.sleep_after`)."""
        params: dict = {"url": url} if url else {}
        if sleep_after is not None:
            params["sleep_after"] = sleep_after
        info = await self.call("page.open", params)
        return AsyncPage(self, info["page"])

    async def request_copy(self, timeout: float = 120) -> "AsyncPage":
        """Asks the user for a copy of the tab they are looking at (with its sign-ins). Raises ``PurowserError``
        with kind ``forbidden`` if they decline, ``timeout`` if they don't answer."""
        info = await self.call("page.fork_request", {"timeout_ms": int(timeout * 1000)})
        return AsyncPage(self, info["page"])

    async def request_access(self, minutes: int = 10, timeout: float = 120) -> "AsyncPage":
        """Asks the user to let this agent work in the tab they are looking at for ``minutes``. Usable only while
        they look elsewhere; can't be closed by the agent. Raises ``forbidden`` / ``timeout``."""
        info = await self.call("page.access_request", {"minutes": minutes, "timeout_ms": int(timeout * 1000)})
        return AsyncPage(self, info["page"])

    async def pages(self) -> list["AsyncPage"]:
        return [AsyncPage(self, p["page"]) for p in (await self.call("page.list"))["pages"]]

    async def events(self, since: Optional[int] = None, timeout: float = 0, page: Optional["AsyncPage"] = None) -> list[dict]:
        """Events from this agent's pages after ``since`` (default: where the last call stopped). With
        ``timeout`` > 0, waits that many seconds for the first one."""
        key = page.id if page is not None else None
        params: dict = {"since": self._cursors.get(key, 0) if since is None else since,
                        "timeout_ms": int(timeout * 1000)}
        if page is not None:
            params["page"] = page.id
        got = await self.call("events.poll", params)
        self._cursors[key] = got["next"]
        return got["events"]

    # ── notes (private to this agent; structured fields only) ──────────────────────────────────────────────

    async def notes(self, page: Optional["AsyncPage"] = None) -> list[dict]:
        """This agent's notes, or only those matching ``page``."""
        return (await self.call("notes.list", {"page": page.id} if page else {}))["notes"]

    async def add_note(self, scope: dict, kind: str, reason: str, target: Optional[dict] = None,
                 action: Optional[str] = None, rule: Optional[dict] = None) -> dict:
        """E.g. ``add_note({"origin": "example.com"}, "pacing", "rate_limited", rule={"min_interval_ms": 2000})``."""
        note = {"scope": scope, "kind": kind, "reason": reason}
        if target:
            note["target"] = target
        if action:
            note["action"] = action
        if rule:
            note["rule"] = rule
        return await self.call("notes.add", {"note": note})

    async def delete_note(self, note_id: str) -> None:
        await self.call("notes.delete", {"id": note_id})

    async def journal(self, since: int = 0, page: Optional["AsyncPage"] = None, kind: Optional[str] = None,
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
        return await self.call("journal.query", params)

    async def note(self, label: str, text: str) -> None:
        """Adds this agent's own note to its journal (kind ``agent.note``): what it was asked, what it answered."""
        await self.call("journal.note", {"label": label, "text": text})

    # ── Scripts ──────────────────────────────────────────────────────────────────────────────────────────────

    async def run_script(self, source: str, args: Any = None, timeout: float = 60, max_actions: Optional[int] = None,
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
        return await self.call("script.run", params)

    async def cancel_script(self, script: str) -> None:
        await self.call("script.cancel", {"script": script})

    # ── Network (capture and interception) ────────────────────────────────────────────────────────────────

    async def requests(self, page: Optional["AsyncPage"] = None, url: Optional[str] = None, state: Optional[str] = None,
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
        return await self.call("net.list", params)

    async def request(self, exchange_id: int, bodies: bool = True) -> dict:
        """One request in full: headers, bodies, timing, WebSocket counts. Cookies, tokens and other credentials
        show as placeholders (``⟦pw:cookie:example.com:sid⟧``); put one in the same header, cookie or query
        parameter of a :meth:`replay` to the same site and the browser sends the value."""
        return await self.call("net.get", {"id": exchange_id, "bodies": bodies})

    async def network_settings(self, decrypt: Optional[bool] = None, bodies: Optional[bool] = None,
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
        return await self.call("net.config", params)

    async def intercept(self, action: dict, url: Optional[str] = None, method: Optional[str] = None) -> int:
        """Adds a rule for this agent's pages' requests; returns its id. ``action``: ``{"type": "hold"}``,
        ``{"type": "drop"}``, ``{"type": "fulfill", "status": 200, "body": "…"}`` or
        ``{"type": "modify", "set_headers": [{"name": …, "value": …}], "remove_headers": […], "body": …}``.
        ``url`` is a glob (``*``, ``?``)."""
        rule: dict = {"action": action}
        if url:
            rule["url"] = url
        if method:
            rule["method"] = method
        return (await self.call("net.intercept", rule))["id"]

    async def rules(self) -> list[dict]:
        return (await self.call("net.rules"))["rules"]

    async def remove_rule(self, rule_id: int) -> None:
        await self.call("net.unintercept", {"id": rule_id})

    async def resolve(self, exchange_id: int, decision: dict) -> None:
        """Decides a held request: ``{"type": "continue", …changes}``, ``{"type": "drop"}`` or
        ``{"type": "fulfill", "status": …, "body": …}``."""
        await self.call("net.resolve", {"id": exchange_id, "decision": decision})

    async def replay(self, exchange_id: int, modify: Optional[dict] = None, timeout: float = 30,
               confirm: Optional[str] = None) -> dict:
        """Sends a captured request again (optionally changed) and returns the new exchange with its response. A
        request that isn't a read is held first, as in :meth:`send`."""
        params: dict = {"id": exchange_id, "timeout_ms": int(timeout * 1000)}
        if confirm:
            params["confirm"] = confirm
        if modify:
            params["modify"] = modify
        return await self.call("net.replay", params)

    async def send(self, url: str, method: str = "GET", headers: Optional[list[dict]] = None,
             body: Optional[str] = None, timeout: float = 30,
             confirm: Optional[str] = None) -> dict:
        """Sends a new request through the session and returns the exchange with its response. Cookies aren't
        added on their own: credentials go as the placeholders :meth:`request` showed (``Cookie: sid=⟦pw:cookie:…⟧``,
        ``Authorization: ⟦pw:header:…⟧``), resolved by the browser for the same site only.

        A request that isn't a read (not a GET, HEAD or OPTIONS; a POST that isn't a GraphQL query) is held first: it
        raises ``needs_confirmation``, with the request in ``error.data["preview"]`` and a key in
        ``error.data["confirm"]``. Send it again with ``confirm`` set to that key."""
        params: dict = {"url": url, "method": method, "timeout_ms": int(timeout * 1000)}
        if headers:
            params["headers"] = headers
        if body is not None:
            params["body"] = body
        if confirm:
            params["confirm"] = confirm
        return await self.call("net.send", params)

    # ── Learned workflows ─────────────────────────────────────────────────────────────────────────

    async def workflows(self, url: Optional[str] = None) -> list[dict]:
        """This agent's saved workflows (newest version of each), those for ``url`` when given."""
        return (await self.call("workflow.list", {"url": url} if url else {}))["workflows"]

    async def workflow(self, name: str) -> dict:
        return await self.call("workflow.get", {"name": name})

    async def save_workflow(self, spec: dict) -> dict:
        """Saves a step list (``{"name", "scope", "params", "steps"}``); the same name again makes a new version.
        Credentials only as placeholders; a known secret value anywhere is refused."""
        return await self.call("workflow.save", spec)

    async def learn_workflow(self, name: str, page: "AsyncPage", inputs: Optional[dict] = None,
                       examples: Optional[list[str]] = None) -> dict:
        """A draft workflow from what ``page`` shows and its network history: ``{"draft", "notes"}``. Not saved.
        ``examples``: values read on the page and used (the post looked for), which pick the page's right list."""
        return (await self.call("workflow.learn", {"name": name, "page": page.id, "inputs": inputs or {},
                                            "examples": examples or []}))

    async def delete_workflow(self, name: str) -> None:
        await self.call("workflow.delete", {"name": name})

    async def run_workflow(self, name: str, params: Optional[dict] = None, resume: Optional[dict] = None,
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
        return await self.call("workflow.run", p)

    async def handle_challenges(self, enabled: bool = True) -> None:
        """Become the challenge handler: CAPTCHA / 2FA checks found on agents' pages come to you as
        ``challenge.detected`` events (subscribe to them), with access to the page until ``challenge_done``."""
        await self.call("challenge.handle", {"enabled": enabled})

    async def challenge_done(self, page: "AsyncPage | str", solved: bool, note: Optional[str] = None) -> None:
        """Ends the check on ``page``; its agent hears ``challenge.done``."""
        p: dict = {"page": page.id if isinstance(page, AsyncPage) else page, "solved": solved}
        if note is not None:
            p["note"] = note
        await self.call("challenge.done", p)

    async def block_resources(self, kinds: list[str]) -> list[str]:
        """Stops agents' tabs loading ``image``, ``font``, ``media`` and/or ``tracker``; ``[]`` loads everything."""
        return (await self.call("resources.block", {"kinds": kinds}))["kinds"]

    async def add_credential(self, site: str, username: str, password: str) -> None:
        """Saves a sign-in in the vault (the macOS Keychain). Agents use it only where the user allows."""
        await self.call("credential.add", {"site": site, "username": username, "password": password})

    async def credentials(self) -> list[dict]:
        """Saved sign-ins (``site``, ``username``, ``granted``); never passwords."""
        return (await self.call("credential.list", {}))["credentials"]

    async def challenges(self) -> list[dict]:
        """Open checks on pages you own or handle."""
        return (await self.call("challenge.list", {}))["challenges"]

    async def subscribe(self, kinds: Optional[list[str]] = None, page: Optional["AsyncPage"] = None,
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
        return (await self.call("events.subscribe", params))["subscription"]

    async def unsubscribe(self, subscription: int) -> None:
        await self.call("events.unsubscribe", {"subscription": subscription})

    async def stream(self, timeout: Optional[float] = None) -> AsyncIterator[dict]:
        """Yields pushed events as they arrive (after ``subscribe``); each carries ``subscription``. A
        ``{"kind": "events.lagged", "since_ts": …}`` item means events were dropped while this reader fell behind:
        ``journal(since_ts=…)`` has them. Stops after ``timeout`` seconds without one (default: never)."""
        while True:
            try:
                message = await self._transport.next_notification(timeout)
            except ConnectionClosed:
                raise PurowserError("engine_crashed", "the browser closed the connection") from None
            if message is None:
                return
            if message.get("method") == "event":
                yield message["params"]
            elif message.get("method") == "events.lagged":
                yield {"kind": "events.lagged", **message["params"]}

    async def watch(self, page: Optional["AsyncPage"] = None, poll: float = 30) -> AsyncIterator[dict]:
        """Yields events as they happen."""
        while True:
            for event in await self.events(timeout=poll, page=page):
                yield event


class AsyncPage:
    """One of the agent's tabs."""

    def __init__(self, browser: AsyncBrowser, page_id: str):
        self.browser = browser
        self.id = page_id

    def __repr__(self) -> str:
        return f"AsyncPage({self.id!r})"

    async def _call(self, method: str, **params: Any) -> Any:
        params = {k: v for k, v in params.items() if v is not None}
        return await self.browser.call(method, {"page": self.id, **params})

    async def info(self) -> dict:
        for p in (await self.browser.call("page.list"))["pages"]:
            if p["page"] == self.id:
                return p
        raise PurowserError("invalid_request", f"no page {self.id}")

    @_sync_property
    async def url(self) -> str:
        return (await self.info())["url"]

    @_sync_property
    async def title(self) -> str:
        return (await self.info())["title"]

    async def navigate(self, url: str) -> str:
        """Loads a URL (or search text); returns the final URL."""
        return (await self._call("page.navigate", url=url))["url"]

    async def back(self) -> str:
        return (await self._call("page.back"))["url"]

    async def forward(self) -> str:
        return (await self._call("page.forward"))["url"]

    async def reload(self) -> str:
        return (await self._call("page.reload"))["url"]

    async def close(self) -> None:
        await self._call("page.close")

    async def sleep_after(self, secs: Optional[int]) -> None:
        """How long the tab may go without a call before it sleeps (its engine view released, its history kept);
        ``None``: never on a timer. A call on a sleeping tab wakes it first, and its result carries
        ``woke: True, state_lost: True`` (the page loaded again: scroll, typed input, media position are gone)."""
        await self.browser.call("page.sleep_after", {"page": self.id, "secs": secs})

    async def awake(self) -> bool:
        """Wakes the tab now if it sleeps; whether it was asleep (its page state is then lost)."""
        return bool((await self._call("page.awake")).get("woke", False))

    # ── reading ──────────────────────────────────────────────────────────────────────────────────────────────

    async def view(self, budget_bytes: Optional[int] = None, now: bool = False, find: Optional[str] = None,
                   peek: bool = False) -> View:
        """Interactive elements (on-screen ones first within the budget; 0 = all): a list, with the rest of the answer
        on it (``truncated``, ``state``, ``viewport``…). ``find``: only those with these words in them or in their
        heading. On a page that just loaded, waits (1.5 s at most) until it stops filling itself in; ``now=True``
        looks at once. ``still_changing`` says when the wait ended with the page still changing; ``still_loading``,
        what a page still loading waits for (its next document is waited for 10 s at most). ``peek=True``: a look for
        a program that shows the page; what the agent's own next look is told stays the same."""
        tree = await self._call("tree.view", budget_bytes=budget_bytes, now=now or None, find=find, peek=peek or None)
        seen = View(tree)
        self.still_changing = seen.still_changing
        self.still_loading: Optional[str] = seen.still_loading
        self.state = seen.state
        self.viewport = tree.get("viewport")
        return seen

    async def find(self, role: Optional[str] = None, name: Optional[str] = None, exact: bool = False) -> Node:
        """The first element matching ``role`` and (substring of, or exactly) ``name``; raises if none."""
        for n in await self.view(budget_bytes=0):
            if role is not None and n.role != role:
                continue
            if name is not None and (n.name != name if exact else name.lower() not in n.name.lower()):
                continue
            return n
        raise PurowserError("ref_not_found", f"no element with role={role!r} name={name!r}")

    async def read(self, max_bytes: Optional[int] = None, markdown: bool = False, now: bool = False) -> str:
        """The page's visible text, or with ``markdown=True`` its main content as Markdown (headings, lists,
        tables, links; navigation, sidebars, footers and banners left out). On a page that just loaded, waits (1.5 s
        at most) until its own scripts stop filling it in (a table fetched after the load); ``now=True`` reads at
        once. ``still_changing`` says when the wait ended with the page still changing; ``still_loading``, what a page
        still loading waits for."""
        fmt = "markdown" if markdown else "text"
        r = await self._call("tree.read", max_bytes=max_bytes, format=fmt, now=now or None)
        self.still_changing = bool(r.get("still_changing"))
        self.still_loading: Optional[str] = r.get("still_loading")
        return r["text"]

    async def wait_for_text(self, text: str, gone: bool = False, timeout: float = 10) -> int:
        """Waits until ``text`` is on the page (or gone); returns the ms waited. Raises ``timeout``."""
        return (await self._call("wait.text", text=text, gone=gone, timeout_ms=int(timeout * 1000)))["waited_ms"]

    async def wait_for_selector(self, selector: str, gone: bool = False, timeout: float = 10) -> int:
        return (await self._call("wait.selector", selector=selector, gone=gone, timeout_ms=int(timeout * 1000)))["waited_ms"]

    async def screenshot(self, png: bool = False, max_width: Optional[int] = None, full: bool = False) -> Picture:
        """The viewport as JPEG (or PNG) bytes, with the ``state`` and the ``viewport`` it shows on them. ``full``: the
        whole page, which the browser goes down once for it; ``cut`` says when it isn't all of the page."""
        return Picture.of(await self._call("page.screenshot", format="png" if png else "jpeg", max_width=max_width,
                                           full=full or None))

    # ── acting ───────────────────────────────────────────────────────────────────────────────────────────────

    async def click(self, target: Target, request_id: Optional[str] = None,
              confirm: Optional[str] = None) -> Action:
        """Trusted click. ``request_id`` makes a retry safe: the same id never acts twice.

        A click that sends, posts, buys or deletes is held first: it raises ``needs_confirmation``, with what would
        go out in ``error.data["preview"]`` and a key in ``error.data["confirm"]``. Look at the preview, then click
        again with ``confirm`` set to that key."""
        return _action(await self._call("act.click", target=_target(target), request_id=request_id, confirm=confirm))

    async def dblclick(self, target: Target, confirm: Optional[str] = None) -> Action:
        return _action(await self._call("act.dblclick", target=_target(target), confirm=confirm))

    async def ask_help(self, reason: str, timeout: float = 300) -> None:
        """Asks the user to do something only they can in this tab (a security check, a sign-in), with ``reason``
        shown to them; returns once they give the tab back. Raises ``forbidden`` if they decline, ``timeout`` if they
        haven't finished (the request stays two more minutes: call again to keep waiting)."""
        await self._call("page.ask_help", reason=reason, timeout_ms=int(timeout * 1000))

    async def fill_secret(self, target: Target, timeout: float = 300) -> Action:
        """Asks the user to type the value of ``target`` (password, one-time code) in the browser, which fills it in.
        The value never reaches this program. Raises ``forbidden`` (declined) / ``timeout``."""
        return _action(await self._call("act.fill_secret", target=_target(target), timeout_ms=int(timeout * 1000)))

    async def extract(self, *kinds: str, within: Optional[Target] = None, max_items: int = 50) -> dict:
        """Structured data: ``tables``, ``lists``, ``forms``, ``jsonld``, ``meta`` (default all), and ``images`` when
        asked for (address, alt, size, link of each shown image). Password values are never returned."""
        params: dict = {"kinds": list(kinds), "max_items": max_items}
        if within is not None:
            params["target"] = _target(within)
        return await self._call("tree.extract", **params)

    async def drag(self, target: Target, to: Target) -> Action:
        """Drags ``target`` onto ``to`` (drag and drop, sortable lists, sliders); script input."""
        return _action(await self._call("act.drag", target=_target(target), to=_target(to)))

    async def save(self, url: str, name: Optional[str] = None, timeout: float = 60) -> dict:
        """Downloads ``url`` with this page's session (its cookies) into the agent's own folder
        (``~/.purowser/agents/<agent>/assets``): ``{"path", "bytes", "mime"}``. The path can go to :meth:`upload`."""
        return await self._call("net.save", url=url, name=name, timeout_ms=int(timeout * 1000))

    async def copy_image(self, target: Optional[Target] = None, url: Optional[str] = None) -> dict:
        """Copies an image (``target`` on the page, or ``url``) to this agent's own clipboard, never the user's:
        ``{"path", "bytes", "mime", "src"}``. :meth:`paste` puts it into a page."""
        return await self._call("act.copy_image", target=_target(target) if target is not None else None, url=url)

    async def paste(self, target: Optional[Target] = None, native: bool = False) -> Action:
        """Pastes what :meth:`copy_image` copied into ``target`` (default the focused element). ``native`` goes
        through the Mac clipboard (a trusted paste), only if the user allowed agents to use it."""
        return _action(await self._call("act.paste", target=_target(target) if target is not None else None,
                                  clipboard="system" if native else None))

    async def upload(self, target: Target, *files: str) -> Action:
        """Answers the file chooser ``target`` opens with ``files`` (absolute paths; none = cancel)."""
        paths = [os.path.abspath(f) for f in files]
        return _action(await self._call("act.upload", target=_target(target), files=paths))

    async def type(self, target: Optional[Target], text: str, submit: bool = False, clear: bool = False) -> Action:
        """Clicks into ``target`` (or keeps the current focus when ``None``) and types with trusted keys.
        ``clear`` replaces what the field holds instead of adding to it."""
        params = {"target": _target(target) if target is not None else None, "text": text}
        if clear:
            params["clear"] = True
        result = _action(await self._call("act.type", **params))
        if submit:
            result = await self.press("Enter")
        return result

    async def press(self, key: str, confirm: Optional[str] = None) -> Action:
        """``Enter``, ``Tab``, ``Escape``, ``ArrowDown``, ``Shift+Tab``… Enter that sends a form (or Enter and Space
        on a button that sends) is held like a click: ``needs_confirmation``, then again with ``confirm``."""
        return _action(await self._call("act.press", key=key, confirm=confirm))

    async def observe(self, on: bool = True) -> None:
        """Observe mode: the page's requests, listeners, history and storage come as ``page.observed`` events, from
        a reload (done here) on. Opt-in: the hooks live in the page's own world."""
        await self._call("page.observe", on=on)

    async def fill_credential(self, target: Target, field: str, site: Optional[str] = None,
                        username: Optional[str] = None, timeout: float = 120) -> Action:
        """Types the user's saved sign-in (``field``: "username" or "password") for this page's site; you never
        see the password. The first use per site asks the user."""
        p: dict = {"target": _target(target), "field": field, "timeout_ms": int(timeout * 1000)}
        if site is not None:
            p["site"] = site
        if username is not None:
            p["username"] = username
        return _action(await self._call("act.fill_credential", **p))

    async def fill(self, target: Target, value: str) -> Action:
        """Sets a field's value from script (fast; not trusted input — prefer ``type`` for picky sites)."""
        return _action(await self._call("act.fill", target=_target(target), value=value))

    async def fill_form(self, fields) -> Action:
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
        return _action(await self._call("act.fill_form", fields=out))

    async def select(self, target: Target, label: Optional[str] = None, value: Optional[str] = None) -> Action:
        return _action(await self._call("act.select", target=_target(target), label=label, value=value))

    async def check(self, target: Target, checked: bool = True) -> Action:
        return _action(await self._call("act.check", target=_target(target), checked=checked))

    async def hover(self, target: Target) -> Action:
        return _action(await self._call("act.hover", target=_target(target)))

    async def focus(self, target: Target) -> Action:
        return _action(await self._call("act.focus", target=_target(target)))

    async def scroll(self, target: Optional[Target] = None, dy: float = 0, dx: float = 0) -> Action:
        return _action(await self._call("act.scroll", target=_target(target) if target is not None else None,
                                  dx=dx, dy=dy))

    async def dialog(self, accept: bool = True, text: Optional[str] = None) -> None:
        """Answers the alert / confirm / prompt the page is waiting on."""
        await self._call("page.dialog", accept=accept, text=text)
