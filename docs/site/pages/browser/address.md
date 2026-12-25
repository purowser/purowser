---
title: Address field and search
description: "One field takes you to an address, searches the web, and finds what you had open."
icon: find
---
Press <kbd>⌘ L</kbd> to go to the field, type, and press <kbd>↩</kbd>.

## What it does with what you type

| You type | Purowser |
|---|---|
| `example.com`, `localhost:3000` | opens that address |
| words, or anything with a space in it | searches with Google |
| `?` and then a word | searches, even when the word looks like an address |
| `view-source:` and an address | shows the page's source |
| `purowser://history` | opens one of the [browser's own pages](#the-browsers-own-pages) |

An address that starts with `javascript:` is never run from here.

## What it suggests

The list under the field shows, in this order:

1. what <kbd>↩</kbd> does with your text: the address it opens, or a search for it;
2. a tab of this window that matches (**Switch to Tab**);
3. bookmarks, then pages from your history;
4. search suggestions from Google.

<kbd>↑</kbd> and <kbd>↓</kbd> move through it, <kbd>↩</kbd> opens a row, and <kbd>esc</kbd> closes the list.

Search suggestions send what you type to Google as you type it. An address is never sent. To turn them off, choose **Purowser → Show Search Suggestions**.

## The lock before the address

It says whether the connection is secure. Press it for the site's certificate, its permissions, its stored data and what agents may do there: see [Permissions of a site](sites.md).

## Find on a page

Press <kbd>⌘ F</kbd>. The bar counts the matches as you type and marks them all. <kbd>↩</kbd> goes to the next one, <kbd>⇧ ↩</kbd> to the one before, and <kbd>esc</kbd> closes the bar.

<kbd>⌘ E</kbd> looks for the text you selected.

## The browser's own pages

They open from the menus, or from the field:

| Address | What it is |
|---|---|
| `purowser://settings` | [Settings](settings.md) |
| `purowser://history` | [History](bookmarks-history.md#history) |
| `purowser://bookmarks` | [Bookmarks](bookmarks-history.md#bookmarks) |
| `purowser://passwords` | [Passwords](passwords.md) |
| `purowser://workflows` | [the workflows your agents saved](../agents/workflows.md#the-workflows-page) |
| `purowser://journal` | [what your agents did](../agents/journal.md) |
| `purowser://usage` | [what the browser uses](usage.md) |
| `purowser://about` | the version, the engine and your profile |
| `purowser://play` | [a small game](#when-there-is-no-connection) |

Web pages can't open them, and agents can't open, read or act on them.

## When there is no connection

In place of the page you get a game: a cat that runs through space. The page you asked for is offered again as soon as the connection is back.

| Key | What it does |
|---|---|
| <kbd>space</kbd> or <kbd>↑</kbd> | jumps. Hold it to go higher, press again in the air to pounce |
| <kbd>P</kbd> | pauses |
| <kbd>C</kbd> | changes the look: color, or black and white |
