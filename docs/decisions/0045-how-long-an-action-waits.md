# D-45: How long an action waits for the page

- Status: Decided

## Context
An action's answer says what the action changed, so the call waits for the page before it answers: first for a
sign that the page reacts at all, then for the page to be quiet. The first wait was 1.5 s for a press, a key or a
choice, and a sign was a change in the document or a request that had *finished*.

Measured on 140 clicks on public pages (documentation sites, single-page apps, a shop, pages that answer over a
socket to their server):

- three clicks in ten changed nothing, and each of them waited the whole 1.5 s;
- where the page did react, the first sign came within 300 ms in 96 of 99 clicks and within 470 ms in all;
- for 18 of the first 48, the first sign was a request setting off, which the wait didn't see until its answer was
  there: a shorter wait alone would have answered "nothing changed" for every click whose answer takes longer;
- the pointer on its way sets things off that are no reaction to the press (a link under it preloads): counted as
  one, they ended the wait before the press had done anything, or held it for seconds;
- a quiet moment shorter than the 400 ms it is cut the end off a reaction in about one click of seven.

## Decision
- **The wait for a first sign is 0.6 s**, counted from the action's last input event (the button going down, a
  key), not from before the pointer set off: an agent's pace doesn't eat into it. Typing keeps its own (0.6 s from
  the first key).
- **A sign is what the page does after that input:** a change in the document, a new document, or a request that
  sets off. What happened before it (under the pointer on its way, for an earlier field of a form) isn't one.
- **A request the action started is waited for while it is in flight**, where it is the page's own site's, for
  1.5 s at most: as long as anything was waited for before, so no click waits longer than it did. A request the
  page starts later than the first-sign wait is its own business (a poll, a preload).
- **Quiet stays 400 ms**, and is counted from the input at the earliest: a page that was quiet before the press
  hasn't been quiet since.
- **A press follows its target.** A page can move an element while the pointer is on its way to it (something
  comes in above). The press then goes where the element is now, located again twice at most, instead of landing
  on what took its place.

## Consequences
- On the same 75 clicks, before and after: the middle click took 1.2 s and takes 0.83 s; all of them together 90 s
  and 75 s. Of the reactions the earlier rule reported, none was missed.
- A reaction that comes later than 0.6 s with no request before it (a timer, an answer over a socket that takes
  that long) is not in the answer: the answer says nothing changed, and the agent looks or waits (`wait.*`). None
  was seen in the measurement; the slowest answer over a socket took 275 ms.
- A click whose answer takes longer than 1.5 s is answered as before, with nothing changed yet; the agent waits
  for the outcome.
- IT-221 holds the waits (a click that changes nothing, answers by request and by timer, one that takes too long);
  IT-392 the press on a target that moved.
