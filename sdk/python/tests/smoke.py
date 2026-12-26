"""End-to-end smoke test against a running Purowser (driven by IT-206).

usage: python3 -I smoke.py <sdk dir> <profile dir> <fixtures base url>
"""

import sys
import time

sys.path.insert(0, sys.argv[1])
from purowser import Browser, PurowserError  # noqa: E402

profile, base = sys.argv[2], sys.argv[3]

with Browser(agent="py-smoke", profile=profile) as browser:
    assert browser.agent == "py-smoke"
    page = browser.open(base + "/keys")
    assert page.title == "Keys", page.title
    query = page.find("textbox", "Query")
    assert query.editable
    assert page.find("button", "Under").state["obscured"] is True
    act = page.type(query, "py ✓", submit=True)
    assert act.trusted
    assert "submitted py ✓" in page.read()
    assert page.read(markdown=True).startswith("# Keys")
    shot = page.screenshot()
    assert shot[:2] == b"\xff\xd8" and shot.media_type == "image/jpeg" and shot.width > 100
    tall = browser.open(base + "/whole")
    whole = tall.screenshot(full=True)
    tall.close()
    assert whole.height > 2 * shot.height and whole.cut is None, (whole.height, shot.height, whole.cut)
    # The elements are a list with the rest of the answer on it; a picture says what it is one of.
    seen = page.view()
    assert isinstance(seen, list) and seen.viewport[0] > 100 and not seen.truncated, seen.answer
    assert (shot.state, shot.viewport) == (seen.state, seen.viewport)
    assert [n.name for n in page.view(find="query", peek=True)] == ["Query"]
    assert page.view(budget_bytes=200).truncated

    try:
        page.click(99999)
        raise AssertionError("expected ref_not_found")
    except PurowserError as e:
        assert e.kind == "ref_not_found", e

    events = browser.events(since=0, page=page)
    assert any(e["kind"] == "page.load" for e in events), events

    # A script: the same steps, run inside the browser in one call.
    ran = browser.run_script(
        "const p = await browser.open(args.base + '/keys');"
        "await p.type(await p.find('textbox', 'Query'), 'scripted');"
        "await p.press('Enter'); await p.waitFor('submitted scripted');"
        "log('done'); result(await p.title()); await p.close();",
        args={"base": base},
    )
    assert ran["result"] == "Keys" and ran["logs"] == ["done"], ran
    try:
        browser.run_script("assert(false, 'nope')")
        raise AssertionError("expected script_failed")
    except PurowserError as e:
        assert e.kind == "script_failed" and e.data.get("line") == 1, (e, e.data)

    # Pushed events: calls keep working while they arrive on the same connection.
    sub = browser.subscribe(kinds=["page."])
    pushed_page = browser.open(base + "/page?title=Pushed")
    seen = []
    for e in browser.stream(timeout=5):
        assert e["subscription"] == sub, e
        if e["page"] == pushed_page.id:
            seen.append(e["kind"])
        if "page.load" in seen:
            break
    assert "page.load" in seen, seen
    browser.unsubscribe(sub)
    pushed_page.close()

    # A form as one action: typed text, two picks (the city list appears after the country), a checkbox.
    form = browser.open(base + "/apply")
    act = form.fill_form([("[name=name]", "Alex Doe"), ("[name=country]", {"label": "Germany"}),
                          ("[name=city]", {"label": "Berlin"}), ("[name=terms]", True)])
    assert act.settled_ms is not None
    assert form.find("textbox", "Full name").value == "Alex Doe"
    assert form.find("combobox", "City").value == "Berlin"
    assert form.find("checkbox", "I agree to the terms").state.get("checked") is True
    try:
        form.fill_form({"[name=nothing]": "x"})
        raise AssertionError("expected an error for a missing field")
    except PurowserError as e:
        assert e.data.get("field") == 0 and e.data.get("filled") == 0, (e, e.data)
    form.close()

    d = browser.open(base + "/dialogs")
    # A button whose name says it confirms something is held first: looked at, then pressed with its key.
    button = d.find("button", "confirm", exact=True)
    try:
        d.click(button)
        raise AssertionError("expected the click to be held")
    except PurowserError as held:
        assert held.kind == "needs_confirmation" and "confirm" in held.data["preview"], (held, held.data)
        act = d.click(button, confirm=held.data["confirm"])
    assert act.dialogs == ["confirm: sure?"], act.dialogs
    d.dialog(accept=False)
    # The page resumes after the answer; its title change lands a moment later.
    deadline = time.time() + 3
    while d.title != "confirm:false" and time.time() < deadline:
        time.sleep(0.05)
    assert d.title == "confirm:false", d.title
    d.close()
    page.close()
    assert browser.pages() == []

print("python smoke ok")
