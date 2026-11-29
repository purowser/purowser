"""The conformance scenario (crates/pw-stress/conformance/scenario.json) through the Python SDK.

Usage: conformance.py <sdk dir> <profile> <base url> <scenario.json>
"""

import json
import sys

sys.path.insert(0, sys.argv[1])

import purowser  # noqa: E402


def main() -> None:
    profile, base, scenario = sys.argv[2], sys.argv[3], sys.argv[4]
    with open(scenario) as f:
        steps = json.load(f)["steps"]
    browser = purowser.Browser(agent="conformance-python", profile=profile)
    page = None
    for step in steps:
        op = step["op"]
        if op == "open":
            page = browser.open(base + step["path"])
        elif op == "type":
            node = page.find(role=step["role"], name=step["name"])
            page.type(node, step["text"], clear=step.get("clear", False))
        elif op == "press":
            page.press(step["key"])
        elif op == "wait":
            page.wait_for_text(step["text"])
        elif op == "read_contains":
            assert step["text"] in page.read(), page.read()
        elif op == "close":
            page.close()
        else:
            raise SystemExit(f"unknown step {op}")
    print("conformance ok")


main()
