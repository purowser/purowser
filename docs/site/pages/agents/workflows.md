---
title: Learned workflows
description: "The first time, an agent works a task out. A workflow keeps the way it found, so the next run goes straight there, and stops where the site has changed."
icon: loop
---
## The loop

1. **Find.** Before a task, the agent lists its workflows for the page's address (`workflow.list`, MCP `workflows`).
2. **Run.** It runs the one that fits, with its parameters (`workflow.run`, MCP `run_workflow`).
3. **Learn.** After it worked something out by hand, it asks for a draft (`workflow.learn`, MCP `learn_workflow`), checks it, and saves it (`workflow.save`, MCP `save_workflow`).

Workflows belong to the agent that saved them, like its notes. Another agent can't list, read or run them.

## How a run ends

| It ends | What it means | What the agent does |
|---|---|---|
| `done` | here is the `result` | uses it |
| `needs_input` | the run asks a `question` | calls `workflow.run` again, with the answer and with `resume` set to the `state` it got. For a choice, the answer is the index into `choices` |
| `diverged` | the site no longer matches. The run stopped at `step`, with a `reason`, and nothing after it ran | does that part by hand, then repairs the workflow |

### Repair one

1. Do the step that failed by hand, on the run's page.
2. Call `workflow.learn` with `base` set to the workflow's name. It keeps the steps before the one that diverged, and puts what you did in its place.
3. Save it. That is a new version.

A version that diverges three times in a row is set aside. Runs then use the newest earlier version that isn't. `workflow.list` shows both, as `set_aside` and `version_in_use`.

### When a step already sent something

If a run diverges after a step with a side effect, `side_effects_done` lists those steps. What they did exists: an account, a post. Don't run the workflow again. Finish by hand from `step`.

## What a draft holds

`workflow.learn` writes down two things: what the agent did on the page, and where the data came from.

### The actions

Each thing done to an element becomes two steps: a `find` of it, by its role and name, and an `act` on it. Where others on the page have the same name, the heading over it and its number tell them apart.

- **Typed text.** Pass what you typed as `inputs`. Text that equals one of them becomes its parameter, also where it is in a name: the product you searched for, in the link you clicked.
- **Text that matches none** was yours to decide: a reply, a code. It becomes an `input` step, so each run asks for it and never replays yours.
- **A field you filled anew** keeps the last text. Text you typed on after it is a step of its own.
- **What the browser held** [as sending something](sends.md) is marked as a side effect. Where nothing was, the last click is.
- **Counts are dropped from names.** "0 reposts. Repost" becomes "Repost".

The journal never holds typed text. The browser keeps a keyed digest of it, in memory only, and so can tell which input went where.

### Elements inside a post

An element inside a post becomes two finds: the post, by the input its text holds, and then the element within it. An input that is part of the page's address, such as a profile's name, doesn't single out a post, so it isn't used for this.

If none of your inputs names the post, choosing it was your decision. The draft then asks for it ("Which article?"), once for all you did in that post, and finds it by the answer.

An element that no other post has is found by itself, and so is a field in a list.

### The data

If the page's content came from its own JSON request, the draft gets a `data` step that fetches it directly. Otherwise it gets a `read` step. A task done with actions is drafted as those actions, and its data request only gets a note.

On a busy page, pass `examples`: values you read and used, such as the post's text and the number in its link. They settle which response and which list hold the data. Fields in your examples' item are kept, and fields of other kinds of entries are dropped.

### What isn't in it

- Steps on other tabs. The notes name those tabs.
- What no step does: a drag, a file chosen or pasted, a secret. The notes name each.
- What only you know: the choice you made, when to stop paging, the clicks after it. Add it before you save.

A page opened at an address that another of your workflows returned starts with a `run` of that workflow.

## Check it before you save

The answer has two lists to read:

- `steps`: one line per step, such as `3. click post [side effect: asks first]`;
- `changes`: when a workflow of that name exists, the steps removed (`-`) and added (`+`).

Its notes say what was found and what to look at. Saving refuses:

- an input's own value written in as a constant, where `{match}` was meant;
- a value the session knows to be secret;
- a reference that names neither a parameter nor an earlier step's result.

It also answers `warnings`: clicks that nothing checks afterwards, a second `open`, and parameters no step uses.

## Example

Find a person's post, then press **Post**. The parameters are `user` and `match`.

```json
{
  "name": "quote-post",
  "scope": {"origin": "feed.example"},
  "params": ["user", "match"],
  "steps": [
    {"kind": "open", "url": "https://feed.example/{user}"},
    {"kind": "wait", "text": "loaded"},
    {"kind": "data", "into": "posts",
     "url": "https://feed.example/api/{user}",
     "headers": [{"name": "Authorization",
                  "value": "⟦pw:header:https://feed.example:authorization⟧"}],
     "list": "items", "fields": {"id": "id", "text": "text"},
     "cursor": {"param": "cursor", "path": "next"},
     "until": {"field": "text", "contains": "{match}"}},
    {"kind": "input", "into": "post",
     "question": "Which post?", "choices": "posts", "show": "text"},
    {"kind": "find", "into": "link",
     "role": "link", "url_contains": "/status/{post.id}", "scroll": 3},
    {"kind": "find", "into": "button", "role": "button", "name": "Post"},
    {"kind": "act", "action": "click", "target": "button", "side_effect": true},
    {"kind": "result", "value": "{post.id}"}
  ]
}
```

To take the first match without asking, put this in place of the `input` step:

```json
{"kind": "pick", "into": "post", "from": "posts",
 "field": "text", "contains": "{match}"}
```

Every step is on [Workflow steps](workflow-steps.md).

## What keeps a run safe

- **It never guesses.** Each step checks what it expects: the text, the element, the answer's status, its list and its fields. Anything else ends the run as `diverged`.
- **It asks before it sends.** A step marked `side_effect` stops the run with `needs_input`. It goes on only with `allow_side_effects`, and then [your own setting](sends.md) still counts.
- **It never sends twice.** A retried or resumed run doesn't repeat a step that already ran.
- **It stays on its site.** A page that ended up on another site ends the run before a step reads or acts there. More on this [below](#one-site-per-run).
- **It holds no secrets.** A credential is a placeholder, and the browser fills it in for that site only.
- **It acts only on the agent's own tabs.** A tab you took over, or closed, stops the run before it acts.

### One site per run

The run's tab is pinned to the site where the workflow opened it, after the redirects. The same site means the same scheme, and the same host or one inside the other. `www.` doesn't count: `shop.example.com` to `example.com` stays on the site.

A click that left, a redirect, or a page that moved while the run was paused all count as leaving. To go to another site on purpose, use a `navigate` step.

## Where the data comes from

Learning needs to see what the page requested.

- **Reading it takes your yes.** The [setting](approvals.md) is `network-contents`, and `bodies` must be on. In a headless session both are. Decrypting your traffic isn't needed: sites go on talking to WebKit itself.
- **On a site that isn't decrypted**, `workflow.learn` loads the agent's tab once more and reads its traffic from inside the browser.
- **What came after the load**, such as a search sent by a press, is there if the agent watched the page while it did the task (`net.watch`).

Later runs send the request from the workflow's own page (`net.fetch`), so the site sees the browser and its cookies. Where the page isn't allowed to send it, it goes through the browser's proxy (`net.send`).

After a restart, the browser no longer knows the page's cookies and tokens. The run loads the page once to learn them again. This needs an `open` step before the `data` step.

## The Workflows page

**Purowser → Workflows…** lists what your agents have saved, the site you came from first. You can run one yourself, and [make one of what an agent just did](inspector.md#have-it-done-again).

![The Workflows page: the list on the left, and one workflow with its input, the Run button and its result.](../img/workflows-light.webp){ data-look="9.6 21.4 80 52.5" }

1. Choose a workflow. The page says what it does, its steps, and how often it ran.
2. Fill in its inputs, if it has any.
3. Press **Run**. The result shows on the page, with **Copy**.

It runs as the agent that saved it, in that agent's tabs. If a step changes something outside the page, the browser asks you before it goes. If the site no longer matches, the page says at which step it stopped, and why.

To delete one, open the [panel of its site](../browser/sites.md#workflows-agents-learned-here).
