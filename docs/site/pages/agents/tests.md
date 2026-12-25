---
title: Tests and programs
description: "What an agent or a person did in Purowser can become code that does it again: a test, or a program in Python or TypeScript."
icon: flask
---
## From an agent's page

In the [Agent Inspector](inspector.md#have-it-done-again), **Export as Test…**, **Copy as Python** and **Copy as TypeScript** give you the code of what an agent did on the page. An agent, or your own program, asks for it with `journal.export`:

```python
code = browser.call("journal.export", {
    "page": page.id, "format": "pytest", "name": "signup",
    "inputs": {"user": "alice", "plan": "Pro"},
})["code"]
```

| `format` | What you get | Where it runs |
|---|---|---|
| `python` | a program with the [Python SDK](../sdks/python.md) | in your Purowser, as an agent |
| `typescript` | a program with the [TypeScript SDK](../sdks/typescript.md) | in your Purowser, as an agent |
| `pytest` | a test that uses the Python SDK's `purowser_session` fixture | in a Purowser of its own, without a window |
| `js` | a script for `script.run` or `pw script` | on the browser you send it to |

It starts at the address where the agent began on the page, and does every action again:

- **Elements** are found by role and name, and waited for. Where several have the same name, the item they are in, the heading over them and their number tell them apart. Refs aren't used, since they don't survive a reload.
- **Typed text** that equals one of `inputs` becomes that parameter, with your value as its default.
- **Other typed text** is never in the journal. It becomes an empty parameter, for you to fill in: at the top of a program, in `PW_PARAM_<NAME>` for pytest, in `args` for a script. The notes list them.
- **Secrets** aren't in it either. A program asks for them the way the agent did: with a saved sign-in, or by letting you type them into the page. A test and a script take them as parameters.
- **The end** is checked: the page's main heading, as it was when you exported.
- **What it can't do** is a comment at its place, and in the notes: a drag, a file chosen or pasted, a page's dialog, and whatever you did by hand while you had the tab.

What was done in other tabs isn't in it. The notes name them.

### When it sends something

What the browser [held before it went](sends.md) is held again:

| `format` | What happens |
|---|---|
| `python`, `typescript` | prints what would go out, and asks in the terminal |
| `js` | stops, unless `args` has `confirm_sends: true` |
| `pytest` | stops before its first step, unless it runs with `PUROWSER_APPROVAL=sends=allow`: in a browser without a window no one can be asked |

## From what you did

1. Choose **File → Record Actions in This Tab**.
2. Do the task: clicks, typing, choices and boxes are recorded.
3. Choose the same entry again to stop. It has a tick while the tab you are looking at is being recorded.
4. Choose **File → Export Recording as Test…**. A name that ends in `.py` gives a pytest test, `.js` a script.

What you typed becomes a parameter, with your text as its default. A password is never recorded: it is a parameter to give when the test runs.

Only that tab is recorded, and only until you stop. The page can't see the recorder.

## Run it

=== "A test"

    ```sh
    pip install purowser pytest
    pytest test_signup.py
    ```

    For each test, `purowser_session` starts a Purowser without a window, on a temporary profile, and deletes the profile afterwards. Outside pytest, `purowser.host.Headless` does the same. `purowser.pytest_plugin.assert_text(page, text)` checks for text on a page.

=== "A Python program"

    ```sh
    pip install purowser
    python signup.py
    ```

    Purowser has to be open, with **Purowser → Allow Agent Control** on.

=== "A TypeScript program"

    ```sh
    npm install purowser
    node signup.mts
    ```

    Node 22.18 or later runs it as it is. Purowser has to be open, with **Purowser → Allow Agent Control** on.

## Not there yet

- A test in Rust.
- Addresses you type while recording. The test starts from the page you recorded on, and follows clicks.
