"""One connection to the browser: JSON-RPC 2.0, one message per line, over its local socket.

Calls from any number of threads share it: each request goes out at once with its own id, and a reader thread hands
each response to the call that waits for it, so calls overlap instead of queueing behind each other. Pushed events
(after ``events.subscribe``) wait in their own queue for whoever reads them.
"""

from __future__ import annotations

import itertools
import json
import queue
import socket
import threading
from typing import Any, Dict, Optional


class ConnectionClosed(Exception):
    """The browser closed the connection (or it was closed here)."""


class _Pending:
    __slots__ = ("event", "reply")

    def __init__(self) -> None:
        self.event = threading.Event()
        self.reply: Optional[dict] = None


class Transport:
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
        if not waiting.event.wait(self.timeout if timeout is None else timeout):
            with self._pending_lock:
                self._pending.pop(request_id, None)
            raise TimeoutError(f"{method}: no answer in {self.timeout if timeout is None else timeout} s")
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
