---
title: See what an agent sees
description: "The Agent Inspector puts a page beside what an agent is given of it: its elements with their numbers, and the text itself."
icon: beside
---
An agent isn't given a picture of a page. It is given a list: the links, buttons and fields, each with a number, under the headings they belong to. The **Agent Inspector** shows you that list beside the page.

![A shop's delivery form in an agent's tab, with a frame around each field and button. Beside it the Agent Inspector lists them with their numbers. Under the page stands what an agent is told about the button Place order, and that you are asked before it is pressed.](../img/inspector-list-light.webp){ data-look="70.6 59 28.7 31.8" }

## Open it

- **View → Developer → Agent Inspector** <kbd>⌥ ⌘ A</kbd>, on any tab
- the eye in the bar of an agent's tab

The page gets smaller to make room, and nothing on it moves. An agent that works there goes on as before. The same keys close it.

## Point at things

| What you do | What happens |
|---|---|
| point at something on the page, or in the list | it lights up in both |
| click it in the list | what an agent is told about it stays under the page |
| press the button with the pointer at the top of the list, then click on the page | the same, for what you click. Where no frame is, you read what is there, and why it isn't in the list |
| hold <kbd>⌥</kbd> | everything an agent can't press or fill in goes dark |

![The same page while the option key is held: all of it has gone dark but its fields, its choices and its button.](../img/inspector-rest-light.webp){ data-look="2.4 45 32.6 25" }

Your page works as usual while the inspector is open: clicks and keys go to it. Only while the button with the pointer is on does a click pick an element instead. A line under the page then says so, and its **Use the Page** button gives the page its clicks back.

An agent's page stays read-only until you [take over](watch.md). Until then a click there always picks, without the button. The bar and the line under the page say so, each with **Take Over**.

## Read the marks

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

![The Text view: each field and button on a line of its own, with its number, its name and what is in it.](../img/inspector-text-light.webp){ data-look="70.8 51.9 28.3 36" }

## Your tab, or an agent's

The inspector opens on the page as it is now, and shows what an agent's first look at it would bring. On **one of your tabs** no agent gets that: opening the inspector shares nothing.

On **an agent's tab** this is called **Live**, and there is a second view beside it. **Last answer** shows what the agent was last told about this page, even if the page has changed since. After a press that is often only what changed. The arrows lead to earlier answers.

## Questions it answers

An agent can't find a button

:   Click the one it can't find. On your own page, turn on the button with the pointer first. If the inspector says **Not in an agent’s list**, the page never said that it is a button. An agent can still see it in a screenshot.

An agent pressed the wrong thing

:   Look at the names and headings around it. Two buttons with the same name under the same heading look the same to an agent.

You were asked about a harmless button

:   Click it in the list. The line with the hand says what made Purowser ask: its name, its address, or the form it sends.

You make websites

:   What the inspector shows is what every agent has to work with. A button with a name, a field with a label and a heading over each part are what an agent goes by.

## What it never shows

Private windows, Purowser's own pages and [sites you blocked for agents](sites.md) aren't looked at. Passwords and card numbers are left out, as they are for an agent. What the inspector finds stays in the browser.
