---
title: Tests from sessions
description: "What an agent or a person did in Purowser can become a test that does it again."
icon: flask
---
## From an agent's page

```python
code = browser.call("journal.export", {
    "page": page.id, "format": "pytest", "name": "signup",
    "inputs": {"user": "alice", "plan": "Pro"},
})["code"]
```

`format` is one of two:

- `pytest`: a test that uses the Python SDK's `purowser_session` fixture;
- `js`: a program for `script.run` or `pw script`. `args` sets its parameters.

What is in the test:

- **Elements** are found by role, name and link, inside the post or list item they were in, and an exact name wins. Refs aren't used, since they don't survive a reload.
- **Typed text** that equals one of `inputs` becomes that parameter, with your value as its default.
- **Other typed text** is never in the journal. It becomes a parameter without a value, to give when the test runs: `args` in JavaScript, `PW_PARAM_<NAME>` for pytest. The notes list them.
- **The end** is checked: the page's main heading, as it was when you exported.

## From what you did

1. Choose **File → Record Actions in This Tab**.
2. Do the task: clicks, typing, choices and boxes are recorded.
3. Choose the same entry again to stop. Nothing on the screen says that a tab is recorded, so do it right after the task.
4. Choose **File → Export Recording as Test…**. A name that ends in `.py` gives a pytest test, `.js` a script.

What you typed becomes a parameter, with your text as its default. A password is never recorded: it is a parameter to give when the test runs.

Only that tab is recorded, and only until you stop. The page can't see the recorder.

## Run it

```sh
pip install purowser pytest
PUROWSER_APP=/Applications/Purowser.app pytest test_signup.py
```

For each test, `purowser_session` starts a Purowser without a window, on a temporary profile, and deletes the profile afterwards. Outside pytest, `purowser.host.Headless` does the same. `purowser.pytest_plugin.assert_text(page, text)` checks for text on a page.

## Not there yet

- A test in Rust.
- Addresses you type while recording. The test starts from the page you recorded on, and follows clicks.
