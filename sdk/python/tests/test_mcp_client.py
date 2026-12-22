"""The small MCP client, against a stand-in server: one process, calls that overlap, a list that changes."""

import os
import sys
import threading
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, ".."))

from purowser import PurowserError  # noqa: E402
from purowser._mcp_client import McpSession, text_of  # noqa: E402
from purowser._transport import ConnectionClosed  # noqa: E402

FAKE = os.path.join(HERE, "fake_mcp.py")


def session(*extra):
    return McpSession(sys.executable, ["-I", FAKE, *extra])


class McpClientTests(unittest.TestCase):
    def test_instructions_tools_and_a_call(self):
        with session() as s:
            self.assertEqual(s.instructions, "Fake instructions.")
            self.assertEqual(s.server["name"], "fake")
            self.assertEqual([t["name"] for t in s.tools()], ["echo", "fail", "picture", "more_tools"])
            result = s.call("echo", {"text": "hello"})
            self.assertEqual((text_of(result), result["isError"]), ("hello", False))
            refused = s.call("fail")
            self.assertEqual((text_of(refused), refused["isError"]), ("refused: do the other thing", True))
            self.assertEqual([p["type"] for p in s.call("picture")["content"]], ["text", "image"])
        self.assertTrue(s.closed)

    def test_no_instructions_is_none(self):
        with session("--quiet") as s:
            self.assertIsNone(s.instructions)

    def test_a_list_that_changes_is_read_again(self):
        with session() as s:
            before = s.tools()
            self.assertFalse(s.tools_changed)
            self.assertEqual(text_of(s.call("more_tools")), "on now: extra")
            deadline = time.time() + 5
            while not s.tools_changed and time.time() < deadline:
                time.sleep(0.01)
            self.assertTrue(s.tools_changed, "the server's notice was not kept")
            after = s.tools()
            self.assertFalse(s.tools_changed)
            self.assertEqual(len(after), len(before) + 1)
            self.assertIn("extra", [t["name"] for t in after])
            self.assertEqual(text_of(s.call("extra")), "extra ran")

    def test_calls_overlap(self):
        with session() as s:
            answers, started = {}, time.time()

            def ask(text, wait):
                answers[text] = text_of(s.call("echo", {"text": text, "wait": wait}))

            threads = [threading.Thread(target=ask, args=(f"t{i}", 0.4)) for i in range(5)]
            for t in threads:
                t.start()
            for t in threads:
                t.join(10)
            self.assertEqual(answers, {f"t{i}": f"t{i}" for i in range(5)})
            self.assertLess(time.time() - started, 1.5, "five calls of 0.4 s ran one after another")

    def test_errors(self):
        with session() as s:
            with self.assertRaises(PurowserError) as refused:
                s.call("nothing")
            self.assertIn("unknown tool", refused.exception.message)
            with self.assertRaises(TimeoutError):
                s.call("echo", {"text": "late", "wait": 2}, timeout=0.2)
        with self.assertRaises(ConnectionClosed):
            s.call("echo", {"text": "after the end"})
        with self.assertRaises(PurowserError) as missing:
            McpSession(os.path.join(HERE, "no-such-program"))
        self.assertEqual(missing.exception.kind, "unsupported")

    def test_a_server_that_leaves_ends_waiting_calls(self):
        s = session()
        failed = []

        def ask():
            try:
                s.call("echo", {"text": "never", "wait": 30})
            except ConnectionClosed:
                failed.append(True)

        t = threading.Thread(target=ask)
        t.start()
        time.sleep(0.3)
        s._process.kill()
        t.join(5)
        self.assertEqual(failed, [True])
        s.close()


if __name__ == "__main__":
    unittest.main()
