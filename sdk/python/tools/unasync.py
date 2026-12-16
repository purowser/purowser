"""Writes the synchronous client (``purowser/_sync_api.py``) from the asynchronous one (``purowser/_async_api.py``).

The async code is the one source: the sync code is the same with ``await`` and ``async`` taken out and the names
of the async types replaced by their sync ones. Run it after changing ``_async_api.py``; a test checks the generated
file is current.

    python3 tools/unasync.py
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "purowser" / "_async_api.py"
TARGET = ROOT / "purowser" / "_sync_api.py"

NAMES = {
    "AsyncBrowser": "Browser",
    "AsyncPage": "Page",
    "AsyncTransport": "Transport",
    "AsyncIterator": "Iterator",
    "__aenter__": "__enter__",
    "__aexit__": "__exit__",
    "_sync_property": "property",
}


def _closing(text: str, start: int) -> int:
    """The index of the parenthesis closing the one at ``start`` (strings skipped)."""
    depth, i, quote = 0, start, None
    while i < len(text):
        c = text[i]
        if quote:
            if c == "\\":
                i += 1
            elif text.startswith(quote, i):
                i += len(quote) - 1
                quote = None
        elif c in "\"'":
            quote = text[i:i + 3] if text[i:i + 3] in ('"""', "'''") else c
            i += len(quote) - 1
        elif c == "(":
            depth += 1
        elif c == ")":
            depth -= 1
            if depth == 0:
                return i
        i += 1
    raise ValueError(f"unbalanced parenthesis at {start}")


def unasync(text: str) -> str:
    # `(await x)` → `x` where the parentheses only served the await; a call's own, `f(await x)`, stay.
    at = 0
    while (at := text.find("(await ", at)) >= 0:
        if at > 0 and (text[at - 1].isalnum() or text[at - 1] in "_)]"):
            at += 1
            continue
        end = _closing(text, at)
        text = text[:at] + text[at + len("(await "):end] + text[end + 1:]
    text = text.replace("await ", "")
    text = text.replace("_sync_property = lambda f: f  # a property in the sync client\n", "")
    text = re.sub(r"\basync (def|for|with) ", r"\1 ", text)
    for a, s in NAMES.items():
        text = re.sub(rf"\b{a}\b", s, text)
    head, _, body = text.partition('"""')
    doc, _, rest = body.partition('"""')
    return (f'"""Generated from ``_async_api.py`` by ``tools/unasync.py``: do not edit by hand.\n\n'
            f'The synchronous client: the async client\'s code without ``await``.\n"""{rest}')


def main() -> int:
    fresh = unasync(SOURCE.read_text(encoding="utf-8"))
    if "--check" in sys.argv:
        return 0 if TARGET.read_text(encoding="utf-8") == fresh else 1
    TARGET.write_text(fresh, encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
