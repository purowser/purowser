"""One connection to the browser: JSON-RPC 2.0, one message per line, over its local socket. ``AsyncTransport`` for
``asyncio`` (the async client), ``Transport`` with a reader thread (the sync client): the same behaviour.

Calls share it: each request goes out at once with its own id, and a reader thread hands
each response to the call that waits for it, so calls overlap instead of queueing behind each other. Pushed events
(after ``events.subscribe``) wait in their own queue for whoever reads them.
"""

from __future__ import annotations

import asyncio
import itertools
import json
import queue
import socket
import threading
from typing import Any, Dict, Optional


class ConnectionClosed(Exception):
    """The browser closed the connection (or it was closed here)."""


# What a call may take beyond its own limit: the browser still ends what was under way and looks at the page.
PAST_ITS_LIMIT = 60.0


def answer_within(method: str, params: Optional[dict], patience: float) -> float:
    """How many seconds to wait for the answer to a call: ``patience``, or longer where the call itself may take longer
    (a script runs for ten minutes at most, a person has five to help, and a long text is typed key by key)."""
    params = params or {}
    if method in ("act.type", "act.fill_form"):
        # At the pace of a person about a fifth of a second a key.
        fields = [params] if method == "act.type" else params.get("fields") or []
        limit = 0.3 * sum(len(f.get("text") or "") for f in fields)
    else:
        asks_a_person = method in ("page.ask_help", "act.fill_secret")
        limit = (params.get("timeout_ms") or (300_000 if asks_a_person else 0)) / 1000
    return max(patience, limit + PAST_ITS_LIMIT) if limit else patience


class _Pending:
    __slots__ = ("event", "reply")

    def __init__(self) -> None:
        self.event = threading.Event()
        self.reply: Optional[dict] = None


class Transport:
    @classmethod
    def open(cls, socket_path: str, timeout: float) -> "Transport":
        return cls(socket_path, timeout)

    def __init__(self, socket_path: str, timeout: float) -> None:
        self.timeout = timeout
        self._sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self._sock.connect(socket_path)
        self._reader = self._sock.makefile("rb")
        self._send_lock = threading.Lock()
        self._ids = itertools.count(1)
        self._pending: Dict[int, _Pending] = {}
        self._pending_lock = threading.Lock()
        self.notifications: "queue.Queue[Optional[dict]]" = queue.Queue()
        self._closed = False
        self._thread = threading.Thread(target=self._read, name="purowser-reader", daemon=True)
        self._thread.start()

    def _read(self) -> None:
        try:
            for line in self._reader:
                try:
                    message = json.loads(line)
                except ValueError:
                    continue
                if "id" in message and message.get("id") is not None and "method" not in message:
                    with self._pending_lock:
                        waiting = self._pending.pop(message["id"], None)
                    if waiting is not None:
                        waiting.reply = message
                        waiting.event.set()
                elif "method" in message:
                    self.notifications.put(message)
        except (OSError, ValueError):
            pass
        finally:
            self._closed = True
            # Its file holds the socket's descriptor open past the socket's own close.
            try:
                self._reader.close()
            except OSError:
                pass
            with self._pending_lock:
                left = list(self._pending.values())
                self._pending.clear()
            for waiting in left:
                waiting.event.set()
            self.notifications.put(None)

    def call(self, method: str, params: Optional[dict] = None, timeout: Optional[float] = None) -> Any:
        """Sends one request and waits for its response: ``{"result": …}`` or ``{"error": …}`` as sent."""
        if self._closed:
            raise ConnectionClosed()
        request_id = next(self._ids)
        waiting = _Pending()
        with self._pending_lock:
            self._pending[request_id] = waiting
        line = json.dumps({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params or {}}).encode() + b"\n"
        try:
            with self._send_lock:
                self._sock.sendall(line)
        except OSError as e:
            with self._pending_lock:
                self._pending.pop(request_id, None)
            raise ConnectionClosed() from e
        limit = answer_within(method, params, self.timeout) if timeout is None else timeout
        if not waiting.event.wait(limit):
            with self._pending_lock:
                self._pending.pop(request_id, None)
            raise TimeoutError(f"{method}: no answer in {limit} s")
        if waiting.reply is None:
            raise ConnectionClosed()
        return waiting.reply

    def next_notification(self, timeout: Optional[float]) -> Optional[dict]:
        """The next pushed message; ``None`` after ``timeout`` seconds without one. Raises when the connection ends."""
        try:
            message = self.notifications.get(timeout=timeout)
        except queue.Empty:
            return None
        if message is None:
            self.notifications.put(None)  # the next reader learns it too
            raise ConnectionClosed()
        return message

    def close(self) -> None:
        self._closed = True
        try:
            self._sock.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self._sock.close()
        # The reader ends at the shutdown and closes its file; waited for, so the descriptor is free on return.
        if self._thread is not threading.current_thread():
            self._thread.join(self.timeout)


class AsyncTransport:
    """The connection for ``asyncio``: a reader task hands each response to the future of the call that waits for it."""

    # A line holds one whole message (a screenshot's too).
    LIMIT = 1 << 30

    def __init__(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter, timeout: float) -> None:
        self.timeout = timeout
        self._reader = reader
        self._writer = writer
        self._ids = itertools.count(1)
        self._pending: Dict[int, "asyncio.Future[dict]"] = {}
        self.notifications: "asyncio.Queue[Optional[dict]]" = asyncio.Queue()
        self._closed = False
        self._task = asyncio.get_running_loop().create_task(self._read())

    @classmethod
    async def open(cls, socket_path: str, timeout: float) -> "AsyncTransport":
        reader, writer = await asyncio.open_unix_connection(socket_path, limit=cls.LIMIT)
        return cls(reader, writer, timeout)

    async def _read(self) -> None:
        try:
            while True:
                line = await self._reader.readline()
                if not line:
                    break
                try:
                    message = json.loads(line)
                except ValueError:
                    continue
                if message.get("id") is not None and "method" not in message:
                    waiting = self._pending.pop(message["id"], None)
                    if waiting is not None and not waiting.done():
                        waiting.set_result(message)
                elif "method" in message:
                    self.notifications.put_nowait(message)
        except (OSError, ValueError, asyncio.IncompleteReadError):
            pass
        finally:
            self._closed = True
            for waiting in self._pending.values():
                if not waiting.done():
                    waiting.set_exception(ConnectionClosed())
            self._pending.clear()
            self.notifications.put_nowait(None)

    async def call(self, method: str, params: Optional[dict] = None, timeout: Optional[float] = None) -> Any:
        """Sends one request and waits for its response: ``{"result": …}`` or ``{"error": …}`` as sent."""
        if self._closed:
            raise ConnectionClosed()
        request_id = next(self._ids)
        waiting: "asyncio.Future[dict]" = asyncio.get_running_loop().create_future()
        self._pending[request_id] = waiting
        line = json.dumps({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params or {}}).encode() + b"\n"
        try:
            self._writer.write(line)
            await self._writer.drain()
        except OSError as e:
            self._pending.pop(request_id, None)
            raise ConnectionClosed() from e
        limit = answer_within(method, params, self.timeout) if timeout is None else timeout
        try:
            return await asyncio.wait_for(waiting, limit)
        except asyncio.TimeoutError:
            self._pending.pop(request_id, None)
            raise TimeoutError(f"{method}: no answer in {limit} s") from None

    async def next_notification(self, timeout: Optional[float]) -> Optional[dict]:
        """The next pushed message; ``None`` after ``timeout`` seconds without one. Raises when the connection ends."""
        try:
            message = await asyncio.wait_for(self.notifications.get(), timeout)
        except asyncio.TimeoutError:
            return None
        if message is None:
            self.notifications.put_nowait(None)  # the next reader learns it too
            raise ConnectionClosed()
        return message

    async def close(self) -> None:
        self._closed = True
        self._writer.close()
        try:
            await self._writer.wait_closed()
        except OSError:
            pass
        self._task.cancel()
