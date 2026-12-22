"""One MCP server over stdio, kept for as long as its owner lives: the small client the integrations that have none
of their own use. Requests carry ids and are answered from a reader thread, so calls may come from several threads
(or tasks, each from a thread) and overlap; the server's notice that its tool list changed is kept until the list is
read again.

Why one process: Purowser's MCP server keeps, for its life, which tool groups are on (``more_tools``, a group a page
brought) and what it knows of a page between two calls (what was pasted or attached there, for the preview of a
step that sends; the last look, for what changed since). A server per call forgets them, and costs a start each
time."""

from __future__ import annotations

import json
import subprocess
import threading
from typing import Any, Optional

from ._common import PurowserError
from ._transport import ConnectionClosed

# The MCP revisions this client speaks, newest first; the server answers with the one it takes.
PROTOCOL = "2025-06-18"


class McpSession:
    """A running MCP server (``command`` with ``args``), initialized. ``instructions`` is what the server tells
    every client up front. ``tools()`` is its tool list as it is now, ``call`` runs a tool. ``close()`` ends the
    server (so does the end of this program: the server stops when its input closes)."""

    def __init__(self, command: str, args: Optional[list] = None, *, client: str = "purowser-python",
                 version: str = "0", start_timeout: Optional[float] = 30.0):
        try:
            self._process = subprocess.Popen([command, *(args or [])], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                             stderr=subprocess.DEVNULL, text=True, encoding="utf-8", bufsize=1)
        except OSError as e:
            raise PurowserError("unsupported", f"the MCP server didn't start: {e}", {"capability": "mcp"}) from None
        self._write = threading.Lock()
        self._state = threading.Lock()
        self._next = 0
        self._waiting: dict = {}
        self._changed = threading.Event()
        self._closed = False
        self._tools: Optional[list] = None
        self._reader = threading.Thread(target=self._read, name="purowser-mcp", daemon=True)
        self._reader.start()
        try:
            hello = self.request("initialize", {"protocolVersion": PROTOCOL, "capabilities": {},
                                                "clientInfo": {"name": client, "version": version}},
                                 timeout=start_timeout)
        except BaseException:
            self.close()
            raise
        self.server: dict = hello.get("serverInfo") or {}
        self.instructions: Optional[str] = hello.get("instructions") or None
        self._send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    # ── the wire ────────────────────────────────────────────────────────────────────────────────────────────────

    def _send(self, message: dict) -> None:
        line = json.dumps(message, ensure_ascii=False, separators=(",", ":")) + "\n"
        with self._write:
            try:
                self._process.stdin.write(line)
                self._process.stdin.flush()
            except (OSError, ValueError):
                raise ConnectionClosed() from None

    def _read(self) -> None:
        try:
            for line in self._process.stdout:
                try:
                    message = json.loads(line)
                except ValueError:
                    continue
                if not isinstance(message, dict):
                    continue
                if message.get("method") == "notifications/tools/list_changed":
                    self._changed.set()
                elif "id" in message and "method" not in message:
                    with self._state:
                        slot = self._waiting.pop(message["id"], None)
                    if slot is not None:
                        slot[1] = message
                        slot[0].set()
                elif "id" in message:
                    # A request of the server's (sampling, roots): this client offers none.
                    self._answer_unsupported(message)
        finally:
            with self._state:
                self._closed = True
                waiting, self._waiting = list(self._waiting.values()), {}
            for slot in waiting:
                slot[0].set()

    def _answer_unsupported(self, message: dict) -> None:
        try:
            self._send({"jsonrpc": "2.0", "id": message["id"],
                        "error": {"code": -32601, "message": "not supported by this client"}})
        except ConnectionClosed:
            pass

    def request(self, method: str, params: Optional[dict] = None, *, timeout: Optional[float] = None) -> dict:
        """One request and its answer (the ``result``). Raises ``ConnectionClosed`` when the server is gone,
        ``TimeoutError`` when ``timeout`` seconds pass, and ``PurowserError`` for the server's own refusal."""
        with self._state:
            if self._closed:
                raise ConnectionClosed()
            self._next += 1
            ident = self._next
            slot = self._waiting[ident] = [threading.Event(), None]
        self._send({"jsonrpc": "2.0", "id": ident, "method": method, "params": params or {}})
        if not slot[0].wait(timeout):
            with self._state:
                self._waiting.pop(ident, None)
            raise TimeoutError(f"{method}: no answer in {timeout:g} s")
        answer = slot[1]
        if answer is None:
            raise ConnectionClosed()
        if "error" in answer:
            error = answer["error"] or {}
            raise PurowserError("internal", str(error.get("message") or "the MCP server refused the request"),
                                {"code": error.get("code"), "method": method})
        return answer.get("result") or {}

    # ── tools ───────────────────────────────────────────────────────────────────────────────────────────────────

    @property
    def tools_changed(self) -> bool:
        """Whether the server said its tool list changed since ``tools()`` last read it."""
        return self._changed.is_set()

    def tools(self) -> list:
        """The server's tools as they are now: ``{"name", "description", "inputSchema"}`` each. Read again from
        the server only after it said the list changed."""
        if self._tools is None or self._changed.is_set():
            self._changed.clear()
            listed, cursor = [], None
            while True:
                page = self.request("tools/list", {"cursor": cursor} if cursor else {}, timeout=60.0)
                listed += page.get("tools") or []
                cursor = page.get("nextCursor")
                if not cursor:
                    break
            self._tools = listed
        return list(self._tools)

    def call(self, name: str, arguments: Optional[dict] = None, *, timeout: Optional[float] = None) -> dict:
        """Runs a tool: the server's result (``content``: text and image parts; ``isError``). No time limit unless
        one is given: a tool may wait minutes for the user."""
        return self.request("tools/call", {"name": name, "arguments": arguments or {}}, timeout=timeout)

    # ── the end ─────────────────────────────────────────────────────────────────────────────────────────────────

    @property
    def closed(self) -> bool:
        return self._closed

    def close(self) -> None:
        """Ends the server: its input closes, and it is stopped if it doesn't leave by itself."""
        process = self._process
        try:
            if process.stdin and not process.stdin.closed:
                process.stdin.close()
        except OSError:
            pass
        try:
            process.wait(3)
        except subprocess.TimeoutExpired:
            process.terminate()
            try:
                process.wait(3)
            except subprocess.TimeoutExpired:
                process.kill()
        if process.stdout and threading.current_thread() is not self._reader:
            self._reader.join(2)
            try:
                process.stdout.close()
            except OSError:
                pass
        with self._state:
            self._closed = True

    def __enter__(self) -> "McpSession":
        return self

    def __exit__(self, *exc: Any) -> None:
        self.close()


def text_of(result: dict) -> str:
    """A tool result's text parts, joined."""
    return "\n".join(part.get("text", "") for part in result.get("content") or [] if part.get("type") == "text")
