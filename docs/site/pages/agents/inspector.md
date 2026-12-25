---
title: See what an agent sees
description: "The Agent Inspector puts a page beside what an agent is given of it, and goes back to each step an agent took there."
icon: beside
---
An agent isn't given a picture of a page. It is given a list: the links, buttons and fields, each with a number, under the headings they belong to. The **Agent Inspector** shows you that list beside the page.

![A shop's delivery form in an agent's tab, with a frame around each field and button. Beside it the Agent Inspector lists them with their numbers. Under the page stands what an agent is told about the button Place order, and that you are asked before it is pressed.](../img/inspector-list-light.webp){ data-look="70.2 52.2 28.7 31.9" }

## Open it

- **View → Developer → Agent Inspector** <kbd>⌥ ⌘ A</kbd>, on any tab
- the eye in the bar of an agent's tab

The page gets smaller to make room, and nothing on it moves. An agent that works there goes on as before. The same keys close it, and so does closing the tab.

At the top of the list you choose what stands beside the page:

| View | What it shows |
|---|---|
| **Steps** | what an agent [did here](#go-back-to-a-step), one line for each step. An agent's tab opens on it |
| **Elements** | the list an agent is given. Your own tabs open on it |
| **Text** | the same list [as the agent reads it](#the-text) |

## Point at things

| What you do | What happens |
|---|---|
| point at something on the page, or in the list | it lights up in both |
| click it in the list | what an agent is told about it stays under the page |
| press the button with the pointer at the top, then click on the page | the same, for what you click. Where no frame is, you read what is there, and why it isn't in the list |
| hold <kbd>⌥</kbd> | everything an agent can't press or fill in goes dark |

![The same page while the option key is held: all of it has gone dark but its fields, its choices and its button.](../img/inspector-rest-light.webp){ data-look="3 39.5 32 31" }

Your page works as usual while the inspector is open: clicks and keys go to it. Only while the button with the pointer is on does a click pick an element instead. A line under the page then says so, and its **Use the Page** button gives the page its clicks back.

An agent's page stays read-only until you [take over](watch.md). Until then a click there always picks, and the button with the pointer stays on. The bar and the line under the page say so, each with **Take Over**.

## Read the marks

Beside **Elements** and **Text**, everything in the list has a frame on the page. Beside **Steps** only what a step was about has one, and what you point at.

| Mark | What it means |
|---|---|
| a frame in color | a link, a button, a field or a choice. The colors are named under the page |
| a hatched frame | **Covered**: something lies over it, so an agent's press is refused |
| a line through the frame | the page has switched it off |
| a hand | a press sends, buys or deletes something, so [you are asked first](sends.md) |
| a dashed gray frame | **Not in the first answer** |
| a purple frame with a name | what that agent touched last. The frame goes after ten seconds, a purple sign in the list stays |

A long page has more elements than one answer holds. The agent gets what is on the screen first. The rest stands at the end of the list, and an agent finds it by searching for its words.

## The text

**Text** shows the answer as the agent reads it, word for word. The line at the top says how long it is, in bytes and in tokens. The tokens are an estimate, because every model counts its own way.

![The Text view: each field and button on a line of its own, with its number, its name and what is in it.](../img/inspector-text-light.webp){ data-look="70.4 44.7 28.2 44" }

## Your tab, or an agent's

The inspector opens on the page as it is now, and shows what an agent's first look at it would bring. On **one of your tabs** no agent gets that: opening the inspector shares nothing.

**Steps** stays empty there until an agent works in that tab. An agent's tab opens on its steps. If you leave them for the elements or the text, the next agent's tab opens on those too.

## Go back to a step

**Steps** lists each thing an agent did there, and the strip under the page has a sign for each. Click one of either, and the page goes back to that moment: its picture, the frames, the list and the text are the ones from then. The agent goes on with its work meanwhile.

A name too long for the list is shortened there. Point at the line for the whole name.

A blue tag at the top of the page says which moment you see, such as **Step 3 of 8: before**. The address field and the agent's bar go on showing how things are now. If the page had another address then, the tag names it.

![A step an agent couldn't take, on the page as it was before it: a cookie notice lies over the button Add to cart. The strip under the page marks the step, and below it stands that the button was covered.](../img/inspector-step-light.webp){ data-look="1 58 68 38" }

You see what came of the step. At a step that didn't work, or that waits for you, you see the page before it, because that is where the reason is. Once you press **Before** or **After** yourself, the other steps open on that side too, until you go back to **Live**.

| What you press | What you see |
|---|---|
| **Before** | the page the agent had when it decided, with a frame around what it went for |
| **After** | what came of it. New elements are marked, and **Text** is the answer the agent got |
| **Elements**, or **Text** | the list or the text of that moment |
| <kbd>←</kbd> <kbd>→</kbd> | the step before, or the one after. The two arrows of the strip do the same |
| **Back to Live**, or <kbd>esc</kbd> | the page as it is now |

Under the page stands what is worth knowing about the step: what lay over a button, what was new afterwards, what you were asked and what you said, and the call itself. What an agent typed is told only as its length.

An agent that takes several steps in a second can be further on before the page was looked at. The step then says that you see the page of another moment, and when that was.

The pictures, the lists and the answers are kept in memory only. They go when the tab is closed, and the oldest ones of a long session go first. Card numbers and codes are drawn as dots in the pictures.

## How long it is kept

What the agent did is also written to its journal, on this Mac: the calls and the addresses, never what it typed. A line under the page says when that journal is deleted, 30 days after the last thing in it. **Keep on this Mac** beside it keeps it until you say otherwise.

A journal is one piece of work: everything the agent did, in all its tabs, until it paused for half an hour or you quit Purowser. For another time than 30 days, or none, see [Settings](../browser/settings.md#agent-journal). **All Journals** opens [the page with all of them](journal.md), also of tabs that are gone. There you can delete one, too.

## Have it done again

In **Steps**, while you are on **Live**, four buttons under the page make something of everything the agent did there:

| Button | What you get |
|---|---|
| **Make a Workflow…** | a [workflow](workflows.md) under a name you choose. You run it on the Workflows page, and fill in what the agent typed or picked |
| **Export as Test…** | a [test](tests.md) in a file: for pytest, or a script if its name ends in `.js` |
| **Copy as Python** | a program with the [Python SDK](../sdks/python.md), on the clipboard |
| **Copy as TypeScript** | the same with the [TypeScript SDK](../sdks/typescript.md) |

What an agent types isn't kept, so those places are left blank, and the line under the buttons says how many there are. It also says when a step couldn't be put in, or when the agent worked in another tab meanwhile.

What the browser held before it was sent is held again: a workflow asks you, a program asks in the terminal, and a test stops there [unless you allow it](tests.md#when-it-sends-something).

## Questions it answers

An agent can't find a button

:   Click the one it can't find. On your own page, turn on the button with the pointer first. If the inspector says **Not in an agent’s list**, the page never said that it is a button. An agent can still see it in a screenshot.

An agent pressed the wrong thing

:   Go to that step, and to **Before**. Look at the names and headings around what it went for: two buttons with the same name under the same heading look the same to an agent.

A press did nothing

:   Go to that step. If something lay over the button, or the page moved it away, it says so.

You were asked about a harmless button

:   Click it in the list. The line with the hand says what made Purowser ask: its name, its address, or the form it sends.

You make websites

:   What the inspector shows is what every agent has to work with. A button with a name, a field with a label and a heading over each part are what an agent goes by.

## What it never shows

Private windows and [sites you blocked for agents](sites.md) aren't looked at. Purowser's own pages, such as Settings, have nothing beside them, because no agent ever gets them. Passwords and card numbers are left out, as they are for an agent. What the inspector finds, and what it keeps of an agent's steps, stays in the browser.
