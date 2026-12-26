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

from purowser._transport import AsyncTransport, ConnectionClosed, Transport, answer_within  # noqa: E402


class FakeBrowser:
    def __init__(self, handle):
        self.path = os.path.join(tempfile.mkdtemp(prefix="pw-py-"), "s.sock")
        self.server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.server.bind(self.path)
        self.server.listen(1)
        self.handle = handle
        self.conn = None
        self.connections = 0
        # Set when the client's connection ends (it closed it).
        self.ended = threading.Event()
        threading.Thread(target=self.serve, daemon=True).start()

    def serve(self):
        self.conn, _ = self.server.accept()
        self.connections += 1
        threading.Thread(target=self.refuse_more, daemon=True).start()
        lock = threading.Lock()

        def send(obj):
            with lock:
                self.conn.sendall(json.dumps(obj).encode() + b"\n")

        for line in self.conn.makefile("rb"):
            threading.Thread(target=self.handle, args=(json.loads(line), send), daemon=True).start()
        self.ended.set()

    def refuse_more(self):
        try:
            while True:
                extra, _ = self.server.accept()
                self.connections += 1
                extra.close()
        except OSError:
            pass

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

    def test_closing_gives_back_the_connections_file_descriptor(self):
        fake = FakeBrowser(lambda m, send: None)
        t = Transport(fake.path, 5)
        fd = t._sock.fileno()
        t.close()
        t._thread.join(2)
        with self.assertRaises(OSError):
            os.fstat(fd)  # nothing holds it open: not the socket, not its reader
        fake.close()

    def test_a_closed_connection_fails_what_waits(self):
        fake = FakeBrowser(lambda m, send: None)
        t = Transport(fake.path, 5)
        threading.Timer(0.1, fake.close).start()
        with self.assertRaises(ConnectionClosed):
            t.call("hello", {})


    def test_a_call_is_waited_for_as_long_as_it_may_take(self):
        self.assertEqual(answer_within("tree.view", {"page": "p1.1"}, 150), 150)
        self.assertEqual(answer_within("wait.text", {"timeout_ms": 10_000}, 150), 150)
        self.assertEqual(answer_within("script.run", {"timeout_ms": 600_000}, 150), 660)
        self.assertEqual(answer_within("page.ask_help", {"reason": "r"}, 150), 360)
        self.assertEqual(answer_within("page.ask_help", {"timeout_ms": 20_000}, 150), 150)
        self.assertEqual(answer_within("act.type", {"text": "x" * 2_000}, 150), 660)
        self.assertEqual(answer_within("act.type", {"text": ""}, 150), 150)
        form = {"fields": [{"text": "x" * 1_500}, {"checked": True}, {"text": "x" * 500}]}
        self.assertEqual(answer_within("act.fill_form", form, 150), 660)
        self.assertEqual(answer_within("page.list", None, 5), 5)

    def test_an_answer_later_than_the_usual_wait(self):
        fake = FakeBrowser(late)
        t = Transport(fake.path, 0.1)
        self.assertEqual(t.call("script.run", {"timeout_ms": 1000})["result"], "late")
        with self.assertRaises(TimeoutError):
            t.call("tree.view", {})
        with self.assertRaises(TimeoutError):
            t.call("script.run", {"timeout_ms": 1000}, 0.1)
        t.close()
        fake.close()


def late(m, send):
    time.sleep(0.4)
    try:
        send({"jsonrpc": "2.0", "id": m["id"], "result": "late"})
    except OSError:
        pass


class AsyncTransportTests(unittest.TestCase):
    """The same behaviour from the asyncio connection."""

    def test_an_answer_later_than_the_usual_wait(self):
        fake = FakeBrowser(late)

        async def run():
            t = await AsyncTransport.open(fake.path, 0.1)
            answer = await t.call("script.run", {"timeout_ms": 1000})
            self.assertEqual(answer["result"], "late")
            with self.assertRaises(TimeoutError):
                await t.call("tree.view", {})
            await t.close()

        asyncio.run(run())
        fake.close()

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


class ConnectTests(unittest.TestCase):
    """Connecting opens one connection and says hello once, from every way of making a client."""

    def setUp(self):
        self.home = os.environ.get("HOME")
        os.environ["HOME"] = tempfile.mkdtemp(prefix="pw-home-")  # the agent's secret goes here

    def tearDown(self):
        os.environ["HOME"] = self.home

    def fake(self):
        seen = []

        def handle(m, send):
            seen.append(m["method"])
            if m["method"] == "hello":
                send({"jsonrpc": "2.0", "id": m["id"], "result": {"agent": {"id": "t"}, "capabilities": {}}})

        fake = FakeBrowser(handle)
        return fake, seen

    def test_sync_constructor_and_connect(self):
        import purowser
        for make in (lambda p: purowser.Browser(agent="t", socket_path=p),
                     lambda p: purowser.Browser.connect(agent="t", socket_path=p)):
            fake, seen = self.fake()
            browser = make(fake.path)
            self.assertEqual(browser.agent, "t")
            browser.close()
            time.sleep(0.05)
            self.assertEqual(seen, ["hello"])
            self.assertEqual(fake.connections, 1)
            fake.close()

    def test_async_connect(self):
        import purowser
        fake, seen = self.fake()

        async def run():
            browser = await purowser.AsyncBrowser.connect(agent="t", socket_path=fake.path)
            await browser.close()
            return browser.agent

        self.assertEqual(asyncio.run(run()), "t")
        self.assertEqual(seen, ["hello"])
        self.assertEqual(fake.connections, 1)
        fake.close()

    def test_async_with_the_class_connects_on_entry_and_closes_on_exit(self):
        import purowser
        fake, seen = self.fake()

        async def run():
            browser = purowser.AsyncBrowser(agent="t", socket_path=fake.path)
            self.assertEqual(fake.connections, 0, "nothing connects before entering")
            async with browser as entered:
                self.assertIs(entered, browser)
                self.assertEqual(browser.agent, "t")

        asyncio.run(run())
        self.assertTrue(fake.ended.wait(2), "closed on leaving")
        self.assertEqual(seen, ["hello"])
        self.assertEqual(fake.connections, 1)
        fake.close()

    def test_entering_a_connected_browser_does_not_connect_again(self):
        import purowser
        fake, seen = self.fake()

        async def run():
            async with await purowser.AsyncBrowser.connect(agent="t", socket_path=fake.path) as browser:
                return browser.agent

        self.assertEqual(asyncio.run(run()), "t")
        self.assertTrue(fake.ended.wait(2), "closed on leaving")
        self.assertEqual(seen, ["hello"])
        self.assertEqual(fake.connections, 1)
        fake.close()

    def test_a_failed_hello_closes_the_connection(self):
        import purowser

        def handle(m, send):
            send({"jsonrpc": "2.0", "id": m["id"],
                  "error": {"code": -32000, "message": "no", "data": {"kind": "forbidden"}}})

        fake = FakeBrowser(handle)

        async def run():
            browser = purowser.AsyncBrowser(agent="t", socket_path=fake.path)
            with self.assertRaises(purowser.PurowserError) as caught:
                async with browser:
                    self.fail("entered a browser that refused the hello")
            self.assertEqual(caught.exception.kind, "forbidden")
            self.assertIsNone(browser._transport)

        asyncio.run(run())
        self.assertTrue(fake.ended.wait(2), "the connection was closed")
        fake.close()

    def test_a_browser_not_connected_yet_says_how_to_connect(self):
        import purowser
        browser = purowser.AsyncBrowser(agent="t")
        with self.assertRaises(purowser.PurowserError) as caught:
            asyncio.run(browser.call("page.list"))
        self.assertEqual(caught.exception.kind, "invalid_request")
        self.assertIn("async with AsyncBrowser(", caught.exception.message)
        asyncio.run(browser.close())  # nothing to close yet: no error


if __name__ == "__main__":
    unittest.main()
