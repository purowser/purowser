"""The connection without a browser: a local socket that answers out of order, pushes events, and goes away.

    python3 -m unittest discover -s tests -p 'test_*.py'
"""

import json
import os
import socket
import sys
import tempfile
import threading
import time
import unittest

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))

import asyncio  # noqa: E402

from purowser._transport import AsyncTransport, ConnectionClosed, Transport  # noqa: E402


class FakeBrowser:
    def __init__(self, handle):
        self.path = os.path.join(tempfile.mkdtemp(prefix="pw-py-"), "s.sock")
        self.server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.server.bind(self.path)
        self.server.listen(1)
        self.handle = handle
        self.conn = None
        threading.Thread(target=self.serve, daemon=True).start()

    def serve(self):
        self.conn, _ = self.server.accept()
        lock = threading.Lock()

        def send(obj):
            with lock:
                self.conn.sendall(json.dumps(obj).encode() + b"\n")

        for line in self.conn.makefile("rb"):
            threading.Thread(target=self.handle, args=(json.loads(line), send), daemon=True).start()

    def close(self):
        if self.conn:
            try:
                self.conn.shutdown(socket.SHUT_RDWR)  # its reader's file holds the socket open past close()
            except OSError:
                pass
            self.conn.close()
        self.server.close()


class TransportTests(unittest.TestCase):
    def test_calls_overlap_and_each_gets_its_own_answer(self):
        def handle(m, send):
            time.sleep(0.06 if m["params"]["n"] == 1 else 0.005)  # the first is answered last
            send({"jsonrpc": "2.0", "id": m["id"], "result": {"n": m["params"]["n"]}})

        fake = FakeBrowser(handle)
        t = Transport(fake.path, 2)
        replies = {}
        started = time.monotonic()
        threads = [threading.Thread(target=lambda n=n: replies.__setitem__(n, t.call("echo", {"n": n}))) for n in (1, 2, 3)]
        for th in threads:
            th.start()
        for th in threads:
            th.join()
        self.assertEqual({n: r["result"]["n"] for n, r in replies.items()}, {1: 1, 2: 2, 3: 3})
        self.assertLess(time.monotonic() - started, 0.2)
        t.close()
        fake.close()

    def test_pushed_events_queue_and_errors_come_back_as_sent(self):
        def handle(m, send):
            send({"jsonrpc": "2.0", "method": "event", "params": {"kind": "page.load", "seq": 1}})
            send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32001, "message": "no", "data": {"kind": "forbidden"}}})

        fake = FakeBrowser(handle)
        t = Transport(fake.path, 2)
        reply = t.call("page.close", {"page": "p1.1"})
        self.assertEqual(reply["error"]["data"]["kind"], "forbidden")
        self.assertEqual(t.next_notification(0.5)["method"], "event")
        self.assertIsNone(t.next_notification(0.05))
        t.close()
        fake.close()

    def test_a_closed_connection_fails_what_waits(self):
        fake = FakeBrowser(lambda m, send: None)
        t = Transport(fake.path, 5)
        threading.Timer(0.1, fake.close).start()
        with self.assertRaises(ConnectionClosed):
            t.call("hello", {})


class AsyncTransportTests(unittest.TestCase):
    """The same behaviour from the asyncio connection."""

    def test_calls_overlap_and_each_gets_its_own_answer(self):
        def handle(m, send):
            time.sleep(0.06 if m["params"]["n"] == 1 else 0.005)
            send({"jsonrpc": "2.0", "id": m["id"], "result": {"n": m["params"]["n"]}})

        fake = FakeBrowser(handle)

        async def run():
            t = await AsyncTransport.open(fake.path, 2)
            started = time.monotonic()
            replies = await asyncio.gather(*(t.call("echo", {"n": n}) for n in (1, 2, 3)))
            took = time.monotonic() - started
            await t.close()
            return [r["result"]["n"] for r in replies], took

        ns, took = asyncio.run(run())
        self.assertEqual(ns, [1, 2, 3])
        self.assertLess(took, 0.2)
        fake.close()

    def test_events_errors_and_a_big_line(self):
        big = "x" * 300_000  # past asyncio's default line limit

        def handle(m, send):
            send({"jsonrpc": "2.0", "method": "event", "params": {"kind": "page.load", "seq": 1}})
            if m["method"] == "big":
                send({"jsonrpc": "2.0", "id": m["id"], "result": {"data": big}})
            else:
                send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32001, "message": "no", "data": {"kind": "forbidden"}}})

        fake = FakeBrowser(handle)

        async def run():
            t = await AsyncTransport.open(fake.path, 2)
            error = await t.call("page.close", {"page": "p1.1"})
            data = await t.call("big")
            first = await t.next_notification(0.5)
            await t.next_notification(0.5)
            none = await t.next_notification(0.05)
            await t.close()
            return error, data, first, none

        error, data, first, none = asyncio.run(run())
        self.assertEqual(error["error"]["data"]["kind"], "forbidden")
        self.assertEqual(len(data["result"]["data"]), len(big))
        self.assertEqual(first["method"], "event")
        self.assertIsNone(none)
        fake.close()

    def test_a_closed_connection_fails_what_waits(self):
        fake = FakeBrowser(lambda m, send: None)

        async def run():
            t = await AsyncTransport.open(fake.path, 5)
            threading.Timer(0.1, fake.close).start()
            await t.call("hello", {})

        with self.assertRaises(ConnectionClosed):
            asyncio.run(run())


if __name__ == "__main__":
    unittest.main()
