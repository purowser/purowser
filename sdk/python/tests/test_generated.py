"""The sync client is generated from the async one: it must be current (``python3 tools/unasync.py``)."""

import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "tools"))

import unasync  # noqa: E402


class GeneratedTests(unittest.TestCase):
    def test_sync_client_is_current(self):
        fresh = unasync.unasync(unasync.SOURCE.read_text(encoding="utf-8"))
        self.assertTrue(unasync.TARGET.read_text(encoding="utf-8") == fresh,
                        "purowser/_sync_api.py is stale: run python3 tools/unasync.py")

    def test_sync_client_has_no_async_left(self):
        text = unasync.TARGET.read_text(encoding="utf-8")
        for word in ("await ", "async ", "AsyncBrowser", "AsyncPage", "AsyncTransport"):
            self.assertNotIn(word, text.split('"""', 2)[2])

    def test_every_browser_call_is_awaited(self):
        """A call to the browser without ``await`` in the async source would vanish from the sync client unseen."""
        import ast
        tree = ast.parse(unasync.SOURCE.read_text(encoding="utf-8"))
        awaited = {id(n.value) for n in ast.walk(tree) if isinstance(n, ast.Await)}
        coroutines = {f.name for c in tree.body if isinstance(c, ast.ClassDef) for f in c.body
                      if isinstance(f, ast.AsyncFunctionDef) and not any(isinstance(n, (ast.Yield, ast.YieldFrom))
                                                                          for n in ast.walk(f))}
        coroutines |= {"call", "next_notification", "open"}
        missing = []
        for n in ast.walk(tree):
            if isinstance(n, ast.Call) and isinstance(n.func, ast.Attribute) and n.func.attr in coroutines:
                base = ast.unparse(n.func.value)
                if base.startswith("self") and id(n) not in awaited:
                    missing.append(f"line {n.lineno}: {ast.unparse(n)[:80]}")
        self.assertEqual(missing, [])


if __name__ == "__main__":
    unittest.main()
