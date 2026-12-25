---
title: Look up what agents did
description: "The Agent Journal lists every piece of work your agents did, step by step, and what they asked you or sent."
icon: beside
---
Purowser writes down what every agent does in your browser. The **Agent Journal** is where you read it: today's work, last week's, and that of tabs closed long ago.

![The Agent Journal. On the left the pieces of work, each with its site, its agent and its steps. On the right one of them: 18 steps, something sent once, asked twice. Its steps stand below, one under the other.](../img/journal-light.webp){ data-look="36 27 55 72" }

## Open it

- **Purowser → Agent Journal…**, or the same entry under the three dots at the end of the toolbar
- `purowser://journal` in the address field
- **All Journals** under a page whose steps you are looking at in the [Agent Inspector](inspector.md#go-back-to-a-step)

Only you can open it. Agents and web pages can't.

## Find a piece of work

Each row is one piece of work: what one agent did, in all its tabs, until it paused for half an hour or you quit Purowser. The latest is at the top.

| You want | Do this |
|---|---|
| what you were asked | **Asked You**. The hand in a row says how often |
| what can't be taken back | **Sent**: something was sent, bought or deleted |
| what went wrong | **Failed** |
| what you put aside | **Kept** |
| one agent's work | choose it from **All agents** |
| a site, a button, an address | type it into the search field |

## Read the steps

Click a row and its steps stand beside it, under the address they were made on. Click a step for the rest: the element, the address, what you were asked and answered, why it failed, what came of it, how long it took, and the call itself.

![Two steps opened. The agent wanted to click Place order and you said no. Then it asked again, you said yes, and the click led to the page of thanks.](../img/journal-step-light.webp){ data-look="36 43 55 46" }

What an agent typed isn't in the journal, only how long it was. There are no pictures of pages either. While a tab is open the Agent Inspector still has them: **Show Its Tab** takes you there.

An agent can also send a request to a site without pressing anything. That is a step as well, unless it only read something.

## Keep it, or delete it

A journal is deleted 30 days after the last thing in it. You see how long is left above the steps.

| What you press | What happens |
|---|---|
| **Keep on this Mac** | it stays until you say otherwise |
| **Delete…** | this one goes now, after a question |
| **Clear Journal…** | everything from the last hour, from today, or all of it. The ones you keep stay, unless you tick **Also the journals you keep** |

For another time than 30 days, see [Settings](../browser/settings.md#agent-journal). What an agent changed on a site stays as it is, whatever you delete here.

## Have it done again

The four buttons are [the ones of the Agent Inspector](inspector.md#have-it-done-again): a workflow, a test, a program in Python or in TypeScript. They also work when the tab is gone. If the agent worked in several tabs, choose which one's steps you want first.

## From the command line

An agent reads its own journal with [`pw journal`](../sdks/cli.md#what-happened), or with `journal.query` in the [protocol](../reference/protocol.md). It gets its own entries only.
