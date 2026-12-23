---
title: Watch and take over
description: "Agents work in the background and never take your keyboard or your focus. Open one of their tabs and you're watching."
icon: eye
---
## Watch

An agent's tab has a purple bar before its name. Open it, and the bar above the page says who is working and what it did last. The page is read-only until you take over.

![An agent's tab. The bar says that claude is working in this tab and clicked Add to cart, with the buttons Stop and Take Over.](../img/agent-watched-light.webp){ data-look="0.7 12.1 98.6 5.4" }

The eye in the bar shows [what the agent sees](inspector.md) of the page.

## Take over

Press **Take Over** and the page is yours: click, type, scroll. The agent is paused, and the bar says so.

![The same tab after Take Over. The bar says: You have control. claude is paused.](../img/agent-taken-over-light.webp){ data-look="0.7 12.1 98.6 5.4" }

| Button | What it does |
|---|---|
| **Give Back to Agent**{ data-at="84.1 12.7 14.5 4.3" } | hands the tab over again |
| **Stop**{ data-at="75.5 12.7 8.8 4.3" } | closes the tab, and with it what the agent did there |

## When an agent asks for help

An agent can ask you to do what only you can: a security check, a sign-in, a choice. A bar tells you, wherever you are, with its reason. **Go to Tab** takes you there. Take over, do it, and give the tab back.

## When an agent asks for your tab

An agent never sees your tabs by itself. It can ask for the one you are looking at. You answer in the bar, and **Revoke** ends it early.

| What it asks for | What it gets |
|---|---|
| a copy | a tab of its own, with the same page and history, signed in as yours is. Yours isn't touched |
| to work in your tab | that one tab, until the time is up or you revoke it. It works there while you look at another tab, and it can't close it |

What Purowser does when an agent asks is [your setting](approvals.md).

You can also offer a copy yourself: right-click a tab and choose **Share a Copy with** the agent.

## What it never takes

Nothing an agent does takes your keyboard, your pointer or your screen. A page in its tab that asks for full screen doesn't cover yours, and its keys never reach the window you are typing in.
