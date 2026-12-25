---
title: Workflow steps
description: "The steps a workflow can have, what each takes, and when it ends the run."
icon: list
---
A workflow is a list of steps. Each has a `kind` and the fields below.

## Templates

Text fields are templates:

| You write | It becomes |
|---|---|
| `{name}` | a parameter, or a value an earlier step stored |
| `{name.field}` | a field of it |
| `{name.0.field}` | a field of a list's first item |

Saving checks every one. JSON in a request's body isn't taken for a template. A step's `into` can't have the name of a parameter, since it would replace it.

## Pages

`open`
:   Opens `url` in a new tab. Later steps act on that tab.

`navigate`
:   Loads `url` in the same tab.

`wait`
:   Waits until `text` is on the page: 10 seconds, or `timeout_ms`. If it never comes, the run diverges.

`read`
:   Stores the page's text in `into`. With `markdown: true`, as Markdown with its links.

    With a `url`, it reads another page in a tab of its own and closes it again: a mailbox while signing up, for example. The workflow's tab stays where it is. A second `open` would move the whole workflow to the new tab.

## Elements

### `find`

Finds an element by its role, and stores it: `{into.ref}`, `{into.name}` and `{into.url}`. If it isn't there within 3 seconds, the run diverges.

| Field | What it does |
|---|---|
| `into` | the name to store it under |
| `role` | the role, such as `button` or `link` |
| `name` | a part of its name. A name that is exactly this wins over one that only contains it: "Post" before "Schedule post" |
| `exact` | allows only the exact name |
| `url_contains` | a part of the link's address |
| `within` | looks only inside an `article` or `listitem` that an earlier `find` stored: a post found by its text, then its own Repost button |
| `under` | the heading over it, or a part of that: the "Name" under "Billing" |
| `nth` | which one of those that are left, counted from 1. The first unless you say |
| `scroll` | how many times it may scroll to look further. None unless you say |

### `act`

Acts on an element that `find` stored.

| Field | What it does |
|---|---|
| `action` | `click`, `dblclick`, `hover`, `focus`, `type`, `press`, `check`, `uncheck` or `select` |
| `target` | the name `find` stored it under. A `press` can do without: its key goes where the page's keys go |
| `text` | for `type` the text, for `select` the option's label |
| `key` | for `press` the key |
| `clear` | for `type`: replaces what is in the field |
| `side_effect` | says that this step changes something outside the page: it posts, buys or sends. The run [asks first](workflows.md#what-keeps-a-run-safe) |

!!! tip "Check after each submit"
    After a click or a key that submits a form, add a `wait` for text the next page shows. A refused form (a name that is taken, a wrong code) then diverges right there, with the page's own message in the reason.

## Data

### `extract`

Stores the page's data in `into`, each kind as its own field, such as `{into.jsonld}`.

| Field | What it does |
|---|---|
| `kinds` | which of `tables`, `lists`, `forms`, `jsonld`, `meta` and `images`. All but images unless you say |
| `max_items` | how many items of each kind: 50 unless you say, 500 at most |

### `data`

Sends the page's own JSON request and keeps what it answers, without reading the page.

| Field | What it does |
|---|---|
| `into` | the name to store the items under |
| `url`, `method`, `headers`, `body` | the request. `GET` unless you say |
| `read` | your word that a request with another method only reads: see [below](#what-data-may-send) |
| `list` | where the items are in the answer, such as `data.items`. Without it, the answer itself: a list, or one object as the one item |
| `fields` | which fields of each item to keep, and where each is. Items without them are skipped. If no item has them, the run diverges. Without `fields`, items are kept whole |
| `deep` | looks for the fields in every object inside an entry, and takes each such object as an item. A feed's entry may hold one post, a thread, or a quoted one. Identical items are kept once |
| `cursor` | how to get the next page: `param` is the parameter to send, `path` where the answer has its value |
| `until` | stops paging once an item's `field` holds the text in `contains` |
| `max_pages` | how many pages at most: 10 unless you say |

### When to use `data`

Prefer it when the page's content came from a JSON request. It takes milliseconds, where a page takes a load and a reading. To find the request, look through `net.list` and `net.get` for the answer that holds what you read on the page.

It doesn't work when:

- the server writes the content into the page, so that no JSON request carries it;
- the request needs a value the page computes anew each time, such as a signature. The site refuses the replay and the run diverges. Read the page instead.

### What `data` may send

`GET` is a read. For anything else:

| Request | As a `data` step |
|---|---|
| a GraphQL `query` | is a read |
| a GraphQL `mutation` or `subscription` | never, even when marked |
| any other method | only with `read: true`: your word that it only reads, as a search API does. `workflow.learn` never sets it for you |
| anything that changes something | is an `act` step with `side_effect` instead |

A `data` step counts as a send when the browser's own rule doesn't take it for a read:

- its method isn't `GET` or `HEAD`, and it is no GraphQL query;
- or its address names an action.

You are then asked at each run, with the request as it goes. **Always for this site** covers the runs after. With no one to ask, the step is refused.

### Credentials

A `data` step carries a credential only as the placeholder that `net.get` shows:

```text
⟦pw:header:https://site:authorization⟧
sid=⟦pw:cookie:site:sid⟧
```

The browser fills it in, for that site only. See [Network traffic](network.md#secrets-come-as-placeholders).

## Values

`pick`
:   Stores in `into` the first item of the list `from` whose `field` holds the text in `contains`, whatever its case. If none does, the run diverges.

`match`
:   Stores in `into` what the regular expression `pattern` matches in the text `from`: its first group, or the whole match. `^` and `$` match at each line. If nothing matches, the run diverges.

`transform`
:   Computes a value with JavaScript kept in the step, and stores it in `into`. It is for merging records, or turning `1:02:03` into seconds.

    - `code` is the body of a function of `inputs`, and returns JSON.
    - The texts in `inputs` are filled in first: `{"data": "{page_data}"}`.
    - It runs alone: no page, no network, no browser, no waiting. It has 1 second and 32 MB.
    - An error it throws ends the run as diverged, with its message.

## Asking, and other workflows

`input`
:   Pauses the run, asks `question`, and stores the answer in `into`. With `choices`, the name of a stored list, the answer is a pick from it, and `show` is the field each choice is shown by.

`run`
:   Runs another of the agent's workflows, named in `workflow`, with `params`, and stores its result in `into`. That one can neither ask nor have side effects.

`result`
:   The run's result, in `value`: a text with templates, or an object or a list whose texts hold them, such as `{"stock": "{stock}", "upc": "{upc}"}`. A template on its own gives the value as it is, not as text.

## No step runs code in the page

The steps run in the [script sandbox](scripts.md), as the agent. The only code a workflow holds is what `transform` computes with, and the optional `expect` that checks a [background run's](background-runs.md#checks) results. Both run where they can reach nothing.
