# Tests from sessions

What an agent or a person did in Purowser can become a test that does it again.

## From an agent's page: `journal.export`
```python
code = browser.call("journal.export", {"page": page.id, "format": "pytest", "name": "signup",
                                        "inputs": {"user": "alice", "plan": "Pro"}})["code"]
```
- `format`: `js`, a program for `script.run` / `pw script` (`args` overrides parameters); or `pytest`, a test that uses the Python SDK's `purowser_session` fixture.
- **Elements** are found again by role, name and link, inside the post or list item they were in, with an exact name first. Never by refs, which don't survive a reload.
- **Typed text** is never in the journal (G2-07). Values that equal one of `inputs` become those parameters, with those values as defaults. Other typed text becomes a parameter with no value, given when the test runs (`args` in JS, `PW_PARAM_<NAME>` for pytest); the notes list them.
- **The end** is checked: the page's main heading, as it showed when exporting.

## From a person: recording
In the browser window, choose **File → Record Actions in This Tab**, do the task, and choose the item again to stop. Then **File → Export Recording as Test…** saves a test: a `.py` name gives pytest, `.js` a script.
- Clicks, typing, choices and checkboxes are recorded, with the element described as above.
- What you typed becomes a parameter with that value as its default. A password field's value is never recorded: it is a parameter to give when the test runs.
- Only the tab you recorded, and only while recording. The recorder runs in Purowser's own content world, so the page can't see it.

## Running pytest tests
```sh
pip install -e sdk/python     # or: PYTHONPATH=sdk/python
PUROWSER_APP=/Applications/Purowser.app pytest test_signup.py
```
`purowser_session` starts a headless Purowser on a temporary profile for each test and deletes it afterwards. `purowser.host.Headless` does the same outside pytest. `purowser.pytest_plugin.assert_text(page, text)` checks text on a page.

## Not yet
- Rust output (after the Rust SDK).
- Navigations typed into the address bar while recording: the test starts from the recorded page and follows clicks.
