"""pytest plugin (2.11): the ``purowser_session`` fixture, a headless Purowser on a fresh profile per test, and
assertion helpers. Tests exported with ``journal.export`` (format ``pytest``) use it.

Enabled when the package is installed (``pytest11`` entry point), or with ``pytest -p purowser.pytest_plugin``.
The app comes from ``PUROWSER_APP``.
"""

import pytest

from .host import Headless


@pytest.fixture
def purowser_session():
    with Headless(agent="pytest") as browser:
        yield browser


def assert_text(page, text: str, timeout: float = 10) -> None:
    """Fails unless ``text`` shows on ``page`` within ``timeout`` seconds."""
    try:
        page.wait_for_text(text, timeout=timeout)
    except Exception as e:
        raise AssertionError(f"{text!r} didn't show on the page: {e}") from None
