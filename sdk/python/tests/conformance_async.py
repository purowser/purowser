"""The conformance scenario through the async client, then what only it does: calls at once, pushed events.

Usage: conformance_async.py <sdk dir> <profile> <base url> <scenario.json>   (run with -W error)
"""

import asyncio
import json
import sys

sys.path.insert(0, sys.argv[1])

import purowser  # noqa: E402


async def main() -> None:
    profile, base, scenario = sys.argv[2], sys.argv[3], sys.argv[4]
    with open(scenario) as f:
        steps = json.load(f)["steps"]
    async with purowser.AsyncBrowser(agent="conformance-python-async", profile=profile) as browser:
        page = None
        for step in steps:
            op = step["op"]
            if op == "open":
                page = await browser.open(base + step["path"])
            elif op == "type":
                node = await page.find(role=step["role"], name=step["name"])
                await page.type(node, step["text"], clear=step.get("clear", False))
            elif op == "press":
                await page.press(step["key"])
            elif op == "wait":
                await page.wait_for_text(step["text"])
            elif op == "read_contains":
                text = await page.read()
                assert step["text"] in text, text
            elif op == "close":
                await page.close()
            else:
                raise SystemExit(f"unknown step {op}")

        # Two pages opened at once, and the events of a subscription pushed while they load.
        await browser.subscribe(kinds=["page."])
        first = steps[0]["path"]
        a, b = await asyncio.gather(browser.open(base + first), browser.open(base + first))
        assert isinstance(a, purowser.AsyncPage) and isinstance(b, purowser.AsyncPage) and a.id != b.id, (a, b)
        assert await a.url() == await b.url(), "both pages show the same address"
        kinds = []
        async for event in browser.stream(timeout=5):
            kinds.append(event.get("kind"))
            if len(kinds) >= 2:
                break
        assert kinds and all(k.startswith("page.") for k in kinds), kinds
        await asyncio.gather(a.close(), b.close())
    print("conformance ok")


asyncio.run(main())
