# Learned workflows

An agent's first run of a task can be slow: it looks around, scrolls, reads, chooses. A **workflow** keeps what it worked out as a step list. The next run uses the workflow instead of searching again, and stops by itself where the site has changed (decisions D-34..D-38; evidence).

## The loop

1. **Find.** Before a task, `workflow.list` with the page's URL (MCP `workflows`) shows the agent's workflows that apply there.
2. **Run.** `workflow.run` with the parameters (MCP `run_workflow`). It ends one of three ways:
   - `done`: here is the `result`;
   - `needs_input`: answer the `question` (for a choice, the index into `choices`) and call `workflow.run` again with `resume` set to the returned `state`;
   - `diverged`: the site no longer matches. The run stopped at `step` with a `reason`; nothing after it ran. Do that part by hand on the run's page, then repair it: `workflow.learn` with `base` set to the workflow's name keeps its steps before the one that diverged and puts what you did in its place. Saved, that is a new version. A version that diverges 3 times in a row is set aside: runs use the newest earlier version that isn't (`workflow.list` shows `set_aside` and `version_in_use`).
3. **Learn.** After working something out step by step, `workflow.learn` (MCP `learn_workflow`) drafts a workflow from the page:
   - **What you did on the page,** from the journal: each click, typed text, chosen option and checked box becomes a `find` of its element (by the role, name and link your `view` gave it) and an `act`. Pass the values you typed as `inputs`; typed text that equals one becomes its parameter. The journal never holds typed text: the browser keeps only a keyed digest of it in memory, so it can tell which input went where. Text that matches no input was yours to decide (a reply you wrote, a code you found): it becomes an `input` step, so each run asks for it instead of replaying yours (D-36). A retyped field keeps the last text. The last click is marked as a side effect.
   - **Then the data:** if the page's content came from its own JSON request, a `data` step that fetches it directly; otherwise a `read` step.

   Steps on other tabs aren't in the draft; the notes name those tabs. More of what the draft does:
   - An element inside a post becomes "find the post by the input its text holds, then the element within it". Inputs in the page's URL (a profile's handle) don't single out a post, so they aren't used for this. A post none of your inputs names was your choice: the draft asks for it with an `input` step ("Which article?") and finds the post by the answer.
   - Counts are dropped from names: "0 reposts. Repost" becomes "Repost".
   - A page opened at a URL that one of your workflows returned starts with `run` of that workflow.
   - A task done with actions is drafted as those actions; the page's data request only gets a note.
   - **Review before saving.** The result has `steps`, the draft as one line per step (`3. click post [side effect: asks first]`), and, when a workflow of that name is saved, `changes`: the steps removed (`-`) and added (`+`).
   - Saving refuses an input's learned value written in as a constant (the learned post's text where `{match}` was meant). Its notes say what it found and what to check. Add what only you know (the choice you made, when to stop paging, the clicks after it) and save it with `workflow.save` (MCP `save_workflow`). Learning reads the page's network contents from the engine: `net.config` `contents` (on in headless sessions; in the user's browser it asks them) and `bodies`. Decryption isn't needed: sites keep talking to WebKit itself.
   - **Examples.** Pass `examples`: values you read and used, such as the post's text and the number in its link. On a busy page they settle which response and which list hold the data (a trends panel can match more of the page than the posts do). Fields in the examples' item are kept; fields of other kinds of entries are dropped.
   - **HTTPS without decryption.** For HTTPS the proxy doesn't decrypt (off by default; HSTS hosts never), `workflow.learn` reloads the agent's tab once and reads its traffic from the engine (D-40); what the page requested after its load (a search sent on a press) is there too if the agent watched the page while doing the task (`net.watch`, D-47). Runs send the data request from the workflow's page through the engine (`net.fetch`: WebKit's own TLS and the site's cookies, so sites see the browser), and through the proxy (`net.send`) when the page can't send it (CORS, CSP). After a restart they reload the page once to learn its tokens again (`net.capture`).

## Steps
Text fields are templates: `{name}` is a parameter or a value an earlier step stored, `{name.field}` a field of it, `{name.0.field}` a field of a list's first item. Saving checks every reference: one that names neither a parameter nor an earlier step's `into` is refused (JSON in a request body isn't taken for one).

| Step | Does |
|---|---|
| `open {url}` | Opens a new tab of the agent; later steps act on it |
| `navigate {url}` | Loads a URL in that tab |
| `wait {text, timeout_ms}` | Waits until the text is on the page; otherwise diverges |
| `find {into, role, name, exact, url_contains, within, scroll}` | Finds an element by role and part of its name and/or its link URL, scrolling up to `scroll` times; stores `{into.ref, into.name, into.url}`; otherwise diverges. A name that is exactly the one asked for wins over names that only contain it ("Post" before "Schedule post"); `exact` allows only that. `within` looks only inside an item (an `article` or `listitem`) an earlier `find` stored: a post found by its text, then its Repost button |
| `act {action, target, text, key, clear, side_effect}` | `click` / `type` / `press` / `check` / `select` (`text` = the option's label) on an element `find` stored |
| `read {into, markdown, url}` | Stores the page's text. With `url`, another page's, read in a tab of its own and closed afterwards: the workflow's tab stays where it is (a mailbox while signing up). A second `open` would move the workflow to the new tab |
| `data {into, url, headers, list, fields, deep, cursor, until, …}` | Fetches the page's own JSON request through the session (`net.send`) instead of reading the page; keeps `fields` of each item at `list` (no `list`: the answer itself, a list, or one object as the one item, as an oEmbed answer is); follows `cursor` until `until` matches. With `deep`, the fields are relative to an object nested in an entry, and every such object is an item: a feed entry may hold one post, a thread of them, or a quoted one. Identical items are kept once |
| `pick {into, from, field, contains}` | Stores the first item of the list `from` whose `field` contains the text (ignoring case); otherwise diverges |
| `match {into, from, pattern}` | Stores what a regular expression matches in a text variable (its first group, or the whole match): a code in an email. `^` and `$` match at each line. No match: diverges |
| `extract {into, kinds, max_items}` | Stores the page's data as the extract tool gives it: `kinds` among `tables`, `lists`, `forms`, `jsonld`, `meta`, `images` (default all but images), each its own field (`{into.jsonld}`) |
| `transform {into, inputs, code}` | Computes a value with JavaScript kept in the step: `code` is the body of a function of `inputs` (an object whose texts are filled first, `{"data": "{page_data}"}`) that returns JSON: merge records, turn `1:02:03` into seconds or a count into a number, a missing field into null. It runs alone in a runtime of its own: no page, network or browser, synchronous, at most 1 s and 32 MB. A throw diverges the run with its message |
| `input {into, question, choices, show}` | Pauses and asks the caller; with `choices`, a pick from a list |
| `run {workflow, params, into}` | Runs another of the agent's workflows and stores its result: `x-find-post` gives the link a quote opens. The workflow run can neither ask nor have side effects |
| `result {value}` | The run's result: a text with `{var}` references (a lone `{var}` gives the variable as it is), or an object or list whose texts hold them (`{"stock": "{stock}", "upc": "{upc}"}`) |

No step runs code; the steps run in the script sandbox as the agent. The one piece of code a workflow holds is its optional `expect`: checks of a spawned run's results, in a context that can only look (see below). A step's `into` can't be named like a parameter (it would replace it).

## Rules that keep it safe
- **Never a guess.** Each step checks what it expects: the text, the element, the response's status, list and fields. Anything else ends the run as `diverged`.
- **Side effects ask first.** An `act` step marked `side_effect` (posting, buying, sending) stops the run with `needs_input`; it goes on only with `allow_side_effects`. A retried or resumed run doesn't repeat a step that already ran.
- **Check after each submit.** After a click or key press that submits a form, add a `wait` for text the next page shows. Then a refused form (a taken name, a wrong code) diverges right there, with the page's own message in the reason, instead of going on. `workflow.save` lists in `warnings` the clicks that nothing checks, a second `open` (it moves the workflow to another tab), and parameters no step uses.
- **Only where it was put.** The run's tab is pinned to the site where the workflow opened or navigated it, after the redirects; the state carries it (`origin`). The same site means the same scheme and the same host or one inside the other (`www.` aside): shop.example.com to example.com stays. A page that went to another site (a click that left, a redirect, a page moved while the run was paused) ends the run as `diverged` before a step reads or acts there. To go to another site on purpose, use a `navigate` step. A tab the user took over, or closed, stops the run before it acts. A run acts only on the agent's own tabs.
- **Diverging after a side effect.** When a run diverges after a side-effect step ran, `side_effects_done` lists those steps: what they did exists (an account, a post). Don't run the workflow again; finish by hand from `step`.
- **No secrets in a workflow.** A `data` step carries credentials only as the placeholders `net.get` shows (`⟦pw:header:https://site:authorization⟧`, `sid=⟦pw:cookie:site:sid⟧`). The browser fills them in for that site only (D-39). Saving a workflow that holds a value the session knows to be secret is refused.
- **Private.** Workflows belong to the agent that saved them (like its notes). Another agent can't list, read or run them.
- **Reads only through `data`.** GET is a read. A GraphQL request is classified by its operation: a `query` reads; a `mutation` or `subscription` is never a `data` step, even marked. Any other method saves only with `read: true`, your word that it only reads (a search API); `workflow.learn` never sets it for you. Anything that changes state is an `act` step with `side_effect`. A `data` step that isn't a read by the browser's own rule (another method than GET or HEAD, unless a GraphQL query; an address that names an action) is a send: at each run the user is asked their `sends` answer, with the request as it goes ("Always for this site" covers the runs after; unattended, with the answer on ask, the step is refused).

## Speculative workflows: handing the rest to a background run
An agent doing the same steps again for item 2 of N can hand the remaining items to the browser, and go on with the parts that need judgment. It is a deterministic engine under the agent's control, not a second agent: it runs what the agent set up and decides nothing new itself.

"Speculative": the workflow is an unproven draft, made on the spot from what the agent just did. It is tried on the agent's own items first, and stopped when it doesn't hold. (Nothing to do with a browser loading pages ahead of time.)

- **Off unless turned on.** Without it, no client is told these methods or tools exist. It is turned on where an agent's access starts, with `--speculative-workflows`:
  - `purowser-mcp --speculative-workflows`: `spawn_workflow` and `background_run` are listed with the core tools, and the server asks the browser for the feature. Without the flag the server doesn't list them, doesn't know them by name, and suggests nothing.
  - `pw --speculative-workflows workflow-spawn | workflow-status | workflow-cancel | workflow-resume`: without the flag these aren't commands.
  - `purowserd --speculative-workflows`: every connection to its sessions has the feature. The browser itself takes the flag the same way.
  - Over the protocol, a client asks in `hello`: `features: ["speculative_workflows"]`. A connection that didn't ask gets `unsupported` for `workflow.spawn`, `workflow.status`, `workflow.cancel` and `workflow.resume`, and `hello` doesn't list them.

- **Spawn.** `workflow.spawn` takes:
  - a draft `spec` (checked as `workflow.save` checks it, but not saved) or a saved workflow's `name`;
  - the remaining `items` (each one's parameters);
  - the items the agent already did by hand, with what it got (`done`). A draft needs two of them. So does a saved workflow until one of its runs went to the end; after that it needs none.

  It answers a `run` id at once.
- **Trust before scale.** The `done` items run first (together: each is the same check), and what the agent got must be in their results: every value it gave (an object's fields, a list's entries, a text inside the run's text, whitespace aside; values joined with `|`, a tab or a line break, each in the run's text as whole words and in order). Extra fields or text are fine, since an agent rarely copies all of a page. Hand over the values that define the item (a name, a price), not ones that change on every visit (a time, a counter, a session id): those would never match. A value that isn't there stops the run (`diverged`, naming it) before the rest start. Next comes one item nobody has done, alone. Only then do the rest go, a few tabs at a time.
- **Checks of each result.** Before an item counts as done:
  - **The browser's floor**, whatever the agent wrote: the result isn't empty, and has every field the run's first result had (the agent's own, else the first item done), each one filled.
  - **The agent's expectations:** an optional `expect` in the workflow, plain JavaScript, saved with it:

    ```js
    expect(/\$\d+\.\d\d/.test(res.result), "skip", "no price in dollars");
    expect(res.steps.every((s) => s.status === 200), "pause");
    ```

    `res` is the item's `result`, its `params`, and `steps`: each page or data request it made (`kind`, `url`, `status`, `title`). The first check that fails takes its action: `skip` hands the item back (`skipped`), `pause` waits for the caller (`needs_input`), `cancel` stops the run. A check that throws, or runs past 1 s, pauses the run.
  - **They only look.** They run in a context of their own with nothing but `res` (frozen) and `expect`: no browser, no requests, no files, no waiting. A source that doesn't compile is refused at spawn.
  - On a checking item (the agent's own, or the first unseen) any failure diverges: the workflow itself is wrong, and the run doesn't resume.
- **Its progress.** `workflow.status` gives the run's state and its items, results included. With a `cursor` from an earlier answer it gives only the items that changed since. With `wait_ms` (up to 60 s) it waits for the run to stop running: one call covers the whole run, not one per item. SDK clients also get an event when the run ends `done`, `diverged`, `failed` or `needs_input`.
- **States:** `running`, `paused` (agent control turned off), `needs_input`, `done`, `diverged`, `failed`, `cancelled`, `interrupted`. An item can also be `skipped`: handed back to the agent.
  - **An item that doesn't match** diverges. No new items start, the finished ones stay, and its tab stays open for a look.
  - **`workflow.resume`** goes on with a run that is paused, needs input, was interrupted, or diverged or failed at an item. A diverged or failed item is then `skipped`: the agent does that one by hand. A run whose first checking items didn't hold (the agent's own, or the first unseen one) doesn't go on, because the workflow itself is wrong: fix it and spawn again.
  - **`workflow.cancel`** stops the run and closes every tab it opened.
  - **`interrupted`** means the browser stopped while the run went. `workflow.resume` goes on; an item that was running then runs again, which is safe because runs only read.
  - **The agent disconnecting** doesn't stop a run.
- **Read only (v1).** A spawned run is refused before it starts if a step, or a step of a workflow it runs (`run`):
  - is `act` or `input`;
  - sends anything but GET, HEAD or a GraphQL query;
  - reaches an address that usually changes something (`like`, `delete`, `checkout`, `logout`…), a `read` step's address included.

  The address list is a heuristic, since a GET can change state too: a spawned run is meant to read, and known side effects are refused. While it runs, the browser checks again before each call goes out: no action on a page, no request but GET, HEAD or a GraphQL query, no side-effect address (one read from a page included). The workflows it runs are the ones checked at spawn; saving one again later doesn't change the run.
- **One site.** Every address the steps build from the items' parameters must be on one site. While it runs, a navigation or data request elsewhere (an address read from a page) is stopped before it goes out, and the item diverges.
- **Load on the site.** An agent's spawned runs share 3 tabs. To one origin, spawned runs (any run of any agent, together) may send a burst of 6 requests at once, and one more every 300 ms: a short list isn't made to wait, a long one averages one request per 300 ms. This covers the runs' own navigations and data requests. Their tabs are light: read for their text, they load no images, fonts or media, so an item is one request to the site, not several. The agent may ask for fewer tabs (`tabs`) or more time (`interval_ms`, up to 10 s), never the other way. An agent's own scripts share the same tabs and turns for their navigations ([scripting](scripting.md)).
- **A site that refuses** (a 429 or 503 answer, for a page or for a data request the page makes itself) was asked too fast. From then on its origin is taken half as fast (and again half on a later refusal, down to a sixteenth), with no burst, for ten minutes after the last refusal. The pace never goes above the one above.
- **What a site answers** (spawned runs; `workflow.run` goes on as before). A page's own HTTP status comes with `page.open` and `page.list` (`status`, and `retry_after_s` with a 429 or 503).
  - **429 or 503, or a page whose own data request got one** (`refused` in the page's answer: the page then shows "unknown", an empty list, an error of its own): the page is asked for again at most twice, each time after the wait the site asked (`Retry-After`, at most 10 s; 1 s when it says nothing) and at the slower pace. Still refused, the run waits for its caller (`needs_input`). A refused page is never an item's result.
  - **A data request of the run itself** (`net.send`) answered 503 is sent again at most twice; answered 429, the run waits for its caller.
  - **Another 4xx or 5xx,** or a page whose title says it is an error page ("Not found", "404"…): the item diverges.
- **Kept a week** in the profile (`workflow-batches.json`).
- A spawned run never touches a saved workflow's run counts, divergences or results.
- **Through MCP** (a server started with `--speculative-workflows`): `spawn_workflow` and `background_run`, listed from the start with the core tools. A tool list that changes in the middle of a task makes the model's provider bill the whole conversation again, so these aren't turned on when first needed. `spawn_workflow` takes a draft of just `params` and `steps` (its name and scope are labels: a name is made valid, a missing scope is the items' site); with `wait` its answer is the run's results (a short list), without it the agent goes on. `items_from`: a list page, whose links like the two done items' URLs become the items, in the page's order, the two left out, from that page only; the answer gives the count, the template and the first and last, since links of that shape elsewhere on the page come too. `background_run` gives the state and results (`wait`, `cursor`, `action: cancel | resume`). MCP clients don't hand events to the model, so the server adds one line to the agent's next answer once a run it spawned stopped: `background run <id> done: 20/20 done; background_run shows the results`. It says it once, and not at all when the agent already saw the end through `background_run`. Every item's result comes back to the agent, so a workflow should end with only the values it needs, not a page's text: past 8 KB of results, `background_run` cuts the texts and says so.
- **A suggestion, never a start.** When an MCP agent opens a second page of one kind (the same path but for one part that holds an id, `…/item/7`, `…/sharp-objects_997/…`, `?id=3`), its answer says once that more such pages could go to a background run. The run starts only when the agent spawns it.

## Choosing the data step
Prefer `data` when the page's content came from a JSON request: find it in `net.list` / `net.get` (the request whose response holds what you read on the page). It runs in milliseconds instead of a page load and reading. It can't be used when:
- the content is rendered on the server (no JSON request carries it);
- the request needs a value the page computes for each request, such as a signature header that is different every time: such a replay is refused, and the run diverges. Read the page instead.

After the browser restarts, the session no longer knows the cookies and tokens behind a data step's placeholders. The step then loads the workflow's page again with its traffic recorded (`net.capture`, once per run) and retries. This needs an `open` step before the data step, and, for a site the proxy doesn't decrypt, network contents on (`net.config`).

## Example
"Find a profile's post and post" (IT-239 runs this shape against its fixture):

```json
{
  "name": "quote-post",
  "scope": {"origin": "feed.example"},
  "params": ["user", "match"],
  "steps": [
    {"kind": "open", "url": "https://feed.example/{user}"},
    {"kind": "wait", "text": "loaded"},
    {"kind": "data", "into": "posts", "url": "https://feed.example/api/{user}",
     "headers": [{"name": "Authorization", "value": "⟦pw:header:https://feed.example:authorization⟧"}],
     "list": "items", "fields": {"id": "id", "text": "text"},
     "cursor": {"param": "cursor", "path": "next"}, "until": {"field": "text", "contains": "{match}"}},
    {"kind": "input", "into": "post", "question": "Which post?", "choices": "posts", "show": "text"},
    {"kind": "find", "into": "link", "role": "link", "url_contains": "/status/{post.id}", "scroll": 3},
    {"kind": "find", "into": "button", "role": "button", "name": "Post"},
    {"kind": "act", "action": "click", "target": "button", "side_effect": true},
    {"kind": "result", "value": "{post.id}"}
  ]
}
```

To return a single post instead of asking, replace the `input` step with `{"kind": "pick", "into": "post", "from": "posts", "field": "text", "contains": "{match}"}`.
