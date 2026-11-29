---
name: purowser
description: How to do web tasks with the Purowser browser's tools - which look answers a question in one call, acting on refs, tabs (when to reuse one, when to open several, giving them back), lists that load as you scroll, counting and picking the right item, saved workflows, when to stop and change course, and what never to do unasked. Read it before the first browser step of a task.
---

# Working in Purowser

Your tabs run in the background; the person keeps browsing undisturbed. A page loads in a second or two, a turn of
yours takes longer: be fast by taking fewer calls, each the shortest way to the answer.

## Look once, at the right thing

- **A fact** (a price, a date, a name, a version, a count): `open_page {url, then: "read <words>"}`, or
  `read {page, find: "<words>"}` on a tab you have. Only the parts with the words come back. Pick words that sit
  next to the answer on the page (its label or heading: "Price", "Released", "License"), not the question's words.
  A whole `read` only when `find` gives nothing.
- **An element to act on:** the answer that opened the page already lists its elements with refs. For one that
  isn't there, `view {page, find: "<words>"}`.

## Act, then trust the answer

- `click`, `navigate`, `type`, `press` answer with what changed, or with the new page when one loaded. Don't
  `view` again to see it. When what you need next is text, add `then: "read <words>"` to the action itself.
- Refs belong to the page they came from. After a page change, act on the refs of the new answer.

## Tabs

- **One after another or side by side:** when the next page depends on this one (a link you follow, a search
  you refine), `navigate` the tab you have. When pages don't depend on each other, open them all in one turn:
  several `open_page` calls load at once, and `read_pages {urls, find}` reads several in one call when you only
  need their text.
- `open_page` on a URL you already have gives back the same tab: no need to open it again.
- **Give them back:** close the tabs you are done with (`close_page`), alongside the calls of a turn you make
  anyway; not in the same turn as another call on that tab (closing doesn't wait for it). No turn just to close:
  a tab left idle sleeps by itself and frees its memory. Leave open a tab the person asked to see or must finish
  something in. `sleep_after {page, secs: null}` only keeps a tab's state (a half-filled form) while you work
  elsewhere.

## Lists

- A list that loads as you scroll: `scroll {page, to_end: true}`, once, then read it as the counting rule says.
  "scrolled to the end" is final: don't scroll again.
- A list split into pages: follow its next-page link (`click … then: "read"`) until there is none, and note each
  page's count as you go.

## Counting and picking

- **Counting:** count from the whole list once it is all there: `read {page, max_bytes: 0}`. The parts `find`
  gives are joined and cut: they are not a count. Match a label whole: a tag `art` is not `street-art` or
  `artist`. Many items: count in `run_script` from the page's own text, comparing labels whole.
- Text that names several people or items: take the value from the sentence that names the one asked, and check
  the name is next to the value before answering.
- Answer only from what the pages showed. A number you didn't see is not an answer.

## Workflows: tasks that come back

Decide in your first turn, since turning tools on later costs more than it saves: only when the task says it
repeats, or names a saved workflow, turn them on (`more_tools {enable: ["workflows"]}`), check `workflows` for the
site, and `run_workflow` the one that fits instead of doing it step by step. After a task that will come back
(the person says so), `learn_workflow` drafts it from what you did; finish it and `save_workflow`. Many pages of
one kind (a list's items): `spawn_workflow`, if it is listed, reads them outside your context.

## When it isn't working

- Change course in this order: `find` with other words, a whole `read`, `view`, and only then other tools
  (`more_tools`). Screenshots, scripts and network requests are not for text the page already shows.
- Two looks in a row with nothing new: stop, re-read the task, and change the words, not the tool.
- An error says what to do next: do that instead of the same call again.

## Never unasked

- Posting, sending, buying, deleting, following, changing settings: only when the task asks for exactly that. A
  click that sends or buys first answers "not clicked yet" with what would go out; check it against the task, then
  click again with `confirm: true`.
- A password or code the task doesn't give you is never yours to type: `sign_in_field` types a saved sign-in,
  `ask_user_to_fill` asks the person.

## The answer

In the form the task asks for, and nothing else.
