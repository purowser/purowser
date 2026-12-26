---
title: Background runs
description: "An agent that did two items by hand can hand the other hundred to the browser. An experiment, off until you turn it on."
icon: layers
---
The browser runs one workflow for every item, a few tabs at a time, while the agent goes on with what needs judgment. It decides nothing itself: it runs what the agent set up.

These are also called *speculative workflows*. The workflow is a draft, made on the spot from what the agent just did. It is tried first on the items the agent did itself, and stopped if it doesn't hold.

## Turn it on

| From | How |
|---|---|
| MCP | `purowser-mcp --speculative-workflows` |
| Command line | `pw --speculative-workflows workflow-spawn`, `workflow-status`, `workflow-cancel`, `workflow-resume` |
| Headless sessions | `purowserd --speculative-workflows`: for every connection to its sessions |
| Your browser | the app takes the same flag |
| The protocol | `features: ["speculative_workflows"]` in `hello` |

!!! note "Not in Paw yet"
    [Paw](../paw/meet-paw.md), the built-in assistant, can't start background runs for now, with the flag or without it: there is no way yet to ask you before such a run sends or buys something. Paw can learn and run ordinary [workflows](workflows.md) in Agent mode.

Without it, nothing tells a client that this exists. The MCP server doesn't list the tools, `pw` doesn't know the commands, and the four methods answer `unsupported`.

## Start one

`workflow.spawn` takes three things:

- **the workflow:** a draft `spec`, checked as `workflow.save` checks it but not saved, or the `name` of a saved one;
- **the `items` left:** each one's parameters;
- **the items `done` by hand,** with what the agent got for each.

A draft needs two done items. So does a saved workflow, until one of its runs has gone to the end. After that it needs none.

It answers a `run` id at once.

## How it earns trust

1. **The items the agent did** run first, all together. What the agent got must be in their results.
2. **One new item** runs next, alone.
3. **The rest** follow, a few tabs at a time.

If the first two don't hold, the workflow itself is wrong. The run ends as `diverged` and can't be resumed. Fix the workflow and start again.

### What to hand over for a done item

Give the values that define it: a name, a price. Leave out what changes on every visit, such as a time, a counter or a session id. Those would never match.

Every value you gave must be there: an object's fields, a list's entries, a text inside the run's text. Whitespace doesn't count. Values joined with `|`, a tab or a line break must each be there as whole words, in that order. Extra fields and extra text are fine.

## Checks

Before an item counts as done, it passes two checks.

**The browser's.** The result isn't empty, and it has every field the run's first result had, each one filled.

**Yours, if you wrote any.** `expect` is plain JavaScript in the workflow, and is saved with it:

```js
expect(/\$\d+\.\d\d/.test(res.result), "skip", "no price in dollars");
expect(res.steps.every((s) => s.status === 200), "pause");
```

`res` holds the item's `result`, its `params`, and `steps`: each page or data request it made, with `kind`, `url`, `status` and `title`. The first check that fails decides:

| Action | What happens |
|---|---|
| `skip` | the item is handed back to the agent (`skipped`) |
| `pause` | the run waits for the agent (`needs_input`) |
| `cancel` | the run stops |

The checks can only look. They see `res`, which is frozen, and `expect`, and nothing else: no browser, no requests, no files, no waiting. Code that doesn't compile is refused at the start. A check that throws, or takes longer than a second, pauses the run.

## Follow it

`workflow.status` gives the state, and the items with their results.

- `cursor`, from an earlier answer: only the items that changed since.
- `wait_ms`, up to 60 seconds: waits until the run stops running. One call covers the whole run.

SDK clients also get an event when a run ends `done`, `diverged`, `failed` or `needs_input`. A run goes on if the agent disconnects, and is kept for a week.

| State | What it means |
|---|---|
| `running` | it is going |
| `paused` | agent control was turned off |
| `needs_input` | a check paused it, or the site refused |
| `done`, `cancelled` | it is over |
| `diverged` | an item didn't match. No new items start, the finished ones stay, and that item's tab stays open for a look |
| `failed` | an item couldn't be done |
| `interrupted` | the browser stopped while it ran |

**`workflow.resume`** goes on with a run that is paused, needs input, was interrupted, or stopped at an item. That item is then `skipped`, and the agent does it by hand. After an interruption, the item that was running runs again. That is safe, because runs only read.

**`workflow.cancel`** stops the run and closes every tab it opened.

## It only reads

A run is refused before it starts if one of its steps, or a step of a workflow it runs:

- is `act` or `input`;
- sends anything but `GET`, `HEAD` or a GraphQL query;
- reaches an address that usually changes something: `like`, `delete`, `checkout`, `logout`.

The list of such addresses is a guess, since a `GET` can change something too. While the run goes, the browser checks all of this again before each call goes out, including addresses it read from a page.

The workflows it runs are the ones checked at the start. Saving one again later doesn't change the run. And a background run never touches a saved workflow's counts or results.

**One site.** Every address built from the items must be on one site. A step that would go elsewhere is stopped before it goes out, and the item diverges.

## It goes easy on the site

| Limit | Value |
|---|---|
| tabs an agent's runs share | 3 |
| requests to one origin at once, all runs of all agents together | 6 |
| after that | one every 300 ms |

A short list never waits. The agent may ask for fewer tabs (`tabs`) or more time (`interval_ms`, up to 10 seconds), never the other way. The tabs load no images, fonts or media, so an item is one request to the site.

An agent's own [scripts](scripts.md#calls-side-by-side) share the same tabs and turns.

### When a site refuses

An answer of 429 or 503 means it was asked too fast. That origin is then asked half as fast, with no burst, until ten minutes after the last refusal. Each further refusal halves it again, down to a sixteenth.

| What was refused | What the run does |
|---|---|
| a page, or a request the page made itself (`refused` in the page's answer) | asks again at most twice, after the wait the site named (`Retry-After`, at most 10 seconds, 1 second when it says nothing). Still refused, it ends as `needs_input` |
| a data request of the run, with 503 | sends it again at most twice |
| a data request of the run, with 429 | ends as `needs_input` |
| anything with another 4xx or 5xx, or a page whose title says it is an error | the item diverges |

A refused page is never an item's result: it shows an empty list, or an error of its own.

## With MCP

| Tool | What it does |
|---|---|
| `spawn_workflow` | starts a run, from a draft of just `params` and `steps`. With `wait`, its answer is the results |
| `background_run` | the state and the results (`wait`, `cursor`), and `action: cancel` or `resume` |

- **Items from a page.** `items_from` names a list page. Its links that look like the two done items' addresses become the items, in the page's order, without those two. The answer says how many, the pattern, and the first and last one, since other links on the page may have that shape too.
- **Name and scope** are labels here. A name is made valid, and a missing scope is the items' site.
- **Word of the end.** Once a run stops, the agent's next answer has one more line: `background run <id> done: 20/20 done; background_run shows the results`. It says so once.
- **Short results.** Past 8 KB, `background_run` cuts the texts and says so. End a workflow with the values you need, not with a page's text.
- **A hint, never a start.** When an agent opens a second page of one kind, such as `…/item/7` after `…/item/6` or `?id=3` after `?id=2`, its answer says once that more of them could go to a background run.

Both tools are listed from the start. A tool list that changes in the middle of a task makes the model's provider bill the whole conversation again.
