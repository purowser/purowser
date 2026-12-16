"""The client for ``asyncio``: ``AsyncBrowser`` and ``AsyncPage``, the same methods as ``Browser`` and ``Page``,
awaited.

    import asyncio
    from purowser import AsyncBrowser

    async def main():
        async with await AsyncBrowser.connect(agent="my-bot") as browser:
            a, b = await asyncio.gather(browser.open("https://example.com"), browser.open("https://example.org"))
            print(await a.title(), await b.title())

    asyncio.run(main())

Each call runs on one of the browser's own worker threads over its one connection, which carries calls side by side: awaiting several
at once (``asyncio.gather``) overlaps them in the browser as they would from threads.
"""

from __future__ import annotations

import asyncio
import concurrent.futures
import functools
from typing import Any, AsyncIterator

from . import Browser, Page

_DONE = object()


def _unwrap(value: Any) -> Any:
    if isinstance(value, AsyncPage):
        return value.sync
    if isinstance(value, AsyncBrowser):
        return value.sync
    return value


def _wrap(value: Any, browser: "AsyncBrowser") -> Any:
    if isinstance(value, Page):
        return AsyncPage(value, browser)
    if isinstance(value, list) and value and all(isinstance(v, Page) for v in value):
        return [AsyncPage(v, browser) for v in value]
    return value


async def _run(browser: Any, fn: Any, *args: Any, **kwargs: Any) -> Any:
    """``fn`` on the browser's own threads: long waits (``stream``, ``ask_help``) never hold up the program's other
    ``asyncio.to_thread`` work, nor it theirs."""
    loop = asyncio.get_running_loop()
    return await loop.run_in_executor(browser._pool, functools.partial(fn, *args, **kwargs))


async def _iterate(iterator, browser: "AsyncBrowser") -> AsyncIterator[Any]:
    while True:
        item = await _run(browser, next, iterator, _DONE)
        if item is _DONE:
            return
        yield _wrap(item, browser)


class _Async:
    """Awaitable versions of a sync object's methods; its plain attributes as they are."""

    _ITERATORS = ("stream", "watch")

    def __init__(self, sync: Any, browser: Any) -> None:
        self.sync = sync
        self._browser = browser

    def __getattr__(self, name: str) -> Any:
        attr = getattr(self.sync, name)
        if not callable(attr):
            return attr
        browser: Any = self._browser if self._browser is not None else self
        if name in self._ITERATORS:
            @functools.wraps(attr)
            def iterate(*args: Any, **kwargs: Any) -> AsyncIterator[Any]:
                it = attr(*[_unwrap(a) for a in args], **{k: _unwrap(v) for k, v in kwargs.items()})
                return _iterate(it, browser)
            return iterate

        @functools.wraps(attr)
        async def call(*args: Any, **kwargs: Any) -> Any:
            result = await _run(browser, attr, *[_unwrap(a) for a in args],
                                **{k: _unwrap(v) for k, v in kwargs.items()})
            return _wrap(result, browser)
        return call


class AsyncBrowser(_Async):
    """``Browser`` for ``asyncio``. Make one with ``await AsyncBrowser.connect(...)`` (the arguments of ``Browser``)."""

    def __init__(self, browser: Browser, workers: int = 32) -> None:
        super().__init__(browser, None)
        # Its own threads: as many calls as these can wait on at once (a call waiting on the browser holds one).
        self._pool = concurrent.futures.ThreadPoolExecutor(workers, thread_name_prefix="purowser")

    @classmethod
    async def connect(cls, *args: Any, workers: int = 32, **kwargs: Any) -> "AsyncBrowser":
        return cls(await asyncio.to_thread(Browser, *args, **kwargs), workers)

    @property
    def agent(self) -> str:
        return self.sync.agent

    async def close(self) -> None:
        await asyncio.to_thread(self.sync.close)
        self._pool.shutdown(wait=False)

    async def __aenter__(self) -> "AsyncBrowser":
        return self

    async def __aexit__(self, *exc: Any) -> None:
        await self.close()


class AsyncPage(_Async):
    """``Page`` for ``asyncio``."""

    def __init__(self, page: Page, browser: AsyncBrowser) -> None:
        super().__init__(page, browser)

    @property
    def id(self) -> str:
        return self.sync.id

    @property
    def browser(self) -> AsyncBrowser:
        return self._browser

    def __repr__(self) -> str:
        return f"AsyncPage({self.sync.id!r})"
