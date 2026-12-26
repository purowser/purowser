---
title: Memory and usage
description: "What Purowser uses on your Mac, and what it does when memory runs short."
icon: gauge
---
## See what it uses

**Purowser → Usage** shows memory, processor and disk activity, read once a second while the page is in front. Under them it says where it goes: the app, the pages, the network, the graphics and the helpers.

It also shows the space Purowser takes on disk: your profile, website data, caches and the app.

For one tab, rest the pointer on it.

## When memory runs short

Your tabs never sleep because of time or number. They sleep only for memory:

| What happens | What Purowser does |
|---|---|
| its pages use more than 40 % of the Mac's memory, or macOS warns | agents' idle tabs sleep, and a bar offers to put to sleep those of yours you haven't opened for 30 minutes |
| macOS says memory is critically short | tabs sleep without a question, the least harmful first, and the bar says how many |

In the bar, **Put to Sleep** does it once, **Always** does it from now on without asking, and **Not Now** holds the question back for an hour. **Purowser → Put Unused Tabs to Sleep Automatically** is the same as **Always**.

A tab never sleeps while it plays something, loads, or uses the camera or the microphone. A pinned tab of yours never does, nor one that holds text you typed and haven't sent.

An agent's tab can sleep with text in it. It loads again, and what was typed there is lost. So of the agents' tabs, those an agent did something in go later than those it only read.

## When one page uses too much

A page that takes a quarter of the Mac's memory is stopped, so the Mac stays usable. For an agent's tab that its agent is working in, the limit is 40 %.

- Before that, a bar tells you which tab keeps growing.
- After it, the page says **This page used too much memory**, and you can load it again.

**Settings → Experiments → Keep runaway scripts from filling memory** catches the most common cause: a script that calls itself without a pause.

## When a page hangs

A bar says that the page isn't responding. **Wait** gives it more time. **Restart Page** ends it and loads it again.
