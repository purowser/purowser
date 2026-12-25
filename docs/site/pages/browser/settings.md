---
title: Settings
description: "Every row of the Settings page. A change applies at once, except the language."
icon: rules
---
Open them with **Purowser → Settings…** or <kbd>⌘ ,</kbd>.

![The Settings page, with the rows for appearance, tabs and language.](../img/settings-light.webp){ data-look="24 26.5 50.5 28.5" }

## Appearance

| Row | What it does |
|---|---|
| Light or dark | **System**, **Light** or **Dark**, for the window and for your pages |
| Accent color | the loading rings, buttons and selections the browser draws |
| Window tint | a light wash of color over the window's frame |
| Translucent window frame | the frame takes color from what is behind it. Off unless you turn it on |

## Tabs

| Row | What it does |
|---|---|
| Where the tabs are | **Top**, **Left** or **Right** |
| Collapse the side column | leaves only the icons |
| Tab row and toolbar | **Compact** or **Roomy**, with the tabs on top |

## Language

| Row | What it does |
|---|---|
| Purowser's language | English, Spanish, Turkish or one you added, or the Mac's. Takes effect when Purowser opens again: restart it to see your choice |

It changes Purowser's own words. Web pages keep the Mac's language, and so do the few texts macOS adds.

### Add a language

Your agent can translate Purowser into any other language.

1. Choose **Add Language…** at the end of the list.
2. Write which language you want, in letters and spaces only.
3. Press **Copy for Your Agent** and paste it to an agent that can write files on this Mac.
4. Quit Purowser and open it again. The language is in the list.

The language is a file in `~/Library/Application Support/Purowser/languages`, named in plain letters: `brazilian_portuguese.lang` for Brazilian Portuguese. A built-in language can't be replaced. A text your file doesn't have, or that lost a placeholder such as `{name}`, is shown in English.

After an update of Purowser a few texts may be in English again. The Settings page says how many, and which name to write in **Add Language…** so that your agent adds them to the file you have.

To have a language built in, use **Suggest It on GitHub** below the list.

## Typing

| Row | What it does |
|---|---|
| Correct and replace text as you type | corrects spelling, and uses your text replacements, smart quotes and dashes, as the Mac's Keyboard settings say |

It is off unless you turn it on: what you type stays as you typed it. An agent's typing is never changed.

## Passwords

| Row | What it does |
|---|---|
| Saved passwords | opens the [Passwords](passwords.md) page |
| Share saved passwords with agents | agents can sign in with them on sites you allow. Purowser types them, and agents never see them. Off unless you turn it on |
| Fill saved passwords in private windows | off unless you turn it on |

## Import from Another Browser

Bookmarks and history of the other browsers on this Mac, each with an **Import** button. **Undo Import** takes away what was added. See [Install](install.md#bring-your-bookmarks-and-history).

## When an agent asks

What Purowser does when an agent asks for one of these: **Ask Me**, **Allow** or **Refuse**. Agents can't change it. Each row is explained on [Approvals](../agents/approvals.md).

## Agent journal

| Row | What it does |
|---|---|
| Delete a journal after | **7 days**, **30 days**, **90 days**, **1 year** or **Never**, counted from the last thing the agent did. 30 days unless you change it |

A shorter time holds for every journal, and Purowser asks first when some would be deleted at once. A longer one holds from then on: a journal that already has a date keeps it. One you [keep](../agents/journal.md#keep-it-or-delete-it) stays whatever you choose here.

## Experiments

| Row | What it does |
|---|---|
| Keep runaway scripts from filling memory | a script that calls itself without a pause is given one, so the page can still be drawn and closed. For pages opened from now on. On unless you turn it off |
| Zoom pages with a trackpad pinch | a very large page may follow your fingers in steps. **View → Actual Size** takes a page back to its size |

## Switches in the Purowser menu

| Entry | What it does |
|---|---|
| **Allow Agent Control** | lets agents connect. Turning it off drops every agent that is connected |
| **Let Agents Use the Mac Clipboard** | without it an agent can't paste what you copied |
| **Decrypt HTTPS Traffic** | shows what is inside your browser's encrypted requests: see [Network traffic](../agents/network.md) |
| **Put Unused Tabs to Sleep Automatically** | see [Memory and usage](usage.md#when-memory-runs-short) |
| **Show Search Suggestions** | see [Address field](address.md#what-it-suggests) |
