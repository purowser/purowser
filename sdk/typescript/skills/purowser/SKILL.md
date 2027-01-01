---
name: purowser
description: How to do web tasks with the Purowser browser's tools - which look answers a question in one call, doing a page's steps in one script, tabs (when to reuse one, when to open several, giving them back), lists that load as you scroll, counting and picking the right item, steps that send or buy and wait for your yes, sign-ins and security checks that are the person's, saved workflows, and when to stop and change course. Read it before the first browser step of a task.
---

# Working in Purowser

Your tabs run in the background; the person keeps browsing undisturbed. A page loads in a second or two, a turn of
yours takes longer: be fast by taking fewer calls, each the shortest way to the answer.

## Your tools

- From the start there are a few: `open_page`, `read`, `view`, `list_pages`, `close_page`, and `run_script` for the
  steps on a page. `more_tools` turns on the others by group when the task needs them; its description says what is
  off. Decide in your first turn: a tool list that changes later costs more than it saves. A tool that came on and
  isn't in your list, you call through it: `more_tools {call: "extract", arguments: {page}}`.
- Where one tool per action is listed instead (`click`, `type`, `select`, `check`, `press`, `scroll`,
  `navigate`), what is said here about scripts holds for those tools, a step at a time.
- Where you run, the names may carry a prefix (`mcp__purowser__read`): they are the same tools.

## Look once, at the right thing

- **A fact** (a price, a date, a name, a version, a count): `open_page {url, then: "read <words>"}`, or
  `read {page, find: "<words>"}` on a tab you have. Only the parts with the words come back. Pick words that sit
  next to the answer on the page (its label or heading: "Price", "Released", "License"), not the question's words.
  A whole `read` only when `find` gives nothing.
- **An element to act on:** the answer that opened the page already lists its elements with refs. For one that
  isn't there, `view {page, find: "<words>"}`.

## A page's steps: one script

- `run_script {source}` does every step you can foresee in one call: `const page = browser.page("p1.2")` (the id
  from the answer that opened it) or `await browser.open(url, {reuse: true})`; `await page.find(role, name)` finds
  an element; `page.click`, `page.type(t, text, {submit: true})`, `page.fill`, `page.select`, `page.check`,
  `page.press` act on it (or on a ref from `view`, or a CSS selector); `page.read("markdown")` (what `read` gives:
  links, table rows), `page.read({find: "<words>"})` and `page.extract("tables")` read; `result(value)` gives back
  what you need. Await every call.
- Return the answer from the script, not the page: read in the script and pass only the lines that matter to
  `result`. What you need whole (many rows, a long text) goes into a file of yours:
  `result(await browser.save("rows.csv", text))` gives its path, for your other tools to work on.
- An error names the line and lists the page's elements: fix that line, don't start over.
- An action answers with what changed, or with the new page when one loaded. Don't look again to see it. Refs
  belong to the page they came from: after a page change, act on the new answer's refs.

## Tabs

- **One after another or side by side:** when the next page depends on this one (a link you follow, a search
  you refine), go on in the tab you have (`page.navigate` in a script). When pages don't depend on each other,
  open them all in one turn: several `open_page` calls load at once, and in a script `Promise.all` does the same.
- `open_page` on a URL you already have gives back the same tab: no need to open it again.
- **Give them back:** close the tabs you are done with (`close_page`), alongside the calls of a turn you make
  anyway; not in the same turn as another call on that tab (closing doesn't wait for it). No turn just to close:
  a tab left idle sleeps by itself and frees its memory. Leave open a tab the person asked to see or must finish
  something in, and say so.

## Lists

- A list that loads as you scroll: scroll to its end once, then read it as the counting rule says. In a script,
  `(await page.scroll()).effects.scrolled` moves a screen down and says what it found: repeat until it says "at
  the end of the page" twice in a row. As a tool, `scroll {page, to_end: true}` does the same in one call;
  "scrolled to the end" is final: don't scroll again.
- A list split into pages: follow its next-page link until there is none, and note each page's count as you go.

## Counting and picking

- **Counting:** count from the whole list once it is all there, in the script, from the page's own text
  (`page.read()` there is all of the page's text, plain; as a tool, `read {page, max_bytes: 0}`). The parts `find` gives are
  joined and cut: they are not a count. Match a label whole: a tag `art` is not `street-art` or `artist`.
- Text that names several people or items: take the value from the sentence that names the one asked, and check
  the name is next to the value before answering.
- Answer only from what the pages showed. A number you didn't see is not an answer.

## Steps that send, buy or delete

- Only when the task asks for exactly that: posting, sending, buying, deleting, following, changing settings.
- Such a step is held first. As a tool, the answer says "not done yet" and shows what would go out: check it
  against the task, then make the same call again with `confirm: true`. In a script the step throws with
  `e.kind == "needs_confirmation"`: check `e.data.preview`, then `page.click(t, {confirm: e.data.confirm})`.
- The same holds for Enter in a form that sends, and for a request of your own that isn't a read. A choice in a
  list that sends its form as it is made is the person's to make.
- Loading again a page that a sent form produced, and saying yes to a page's "are you sure?", ask the person in
  the browser: wait for their answer, and never reach the same end another way.
- What isn't shown to you can't be checked by you: if the preview doesn't match the task, stop and say so.

## What is the person's

- A password, a one-time code, a card number: never yours to type. `sign_in_field` types a saved sign-in without
  showing it to you; `ask_user_to_fill` asks the person to type the field themselves. A field that refuses your
  typing says so: ask, don't try another way.
- A security check (a CAPTCHA, "verify you are human"), a sign-in only they can do: `ask_user_help {page, reason}`.
  They do it in your tab and give it back. Never solve a check yourself.
- These tools come on by themselves with a page that needs them.

## Workflows: tasks that come back

Only when the task says it repeats, or names a saved workflow, turn them on (`more_tools {enable: ["workflows"]}`),
check `workflows` for the site, and `run_workflow` the one that fits instead of doing it step by step. After a task
that will come back (the person says so), `learn_workflow` drafts it from what you did; finish it and
`save_workflow`. Many pages of one kind (a list's items): `spawn_workflow`, if it is listed, reads them outside
your context.

## When it isn't working

- Change course in this order: `find` with other words, a whole `read`, `view`, and only then other tools
  (`more_tools`). Screenshots and network requests are not for text the page already shows.
- Two looks in a row with nothing new: stop, re-read the task, and change the words, not the tool.
- An error says what to do next: do that instead of the same call again.

## More about Purowser

What the tools don't say (an error's meaning, a workflow's steps, what a script can call, a setting the person asks
about) is in the documentation. https://purowser.com/docs/llms.txt lists its pages, one line each, and every page there
is plain Markdown: read the list, then the one page you need. `llms-full.txt` beside it is all of them in one file, far
more than a question takes.

## The answer

In the form the task asks for, and nothing else.
