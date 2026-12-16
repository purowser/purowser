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


if __name__ == "__main__":
    unittest.main()
