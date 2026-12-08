# D-45: How long an action waits for the page

- Status: Decided

## Context
An action's answer says what the action changed, so the call waits for the page before it answers: first for a
sign that the page reacts at all, then for the page to be quiet. The first wait was 1.5 s for a press, a key or a
choice, and a sign was a change in the document or a request that had *finished*.

Measured on 140 clicks on public pages (documentation sites, single-page apps, a shop, pages that answer over a
socket to their server):

- three clicks in ten changed nothing, and each of them waited the whole 1.5 s;
- where the page did react, the first sign came within 300 ms in nearly all clicks, and the slowest seen took
  470 ms;
- for 18 of the first 48, the first sign was a request setting off, which the wait didn't see until its answer was
  there: a shorter wait alone would have answered "nothing changed" for every click whose answer takes longer;
- the pointer on its way sets things off that are no reaction to the press (a link under it preloads): counted as
  one, they ended the wait before the press had done anything, or held it for seconds;
- a quiet moment shorter than the 400 ms it is cut the end off a reaction in about one click of seven.

## Decision
- **The wait for a first sign is 0.6 s**, counted from the action's last input event (the button going down, a
  key), not from before the pointer set off: an agent's pace doesn't eat into it. Typing keeps its own (0.6 s from
  the first key).
- **A sign is what the page does after that input:** a change in the document, or a new document. What happened
  before it (under the pointer on its way, for an earlier field of a form) isn't one.
- **A request the action started is waited for while it is in flight** (fetch, script, XMLHttpRequest, of any
  site), for 1.5 s at most: as long as anything was waited for before, so no click waits longer than it did. It is
  no sign by itself: a page that reports every click to its server hasn't reacted by that; what the answer brings
  is the sign. A request the page starts later than the first-sign wait is its own business (a poll, a preload).
- **Quiet stays 400 ms**, and is counted from the input, and from the end of a request waited for, at the
  earliest: a page that was quiet before the press hasn't been quiet since.
- **A press follows its target.** A page can move an element while the pointer is on its way to it (something
  comes in above). The press then goes where the element is now, located again twice at most, instead of landing
  on what took its place.

## Consequences
- On the same 75 clicks, one run before and one after: the middle click took 1.2 s and takes 0.84 s; all of them
  together 90 s and 76 s. 25 clicks got faster by more than 100 ms, 40 stayed within it, and 10 got slower: page
  loads after a link (the network's spread) and clicks that now wait for a request of their own.
- Of those 75, 27 were answered with nothing changed, and none of their pages changed in the 1.5 s after.
- A reaction that comes later than 0.6 s with no request before it (a timer, an answer over a socket that takes
  that long) is not in the answer: the answer says nothing changed, and the agent looks or waits (`wait.*`). None
  was seen in the measurement; the slowest answer over a socket took 275 ms.
- A click whose answer takes longer than 1.5 s is answered as before, with nothing changed yet; the agent waits
  for the outcome.
- IT-221 holds the waits (a click that changes nothing, answers by request, from another site and by timer, one
  that takes too long);
  IT-392 the press on a target that moved.

## Refined: a quick site earns a shorter wait (2026-12-07)
A press that changes nothing waits the whole 0.6 s; three in ten presses do. On sites whose reactions come quickly
that is mostly waste, and a site's reactions take about as long each time (they are its own scripts). So once a
press on a site (its scheme, host and port) has been answered by a reaction three times, the first-sign wait there is
twice the slowest of its last twenty first signs, 250 ms at least and 0.6 s at most. Only reactions with nothing
before them count: one that came after a load or a request of the press's was held for anyway, and its time is the
network's, not the site's. Typing keeps its own wait (too few typings were measured to change it). A press answered
"nothing changed" by such a shorter wait, whose page has changed or gone to another document by itself by the next
action (a reaction later than the wait, or something that keeps changing), sends the site back to the full wait
until it earns a shorter one again; the agent taking the page elsewhere itself doesn't.

Quiet still counts from the input, so a press that changes nothing is answered after 0.4 s at the earliest: a site
that has earned the shorter wait saves about 0.2 s on each such press, nothing on the others. A load, or a request
the press sets off within the full 0.6 s, holds the wait as before (the shorter wait doesn't narrow which requests
are the press's), so only a reaction with neither before it can be cut off.

Scored on 140 recorded clicks on public pages (the product's own reaction flag, loads and requests in flight
modelled): no reaction missed. Those runs visit each site for about six clicks, and most clicks that changed
nothing came before their site had three reactions: 1 s saved over 75 clicks. An agent that stays on a site gains
more; the slowest reaction with nothing before it was 333 ms. Learning from one reaction, or other margins (the
slowest plus 150 or 250 ms, one and a half times plus 100), changed nothing on these runs. IT-406 holds it, a
request set off 300 ms after the press included.

Since most runs visit a site for a few clicks, the first signs are kept in the profile across launches (the last
twenty per site, a thousand sites at most): an agent coming back to a site starts with the wait it earned. The file
names sites an agent pressed on, so clearing history clears it, whatever the range; nothing is learned on a page in
a private window.

## Refined: a press repeated within a second (2026-12-07)
A node that changes twice within a second is "hot" (a clock, a ticker) and its changes are no sign. A counter's
number pressed twice within a second was hot too, so the second press waited the whole 0.6 s instead of being
answered once the page was quiet after its change. A node is now hot only if it changed by itself: twice within two
seconds while no action was settling. A node whose changes come only after presses counts again when the next press
changes it; a clock stays hot. IT-408. Its limit: a clock is told by its changes while nothing settles, so a ticker
faster than a second first seen during actions that follow each other with no pause between them (the `instant`
pace, a script's steps) has never been seen by itself: its tick counts as a reaction, and as a site's first sign, until
it ticks once between two actions.


## Refined: an action that leads to another address (2026-12-09)
An action that took the page to another address answered once the page there was usable, but only if that page was
still loading when settling ended. Two kinds fell through:

- **A route change within the document.** An app puts the new view's frame there at once (a heading, a spinner) and
  its data a moment later. Between the two nothing is in flight and nothing changes, and settling ended there. In
  recorded runs, a click on such a link was answered with the heading alone in two runs of three (0.8 and 1.1 s
  after the click; the view's table came 0.3 to 1 s later), and the agent looked again, or waited for 20 s.
- **Another document, loaded and quiet while its content is still on its way.** Opened by its address it was waited
  for; reached by a link it was not.

Now:

- **Another document gets its load and its readiness**, as when it is opened by its address.
- **A route change is held only while the page says more is coming:** a request of its own in flight, a busy
  marker (a spinner only while the page has less than its text), a ready hook not yet met. Five seconds at most,
  whatever holds it.
- **It has no rule of quiet of its own.** How quiet the page is was settling's to judge. A click that only changes
  the address (a `#part`, a filter kept in the query) costs nothing more; after a load a page with no text is given
  two quiet seconds to show something, which every such click on a drawing or a map would have paid.

What it costs: where a view's spinner never ends on a page with little text, each click that leads to it waits the
five seconds; a busy marker left behind costs two; a request the view keeps open from its start holds a view with
little text for up to three. Opening those pages by their address costs the same. IT-417 holds it: a route click
whose table comes 1.2 s after its heading, a link to a document whose section comes late, a click that only changes
the address (also on a page with no text that redraws), and a spinner that never ends.
