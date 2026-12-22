---
title: Security
description: "Agents work signed in as you. These are the rules that hold them to what you allow, and what is out of Purowser's reach."
icon: shield
---
## Who is who

| Who | What they are |
|---|---|
| You | the person at the windows |
| Agents | programs that connect to the browser: an MCP client, a program with an SDK, `pw` |
| Paw | the assistant in the window. An agent like the others, under a name the browser keeps for it |
| Web pages | what sites run in your tabs and in the agents' |

Agents connect to a socket that only your macOS account can open.

**An agent is known by its name.** The first program that uses a name in a profile claims it with a secret, and from then on only that secret opens it. If an agent gets `forbidden` with its own name, another program claimed the name: give yours another one, with `--agent`.

## Your tabs and theirs

- **Every tab has an owner.** An agent sees and acts on its own tabs only. It can't list yours, close one, or read your history and bookmarks.
- **Your tab, only with your yes.** It can ask for a copy of the tab you look at, or to work in it for a limited time. You can take that back at any moment. See [Watch and take over](watch.md#when-an-agent-asks-for-your-tab).
- **Its keys stay in its tabs.** A key the page doesn't use is dropped. It never reaches the window you are typing in.
- **Your screen stays yours.** A page in an agent's tab that asks for full screen doesn't get your display.
- **The browser's own pages are closed to agents**: settings, history, bookmarks, passwords and the others. Web pages can't open them, frame them or ask them anything either.

## Sign-ins and secrets

- **An agent never sees a saved password.** It asks the browser to type one, on a page of that site only, and only if you allowed it. See [Saved sign-ins](sign-ins.md).
- **Saved passwords are sealed** with a key in your macOS Keychain. The profile's files never hold them in plain text.
- **Secrets in traffic come as placeholders**, usable only for the same site. See [Network traffic](network.md#secrets-come-as-placeholders).
- **Card and one-time code fields are refused** to agents, unless you set that to allow. The agent hands them to you. Paw never types into them at all.
- **What you type there isn't shown back**: not in the text an agent reads, and in its picture only as dots. A card number is masked in the request that carries it too, by its digits alone, so also in a payment provider's frame.
- **Checks are never solved.** A CAPTCHA or a one-time code [goes to someone who can answer it](checks.md).

## What agents may do on a site

- **Your rule for the site comes first**: allow, ask, read only or block. Every call passes one check in the browser, from scripts, workflows, network requests and Paw alike. See [Rules for a site](sites.md).
- **A step that sends is held** until the agent has seen what would go. Then you see it, and say yes. See [Before an agent sends](sends.md).
- **Some answers are always yours**: a page's own "are you sure?", and a site's question about the camera, the microphone or notifications.
- **Your files**: one from outside the agent's own folder goes to a site only after you saw the agent, the site and the file.
- **What an agent may ask of you** is a setting: ask, allow or refuse. Agents can't change it. See [Approvals](approvals.md).

## What agents share with you

The tabs of one profile share its sign-ins: a site sees the same account in an agent's tab as in yours. A tab's owner decides who drives it. It doesn't keep cookies apart.

For accounts or agents that must be kept apart, use [another profile](../reference/options.md#profile) or a [headless session](sessions.md).

An agent reads only its own journal and events, and the traffic of its own tabs, and of a tab of yours while you lend it. Taking the profile's site data elsewhere asks you first, and the data goes out encrypted.

## Code an agent runs

- **A script** runs in a process of its own, in a macOS sandbox that denies by default. It reaches the browser only through the agent's calls, so every check holds for it.
- **What the browser runs in a page** for an agent runs apart from the page's own scripts, out of their reach. [Observe mode](network.md#observe-mode), off by default, is the exception.

## When nobody can answer

A browser nobody watches has no one to ask. Each question has a fixed answer there, and most are no. The list is on [Approvals](approvals.md#when-no-one-can-answer).

## The app itself

- **It sends no usage data.** A test runs it on local pages and checks that nothing in it reaches the internet.
- **An update installs only when it is signed** with the update key, its code signature matches your copy, and you agree.

## What it can't protect against

A program that runs as your macOS user, outside a sandbox, can read the profile's files: the history, the journal, the engine's cookies. It can also connect to the browser as any agent can.

Run agents you don't trust in a sandbox that keeps them out of `~/Library` and away from the socket.

## Why it is this way

Each rule has a record in the repository that says what was weighed: [design decisions](https://github.com/purowser/purowser/tree/main/docs/decisions).

To report a hole, please don't open a public issue. Use **Report a vulnerability** on the repository's [security page](https://github.com/purowser/purowser/security): only the maintainers see it.
